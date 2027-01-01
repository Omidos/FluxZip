//! Bounded static image conversion helpers for a trusted, descriptor-pinned native adapter.
//! Reuses resize orientation, dimensions and alpha-aware scaling; no source or destination I/O here.
use crate::image_resize::{self, ResizeCancellation, ResizeError, ResizeOptions, ResizePlan};
use image::{DynamicImage,ImageDecoder,ImageEncoder,ImageFormat,ImageReader,ExtendedColorType,Limits};
use image::codecs::{png::{PngDecoder,PngEncoder},webp::{WebPDecoder,WebPEncoder},jpeg::JpegEncoder,bmp::BmpEncoder};
use std::{io::{self,Cursor,Write},path::Path};
pub const MAX_SOURCE_BYTES:u64=16*1024*1024;
pub const MAX_ENCODED_BYTES:usize=32*1024*1024;
const MAX_DIM:u32=16_384;
const MAX_PIXELS:u64=16_000_000;
type Result<T>=std::result::Result<T,ResizeError>;
type PreflightResult<T>=std::result::Result<T,String>;
fn err(s:&str)->String{s.to_owned()}
#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub enum OutputFormat{Preserve,Png,Jpeg{quality:u8},WebP,Bmp}
#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub struct ConversionOptions{pub resize:ResizeOptions,pub output:OutputFormat}
impl Default for ConversionOptions{fn default()->Self{Self{resize:ResizeOptions::default(),output:OutputFormat::Preserve}}}
fn cancelled(c:&impl ResizeCancellation)->Result<()>{if c.is_cancelled(){Err(ResizeError::Cancelled)}else{Ok(())}}
fn dims(w:u32,h:u32)->PreflightResult<(u32,u32)>{
    if w==0||h==0||w>MAX_DIM||h>MAX_DIM||u64::from(w)*u64::from(h)>MAX_PIXELS{return Err(err("Image dimensions exceed limit"))}
    Ok((w,h))
}
fn be32(s:&[u8])->u32{u32::from_be_bytes(s.try_into().expect("fixed four-byte slice"))}
fn be16(s:&[u8])->u16{u16::from_be_bytes(s.try_into().expect("fixed two-byte slice"))}
fn png_header(b:&[u8])->PreflightResult<(u32,u32)> {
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
            b"PLTE"|b"tRNS"|b"gAMA"|b"sRGB"|b"cHRM"|b"pHYs"|b"eXIf"|b"bKGD"|b"sBIT"|b"tIME"|b"tEXt"=>{if n>1024*1024{return Err(err("PNG metadata exceeds limit"))}}
            _=>return Err(err("Unsupported PNG chunk (compressed metadata or animation not supported)"))
        }
        at=end;
    }
    Err(err("Missing PNG end"))
}
fn jpeg_header(b:&[u8])->PreflightResult<(u32,u32)>{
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
fn preflight(b:&[u8],limit:u64)->PreflightResult<(ImageFormat,u32,u32)>{
    if b.is_empty()||b.len() as u64>limit{return Err(err("Image exceeds source limit"))}
    if b.starts_with(b"\x89PNG\r\n\x1a\n"){let (w,h)=png_header(b)?;Ok((ImageFormat::Png,w,h))}
    else if b.starts_with(&[0xff,0xd8]){let (w,h)=jpeg_header(b)?;Ok((ImageFormat::Jpeg,w,h))}
    else if b.starts_with(b"RIFF") {let (w,h)=webp_header(b)?;Ok((ImageFormat::WebP,w,h))}
    else if b.starts_with(b"BM") {let (w,h)=bmp_header(b)?;Ok((ImageFormat::Bmp,w,h))}
    else{Err(err("Choose static JPEG, PNG, WebP or BMP"))}
}

fn le16(s:&[u8])->u16{u16::from_le_bytes(s.try_into().expect("fixed two-byte slice"))}
fn le32(s:&[u8])->u32{u32::from_le_bytes(s.try_into().expect("fixed four-byte slice"))}
fn le24(s:&[u8])->u32{u32::from(s[0])|(u32::from(s[1])<<8)|(u32::from(s[2])<<16)}
fn webp_header(b:&[u8])->PreflightResult<(u32,u32)>{
    if b.len()<12||!b.starts_with(b"RIFF")||&b[8..12]!=b"WEBP"||u64::from(le32(&b[4..8]))+8!=b.len() as u64{return Err(err("Malformed WebP RIFF"))}
    let mut at=12;let mut image=None;let mut canvas=None;let mut alpha=false;let mut vp8_lossless=false;let mut lossless_alpha=false;let mut exif=false;let mut count=0;
    while at<b.len(){
        count+=1;if count>32||b.len()-at<8{return Err(err("Malformed WebP chunk layout"))}
        let n=le32(&b[at+4..at+8]) as usize;
        let end=at.checked_add(8).and_then(|v|v.checked_add(n)).filter(|&v|v<=b.len()).ok_or_else(||err("Invalid WebP chunk length"))?;
        let padded=end.checked_add(n&1).filter(|&v|v<=b.len()).ok_or_else(||err("Invalid WebP padding"))?;
        if n&1!=0&&b[end]!=0{return Err(err("Invalid WebP padding"))}
        let kind=&b[at..at+4];let data=&b[at+8..end];
        match kind {
            b"VP8X"=>{
                // Disable all non-static/colour-profile/XMP flags and reserved bits.
                if count!=1||n!=10||data[0]&!0x18!=0||data[1..4]!=[0,0,0]{return Err(err("Unsupported WebP feature or animation"))}
                canvas=Some((dims(le24(&data[4..7])+1,le24(&data[7..10])+1)?,data[0]));
            }
            b"VP8 "=>{
                if image.is_some()||n<10||data[0]&1!=0||data[3..6]!=[0x9d,1,0x2a]{return Err(err("Invalid or multiple WebP image frames"))}
                image=Some(dims(u32::from(le16(&data[6..8])&0x3fff),u32::from(le16(&data[8..10])&0x3fff))?);
            }
            b"VP8L"=>{
                if image.is_some()||alpha||n<5||data[0]!=0x2f{return Err(err("Invalid or multiple lossless WebP frames"))}
                let bits=le32(&data[1..5]);if bits>>29!=0{return Err(err("Unsupported WebP lossless version"))}
                image=Some(dims((bits&0x3fff)+1,((bits>>14)&0x3fff)+1)?);vp8_lossless=true;lossless_alpha=(bits&(1<<28))!=0;
            }
            b"ALPH"=>{if canvas.is_none()||image.is_some()||alpha||n==0{return Err(err("Invalid WebP alpha chunk"))}alpha=true;}
            b"EXIF"=>{if canvas.is_none()||image.is_none()||exif||n>1024*1024{return Err(err("Invalid WebP EXIF metadata"))}exif=true;}
            _=>return Err(err("Unsupported WebP chunk (animation, ICC, or XMP)"))
        }
        at=padded;
    }
    let size=image.ok_or_else(||err("Missing WebP image"))?;
    if let Some((view,flags))=canvas {if view!=size||exif!=(flags&0x08!=0)||((if vp8_lossless{lossless_alpha}else{alpha})!=(flags&0x10!=0)){return Err(err("WebP canvas/frame dimensions or alpha flag mismatch"))}}
    else if alpha{return Err(err("WebP alpha requires extended canvas"))}
    Ok(size)
}
fn bmp_header(b:&[u8])->PreflightResult<(u32,u32)>{
    if b.len()<54||!b.starts_with(b"BM")||u64::from(le32(&b[2..6]))!=b.len() as u64{return Err(err("Malformed BMP file"))}
    let offset=le32(&b[10..14]) as usize;let dib=le32(&b[14..18]) as usize;
    if !matches!(dib,40|108)||b.len()<14+dib||offset<14+dib||offset>b.len(){return Err(err("Unsupported BMP header"))}
    let w=i32::from_le_bytes(b[18..22].try_into().unwrap());let signed_h=i32::from_le_bytes(b[22..26].try_into().unwrap());
    if w<=0||signed_h==0||signed_h==i32::MIN||le16(&b[26..28])!=1{return Err(err("Invalid BMP dimensions/planes"))}
    let (w,h)=dims(w as u32,signed_h.unsigned_abs())?;
    let bits=le16(&b[28..30]);let compression=le32(&b[30..34]);
    let standard_alpha=dib==108&&bits==32&&compression==3&&[le32(&b[54..58]),le32(&b[58..62]),le32(&b[62..66]),le32(&b[66..70])]==[0x00ff0000,0x0000ff00,0x000000ff,0xff000000];
    if !(bits==24&&compression==0||standard_alpha){return Err(err("Only uncompressed 24-bit or explicit standard-alpha 32-bit BMP is supported"))}
    let stride=((u64::from(w)*u64::from(bits)+31)/32)*4;
    if u64::try_from(offset).unwrap()+stride*u64::from(h)!=b.len() as u64{return Err(err("BMP pixel region does not match dimensions"))}
    Ok((w,h))
}
fn limits()->Limits{let mut l=Limits::default();l.max_image_width=Some(MAX_DIM);l.max_image_height=Some(MAX_DIM);l.max_alloc=Some(192*1024*1024);l}
pub(crate) fn decode_bounded_bytes(bytes:&[u8])->Result<(DynamicImage,ImageFormat,Vec<&'static str>)>{decode_bounded_with_limit(bytes,MAX_SOURCE_BYTES)}
fn decode_bounded_with_limit(bytes:&[u8],limit:u64)->Result<(DynamicImage,ImageFormat,Vec<&'static str>)>{
    let (format,w,h)=preflight(bytes,limit).map_err(|_|ResizeError::Unsupported("Unsupported or malformed static image: dimensions, animation, compressed/unsupported metadata or format"))?;
    fn decode(d:impl ImageDecoder,w:u32,h:u32)->Result<(DynamicImage,Vec<&'static str>)>{
        if d.dimensions()!=(w,h){return Err(ResizeError::Invalid("Preflight/codec dimensions differ"))}
        image_resize::decode_with(d)
    }
    let (pixels,warnings)=match format{
        ImageFormat::Png=>{let d=PngDecoder::with_limits(Cursor::new(bytes),limits())?;if d.is_apng()?{return Err(ResizeError::Unsupported("Animated PNG unsupported"))}decode(d,w,h)?}
        ImageFormat::WebP=>{let d=WebPDecoder::new(Cursor::new(bytes))?;if d.has_animation(){return Err(ResizeError::Unsupported("Animated WebP unsupported"))}decode(d,w,h)?}
        _=>{let mut reader=ImageReader::with_format(Cursor::new(bytes),format);reader.limits(limits());decode(reader.into_decoder()?,w,h)?}
    };
    Ok((pixels,format,warnings))
}
fn choice(input:ImageFormat,alpha:bool,output:OutputFormat)->Result<(ImageFormat,&'static str,u8)> {
    match output{
        OutputFormat::Preserve=>Ok(match input{
            ImageFormat::Jpeg=>(input,"jpg",75),ImageFormat::WebP=>(input,"webp",0),
            ImageFormat::Bmp if !alpha=>(input,"bmp",0),_=>(ImageFormat::Png,"png",0)}),
        OutputFormat::Png=>Ok((ImageFormat::Png,"png",0)),
        OutputFormat::Jpeg{quality} if (1..=100).contains(&quality)=>Ok((ImageFormat::Jpeg,"jpg",quality)),
        OutputFormat::Jpeg{..}=>Err(ResizeError::Invalid("JPEG quality must be 1–100")),
        OutputFormat::WebP=>Ok((ImageFormat::WebP,"webp",0)),
        OutputFormat::Bmp=>Ok((ImageFormat::Bmp,"bmp",0)),
    }
}
fn plan(path:&Path,dir:&Path,opts:ConversionOptions,pixels:&DynamicImage,input:ImageFormat,mut warnings:Vec<&'static str>)->Result<(ResizePlan,u8)>{
    let original=(pixels.width(),pixels.height());let target=image_resize::target_dimensions(original,opts.resize)?;
    let transparent=image_resize::contains_transparency(pixels);
    let (format,ext,quality)=choice(input,pixels.has_alpha(),opts.output)?;
    if format==ImageFormat::Bmp&&transparent{return Err(ResizeError::Unsupported("BMP output supports only opaque images; choose PNG or WebP to preserve alpha"))}
    if format==ImageFormat::Jpeg{
        warnings.push("JPEG is lossy; it can reduce image quality");
        if transparent{warnings.push("JPEG cannot preserve transparency; pixels are composited onto WHITE")}
    }
    if opts.output==OutputFormat::Preserve&&format!=input{warnings.push("BMP with alpha is saved as PNG to retain transparency")}
    let mut name=path.file_stem().filter(|x|!x.is_empty()).ok_or(ResizeError::Invalid("Input has no valid file name"))?.to_os_string();
    name.push(format!("-{}x{}.{}",target.0,target.1,ext));
    Ok((ResizePlan{original,target,destination:dir.join(name),format,warnings},quality))
}
pub(crate) fn preview_snapshot(path:&Path,dir:&Path,opts:ConversionOptions,bytes:&[u8],cancel:&impl ResizeCancellation)->Result<ResizePlan>{
    cancelled(cancel)?;let (pixels,input,warnings)=decode_bounded_bytes(bytes)?;cancelled(cancel)?;Ok(plan(path,dir,opts,&pixels,input,warnings)?.0)
}
struct Capped(Vec<u8>);
impl Write for Capped {
    fn write(&mut self,bytes:&[u8])->io::Result<usize>{if bytes.len()>MAX_ENCODED_BYTES-self.0.len(){return Err(io::Error::other("Encoded image exceeds output limit"))}self.0.extend_from_slice(bytes);Ok(bytes.len())}
    fn flush(&mut self)->io::Result<()>{Ok(())}
}
fn white_rgb(pixels:&image::RgbaImage,cancel:&impl ResizeCancellation)->Result<Vec<u8>>{
    let mut rgb=Vec::with_capacity(pixels.width() as usize*pixels.height() as usize*3);
    for row in pixels.as_raw().chunks_exact(pixels.width() as usize*4){
        cancelled(cancel)?;
        for p in row.chunks_exact(4){let a=u32::from(p[3]);for &c in &p[..3]{rgb.push(((u32::from(c)*a+255*(255-a)+127)/255) as u8)}}
    }Ok(rgb)
}
pub(crate) fn encode_snapshot(path:&Path,dir:&Path,opts:ConversionOptions,bytes:&[u8],cancel:&impl ResizeCancellation)->Result<(ResizePlan,Vec<u8>)>{
    cancelled(cancel)?;let (pixels,input,warnings)=decode_bounded_bytes(bytes)?;
    let (plan,quality)=plan(path,dir,opts,&pixels,input,warnings)?;
    let rgba=image_resize::scale(pixels,plan.target).into_rgba8();
    cancelled(cancel)?;
    let (w,h)=plan.target;let mut out=Capped(Vec::new());
    match plan.format{
        ImageFormat::Png=>PngEncoder::new(&mut out).write_image(rgba.as_raw(),w,h,ExtendedColorType::Rgba8)?,
        ImageFormat::WebP=>WebPEncoder::new_lossless(&mut out).write_image(rgba.as_raw(),w,h,ExtendedColorType::Rgba8)?,
        ImageFormat::Jpeg=>{let rgb=white_rgb(&rgba,cancel)?;JpegEncoder::new_with_quality(&mut out,quality).encode(&rgb,w,h,ExtendedColorType::Rgb8)?;}
        ImageFormat::Bmp=>{
            if rgba.pixels().any(|p|p.0[3]!=255){return Err(ResizeError::Unsupported("BMP cannot safely retain transparency"))}
            let rgb=white_rgb(&rgba,cancel)?;BmpEncoder::new(&mut out).encode(&rgb,w,h,ExtendedColorType::Rgb8)?;
        }
        _=>return Err(ResizeError::Unsupported("Unknown output format"))
    }
    cancelled(cancel)?;
    let (verified,format,_)=decode_bounded_with_limit(&out.0,MAX_ENCODED_BYTES as u64)?;
    if format!=plan.format||(verified.width(),verified.height())!=plan.target{return Err(ResizeError::Invalid("Encoded image format/dimensions verification failed"))}
    let checked=verified.into_rgba8();
    if plan.format==ImageFormat::Jpeg{
        if checked.pixels().any(|p|p.0[3]!=255){return Err(ResizeError::Invalid("JPEG output must be opaque"))}
    }else if rgba.as_raw()!=checked.as_raw(){return Err(ResizeError::Invalid("Lossless image verification failed"))}
    cancelled(cancel)?;Ok((plan,out.0))
}

#[cfg(test)]
mod tests{
    use super::*;
    use std::{path::Path,sync::atomic::AtomicBool};
    use image::{RgbaImage,RgbImage,Rgba,Rgb};
    fn rgba()->RgbaImage{let mut p=RgbaImage::new(4,3);for(x,y,v)in p.enumerate_pixels_mut(){*v=Rgba([(x*50)as u8,(y*70)as u8,30,if x==0{0}else if x==1{128}else{255}]);}p}
    fn png(p:&RgbaImage)->Vec<u8>{let mut b=Vec::new();PngEncoder::new(&mut b).write_image(p.as_raw(),p.width(),p.height(),ExtendedColorType::Rgba8).unwrap();b}
    fn opts(output:OutputFormat)->ConversionOptions{ConversionOptions{resize:ResizeOptions{mode:image_resize::SizeMode::Percent(100),keep_aspect:true,allow_upscale:false},output}}
    fn convert(b:&[u8],output:OutputFormat)->(ResizePlan,Vec<u8>){encode_snapshot(Path::new("/fixture/source.png"),Path::new("/fixture/new"),opts(output),b,&AtomicBool::new(false)).unwrap()}
    #[test]fn png_webp_lossless_alpha_round_trip(){
        let source=png(&rgba());let original=source.clone();
        let (plan,webp)=convert(&source,OutputFormat::WebP);assert_eq!(plan.format,ImageFormat::WebP);assert_eq!(plan.destination.file_name().unwrap(),"source-4x3.webp");
        let (p,decoded_png)=convert(&webp,OutputFormat::Png);assert_eq!(p.target,(4,3));
        assert_eq!(image::load_from_memory(&decoded_png).unwrap().into_rgba8().as_raw(),rgba().as_raw());
        assert_eq!(source,original);
    }
    #[test]fn jpeg_white_alpha_quality_and_warning(){
        let source=png(&RgbaImage::from_pixel(16,16,Rgba([255,0,0,0])));
        let (plan,high)=convert(&source,OutputFormat::Jpeg{quality:95});
        assert!(plan.warnings.iter().any(|w|w.contains("WHITE")));assert!(plan.warnings.iter().any(|w|w.contains("lossy")));
        let im=image::load_from_memory(&high).unwrap().into_rgb8();assert!(im.as_raw().iter().all(|&v|v>=250));
        let opaque=png(&RgbaImage::from_fn(64,64,|x,y|Rgba([(x*31+y*11)as u8,(y*31)as u8,(x*17)as u8,255])));
        let (_,low)=convert(&opaque,OutputFormat::Jpeg{quality:10});let (_,high)=convert(&opaque,OutputFormat::Jpeg{quality:95});assert_ne!(low,high);
        assert!(encode_snapshot(Path::new("source.png"),Path::new("new"),opts(OutputFormat::Jpeg{quality:0}),&opaque,&AtomicBool::new(false)).is_err());
    }
    #[test]fn bmp_opaque_roundtrip_and_transparency_rejected(){
        let rgb=RgbImage::from_fn(5,3,|x,y|Rgb([(x*40)as u8,(y*50)as u8,125]));
        let mut bmp=Vec::new();BmpEncoder::new(&mut bmp).encode(rgb.as_raw(),5,3,ExtendedColorType::Rgb8).unwrap();
        let (_,p)=convert(&bmp,OutputFormat::Png);assert_eq!(image::load_from_memory(&p).unwrap().into_rgb8().as_raw(),rgb.as_raw());
        let (_,b)=convert(&p,OutputFormat::Bmp);assert_eq!(image::load_from_memory(&b).unwrap().into_rgb8().as_raw(),rgb.as_raw());
        assert!(encode_snapshot(Path::new("source.png"),Path::new("new"),opts(OutputFormat::Bmp),&png(&rgba()),&AtomicBool::new(false)).is_err());
    }
    #[test]fn oriented_jpeg_resizes_and_preview_matches_actual(){
        let b=include_bytes!("image_resize/fixtures/oriented.jpg");let (src,format,_)=decode_bounded_bytes(b).unwrap();assert_eq!(format,ImageFormat::Jpeg);
        // Existing synthetic EXIF fixture has unequal displayed dimensions.
        let opts=ConversionOptions{resize:ResizeOptions{mode:image_resize::SizeMode::Width(2),keep_aspect:true,allow_upscale:false},output:OutputFormat::Png};
        let cancel=AtomicBool::new(false);let path=Path::new("exif.jpg");let dir=Path::new("new");
        let preview=preview_snapshot(path,dir,opts,b,&cancel).unwrap();
        let (actual,out)=encode_snapshot(path,dir,opts,b,&cancel).unwrap();assert_eq!(preview,actual);assert_eq!(actual.original,(src.width(),src.height()));
        assert_eq!(image::load_from_memory(&out).unwrap().width(),actual.target.0);
    }
    #[test]fn malformed_and_resource_limits_fail_before_decoder(){
        let b=png(&rgba());assert!(preflight(&b,1).is_err());
        let mut huge=b.clone();huge[16..20].copy_from_slice(&99_999u32.to_be_bytes());assert!(preflight(&huge,MAX_SOURCE_BYTES).unwrap_err().contains("dimensions"));
        let mut metadata=b.clone();let mut x=Vec::new();x.extend_from_slice(&0u32.to_be_bytes());x.extend_from_slice(b"iCCP");x.extend_from_slice(&[0;4]);metadata.splice(33..33,x);assert!(preflight(&metadata,MAX_SOURCE_BYTES).is_err());
        let mut malformed=b.clone();malformed.push(0);assert!(preflight(&malformed,MAX_SOURCE_BYTES).is_err());
        let (_,mut webp)=convert(&b,OutputFormat::WebP);webp[4]=0;assert!(preflight(&webp,MAX_SOURCE_BYTES).is_err());
        assert!(encode_snapshot(Path::new("source.png"),Path::new("new"),opts(OutputFormat::Png),&b,&AtomicBool::new(true)).is_err());
    }
}
