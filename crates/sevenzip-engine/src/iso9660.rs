//! Bounded read-only ISO 9660 / ECMA-119 primary volume Level-1 reader.
//! Caller supplies an already-authorized pinned regular file. This is not a
//! system mount, boot engine, full image validator or Rock Ridge/Joliet reader.
use fluxzip_core::{ArchiveEntry,ArchiveError,ArchiveFormat,ArchiveListing,CancelToken,Result};
use fluxzip_core::safety::{vfs_name,vfs_validate,PREVIEW_BYTE_LIMIT};
use std::{collections::BTreeMap,fs::File,io::{Read,Seek,SeekFrom},path::Path};
const BLOCK:u64=2048;
const MAX_IMAGE:u64=4*1024*1024*1024;
const MAX_DIR:u64=1024*1024;
const MAX_METADATA:u64=16*1024*1024;
const MAX_ENTRIES:usize=4096;
const MAX_DEPTH:usize=8;
fn corrupt(reason:&str)->ArchiveError{ArchiveError::CorruptArchive(format!("ISO 9660: {reason}"))}
fn unsupported(reason:&str)->ArchiveError{ArchiveError::Unsupported(format!("ISO 9660 primary Level-1 only: {reason}"))}
fn check(c:&CancelToken)->Result<()>{if c.is_cancelled(){Err(ArchiveError::Cancelled)}else{Ok(())}}
fn le32(b:&[u8])->u32{u32::from_le_bytes(b.try_into().expect("fixed slice"))}
fn be32(b:&[u8])->u32{u32::from_be_bytes(b.try_into().expect("fixed slice"))}
fn dual32(b:&[u8])->Result<u32>{let a=le32(&b[..4]);if a!=be32(&b[4..8]){return Err(corrupt("mixed-endian fields disagree"))}Ok(a)}
fn dual16(b:&[u8])->Result<u16>{let a=u16::from_le_bytes(b[..2].try_into().unwrap());if a!=u16::from_be_bytes(b[2..4].try_into().unwrap()){return Err(corrupt("mixed-endian fields disagree"))}Ok(a)}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]struct Extent{lba:u64,len:u64,dir:bool}
struct Record<'a>{extent:Extent,name:&'a[u8]}
fn record(b:&[u8])->Result<Record<'_>>{
 if b.len()<34||usize::from(b[0])!=b.len()||b.len()%2!=0{return Err(corrupt("invalid directory record length"))}
 let n=usize::from(b[32]);let end=33usize.checked_add(n).ok_or_else(||corrupt("name overflow"))?;let padded=end+(if n%2==0{1}else{0});
 if n==0||padded>b.len()||b[end..padded].iter().any(|&v|v!=0){return Err(corrupt("invalid identifier padding"))}
 if b[1]!=0||b[26]!=0||b[27]!=0||!matches!(b[25],0|2)||dual16(&b[28..32])?!=1||b[padded..].iter().any(|&x|x!=0){return Err(unsupported("extended attributes, interleave, special/multi-extent files, other volumes or system-use extensions"))}
 let extent=Extent{lba:u64::from(dual32(&b[2..10])?),len:u64::from(dual32(&b[10..18])?),dir:b[25]==2};
 Ok(Record{extent,name:&b[33..end]})
}
fn dchars(s:&str)->bool{!s.is_empty()&&s.bytes().all(|b|b.is_ascii_uppercase()||b.is_ascii_digit()||b==b'_')}
fn name(raw:&[u8],dir:bool)->Result<String>{
 let s=std::str::from_utf8(raw).map_err(|_|unsupported("non-ASCII identifier"))?;
 if dir {if s.len()>8||!dchars(s){return Err(unsupported("non-Level-1 directory identifier"))}return Ok(s.into())}
 let s=s.strip_suffix(";1").ok_or_else(||unsupported("file versions other than ;1"))?;
 let (stem,ext)=s.split_once('.').ok_or_else(||unsupported("missing mandatory file identifier separator"))?;
 if stem.len()>8||ext.len()>3||!dchars(stem)||(!ext.is_empty()&&!dchars(ext)){return Err(unsupported("non-Level-1 file identifier"))}
 Ok(if ext.is_empty(){stem.into()}else{format!("{stem}.{ext}")})
}
struct Index{files:Vec<(String,Extent)>,used:BTreeMap<u64,u64>,blocks:u64,metadata:u64}
impl Index{
 fn reserve(&mut self,extent:Extent)->Result<()>{
  if extent.dir&&(extent.len==0||extent.len%BLOCK!=0||extent.len>MAX_DIR){return Err(unsupported("directory length exceeds bounded aligned layout"))}
  if extent.len==0{if extent.lba>self.blocks{return Err(corrupt("empty extent beyond volume"))}return Ok(())}
  let blocks=extent.len.checked_add(BLOCK-1).ok_or_else(||corrupt("extent overflow"))?/BLOCK;
  let end=extent.lba.checked_add(blocks).filter(|&v|v<=self.blocks).ok_or_else(||corrupt("extent outside volume"))?;
  if self.used.range(..=extent.lba).next_back().is_some_and(|(_,v)|*v>extent.lba)||self.used.range(extent.lba..).next().is_some_and(|(k,_)|*k<end){return Err(corrupt("overlapping or cyclic extents"))}
  self.used.insert(extent.lba,end);Ok(())
 }
 fn read_at(file:&mut File,extent:Extent,limit:u64,c:&CancelToken)->Result<Vec<u8>>{
  check(c)?;if extent.len>limit{return Err(unsupported("read exceeds bounded resource limit"))}
  let mut out=vec![0u8;usize::try_from(extent.len).map_err(|_|corrupt("read size overflow"))?];
  file.seek(SeekFrom::Start(extent.lba.checked_mul(BLOCK).ok_or_else(||corrupt("extent offset overflow"))?))?;
  for chunk in out.chunks_mut(64*1024){check(c)?;file.read_exact(chunk)?;}check(c)?;Ok(out)
 }
 fn scan(&mut self,file:&mut File,dir:Extent,parent:Extent,prefix:&str,depth:usize,c:&CancelToken)->Result<()>{
  if depth>MAX_DEPTH{return Err(unsupported("directory depth exceeds Level-1 limit"))}
  self.metadata=self.metadata.checked_add(dir.len).filter(|&v|v<=MAX_METADATA).ok_or_else(||unsupported("directory metadata exceeds safety limit"))?;
  let buf=Self::read_at(file,dir,MAX_DIR,c)?;
  let mut seen=0usize;let mut subdirs=Vec::new();
  for block in buf.chunks_exact(BLOCK as usize){
   let mut at=0usize;while at<block.len(){check(c)?;let n=usize::from(block[at]);if n==0{if block[at..].iter().any(|&v|v!=0){return Err(corrupt("nonzero data following directory padding"))}break}
    let next=at.checked_add(n).filter(|&v|v<=block.len()).ok_or_else(||corrupt("directory record crosses block"))?;let rec=record(&block[at..next])?;at=next;seen+=1;
    if seen<=2{let expected=if seen==1{dir}else{parent};if rec.name!=[if seen==1{0}else{1}]||rec.extent!=expected{return Err(corrupt("invalid directory self/parent records"))}continue}
    if rec.name==[0]||rec.name==[1]{return Err(corrupt("duplicate directory self/parent"))}
    if self.files.len()>=MAX_ENTRIES{return Err(unsupported("too many ISO entries"))}
    let base=name(rec.name,rec.extent.dir)?;let full=if prefix.is_empty(){base}else{format!("{prefix}/{base}")};if vfs_name(&full)?!=full{return Err(corrupt("unsafe ISO path"))}
    self.reserve(rec.extent)?;self.files.push((full.clone(),rec.extent));if rec.extent.dir{subdirs.push((full,rec.extent));}
   }
  }
  if seen<2{return Err(corrupt("missing directory self/parent"))}
  // Free directory snapshot before recursing; total metadata and entry count
  // are separately bounded. No directory record can alias an earlier extent.
  drop(buf);for (path,extent) in subdirs{self.scan(file,extent,dir,&path,depth+1,c)?;}Ok(())
 }
}
fn open(file:&mut File,c:&CancelToken)->Result<Index>{
 check(c)?;let metadata=file.metadata()?;if !metadata.is_file(){return Err(unsupported("regular pinned image required"))}let len=metadata.len();if len<20*BLOCK||len>MAX_IMAGE||len%BLOCK!=0{return Err(unsupported("bounded contiguous 2048-byte-sector image required"))}
 let pvd=Index::read_at(file,Extent{lba:16,len:BLOCK,dir:false},BLOCK,c)?;
 let end=Index::read_at(file,Extent{lba:17,len:BLOCK,dir:false},BLOCK,c)?;
 if &pvd[..7]!=b"\x01CD001\x01"||&end[..7]!=b"\xffCD001\x01"{return Err(unsupported("one primary descriptor followed by terminator required; boot/Joliet/multi-volume descriptors unsupported"))}
 let blocks=u64::from(dual32(&pvd[80..88])?);
 if blocks!=len/BLOCK||dual16(&pvd[120..124])?!=1||dual16(&pvd[124..128])?!=1||dual16(&pvd[128..132])?!=BLOCK as u16||pvd[881]!=1{return Err(unsupported("single-volume primary descriptor or volume geometry invalid"))}
 let paths=u64::from(dual32(&pvd[132..140])?);if paths<10||paths>MAX_METADATA{return Err(corrupt("invalid path table length"))}
 let mut idx=Index{files:Vec::new(),used:BTreeMap::new(),blocks,metadata:0};idx.used.insert(0,18);
 // The directory tree, not the path table, is authoritative for this viewer.
 // Reserve all table extents so entries cannot expose descriptor/table bytes.
 for (i,lba) in [le32(&pvd[140..144]),le32(&pvd[144..148]),be32(&pvd[148..152]),be32(&pvd[152..156])].into_iter().enumerate(){if lba==0{if i==0||i==2{return Err(corrupt("missing mandatory path table"))}}else{idx.reserve(Extent{lba:u64::from(lba),len:paths,dir:false})?}}
 if pvd[156]!=34{return Err(corrupt("invalid primary root record"))}
 let root=record(&pvd[156..190])?;if root.name!=[0]||!root.extent.dir{return Err(corrupt("invalid primary root directory"))}idx.reserve(root.extent)?;idx.scan(file,root.extent,root.extent,"",1,c)?;
 vfs_validate(idx.files.iter().map(|(p,e)|(p.as_str(),e.dir)))?;check(c)?;Ok(idx)
}
pub(super) fn list(path:&Path,mut file:File,c:&CancelToken)->Result<ArchiveListing>{let idx=open(&mut file,c)?;let total=idx.files.iter().filter(|(_,e)|!e.dir).map(|(_,e)|e.len).sum();let entries=idx.files.into_iter().map(|(path,e)|ArchiveEntry{path,is_dir:e.dir,uncompressed_size:if e.dir{0}else{e.len},compressed_size:if e.dir{0}else{e.len},modified:None,crc32:None,encrypted:false,method:"ISO 9660 / stored".into(),has_block_index:false}).collect();Ok(ArchiveListing{path:path.to_owned(),format:ArchiveFormat::Iso,engine:"iso9660-primary".into(),encrypted:false,total_uncompressed:total,total_compressed:total,entries})}
pub(super) fn preview(mut file:File,canonical:&str,c:&CancelToken)->Result<Vec<u8>>{if vfs_name(canonical)?!=canonical||canonical.is_empty(){return Err(corrupt("exact member name required"))}let idx=open(&mut file,c)?;let (_,e)=idx.files.iter().find(|(p,e)|p==canonical&&!e.dir).ok_or_else(||corrupt("member not found"))?;Index::read_at(&mut file,*e,PREVIEW_BYTE_LIMIT,c)}
