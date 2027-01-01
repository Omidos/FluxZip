//! Export a single already-rendered canvas as a static PNG. Never opens/parses PDF.
use image::{DynamicImage,ImageDecoder,ImageEncoder,Limits};
use image::codecs::png::{PngDecoder,PngEncoder};
use std::io::{self,Cursor,Write};
pub const MAX_INPUT:usize=8*1024*1024;
pub const MAX_OUTPUT:usize=8*1024*1024;
const MAX_W:u32=1200;
const MAX_H:u32=1500;
type Result<T>=std::result::Result<T,String>;
fn u32be(b:&[u8])->u32{u32::from_be_bytes(b.try_into().expect("fixed four-byte slice"))}
fn dimensions(bytes:&[u8])->Result<(u32,u32)>{
    if bytes.is_empty()||bytes.len()>MAX_INPUT||!bytes.starts_with(b"\x89PNG\r\n\x1a\n"){return Err("Expected bounded static PNG".into())}
    let mut at=8;let mut size=None;let mut data=false;let mut count=0;
    while at<bytes.len(){
        count+=1;if count>10_000||bytes.len()-at<12{return Err("Invalid PNG chunk layout".into())}
        let n=u32be(&bytes[at..at+4]) as usize;
        let end=at.checked_add(12).and_then(|v|v.checked_add(n)).filter(|&v|v<=bytes.len()).ok_or("Invalid PNG chunk length")?;
        let kind=&bytes[at+4..at+8];let chunk=&bytes[at+8..end-4];
        if count==1&&kind!=b"IHDR"{return Err("Missing PNG dimensions".into())}
        match kind {
            b"IHDR"=>{
                if size.is_some()||n!=13||chunk[8]!=8||!matches!(chunk[9],2|6)||chunk[10..13]!=[0,0,0]{return Err("Only static 8-bit RGB/RGBA canvas PNG is supported".into())}
                let (w,h)=(u32be(&chunk[..4]),u32be(&chunk[4..8]));
                if w==0||h==0||w>MAX_W||h>MAX_H{return Err("Rendered page exceeds dimension limit".into())}
                size=Some((w,h));
            }
            b"IDAT"=>{data=true;}
            b"IEND"=>{if n!=0||!data||end!=bytes.len(){return Err("Invalid PNG end".into())}return size.ok_or("Missing dimensions".into());}
            // Browser canvas encoders may emit noncompressed colour/density metadata.
            b"sRGB"|b"pHYs"|b"gAMA"|b"cHRM"=>{if n>64{return Err("PNG metadata exceeds limit".into())}}
            _=>return Err("Unsupported PNG chunk; no compressed metadata, animation or embedded content".into())
        }
        at=end;
    }
    Err("Missing PNG end".into())
}
struct Capped(Vec<u8>);
impl Write for Capped {
    fn write(&mut self,bytes:&[u8])->io::Result<usize>{if bytes.len()>MAX_OUTPUT-self.0.len(){return Err(io::Error::other("PNG output exceeds limit"))}self.0.extend_from_slice(bytes);Ok(bytes.len())}
    fn flush(&mut self)->io::Result<()>{Ok(())}
}
pub fn validate_and_reencode(bytes:&[u8],cancel:&impl Fn()->bool)->Result<Vec<u8>>{
    if cancel(){return Err("Cancelled".into())}
    let (w,h)=dimensions(bytes)?;
    let mut limits=Limits::default();limits.max_image_width=Some(MAX_W);limits.max_image_height=Some(MAX_H);limits.max_alloc=Some(32*1024*1024);
    let decoder=PngDecoder::with_limits(Cursor::new(bytes),limits).map_err(|e|e.to_string())?;
    if decoder.dimensions()!=(w,h)||decoder.is_apng().map_err(|e|e.to_string())?{return Err("PNG changed dimensions or contains animation".into())}
    let pixels=DynamicImage::from_decoder(decoder).map_err(|e|e.to_string())?.into_rgba8();
    if cancel(){return Err("Cancelled".into())}
    // Re-encode pixels, stripping all source metadata. Never persist renderer's raw bytes.
    let mut out=Capped(Vec::new());
    PngEncoder::new(&mut out).write_image(pixels.as_raw(),w,h,image::ExtendedColorType::Rgba8).map_err(|e|e.to_string())?;
    if cancel(){return Err("Cancelled".into())}
    Ok(out.0)
}
#[cfg(test)]
mod tests{
    use super::*;
    fn png()->Vec<u8>{let mut b=Vec::new();PngEncoder::new(&mut b).write_image(&[255,0,5,120,0,255,1,255],2,1,image::ExtendedColorType::Rgba8).unwrap();b}
    #[test]fn real_png_pixels(){let b=png();let out=validate_and_reencode(&b,&||false).unwrap();let decoded=image::load_from_memory(&out).unwrap().into_rgba8();assert_eq!(decoded.dimensions(),(2,1));assert_eq!(decoded.as_raw(),&[255,0,5,120,0,255,1,255]);}
    #[test]fn rejects_oversize_and_trailing(){let mut b=png();b[16..20].copy_from_slice(&1201u32.to_be_bytes());assert!(validate_and_reencode(&b,&||false).is_err());let mut c=png();c.push(0);assert!(validate_and_reencode(&c,&||false).is_err());}
    #[test]fn rejects_compressed_metadata_before_decode(){let mut b=png();let pos=33;let mut injected=Vec::new();injected.extend_from_slice(&0u32.to_be_bytes());injected.extend_from_slice(b"iCCP");injected.extend_from_slice(&[0;4]);b.splice(pos..pos,injected);assert!(validate_and_reencode(&b,&||false).unwrap_err().contains("Unsupported PNG chunk"));}
    #[test]fn cancellation(){assert!(validate_and_reencode(&png(),&||true).unwrap_err().contains("Cancelled"));}
}
