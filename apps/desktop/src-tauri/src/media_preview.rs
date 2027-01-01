//! Self-contained Linux audio admission only. Trim metadata/container extras
//! before giving bytes to the OS webview decoder. Never open external URLs.
const LIMIT:usize=4*1024*1024;
pub(super) fn preview(ext:&str,d:&[u8])->Option<(&'static str,Vec<u8>)>{
    if d.len()>LIMIT{return None}
    match ext {
        "wav"=>Some(("audio/wav",pcm_wave(d)?)),
        "mp3"=>Some(("audio/mpeg",mpeg_frames(d)?.to_vec())),
        _=>None,
    }
}

// Complete, bounded RIFF/WAVE PCM structure. Reconstruct only fmt/data, so
// metadata, playlist-like ancillary chunks and tags cannot reach the decoder.
fn pcm_wave(d:&[u8])->Option<Vec<u8>>{
    if d.get(..4)?!=b"RIFF"||d.get(8..12)?!=b"WAVE"{return None}
    let size=u32::from_le_bytes(d.get(4..8)?.try_into().ok()?) as usize;
    if size.checked_add(8)?!=d.len(){return None}
    let(mut i,mut fmt,mut samples)=(12usize,None,None);
    for _ in 0..1024{
        if i==d.len(){break}
        let id=d.get(i..i.checked_add(4)?)?;
        let n=u32::from_le_bytes(d.get(i.checked_add(4)?..i.checked_add(8)?)?.try_into().ok()?) as usize;
        let start=i.checked_add(8)?;
        let chunk=d.get(start..start.checked_add(n)?)?;
        if id==b"fmt "{
            if fmt.is_some()||!matches!(n,16|18)||u16::from_le_bytes(chunk.get(0..2)?.try_into().ok()?)!=1{return None}
            let channels=u16::from_le_bytes(chunk.get(2..4)?.try_into().ok()?);
            let rate=u32::from_le_bytes(chunk.get(4..8)?.try_into().ok()?);
            let byte_rate=u32::from_le_bytes(chunk.get(8..12)?.try_into().ok()?);
            let align=u16::from_le_bytes(chunk.get(12..14)?.try_into().ok()?);
            let bits=u16::from_le_bytes(chunk.get(14..16)?.try_into().ok()?);
            if n==18&&chunk.get(16..18)?!=[0,0]{return None}
            if !(1..=8).contains(&channels)||!(8000..=192000).contains(&rate)||
                !matches!(bits,8|16|24|32)||align!=channels.checked_mul(bits/8)?||byte_rate!=rate.checked_mul(u32::from(align))?{return None}
            fmt=Some((&chunk[..16],usize::from(align)));
        }else if id==b"data"{
            if samples.replace(chunk).is_some(){return None}
        }
        i=start.checked_add(n)?.checked_add(n&1)?;
        if i>d.len(){return None}
    }
    let(fmt,align)=fmt?;let samples=samples?;
    if i!=d.len()||samples.is_empty()||samples.len()%align!=0{return None}
    let length=44usize.checked_add(samples.len())?.checked_add(samples.len()&1)?;
    if length>LIMIT{return None}
    let mut out=Vec::with_capacity(length);
    out.extend(b"RIFF");out.extend(((length-8) as u32).to_le_bytes());out.extend(b"WAVEfmt ");
    out.extend(16u32.to_le_bytes());out.extend(fmt);out.extend(b"data");
    out.extend((samples.len() as u32).to_le_bytes());out.extend(samples);
    if samples.len()&1!=0{out.push(0)}
    Some(out)
}

// Strip an optional ID3v2 tag and optional trailing fixed ID3v1 tag.
// Require every remaining byte to belong to a complete Layer III frame.
fn mpeg_frames(d:&[u8])->Option<&[u8]>{
    let start=if d.starts_with(b"ID3"){
        if !matches!(*d.get(3)?,2..=4)||d.get(6..10)?.iter().any(|b|b&0x80!=0){return None}
        let n=d[6..10].iter().fold(0usize,|x,b|(x<<7)|usize::from(*b));
        10usize.checked_add(n)?.checked_add(if d[3]==4&&d[5]&0x10!=0{10}else{0})?
    }else{0};
    let end=if d.len()>=128&&d.get(d.len()-128..d.len()-125)?==b"TAG"{d.len()-128}else{d.len()};
    let data=d.get(start..end)?;
    let mut i=0usize;let mut format=None;
    // Smallest legal MPEG-2.5 frame is 24 bytes or greater. Bound both
    // iterations and checked byte offsets; no resynchronization scan.
    for _ in 0..200_000{
        if i==data.len(){break}
        let h=data.get(i..i.checked_add(4)?)?;
        let version=(h[1]>>3)&3;let layer=(h[1]>>1)&3;let bitrate=h[2]>>4;let sample=(h[2]>>2)&3;
        if h[0]!=0xff||h[1]&0xe0!=0xe0||version==1||layer!=1||bitrate==0||bitrate==15||sample==3||h[3]&3==2{return None}
        if format.is_some_and(|p|p!=(version,sample)){return None}
        format=Some((version,sample));
        let bits=if version==3{[0,32,40,48,56,64,80,96,112,128,160,192,224,256,320,0]}else{[0,8,16,24,32,40,48,56,64,80,96,112,128,144,160,0]};
        let rate=[44100usize,48000,32000][sample as usize]/if version==3{1}else if version==2{2}else{4};
        let frame=(if version==3{144000usize}else{72000usize})*bits[bitrate as usize]/rate+usize::from((h[2]>>1)&1);
        if frame<24{return None}
        data.get(i..i.checked_add(frame)?)?;i=i.checked_add(frame)?;
    }
    if i!=data.len()||format.is_none(){return None}
    Some(data)
}
#[cfg(test)]
mod tests{
 use super::*;
 fn wave()->Vec<u8>{let mut d=b"RIFF\x28\0\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0\x40\x1f\0\0\x80\x3e\0\0\x02\0\x10\0data\x04\0\0\0".to_vec();d.extend([0u8;4]);d}
 #[test]fn wav_validates_and_strips_ancillary_chunks(){
    let original=wave();assert_eq!(preview("wav",&original).unwrap().1,original);
    let mut tagged=original.clone();tagged.extend(b"LIST\x04\0\0\0evil");let n=tagged.len()-8;tagged[4..8].copy_from_slice(&(n as u32).to_le_bytes());
    assert_eq!(preview("wav",&tagged).unwrap().1,original);
    for n in 0..original.len(){assert!(preview("wav",&original[..n]).is_none());}
    let mut bad=original.clone();bad[22]=0;assert!(preview("wav",&bad).is_none());
    assert!(preview("wav",&vec![0;LIMIT+1]).is_none());
 }
 #[test]fn mp3_full_frame_and_metadata_strip(){
    let mut frame=vec![0u8;417];frame[..4].copy_from_slice(&[0xff,0xfb,0x90,0x64]);
    let mut source=b"ID3\x03\0\0\0\0\0\x04evil".to_vec();source.extend(&frame);
    let mut tag=vec![0u8;128];tag[..3].copy_from_slice(b"TAG");source.extend(tag);
    assert_eq!(preview("mp3",&source).unwrap().1,frame);
    frame.pop();assert!(preview("mp3",&frame).is_none());
    assert!(preview("mp3",b"ID3\x03\0\0\0\0\0\0").is_none());
 }
 #[test]fn no_external_reference_formats(){
    for ext in ["mp4","m4a","m4v","webm","ogg","oga","ogv","opus","m3u8","html"]{assert!(preview(ext,&wave()).is_none());}
    for ext in ["wav","mp3"]{assert!(preview(ext,b"#EXTM3U\nhttps://example.invalid").is_none());}
 }
 #[test]fn malformed_fuzz_is_bounded(){
    let mut seed=1234567u32;
    for n in 0..4096{
        let mut d=vec![0u8;n%256];for b in &mut d{seed=seed.wrapping_mul(1664525).wrapping_add(1013904223);*b=(seed>>24) as u8;}
        if d.len()>=4{d[..4].copy_from_slice(b"RIFF");let _=preview("wav",&d);d[..4].copy_from_slice(b"ID3\0");let _=preview("mp3",&d);}
    }
 }
}
