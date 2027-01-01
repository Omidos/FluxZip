//! Offline read-only viewer for bounded, standalone SQLite snapshots.
//! No database paths or SQL are accepted by the page API; SQLite opens only
//! an in-memory copy of bytes returned by the existing authorized preview.
use rusqlite::{Connection, MAIN_DB, config::DbConfig, hooks::{AuthAction, AuthContext, Authorization}, limits::Limit, params, types::ValueRef};
use serde::Serialize;
use std::{io::ErrorKind, path::Path, sync::atomic::{AtomicUsize, Ordering}, time::{Duration, Instant}};

const MAGIC: &[u8] = b"SQLite format 3\0";
pub const MAX_DB_BYTES: usize = 4 * 1024 * 1024;
const MAX_TABLES: usize = 128;
const MAX_COLUMNS: usize = 64;
const PAGE_ROWS: usize = 25;
const MAX_OFFSET: usize = 1_000_000;
const MAX_TEXT_BYTES: usize = 512;
const QUERY_BUDGET: Duration = Duration::from_millis(750);
static ACTIVE_PREVIEWS: AtomicUsize = AtomicUsize::new(0);

pub(crate) fn looks_like_sqlite(bytes: &[u8]) -> bool { bytes.starts_with(MAGIC) }

/// The viewer accepts exported/closed standalone rollback-mode files, never a
/// live database with sidecars. Do not follow, read, modify, or remove sidecars.
pub(crate) fn reject_sidecars(path: &Path) -> Result<(), String> {
    for suffix in ["-journal", "-wal", "-shm"] {
        let mut candidate = path.as_os_str().to_os_string();
        candidate.push(suffix);
        match std::fs::symlink_metadata(std::path::PathBuf::from(candidate)) {
            Ok(_) => return Err("SQLite preview requires a closed standalone export; a journal or WAL sidecar is present.".into()),
            Err(e) if e.kind() == ErrorKind::NotFound => {}
            Err(_) => return Err("Unable to verify that the SQLite snapshot has no journal or WAL sidecars.".into()),
        }
    }
    Ok(())
}

fn validate_snapshot(bytes: &[u8]) -> Result<(), String> {
    if bytes.len() < 100 || !looks_like_sqlite(bytes) { return Err("Not a supported SQLite 3 database.".into()); }
    if bytes.len() > MAX_DB_BYTES { return Err("SQLite preview supports snapshots up to 4 MiB.".into()); }
    // SQLite header bytes 18 and 19: 1=rollback, 2=WAL. Deserializing just the
    // main file of a WAL database may lose committed changes; fail closed.
    if bytes[18] != 1 || bytes[19] != 1 {
        return Err("WAL-mode SQLite is not previewed. Use a standalone rollback-mode database export.".into());
    }
    let raw = u16::from_be_bytes([bytes[16], bytes[17]]);
    let page_size = if raw == 1 { 65_536 } else { raw as usize };
    if page_size < 512 || page_size > 65_536 || !page_size.is_power_of_two() || bytes.len() % page_size != 0 {
        return Err("Invalid SQLite snapshot page size or length.".into());
    }
    // A standalone snapshot must have a valid header page-count for this
    // deliberately conservative read-only preview; never guess missing pages.
    let header_count = u32::from_be_bytes(bytes[28..32].try_into().unwrap()) as usize;
    if bytes[24..28] != bytes[92..96] || header_count == 0 || header_count != bytes.len()/page_size {
        return Err("SQLite header is not a consistent standalone snapshot. Export or close the database first.".into());
    }
    Ok(())
}

struct ActivePreview;
impl ActivePreview {
    fn acquire() -> Result<Self,String> {
        let mut count=ACTIVE_PREVIEWS.load(Ordering::Acquire);
        loop {
            if count>=2{return Err("SQLite preview is busy. Retry shortly.".into())}
            match ACTIVE_PREVIEWS.compare_exchange_weak(count,count+1,Ordering::AcqRel,Ordering::Acquire) {
                Ok(_)=>return Ok(Self),Err(actual)=>count=actual,
            }
        }
    }
}
impl Drop for ActivePreview { fn drop(&mut self) { ACTIVE_PREVIEWS.fetch_sub(1, Ordering::AcqRel); } }

fn db_error(e: rusqlite::Error) -> String { format!("SQLite preview could not read this snapshot: {e}") }

fn open_snapshot(bytes: &[u8]) -> Result<Connection,String> {
    validate_snapshot(bytes)?;
    let mut conn = Connection::open_in_memory().map_err(db_error)?;
    // Read-only deserialize takes its own SQLite allocation. No original file
    // or sidecar is ever opened by SQLite; there is no temp DB on disk.
    conn.deserialize_read_exact(MAIN_DB, bytes, bytes.len(), true).map_err(db_error)?;
    for (flag,value) in [
        (DbConfig::SQLITE_DBCONFIG_DEFENSIVE,true),
        (DbConfig::SQLITE_DBCONFIG_TRUSTED_SCHEMA,false),
        (DbConfig::SQLITE_DBCONFIG_ENABLE_TRIGGER,false),
        (DbConfig::SQLITE_DBCONFIG_ENABLE_VIEW,false),
        (DbConfig::SQLITE_DBCONFIG_ENABLE_FTS3_TOKENIZER,false),
        (DbConfig::SQLITE_DBCONFIG_ENABLE_ATTACH_CREATE,false),
        (DbConfig::SQLITE_DBCONFIG_ENABLE_ATTACH_WRITE,false),
        (DbConfig::SQLITE_DBCONFIG_DQS_DML,false),
    ] {
        if conn.set_db_config(flag,value).map_err(db_error)? != value { return Err("Could not enforce SQLite preview safety configuration.".into()) }
    }
    conn.pragma_update(None,"query_only",true).map_err(db_error)?;
    conn.pragma_update(None,"temp_store","MEMORY").map_err(db_error)?;
    for (limit,size) in [
        (Limit::SQLITE_LIMIT_ATTACHED,0), (Limit::SQLITE_LIMIT_LENGTH,MAX_DB_BYTES as i32),
        (Limit::SQLITE_LIMIT_SQL_LENGTH,65_536), (Limit::SQLITE_LIMIT_COLUMN,256),
        (Limit::SQLITE_LIMIT_EXPR_DEPTH,64), (Limit::SQLITE_LIMIT_COMPOUND_SELECT,8),
        (Limit::SQLITE_LIMIT_VDBE_OP,100_000), (Limit::SQLITE_LIMIT_VARIABLE_NUMBER,8),
        (Limit::SQLITE_LIMIT_WORKER_THREADS,0), (Limit::SQLITE_LIMIT_TRIGGER_DEPTH,0),
    ] { conn.set_limit(limit,size).map_err(db_error)?; }
    conn.busy_timeout(Duration::from_millis(100)).map_err(db_error)?;
    let start=Instant::now(); let mut callbacks=0usize;
    conn.progress_handler(1_000,Some(move || { callbacks+=1; callbacks>=2_000 || start.elapsed()>QUERY_BUDGET })).map_err(db_error)?;
    // The dependency's load_extension feature is intentionally disabled, and
    // the SQLite connection's extension loading is disabled by default.
    // Authorize only our fixed read/metadata statements, not functions,
    // attachments, writes, transaction commands, or anything else.
    conn.authorizer(Some(|ctx: AuthContext<'_>| {
        if ctx.accessor.is_some() { return Authorization::Deny; }
        match ctx.action {
            AuthAction::Select => Authorization::Allow,
            AuthAction::Read{..} if ctx.database_name==Some("main") => Authorization::Allow,
            AuthAction::Pragma{pragma_name:"table_list",pragma_value:None} => Authorization::Allow,
            AuthAction::Pragma{pragma_name:"table_xinfo",pragma_value:Some(_)} if ctx.database_name==Some("main") => Authorization::Allow,
            _=>Authorization::Deny,
        }
    })).map_err(db_error)?;
    Ok(conn)
}

#[derive(Debug,Serialize)]
#[serde(rename_all="camelCase")]
pub struct SqlitePage {
    pub tables: Vec<String>,
    pub selected_table: Option<String>,
    pub columns: Vec<String>,
    pub rows: Vec<Vec<SqliteCell>>,
    pub offset: usize,
    pub page_size: usize,
    pub has_more: bool,
    pub table_limit_reached: bool,
    pub columns_truncated: bool,
}
#[derive(Debug,Serialize)]
#[serde(rename_all="camelCase")]
pub struct SqliteCell { pub kind: &'static str, pub value: String, pub truncated: bool }
fn cell(value: ValueRef<'_>) -> SqliteCell {
    let (kind,value,truncated)=match value {
        ValueRef::Null=>("null",String::new(),false),
        ValueRef::Integer(v)=>("integer",v.to_string(),false),
        ValueRef::Real(v)=>("real",v.to_string(),false),
        ValueRef::Blob(v)=>("blob",v.len().to_string(),false),
        ValueRef::Text(v)=>{
            let mut end=v.len().min(MAX_TEXT_BYTES);
            if let Ok(text)=std::str::from_utf8(v){while !text.is_char_boundary(end){end-=1;}}
            ("text",String::from_utf8_lossy(&v[..end]).into_owned(),end<v.len())
        }
    };
    SqliteCell{kind,value,truncated}
}
fn quote_identifier(name: &str) -> String { format!("\"{}\"",name.replace('"',"\"\"")) }

/// `table` is an exact display name returned by this API, never SQL; offset
/// is a bounded row index and all query values use bind parameters.
pub fn preview_sqlite(bytes:&[u8], table:Option<&str>, offset:usize)->Result<SqlitePage,String> {
    if offset>MAX_OFFSET || offset%PAGE_ROWS!=0 { return Err("Invalid SQLite preview page offset.".into()) }
    if table.is_some_and(|name|name.len()>512||name.contains('\0')) {return Err("Invalid SQLite table name.".into())}
    let _active=ActivePreview::acquire()?;
    let conn=open_snapshot(bytes)?;
    let mut list=conn.prepare("PRAGMA main.table_list").map_err(db_error)?;
    let mut scan=list.query([]).map_err(db_error)?;
    let mut entries:Vec<(String,bool)>=vec![];
    let mut skipped=false;
    while let Some(row)=scan.next().map_err(db_error)? {
        let schema:String=row.get(0).map_err(db_error)?;
        let name:String=row.get(1).map_err(db_error)?;
        let kind:String=row.get(2).map_err(db_error)?;
        let without_rowid:bool=row.get(4).map_err(db_error)?;
        // Never query virtual tables, view definitions or virtual shadow data.
        if schema!="main" || kind!="table" || name.to_ascii_lowercase().starts_with("sqlite_") {continue;}
        if name.len()>512 || name.contains('\0') {skipped=true;continue;}
        entries.push((name,without_rowid));
        if entries.len()>MAX_TABLES {skipped=true;break;}
    }
    drop(scan);drop(list);
    entries.sort_by(|a,b|a.0.cmp(&b.0));entries.truncate(MAX_TABLES);
    let tables:Vec<String>=entries.iter().map(|(name,_)|name.clone()).collect();
    let mut page=SqlitePage{tables,selected_table:None,columns:vec![],rows:vec![],offset,page_size:PAGE_ROWS,has_more:false,table_limit_reached:skipped,columns_truncated:false};
    let chosen=match table {
        Some(name)=>entries.iter().find(|(n,_)|n==name).ok_or_else(||"Choose an available SQLite table.".to_owned())?,
        None=>match entries.first(){Some(e)=>e,None=>return Ok(page)},
    };
    page.selected_table=Some(chosen.0.clone());
    // Only stored columns. Virtual generated columns can evaluate expressions
    // from the untrusted schema, and are deliberately omitted.
    let metadata=format!("PRAGMA main.table_xinfo({})",quote_identifier(&chosen.0));
    let mut stmt=conn.prepare(&metadata).map_err(db_error)?;
    let mut scan=stmt.query([]).map_err(db_error)?;
    let mut all_names=vec![]; let mut pk:Vec<(i64,String)>=vec![];
    while let Some(row)=scan.next().map_err(db_error)? {
        let name:String=row.get(1).map_err(db_error)?;
        let primary:i64=row.get(5).map_err(db_error)?;
        let hidden:i64=row.get(6).map_err(db_error)?;
        all_names.push(name.clone());
        if hidden!=0 && hidden!=3 {page.columns_truncated=true;continue;}
        if name.len()>512 || name.contains('\0') {page.columns_truncated=true;continue;}
        if primary>0 {pk.push((primary,name.clone()));}
        if page.columns.len()<MAX_COLUMNS {page.columns.push(name);} else {page.columns_truncated=true;}
    }
    drop(scan);drop(stmt);
    if page.columns.is_empty() {return Ok(page);}
    let mut order=String::new();
    if !chosen.1 {
        if let Some(rowid)=["_rowid_","rowid","oid"].into_iter().find(|id|!all_names.iter().any(|name|name.eq_ignore_ascii_case(id))) {
            order=format!(" ORDER BY {rowid}");
        }
    }
    if order.is_empty()&&!pk.is_empty(){
        pk.sort_by_key(|(index,_)|*index);
        order=format!(" ORDER BY {}",pk.iter().map(|(_,n)|quote_identifier(n)).collect::<Vec<_>>().join(","));
    }
    let sql=format!("SELECT {} FROM main.{}{} LIMIT ?1 OFFSET ?2",page.columns.iter().map(|n|quote_identifier(n)).collect::<Vec<_>>().join(","),quote_identifier(&chosen.0),order);
    let mut statement=conn.prepare(&sql).map_err(db_error)?;
    let mut rows=statement.query(params![(PAGE_ROWS+1) as i64,offset as i64]).map_err(db_error)?;
    while let Some(row)=rows.next().map_err(db_error)? {
        if page.rows.len()==PAGE_ROWS {page.has_more=offset+PAGE_ROWS<=MAX_OFFSET;break;}
        let values=(0..page.columns.len()).map(|i|row.get_ref(i).map(cell).map_err(db_error)).collect::<Result<Vec<_>,_>>()?;
        page.rows.push(values);
    }
    Ok(page)
}

#[cfg(test)]
mod tests {
    use super::*;
    // Production permits two simultaneous previews; serialize the tests so the
    // test runner's parallel scheduling does not create artificial busy errors.
    static TEST_SERIAL:std::sync::Mutex<()>=std::sync::Mutex::new(());
    fn sample() -> (tempfile::TempDir,std::path::PathBuf,Vec<u8>) {
        let dir=tempfile::tempdir().unwrap();let path=dir.path().join("synthetic.db");
        let mut db=Connection::open(&path).unwrap();
        db.execute_batch("CREATE TABLE \"Års \"\"rapport\" (id INTEGER PRIMARY KEY, label TEXT, payload BLOB, empty TEXT, computed TEXT GENERATED ALWAYS AS (upper(label)) VIRTUAL); CREATE VIEW unsafe_view AS SELECT randomblob(10000000); CREATE TABLE compact(k TEXT PRIMARY KEY, v TEXT) WITHOUT ROWID;").unwrap();
        let tx=db.transaction().unwrap();
        for i in 0..70 {tx.execute("INSERT INTO \"Års \"\"rapport\"(id,label,payload) VALUES(?1,?2,?3)",params![i,format!("Sverige åäö {i}"),vec![i as u8;3]]).unwrap();}
        tx.execute("INSERT INTO compact VALUES('z','last'),('a','first')",[]).unwrap();tx.commit().unwrap();drop(db);
        let bytes=std::fs::read(&path).unwrap();(dir,path,bytes)
    }
    #[test]
    fn unicode_quote_metadata_and_pages_preserve_source() {
        let _serial=TEST_SERIAL.lock().unwrap();
        let (_dir,path,bytes)=sample();
        let page=preview_sqlite(&bytes,Some("Års \"rapport"),0).unwrap();
        assert_eq!(page.tables,vec!["compact","Års \"rapport"]);
        assert_eq!(page.columns,vec!["id","label","payload","empty"]);
        assert!(page.columns_truncated);assert_eq!(page.rows.len(),25);assert!(page.has_more);
        assert_eq!(page.rows[0][1].value,"Sverige åäö 0");assert_eq!(page.rows[0][2].kind,"blob");assert_eq!(page.rows[0][2].value,"3");assert_eq!(page.rows[0][3].kind,"null");
        let second=preview_sqlite(&bytes,Some("Års \"rapport"),25).unwrap();assert_eq!(second.rows[0][0].value,"25");
        let last=preview_sqlite(&bytes,Some("Års \"rapport"),50).unwrap();assert_eq!(last.rows.len(),20);assert!(!last.has_more);assert_eq!(last.rows[19][0].value,"69");
        let compact=preview_sqlite(&bytes,Some("compact"),0).unwrap();assert_eq!(compact.rows[0][0].value,"a");
        assert_eq!(std::fs::read(&path).unwrap(),bytes);
        reject_sidecars(&path).unwrap();
    }
    #[test]
    fn readonly_and_invalid_selection() {
        let _serial=TEST_SERIAL.lock().unwrap();
        let (_dir,_path,bytes)=sample();
        let conn=open_snapshot(&bytes).unwrap();
        assert!(conn.execute("DELETE FROM compact",[]).is_err());
        assert!(conn.execute_batch("ATTACH ':memory:' AS evil").is_err());
        assert!(conn.query_row("SELECT load_extension('fake')",[],|r|r.get::<_,String>(0)).is_err());
        assert!(preview_sqlite(&bytes,Some("unsafe_view"),0).is_err());
        assert!(preview_sqlite(&bytes,Some("compact\"; DROP TABLE compact; --"),0).is_err());
        assert!(preview_sqlite(&bytes,None,1).is_err());
        assert!(preview_sqlite(b"SELECT 1;",None,0).is_err());
    }
    #[test]
    fn actual_wal_and_locked_sidecar_rejected_without_writes() {
        let _serial=TEST_SERIAL.lock().unwrap();
        let dir=tempfile::tempdir().unwrap();let p=dir.path().join("wal.db");
        let db=Connection::open(&p).unwrap();db.execute_batch("PRAGMA journal_mode=WAL; CREATE TABLE t(x); INSERT INTO t VALUES(1)").unwrap();
        let bytes=std::fs::read(&p).unwrap();
        let wal=dir.path().join("wal.db-wal");let wal_bytes=std::fs::read(&wal).unwrap();
        assert!(reject_sidecars(&p).is_err());assert!(preview_sqlite(&bytes,None,0).unwrap_err().contains("WAL"));
        assert_eq!(std::fs::read(&p).unwrap(),bytes);assert_eq!(std::fs::read(&wal).unwrap(),wal_bytes);
        drop(db);
        let p2=dir.path().join("locked.db");let db=Connection::open(&p2).unwrap();
        db.execute_batch("CREATE TABLE t(x); INSERT INTO t VALUES(1); BEGIN IMMEDIATE; INSERT INTO t VALUES(2)").unwrap();
        let journal=dir.path().join("locked.db-journal");let original=std::fs::read(&journal).unwrap();
        assert!(reject_sidecars(&p2).is_err());assert_eq!(std::fs::read(&journal).unwrap(),original);
        db.execute_batch("ROLLBACK").unwrap();
    }
    #[test]
    fn bounded_cells_corrupt_and_oversize() {
        let _serial=TEST_SERIAL.lock().unwrap();
        let (_dir,_path,mut bytes)=sample();bytes[16]=0;bytes[17]=0;
        assert!(preview_sqlite(&bytes,None,0).is_err());
        let mut large=vec![0;MAX_DB_BYTES+1];large[..MAGIC.len()].copy_from_slice(MAGIC);assert!(validate_snapshot(&large).is_err());
        let long="€".repeat(500);let value=cell(ValueRef::Text(long.as_bytes()));assert!(value.truncated);assert!(value.value.len()<=MAX_TEXT_BYTES);assert!(!value.value.contains('�'));
    }
    #[test]
    fn large_table_and_virtual_shadow_tables() {
        let _serial=TEST_SERIAL.lock().unwrap();
        let dir=tempfile::tempdir().unwrap();let path=dir.path().join("large.db");
        let mut db=Connection::open(&path).unwrap();
        db.execute_batch("CREATE TABLE items(id INTEGER PRIMARY KEY, label TEXT); CREATE VIRTUAL TABLE fulltext USING fts5(body);").unwrap();
        let tx=db.transaction().unwrap();
        {
            let mut insert=tx.prepare("INSERT INTO items VALUES(?1,?2)").unwrap();
            for i in 0..50_000i64 {insert.execute(params![i,"synthetic row"]).unwrap();}
        }
        tx.commit().unwrap();drop(db);
        let bytes=std::fs::read(&path).unwrap();assert!(bytes.len()<=MAX_DB_BYTES);
        let late=preview_sqlite(&bytes,Some("items"),49_975).unwrap();
        assert_eq!(late.tables,vec!["items"]);assert_eq!(late.rows.len(),25);assert_eq!(late.rows[0][0].value,"49975");assert_eq!(late.rows[24][0].value,"49999");assert!(!late.has_more);
        assert!(preview_sqlite(&bytes,Some("fulltext"),0).is_err());
        assert!(preview_sqlite(&bytes,Some("fulltext_data"),0).is_err());
        assert_eq!(std::fs::read(&path).unwrap(),bytes);
    }
}
