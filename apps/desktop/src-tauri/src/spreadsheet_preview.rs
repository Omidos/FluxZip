//! Conventional XLSX cell-value preview of xl/worksheets/sheet1.xml only.
//! No workbook relationships, external links, formula evaluation, styles,
//! date conversion, macros, Office process, network or filesystem extraction.
//! See Microsoft Learn Working with sheets / shared string table / formulas.
//! Same bounded selected ZIP snapshot and UTF-8 quick-xml parser as DOCX.
use super::office_preview::{check,legal,walk_xml,XmlVisit as Visit,XML_LIMIT,TEXT_LIMIT};
use fluxzip_core::{ArchiveError,CancelToken,Result};
use quick_xml::{events::BytesStart,name::ResolveResult};
use std::collections::BTreeSet;

const NS:&str="http://schemas.openxmlformats.org/spreadsheetml/2006/main";
const STRICT_NS:&str="http://purl.oclc.org/ooxml/spreadsheetml/main";
const CELL_LIMIT:usize=4096;
const STRING_LIMIT:usize=8192;
const VALUE_LIMIT:usize=16*1024;
const SHEET:&str="xl/worksheets/sheet1.xml";
const STRINGS:&str="xl/sharedStrings.xml";
fn invalid()->ArchiveError{ArchiveError::InvalidInput("XLSX preview requires conventional bounded sheet1 and shared-string XML with explicit cell references".into())}
fn push(out:&mut String,text:&str,limit:usize)->Result<()>{
    if text.len()>limit.saturating_sub(out.len())||!text.chars().all(legal){return Err(invalid())}
    out.push_str(text);Ok(())
}
#[derive(Clone,Copy,PartialEq,Eq)]
enum Tag{Worksheet,Data,Row,Cell,Value,Formula,Inline,Strings,Item,Run,Text,Other}
use Tag::*;
fn tag(namespace:ResolveResult<'_>,node:&BytesStart<'_>)->Result<Tag>{
    let ours=match namespace{ResolveResult::Bound(n)=>matches!(n.as_ref(),NS|STRICT_NS),ResolveResult::Unbound=>false,ResolveResult::Unknown(_)=>return Err(invalid())};
    if !ours{return Ok(Other)}
    Ok(match node.local_name().as_ref(){
        "worksheet"=>Worksheet,"sheetData"=>Data,"row"=>Row,"c"=>Cell,"v"=>Value,
        "f"=>Formula,"is"=>Inline,"sst"=>Strings,"si"=>Item,"r"=>Run,"t"=>Text,_=>Other
    })
}
fn walk(bytes:&[u8],expected:Tag,cancel:&CancelToken,visit:impl FnMut(&[Tag],Visit<'_>)->Result<()>)->Result<()>{
    walk_xml(bytes,expected,cancel,tag,|tag|matches!(tag,Worksheet|Strings),|tag|matches!(tag,Value|Text),visit)
}
fn valid_ref(s:&str)->bool{
    let n=s.bytes().take_while(|b|b.is_ascii_uppercase()).count();
    if !(1..=3).contains(&n)||n==s.len(){return false}
    let col=s[..n].bytes().fold(0u32,|a,b|a*26+u32::from(b-b'A'+1));
    let row=&s[n..];
    col<=16384&&row.len()<=7&&!row.starts_with('0')&&row.bytes().all(|b|b.is_ascii_digit())&&row.parse::<u32>().is_ok_and(|r|(1..=1_048_576).contains(&r))
}
#[derive(Default)]
struct CellRecord{reference:String,kind:String,value:String,inline:String,formula:bool,has_value:bool,has_inline:bool}
fn cell(node:&BytesStart<'_>)->Result<CellRecord>{
    let mut c=CellRecord{kind:"n".into(),..Default::default()};
    for attr in node.attributes(){
        let a=attr.map_err(|_|invalid())?;
        if matches!(a.key.as_ref(),"r"|"t"){
            let raw=a.value.as_ref();
            if a.key.as_ref()=="r"{if !valid_ref(raw){return Err(invalid())}c.reference=raw.into()}
            else{if !matches!(raw,"n"|"s"|"inlineStr"|"str"|"b"|"e"|"d"){return Err(invalid())}c.kind=raw.into()}
        }
    }
    if c.reference.is_empty(){return Err(invalid())}Ok(c)
}
fn parse_sheet(bytes:&[u8],cancel:&CancelToken)->Result<Vec<CellRecord>>{
    let mut records=Vec::new();let mut seen=BTreeSet::new();let mut current=None::<CellRecord>;let mut data_seen=false;
    walk(bytes,Worksheet,cancel,|path,event|{
        match (path,event){
            ([Worksheet,Data],Visit::Start(_))=>{if data_seen{return Err(invalid())}data_seen=true;}
            ([Worksheet,Data,Row,Cell],Visit::Start(node))=>{
                if records.len()>=CELL_LIMIT||current.is_some(){return Err(invalid())}
                let c=cell(node)?;if !seen.insert(c.reference.clone()){return Err(invalid())}current=Some(c);
            }
            ([Worksheet,Data,Row,Cell,Value],Visit::Start(_))=>{let c=current.as_mut().ok_or_else(invalid)?;if c.has_value{return Err(invalid())}c.has_value=true;}
            ([Worksheet,Data,Row,Cell,Formula],Visit::Start(_))=>{let c=current.as_mut().ok_or_else(invalid)?;if c.formula{return Err(invalid())}c.formula=true;}
            ([Worksheet,Data,Row,Cell,Inline],Visit::Start(_))=>{let c=current.as_mut().ok_or_else(invalid)?;if c.has_inline{return Err(invalid())}c.has_inline=true;}
            ([Worksheet,Data,Row,Cell,Value],Visit::Content(t))=>push(&mut current.as_mut().ok_or_else(invalid)?.value,t,VALUE_LIMIT)?,
            ([Worksheet,Data,Row,Cell,Inline,Text]|[Worksheet,Data,Row,Cell,Inline,Run,Text],Visit::Content(t))=>push(&mut current.as_mut().ok_or_else(invalid)?.inline,t,VALUE_LIMIT)?,
            ([Worksheet,Data,Row,Cell],Visit::End)=>{
                let c=current.take().ok_or_else(invalid)?;
                if (c.kind=="inlineStr"&&c.has_value)||(c.kind!="inlineStr"&&c.has_inline){return Err(invalid())}
                records.push(c);
            }
            _=>{}
        }Ok(())
    })?;
    if current.is_some()||!data_seen{return Err(invalid())}Ok(records)
}
fn parse_strings(bytes:&[u8],cancel:&CancelToken)->Result<Vec<String>>{
    let mut strings=Vec::new();let mut current=None::<String>;let mut total=0usize;
    walk(bytes,Strings,cancel,|path,event|{
        match (path,event){
            ([Strings,Item],Visit::Start(_))=>{if strings.len()>=STRING_LIMIT||current.is_some(){return Err(invalid())}current=Some(String::new());}
            ([Strings,Item,Text]|[Strings,Item,Run,Text],Visit::Content(t))=>{
                if t.len()>TEXT_LIMIT.saturating_sub(total){return Err(invalid())}
                total+=t.len();push(current.as_mut().ok_or_else(invalid)?,t,VALUE_LIMIT)?;
            }
            ([Strings,Item],Visit::End)=>strings.push(current.take().ok_or_else(invalid)?),
            _=>{}
        }Ok(())
    })?;
    if current.is_some(){return Err(invalid())}Ok(strings)
}
fn values(cells:Vec<CellRecord>,strings:&[String],cancel:&CancelToken)->Result<String>{
    let mut result=String::new();
    for c in cells{
        check(cancel)?;
        // Quotes/escapes keep text including newlines, tabs and leading '='
        // inert and unambiguous. Number/date/error lexical values remain raw,
        // never converted through f64 or formula engines.
        let value=if c.kind=="inlineStr"{format!("{:?}",c.inline)}
            else if !c.has_value||c.value.is_empty(){if c.formula{"[no cached value]".into()}else{"[empty]".into()}}
            else if c.kind=="s"{
                let id=c.value.trim();
                if id.len()>10||!id.bytes().all(|b|b.is_ascii_digit()){return Err(invalid())}
                let index=id.parse::<usize>().map_err(|_|invalid())?;
                format!("{:?}",strings.get(index).ok_or_else(invalid)?)
            }else if c.kind=="b"{match c.value.as_str(){"0"=>"FALSE".into(),"1"=>"TRUE".into(),_=>return Err(invalid())}}
            else if c.kind=="str"{format!("{:?}",c.value)}
            else{format!("{:?}",c.value)};
        let cache=if c.formula&&(!c.has_value||c.value.is_empty()){" [formula]"}else if c.formula{" [cached formula]"}else{""};
        push(&mut result,&format!("{}{}: {}\n",c.reference,cache,value),TEXT_LIMIT)?;
    }
    Ok(result)
}
pub(super) fn xlsx_text(data:&[u8],cancel:&CancelToken)->Result<String>{
    check(cancel)?;
    let xml=fluxzip_router::FluxZipRouter::preview_zip_snapshot(data,SHEET,cancel,XML_LIMIT as u64)?;
    let cells=parse_sheet(&xml,cancel)?;
    // The string table is read only when a selected sheet cell actually
    // references it. No workbook manifest, package relations or other part.
    let strings=if cells.iter().any(|c|c.kind=="s"&&c.has_value&&!c.value.is_empty()){
        let xml=fluxzip_router::FluxZipRouter::preview_zip_snapshot(data,STRINGS,cancel,XML_LIMIT as u64)?;
        parse_strings(&xml,cancel)?
    }else{Vec::new()};
    values(cells,&strings,cancel)
}

#[cfg(test)]mod tests{
    use super::*;
    use super::super::office_preview::DEPTH_LIMIT;
    use fluxzip_core::{ArchiveEngine,CompressionSettings};
    fn sheet(body:&str)->String{format!(r#"<x:worksheet xmlns:x="{NS}" xmlns:o="urn:foreign"><x:sheetData><x:row r="1">{body}</x:row></x:sheetData></x:worksheet>"#)}
    fn strings(body:&str)->String{format!(r#"<sst xmlns="{NS}">{body}</sst>"#)}
    fn package(sheet:&str,strings:Option<&str>)->Vec<u8>{
        let d=tempfile::tempdir().unwrap();let xl=d.path().join("xl");let ws=xl.join("worksheets");std::fs::create_dir_all(&ws).unwrap();
        std::fs::write(ws.join("sheet1.xml"),sheet).unwrap();std::fs::write(ws.join("sheet2.xml"),b"UNREAD OTHER SHEET").unwrap();
        std::fs::write(xl.join("workbook.xml"),b"UNREAD WORKBOOK RELATIONS").unwrap();
        if let Some(s)=strings{std::fs::write(xl.join("sharedStrings.xml"),s).unwrap()}
        let zip=d.path().join("package.zip");fluxzip_router::FluxZipRouter::new().compress(&[xl],&zip,&CompressionSettings::default(),&CancelToken::new(),None).unwrap();
        std::fs::read(zip).unwrap()
    }
    #[test]fn real_package_cells_unicode_shared_rich_exact_lexeme_cached(){
        let sheet=sheet(r#"<x:c r="A1" t="s"><x:v>0</x:v></x:c><x:c r="B1" t="inlineStr"><x:is><x:r><x:t>Åäö &amp; 🦊</x:t></x:r><x:r><x:t> suffix</x:t></x:r></x:is></x:c><x:c r="C1"><x:v>9007199254740993.000</x:v></x:c><x:c r="D1" t="b"><x:v>1</x:v></x:c><x:c r="E1"><x:f>WEBSERVICE("https://example.invalid/")</x:f><x:v>123</x:v></x:c><x:c r="F1"><x:f>UNREAD FORMULA</x:f></x:c><o:c r="G1"><x:v>FOREIGN</x:v></o:c>"#);
        let strings=strings(r#"<si><r><t>shared &lt;script&gt;</t></r><r><t> value</t></r><rPh><t>UNREAD PHONETIC</t></rPh></si>"#);
        let data=package(&sheet,Some(&strings));let token=CancelToken::new();let out=xlsx_text(&data,&token).unwrap();
        assert_eq!(out,"A1: \"shared <script> value\"\nB1: \"Åäö & 🦊 suffix\"\nC1: \"9007199254740993.000\"\nD1: TRUE\nE1 [cached formula]: \"123\"\nF1 [formula]: [no cached value]\n");
        assert!(!out.contains("https://"));assert!(!out.contains("UNREAD"));assert!(!out.contains("FOREIGN"));
    }
    #[test]fn selected_file_route_does_not_expose_nested_or_alias_and_preserves_bytes(){
        let token=CancelToken::new();
        let data=package(&sheet("<x:c r=\"A1\" t=\"s\"><x:v>0</x:v></x:c>"),Some(&strings("<si><t>&lt;script&gt;plain</t></si>")));
        let dir=tempfile::tempdir().unwrap();let path=dir.path().join("selected.xlsx");std::fs::write(&path,&data).unwrap();
        let preview=super::super::preview_file(&path,&token).unwrap();
        assert_eq!(preview.kind,"office_text");assert_eq!(preview.text.as_deref(),Some("A1: \"<script>plain\"\n"));assert!(preview.bytes.is_none());
        assert_eq!(std::fs::read(&path).unwrap(),data);
        assert_eq!(super::super::preview_bytes("selected.xlsx",data).unwrap().kind,"unsupported");
        let alias=dir.path().join("alias.xlsx");std::os::unix::fs::symlink(&path,&alias).unwrap();assert!(super::super::preview_file(&alias,&token).is_err());
    }
    #[test]fn repeated_shared_string_cannot_amplify_total_preview(){
        let token=CancelToken::new();
        let cells=(1..=64).map(|i|format!("<x:c r=\"A{i}\" t=\"s\"><x:v>0</x:v></x:c>")).collect::<String>();
        let text=strings(&format!("<si><t>{}</t></si>","x".repeat(VALUE_LIMIT)));
        assert!(xlsx_text(&package(&sheet(&cells),Some(&text)),&token).is_err());
    }
    #[test]fn malformed_cells_missing_strings_duplicate_and_bounds(){
        let token=CancelToken::new();
        for body in [
            "<x:c r=\"XFE1\"><x:v>1</x:v></x:c>",
            "<x:c r=\"A1048577\"><x:v>1</x:v></x:c>",
            "<x:c r=\"A1\"/><x:c r=\"A1\"/>",
            "<x:c r=\"A1\"><x:v>1</x:v><x:v>2</x:v></x:c>",
            "<x:c r=\"A1\" t=\"s\"><x:v>99</x:v></x:c>",
            "<x:c r=\"A1\"><x:v>&entity;</x:v></x:c>",
            "<x:c r=\"A1\" id=\"&entity;\"/>",
            "<x:c r=\"A1\"><x:v>&#1;</x:v></x:c>",
            "<?external x?>",
        ]{assert!(xlsx_text(&package(&sheet(body),Some(&strings("<si><t>one</t></si>"))),&token).is_err(),"{body}")}
        let oversized=sheet(&format!("<x:c r=\"A1\"><x:v>{}</x:v></x:c>","x".repeat(VALUE_LIMIT+1)));
        assert!(parse_sheet(oversized.as_bytes(),&token).is_err());
        let many=sheet(&(1..=CELL_LIMIT+1).map(|i|format!("<x:c r=\"A{i}\"/>")).collect::<String>());
        assert!(parse_sheet(many.as_bytes(),&token).is_err());
        let nested=sheet(&format!("{}{}","<x:ext>".repeat(DEPTH_LIMIT),"</x:ext>".repeat(DEPTH_LIMIT)));
        assert!(parse_sheet(nested.as_bytes(),&token).is_err());
        assert!(parse_sheet(format!("<!DOCTYPE x SYSTEM 'https://example.invalid/x'>{}",sheet("")).as_bytes(),&token).is_err());
        assert!(xlsx_text(&package(&sheet("<x:c r=\"A1\" t=\"s\"><x:v>0</x:v></x:c>"),None),&token).is_err());
        let large=strings(&format!("<si><t>{}</t></si>","x".repeat(XML_LIMIT)));
        assert!(xlsx_text(&package(&sheet("<x:c r=\"A1\" t=\"s\"><x:v>0</x:v></x:c>"),Some(&large)),&token).is_err());
        token.cancel();assert!(matches!(xlsx_text(&[],&token),Err(ArchiveError::Cancelled)));
    }
}
