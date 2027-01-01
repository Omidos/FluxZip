//! Fixed bounded binary IPC. A selection of zero pages means all pages in
//! that particular input. Explicit page indices are 1-based, preserve order.
use std::io::{self,Read};
pub const MAX_INPUT:usize=8*1024*1024;
pub const MAX_OUTPUT:usize=16*1024*1024;
pub const MAX_DOCS:usize=8;
pub const MAX_PAGES:usize=256;
pub const MAX_FRAME:usize=MAX_INPUT+MAX_DOCS*(8+MAX_PAGES*4)+16;
pub type Doc= (Vec<u8>,Vec<u32>);
fn bad()->io::Error{io::Error::other("invalid bounded PDF request")}
fn number(out:&mut Vec<u8>,v:usize){out.extend((v as u32).to_le_bytes())}
pub fn encode(docs:&[Doc])->io::Result<Vec<u8>>{
    if docs.is_empty()||docs.len()>MAX_DOCS{return Err(bad())}
    let mut frame=b"FPDF1".to_vec();number(&mut frame,docs.len());let mut total=0usize;
    for (bytes,pages) in docs{
        total=total.checked_add(bytes.len()).ok_or_else(bad)?;
        if total>MAX_INPUT||bytes.is_empty()||pages.len()>MAX_PAGES||pages.iter().any(|p|*p==0||*p>MAX_PAGES as u32){return Err(bad())}
        number(&mut frame,bytes.len());number(&mut frame,pages.len());
        for p in pages{number(&mut frame,*p as usize)}frame.extend(bytes);
    }
    Ok(frame)
}
fn take<'a>(input:&mut &'a [u8],n:usize)->io::Result<&'a[u8]>{
    let (a,b)=input.split_at_checked(n).ok_or_else(bad)?;*input=b;Ok(a)
}
fn u32val(input:&mut &[u8])->io::Result<usize>{Ok(u32::from_le_bytes(take(input,4)?.try_into().unwrap())as usize)}
pub fn decode(mut input:&[u8])->io::Result<Vec<Doc>>{
    if input.len()>MAX_FRAME||take(&mut input,5)?!=b"FPDF1"{return Err(bad())}
    let count=u32val(&mut input)?;if count==0||count>MAX_DOCS{return Err(bad())}
    let mut docs=Vec::new();let mut total=0usize;
    for _ in 0..count{
        let len=u32val(&mut input)?;let n=u32val(&mut input)?;
        total=total.checked_add(len).ok_or_else(bad)?;
        if len==0||total>MAX_INPUT||n>MAX_PAGES{return Err(bad())}
        let mut pages=Vec::new();for _ in 0..n{let p=u32val(&mut input)?;if p==0||p>MAX_PAGES{return Err(bad())}pages.push(p as u32)}
        docs.push((take(&mut input,len)?.to_vec(),pages));
    }
    if !input.is_empty(){return Err(bad())}Ok(docs)
}
pub fn read_frame()->io::Result<Vec<Doc>>{
    let mut frame=Vec::new();io::stdin().lock().take((MAX_FRAME+1) as u64).read_to_end(&mut frame)?;
    decode(&frame)
}
