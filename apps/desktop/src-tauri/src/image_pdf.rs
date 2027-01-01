//! Reconstructed #42 static image-to-PDF candidate. Not byte-identical to lost original.
//! No untrusted PDF parser; no source filesystem access or output publication here.
use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader, Limits};
use image::codecs::png::PngDecoder;
use flate2::{write::ZlibEncoder, Compression};
use std::io::{self, Cursor, Write};
pub const MAX_IMAGE_SOURCE_BYTES:u64=32*1024*1024;
pub const MAX_TOTAL_SOURCE_BYTES:u64=64*1024*1024;
pub const MAX_IMAGES:usize=32;
const MAX_DIM:u32=16_384;
const MAX_PIXELS:u64=16_000_000;
const MAX_TOTAL_PIXELS:u64=32_000_000;
const MAX_PDF:usize=64*1024*1024;
type Result<T>=std::result::Result<T,String>;
fn err(s:&str)->String{s.to_owned()}
fn check_cancel(c:&impl Fn()->bool)->Result<()> {if c(){Err(err("Cancelled"))}else{Ok(())}}
fn dims(w:u32,h:u32)->Result<(u32,u32)>{
    if w==0||h==0||w>MAX_DIM||h>MAX_DIM||u64::from(w)*u64::from(h)>MAX_PIXELS{return Err(err("Image dimensions exceed limit"))}
    Ok((w,h))
}
fn be32(s:&[u8])->u32{u32::from_be_bytes(s.try_into().expect("fixed four-byte slice"))}
fn be16(s:&[u8])->u16{u16::from_be_bytes(s.try_into().expect("fixed two-byte slice"))}
fn png_header(b:&[u8])->Result<(u32,u32)> {
    if !b.starts_with(b"\x89PNG\r\n\x1a\n"){return Err(err("Invalid PNG signature"))}
    let mut at=8;let mut size=None;let mut idat=false;let mut chunks=0;
    while at<b.len(){
        chunks+=1;if chunks>100_000||b.len()-at<12{return Err(err("Malformed PNG chunks"))}
        let n=be32(&b[at..at+4]) as usize;
        let end=at.checked_add(12).and_then(|v|v.checked_add(n)).filter(|&v|v<=b.len()).ok_or_else(||err("Invalid PNG chunk length"))?;
        let kind=&b[at+4..at+8];let data=&b[at+8..end-4];
        if chunks==1&&kind!=b"IHDR"{return Err(err("Missing PNG IHDR"))}
        match kind {
            b"IHDR"=>{if size.is_some()||data.len()!=13||data[8]>8||data[8]==0{return Err(err("Invalid or high-bit-depth PNG"))}
                size=Some(dims(be32(&data[..4]),be32(&data[4..8]))?);}
            b"IDAT"=>{idat=true;}
            b"IEND"=>{if !idat||n!=0||end!=b.len(){return Err(err("Malformed PNG end"))}return size.ok_or_else(||err("Missing PNG dimensions"))}
            // Strict static subset; reject all compressed text/profile, animation and unsupported chunks
            // before codec construction. Decoder validates CRC and pixel structure.
            b"PLTE"|b"tRNS"|b"gAMA"|b"sRGB"|b"cHRM"|b"pHYs"|b"eXIf"|b"bKGD"|b"sBIT"|b"tIME"=>{if n>1024*1024{return Err(err("PNG metadata exceeds limit"))}}
            _=>return Err(err("Unsupported PNG chunk (compressed metadata or animation not supported)"))
        }
        at=end;
    }
    Err(err("Missing PNG end"))
}
fn jpeg_header(b:&[u8])->Result<(u32,u32)>{
    if !b.starts_with(&[0xff,0xd8]){return Err(err("Invalid JPEG signature"))}
    let mut at=2;let mut entropy=false;let mut size=None;let mut scans=0;let mut markers=0;
    while at<b.len(){
        if entropy {
            while at<b.len()&&b[at]!=0xff{at+=1;}
            if at==b.len(){break}
        }else if b[at]!=0xff {return Err(err("Malformed JPEG marker"))}
        while at<b.len()&&b[at]==0xff{at+=1;}
        if at>=b.len(){break}
        let marker=b[at];at+=1;
        if entropy&&(marker==0||matches!(marker,0xd0..=0xd7)){continue}
        entropy=false;markers+=1;
        if markers>4096{return Err(err("Too many JPEG markers"))}
        if marker==0xd9 {
            if at!=b.len()||scans==0{return Err(err("Invalid JPEG end or extra images"))}
            return size.ok_or_else(||err("Missing JPEG dimensions"))
        }
        if b.len()-at<2{return Err(err("Truncated JPEG segment"))}
        let n=be16(&b[at..at+2]) as usize;
        let end=at.checked_add(n).filter(|&v|n>=2&&v<=b.len()).ok_or_else(||err("Invalid JPEG segment length"))?;
        let data=&b[at+2..end];
        match marker {
            0xc0|0xc1|0xc2=>{
                if size.is_some()||scans!=0||data.len()<6||data[0]!=8||!matches!(data[5],1|3)||data.len()!=6+3*usize::from(data[5]){return Err(err("Unsupported JPEG frame or depth"))}
                size=Some(dims(u32::from(be16(&data[3..5])),u32::from(be16(&data[1..3])))?);
            }
            0xda=>{if size.is_none(){return Err(err("JPEG scan precedes dimensions"))}scans+=1;if scans>128{return Err(err("Too many JPEG scans"))}entropy=true;}
            0xc4|0xdb|0xdd|0xe0|0xe1|0xee|0xfe=>{}
            // ICC/MPO (APP2), arithmetic coding, additional frame types and unknown extensions rejected.
            _=>return Err(err("Unsupported JPEG marker"))
        }
        at=end;
    }
    Err(err("Missing JPEG end"))
}
fn preflight(b:&[u8])->Result<(ImageFormat,u32,u32)>{
    if b.is_empty()||b.len() as u64>MAX_IMAGE_SOURCE_BYTES{return Err(err("Image exceeds source limit"))}
    if b.starts_with(b"\x89PNG\r\n\x1a\n"){let (w,h)=png_header(b)?;Ok((ImageFormat::Png,w,h))}
    else if b.starts_with(&[0xff,0xd8]){let (w,h)=jpeg_header(b)?;Ok((ImageFormat::Jpeg,w,h))}
    else{Err(err("Choose static JPEG or PNG"))}
}
fn limits()->Limits{let mut l=Limits::default();l.max_image_width=Some(MAX_DIM);l.max_image_height=Some(MAX_DIM);l.max_alloc=Some(192*1024*1024);l}
fn decode_with(mut d:impl ImageDecoder,w:u32,h:u32)->Result<DynamicImage>{
    if d.dimensions()!=(w,h){return Err(err("Image dimensions changed"))}
    d.set_limits(limits()).map_err(|e|e.to_string())?;
    use image::ColorType::*;
    if !matches!(d.color_type(),L8|La8|Rgb8|Rgba8){return Err(err("Unsupported image colour depth"))}
    let orientation=d.orientation().map_err(|e|e.to_string())?;
    let mut im=DynamicImage::from_decoder(d).map_err(|e|e.to_string())?;
    im.apply_orientation(orientation);
    dims(im.width(),im.height())?;
    Ok(im)
}
struct Capped(Vec<u8>);
impl Capped {fn new()->Self{Self(Vec::new())}}
impl Write for Capped {
    fn write(&mut self,b:&[u8])->io::Result<usize>{if b.len()>MAX_PDF-self.0.len(){return Err(io::Error::other("PDF output exceeds limit"))}self.0.extend_from_slice(b);Ok(b.len())}
    fn flush(&mut self)->io::Result<()>{Ok(())}
}
fn write_io<T>(r:io::Result<T>)->Result<T>{r.map_err(|e|e.to_string())}
fn obj(out:&mut Capped,offsets:&mut Vec<usize>,number:usize)->Result<()>{
    if number!=offsets.len(){return Err(err("PDF object sequence mismatch"))}
    offsets.push(out.0.len());write_io(writeln!(out,"{number} 0 obj"))
}
fn stream(out:&mut Capped,offsets:&mut Vec<usize>,number:usize,dict:&str,data:&[u8])->Result<()>{
    obj(out,offsets,number)?;write_io(writeln!(out,"<< {dict} /Length {} >>\nstream",data.len()))?;
    write_io(out.write_all(data))?;write_io(out.write_all(b"\nendstream\nendobj\n"))
}
/// Ordered static pages, source pixels preserved (no lossy re-encoding), 96 dpi,
/// EXIF orientation, PNG alpha soft mask. Profiles and metadata not preserved.
/// No process memory sandbox; codec limits are best effort after strict header preflight.
pub fn images_to_pdf(sources:&[Vec<u8>],cancel:&impl Fn()->bool)->Result<Vec<u8>>{
    if sources.is_empty()||sources.len()>MAX_IMAGES{return Err(err("Choose 1–32 images"))}
    let mut total_bytes=0u64;let mut total_pixels=0u64;let mut formats=Vec::new();
    for b in sources{check_cancel(cancel)?;total_bytes=total_bytes.checked_add(b.len() as u64).ok_or_else(||err("Source overflow"))?;
        if total_bytes>MAX_TOTAL_SOURCE_BYTES{return Err(err("Aggregate source limit exceeded"))}
        let (f,w,h)=preflight(b)?;total_pixels+=u64::from(w)*u64::from(h);
        if total_pixels>MAX_TOTAL_PIXELS{return Err(err("Aggregate pixel limit exceeded"))}formats.push((f,w,h));}
    let mut out=Capped::new();let mut offsets=vec![0];
    write_io(out.write_all(b"%PDF-1.4\n%\xe2\xe3\xcf\xd3\n"))?;
    obj(&mut out,&mut offsets,1)?;write_io(out.write_all(b"<< /Type /Catalog /Pages 2 0 R >>\nendobj\n"))?;
    obj(&mut out,&mut offsets,2)?;write_io(write!(out,"<< /Type /Pages /Count {} /Kids [",sources.len()))?;
    for i in 0..sources.len(){write_io(write!(out,"{} 0 R ",3+i*4))?;}
    write_io(out.write_all(b"] >>\nendobj\n"))?;
    for (i,(b,(f,w,h))) in sources.iter().zip(formats).enumerate(){
        check_cancel(cancel)?;
        let im=if f==ImageFormat::Png{
            let d=PngDecoder::with_limits(Cursor::new(b.as_slice()),limits()).map_err(|e|e.to_string())?;
            if d.is_apng().map_err(|e|e.to_string())?{return Err(err("Animated PNG unsupported"))}
            decode_with(d,w,h)?
        }else{
            let mut reader=ImageReader::with_format(Cursor::new(b.as_slice()),f);reader.limits(limits());
            decode_with(reader.into_decoder().map_err(|e|e.to_string())?,w,h)?
        };
        let (w,h)=(im.width(),im.height());let rgba=im.into_rgba8();
        let mut rgb=ZlibEncoder::new(Capped::new(),Compression::fast());
        let mut alpha=ZlibEncoder::new(Capped::new(),Compression::fast());
        let mut row_rgb=vec![0;w as usize*3];let mut row_alpha=vec![0;w as usize];
        for row in rgba.as_raw().chunks_exact(w as usize*4){check_cancel(cancel)?;for (x,p) in row.chunks_exact(4).enumerate(){row_rgb[x*3..x*3+3].copy_from_slice(&p[..3]);row_alpha[x]=p[3];}
            write_io(rgb.write_all(&row_rgb))?;write_io(alpha.write_all(&row_alpha))?;}
        let rgb=write_io(rgb.finish())?.0;let alpha=write_io(alpha.finish())?.0;
        drop(rgba);
        let n=3+i*4;let (pw,ph)=(f64::from(w)*0.75,f64::from(h)*0.75);
        obj(&mut out,&mut offsets,n)?;
        write_io(writeln!(out,"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {pw} {ph}] /Resources << /XObject << /Im0 {} 0 R >> >> /Contents {} 0 R >>\nendobj",n+2,n+1))?;
        let content=format!("q\n{pw} 0 0 {ph} 0 0 cm\n/Im0 Do\nQ\n");
        stream(&mut out,&mut offsets,n+1,"",content.as_bytes())?;
        stream(&mut out,&mut offsets,n+2,&format!("/Type /XObject /Subtype /Image /Width {w} /Height {h} /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /FlateDecode /SMask {} 0 R",n+3),&rgb)?;
        stream(&mut out,&mut offsets,n+3,&format!("/Type /XObject /Subtype /Image /Width {w} /Height {h} /ColorSpace /DeviceGray /BitsPerComponent 8 /Filter /FlateDecode"),&alpha)?;
    }
    check_cancel(cancel)?;let xref=out.0.len();
    write_io(writeln!(out,"xref\n0 {}\n0000000000 65535 f ",offsets.len()))?;
    for x in offsets.iter().skip(1){write_io(writeln!(out,"{x:010} 00000 n "))?;}
    write_io(writeln!(out,"trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF",offsets.len()))?;
    Ok(out.0)
}

#[cfg(test)]
mod tests{
    use super::*;
    #[test]fn no_sources(){assert!(images_to_pdf(&[],&||false).is_err())}
    #[test]fn oversized_header(){
        let mut png=b"\x89PNG\r\n\x1a\n".to_vec();png.extend_from_slice(&13u32.to_be_bytes());png.extend_from_slice(b"IHDR");png.extend_from_slice(&99_999u32.to_be_bytes());png.extend_from_slice(&1u32.to_be_bytes());png.extend_from_slice(&[8,6,0,0,0]);png.extend_from_slice(&[0;4]);
        assert!(preflight(&png).unwrap_err().contains("dimensions"));
    }
    #[test]fn real_png(){
        let image=image::RgbaImage::from_pixel(3,2,image::Rgba([255,30,10,128]));
        let mut encoded=Cursor::new(Vec::new());DynamicImage::ImageRgba8(image).write_to(&mut encoded,ImageFormat::Png).unwrap();
        let source=encoded.into_inner();let original=source.clone();
        let pdf=images_to_pdf(&[source.clone(),source.clone()],&||false).unwrap();
        assert_eq!(source,original);assert!(pdf.starts_with(b"%PDF-1.4"));assert!(pdf.ends_with(b"%%EOF\n"));
        assert!(pdf.windows(8).any(|s|s==b"/Count 2"));assert!(pdf.windows(6).any(|s|s==b"/SMask"));
    }
    #[test]fn cancellation(){assert!(images_to_pdf(&[vec![1]],&||true).unwrap_err().contains("Cancelled"))}
}
