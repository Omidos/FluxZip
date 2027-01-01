//! Read-only 512-byte-sector RAW/IMG and fixed VHD partition metadata.
//! Never mounts, extracts, follows backing images, or modifies a disk.
use fluxzip_core::{ArchiveError,CancelToken,Result};
use serde::Serialize;
use std::{collections::HashSet,io::{Read,Seek,SeekFrom}};
const SECTOR:u64=512;
const MAX_IMAGE:u64=4*1024*1024*1024*1024;
const MAX_ENTRIES:u32=4096;
const MAX_READ:u64=2*1024*1024;
fn bad(message:&str)->ArchiveError{ArchiveError::InvalidInput(message.into())}
fn check(cancel:&CancelToken)->Result<()>{if cancel.is_cancelled(){Err(ArchiveError::Cancelled)}else{Ok(())}}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub(crate) enum Format{Raw,VhdFixed}
#[derive(Debug,Serialize,PartialEq,Eq)]
#[serde(rename_all="camelCase")]
pub(crate) struct Partition{pub number:u32,pub start_lba:u64,pub last_lba:u64,pub size_bytes:u64,pub partition_type:String,pub name:Option<String>,pub unique_guid:Option<String>}
#[derive(Debug,Serialize)]
#[serde(rename_all="camelCase")]
pub(crate) struct Report{pub image_format:&'static str,pub image_bytes:u64,pub virtual_bytes:u64,pub sector_bytes:u64,pub partition_table:&'static str,pub partitions:Vec<Partition>,pub notes:Vec<&'static str>}
struct Bounded<'a,R>{reader:&'a mut R,len:u64,remaining:u64,cancel:&'a CancelToken}
impl<R:Read+Seek> Bounded<'_,R>{
 fn read(&mut self,offset:u64,bytes:usize)->Result<Vec<u8>>{
  check(self.cancel)?;
  let n=u64::try_from(bytes).map_err(|_|bad("Metadata length overflow"))?;
  if offset.checked_add(n).is_none_or(|x|x>self.len)||n>self.remaining{return Err(bad("Partition metadata exceeds image or safety bound"))}
  self.remaining-=n;self.reader.seek(SeekFrom::Start(offset))?;
  let mut output=vec![0u8;bytes];self.reader.read_exact(&mut output)?;check(self.cancel)?;Ok(output)
 }
 fn sector(&mut self,lba:u64)->Result<Vec<u8>>{self.read(lba.checked_mul(SECTOR).ok_or_else(||bad("Sector offset overflow"))?,SECTOR as usize)}
}
fn le32(b:&[u8],o:usize)->u32{u32::from_le_bytes(b[o..o+4].try_into().unwrap())}
fn le64(b:&[u8],o:usize)->u64{u64::from_le_bytes(b[o..o+8].try_into().unwrap())}
fn be32(b:&[u8],o:usize)->u32{u32::from_be_bytes(b[o..o+4].try_into().unwrap())}
fn be64(b:&[u8],o:usize)->u64{u64::from_be_bytes(b[o..o+8].try_into().unwrap())}
fn crc32(b:&[u8])->u32{let mut crc=!0u32;for &v in b{crc^=v as u32;for _ in 0..8{crc=(crc>>1)^(0xedb88320u32&0u32.wrapping_sub(crc&1));}}!crc}
fn size(first:u64,last:u64)->Result<u64>{last.checked_sub(first).and_then(|n|n.checked_add(1)).and_then(|n|n.checked_mul(SECTOR)).ok_or_else(||bad("Partition size overflow"))}
fn no_overlap(parts:&[Partition])->Result<()>{
 let mut extents=parts.iter().map(|p|(p.start_lba,p.last_lba)).collect::<Vec<_>>();extents.sort_unstable();
 if extents.windows(2).any(|p|p[0].1>=p[1].0){return Err(bad("Overlapping partition metadata"))}Ok(())
}
fn guid(b:&[u8])->String{format!("{:08X}-{:04X}-{:04X}-{:02X}{:02X}-{}",le32(b,0),u16::from_le_bytes(b[4..6].try_into().unwrap()),u16::from_le_bytes(b[6..8].try_into().unwrap()),b[8],b[9],b[10..16].iter().map(|x|format!("{x:02X}")).collect::<String>())}
struct Mbr{parts:Vec<Partition>,protective:bool,extended:bool}
fn mbr(b:&[u8],sectors:u64)->Result<Mbr>{
 let mut out=Mbr{parts:Vec::new(),protective:false,extended:false};
 if b[510..512]!=[0x55,0xaa]{return Ok(out)}
 for i in 0..4{
  let e=&b[446+i*16..462+i*16];let kind=e[4];let start=le32(e,8)as u64;let count=le32(e,12)as u64;
  if !matches!(e[0],0|0x80){return Err(bad("Invalid MBR boot flag"))}
  if kind==0{if start!=0||count!=0{return Err(bad("Invalid empty MBR entry"))}continue}
  if start==0||count==0{return Err(bad("Invalid MBR partition geometry"))}
  let end=start.checked_add(count).filter(|n|*n<=sectors).ok_or_else(||bad("MBR partition exceeds image bounds"))?;
  if kind==0xee{if start!=1||count!=(sectors-1).min(u32::MAX as u64){return Err(bad("Invalid protective MBR geometry"))}out.protective=true;}
  if matches!(kind,0x05|0x0f|0x85){out.extended=true}
  out.parts.push(Partition{number:i as u32+1,start_lba:start,last_lba:end-1,size_bytes:size(start,end-1)?,partition_type:format!("0x{kind:02X}"),name:None,unique_guid:None});
 }
 if out.protective&&out.parts.len()!=1{return Err(bad("Hybrid or multiple protective MBR entries unsupported"))}
 no_overlap(&out.parts)?;Ok(out)
}
#[derive(Debug)]
struct Gpt{current:u64,backup:u64,first:u64,last:u64,table:u64,count:u32,entry:u32,array_crc:u32,disk:[u8;16]}
fn gpt_header(b:&[u8],current:u64,backup:u64,sectors:u64)->Result<Gpt>{
 if &b[..8]!=b"EFI PART"||le32(b,8)!=0x0001_0000{return Err(bad("Unsupported or missing GPT header"))}
 let len=le32(b,12)as usize;if !(92..=512).contains(&len)||le32(b,20)!=0{return Err(bad("Invalid GPT header size/reserved field"))}
 let expected=le32(b,16);let mut header=b[..len].to_vec();header[16..20].fill(0);
 if crc32(&header)!=expected{return Err(bad("GPT header CRC mismatch"))}
 let h=Gpt{current:le64(b,24),backup:le64(b,32),first:le64(b,40),last:le64(b,48),disk:b[56..72].try_into().unwrap(),table:le64(b,72),count:le32(b,80),entry:le32(b,84),array_crc:le32(b,88)};
 if h.current!=current||h.backup!=backup||h.first<34||h.first>h.last||sectors.checked_sub(34).is_none_or(|last|h.last>last)||h.disk==[0;16]||h.count==0||h.count>MAX_ENTRIES||h.entry!=128{return Err(bad("Invalid or unsupported GPT geometry"))}
 Ok(h)
}
fn gpt<R:Read+Seek>(r:&mut Bounded<'_,R>,sectors:u64)->Result<Vec<Partition>>{
 // UEFI GPT requires a minimum 16 KiB entry-array reservation at each end.
 if sectors<68{return Err(bad("Image too small for standard GPT metadata"))}
 let p=gpt_header(&r.sector(1)?,1,sectors-1,sectors)?;
 let b=gpt_header(&r.sector(sectors-1)?,sectors-1,1,sectors)?;
 if p.first!=b.first||p.last!=b.last||p.disk!=b.disk||p.count!=b.count||p.entry!=b.entry||p.array_crc!=b.array_crc{return Err(bad("GPT primary and backup metadata disagree"))}
 let bytes=(p.count as u64).checked_mul(p.entry as u64).ok_or_else(||bad("GPT array length overflow"))?;
 let blocks=(bytes.checked_add(SECTOR-1).ok_or_else(||bad("GPT array overflow"))?/SECTOR).max(32);
 if p.table<2||p.table.checked_add(blocks).is_none_or(|end|end>p.first)||b.table<=b.last||b.table.checked_add(blocks).is_none_or(|end|end>sectors-1){return Err(bad("GPT entry array overlaps data or header"))}
 let read_array=|r:&mut Bounded<'_,R>,lba:u64|r.read(lba.checked_mul(SECTOR).ok_or_else(||bad("GPT array offset overflow"))?,usize::try_from(bytes).map_err(|_|bad("GPT array too large"))?);
 let primary=read_array(r,p.table)?;let backup=read_array(r,b.table)?;
 if crc32(&primary)!=p.array_crc||crc32(&backup)!=b.array_crc||primary!=backup{return Err(bad("GPT entry array CRC or redundancy mismatch"))}
 let mut parts=Vec::new();let mut unique=HashSet::new();
 for (i,e) in primary.chunks_exact(128).enumerate(){
  check(r.cancel)?;
  if e[..16].iter().all(|v|*v==0){continue}
  let id:[u8;16]=e[16..32].try_into().unwrap();let first=le64(e,32);let last=le64(e,40);
  if id==[0;16]||!unique.insert(id)||first<p.first||last>p.last||first>last{return Err(bad("Invalid GPT partition identity or extent"))}
  let units=e[56..128].chunks_exact(2).map(|s|u16::from_le_bytes([s[0],s[1]])).take_while(|n|*n!=0).collect::<Vec<_>>();
  let name=String::from_utf16(&units).map_err(|_|bad("Invalid GPT partition name"))?;
  if name.chars().any(|c|c.is_control()||matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}')){return Err(bad("Unsafe GPT partition label"))}
  parts.push(Partition{number:i as u32+1,start_lba:first,last_lba:last,size_bytes:size(first,last)?,partition_type:guid(&e[..16]),name:(!name.is_empty()).then_some(name),unique_guid:Some(guid(&id))});
 }
 no_overlap(&parts)?;Ok(parts)
}
fn vhd_footer(b:&[u8],file_len:u64)->Result<u64>{
 if &b[..8]!=b"conectix"||be32(b,8)!=2||be32(b,12)!=0x0001_0000||be64(b,16)!=u64::MAX||be32(b,60)!=2||b[84]!=0{return Err(bad("Only standard fixed VHD images are supported"))}
 let checksum=be32(b,64);let mut footer=b.to_vec();footer[64..68].fill(0);let sum=footer.iter().map(|n|*n as u32).sum::<u32>();
 if !sum!=checksum{return Err(bad("VHD footer checksum mismatch"))}
 let original=be64(b,40);let current=be64(b,48);
 if original==0||original%SECTOR!=0||current==0||current%SECTOR!=0||current!=file_len-SECTOR{return Err(bad("VHD virtual size does not match actual fixed file"))}
 Ok(current)
}
pub(crate) fn inspect_reader<R:Read+Seek>(reader:&mut R,len:u64,format:Format,cancel:&CancelToken)->Result<Report>{
 if len<SECTOR||len>MAX_IMAGE+SECTOR||len%SECTOR!=0{return Err(bad("Only bounded 512-byte-sector images are supported"))}
 let mut r=Bounded{reader,len,remaining:MAX_READ,cancel};
 let virtual_bytes=match format{Format::Raw=>{if len>MAX_IMAGE{return Err(bad("Image exceeds review bound"))}
  if len>=2*SECTOR&&&r.sector(len/SECTOR-1)?[..8]==b"conectix"{return Err(bad("VHD footer found; choose a fixed .vhd image"))}len},
  Format::VhdFixed=>{if len<2*SECTOR{return Err(bad("Fixed VHD file too small"))}vhd_footer(&r.read(len-SECTOR,SECTOR as usize)?,len)?}};
 r.len=virtual_bytes;
 let sectors=virtual_bytes/SECTOR;
 let boot=r.sector(0)?;let m=mbr(&boot,sectors)?;
 let mut notes=vec!["Read-only image metadata; partitions are not mounted or opened.","512-byte logical sectors only."];
 let (partition_table,partitions)=if m.protective{("GPT",gpt(&mut r,sectors)?)}else{
  // Fail closed on apparent GPT without its explicit protective MBR.
  if sectors>1&&&r.sector(1)?[..8]==b"EFI PART"{return Err(bad("GPT header without valid protective MBR"))}
  if m.extended{notes.push("Extended MBR containers shown; logical EBR partitions not scanned.");}
  if m.parts.is_empty(){notes.push("No supported partition table detected; unpartitioned files are not validated as filesystems.");("None",m.parts)}else{("MBR",m.parts)}
 };
 Ok(Report{image_format:if format==Format::Raw{"RAW/IMG"}else{"Fixed VHD"},image_bytes:len,virtual_bytes,sector_bytes:SECTOR,partition_table,partitions,notes})
}
#[cfg(target_os="linux")]
pub(crate) struct SelectedDisk{file:super::media_snapshot::PinnedFile,format:Format,len:u64}
#[cfg(target_os="linux")]
impl SelectedDisk{
 pub(crate) fn from_native_selection(path:&std::path::Path,cancel:&CancelToken)->Result<Self>{
  let format=match path.extension().and_then(|s|s.to_str()).map(str::to_ascii_lowercase).as_deref(){Some("raw"|"img")=>Format::Raw,Some("vhd")=>Format::VhdFixed,_=>return Err(bad("Choose RAW, IMG or fixed VHD"))};
  let file=super::media_snapshot::PinnedFile::open(path,cancel)?;
  let handle=file.handle();let len=handle.lock().map_err(|_|bad("Image handle unavailable"))?.metadata()?.len();file.verify(cancel)?;
  if len<SECTOR||len>MAX_IMAGE+SECTOR||len%SECTOR!=0{return Err(bad("Unsupported image size"))}
  Ok(Self{file,format,len})
 }
 pub(crate) fn len(&self)->u64{self.len}
 pub(crate) fn inspect(self,cancel:&CancelToken)->Result<Report>{
  self.file.verify(cancel)?;
  let handle=self.file.handle();
  let result={let mut file=handle.lock().map_err(|_|bad("Image handle unavailable"))?;inspect_reader(&mut *file,self.len,self.format,cancel)};
  self.file.verify(cancel)?;result
 }
}

#[cfg(test)]
mod tests{
 use super::*;
 use std::io::Cursor;
 fn put32(b:&mut[u8],i:usize,n:u32){b[i..i+4].copy_from_slice(&n.to_le_bytes())}
 fn put64(b:&mut[u8],i:usize,n:u64){b[i..i+8].copy_from_slice(&n.to_le_bytes())}
 fn mbr_entry(b:&mut[u8],i:usize,kind:u8,start:u32,count:u32){let o=446+i*16;b[o+4]=kind;put32(b,o+8,start);put32(b,o+12,count);b[510..512].copy_from_slice(&[0x55,0xaa]);}
 fn raw()->Vec<u8>{let mut b=vec![0;100*512];mbr_entry(&mut b,0,0x83,2,10);b}
 fn parse(b:&[u8],format:Format)->Result<Report>{inspect_reader(&mut Cursor::new(b),b.len()as u64,format,&CancelToken::new())}
 fn gpt_header_fixture(current:u64,backup:u64,table:u64,crc:u32)->[u8;512]{
  let mut h=[0;512];h[..8].copy_from_slice(b"EFI PART");put32(&mut h,8,0x0001_0000);put32(&mut h,12,92);put64(&mut h,24,current);put64(&mut h,32,backup);put64(&mut h,40,34);put64(&mut h,48,94);h[56]=9;put64(&mut h,72,table);put32(&mut h,80,128);put32(&mut h,84,128);put32(&mut h,88,crc);let c=crc32(&h[..92]);put32(&mut h,16,c);h
 }
 fn gpt_fixture(first:u64,last:u64,overlap:bool)->Vec<u8>{
  let mut b=vec![0;128*512];mbr_entry(&mut b,0,0xee,1,127);
  let mut entries=vec![0;128*128];entries[0]=1;entries[16]=2;put64(&mut entries,32,first);put64(&mut entries,40,last);
  for(i,u)in "Synthetic".encode_utf16().enumerate(){entries[56+i*2..58+i*2].copy_from_slice(&u.to_le_bytes())}
  if overlap{entries[128]=3;entries[128+16]=4;put64(&mut entries,128+32,45);put64(&mut entries,128+40,55);}
  let c=crc32(&entries);b[2*512..34*512].copy_from_slice(&entries);b[95*512..127*512].copy_from_slice(&entries);
  b[512..1024].copy_from_slice(&gpt_header_fixture(1,127,2,c));b[127*512..].copy_from_slice(&gpt_header_fixture(127,1,95,c));b
 }
 fn fixed_footer(len:u64)->[u8;512]{let mut b=[0;512];b[..8].copy_from_slice(b"conectix");b[8..12].copy_from_slice(&2u32.to_be_bytes());b[12..16].copy_from_slice(&0x0001_0000u32.to_be_bytes());b[16..24].copy_from_slice(&u64::MAX.to_be_bytes());b[40..48].copy_from_slice(&len.to_be_bytes());b[48..56].copy_from_slice(&len.to_be_bytes());b[60..64].copy_from_slice(&2u32.to_be_bytes());fix_footer_crc(&mut b);b}
 fn fix_footer_crc(b:&mut[u8]){b[64..68].fill(0);let c=!b.iter().map(|n|*n as u32).sum::<u32>();b[64..68].copy_from_slice(&c.to_be_bytes());}
 #[test]fn ordinary_mbr_checked_and_extended_container_not_walked(){
  let b=raw();let r=parse(&b,Format::Raw).unwrap();assert_eq!(r.partition_table,"MBR");assert_eq!(r.partitions.len(),1);assert_eq!(r.partitions[0].start_lba,2);assert_eq!(r.partitions[0].last_lba,11);assert_eq!(r.partitions[0].size_bytes,5120);
  let mut bad=b.clone();mbr_entry(&mut bad,0,0x83,90,20);assert!(parse(&bad,Format::Raw).is_err());
  let mut bad=b.clone();mbr_entry(&mut bad,1,7,10,5);assert!(parse(&bad,Format::Raw).is_err());
  let mut bad=b.clone();bad[446]=1;assert!(parse(&bad,Format::Raw).is_err());
  let mut ext=b;mbr_entry(&mut ext,0,0x0f,2,10);assert!(parse(&ext,Format::Raw).unwrap().notes.iter().any(|n|n.contains("not scanned")));
 }
 #[test]fn gpt_redundant_crc_and_real_geometry(){
  assert_eq!(crc32(b"123456789"),0xcbf43926);
  let b=gpt_fixture(40,50,false);let r=parse(&b,Format::Raw).unwrap();assert_eq!(r.partition_table,"GPT");assert_eq!(r.partitions[0].name.as_deref(),Some("Synthetic"));assert_eq!(r.partitions[0].size_bytes,11*512);
  let mut bad=b.clone();bad[2*512+60]^=1;assert!(parse(&bad,Format::Raw).is_err());
  let mut bad=b.clone();bad[127*512+80]^=1;assert!(parse(&bad,Format::Raw).is_err());
  let mut bad=b.clone();bad[95*512+4]^=1;assert!(parse(&bad,Format::Raw).is_err());
  assert!(parse(&gpt_fixture(10,50,false),Format::Raw).is_err());
  assert!(parse(&gpt_fixture(40,100,false),Format::Raw).is_err());
  assert!(parse(&gpt_fixture(40,50,true),Format::Raw).is_err());
  let mut bad=b.clone();mbr_entry(&mut bad,1,7,40,10);assert!(parse(&bad,Format::Raw).is_err());
  let mut bad=b;let h=&mut bad[512..1024];put32(h,80,u32::MAX);put32(h,16,0);let c=crc32(&h[..92]);put32(h,16,c);assert!(parse(&bad,Format::Raw).is_err());
 }
 #[test]fn gpt_crc_valid_but_missing_minimum_array_reservation_rejected(){
  let mut b=vec![0;8*512];mbr_entry(&mut b,0,0xee,1,7);
  let entries=vec![0u8;128];let array=crc32(&entries);
  b[2*512..2*512+128].copy_from_slice(&entries);b[6*512..6*512+128].copy_from_slice(&entries);
  for(current,backup,table)in[(1u64,7u64,2u64),(7,1,6)]{
   let mut h=gpt_header_fixture(current,backup,table,array);
   put64(&mut h,40,3);put64(&mut h,48,5);put32(&mut h,80,1);put32(&mut h,16,0);
   let crc=crc32(&h[..92]);put32(&mut h,16,crc);
   b[current as usize*512..(current as usize+1)*512].copy_from_slice(&h);
  }
  assert!(parse(&b,Format::Raw).is_err());
  // A larger image is still invalid if the actual table is backed by fewer
  // than the minimum 32 reserved sectors before the first usable sector.
  let mut bad=gpt_fixture(40,50,false);
  let h=&mut bad[512..1024];put64(h,72,3);put32(h,16,0);let crc=crc32(&h[..92]);put32(h,16,crc);
  assert!(parse(&bad,Format::Raw).is_err());
 }
 #[test]fn fixed_vhd_footer_checksum_and_no_dynamic_backing(){
  let mut b=raw();let len=b.len()as u64;b.extend_from_slice(&fixed_footer(len));let r=parse(&b,Format::VhdFixed).unwrap();assert_eq!(r.image_bytes,len+512);assert_eq!(r.virtual_bytes,len);assert_eq!(r.partition_table,"MBR");
  assert!(parse(&b,Format::Raw).is_err());
  let mut bad=b.clone();bad[len as usize+80]^=1;assert!(parse(&bad,Format::VhdFixed).is_err());
  let mut bad=b.clone();let f=&mut bad[len as usize..];f[60..64].copy_from_slice(&3u32.to_be_bytes());fix_footer_crc(f);assert!(parse(&bad,Format::VhdFixed).is_err());
  let mut bad=b;let f=&mut bad[len as usize..];f[48..56].copy_from_slice(&(len+512).to_be_bytes());fix_footer_crc(f);assert!(parse(&bad,Format::VhdFixed).is_err());
 }
 #[test]fn bounded_reads_cancel_and_missing_tables(){
  struct Count{data:Cursor<Vec<u8>>,read:u64}
  impl Read for Count{fn read(&mut self,out:&mut[u8])->std::io::Result<usize>{let n=self.data.read(out)?;self.read+=n as u64;Ok(n)}}
  impl Seek for Count{fn seek(&mut self,p:SeekFrom)->std::io::Result<u64>{self.data.seek(p)}}
  let b=gpt_fixture(40,50,false);let len=b.len()as u64;let mut r=Count{data:Cursor::new(b),read:0};
  assert!(inspect_reader(&mut r,len,Format::Raw,&CancelToken::new()).is_ok());assert!(r.read<MAX_READ);
  let cancel=CancelToken::new();cancel.cancel();assert!(matches!(inspect_reader(&mut r,len,Format::Raw,&cancel),Err(ArchiveError::Cancelled)));
  assert!(parse(&[0;513],Format::Raw).is_err());assert_eq!(parse(&[0;1024],Format::Raw).unwrap().partition_table,"None");
 }
 #[cfg(target_os="linux")]
 #[test]fn native_selected_pinned_source_rejects_replacement_links_fifo_and_mutation(){
  use std::{fs,io::{Seek,Write},os::unix::fs::symlink};
  let t=tempfile::tempdir().unwrap();let path=t.path().join("fixture.img");let bytes=raw();fs::write(&path,&bytes).unwrap();
  let cancel=CancelToken::new();let selected=SelectedDisk::from_native_selection(&path,&cancel).unwrap();
  assert_eq!(selected.inspect(&cancel).unwrap().partitions.len(),1);assert_eq!(fs::read(&path).unwrap(),bytes);
  let alias=t.path().join("alias.img");symlink(&path,&alias).unwrap();assert!(SelectedDisk::from_native_selection(&alias,&cancel).is_err());
  let fifo=t.path().join("pipe.img");rustix::fs::mknodat(rustix::fs::CWD,&fifo,rustix::fs::FileType::Fifo,rustix::fs::Mode::RUSR|rustix::fs::Mode::WUSR,0).unwrap();assert!(SelectedDisk::from_native_selection(&fifo,&cancel).is_err());
  let selected=SelectedDisk::from_native_selection(&path,&cancel).unwrap();fs::rename(&path,t.path().join("original.img")).unwrap();fs::write(&path,&bytes).unwrap();assert!(selected.inspect(&cancel).is_err());
  let selected=SelectedDisk::from_native_selection(&path,&cancel).unwrap();let mtime=fs::metadata(&path).unwrap().modified().unwrap();std::thread::sleep(std::time::Duration::from_millis(10));let mut f=fs::OpenOptions::new().write(true).open(&path).unwrap();f.seek(SeekFrom::Start(2000)).unwrap();f.write_all(&[1]).unwrap();f.set_times(fs::FileTimes::new().set_modified(mtime)).unwrap();assert!(selected.inspect(&cancel).is_err());
 }
}
