//! Conventional, bounded local PPTX text preview. Reads only the exact
//! ppt/slides/slide1.xml part, never presentation/slide relationships,
//! notes, media, scripts, embedded objects, Office process or network.
//! Text in shapes and table cells only, in XML order (not rendered layout).
use super::office_preview::{append,check,walk_xml,XmlVisit as Visit,XML_LIMIT};
use fluxzip_core::{ArchiveError,CancelToken,Result};
use quick_xml::{events::BytesStart,name::ResolveResult};

const PRESENTATION:&str="http://schemas.openxmlformats.org/presentationml/2006/main";
const STRICT_PRESENTATION:&str="http://purl.oclc.org/ooxml/presentationml/main";
const DRAWING:&str="http://schemas.openxmlformats.org/drawingml/2006/main";
const STRICT_DRAWING:&str="http://purl.oclc.org/ooxml/drawingml/main";
const SLIDE:&str="ppt/slides/slide1.xml";
#[derive(Clone,Copy,PartialEq,Eq)]
enum Tag{Slide,Common,Tree,Group,Shape,Body,GraphicFrame,Graphic,GraphicData,Table,Row,Cell,DrawingBody,Paragraph,Run,Text,Break,Other}
use Tag::*;
fn invalid()->ArchiveError{ArchiveError::InvalidInput("PPTX preview requires a conventional bounded slide1 XML part".into())}
fn classify(namespace:ResolveResult<'_>,node:&BytesStart<'_>)->Result<Tag>{
    let (p,d)=match namespace{ResolveResult::Bound(n)=>(matches!(n.as_ref(),PRESENTATION|STRICT_PRESENTATION),matches!(n.as_ref(),DRAWING|STRICT_DRAWING)),ResolveResult::Unbound=>return Ok(Other),ResolveResult::Unknown(_)=>return Err(invalid())};
    let local=node.local_name();
    Ok(if p{
        match local.as_ref(){"sld"=>Slide,"cSld"=>Common,"spTree"=>Tree,"grpSp"=>Group,"sp"=>Shape,"txBody"=>Body,"graphicFrame"=>GraphicFrame,_=>Other}
    }else if d{
        match local.as_ref(){"graphic"=>Graphic,"graphicData"=>GraphicData,"tbl"=>Table,"tr"=>Row,"tc"=>Cell,"txBody"=>DrawingBody,
            "p"=>Paragraph,"r"=>Run,"t"=>Text,"br"=>Break,_=>Other}
    }else{Other})
}
// Only known presentation shape trees and direct drawing text runs. Grouped
// shapes may nest within the tree; arbitrary foreign wrappers, drawings,
// fields, alternative content and embedded objects cannot contribute text.
fn paragraph_tail(path:&[Tag])->Option<&[Tag]>{
    let mut tail=path.strip_prefix(&[Slide,Common,Tree])?;
    while let Some(rest)=tail.strip_prefix(&[Group]){tail=rest}
    if let Some(rest)=tail.strip_prefix(&[Shape,Body,Paragraph]){Some(rest)}
    else{tail.strip_prefix(&[GraphicFrame,Graphic,GraphicData,Table,Row,Cell,DrawingBody,Paragraph])}
}
fn parse_slide(bytes:&[u8],cancel:&CancelToken)->Result<String>{
    let mut out=String::new();let(mut common,mut tree)=(false,false);
    walk_xml(bytes,Slide,cancel,classify,|tag|tag==Slide,|tag|tag==Text,|path,event|{
        match (path,&event){
            ([Slide,Common],Visit::Start(_))=>{if common{return Err(invalid())}common=true;}
            ([Slide,Common,Tree],Visit::Start(_))=>{if tree{return Err(invalid())}tree=true;}
            _=>{}
        }
        if let Some(tail)=paragraph_tail(path){
            match (tail,event){
                ([Run,Text],Visit::Content(t))=>append(&mut out,t)?,
                ([Break],Visit::Start(_))|([],Visit::End)=>append(&mut out,"\n")?,
                _=>{}
            }
        }
        Ok(())
    })?;
    if !common||!tree{return Err(invalid())}
    check(cancel)?;Ok(out)
}
pub(super) fn pptx_text(data:&[u8],cancel:&CancelToken)->Result<String>{
    check(cancel)?;
    let xml=fluxzip_router::FluxZipRouter::preview_zip_snapshot(data,SLIDE,cancel,XML_LIMIT as u64)?;
    parse_slide(&xml,cancel)
}

#[cfg(test)]mod tests{
    use super::*;
    use super::super::office_preview::{DEPTH_LIMIT,TEXT_LIMIT};
    use fluxzip_core::{ArchiveEngine,CompressionSettings};
    fn slide(shapes:&str)->String{format!(r#"<p:sld xmlns:p="{PRESENTATION}" xmlns:a="{DRAWING}" xmlns:o="urn:foreign"><p:cSld><p:spTree>{shapes}</p:spTree></p:cSld></p:sld>"#)}
    fn shape(content:&str)->String{format!("<p:sp><p:txBody><a:p>{content}</a:p></p:txBody></p:sp>")}
    fn package(main:&str)->Vec<u8>{
        let dir=tempfile::tempdir().unwrap();let ppt=dir.path().join("ppt");let slides=ppt.join("slides");std::fs::create_dir_all(&slides).unwrap();
        std::fs::write(slides.join("slide1.xml"),main).unwrap();std::fs::write(slides.join("slide2.xml"),b"UNREAD OTHER SLIDE").unwrap();
        std::fs::write(ppt.join("presentation.xml"),b"UNREAD PRESENTATION RELATIONS").unwrap();
        let notes=ppt.join("notesSlides");std::fs::create_dir(&notes).unwrap();std::fs::write(notes.join("notesSlide1.xml"),b"UNREAD NOTES").unwrap();
        let zip=dir.path().join("package.zip");fluxzip_router::FluxZipRouter::new().compress(&[ppt],&zip,&CompressionSettings::default(),&CancelToken::new(),None).unwrap();
        std::fs::read(zip).unwrap()
    }
    #[test]fn real_zip_shape_unicode_group_table_and_inert_links(){
        let plain=shape(r#"<a:r><a:t>Åäö &amp; &lt;script&gt; &#x1f98a;</a:t></a:r><a:br/><a:r><a:rPr><a:hlinkClick o:target="https://example.invalid"/></a:rPr><a:t>link text</a:t></a:r><a:fld id="x"><a:t>IGNORED FIELD</a:t></a:fld>"#);
        let group=format!("<p:grpSp>{}</p:grpSp>",shape("<a:r><a:t>Grouped</a:t></a:r>"));
        let table="<p:graphicFrame><a:graphic><a:graphicData><a:tbl><a:tr><a:tc><a:txBody><a:p><a:r><a:t>Table cell</a:t></a:r></a:p></a:txBody></a:tc></a:tr></a:tbl></a:graphicData></a:graphic></p:graphicFrame>";
        let foreign=format!("<o:sp>{}</o:sp>",shape("<a:r><a:t>IGNORED FOREIGN</a:t></a:r>"));
        let data=package(&slide(&format!("{plain}{group}{table}{foreign}")));
        let result=pptx_text(&data,&CancelToken::new()).unwrap();
        assert_eq!(result,"Åäö & <script> 🦊\nlink text\nGrouped\nTable cell\n");
    }
    #[test]fn strict_namespace_and_actual_selected_file_scope(){
        let text=format!(r#"<s:sld xmlns:s="{STRICT_PRESENTATION}" xmlns:d="{STRICT_DRAWING}"><s:cSld><s:spTree><s:sp><s:txBody><d:p><d:r><d:t>Strict</d:t></d:r></d:p></s:txBody></s:sp></s:spTree></s:cSld></s:sld>"#);
        let data=package(&text);let token=CancelToken::new();assert_eq!(pptx_text(&data,&token).unwrap(),"Strict\n");
        let d=tempfile::tempdir().unwrap();let path=d.path().join("selected.pptx");std::fs::write(&path,&data).unwrap();
        let preview=super::super::preview_file(&path,&token).unwrap();assert_eq!(preview.kind,"office_text");assert_eq!(preview.text.as_deref(),Some("Strict\n"));assert!(preview.bytes.is_none());assert_eq!(std::fs::read(&path).unwrap(),data);
        assert_eq!(super::super::preview_bytes("selected.pptx",data.clone()).unwrap().kind,"unsupported");
        let alias=d.path().join("alias.pptx");std::os::unix::fs::symlink(&path,&alias).unwrap();assert!(super::super::preview_file(&alias,&token).is_err());
        let macro_file=d.path().join("macro.pptm");std::fs::write(&macro_file,&data).unwrap();assert!(super::super::preview_file(&macro_file,&token).is_err());
        token.cancel();assert!(super::super::preview_file(&path,&token).is_err());
    }
    #[test]fn reject_dtd_entities_pi_invalid_structure_namespace_and_limits(){
        let token=CancelToken::new();
        for bad in [
            format!("<!DOCTYPE x SYSTEM 'https://example.invalid/x'>{}",slide("")),
            slide(&shape("<a:r><a:t>&unknown;</a:t></a:r>")),
            slide(&shape("<a:r><a:t>&#1;</a:t></a:r>")),
            slide(&shape("<a:r a:id=\"&unknown;\"><a:t>value</a:t></a:r>")),
            slide("<?external x?>"),slide("<p:spTree/><p:cSld><p:spTree/></p:cSld><u:bad/>"),
            format!("{}{}",slide(""),slide("")),"<sld><cSld><spTree/></cSld></sld>".into(),
            slide(&format!("{}{}","<p:grpSp>".repeat(DEPTH_LIMIT),"</p:grpSp>".repeat(DEPTH_LIMIT))),
            slide(&shape(&format!("<a:r><a:t>{}</a:t></a:r>","x".repeat(TEXT_LIMIT+1)))),
        ]{assert!(parse_slide(bad.as_bytes(),&token).is_err(),"accepted malformed input")}
        let oversized=package(&slide(&shape(&format!("<a:r><a:t>{}</a:t></a:r>","x".repeat(XML_LIMIT)))));
        assert!(pptx_text(&oversized,&token).is_err());
        token.cancel();assert!(matches!(pptx_text(&[],&token),Err(ArchiveError::Cancelled)));
    }
}
