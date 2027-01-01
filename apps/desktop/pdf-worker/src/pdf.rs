//! Conservative proof for ordinary unencrypted PDFs. Construct a fresh
//! page tree, copy selected page content/resources/boxes only, preserve page
//! order and searchable text. No annotation/form/action/catalog transfer.
//! Unsupported external, embedded, active, or unverified stream types fail.
use crate::protocol::{Doc,MAX_OUTPUT,MAX_PAGES};
use lopdf::{Document,Dictionary,Object,ObjectId,Stream,LoadOptions};
use std::{collections::{BTreeMap,BTreeSet},io::{self,Write}};
const MAX_OBJECTS:usize=20_000;
const MAX_DEPTH:usize=64;
const MAX_STREAM:usize=8*1024*1024;
const MAX_EXPANDED:usize=32*1024*1024;
const INHERITED:&[&[u8]]=&[b"Resources",b"MediaBox",b"CropBox",b"Rotate"];
const PAGE_KEYS:&[&[u8]]=&[b"Resources",b"MediaBox",b"CropBox",b"Rotate",b"Contents",b"BleedBox",b"TrimBox",b"ArtBox",b"UserUnit",b"Group"];
fn bad()->io::Error{io::Error::other("unsupported or malformed PDF")}
fn checked<T>(r:lopdf::Result<T>)->io::Result<T>{r.map_err(|_|bad())}
fn obj<'a>(d:&'a Document,id:ObjectId)->io::Result<&'a Object>{d.objects.get(&id).ok_or_else(bad)}
fn dict<'a>(d:&'a Document,id:ObjectId)->io::Result<&'a Dictionary>{checked(obj(d,id)?.as_dict())}
fn typ(d:&Dictionary)->io::Result<&[u8]>{checked(checked(d.get(b"Type"))?.as_name())}
fn reference(o:&Object)->io::Result<ObjectId>{checked(o.as_reference())}
fn page_tree(doc:&Document)->io::Result<Vec<Dictionary>>{
    let catalog=dict(doc,reference(checked(doc.trailer.get(b"Root"))?)?)?;
    if typ(catalog)?!=b"Catalog"{return Err(bad())}
    let root=reference(checked(catalog.get(b"Pages"))?)?;
    let mut seen=BTreeSet::new();let mut out=Vec::new();
    walk_pages(doc,root,None,&BTreeMap::new(),0,&mut seen,&mut out)?;
    if out.is_empty()||out.len()>MAX_PAGES{return Err(bad())}Ok(out)
}
fn walk_pages(doc:&Document,id:ObjectId,parent:Option<ObjectId>,inherited:&BTreeMap<Vec<u8>,Object>,depth:usize,seen:&mut BTreeSet<ObjectId>,out:&mut Vec<Dictionary>)->io::Result<usize>{
    if depth>32||seen.len()>=MAX_OBJECTS||!seen.insert(id){return Err(bad())}
    let node=dict(doc,id)?;
    if let Some(parent)=parent{if reference(checked(node.get(b"Parent"))?)?!=parent{return Err(bad())}}
    let mut inherited=inherited.clone();
    for key in INHERITED{if let Ok(v)=node.get(key){inherited.insert(key.to_vec(),v.clone());}}
    match typ(node)?{
        b"Pages"=>{
            let kids=checked(checked(node.get(b"Kids"))?.as_array())?;
            if kids.len()>MAX_PAGES{return Err(bad())}
            let mut count=0usize;
            for child in kids{count=count.checked_add(walk_pages(doc,reference(child)?,Some(id),&inherited,depth+1,seen,out)?).ok_or_else(bad)?;if count>MAX_PAGES{return Err(bad())}}
            if checked(checked(node.get(b"Count"))?.as_i64())?!=count as i64{return Err(bad())}Ok(count)
        }
        b"Page"=>{
            if parent.is_none()||out.len()>=MAX_PAGES{return Err(bad())}
            let mut page=Dictionary::new();
            for key in PAGE_KEYS{if let Ok(v)=node.get(key){page.set(key.to_vec(),v.clone())}else if let Some(v)=inherited.get(*key){page.set(key.to_vec(),v.clone())}}
            if !page.has(b"MediaBox"){return Err(bad())}
            out.push(page);Ok(1)
        }
        _=>Err(bad()),
    }
}
// No active PDF object graph, external files, embedded content, executable
// actions, interactive annotations or metadata in the reachable page graph.
fn allowed_dict(d:&Dictionary)->io::Result<()>{
    const FORBIDDEN:&[&[u8]]=&[
        b"A",b"AA",b"OpenAction",b"JS",b"JavaScript",b"Launch",b"URI",
        b"RichMedia",b"EmbeddedFiles",b"EF",b"FS",b"XFA",b"AcroForm",
        b"Annots",b"Metadata",b"PieceInfo",b"OPI",b"Ref",b"Sound",b"Movie",b"3D",
        b"SubmitForm",b"GoToR",b"ImportData",b"Encrypt",b"Names",
        b"Root",b"Pages",b"Kids",b"Parent",b"StructTreeRoot",b"Outlines",b"PageLabels",b"Dest",b"Dests",b"Prev",b"XRefStm",b"Info",
    ];
    for key in FORBIDDEN{if d.has(key){return Err(bad())}}
    for key in [b"Type".as_slice(),b"Subtype".as_slice(),b"S".as_slice()]{
        if let Ok(value)=d.get(key){
            if let Ok(name)=value.as_name(){
                if matches!(name,b"Page"|b"Pages"|b"Catalog"|b"Annot"|b"Action"|b"Filespec"|b"EmbeddedFile"|b"Metadata"|b"XRef"|b"ObjStm"|b"Sig"|b"JavaScript"|b"Launch"|b"URI"|b"RichMedia"|b"GoToR"|b"GoToE"|b"SubmitForm"|b"ImportData"|b"XML"){return Err(bad())}
            }else{return Err(bad())}
        }
    }
    Ok(())
}
struct Copier<'a>{source:&'a Document,target:&'a mut Document,map:BTreeMap<ObjectId,ObjectId>,visiting:BTreeSet<ObjectId>,expanded:&'a mut usize,objects:&'a mut usize}
impl Copier<'_>{
    fn dictionary(&mut self,d:&Dictionary,depth:usize)->io::Result<Dictionary>{
        if depth>MAX_DEPTH||d.len()>MAX_OBJECTS{return Err(bad())}allowed_dict(d)?;
        let mut result=Dictionary::new();
        for (k,v) in d.iter(){result.set(k.clone(),self.value(v,depth+1)?);}Ok(result)
    }
    fn value(&mut self,o:&Object,depth:usize)->io::Result<Object>{
        if depth>MAX_DEPTH{return Err(bad())}
        match o{
            Object::Reference(id)=>{
                if self.visiting.contains(id){return Err(bad())}
                if let Some(mapped)=self.map.get(id){return Ok(Object::Reference(*mapped))}
                if *self.objects>=MAX_OBJECTS{return Err(bad())}*self.objects+=1;
                self.visiting.insert(*id);let value=obj(self.source,*id)?.clone();
                let copied=self.value(&value,depth+1)?;
                self.visiting.remove(id);
                let new=self.target.add_object(copied);self.map.insert(*id,new);Ok(Object::Reference(new))
            }
            Object::Array(array)=>{
                if array.len()>MAX_OBJECTS{return Err(bad())}
                let mut out=Vec::new();for v in array{out.push(self.value(v,depth+1)?)}Ok(Object::Array(out))
            }
            Object::Dictionary(d)=>Ok(Object::Dictionary(self.dictionary(d,depth+1)?)),
            Object::Stream(stream)=>{
                let d=&stream.dict;
                if [b"F".as_slice(),b"FFilter".as_slice(),b"FDecodeParms".as_slice()].iter().any(|k|d.has(k)){return Err(bad())}
                if d.has(b"DecodeParms"){return Err(bad())}
                let supported=|o:&Object|o.as_name().is_ok_and(|n|matches!(n,b"FlateDecode"|b"Fl"));
                let decoded=match d.get(b"Filter"){
                    Err(_)=>stream.content.len(),
                    Ok(Object::Array(a)) if !a.is_empty()&&a.len()<=2&&a.iter().all(supported)=>checked(stream.decompressed_content_with_limit(MAX_STREAM))?.len(),
                    Ok(o) if supported(o)=>checked(stream.decompressed_content_with_limit(MAX_STREAM))?.len(),
                    _=>return Err(bad()),
                };
                if decoded>MAX_STREAM||stream.content.len()>MAX_STREAM{return Err(bad())}
                *self.expanded=self.expanded.checked_add(decoded).ok_or_else(bad)?;
                if *self.expanded>MAX_EXPANDED{return Err(bad())}
                let mut d=self.dictionary(d,depth+1)?;d.remove(b"Length");
                Ok(Object::Stream(Stream::new(d,stream.content.clone())))
            }
            _=>Ok(o.clone()),
        }
    }
}
struct Capped{bytes:Vec<u8>}
impl Write for Capped{
    fn write(&mut self,b:&[u8])->io::Result<usize>{if b.len()>MAX_OUTPUT.saturating_sub(self.bytes.len()){return Err(bad())}self.bytes.extend_from_slice(b);Ok(b.len())}
    fn flush(&mut self)->io::Result<()>{Ok(())}
}
pub fn compose(inputs:Vec<Doc>)->io::Result<Vec<u8>>{
    let mut target=Document::with_version("1.7");
    let pages_id=target.new_object_id();let mut kids=Vec::new();let mut expanded=0;let mut objects=0;
    for (bytes,selection) in inputs{
        let source=checked(Document::load_mem_with_options(&bytes,LoadOptions::with_max_decompressed_size(MAX_STREAM)))?;
        // 0.48 auto-tries the empty password. Reject the retained encryption
        // state as well as an Encrypt trailer, including empty passwords.
        if source.is_encrypted()||source.was_encrypted()||source.trailer.has(b"Encrypt")||source.objects.len()>MAX_OBJECTS{return Err(bad())}
        let pages=page_tree(&source)?;
        let selected=if selection.is_empty(){(1..=pages.len()as u32).collect::<Vec<_>>()}else{selection};
        if selected.len()>MAX_PAGES.saturating_sub(kids.len()){return Err(bad())}
        let mut copier=Copier{source:&source,target:&mut target,map:BTreeMap::new(),visiting:BTreeSet::new(),expanded:&mut expanded,objects:&mut objects};
        for page in selected{
            let original=pages.get((page-1)as usize).ok_or_else(bad)?;
            let mut copied=copier.dictionary(original,0)?;
            copied.set("Type",Object::Name(b"Page".to_vec()));copied.set("Parent",Object::Reference(pages_id));
            kids.push(Object::Reference(copier.target.add_object(copied)));
        }
    }
    if kids.is_empty(){return Err(bad())}
    let expected_count=kids.len();
    let mut pages=Dictionary::new();pages.set("Type",Object::Name(b"Pages".to_vec()));pages.set("Count",Object::Integer(kids.len()as i64));pages.set("Kids",Object::Array(kids));
    target.objects.insert(pages_id,Object::Dictionary(pages));
    let mut catalog=Dictionary::new();catalog.set("Type",Object::Name(b"Catalog".to_vec()));catalog.set("Pages",Object::Reference(pages_id));
    let root=target.add_object(catalog);target.trailer.set("Root",Object::Reference(root));
    let mut output=Capped{bytes:Vec::new()};target.save_to(&mut output)?;
    if !output.bytes.starts_with(b"%PDF-"){return Err(bad())}
    drop(target);
    // Reparse only inside the same hard-limited worker. Do not output an
    // incomplete/invalid page tree, and never ask the unrestricted parent
    // process to parse untrusted worker bytes.
    let verified=checked(Document::load_mem_with_options(&output.bytes,LoadOptions::with_max_decompressed_size(MAX_STREAM)))?;
    if verified.was_encrypted()||verified.is_encrypted()||page_tree(&verified)?.len()!=expected_count{return Err(bad())}
    Ok(output.bytes)
}
