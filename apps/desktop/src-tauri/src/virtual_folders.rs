//! Linux-only app virtual folder aliases. Never mounts, creates OS drive letters,
//! reads source file contents, or provides renderer paths. Native adapter supplies
//! picked directories and an application-fixed config path.
#![cfg(target_os="linux")]
use rustix::{fs::{self,AtFlags,Dir,FileType,Mode,OFlags,ResolveFlags,Stat},io::Errno,process::geteuid};
use serde::{Deserialize,Serialize};
use std::{collections::{BTreeMap,BTreeSet},ffi::{CString,OsStr},fs::File,io::{Read,Seek,SeekFrom,Write},os::{fd::AsRawFd,unix::ffi::OsStrExt},path::{Component,Path,PathBuf},sync::Arc};

const MAX_ALIASES:usize=32;
const MAX_CONFIG:usize=64*1024;
// Bounded append-only metadata: never unlink a name that another process
// could substitute. 512 * 64 KiB is at most 32 MiB of private generations.
const MAX_CONFIG_ENTRIES:usize=640;
const MAX_REVISIONS:usize=512;
const MAX_ROWS:usize=256;
const MAX_EXAMINED:usize=2048;
const MAX_DEPTH:usize=32;
const REGISTRY_DIR:&str="virtual-folders-v1";
type Result<T>=std::result::Result<T,String>;
fn denied()->String{"Choose an ordinary local folder; selection must remain unchanged".into()}
fn ioerr(e:impl std::fmt::Display)->String{e.to_string()}
fn local(fd:&File)->bool{fs::fstatfs(fd).is_ok_and(|s|matches!(s.f_type as u64&0xffff_ffff,0xef53|0x58465342|0x9123683e|0xf2f52010|0x01021994|0x794c7630|0x858458f6))}
fn id(st:&Stat)->(u64,u64){(st.st_dev as u64,st.st_ino as u64)}
fn id_file(fd:&File)->Result<(u64,u64)>{Ok(id(&fs::fstat(fd).map_err(ioerr)?))}
fn owned(st:&Stat)->bool{st.st_uid==geteuid().as_raw()}
fn random_id()->Result<String>{let mut a=[0u8;16];getrandom::fill(&mut a).map_err(|_|"Secure alias ID unavailable")?;Ok(a.iter().map(|x|format!("{x:02x}")).collect())}
fn valid_id(x:&str)->bool{x.len()==32&&x.bytes().all(|b|b.is_ascii_digit()||matches!(b,b'a'..=b'f'))}
fn unsafe_display(c:char)->bool{c.is_control()||matches!(c,'\u{200b}'..='\u{200f}'|'\u{202a}'..='\u{202e}'|'\u{2060}'..='\u{206f}'|'\u{feff}')}
pub(crate) fn valid_name(s:&str)->bool{!s.is_empty()&&s==s.trim()&&s.len()<=128&&s.chars().count()<=64&&s!="."&&s!=".."&&!s.chars().any(|c|unsafe_display(c)||matches!(c,'/'|'\\'|':'))}
fn strict_path(path:&Path)->bool{
 let b=path.as_os_str().as_bytes();
 b.len()>1&&b.len()<=4096&&b.first()==Some(&b'/')&&!b[1..].split(|x|*x==b'/').any(|p|p.is_empty()||p==b"."||p==b"..")&&path.components().count()<=64
}
const DIR_FLAGS:OFlags=OFlags::PATH.union(OFlags::DIRECTORY).union(OFlags::NOFOLLOW).union(OFlags::CLOEXEC);
struct Anchor{path:PathBuf,chain:Vec<(Arc<File>,(u64,u64))>}
impl Anchor{
 fn open(path:&Path,create:bool)->Result<Self>{
  if !strict_path(path){return Err(denied())}
  let root=File::from(fs::open("/",DIR_FLAGS,Mode::empty()).map_err(ioerr)?);
  if !local(&root){return Err(denied())}
  let root_id=id_file(&root)?;let mut chain=vec![(Arc::new(root),root_id)];
  for component in path.components(){match component{
    Component::RootDir=>{},
    Component::Normal(name)=>{
      let parent=chain.last().ok_or_else(denied)?.0.as_ref();
      let fd=match fs::openat(parent,name,DIR_FLAGS,Mode::empty()){
       Ok(fd)=>fd,
       Err(Errno::NOENT) if create=>{
        match fs::mkdirat(parent,name,Mode::RUSR|Mode::WUSR|Mode::XUSR){Ok(())|Err(Errno::EXIST)=>{},Err(e)=>return Err(ioerr(e))}
        fs::openat(parent,name,DIR_FLAGS,Mode::empty()).map_err(ioerr)?
       },
       Err(_)=>return Err(denied())
      };
      let file=File::from(fd);if !local(&file){return Err(denied())}
      let identity=id_file(&file)?;chain.push((Arc::new(file),identity));
    }
    _=>return Err(denied())
  }}
  Ok(Self{path:path.to_owned(),chain})
 }
 fn last(&self)->Result<&File>{self.chain.last().map(|x|x.0.as_ref()).ok_or_else(denied)}
 fn identity(&self)->Result<(u64,u64)>{self.chain.last().map(|x|x.1).ok_or_else(denied)}
 fn verify(&self)->Result<()>{
  let now=Self::open(&self.path,false)?;
  if self.chain.len()!=now.chain.len()||self.chain.iter().zip(now.chain.iter()).any(|(a,b)|a.1!=b.1){return Err(denied())}Ok(())
 }
 fn clone_held(&self)->Result<Self>{Ok(Self{path:self.path.clone(),chain:self.chain.clone()})}
 fn child(&self,name:&CString,expected:(u64,u64))->Result<Self>{
  self.verify()?;
  let fd=File::from(fs::openat2(self.last()?,name.as_c_str(),DIR_FLAGS,Mode::empty(),ResolveFlags::BENEATH|ResolveFlags::NO_XDEV|ResolveFlags::NO_SYMLINKS|ResolveFlags::NO_MAGICLINKS).map_err(|_|denied())?);
  let stat=fs::fstat(&fd).map_err(ioerr)?;
  if id(&stat)!=expected||!local(&fd)||!owned(&stat){return Err(denied())}
  let mut next=self.clone_held()?;
  next.path.push(OsStr::from_bytes(name.as_bytes()));next.chain.push((Arc::new(fd),expected));
  next.verify()?;Ok(next)
 }
 fn readable(&self)->Result<File>{
  self.verify()?;
  let f=File::from(fs::openat(self.last()?,".",OFlags::RDONLY|OFlags::DIRECTORY|OFlags::NOFOLLOW|OFlags::CLOEXEC,Mode::empty()).map_err(ioerr)?);
  if id_file(&f)?!=self.identity()?{return Err(denied())}Ok(f)
 }
}

#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
struct Record{id:String,name:String,path:String,identity:(u64,u64)}
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
struct Registry{version:u32,generation:u64,records:Vec<Record>}
impl Default for Registry{fn default()->Self{Self{version:1,generation:0,records:Vec::new()}}}
fn validate_registry(r:&Registry)->Result<()>{
 if r.version!=1||r.records.len()>MAX_ALIASES||r.generation>MAX_REVISIONS as u64{return Err("Invalid virtual folder registry".into())}
 // Every persisted mapping, even dormant, owns one future immutable
 // generation for detachment. Never activate an old/poisoned state that
 // cannot honor every disconnect within the bounded history.
 if (MAX_REVISIONS-r.generation as usize)<r.records.len(){return Err("Registry has insufficient detach reserve; aliases are inactive until manual review".into())}
 let mut ids=BTreeSet::new();let mut names=BTreeSet::new();let mut paths=BTreeSet::new();
 for x in &r.records{
  if !valid_id(&x.id)||!valid_name(&x.name)||!strict_path(Path::new(&x.path))||x.identity.1==0||!ids.insert(&x.id)||!names.insert(x.name.to_lowercase())||!paths.insert(&x.path){return Err("Invalid or duplicate virtual folder record".into())}
 }Ok(())
}
fn leaf(generation:u64)->String{format!("alias-{generation:016x}.json")}
fn generation(name:&str)->Option<u64>{
 let hex=name.strip_prefix("alias-")?.strip_suffix(".json")?;
 if hex.len()!=16||!hex.bytes().all(|b|b.is_ascii_digit()||matches!(b,b'a'..=b'f')){return None}
 let n=u64::from_str_radix(hex,16).ok()?;if n==0{None}else{Some(n)}
}
fn procfd()->Result<File>{
 let fd=File::from(fs::open("/proc/self/fd",OFlags::PATH|OFlags::DIRECTORY|OFlags::CLOEXEC,Mode::empty()).map_err(ioerr)?);
 if !fs::fstatfs(&fd).is_ok_and(|s|s.f_type==fs::PROC_SUPER_MAGIC){return Err("Verified descriptor directory unavailable".into())}Ok(fd)
}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
struct Stamp{identity:(u64,u64),size:u64,mode:u32,uid:u32,links:u64,mtime:(i64,i64),ctime:(i64,i64)}
fn config_stamp(st:&Stat)->Result<Stamp>{
 if FileType::from_raw_mode(st.st_mode)!=FileType::RegularFile||!owned(st)||st.st_nlink!=1||(st.st_mode&0o077)!=0||st.st_size<=0||st.st_size as u64>MAX_CONFIG as u64{return Err("Unsafe virtual folder registry file".into())}
 Ok(Stamp{identity:id(st),size:st.st_size as u64,mode:st.st_mode,uid:st.st_uid,links:st.st_nlink as u64,mtime:(st.st_mtime as i64,st.st_mtime_nsec as i64),ctime:(st.st_ctime as i64,st.st_ctime_nsec as i64)})
}
struct Store{dir:Anchor}
#[derive(Debug)]
struct Update{registry:Registry,remaining_slots:usize,warning:Option<String>}
impl Store{
 fn open(app_config:&Path)->Result<Self>{
  if !strict_path(app_config){return Err("Invalid application config directory".into())}
  // Only trusted OS app_config_dir + fixed private child; no renderer path.
  // Pin and validate app-config itself before creating the registry child.
  let base=Anchor::open(app_config,true)?;
  base.verify()?;
  Self::check_config_root(base.last()?)?;
  match fs::mkdirat(base.last()?,REGISTRY_DIR,Mode::RUSR|Mode::WUSR|Mode::XUSR){Ok(())|Err(Errno::EXIST)=>{},Err(e)=>return Err(ioerr(e))}
  let dir=Anchor::open(&app_config.join(REGISTRY_DIR),false)?;
  if dir.chain.len()!=base.chain.len()+1||dir.chain.iter().zip(&base.chain).any(|(a,b)|a.1!=b.1){return Err("Application config directory changed".into())}
  let store=Self{dir};store.verify_private()?;Ok(store)
 }
 fn check_config_root(fd:&File)->Result<()>{
  let st=fs::fstat(fd).map_err(ioerr)?;
  if FileType::from_raw_mode(st.st_mode)!=FileType::Directory||!owned(&st)||st.st_mode&0o022!=0{return Err("Application config directory must be owner controlled".into())}Ok(())
 }
 fn check_private_dir(fd:&File)->Result<()>{
  let st=fs::fstat(fd).map_err(ioerr)?;
  if FileType::from_raw_mode(st.st_mode)!=FileType::Directory||!owned(&st)||st.st_mode&0o077!=0{return Err("Virtual folder registry requires a private owner-only directory".into())}Ok(())
 }
 fn config_anchor(&self)->Result<&(Arc<File>,(u64,u64))>{
  self.dir.chain.get(self.dir.chain.len().checked_sub(2).ok_or("Registry config anchor unavailable")?).ok_or("Registry config anchor unavailable".into())
 }
 fn verify_private(&self)->Result<()>{
  // Metadata permission checks are repeated on held directories, not only
  // at creation. Reopening pathname chain verifies no ancestor substitution.
  let base=&self.config_anchor()?.0;
  Self::check_config_root(base)?;Self::check_private_dir(self.dir.last()?)?;
  self.dir.verify()?;
  Self::check_config_root(base)?;Self::check_private_dir(self.dir.last()?)?;
  Ok(())
 }
 fn ensure_alias_outside_config(&self,anchor:&Anchor)->Result<()>{
  self.verify_private()?;anchor.verify()?;
  if !owned(&fs::fstat(anchor.last()?).map_err(ioerr)?){return Err(denied())}
  let base_path=self.dir.path.parent().ok_or("Registry config path unavailable")?;
  let base_id=self.config_anchor()?.1;let registry_id=self.dir.identity()?;let selected_id=anchor.identity()?;
  // Both component-aware paths and directory identities: reject selecting
  // app config itself, its descendants or any ancestor through another name.
  if anchor.path.starts_with(base_path)||base_path.starts_with(&anchor.path)||
     self.dir.chain.iter().any(|entry|entry.1==selected_id)||
     anchor.chain.iter().any(|entry|entry.1==base_id||entry.1==registry_id){
   return Err("Virtual aliases cannot include application configuration or its ancestors".into())
  }
  self.verify_private()?;Ok(())
 }
 fn inventory(&self)->Result<(Vec<u64>,usize)>{
  self.verify_private()?;
  let readable=self.dir.readable()?;
  let entries=Dir::read_from(&readable).map_err(ioerr)?;
  let mut rev=Vec::new();let mut examined=0;
  for e in entries{
   examined+=1;if examined>MAX_CONFIG_ENTRIES{return Err("Virtual folder registry directory is too large".into())}
   let e=e.map_err(ioerr)?;let raw=e.file_name().to_bytes();
   if raw.starts_with(b"alias-"){
    let name=e.file_name().to_str().map_err(|_|"Invalid registry generation name")?;
    rev.push(generation(name).ok_or("Malformed registry generation name")?);
    if rev.len()>MAX_REVISIONS{return Err("Virtual folder registry has too many revisions".into())}
   }
  }
  rev.sort_unstable();self.verify_private()?;Ok((rev,examined))
 }
 #[cfg(test)]
 fn revisions(&self)->Result<Vec<u64>>{Ok(self.inventory()?.0)}
 fn read_record(&self,g:u64)->Result<(Registry,Stamp)>{
  self.verify_private()?;
  let leaf=leaf(g);
  let pinned=File::from(fs::openat(self.dir.last()?,leaf.as_str(),OFlags::PATH|OFlags::NOFOLLOW|OFlags::CLOEXEC,Mode::empty()).map_err(ioerr)?);
  let stamp=config_stamp(&fs::fstat(&pinned).map_err(ioerr)?)?;
  let proc=procfd()?;let no=pinned.as_raw_fd().to_string();
  let mut file=File::from(fs::openat(&proc,no.as_str(),OFlags::RDONLY|OFlags::NONBLOCK|OFlags::CLOEXEC,Mode::empty()).map_err(ioerr)?);
  if config_stamp(&fs::fstat(&file).map_err(ioerr)?)?!=stamp{return Err("Registry identity changed".into())}
  let mut bytes=vec![0;stamp.size as usize];file.read_exact(&mut bytes).map_err(ioerr)?;
  if config_stamp(&fs::fstat(&file).map_err(ioerr)?)?!=stamp||
     config_stamp(&fs::statat(self.dir.last()?,leaf.as_str(),AtFlags::SYMLINK_NOFOLLOW).map_err(ioerr)?)?!=stamp{return Err("Registry changed while reading".into())}
  self.verify_private()?;
  let r:Registry=serde_json::from_slice(&bytes).map_err(|_|"Malformed virtual folder registry")?;
  validate_registry(&r)?;if r.generation!=g{return Err("Registry generation mismatch".into())}Ok((r,stamp))
 }
 fn latest_with_budget(&self)->Result<(Registry,usize)>{
  let (revisions,examined)=self.inventory()?;
  let registry=if let Some(g)=revisions.last(){self.read_record(*g)?.0}else{Registry::default()};
  // Absolute generation bound also handles sparse legacy histories. Count
  // directory entries so unrelated files cannot silently consume detach slots.
  let slots=(MAX_REVISIONS-registry.generation as usize)
   .min(MAX_REVISIONS-revisions.len()).min(MAX_CONFIG_ENTRIES-examined);
  if slots<registry.records.len(){return Err("Registry history cannot reserve every detach; aliases are inactive until manual review".into())}
  self.verify_private()?;Ok((registry,slots))
 }
 fn latest(&self)->Result<Registry>{Ok(self.latest_with_budget()?.0)}
 fn transition_budget(&self,expected:&Registry,next_count:usize)->Result<usize>{
  let (current,slots)=self.latest_with_budget()?;
  if current!=*expected{return Err("Registry changed; reopen virtual folders".into())}
  let after=slots.checked_sub(1).filter(|n|*n>=next_count)
    .ok_or("Registry history is full or reserved for detaching existing aliases; no files were removed")?;
  Ok(after)
 }
 fn update(&self,expected:&Registry,records:Vec<Record>,commit:impl FnOnce()->Result<()>)->Result<Update>{
  self.transition_budget(expected,records.len())?;
  let generation=expected.generation.checked_add(1).ok_or("Registry generation exhausted")?;
  let next=Registry{version:1,generation,records};validate_registry(&next)?;
  let bytes=serde_json::to_vec(&next).map_err(ioerr)?;
  if bytes.len()>MAX_CONFIG{return Err("Registry exceeds byte limit".into())}
  // Verified anonymous staging. Immutable next-generation name is atomically
  // linked without overwrite, so no pathname-rename race can replace data.
  let fd=fs::openat(self.dir.last()?,".",OFlags::TMPFILE|OFlags::RDWR|OFlags::CLOEXEC,Mode::RUSR|Mode::WUSR).map_err(|_|"Registry filesystem cannot safely publish anonymous files")?;
  let mut f=File::from(fd);f.write_all(&bytes).map_err(ioerr)?;f.sync_all().map_err(ioerr)?;f.seek(SeekFrom::Start(0)).map_err(ioerr)?;
  let mut check=Vec::new();(&mut f).take(MAX_CONFIG as u64+1).read_to_end(&mut check).map_err(ioerr)?;
  if check!=bytes{return Err("Registry staging verification failed".into())}
  let check_value:Registry=serde_json::from_slice(&check).map_err(ioerr)?;if check_value!=next{return Err("Registry round-trip validation failed".into())}
  let proc=procfd()?;let no=f.as_raw_fd().to_string();let held=File::from(fs::openat(&proc,no.as_str(),OFlags::PATH|OFlags::CLOEXEC,Mode::empty()).map_err(ioerr)?);
  if id_file(&held)?!=id_file(&f)?{return Err("Registry staging descriptor changed".into())}
  self.transition_budget(expected,next.records.len())?;
  self.verify_private()?;commit()?;self.verify_private()?;
  let remaining_slots=self.transition_budget(expected,next.records.len())?;
  fs::linkat(&proc,no.as_str(),self.dir.last()?,leaf(generation).as_str(),AtFlags::SYMLINK_FOLLOW).map_err(|_|"Could not atomically publish new registry generation")?;
  drop(held);drop(f);
  // New mapping is visible. Never unlink any old generation: a pathname
  // identity check cannot bind a later unlink to the same inode. Retain the
  // explicitly bounded owner-only metadata history and fail closed at its cap.
  let mut warning=None;
  if self.verify_private().is_err(){return Ok(Update{registry:next,remaining_slots:0,warning:Some("Registry saved, but its original path or permissions changed; aliases are dormant".into())})}
  match self.dir.readable().and_then(|fd|fd.sync_all().map_err(ioerr)){Ok(())=>{},Err(_)=>warning=Some("Registry saved; directory sync not confirmed".into())}
  if self.verify_private().is_err(){return Ok(Update{registry:next,remaining_slots:0,warning:Some("Registry saved, but its configuration changed; aliases are dormant".into())})}
  Ok(Update{registry:next,remaining_slots,warning})
 }
}

#[derive(Clone,Debug,Serialize)]
#[serde(rename_all="camelCase")]
pub struct AliasView{pub id:String,pub name:String,pub active:bool}
#[derive(Debug,Serialize)]
#[serde(rename_all="camelCase")]
pub struct AliasList{pub aliases:Vec<AliasView>,pub can_attach:bool,pub warning:Option<String>}
pub struct PreparedAlias{record:Record,anchor:Anchor}
pub struct PreparedDetach{record:Record,generation:u64}
impl PreparedDetach{pub fn name(&self)->&str{&self.record.name}}
impl PreparedAlias{
 pub fn name(&self)->&str{&self.record.name}
 pub fn path(&self)->&str{&self.record.path}
}
fn bind(path:&Path)->Result<Anchor>{
 let anchor=Anchor::open(path,false)?;anchor.verify()?;
 let st=fs::fstat(anchor.last()?).map_err(ioerr)?;
 if !owned(&st){return Err("Choose a local folder owned by the current user".into())}Ok(anchor)
}
#[derive(Clone,Debug,Serialize)]
#[serde(rename_all="camelCase")]
pub struct FolderRow{pub index:u32,pub name:String,pub directory:bool,pub size_bytes:Option<u64>}
#[derive(Debug,Serialize)]
#[serde(rename_all="camelCase")]
pub struct FolderView{pub token:String,pub alias_id:String,pub depth:usize,pub current:String,pub rows:Vec<FolderRow>,pub partial:bool}
struct RowCap{name:CString,identity:(u64,u64),directory:bool}
struct View{alias_id:String,token:String,stack:Vec<Anchor>,caps:Vec<RowCap>}
fn safe_label(b:&[u8])->String{String::from_utf8_lossy(b).chars().map(|c|if unsafe_display(c){ '\u{fffd}' }else{c}).collect()}
fn read_rows(anchor:&Anchor)->Result<(Vec<FolderRow>,Vec<RowCap>,bool)>{
 let readable=anchor.readable()?;let entries=Dir::read_from(&readable).map_err(ioerr)?;
 let root_dev=anchor.identity()?.0;
 let mut records=Vec::new();let mut examined=0;let mut partial=false;
 for entry in entries{
  examined+=1;if examined>MAX_EXAMINED||records.len()>=MAX_ROWS{partial=true;break}
  let Ok(entry)=entry else{partial=true;continue};let name=entry.file_name();
  if matches!(name.to_bytes(),b"."|b".."){continue}
  let Ok(st)=fs::statat(anchor.last()?,name,AtFlags::SYMLINK_NOFOLLOW) else{partial=true;continue};
  let typ=FileType::from_raw_mode(st.st_mode);
  if !owned(&st)||st.st_dev as u64!=root_dev||!matches!(typ,FileType::Directory|FileType::RegularFile){continue}
  let cap=RowCap{name:name.to_owned(),identity:id(&st),directory:typ==FileType::Directory};
  let item=(safe_label(name.to_bytes()),cap,if typ==FileType::RegularFile{u64::try_from(st.st_size).ok()}else{None});
  records.push(item);
 }
 anchor.verify()?;
 records.sort_by(|a,b|(!a.1.directory,&a.0).cmp(&(!b.1.directory,&b.0)));
 let mut rows=Vec::new();let mut caps=Vec::new();
 for (i,(name,cap,size_bytes))in records.into_iter().enumerate(){rows.push(FolderRow{index:i as u32,name,directory:cap.directory,size_bytes});caps.push(cap)}
 Ok((rows,caps,partial))
}

pub struct AliasManager{store:Store,registry:Registry,remaining_slots:usize,active:BTreeMap<String,Anchor>,view:Option<View>,warning:Option<String>}
impl AliasManager{
 pub fn open(app_config:&Path)->Result<Self>{let store=Store::open(app_config)?;let (registry,remaining_slots)=store.latest_with_budget()?;Ok(Self{store,registry,remaining_slots,active:BTreeMap::new(),view:None,warning:None})}
 fn refresh(&mut self)->Result<()>{
  match self.store.latest_with_budget(){
   Ok((r,slots)) if r==self.registry=>{self.remaining_slots=slots;Ok(())},
   Ok((r,_)) if r.generation<=self.registry.generation=>{self.remaining_slots=0;self.active.clear();self.view=None;Err("Registry rollback or changed immutable generation; reopen only after review".into())},
   Ok((r,slots))=>{self.registry=r;self.remaining_slots=slots;self.active.clear();self.view=None;Ok(())},
   Err(e)=>{self.remaining_slots=0;self.active.clear();self.view=None;Err(e)}
  }
 }
 fn can_attach(&self)->bool{self.registry.records.len()<MAX_ALIASES&&self.remaining_slots>=self.registry.records.len()+2}
 fn list_inner(&self)->AliasList{AliasList{aliases:self.registry.records.iter().map(|r|AliasView{id:r.id.clone(),name:r.name.clone(),active:self.active.contains_key(&r.id)}).collect(),can_attach:self.can_attach(),warning:self.warning.clone()}}
 pub fn list(&mut self)->Result<AliasList>{
  self.refresh()?;let store=&self.store;self.active.retain(|_,a|store.ensure_alias_outside_config(a).is_ok());
  if self.view.as_ref().is_some_and(|v|!self.active.contains_key(&v.alias_id)){self.view=None}
  self.refresh()?;Ok(self.list_inner())
 }
 pub fn prepare_attach(&mut self,name:&str,path:&Path)->Result<PreparedAlias>{
  self.refresh()?;if !valid_name(name)||self.registry.records.len()>=MAX_ALIASES{return Err("Invalid alias name or alias limit reached".into())}
  if !self.can_attach(){return Err("Registry history is full or reserved for detaching existing aliases".into())}
  let anchor=bind(path)?;self.store.ensure_alias_outside_config(&anchor)?;
  let path=path.to_str().ok_or("Alias folder path must be valid UTF-8")?.to_owned();
  if self.registry.records.iter().any(|r|r.name.to_lowercase()==name.to_lowercase()||r.path==path){return Err("Alias name or folder already exists".into())}
  let record=Record{id:random_id()?,name:name.to_owned(),path,identity:anchor.identity()?};
  Ok(PreparedAlias{record,anchor})
 }
 pub fn attach(&mut self,prepared:PreparedAlias,commit:impl FnOnce()->Result<()>)->Result<AliasList>{
  self.refresh()?;self.store.ensure_alias_outside_config(&prepared.anchor)?;
  if !self.can_attach(){return Err("Registry history is full or reserved for detaching existing aliases".into())}
  let mut records=self.registry.records.clone();records.push(prepared.record.clone());
  let store=&self.store;let anchor=&prepared.anchor;
  let update=store.update(&self.registry,records,||{store.ensure_alias_outside_config(anchor)?;commit()?;store.ensure_alias_outside_config(anchor)})?;
  self.registry=update.registry;self.remaining_slots=update.remaining_slots;self.warning=update.warning;
  if self.store.ensure_alias_outside_config(&prepared.anchor).is_ok(){
   self.active.insert(prepared.record.id,prepared.anchor);
  }else{
   self.remaining_slots=0;self.active.clear();self.view=None;
   self.warning=Some("Alias saved but its folder or configuration changed; reconnect using the native picker".into());
  }
  Ok(self.list_inner())
 }
 pub fn prepare_detach(&mut self,id:&str)->Result<PreparedDetach>{self.refresh()?;let record=self.registry.records.iter().find(|r|r.id==id&&valid_id(id)).cloned().ok_or("Alias not found")?;Ok(PreparedDetach{record,generation:self.registry.generation})}
 pub fn reconnect_name(&mut self,id:&str)->Result<String>{self.refresh()?;self.registry.records.iter().find(|r|r.id==id&&valid_id(id)).map(|r|r.name.clone()).ok_or("Alias not found".into())}
 pub fn prepare_reconnect(&mut self,id:&str,path:&Path)->Result<PreparedAlias>{
  self.refresh()?;let record=self.registry.records.iter().find(|r|r.id==id&&valid_id(id)).cloned().ok_or("Alias not found")?;
  let anchor=bind(path)?;self.store.ensure_alias_outside_config(&anchor)?;
  if path.to_str()!=Some(record.path.as_str())||anchor.identity()?!=record.identity{return Err("Selected folder differs from saved alias; detach and select a new folder instead".into())}
  Ok(PreparedAlias{record,anchor})
 }
 pub fn reconnect(&mut self,prepared:PreparedAlias)->Result<AliasList>{
  self.refresh()?;self.store.ensure_alias_outside_config(&prepared.anchor)?;
  if !self.registry.records.contains(&prepared.record){return Err("Alias changed; reconfirm".into())}
  self.active.insert(prepared.record.id,prepared.anchor);Ok(self.list_inner())
 }
 pub fn detach(&mut self,prepared:PreparedDetach,commit:impl FnOnce()->Result<()>)->Result<AliasList>{
  self.refresh()?;if self.registry.generation!=prepared.generation||!self.registry.records.contains(&prepared.record){return Err("Alias changed; reconfirm detach".into())}
  let id=&prepared.record.id;let mut records=self.registry.records.clone();records.retain(|r|&r.id!=id);
  let update=self.store.update(&self.registry,records,commit)?;
  self.registry=update.registry;self.remaining_slots=update.remaining_slots;self.warning=update.warning;self.active.remove(id);
  if self.store.verify_private().is_err(){self.remaining_slots=0;self.active.clear();self.view=None}
  if self.view.as_ref().is_some_and(|v|&v.alias_id==id){self.view=None}
  Ok(self.list_inner())
 }
 fn render(&mut self,mut v:View)->Result<FolderView>{
  let anchor=v.stack.last().ok_or_else(denied)?;
  self.store.ensure_alias_outside_config(anchor)?;
  let (rows,caps,partial)=read_rows(anchor)?;
  self.store.ensure_alias_outside_config(anchor)?;
  // A concurrent detach/update during enumeration invalidates this view.
  if self.store.latest()?!=self.registry {
   self.refresh()?;
   return Err("Virtual folder registry changed while reading; reopen the alias".into())
  }
  let current=if v.stack.len()==1{self.registry.records.iter().find(|r|r.id==v.alias_id).ok_or("Alias not found")?.name.clone()}else{safe_label(anchor.path.file_name().ok_or_else(denied)?.as_bytes())};
  v.token=random_id()?;v.caps=caps;
  let result=FolderView{token:v.token.clone(),alias_id:v.alias_id.clone(),depth:v.stack.len()-1,current,rows,partial};
  self.view=Some(v);Ok(result)
 }
 pub fn root(&mut self,id:&str)->Result<FolderView>{
  self.refresh()?;self.view=None;
  let anchor=self.active.get(id).filter(|_|valid_id(id)).ok_or("Reconnect the alias using the native picker")?;
  self.store.ensure_alias_outside_config(anchor)?;let root=anchor.clone_held()?;
  self.render(View{alias_id:id.to_owned(),token:String::new(),stack:vec![root],caps:Vec::new()})
 }
 fn take_view(&mut self,token:&str)->Result<View>{
  self.refresh()?;
  if !valid_id(token)||!self.view.as_ref().is_some_and(|v|v.token==token){return Err("Directory view expired".into())}
  let v=self.view.take().ok_or("Directory view expired")?;
  if !self.active.contains_key(&v.alias_id){return Err("Reconnect the alias".into())};Ok(v)
 }
 pub fn child(&mut self,token:&str,index:u32)->Result<FolderView>{
  let mut v=self.take_view(token)?;
  if v.stack.len()>MAX_DEPTH{return Err("Virtual folder depth limit".into())}
  let cap=v.caps.get(index as usize).filter(|c|c.directory).ok_or("Choose a visible subfolder")?;
  let child=v.stack.last().ok_or_else(denied)?.child(&cap.name,cap.identity)?;
  v.stack.push(child);self.render(v)
 }
 pub fn up(&mut self,token:&str)->Result<FolderView>{
  let mut v=self.take_view(token)?;if v.stack.len()>1{v.stack.pop();}self.render(v)
 }
}

#[cfg(test)]
mod tests{
 use super::*;
 fn setup()->(tempfile::TempDir,PathBuf,PathBuf){
  let d=tempfile::tempdir().unwrap();let root=d.path().canonicalize().unwrap();let config=root.join("app-config");let folder=root.join("selected");
  std::fs::create_dir(&folder).unwrap();(d,config,folder)
 }
 #[test]fn persisted_alias_dormant_reconfirm_browse_and_detach_source_unchanged(){
  let (_d,config,folder)=setup();std::fs::create_dir(folder.join("child")).unwrap();std::fs::write(folder.join("file.txt"),b"synthetic immutable").unwrap();std::fs::write(folder.join("child/inside.txt"),b"nested").unwrap();
  std::os::unix::fs::symlink(&folder,folder.join("alias-link")).unwrap();
  let mut m=AliasManager::open(&config).unwrap();assert!(m.list().unwrap().aliases.is_empty());
  let prepared=m.prepare_attach("My folder",&folder).unwrap();let id=m.attach(prepared,||Ok(())).unwrap().aliases[0].id.clone();
  let view=m.root(&id).unwrap();assert!(view.rows.iter().any(|r|r.name=="file.txt"&&!r.directory));assert!(!view.rows.iter().any(|r|r.name=="alias-link"));
  let child=view.rows.iter().find(|r|r.name=="child").unwrap().index;let old_token=view.token.clone();
  let nested=m.child(&view.token,child).unwrap();assert_eq!(nested.depth,1);assert!(nested.rows.iter().any(|r|r.name=="inside.txt"));
  assert!(m.child(&old_token,child).is_err());let root=m.up(&nested.token).unwrap();assert_eq!(root.depth,0);
  drop(m);let mut m=AliasManager::open(&config).unwrap();assert!(!m.list().unwrap().aliases[0].active);assert!(m.root(&id).is_err());
  let picked=m.prepare_reconnect(&id,&folder).unwrap();assert!(m.reconnect(picked).unwrap().aliases[0].active);
  let detach=m.prepare_detach(&id).unwrap();assert!(m.detach(detach,||Ok(())).unwrap().aliases.is_empty());
  assert_eq!(std::fs::read(folder.join("file.txt")).unwrap(),b"synthetic immutable");assert_eq!(std::fs::read(folder.join("child/inside.txt")).unwrap(),b"nested");
  assert!(AliasManager::open(&config).unwrap().list().unwrap().aliases.is_empty());
 }
 #[test]fn changed_selected_identity_and_sibling_path_rejected(){
  let (_d,config,folder)=setup();let mut m=AliasManager::open(&config).unwrap();
  let p=m.prepare_attach("Folder",&folder).unwrap();let id=m.attach(p,||Ok(())).unwrap().aliases[0].id.clone();
  let sibling=folder.with_file_name("other");std::fs::create_dir(&sibling).unwrap();assert!(m.prepare_reconnect(&id,&sibling).is_err());
  let moved=folder.with_file_name("moved");std::fs::rename(&folder,&moved).unwrap();std::fs::create_dir(&folder).unwrap();
  assert!(m.root(&id).is_err());assert!(m.prepare_reconnect(&id,&folder).is_err());assert!(!m.list().unwrap().aliases[0].active);
 }
 #[test]fn reject_poisoned_symlink_and_invalid_config_never_open_source(){
  let (_d,config,folder)=setup();let m=AliasManager::open(&config).unwrap();
  let store=config.join(REGISTRY_DIR);let external=folder.join("do-not-touch");std::fs::write(&external,b"secret fixture").unwrap();
  std::os::unix::fs::symlink(&external,store.join(leaf(1))).unwrap();
  assert!(m.store.latest().is_err());assert!(AliasManager::open(&config).is_err());assert_eq!(std::fs::read(&external).unwrap(),b"secret fixture");
  std::fs::remove_file(store.join(leaf(1))).unwrap();
  let body=br#"{"version":1,"generation":1,"records":[{"id":"invalid","name":"Bad","path":"/tmp/ignored","identity":[1,2]}]}"#;
  use std::os::unix::fs::OpenOptionsExt;
  let mut f=std::fs::OpenOptions::new().create_new(true).write(true).mode(0o600).open(store.join(leaf(1))).unwrap();f.write_all(body).unwrap();drop(f);
  assert!(AliasManager::open(&config).is_err());
 }
 #[test]fn detach_consent_binds_generation_and_registry_revision_count_stays_bounded(){
  let (_d,config,folder)=setup();let mut m=AliasManager::open(&config).unwrap();
  for i in 0..8{
   let p=m.prepare_attach(&format!("Folder {i}"),&folder).unwrap();let id=m.attach(p,||Ok(())).unwrap().aliases[0].id.clone();
   let detach=m.prepare_detach(&id).unwrap();m.detach(detach,||Ok(())).unwrap();
  }
  assert_eq!(m.store.revisions().unwrap().len(),16);
  let p=m.prepare_attach("Again",&folder).unwrap();let id=m.attach(p,||Ok(())).unwrap().aliases[0].id.clone();
  let pending=m.prepare_detach(&id).unwrap();let mut other=AliasManager::open(&config).unwrap();let d=other.prepare_detach(&id).unwrap();other.detach(d,||Ok(())).unwrap();
  assert!(m.detach(pending,||Ok(())).is_err());
 }
 #[test]fn no_publication_on_refused_gate_and_no_duplicate_names(){
  let (_d,config,folder)=setup();let mut m=AliasManager::open(&config).unwrap();
  assert!(m.prepare_attach("../bad",&folder).is_err());assert!(m.prepare_attach("bad\u{202e}",&folder).is_err());
  let p=m.prepare_attach("Folder",&folder).unwrap();assert!(m.attach(p,||Err("Cancelled".into())).is_err());assert!(m.store.revisions().unwrap().is_empty());
  let p=m.prepare_attach("Folder",&folder).unwrap();m.attach(p,||Ok(())).unwrap();
  let other=folder.with_file_name("other");std::fs::create_dir(&other).unwrap();assert!(m.prepare_attach("folder",&other).is_err());assert!(m.prepare_attach("Other",&folder).is_err());
 }
 #[test]fn bounded_rows_and_stale_child_token(){
  let (_d,config,folder)=setup();for i in 0..300{std::fs::write(folder.join(format!("file{i:03}")),b"x").unwrap();}
  let mut m=AliasManager::open(&config).unwrap();let p=m.prepare_attach("Folder",&folder).unwrap();let id=m.attach(p,||Ok(())).unwrap().aliases[0].id.clone();
  let view=m.root(&id).unwrap();assert!(view.partial);assert_eq!(view.rows.len(),MAX_ROWS);assert!(m.child(&view.token,99999).is_err());
 }
 #[test]fn concurrent_next_generation_never_overwrites_and_valid_poison_is_dormant(){
  let (_d,config,folder)=setup();let store=Store::open(&config).unwrap();let expected=store.latest().unwrap();
  let anchor=bind(&folder).unwrap();let record=Record{id:"00112233445566778899aabbccddeeff".into(),name:"Other writer".into(),path:folder.to_str().unwrap().into(),identity:anchor.identity().unwrap()};
  // Simulate another app instance winning the same immutable generation.
  let winner=record.clone();
  assert!(store.update(&expected,vec![],||{store.update(&expected,vec![winner.clone()],||Ok(())).unwrap();Ok(())}).is_err());
  assert_eq!(store.latest().unwrap().records,vec![record.clone()]);assert_eq!(store.revisions().unwrap().len(),1);
  // Even a structurally valid but externally inserted mapping is never active.
  let mut m=AliasManager::open(&config).unwrap();assert!(!m.list().unwrap().aliases[0].active);assert!(m.root(&record.id).is_err());
 }
 #[test]fn parent_replacement_at_commit_and_hardlinked_config_fail_closed(){
  let (_d,config,folder)=setup();let store=Store::open(&config).unwrap();let expected=store.latest().unwrap();
  let dir=config.join(REGISTRY_DIR);let moved=config.join("old-registry");
  assert!(store.update(&expected,vec![],||{std::fs::rename(&dir,&moved).unwrap();std::fs::create_dir(&dir).unwrap();Ok(())}).is_err());
  assert!(!moved.join(leaf(1)).exists());assert!(!dir.join(leaf(1)).exists());
  use std::os::unix::fs::{OpenOptionsExt,PermissionsExt};
  std::fs::set_permissions(&dir,std::fs::Permissions::from_mode(0o700)).unwrap();
  let source=folder.join("fixture.json");let mut f=std::fs::OpenOptions::new().create_new(true).write(true).mode(0o600).open(&source).unwrap();f.write_all(br#"{"version":1,"generation":1,"records":[]}"#).unwrap();drop(f);
  std::fs::hard_link(&source,dir.join(leaf(1))).unwrap();
  assert!(AliasManager::open(&config).is_err());assert!(std::fs::read(&source).unwrap().starts_with(b"{"));
 }

 #[test]fn removed_latest_generation_rolls_back_no_active_access(){
  let (_d,config,folder)=setup();let mut m=AliasManager::open(&config).unwrap();
  let selected=m.prepare_attach("Folder",&folder).unwrap();let id=m.attach(selected,||Ok(())).unwrap().aliases[0].id.clone();
  let prepared=m.prepare_detach(&id).unwrap();m.detach(prepared,||Ok(())).unwrap();
  std::fs::remove_file(config.join(REGISTRY_DIR).join(leaf(2))).unwrap();
  assert!(m.list().is_err());assert!(m.root(&id).is_err());
  // Restart may see earlier valid metadata, but never activates any alias.
  let mut restarted=AliasManager::open(&config).unwrap();assert!(!restarted.list().unwrap().aliases[0].active);
 }

 #[test]fn registry_permission_drift_revokes_and_never_publishes(){
  use std::os::unix::fs::PermissionsExt;
  let (_d,config,folder)=setup();
  let mut m=AliasManager::open(&config).unwrap();
  let p=m.prepare_attach("Folder",&folder).unwrap();
  let id=m.attach(p,||Ok(())).unwrap().aliases[0].id.clone();
  let other=folder.with_file_name("other");std::fs::create_dir(&other).unwrap();
  let pending=m.prepare_attach("Other",&other).unwrap();
  let store=config.join(REGISTRY_DIR);
  std::fs::set_permissions(&store,std::fs::Permissions::from_mode(0o777)).unwrap();
  assert!(m.list().is_err());assert!(m.root(&id).is_err());
  assert!(m.attach(pending,||Ok(())).is_err());
  assert!(!store.join(leaf(2)).exists());
  std::fs::set_permissions(&store,std::fs::Permissions::from_mode(0o700)).unwrap();
  assert!(!m.list().unwrap().aliases[0].active);
 }
 #[test]fn registry_and_config_ancestry_never_alias_sources(){
  let (d,config,folder)=setup();let mut m=AliasManager::open(&config).unwrap();
  let store=config.join(REGISTRY_DIR);let nested=store.join("nested");std::fs::create_dir(&nested).unwrap();
  for forbidden in [d.path().canonicalize().unwrap(),config.clone(),store.clone(),nested] {
   assert!(m.prepare_attach("Forbidden",&forbidden).is_err(),"config overlap: {forbidden:?}");
  }
  let p=m.prepare_attach("Allowed",&folder).unwrap();m.attach(p,||Ok(())).unwrap();
  assert_eq!(m.list().unwrap().aliases.len(),1);
 }
 #[test]fn source_replacement_during_commit_gate_refuses_publication(){
  let (_d,config,folder)=setup();let mut m=AliasManager::open(&config).unwrap();
  std::fs::write(folder.join("fixture"),b"keep source").unwrap();
  let prepared=m.prepare_attach("Folder",&folder).unwrap();
  let moved=folder.with_file_name("moved");
  assert!(m.attach(prepared,||{
   std::fs::rename(&folder,&moved).unwrap();std::fs::create_dir(&folder).unwrap();Ok(())
  }).is_err());
  assert!(!config.join(REGISTRY_DIR).join(leaf(1)).exists());
  assert_eq!(std::fs::read(moved.join("fixture")).unwrap(),b"keep source");
 }
 #[test]fn append_only_never_unlinks_existing_registry_generations(){
  let (_d,config,folder)=setup();let mut m=AliasManager::open(&config).unwrap();
  let p=m.prepare_attach("Folder",&folder).unwrap();let id=m.attach(p,||Ok(())).unwrap().aliases[0].id.clone();
  let first=config.join(REGISTRY_DIR).join(leaf(1));let first_bytes=std::fs::read(&first).unwrap();
  let detach=m.prepare_detach(&id).unwrap();m.detach(detach,||Ok(())).unwrap();
  let p=m.prepare_attach("Again",&folder).unwrap();m.attach(p,||Ok(())).unwrap();
  assert_eq!(std::fs::read(&first).unwrap(),first_bytes);
  assert_eq!(m.store.revisions().unwrap(),vec![1,2,3]);
 }

 #[test]fn config_permissions_checked_before_creation_and_after_commit_gate(){
  use std::os::unix::fs::PermissionsExt;
  let (_d,config,folder)=setup();
  std::fs::create_dir(&config).unwrap();
  std::fs::set_permissions(&config,std::fs::Permissions::from_mode(0o777)).unwrap();
  assert!(AliasManager::open(&config).is_err());
  assert!(!config.join(REGISTRY_DIR).exists());
  std::fs::set_permissions(&config,std::fs::Permissions::from_mode(0o700)).unwrap();
  let mut m=AliasManager::open(&config).unwrap();
  for changed in [config.clone(),config.join(REGISTRY_DIR)] {
   let p=m.prepare_attach("Folder",&folder).unwrap();
   assert!(m.attach(p,||{
    std::fs::set_permissions(&changed,std::fs::Permissions::from_mode(0o777)).unwrap();Ok(())
   }).is_err());
   assert!(!config.join(REGISTRY_DIR).join(leaf(1)).exists());
   std::fs::set_permissions(&changed,std::fs::Permissions::from_mode(0o700)).unwrap();
  }
  assert!(m.list().unwrap().aliases.is_empty());
 }
 #[test]fn poisoned_config_overlap_metadata_never_activates_and_old_view_revoked(){
  let (_d,config,folder)=setup();let store=Store::open(&config).unwrap();
  let registry_path=config.join(REGISTRY_DIR);
  let r=Record{id:"00112233445566778899aabbccddeeff".into(),name:"Poison".into(),path:registry_path.to_str().unwrap().into(),identity:store.dir.identity().unwrap()};
  store.update(&Registry::default(),vec![r.clone()],||Ok(())).unwrap();
  let mut m=AliasManager::open(&config).unwrap();
  assert!(!m.list().unwrap().aliases[0].active);
  assert!(m.prepare_reconnect(&r.id,&registry_path).is_err());
  let p=m.prepare_attach("Allowed",&folder).unwrap();let id=m.attach(p,||Ok(())).unwrap().aliases.iter().find(|r|r.name=="Allowed").unwrap().id.clone();
  std::fs::create_dir(folder.join("child")).unwrap();
  let root=m.root(&id).unwrap();let child=root.rows.iter().find(|r|r.name=="child").unwrap().index;
  use std::os::unix::fs::PermissionsExt;
  std::fs::set_permissions(&registry_path,std::fs::Permissions::from_mode(0o777)).unwrap();
  assert!(m.child(&root.token,child).is_err());
  std::fs::set_permissions(&registry_path,std::fs::Permissions::from_mode(0o700)).unwrap();
  assert!(m.child(&root.token,child).is_err());assert!(m.root(&id).is_err());
 }
 #[test]fn at_capacity_no_publication_or_unlink_of_retained_generations(){
  use std::os::unix::fs::OpenOptionsExt;
  let (_d,config,_folder)=setup();let store=Store::open(&config).unwrap();let dir=config.join(REGISTRY_DIR);
  for n in 1..=MAX_REVISIONS as u64 {
   let r=Registry{version:1,generation:n,records:vec![]};
   let mut f=std::fs::OpenOptions::new().create_new(true).write(true).mode(0o600).open(dir.join(leaf(n))).unwrap();
   f.write_all(&serde_json::to_vec(&r).unwrap()).unwrap();
  }
  let latest=store.latest().unwrap();let first=std::fs::read(dir.join(leaf(1))).unwrap();
  let gate=std::cell::Cell::new(false);
  assert!(store.update(&latest,vec![],||{gate.set(true);Ok(())}).is_err());
  assert!(!gate.get());assert_eq!(store.revisions().unwrap().len(),MAX_REVISIONS);
  assert_eq!(std::fs::read(dir.join(leaf(1))).unwrap(),first);
  assert!(!dir.join(leaf(MAX_REVISIONS as u64+1)).exists());
 }

 #[test]fn history_budget_reserves_one_detach_per_persisted_alias(){
  use std::os::unix::fs::OpenOptionsExt;
  let (_d,config,folder)=setup();let store=Store::open(&config).unwrap();let dir=config.join(REGISTRY_DIR);
  for n in 1..=MAX_REVISIONS as u64-4 {
   let r=Registry{version:1,generation:n,records:vec![]};
   let mut f=std::fs::OpenOptions::new().create_new(true).write(true).mode(0o600).open(dir.join(leaf(n))).unwrap();
   f.write_all(&serde_json::to_vec(&r).unwrap()).unwrap();
  }
  std::fs::write(folder.join("fixture"),b"preserve").unwrap();
  let second=folder.with_file_name("second");std::fs::create_dir(&second).unwrap();
  let third=folder.with_file_name("third");std::fs::create_dir(&third).unwrap();
  let mut m=AliasManager::open(&config).unwrap();
  let p=m.prepare_attach("First",&folder).unwrap();m.attach(p,||Ok(())).unwrap();
  let p=m.prepare_attach("Second",&second).unwrap();m.attach(p,||Ok(())).unwrap();
  // Another create must stop before it takes even one of the two slots
  // reserved for disconnecting the two persisted aliases (including dormant).
  assert!(m.prepare_attach("Third",&third).is_err());
  assert_eq!(store.revisions().unwrap().len(),MAX_REVISIONS-2);
  drop(m);let mut m=AliasManager::open(&config).unwrap();
  let all=m.list().unwrap().aliases;assert_eq!(all.len(),2);assert!(all.iter().all(|r|!r.active));
  for r in all{let p=m.prepare_detach(&r.id).unwrap();m.detach(p,||Ok(())).unwrap();}
  let empty=m.list().unwrap();assert!(empty.aliases.is_empty());assert!(!empty.can_attach);assert_eq!(store.revisions().unwrap().len(),MAX_REVISIONS);
  assert!(m.prepare_attach("No new",&third).is_err());
  assert_eq!(std::fs::read(folder.join("fixture")).unwrap(),b"preserve");
  assert!(dir.join(leaf(1)).exists());
 }
 #[test]fn exhausted_old_or_poisoned_nonempty_registry_stays_inactive(){
  use std::os::unix::fs::OpenOptionsExt;
  let (_d,config,folder)=setup();let store=Store::open(&config).unwrap();let dir=config.join(REGISTRY_DIR);
  let r=Record{id:"00112233445566778899aabbccddeeff".into(),name:"Dormant".into(),path:folder.to_str().unwrap().into(),identity:bind(&folder).unwrap().identity().unwrap()};
  for n in 1..=MAX_REVISIONS as u64 {
   let records=if n==MAX_REVISIONS as u64{vec![r.clone()]}else{vec![]};
   let reg=Registry{version:1,generation:n,records};
   let mut f=std::fs::OpenOptions::new().create_new(true).write(true).mode(0o600).open(dir.join(leaf(n))).unwrap();
   f.write_all(&serde_json::to_vec(&reg).unwrap()).unwrap();
  }
  assert!(store.latest().is_err());assert!(AliasManager::open(&config).is_err());
  assert_eq!(store.revisions().unwrap().len(),MAX_REVISIONS);
 }

 #[test]fn sparse_generation_508_allows_one_attach_then_reserves_three_detaches(){
  use std::os::unix::fs::OpenOptionsExt;
  let (_d,config,folder)=setup();let store=Store::open(&config).unwrap();let dir=config.join(REGISTRY_DIR);
  let second=folder.with_file_name("second");let third=folder.with_file_name("third");let fourth=folder.with_file_name("fourth");
  for f in [&second,&third,&fourth]{std::fs::create_dir(f).unwrap();}
  let records=[(&folder,"First","00112233445566778899aabbccddeeff"),(&second,"Second","11112233445566778899aabbccddeeff")].into_iter().map(|(f,name,id)|Record{id:id.into(),name:name.into(),path:f.to_str().unwrap().into(),identity:bind(f).unwrap().identity().unwrap()}).collect();
  let reg=Registry{version:1,generation:508,records};
  let prior=serde_json::to_vec(&reg).unwrap();let mut f=std::fs::OpenOptions::new().create_new(true).write(true).mode(0o600).open(dir.join(leaf(508))).unwrap();f.write_all(&prior).unwrap();drop(f);
  let mut m=AliasManager::open(&config).unwrap();assert!(m.list().unwrap().can_attach);
  let mut other=AliasManager::open(&config).unwrap();let stale=other.prepare_attach("Fourth",&fourth).unwrap();
  let p=m.prepare_attach("Third",&third).unwrap();let state=m.attach(p,||Ok(())).unwrap();assert!(!state.can_attach);assert_eq!(state.aliases.len(),3);
  assert!(m.prepare_attach("Fourth",&fourth).is_err());
  let gate=std::cell::Cell::new(false);
  assert!(other.attach(stale,||{gate.set(true);Ok(())}).is_err());assert!(!gate.get());
  assert_eq!(store.latest().unwrap().generation,509);
  for r in state.aliases {let p=m.prepare_detach(&r.id).unwrap();let state=m.detach(p,||Ok(())).unwrap();assert!(!state.can_attach);}
  assert_eq!(store.latest().unwrap().generation,512);
  assert!(m.list().unwrap().aliases.is_empty());assert!(!m.list().unwrap().can_attach);
  assert_eq!(store.revisions().unwrap(),vec![508,509,510,511,512]);assert_eq!(std::fs::read(dir.join(leaf(508))).unwrap(),prior);
 }
 #[test]fn unrelated_entry_budget_does_not_consume_reserved_disconnects(){
  use std::os::unix::fs::OpenOptionsExt;
  let (_d,config,folder)=setup();let store=Store::open(&config).unwrap();let dir=config.join(REGISTRY_DIR);
  let mut m=AliasManager::open(&config).unwrap();let p=m.prepare_attach("First",&folder).unwrap();let id=m.attach(p,||Ok(())).unwrap().aliases[0].id.clone();
  let other=folder.with_file_name("second");std::fs::create_dir(&other).unwrap();
  let count=store.inventory().unwrap().1;
  for n in 0..MAX_CONFIG_ENTRIES-count-1 {
   let mut f=std::fs::OpenOptions::new().create_new(true).write(true).mode(0o600).open(dir.join(format!("unrelated-{n:03}"))).unwrap();
   f.write_all(b"unchanged").unwrap();
  }
  assert_eq!(store.inventory().unwrap().1,MAX_CONFIG_ENTRIES-1);
  assert!(!m.list().unwrap().can_attach);assert!(m.prepare_attach("Second",&other).is_err());
  let p=m.prepare_detach(&id).unwrap();let state=m.detach(p,||Ok(())).unwrap();assert!(state.aliases.is_empty());assert!(!state.can_attach);
  assert_eq!(store.inventory().unwrap().1,MAX_CONFIG_ENTRIES);assert_eq!(std::fs::read(dir.join("unrelated-000")).unwrap(),b"unchanged");
 }

}
