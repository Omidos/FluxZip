//! Conventional DOCX main-part plain text only. No office process, schema or
//! relationship traversal, macros, formula evaluation, DTD/entity resolver,
//! browser profile access, extraction to disk, or network.
//! Format reference: Microsoft Learn, structure-of-a-wordprocessingml-document.
//! XML parser: quick-xml 0.42, bounded UTF-8 pull events.
use fluxzip_core::{ArchiveError,CancelToken,Result};
use quick_xml::{events::{BytesStart,BytesRef,Event},name::ResolveResult,reader::NsReader};

pub(super) const XML_LIMIT:usize=1024*1024;
pub(super) const TEXT_LIMIT:usize=512*1024;
pub(super) const EVENT_LIMIT:usize=100_000;
pub(super) const DEPTH_LIMIT:usize=64;
const WORD_NS:&str="http://schemas.openxmlformats.org/wordprocessingml/2006/main";
const STRICT_WORD_NS:&str="http://purl.oclc.org/ooxml/wordprocessingml/main";

fn invalid()->ArchiveError{ArchiveError::InvalidInput("Office preview requires a bounded UTF-8 document part without DTD or external entities".into())}
pub(super) fn check(cancel:&CancelToken)->Result<()>{if cancel.is_cancelled(){Err(ArchiveError::Cancelled)}else{Ok(())}}
pub(super) fn legal(c:char)->bool{matches!(c,'\u{9}'|'\u{A}'|'\u{D}'|'\u{20}'..='\u{D7FF}'|'\u{E000}'..='\u{FFFD}'|'\u{10000}'..='\u{10FFFF}')}
pub(super) fn append(out:&mut String,text:&str)->Result<()>{
    if text.len()>TEXT_LIMIT.saturating_sub(out.len())||!text.chars().all(legal){return Err(invalid())}
    out.push_str(text);Ok(())
}
// Shared XML preflight/entity/start-tag bounds. Both Office preview parsers
// use the same pinned pull parser and fail closed on invalid UTF-8/DTD/entities.
pub(super) fn xml_reader(bytes:&[u8])->Result<NsReader<&[u8]>>{
    if bytes.len()>XML_LIMIT{return Err(invalid())}
    let input=std::str::from_utf8(bytes).map_err(|_|invalid())?;
    if !input.chars().all(legal){return Err(invalid())}
    let mut reader=NsReader::from_str(input.trim_start_matches('\u{FEFF}'));
    reader.config_mut().check_end_names=true;
    reader.config_mut().check_comments=true;
    reader.config_mut().expand_empty_elements=true;
    Ok(reader)
}
pub(super) fn validate_start(node:&BytesStart<'_>)->Result<()>{
    if node.name().as_ref().len()>256{return Err(invalid())}
    let mut count=0usize;
    for attr in node.attributes(){
        let attr=attr.map_err(|_|invalid())?;
        count+=1;if count>128{return Err(invalid())}
        let raw=attr.value.as_ref();
        let decoded=quick_xml::escape::unescape(raw).map_err(|_|invalid())?;
        if !decoded.chars().all(legal){return Err(invalid())}
    }
    Ok(())
}
pub(super) fn reference_char(reference:&BytesRef<'_>)->Result<char>{
    let ch=if let Some(c)=reference.resolve_char_ref().map_err(|_|invalid())?{c}else{
        match reference.as_ref(){"amp"=>'&',"lt"=>'<',"gt"=>'>',"apos"=>'\'',"quot"=>'"',_=>return Err(invalid())}
    };
    if !legal(ch){return Err(invalid())}Ok(ch)
}
pub(super) enum XmlVisit<'a>{Start(&'a BytesStart<'a>),End,Content(&'a str)}
// A bounded, namespace-aware streaming walk. Paths match only direct,
// conventional XML children, never arbitrary descendants or foreign wrappers.
pub(super) fn walk_xml<T:Copy+PartialEq>(bytes:&[u8],expected:T,cancel:&CancelToken,
    classify:impl Fn(ResolveResult<'_>,&BytesStart<'_>)->Result<T>,
    nested_root:impl Fn(T)->bool,leaf:impl Fn(T)->bool,
    mut visit:impl FnMut(&[T],XmlVisit<'_>)->Result<()>)->Result<()>{
    check(cancel)?;
    let mut reader=xml_reader(bytes)?;
    let mut path=Vec::new();let(mut root,mut declaration)=(false,false);
    for _ in 0..EVENT_LIMIT{
        check(cancel)?;
        let (ns,event)=reader.read_resolved_event().map_err(|_|invalid())?;
        if matches!(ns,ResolveResult::Unknown(_)){return Err(invalid())}
        match event{
            Event::Start(node)=>{
                if path.len()>=DEPTH_LIMIT{return Err(invalid())}
                validate_start(&node)?;
                let tag=classify(ns,&node)?;
                if path.is_empty(){if root||tag!=expected{return Err(invalid())}root=true}
                else if nested_root(tag){return Err(invalid())}
                if path.last().is_some_and(|tag|leaf(*tag)){return Err(invalid())}
                path.push(tag);visit(&path,XmlVisit::Start(&node))?;
            }
            Event::End(_)=>{if path.is_empty(){return Err(invalid())}visit(&path,XmlVisit::End)?;path.pop();}
            Event::Text(text)=>{
                let content=text.xml10_content();
                if path.is_empty(){if !content.chars().all(|c|matches!(c,' '|'\t'|'\n'|'\r')){return Err(invalid())}}
                else{visit(&path,XmlVisit::Content(&content))?}
            }
            Event::CData(text)=>{if path.is_empty(){return Err(invalid())}visit(&path,XmlVisit::Content(&text.xml10_content()))?;}
            Event::GeneralRef(reference)=>{
                if path.is_empty(){return Err(invalid())}
                let c=reference_char(&reference)?;let mut buf=[0;4];visit(&path,XmlVisit::Content(c.encode_utf8(&mut buf)))?;
            }
            Event::Decl(decl)=>{
                if root||declaration||decl.version().map_err(|_|invalid())?.as_ref()!="1.0"{return Err(invalid())}
                if let Some(encoding)=decl.encoding(){if !encoding.map_err(|_|invalid())?.eq_ignore_ascii_case("utf-8"){return Err(invalid())}}
                declaration=true;
            }
            Event::Comment(_)=>{},
            Event::Eof=>{if !root||!path.is_empty(){return Err(invalid())}check(cancel)?;return Ok(())}
            Event::DocType(_)|Event::PI(_)|Event::Empty(_)=>return Err(invalid())
        }
    }
    Err(invalid())
}
#[derive(Clone,Copy,PartialEq,Eq)]
enum Kind{Document,Body,Paragraph,Run,Text,Break,Tab,Other}
#[derive(Clone,Copy)]
struct Frame{kind:Kind,body:bool,paragraph:bool,skip:bool}

pub(super) fn docx_text(data:&[u8],cancel:&CancelToken)->Result<String>{
    check(cancel)?;
    let xml=fluxzip_router::FluxZipRouter::preview_zip_snapshot(data,"word/document.xml",cancel,XML_LIMIT as u64)?;
    parse_document_xml(&xml,cancel)
}

fn parse_document_xml(bytes:&[u8],cancel:&CancelToken)->Result<String>{
    check(cancel)?;
    let mut reader=xml_reader(bytes)?;
    let mut frames=Vec::<Frame>::new();
    let mut result=String::new();
    let(mut root_seen,mut body_seen,mut declaration)=(false,false,false);
    for _ in 0..EVENT_LIMIT {
        check(cancel)?;
        let (namespace,event)=reader.read_resolved_event().map_err(|_|invalid())?;
        let word=match namespace{
            ResolveResult::Bound(ns)=>matches!(ns.as_ref(),WORD_NS|STRICT_WORD_NS),
            ResolveResult::Unbound=>false,
            ResolveResult::Unknown(_)=>return Err(invalid()),
        };
        match event{
            Event::Start(node)=>{
                if frames.len()>=DEPTH_LIMIT{return Err(invalid())}
                validate_start(&node)?;
                let local=node.local_name();
                let tag=local.as_ref();
                let kind=if word{match tag{
                    "document"=>Kind::Document,"body"=>Kind::Body,"p"=>Kind::Paragraph,
                    "r"=>Kind::Run,"t"=>Kind::Text,"br"|"cr"=>Kind::Break,"tab"=>Kind::Tab,_=>Kind::Other,
                }}else{Kind::Other};
                let parent=frames.last().copied();
                if parent.is_none(){
                    if root_seen||kind!=Kind::Document{return Err(invalid())}
                    root_seen=true;
                }else if kind==Kind::Document{return Err(invalid())}
                if kind==Kind::Body{
                    if body_seen||parent.is_none_or(|p|p.kind!=Kind::Document){return Err(invalid())}
                    body_seen=true;
                }
                // Omit unknown namespaces, drawings, deleted/moved-from text,
                // external chunks, objects and field instructions. We do not
                // interpret hidden text, tracked state, styles or field results.
                let skip=parent.is_some_and(|p|p.skip)||!word||
                    matches!(tag,"del"|"moveFrom"|"drawing"|"pict"|"object"|"altChunk"|"instrText"|"delText");
                let body=kind==Kind::Body||parent.is_some_and(|p|p.body);
                let paragraph=kind==Kind::Paragraph||parent.is_some_and(|p|p.paragraph);
                if body&&paragraph&&!skip&&parent.is_some_and(|p|p.kind==Kind::Run){
                    if kind==Kind::Break{append(&mut result,"\n")?}
                    if kind==Kind::Tab{append(&mut result,"\t")?}
                }
                // Only plain w:t directly inside a run in a body paragraph.
                if kind==Kind::Text&&parent.is_none_or(|p|p.kind!=Kind::Run){return Err(invalid())}
                if parent.is_some_and(|p|p.kind==Kind::Text){return Err(invalid())}
                frames.push(Frame{kind,body,paragraph,skip});
            }
            Event::End(_)=>{
                let frame=frames.pop().ok_or_else(invalid)?;
                if frame.kind==Kind::Paragraph&&frame.body&&!frame.skip{append(&mut result,"\n")?}
            }
            Event::Text(text)=>{
                let content=text.xml10_content();
                if frames.is_empty()&&!content.chars().all(|c|matches!(c,' '|'\t'|'\n'|'\r')){return Err(invalid())}
                if frames.last().is_some_and(|f|f.kind==Kind::Text&&f.body&&f.paragraph&&!f.skip){append(&mut result,&content)?}
            }
            Event::CData(text)=>{
                if frames.is_empty(){return Err(invalid())}
                if frames.last().is_some_and(|f|f.kind==Kind::Text&&f.body&&f.paragraph&&!f.skip){append(&mut result,&text.xml10_content())?}
            }
            Event::GeneralRef(reference)=>{
                if frames.is_empty(){return Err(invalid())}
                // Resolve only the five XML predefined entities and numeric
                // character references. Never expand any custom entity.
                let ch=reference_char(&reference)?;
                if frames.last().is_some_and(|f|f.kind==Kind::Text&&f.body&&f.paragraph&&!f.skip){let mut buf=[0u8;4];append(&mut result,ch.encode_utf8(&mut buf))?}
            }
            Event::Decl(decl)=>{
                if root_seen||declaration||decl.version().map_err(|_|invalid())?.as_ref()!="1.0"{return Err(invalid())}
                if let Some(encoding)=decl.encoding(){if !encoding.map_err(|_|invalid())?.eq_ignore_ascii_case("utf-8"){return Err(invalid())}}
                declaration=true;
            }
            Event::DocType(_)|Event::PI(_)|Event::Empty(_)=>return Err(invalid()),
            Event::Comment(_)=>{},
            Event::Eof=>{
                if !frames.is_empty()||!root_seen||!body_seen{return Err(invalid())}
                check(cancel)?;return Ok(result)
            }
        }
    }
    Err(invalid())
}

#[cfg(test)]
mod tests{
    use super::*;
    use fluxzip_core::{ArchiveEngine,CompressionSettings};
    fn xml(body:&str)->String{format!(r#"<w:document xmlns:w="{WORD_NS}"><w:body>{body}</w:body></w:document>"#)}
    #[test]fn real_word_text_entities_unicode_and_omissions(){
        let text=xml(r#"<w:p><w:r><w:t xml:space="preserve">Åäö &amp; &lt; &gt; &quot; &apos; &#x1f98a; </w:t><w:tab/><w:t>hej</w:t><w:br/><w:t>slut</w:t></w:r><w:del><w:r><w:t>deleted</w:t></w:r></w:del><w:hyperlink><w:r><w:t>link</w:t></w:r></w:hyperlink><w:r><w:instrText>unexecuted</w:instrText></w:r></w:p><w:p/>"#);
        assert_eq!(parse_document_xml(text.as_bytes(),&CancelToken::new()).unwrap(),"Åäö & < > \" ' 🦊 \thej\nslutlink\n\n");
    }
    #[test]fn rejects_entities_dtd_invalid_structure_and_limits(){
        let token=CancelToken::new();
        for bad in [
            format!("<!DOCTYPE x [<!ENTITY x SYSTEM 'https://example.invalid/x'>]>{}",xml("<w:p><w:r><w:t>&x;</w:t></w:r></w:p>")),
            xml("<w:p><w:r><w:t>&unknown;</w:t></w:r></w:p>"),
            xml("<w:p><w:r><w:t>&#x1;</w:t></w:r></w:p>"),
            xml("<w:p><w:r><w:t>bad</w:r></w:p>"),
            xml("<?external x?>"),
            format!("<document><body/></document>"),
            format!("{}{}",xml(""),xml("")),
            xml(&format!("{}{}", "<w:p>".repeat(65),"</w:p>".repeat(65))),
            xml(&format!("<w:p><w:r><w:t>{}</w:t></w:r></w:p>","x".repeat(TEXT_LIMIT+1))),
            "x".repeat(XML_LIMIT+1),
        ]{assert!(parse_document_xml(bad.as_bytes(),&token).is_err(),"accepted malformed/oversize input")}
        token.cancel();assert!(matches!(parse_document_xml(xml("").as_bytes(),&token),Err(ArchiveError::Cancelled)));
    }
    #[test]fn namespace_resolution_rejects_spoofing(){
        let body=format!(r#"<d:document xmlns:d="{STRICT_WORD_NS}" xmlns:o="urn:other"><d:body><d:p><d:r><d:t>real</d:t></d:r><o:p><d:r><d:t>foreign</d:t></d:r></o:p></d:p></d:body></d:document>"#);
        assert_eq!(parse_document_xml(body.as_bytes(),&CancelToken::new()).unwrap(),"real\n");
    }
    fn package(main:&str)->Vec<u8>{
        let dir=tempfile::tempdir().unwrap();
        let word=dir.path().join("word");std::fs::create_dir(&word).unwrap();
        std::fs::write(word.join("document.xml"),main).unwrap();
        // Unreadable-by-design auxiliary content must never enter preview.
        std::fs::write(word.join("header.xml"),b"UNREAD AUXILIARY FIXTURE").unwrap();
        let zip=dir.path().join("package.zip");
        fluxzip_router::FluxZipRouter::new().compress(&[word],&zip,&CompressionSettings::default(),&CancelToken::new(),None).unwrap();
        std::fs::read(zip).unwrap()
    }
    #[test]fn actual_zip_adapter_and_expanded_limit(){
        let token=CancelToken::new();
        let data=package(&xml("<w:p><w:r><w:t>synthetic</w:t></w:r></w:p>"));
        assert_eq!(docx_text(&data,&token).unwrap(),"synthetic\n");
        assert!(fluxzip_router::FluxZipRouter::preview_zip_snapshot(&data,"word/document.xml",&token,1).is_err());
        let enormous=package(&xml(&format!("<w:p><w:r><w:t>{}</w:t></w:r></w:p>","x".repeat(XML_LIMIT+1))));
        assert!(enormous.len()<4*1024*1024);
        assert!(docx_text(&enormous,&token).is_err());
        // Lie about the expanded member size to exercise the streaming
        // decoder's enforced output bound, not only central metadata check.
        let mut forged=enormous;
        let central=(0..forged.len().saturating_sub(46)).find(|&i|{
            forged.get(i..i+4)==Some(b"PK\x01\x02")&&forged.get(i+46..i+46+"word/document.xml".len())==Some(b"word/document.xml")
        }).unwrap();
        forged[central+24..central+28].copy_from_slice(&(XML_LIMIT as u32).to_le_bytes());
        let err=docx_text(&forged,&token).unwrap_err();
        assert!(err.to_string().contains("exceeds declared size"),"{err}");
        // Header-name mismatch cannot relabel a different XML part.
        let mut wrong=data.clone();
        let local=(0..wrong.len().saturating_sub(30)).find(|&i|wrong.get(i..i+4)==Some(b"PK\x03\x04")&&wrong.get(i+30..i+30+"word/document.xml".len())==Some(b"word/document.xml")).unwrap();
        wrong[local+30]=b'X';
        assert!(docx_text(&wrong,&token).is_err());
        // Exercise the same selected local descriptor-pinned snapshot used
        // by the native Office route; no source writes or symlink traversal.
        let tmp=tempfile::tempdir().unwrap();
        let file=tmp.path().join("selected.docx");std::fs::write(&file,&data).unwrap();
        let snapshot=super::super::media_snapshot::read(&file,&token).unwrap();
        assert_eq!(docx_text(&snapshot,&token).unwrap(),"synthetic\n");
        assert_eq!(std::fs::read(&file).unwrap(),data);
        let alias=tmp.path().join("alias.docx");std::os::unix::fs::symlink(&file,&alias).unwrap();
        assert!(super::super::media_snapshot::read(&alias,&token).is_err());
    }
}
