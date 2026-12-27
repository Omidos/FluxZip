use chrono::{DateTime, Datelike, NaiveDate, NaiveDateTime, NaiveTime, Timelike, Utc};

pub const SIG_LOCAL_FILE_HEADER: u32 = 0x0403_4b50;
pub const SIG_DATA_DESCRIPTOR: u32 = 0x0807_4b50;
pub const SIG_CENTRAL_DIR_HEADER: u32 = 0x0201_4b50;
pub const SIG_ZIP64_EOCD: u32 = 0x0606_4b50;
pub const SIG_ZIP64_EOCD_LOCATOR: u32 = 0x0706_4b50;
pub const SIG_EOCD: u32 = 0x0605_4b50;

pub const METHOD_STORE: u16 = 0;
pub const METHOD_DEFLATE: u16 = 8;
pub const METHOD_DEFLATE64: u16 = 9;
pub const METHOD_WINZIP_AES: u16 = 99;

pub const FLAG_ENCRYPTED: u16 = 1 << 0;
pub const FLAG_DATA_DESCRIPTOR: u16 = 1 << 3;
pub const FLAG_UTF8: u16 = 1 << 11;

pub const EXTRA_ZIP64: u16 = 0x0001;
pub const EXTRA_WINZIP_AES: u16 = 0x9901;
/// Custom FluxZip parallel block index extra field (safely ignored by other ZIP tools).
pub const EXTRA_FLUXZIP_BLOCKS: u16 = 0x5A46;

pub const ZIP64_LIMIT_U32: u64 = 0xFFFF_FFFF;
pub const ZIP64_LIMIT_U16: usize = 0xFFFF;

/// Block index entry for parallel decompression.
#[derive(Debug, Clone, Copy)]
pub struct BlockSpan {
    pub compressed_len: u32,
    pub uncompressed_len: u32,
}

pub fn encode_block_index(spans: &[BlockSpan]) -> Option<Vec<u8>> {
    if spans.len() < 2 {
        return None;
    }
    let payload_len = 2 + 4 + spans.len() * 8;
    // Stay safely within ZIP extra field size limits (u16 max = 65535)
    if payload_len > 60_000 {
        return None;
    }
    let mut out = Vec::with_capacity(4 + payload_len);
    out.extend_from_slice(&EXTRA_FLUXZIP_BLOCKS.to_le_bytes());
    out.extend_from_slice(&(payload_len as u16).to_le_bytes());
    out.push(1); // version 1
    out.push(0); // flags
    out.extend_from_slice(&(spans.len() as u32).to_le_bytes());
    for s in spans {
        out.extend_from_slice(&s.compressed_len.to_le_bytes());
        out.extend_from_slice(&s.uncompressed_len.to_le_bytes());
    }
    Some(out)
}

pub fn decode_block_index(data: &[u8]) -> Option<Vec<BlockSpan>> {
    if data.len() < 6 || data[0] != 1 {
        return None;
    }
    let count = u32::from_le_bytes(data[2..6].try_into().ok()?) as usize;
    if data.len() != 6 + count * 8 {
        return None;
    }
    let mut spans = Vec::with_capacity(count);
    let mut pos = 6;
    for _ in 0..count {
        let compressed_len = u32::from_le_bytes(data[pos..pos + 4].try_into().ok()?);
        let uncompressed_len = u32::from_le_bytes(data[pos + 4..pos + 8].try_into().ok()?);
        spans.push(BlockSpan {
            compressed_len,
            uncompressed_len,
        });
        pos += 8;
    }
    Some(spans)
}

pub fn datetime_to_dos(dt: DateTime<Utc>) -> (u16, u16) {
    let year = dt.year().clamp(1980, 2107) as u16;
    let month = dt.month() as u16;
    let day = dt.day() as u16;
    let hour = dt.hour() as u16;
    let minute = dt.minute() as u16;
    let sec = (dt.second() / 2) as u16;

    let dos_time = (hour << 11) | (minute << 5) | sec;
    let dos_date = ((year - 1980) << 9) | (month << 5) | day;
    (dos_time, dos_date)
}

pub fn dos_to_datetime(dos_time: u16, dos_date: u16) -> Option<DateTime<Utc>> {
    let year = ((dos_date >> 9) & 0x7F) as i32 + 1980;
    let month = ((dos_date >> 5) & 0x0F) as u32;
    let day = (dos_date & 0x1F) as u32;
    let hour = ((dos_time >> 11) & 0x1F) as u32;
    let minute = ((dos_time >> 5) & 0x3F) as u32;
    let sec = ((dos_time & 0x1F) * 2) as u32;

    let date = NaiveDate::from_ymd_opt(year, month, day)?;
    let time = NaiveTime::from_hms_opt(hour.min(23), minute.min(59), sec.min(59))?;
    Some(DateTime::from_naive_utc_and_offset(
        NaiveDateTime::new(date, time),
        Utc,
    ))
}

pub fn encode_winzip_aes_extra(actual_method: u16) -> Vec<u8> {
    let mut out = Vec::with_capacity(11);
    out.extend_from_slice(&EXTRA_WINZIP_AES.to_le_bytes());
    out.extend_from_slice(&7u16.to_le_bytes()); // data size = 7
    out.extend_from_slice(&2u16.to_le_bytes()); // AE-2
    out.extend_from_slice(b"AE");
    out.push(3); // AES-256
    out.extend_from_slice(&actual_method.to_le_bytes());
    out
}

/// Sanitize a ZIP entry path to prevent Zip Slip directory traversal.
pub fn sanitize_entry_path(raw: &str) -> Option<std::path::PathBuf> {
    let normalized = raw.replace('\\', "/");
    let mut out = std::path::PathBuf::new();
    for comp in normalized.split('/') {
        if comp.is_empty() || comp == "." {
            continue;
        }
        if comp == ".." {
            return None;
        }
        // Reject drive letters like "C:"
        if comp.contains(':') {
            return None;
        }
        out.push(comp);
    }
    Some(out)
}
