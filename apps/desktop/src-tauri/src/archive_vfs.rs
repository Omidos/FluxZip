//! Read-only archive tree and bounded native file previews. No files are extracted
//! to user directories. Virtual paths cannot be used as local filesystem paths.

#[cfg(target_os="linux")]
#[path="media_snapshot.rs"]
mod media_snapshot;
#[cfg(target_os="linux")]
#[path="disk_image.rs"]
pub(crate) mod disk_image;
#[cfg(target_os="linux")]
#[path="office_preview.rs"]
mod office_preview;
#[cfg(target_os="linux")]
#[path="spreadsheet_preview.rs"]
mod spreadsheet_preview;
#[cfg(target_os="linux")]
#[path="presentation_preview.rs"]
mod presentation_preview;
#[cfg(target_os="linux")]
#[path="media_preview.rs"]
mod media_preview;
#[cfg(target_os="linux")]
#[path="archive_session.rs"]
mod archive_session;
#[cfg(target_os="linux")]
pub(crate) use archive_session::{ArchiveSessions,SESSION_CHANGED,SelectedIso,IsoPreview};
#[cfg(not(target_os="linux"))]
#[derive(Default)]
pub(crate) struct ArchiveSessions;
use fluxzip_core::{ArchiveError, ArchiveFormat, CancelToken, Result};
use fluxzip_core::safety::{PREVIEW_BYTE_LIMIT, vfs_name, vfs_validate};
use fluxzip_router::FluxZipRouter;
use serde::Serialize;
use std::{collections::BTreeMap, fs::{self, File, Metadata}, io::Read, path::Path};

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ArchiveVfsEntry {
    pub path: String,
    pub name: String,
    pub parent: String,
    pub is_dir: bool,
    pub size_bytes: u64,
    pub modified: Option<String>,
    pub encrypted: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ArchiveVfsIndex {
    #[serde(skip_serializing_if="Option::is_none")]
    pub session:Option<String>,
    pub entries: Vec<ArchiveVfsEntry>,
    pub encrypted: bool,
    pub format: ArchiveFormat,
}

fn regular_metadata(path: &Path) -> Result<Metadata> {
    if !path.is_absolute() {
        return Err(ArchiveError::InvalidInput("Choose an absolute local file path".into()));
    }
    let metadata = fs::symlink_metadata(path)?;
    if !metadata.is_file() || metadata.file_type().is_symlink() {
        return Err(ArchiveError::InvalidInput("Preview requires a regular local file, not a link".into()));
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
        if metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return Err(ArchiveError::InvalidInput("Preview does not follow reparse points".into()));
        }
    }
    Ok(metadata)
}

fn verify_same_file(path: &Path, original: &Metadata) -> Result<()> {
    let now = regular_metadata(path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if now.dev() != original.dev() || now.ino() != original.ino() {
            return Err(ArchiveError::InvalidInput("File changed during preview".into()));
        }
    }
    if now.len() != original.len() || now.modified().ok() != original.modified().ok() {
        return Err(ArchiveError::InvalidInput("File changed during preview".into()));
    }
    Ok(())
}

pub fn list_archive_vfs(router: &FluxZipRouter, archive: &Path, password: Option<&str>, cancel: &CancelToken) -> Result<ArchiveVfsIndex> {
    let original = regular_metadata(archive)?;
    let listing = router.list_for_vfs(archive, password, cancel)?;
    verify_same_file(archive, &original)?;
    index_listing(listing,cancel)
}

fn index_listing(listing:fluxzip_core::ArchiveListing,cancel:&CancelToken)->Result<ArchiveVfsIndex>{
    vfs_validate(listing.entries.iter().map(|e| (e.path.as_str(), e.is_dir)))?;
    let mut nodes = BTreeMap::<String, ArchiveVfsEntry>::new();
    for entry in listing.entries {
        if cancel.is_cancelled() { return Err(ArchiveError::Cancelled); }
        let path = vfs_name(&entry.path)?;
        if path.is_empty() { continue; }
        let parent = path.rsplit_once('/').map_or("", |(parent,_)| parent).to_string();
        // Synthesize directory entries in archives that store only explicit files.
        let mut current = String::new();
        if !parent.is_empty() {
            for part in parent.split('/') {
                let parent = current.clone();
                if !current.is_empty() { current.push('/'); }
                current.push_str(part);
                nodes.entry(current.clone()).or_insert_with(|| ArchiveVfsEntry {
                    path: current.clone(), name: part.into(), parent, is_dir: true,
                    size_bytes: 0, modified: None, encrypted: false,
                });
            }
        }
        let name = path.rsplit('/').next().expect("nonempty path").to_string();
        nodes.insert(path.clone(), ArchiveVfsEntry {
            path, name, parent, is_dir: entry.is_dir, size_bytes: if entry.is_dir { 0 } else { entry.uncompressed_size },
            modified: entry.modified.map(|date| date.to_rfc3339()), encrypted: entry.encrypted,
        });
    }
    let mut entries: Vec<_> = nodes.into_values().collect();
    entries.sort_by(|a,b| a.parent.cmp(&b.parent).then_with(|| b.is_dir.cmp(&a.is_dir)).then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase())));
    Ok(ArchiveVfsIndex { session:None,entries, encrypted: listing.encrypted, format: listing.format })
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FilePreview {
    pub kind: &'static str,
    pub name: String,
    pub mime_type: &'static str,
    pub size_bytes: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bytes: Option<Vec<u8>>,
}

fn valid_dimensions(width: u32, height: u32) -> bool {
    width > 0 && height > 0 && width <= 8192 && height <= 8192 &&
        u64::from(width) * u64::from(height) <= 16_777_216
}

fn jpeg_dimensions(bytes: &[u8]) -> Option<(u32,u32)> {
    let mut i = 2usize;
    while i + 4 <= bytes.len() {
        if bytes[i] != 0xff { return None; }
        while i < bytes.len() && bytes[i] == 0xff { i += 1; }
        let marker = *bytes.get(i)?;
        i += 1;
        if marker == 0xda || marker == 0xd9 { return None; }
        if marker == 0x01 || (0xd0..=0xd7).contains(&marker) { continue; }
        let len = u16::from_be_bytes(bytes.get(i..i+2)?.try_into().ok()?) as usize;
        if len < 2 || i.checked_add(len)? > bytes.len() { return None; }
        if matches!(marker, 0xc0..=0xc3 | 0xc5..=0xc7 | 0xc9..=0xcb | 0xcd..=0xcf) {
            if len < 7 { return None; }
            let h = u16::from_be_bytes(bytes.get(i+3..i+5)?.try_into().ok()?);
            let w = u16::from_be_bytes(bytes.get(i+5..i+7)?.try_into().ok()?);
            return Some((w.into(),h.into()));
        }
        i += len;
    }
    None
}

fn webp_dimensions(bytes: &[u8]) -> Option<(u32,u32)> {
    if bytes.len() < 30 || !bytes.starts_with(b"RIFF") || &bytes[8..12] != b"WEBP" { return None; }
    match &bytes[12..16] {
        b"VP8X" => {
            if bytes[20] & 0x02 != 0 { return None; } // no animated WebP previews
            let w = u32::from_le_bytes([bytes[24], bytes[25], bytes[26], 0])+1;
            let h = u32::from_le_bytes([bytes[27], bytes[28], bytes[29], 0])+1;
            Some((w,h))
        },
        b"VP8L" if bytes[20] == 0x2f => {
            let b = u32::from_le_bytes(bytes[21..25].try_into().ok()?);
            Some(((b & 0x3fff)+1, ((b >> 14) & 0x3fff)+1))
        },
        b"VP8 " if &bytes[23..26] == b"\x9d\x01\x2a" => {
            let w = u16::from_le_bytes(bytes[26..28].try_into().ok()?) & 0x3fff;
            let h = u16::from_le_bytes(bytes[28..30].try_into().ok()?) & 0x3fff;
            Some((w.into(),h.into()))
        },
        _ => None,
    }
}

fn describe_bytes(name: String, data: Vec<u8>) -> FilePreview {
    let mut result = FilePreview {kind: "unsupported", name, mime_type:"application/octet-stream", size_bytes:data.len() as u64, text:None, bytes:None};
    if crate::sqlite_preview::looks_like_sqlite(&data) {
        result.kind = "sqlite";
        result.mime_type = "application/vnd.sqlite3";
        result.bytes = Some(data);
        return result;
    }
    let raster = if data.starts_with(b"\x89PNG\r\n\x1a\n") {
        let dimensions = if data.len() >= 24 && &data[12..16] == b"IHDR" {
            Some((u32::from_be_bytes(data[16..20].try_into().unwrap()),u32::from_be_bytes(data[20..24].try_into().unwrap())))
        } else { None };
        Some(("image/png",dimensions))
    } else if data.starts_with(b"\xff\xd8") {
        Some(("image/jpeg",jpeg_dimensions(&data)))
    } else if data.starts_with(b"RIFF") && data.get(8..12) == Some(b"WEBP") {
        Some(("image/webp",webp_dimensions(&data)))
    } else { None };
    if let Some((mime, dimensions)) = raster {
        if dimensions.is_some_and(|(w,h)|valid_dimensions(w,h)) {
            result.kind = "image";
            result.mime_type = mime;
            result.bytes = Some(data);
        }
        return result;
    }
    if data.starts_with(b"%PDF-") {
        result.kind = "pdf";
        result.mime_type = "application/pdf";
        result.bytes = Some(data);
        return result;
    }
    // Text is returned as plain UTF-8, never as HTML/SVG or executable content.
    // Avoid large text layout work; raw bytes are never emitted for arbitrary binaries.
    if data.len() <= 512 * 1024 && !data.contains(&0) {
        if let Ok(text) = String::from_utf8(data) {
            if text.chars().all(|c| !c.is_control() || matches!(c,'\t'|'\r'|'\n'|'\x0c')) {
                result.kind = "text";
                result.mime_type = "text/plain";
                result.text = Some(text);
            }
        }
    }
    result
}

/// Classify a file read via an already-authorized platform-specific stream.
/// The caller must enforce a read limit as it consumes the stream; this final
/// check ensures no oversized bytes or unsafe rendered content leave this API.
pub fn preview_bytes(name: &str, bytes: Vec<u8>) -> Result<FilePreview> {
    if name.trim().is_empty() || name.len() > 4096 || name.chars().any(|c|c.is_control()) {
        return Err(ArchiveError::InvalidInput("Invalid preview display name".into()));
    }
    if bytes.len() as u64 > PREVIEW_BYTE_LIMIT {
        return Err(ArchiveError::InvalidInput("Preview supports regular files up to 4 MiB".into()));
    }
    Ok(describe_bytes(name.to_owned(),bytes))
}

pub fn preview_file(path: &Path, cancel: &CancelToken) -> Result<FilePreview> {
    if cancel.is_cancelled() { return Err(ArchiveError::Cancelled); }
    // Before the existing generic reader opens a pathname, route approved
    // audio types to the Linux descriptor-pinned snapshot. Other media
    // containers/platforms stay unavailable rather than falling back.
    let ext=path.extension().and_then(|v|v.to_str()).map(str::to_ascii_lowercase);
    if ext.as_deref().is_some_and(|ext|matches!(ext,"docx"|"docm"|"xlsx"|"xlsm"|"pptx"|"pptm")){
        #[cfg(target_os="linux")]
        {
            if !matches!(ext.as_deref(),Some("docx"|"xlsx"|"pptx")){return Err(ArchiveError::Unsupported("Office preview supports conventional DOCX, XLSX and PPTX files only".into()))}
            let data=media_snapshot::read(path,cancel)?;
            let text=match ext.as_deref(){Some("xlsx")=>spreadsheet_preview::xlsx_text(&data,cancel)?,Some("pptx")=>presentation_preview::pptx_text(&data,cancel)?,_=>office_preview::docx_text(&data,cancel)?};
            return Ok(FilePreview{kind:"office_text",name:path.file_name().unwrap_or_default().to_string_lossy().into_owned(),mime_type:"text/plain",size_bytes:data.len() as u64,text:Some(text),bytes:None});
        }
        #[cfg(not(target_os="linux"))]
        return Err(ArchiveError::Unsupported("Office text preview is currently supported on Linux only".into()));
    }
    if ext.as_deref().is_some_and(|ext|matches!(ext,"wav"|"mp3"|"ogg"|"oga"|"ogv"|"opus"|"mp4"|"m4a"|"m4v"|"webm")){
        #[cfg(target_os="linux")]
        {
            let ext=ext.as_deref().unwrap_or_default();
            if !matches!(ext,"wav"|"mp3"){return Err(ArchiveError::InvalidInput("Local audio preview supports PCM WAV and MP3 only; other media containers are not enabled".into()))}
            let data=media_snapshot::read(path,cancel)?;
            let mut result=FilePreview{kind:"unsupported",name:path.file_name().unwrap_or_default().to_string_lossy().into_owned(),mime_type:"application/octet-stream",size_bytes:data.len() as u64,text:None,bytes:None};
            if let Some((mime,bytes))=media_preview::preview(ext,&data){result.kind="audio";result.mime_type=mime;result.bytes=Some(bytes);}
            if cancel.is_cancelled(){return Err(ArchiveError::Cancelled)}
            return Ok(result);
        }
        #[cfg(not(target_os="linux"))]
        return Err(ArchiveError::InvalidInput("Local audio preview is currently supported on Linux only".into()));
    }
    let original = regular_metadata(path)?;
    if original.len() > PREVIEW_BYTE_LIMIT {
        return Err(ArchiveError::InvalidInput("Preview supports regular files up to 4 MiB".into()));
    }
    let mut file = File::open(path)?;
    let opened = file.metadata()?;
    if !opened.is_file() || opened.len() != original.len() || opened.modified().ok() != original.modified().ok() {
        return Err(ArchiveError::InvalidInput("File changed during preview".into()));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if opened.dev() != original.dev() || opened.ino() != original.ino() {
            return Err(ArchiveError::InvalidInput("File changed during preview".into()));
        }
    }
    verify_same_file(path, &original)?;
    let mut data = Vec::with_capacity(original.len() as usize);
    // Peek the header from the already-open verified file. For a database,
    // fail closed if a rollback journal or WAL sidecar exists; never read it.
    let sqlite = if original.len() >= 16 {
        let mut header=[0u8;16];file.read_exact(&mut header)?;
        let sqlite=crate::sqlite_preview::looks_like_sqlite(&header);
        if sqlite {crate::sqlite_preview::reject_sidecars(path).map_err(ArchiveError::InvalidInput)?;}
        data.extend_from_slice(&header);sqlite
    } else {false};
    let mut buffer = [0u8; 64 * 1024];
    loop {
        if cancel.is_cancelled() { return Err(ArchiveError::Cancelled); }
        let n = file.read(&mut buffer)?;
        if n == 0 { break; }
        if (data.len() as u64 + n as u64) > PREVIEW_BYTE_LIMIT {
            return Err(ArchiveError::InvalidInput("File grew above the preview limit".into()));
        }
        data.extend_from_slice(&buffer[..n]);
    }
    verify_same_file(path, &original)?;
    if data.len() as u64 != original.len() {
        return Err(ArchiveError::InvalidInput("File changed during preview".into()));
    }
    if sqlite {crate::sqlite_preview::reject_sidecars(path).map_err(ArchiveError::InvalidInput)?;}
    Ok(describe_bytes(path.file_name().unwrap_or_default().to_string_lossy().into_owned(), data))
}

pub fn preview_archive_entry(router: &FluxZipRouter, archive: &Path, entry: &str, password: Option<&str>, cancel: &CancelToken) -> Result<FilePreview> {
    let original = regular_metadata(archive)?;
    let canonical = vfs_name(entry)?;
    if canonical != entry || canonical.is_empty() {
        return Err(ArchiveError::InvalidInput("Choose an exact virtual file path".into()));
    }
    let data = router.preview_entry(archive, &canonical, password, cancel)?;
    verify_same_file(archive, &original)?;
    if cancel.is_cancelled() { return Err(ArchiveError::Cancelled); }
    if data.len() as u64 > PREVIEW_BYTE_LIMIT {
        return Err(ArchiveError::InvalidInput("Archive preview exceeds the safety limit".into()));
    }
    Ok(describe_bytes(canonical.rsplit('/').next().unwrap_or(&canonical).into(), data))
}

#[cfg(test)]
mod tests {
    use super::*;
    use fluxzip_core::{ArchiveEngine, CompressionSettings};

    #[test]
    fn native_formats_read_only_preview_roundtrip() {
        let root = tempfile::tempdir().unwrap();
        let data = root.path().join("mapp");
        fs::create_dir(&data).unwrap();
        fs::write(data.join("hej.txt"), "Hej åäö!").unwrap();
        fs::write(data.join("hej.txt.bak"), "Another entry").unwrap();
        fs::create_dir(data.join("tom")).unwrap();
        let router = FluxZipRouter::new();
        let cancel = CancelToken::new();
        for (format, name) in [(ArchiveFormat::Zip,"test.zip"), (ArchiveFormat::SevenZip,"test.7z"), (ArchiveFormat::TarZst,"test.tar.zst")] {
            let path=root.path().join(name);
            router.compress(&[data.clone()], &path, &CompressionSettings { format, ..Default::default() }, &cancel, None).unwrap();
            let index=list_archive_vfs(&router,&path,None,&cancel).unwrap();
            assert!(index.entries.iter().any(|entry| entry.path=="mapp/tom" && entry.is_dir));
            assert!(index.entries.iter().any(|entry| entry.path=="mapp/hej.txt" && entry.parent=="mapp"));
            let preview=preview_archive_entry(&router, &path, "mapp/hej.txt", None,&cancel).unwrap();
            assert_eq!(preview.kind,"text");
            assert_eq!(preview.text.as_deref(),Some("Hej åäö!"));
            assert!(preview_archive_entry(&router,&path,"mapp/hej",None,&cancel).is_err());
            assert!(preview_archive_entry(&router,&path,"mapp/../hej.txt",None,&cancel).is_err());
            assert!(preview_archive_entry(&router,&path,"mapp/tom",None,&cancel).is_err());
        }
    }

    #[test]
    fn encrypted_member_and_split_zip_preview() {
        let root = tempfile::tempdir().unwrap();
        let data = root.path().join("notes.txt");
        fs::write(&data, "Swedish åäö\n".repeat(10_000)).unwrap();
        let router = FluxZipRouter::new();
        let cancel = CancelToken::new();
        for (format, name) in [(ArchiveFormat::Zip,"secret.zip"), (ArchiveFormat::SevenZip,"secret.7z")] {
            let path=root.path().join(name);
            router.compress(&[data.clone()], &path, &CompressionSettings {
                format, password: Some("Password#123".into()), encrypt_headers: format == ArchiveFormat::SevenZip,
                ..Default::default()
            }, &cancel, None).unwrap();
            assert!(preview_archive_entry(&router,&path,"notes.txt",Some("wrong"),&cancel).is_err());
            let preview=preview_archive_entry(&router,&path,"notes.txt",Some("Password#123"),&cancel).unwrap();
            assert_eq!(preview.text.as_deref(), Some("Swedish åäö\n".repeat(10_000).as_str()));
        }
        let mut seed = 0x12345678u32;
        let payload = (0..700_000).map(|_| { seed ^= seed << 13; seed ^= seed >> 17; seed ^= seed << 5; (seed & 0xff) as u8 }).collect::<Vec<_>>();
        let source = root.path().join("random.bin");
        fs::write(&source,&payload).unwrap();
        let path=root.path().join("split.zip");
        let summary=router.compress(&[source],&path,&CompressionSettings {
            level:6, block_size:65536, volume_size:Some(128*1024), ..Default::default()
        },&cancel,None).unwrap();
        assert!(summary.output_paths.len()>1);
        let first = &summary.output_paths[0];
        let index=list_archive_vfs(&router,first,None,&cancel).unwrap();
        assert_eq!(index.entries[0].path,"random.bin");
        assert_eq!(router.preview_entry(first,"random.bin",None,&cancel).unwrap(),payload);
    }

    #[test]
    fn namespace_rejects_duplicate_and_parent_file() {
        assert!(vfs_validate([("a",false),("a/b",false)]).is_err());
        assert!(vfs_validate([("a/b",false),("a",false)]).is_err());
        assert!(vfs_validate([("a/b",false),("a//b",false)]).is_err());
        assert!(vfs_validate([("A/file",false),("a/other",false)]).is_err());
        assert!(vfs_validate([("a/b",false),("a/",true),("a/c",false)]).is_ok());
    }

    #[test]
    fn plain_preview_size_magic_and_cancellation() {
        let root=tempfile::tempdir().unwrap();
        let file=root.path().join("source.html");
        fs::write(&file,b"<script>alert('not rendered')</script>").unwrap();
        let cancel=CancelToken::new();
        assert_eq!(preview_file(&file,&cancel).unwrap().kind,"text");
        let binary=root.path().join("bin");
        fs::write(&binary,[0,1,2,3]).unwrap();
        assert_eq!(preview_file(&binary,&cancel).unwrap().kind,"unsupported");
        let huge=root.path().join("huge.png");
        File::create(&huge).unwrap().set_len(PREVIEW_BYTE_LIMIT+1).unwrap();
        assert!(preview_file(&huge,&cancel).is_err());
        cancel.cancel();
        assert!(matches!(preview_file(&file,&cancel),Err(ArchiveError::Cancelled)));
        let mut png=b"\x89PNG\r\n\x1a\n\x00\x00\x00\x0dIHDR".to_vec();
        png.extend_from_slice(&u32::MAX.to_be_bytes());
        png.extend_from_slice(&u32::MAX.to_be_bytes());
        assert_eq!(describe_bytes("huge.png".into(),png).kind,"unsupported");
    }

    #[cfg(target_os="linux")]
    #[test]
    fn local_media_preview_bounded_read_only_and_signature_checked(){
        let temp=tempfile::tempdir().unwrap();let root=temp.path().canonicalize().unwrap();
        let file=root.join("silent.WAV");
        let mut wave=b"RIFF\x28\0\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0\x40\x1f\0\0\x80\x3e\0\0\x02\0\x10\0data\x04\0\0\0".to_vec();wave.extend([0u8;4]);fs::write(&file,&wave).unwrap();
        let token=CancelToken::new();let preview=preview_file(&file,&token).unwrap();
        assert_eq!(preview.kind,"audio");assert_eq!(preview.mime_type,"audio/wav");
        assert_eq!(preview.bytes.as_deref(),Some(wave.as_slice()));assert_eq!(fs::read(&file).unwrap(),wave);
        let stream=preview_bytes("silent.WAV",wave.clone()).unwrap();assert_eq!(stream.kind,"unsupported");assert!(stream.bytes.is_none());
        for ext in ["mp4","m4a","m4v","ogg","oga","ogv","opus","webm"]{
            let path=root.join(format!("not-enabled.{ext}"));
            // No content read / path lookup for unsupported media containers.
            let error=preview_file(&path,&token).unwrap_err();assert!(matches!(error,ArchiveError::InvalidInput(_)));
        }
        let fake=root.join("fake.mp3");fs::write(&fake,b"#EXTM3U\nhttps://example.invalid").unwrap();
        let rejected=preview_file(&fake,&token).unwrap();assert_eq!(rejected.kind,"unsupported");assert!(rejected.bytes.is_none());
        token.cancel();assert!(matches!(preview_file(&file,&token),Err(ArchiveError::Cancelled)));
        assert_eq!(fs::read(&file).unwrap(),wave);
    }

    #[test]
    fn stream_preview_wrapper_is_bounded_and_plain_text() {
        let data=preview_bytes("SAF.html",b"<html>not executed</html>".to_vec()).unwrap();
        assert_eq!(data.kind,"text");
        assert_eq!(data.mime_type,"text/plain");
        assert_eq!(data.text.as_deref(),Some("<html>not executed</html>"));
        assert!(data.bytes.is_none());
        assert!(preview_bytes("too-large.bin",vec![0; PREVIEW_BYTE_LIMIT as usize+1]).is_err());
        assert!(preview_bytes("bad\0name",vec![1]).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn plain_preview_does_not_follow_links() {
        let root=tempfile::tempdir().unwrap();
        let file=root.path().join("text.txt");
        fs::write(&file,"data").unwrap();
        let link=root.path().join("link.txt");
        std::os::unix::fs::symlink(file, &link).unwrap();
        assert!(preview_file(&link,&CancelToken::new()).is_err());
    }
}
