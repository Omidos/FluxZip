use fluxzip_core::{ArchiveError, CancelToken, OverwritePolicy, Result};
use std::fs::{self, File};
use std::io::{self, BufWriter, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc,Mutex};

/// Atomic output writer supporting both single-file output and split volumes (`.zip.001`, `.002`, ...).
/// Single-file output uses a uniquely created same-volume temporary file, with
/// atomic no-replace publication unless explicitly overwritten. Split output
/// retains the existing staged multi-path contract, not atomic group publication.
pub struct VolumeWriter {
    base_path: PathBuf,
    volume_size: Option<u64>,
    overwrite: OverwritePolicy,
    parts: Vec<(PathBuf, PathBuf)>, // split volumes only (temp_path, final_path)
    single_temp: Option<tempfile::TempPath>,
    current: Option<BufWriter<File>>,
    current_written: u64,
    total_written: u64,
    committed: bool,
}

impl VolumeWriter {
    pub fn new(base_path: &Path, volume_size: Option<u64>, overwrite: OverwritePolicy) -> Result<Self> {
        if let Some(parent) = base_path.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent)?;
        }

        let first_final = if volume_size.is_some() {
            volume_path(base_path, 1)
        } else {
            base_path.to_path_buf()
        };

        if first_final.exists() {
            match overwrite {
                OverwritePolicy::Error => {
                    return Err(ArchiveError::AlreadyExists(
                        first_final.display().to_string(),
                    ));
                }
                OverwritePolicy::Skip => {
                    return Err(ArchiveError::AlreadyExists(
                        first_final.display().to_string(),
                    ));
                }
                OverwritePolicy::Overwrite => {}
            }
        }

        let mut writer = Self {
            base_path: base_path.to_path_buf(),
            volume_size: volume_size.map(|s| s.max(64 * 1024)),
            overwrite,
            parts: Vec::new(),
            single_temp: None,
            current: None,
            current_written: 0,
            total_written: 0,
            committed: false,
        };
        writer.open_next_part()?;
        Ok(writer)
    }

    pub fn position(&self) -> u64 {
        self.total_written
    }

    fn open_next_part(&mut self) -> Result<()> {
        if let Some(mut cur) = self.current.take() {
            cur.flush()?;
        }

        if self.volume_size.is_none() {
            let parent = self.base_path.parent()
                .filter(|p| !p.as_os_str().is_empty())
                .unwrap_or_else(|| Path::new("."));
            let (file, path) = tempfile::Builder::new().prefix(".fluxzip-").tempfile_in(parent)?.into_parts();
            self.single_temp = Some(path);
            self.current = Some(BufWriter::with_capacity(2 * 1024 * 1024, file));
            self.current_written = 0;
            return Ok(());
        }

        let idx = self.parts.len() + 1;
        let final_path = if self.volume_size.is_some() {
            volume_path(&self.base_path, idx)
        } else {
            self.base_path.clone()
        };

        if final_path.exists() && self.overwrite == OverwritePolicy::Error {
            return Err(ArchiveError::AlreadyExists(
                final_path.display().to_string(),
            ));
        }

        let pid = std::process::id();
        let temp_path = PathBuf::from(format!("{}.fluxzip.{pid}.{idx}.tmp", final_path.display()));
        let file = File::create(&temp_path)?;
        self.parts.push((temp_path, final_path));
        self.current = Some(BufWriter::with_capacity(2 * 1024 * 1024, file));
        self.current_written = 0;
        Ok(())
    }

    pub fn commit(mut self, cancel: &CancelToken) -> Result<Vec<PathBuf>> {
        if let Some(mut cur) = self.current.take() {
            cur.flush()?;
        }

        // A cancellation arriving while queued blocks or the final buffer were
        // being written must still prevent publication. Once publication starts
        // it cannot be withdrawn without racing another filesystem writer.
        if cancel.is_cancelled() {
            return Err(ArchiveError::Cancelled);
        }

        if let Some(tmp) = self.single_temp.take() {
            let published = match self.overwrite {
                OverwritePolicy::Overwrite => tmp.persist(&self.base_path),
                OverwritePolicy::Error | OverwritePolicy::Skip => tmp.persist_noclobber(&self.base_path),
            };
            published.map_err(|e| {
                if e.error.kind() == io::ErrorKind::AlreadyExists {
                    ArchiveError::AlreadyExists(self.base_path.display().to_string())
                } else {
                    ArchiveError::Io(e.error)
                }
            })?;
            self.committed = true;
            return Ok(vec![self.base_path.clone()]);
        }

        // Existing split-volume contract: separate paths cannot be published
        // atomically as a group. User-facing router stages privately first.
        let mut outputs = Vec::with_capacity(self.parts.len());
        for (tmp, final_path) in &self.parts {
            if final_path.exists() && self.overwrite == OverwritePolicy::Overwrite {
                let _ = fs::remove_file(final_path);
            }
            fs::rename(tmp, final_path)?;
            outputs.push(final_path.clone());
        }
        self.committed = true;
        Ok(outputs)
    }
}

impl Write for VolumeWriter {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        if let Some(limit) = self.volume_size {
            if self.current_written >= limit {
                self.open_next_part()
                    .map_err(|e| io::Error::other(e.to_string()))?;
            }
            let remaining = (limit - self.current_written) as usize;
            let to_write = buf.len().min(remaining);
            let cur = self.current.as_mut().unwrap();
            let n = cur.write(&buf[..to_write])?;
            self.current_written += n as u64;
            self.total_written += n as u64;
            Ok(n)
        } else {
            let cur = self.current.as_mut().unwrap();
            let n = cur.write(buf)?;
            self.current_written += n as u64;
            self.total_written += n as u64;
            Ok(n)
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        if let Some(cur) = self.current.as_mut() {
            cur.flush()?;
        }
        Ok(())
    }
}

impl Drop for VolumeWriter {
    fn drop(&mut self) {
        self.current.take();
        if !self.committed {
            for (tmp, _) in &self.parts {
                let _ = fs::remove_file(tmp);
            }
        }
    }
}

/// Seekable reader across either a single ZIP file or split volumes (`.zip.001`, `.zip.002`, ...).
pub struct VolumeReader {
    parts: Vec<(PathBuf, u64, u64, fs::Metadata)>, // (path, start_offset, len, identity)
    total_len: u64,
    pos: u64,
    open_part: Option<(usize, File)>,
    pinned: Option<Vec<Arc<Mutex<File>>>>,
}

impl VolumeReader {
    pub fn open(path: &Path) -> Result<Self> {
        let part_paths = discover_volumes(path);
        let mut parts = Vec::with_capacity(part_paths.len());
        let mut offset = 0u64;
        for p in part_paths {
            let metadata = regular_volume(&p)?;
            let len = metadata.len();
            parts.push((p, offset, len, metadata));
            offset = offset.checked_add(len).ok_or_else(|| ArchiveError::CorruptArchive("Split volume size overflow".into()))?;
        }
        if parts.is_empty() {
            return Err(ArchiveError::Io(io::Error::new(
                io::ErrorKind::NotFound,
                format!("Archive not found: {}", path.display()),
            )));
        }
        Ok(Self {
            parts,
            total_len: offset,
            pos: 0,
            open_part: None,
            pinned: None,
        })
    }

    /// Reuse verified content handles, never reopen a pathname.
    pub fn from_pinned(files:Vec<Arc<Mutex<File>>>) -> Result<Self> {
        if files.is_empty() || files.len()>999 { return Err(ArchiveError::InvalidInput("Invalid pinned ZIP volumes".into())); }
        let mut parts=Vec::with_capacity(files.len());let mut offset=0u64;
        for file in &files {
            let metadata=file.lock().map_err(|_|ArchiveError::Other("Archive handle lock failed".into()))?.metadata()?;
            if !metadata.is_file(){return Err(ArchiveError::InvalidInput("Expected a regular archive handle".into()))}
            let len=metadata.len();parts.push((PathBuf::new(),offset,len,metadata));
            offset=offset.checked_add(len).ok_or_else(||ArchiveError::CorruptArchive("Split volume size overflow".into()))?;
        }
        Ok(Self{parts,total_len:offset,pos:0,open_part:None,pinned:Some(files)})
    }

    pub fn total_len(&self) -> u64 {
        self.total_len
    }

    fn find_part(&self, offset: u64) -> Option<usize> {
        self.parts
            .iter()
            .position(|(_, start, len, _)| offset >= *start && offset < *start + *len)
    }

    fn ensure_open(&mut self, idx: usize) -> io::Result<&mut File> {
        let needs_open = match &self.open_part {
            Some((cur_idx, _)) => *cur_idx != idx,
            None => true,
        };
        if needs_open {
            let (path, _, _, original) = &self.parts[idx];
            let metadata = regular_volume(path)?;
            if !same_volume(original, &metadata) { return Err(io::Error::other("Archive volume changed")); }
            let f = File::open(path)?;
            if !same_volume(original, &f.metadata()?) || !same_volume(original, &regular_volume(path)?) {
                return Err(io::Error::other("Archive volume changed"));
            }
            self.open_part = Some((idx, f));
        }
        Ok(&mut self.open_part.as_mut().unwrap().1)
    }
}

fn regular_volume(path: &Path) -> io::Result<fs::Metadata> {
    let m = fs::symlink_metadata(path)?;
    if !m.is_file() || m.file_type().is_symlink() {
        return Err(io::Error::other("Archive volume is not a regular file"));
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if m.file_attributes() & 0x400 != 0 { return Err(io::Error::other("Archive volume is a reparse point")); }
    }
    Ok(m)
}

fn same_volume(a: &fs::Metadata, b: &fs::Metadata) -> bool {
    if !b.is_file() || a.len() != b.len() || a.modified().ok() != b.modified().ok() { return false; }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if a.dev() != b.dev() || a.ino() != b.ino() { return false; }
    }
    true
}

impl Read for VolumeReader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.pos >= self.total_len || buf.is_empty() {
            return Ok(0);
        }
        let Some(idx) = self.find_part(self.pos) else {
            return Ok(0);
        };
        let (_, start, len, _) = &self.parts[idx];
        let local_offset = self.pos - *start;
        let avail = (*len - local_offset) as usize;
        let to_read = buf.len().min(avail);

        let n=if let Some(files)=&self.pinned {
            // Shared cursor: seek and read under one lock.
            let mut file=files[idx].lock().map_err(|_|io::Error::other("Archive handle lock failed"))?;
            file.seek(SeekFrom::Start(local_offset))?;file.read(&mut buf[..to_read])?
        }else{
            let file=self.ensure_open(idx)?;
            file.seek(SeekFrom::Start(local_offset))?;file.read(&mut buf[..to_read])?
        };
        self.pos += n as u64;
        Ok(n)
    }
}

impl Seek for VolumeReader {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        let new_pos = match pos {
            SeekFrom::Start(n) => n as i128,
            SeekFrom::End(n) => self.total_len as i128 + n as i128,
            SeekFrom::Current(n) => self.pos as i128 + n as i128,
        };
        if new_pos < 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Cannot seek before start of archive",
            ));
        }
        self.pos = new_pos as u64;
        Ok(self.pos)
    }
}

pub fn volume_path(base: &Path, index: usize) -> PathBuf {
    PathBuf::from(format!("{}.{:03}", base.display(), index))
}

fn discover_volumes(path: &Path) -> Vec<PathBuf> {
    let s = path.to_string_lossy();
    if let Some(base) = s.strip_suffix(".001") {
        let base_path = Path::new(base);
        let mut list = Vec::new();
        for i in 1..=999 {
            let candidate = volume_path(base_path, i);
            if candidate.exists() {
                list.push(candidate);
            } else {
                break;
            }
        }
        if !list.is_empty() {
            return list;
        }
    }
    vec![path.to_path_buf()]
}

#[cfg(test)]
mod publication_tests {
    use super::*;

    #[test]
    fn single_commit_refuses_late_file_for_error_and_skip() {
        for policy in [OverwritePolicy::Error, OverwritePolicy::Skip] {
            let dir = tempfile::tempdir().unwrap();
            let target = dir.path().join("archive.zip");
            let mut writer = VolumeWriter::new(&target, None, policy).unwrap();
            writer.write_all(b"synthetic new archive").unwrap();
            fs::write(&target, b"competing writer").unwrap();
            assert!(matches!(writer.commit(&CancelToken::new()), Err(ArchiveError::AlreadyExists(_))));
            assert_eq!(fs::read(&target).unwrap(), b"competing writer");
            assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
        }
    }

    #[test]
    fn single_cancel_before_publish_preserves_confirmed_old_target() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("archive.zip");
        fs::write(&target, b"previous archive").unwrap();
        let mut writer = VolumeWriter::new(&target, None, OverwritePolicy::Overwrite).unwrap();
        writer.write_all(b"cancelled new archive").unwrap();
        let cancel = CancelToken::new();
        cancel.cancel();
        assert!(matches!(writer.commit(&cancel), Err(ArchiveError::Cancelled)));
        assert_eq!(fs::read(&target).unwrap(), b"previous archive");
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    #[test]
    fn single_cancel_before_publish_does_not_create_target() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("archive.zip");
        let mut writer = VolumeWriter::new(&target, None, OverwritePolicy::Error).unwrap();
        writer.write_all(b"cancelled archive").unwrap();
        let cancel = CancelToken::new();
        cancel.cancel();
        assert!(matches!(writer.commit(&cancel), Err(ArchiveError::Cancelled)));
        assert!(!target.exists());
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
    }

    #[test]
    fn single_unique_temp_files_and_atomic_no_clobber() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("archive.zip");
        let mut first = VolumeWriter::new(&target, None, OverwritePolicy::Error).unwrap();
        let mut second = VolumeWriter::new(&target, None, OverwritePolicy::Error).unwrap();
        first.write_all(b"winner").unwrap();
        second.write_all(b"loser").unwrap();
        assert_eq!(first.commit(&CancelToken::new()).unwrap(), vec![target.clone()]);
        assert!(matches!(second.commit(&CancelToken::new()), Err(ArchiveError::AlreadyExists(_))));
        assert_eq!(fs::read(&target).unwrap(), b"winner");
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    }
}
