mod crc32_combine;
mod crypto;
mod deflate_sync;
mod reader;
mod volumes;
mod writer;
mod zip_format;

use fluxzip_core::{
    ArchiveEngine, ArchiveListing, CancelToken, CompressionSettings, ExtractOptions,
    OperationSummary, ProgressCallback, Result,
};
use std::path::{Path, PathBuf};
use std::{fs::File,sync::{Arc,Mutex}};

/// FluxZip's native multi-threaded ZIP / Zip64 engine.
#[derive(Debug, Default, Clone)]
pub struct ParallelZipEngine;

impl ParallelZipEngine {
    pub fn new() -> Self {
        Self
    }
    pub fn list_for_vfs(&self, archive: &Path, cancel: &CancelToken) -> Result<ArchiveListing> {
        reader::list_zip_vfs(archive, cancel)
    }
    pub fn preview_snapshot(bytes:&[u8],canonical:&str,cancel:&CancelToken,max_output:u64)->Result<Vec<u8>>{
        reader::preview_zip_snapshot(bytes,canonical,cancel,max_output)
    }
    pub fn preview_entry(&self, archive: &Path, canonical: &str, password: Option<&str>, cancel: &CancelToken) -> Result<Vec<u8>> {
        reader::preview_zip(archive, canonical, password, cancel)
    }
    pub fn list_for_vfs_pinned(&self,archive:&Path,files:Vec<Arc<Mutex<File>>>,cancel:&CancelToken)->Result<ArchiveListing>{
        reader::list_zip_vfs_reader(archive,volumes::VolumeReader::from_pinned(files)?,cancel)
    }
    pub fn preview_entry_pinned(&self,files:Vec<Arc<Mutex<File>>>,canonical:&str,password:Option<&str>,cancel:&CancelToken)->Result<Vec<u8>>{
        reader::preview_zip_reader(volumes::VolumeReader::from_pinned(files)?,canonical,password,cancel)
    }
}

impl ArchiveEngine for ParallelZipEngine {
    fn name(&self) -> &'static str {
        "fluxzip-zip"
    }

    fn compress(
        &self,
        inputs: &[PathBuf],
        output: &Path,
        settings: &CompressionSettings,
        cancel: &CancelToken,
        on_progress: Option<ProgressCallback<'_>>,
    ) -> Result<OperationSummary> {
        writer::compress_zip(inputs, output, settings, cancel, on_progress)
    }

    fn extract(
        &self,
        archive: &Path,
        options: &ExtractOptions,
        cancel: &CancelToken,
        on_progress: Option<ProgressCallback<'_>>,
    ) -> Result<OperationSummary> {
        reader::extract_zip(archive, options, cancel, on_progress)
    }

    fn list(&self, archive: &Path, _password: Option<&str>) -> Result<ArchiveListing> {
        reader::list_zip(archive)
    }

    fn test(
        &self,
        archive: &Path,
        password: Option<&str>,
        threads: usize,
        cancel: &CancelToken,
        on_progress: Option<ProgressCallback<'_>>,
    ) -> Result<OperationSummary> {
        reader::test_zip(archive, password, threads, cancel, on_progress)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fluxzip_core::{ArchiveError, OverwritePolicy};
    use std::fs;
    use tempfile::tempdir;

    #[test]
    fn parallel_zip_roundtrip_large_multiblock_file() {
        let dir = tempdir().unwrap();
        let src = dir.path().join("big_åkerman.bin");
        // 4.5 MiB patterned file -> 5 parallel blocks at 1 MiB block size
        let mut payload = Vec::with_capacity(4_500_000);
        for i in 0..4_500_000u32 {
            payload.push(((i % 251) ^ ((i >> 8) % 13)) as u8);
        }
        fs::write(&src, &payload).unwrap();

        let zip_path = dir.path().join("out.zip");
        let engine = ParallelZipEngine::new();
        let settings = CompressionSettings {
            level: 6,
            block_size: 1024 * 1024,
            ..Default::default()
        };

        let summary = engine
            .compress(&[src.clone()], &zip_path, &settings, &CancelToken::new(), None)
            .unwrap();
        assert_eq!(summary.files_count, 1);
        assert_eq!(summary.input_bytes, payload.len() as u64);

        let listing = engine.list(&zip_path, None).unwrap();
        assert_eq!(listing.entries.len(), 1);
        assert_eq!(listing.entries[0].path, "big_åkerman.bin");
        assert!(listing.entries[0].has_block_index);

        engine
            .test(&zip_path, None, 0, &CancelToken::new(), None)
            .unwrap();

        let out_dir = dir.path().join("extracted");
        engine
            .extract(
                &zip_path,
                &ExtractOptions {
                    output_dir: out_dir.clone(),
                    include: vec![],
                    threads: 0,
                    password: None,
                    overwrite: OverwritePolicy::Error,
                },
                &CancelToken::new(),
                None,
            )
            .unwrap();

        let restored = fs::read(out_dir.join("big_åkerman.bin")).unwrap();
        assert_eq!(restored, payload);
    }

    #[test]
    fn direct_zip_invalid_explicit_password_or_headers_preserve_output() {
        let engine=ParallelZipEngine::new();let dir=tempdir().unwrap();
        let source=dir.path().join("source.txt");fs::write(&source,b"source").unwrap();
        let output=dir.path().join("existing.zip");fs::write(&output,b"existing sentinel").unwrap();
        for settings in [
            CompressionSettings{password:Some(String::new()),overwrite:OverwritePolicy::Overwrite,..Default::default()},
            CompressionSettings{password:Some("  ".into()),overwrite:OverwritePolicy::Overwrite,..Default::default()},
            CompressionSettings{password:Some("fixture-pass".into()),encrypt_headers:true,overwrite:OverwritePolicy::Overwrite,..Default::default()},
            CompressionSettings{format:fluxzip_core::ArchiveFormat::SevenZip,password:Some("fixture-pass".into()),encrypt_headers:true,overwrite:OverwritePolicy::Overwrite,..Default::default()},
            CompressionSettings{format:fluxzip_core::ArchiveFormat::TarZst,overwrite:OverwritePolicy::Overwrite,..Default::default()},
        ] {
            let result=engine.compress(std::slice::from_ref(&source),&output,&settings,&CancelToken::new(),None);
            assert!(matches!(result,Err(ArchiveError::Unsupported(_)|ArchiveError::PasswordRequired)),"{result:?}");
            assert_eq!(fs::read(&output).unwrap(),b"existing sentinel");
            assert_eq!(fs::read(&source).unwrap(),b"source");
            assert_eq!(fs::read_dir(dir.path()).unwrap().count(),2);
        }
    }

    #[test]
    fn aes256_encrypted_roundtrip_and_wrong_password() {
        let dir = tempdir().unwrap();
        let src = dir.path().join("hemligt.txt");
        let content = "Topphemliga svenska tecken: åäöÅÄÖ! ".repeat(5000);
        fs::write(&src, content.as_bytes()).unwrap();

        let zip_path = dir.path().join("secret.zip");
        let engine = ParallelZipEngine::new();
        let settings = CompressionSettings {
            password: Some("SuperHemligt123!".into()),
            ..Default::default()
        };

        engine
            .compress(&[src], &zip_path, &settings, &CancelToken::new(), None)
            .unwrap();

        // Wrong password must fail with WrongPassword
        let err = engine.test(&zip_path, Some("FelLösen"), 0, &CancelToken::new(), None);
        assert!(matches!(err, Err(ArchiveError::WrongPassword)));

        // Right password extracts cleanly
        let out_dir = dir.path().join("out");
        engine
            .extract(
                &zip_path,
                &ExtractOptions {
                    output_dir: out_dir.clone(),
                    include: vec![],
                    threads: 0,
                    password: Some("SuperHemligt123!".into()),
                    overwrite: OverwritePolicy::Error,
                },
                &CancelToken::new(),
                None,
            )
            .unwrap();

        assert_eq!(fs::read_to_string(out_dir.join("hemligt.txt")).unwrap(), content);
    }

    #[test]
    fn split_volumes_roundtrip() {
        let dir = tempdir().unwrap();
        let src = dir.path().join("data.bin");
        let payload: Vec<u8> = (0..600_000u32).map(|i| ((i * 31) % 256) as u8).collect();
        fs::write(&src, &payload).unwrap();

        let zip_path = dir.path().join("split.zip");
        let engine = ParallelZipEngine::new();
        let settings = CompressionSettings {
            level: 0, // Store so size stays predictable > 3 volumes
            volume_size: Some(200_000),
            ..Default::default()
        };

        let summary = engine
            .compress(&[src], &zip_path, &settings, &CancelToken::new(), None)
            .unwrap();
        assert!(summary.output_paths.len() >= 3);
        let first_vol = &summary.output_paths[0];
        assert!(first_vol.to_string_lossy().ends_with(".zip.001"));

        let out_dir = dir.path().join("out");
        engine
            .extract(
                first_vol,
                &ExtractOptions {
                    output_dir: out_dir.clone(),
                    include: vec![],
                    threads: 0,
                    password: None,
                    overwrite: OverwritePolicy::Error,
                },
                &CancelToken::new(),
                None,
            )
            .unwrap();

        assert_eq!(fs::read(out_dir.join("data.bin")).unwrap(), payload);
    }
}
