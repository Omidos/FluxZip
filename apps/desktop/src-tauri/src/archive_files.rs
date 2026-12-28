use fluxzip_core::{ArchiveError, ArchiveFormat, CancelToken, Result, detect_format_from_path};
use serde::Serialize;
use std::{
    fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
};

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Collision {
    pub exists: bool,
    pub suggested_output: String,
    pub can_replace: bool,
    pub checkable: bool,
}

impl Collision {
    pub fn unknown(name: &str) -> Self {
        Self {
            exists: false,
            suggested_output: name.into(),
            can_replace: false,
            checkable: false,
        }
    }
}

pub fn leaf(name: &str) -> Result<&str> {
    if name.trim().is_empty()
        || name == "."
        || name == ".."
        || name.contains(['/', '\\', '\0', ':'])
        || name.ends_with(['.', ' '])
    {
        return Err(ArchiveError::InvalidInput(
            "Choose a valid file name".into(),
        ));
    }
    Ok(name)
}

fn split_extension(name: &str) -> (&str, &str) {
    let lower = name.to_ascii_lowercase();
    for suffix in [".tar.gz", ".tar.xz", ".tar.bz2", ".tar.zst"] {
        if lower.ends_with(suffix) {
            return name.split_at(name.len() - suffix.len());
        }
    }
    match name.rfind('.') {
        Some(i) if i > 0 => name.split_at(i),
        _ => (name, ""),
    }
}

pub fn unique_name(name: &str, mut exists: impl FnMut(&str) -> Result<bool>) -> Result<String> {
    leaf(name)?;
    if !exists(name)? {
        return Ok(name.into());
    }
    let (stem, extension) = split_extension(name);
    let stem = stem
        .rsplit_once(" (")
        .filter(|(_, suffix)| {
            suffix
                .strip_suffix(')')
                .is_some_and(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()))
        })
        .map(|(stem, _)| stem)
        .unwrap_or(stem);
    for n in 1..=10_000 {
        let candidate = format!("{stem} ({n}){extension}");
        if !exists(&candidate)? {
            return Ok(candidate);
        }
    }
    Err(ArchiveError::InvalidInput(
        "Too many files with the same name".into(),
    ))
}

pub fn metadata(path: &Path) -> Result<Option<fs::Metadata>> {
    match fs::symlink_metadata(path) {
        Ok(meta) => Ok(Some(meta)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}

pub fn ordinary(meta: &fs::Metadata) -> bool {
    if !meta.file_type().is_file() {
        return false;
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if meta.file_attributes() & 0x400 != 0 {
            return false;
        }
    }
    true
}

pub fn check(path: &Path, display: &str) -> Result<Collision> {
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| ArchiveError::InvalidInput("Choose a file name".into()))?;
    let parent = path
        .parent()
        .ok_or_else(|| ArchiveError::InvalidInput("Choose a destination folder".into()))?;
    let meta = metadata(path)?;
    let candidate = unique_name(name, |n| Ok(metadata(&parent.join(n))?.is_some()))?;
    let suggested_output = if Path::new(display).is_absolute() {
        parent.join(candidate).to_string_lossy().into_owned()
    } else {
        candidate
    };
    Ok(Collision {
        exists: meta.is_some(),
        suggested_output,
        can_replace: meta.as_ref().is_some_and(ordinary),
        checkable: true,
    })
}

pub fn archive_name(name: &str) -> Result<()> {
    leaf(name)?;
    if detect_format_from_path(Path::new(name)) == ArchiveFormat::Unknown {
        return Err(ArchiveError::InvalidInput("Choose an archive file".into()));
    }
    Ok(())
}

pub fn archive_file(path: &Path) -> Result<()> {
    if !path.is_absolute()
        || path
            .components()
            .any(|c| matches!(c, std::path::Component::ParentDir))
    {
        return Err(ArchiveError::InvalidInput(
            "Choose an absolute archive path".into(),
        ));
    }
    archive_name(
        path.file_name()
            .and_then(|n| n.to_str())
            .unwrap_or_default(),
    )?;
    if !metadata(path)?.as_ref().is_some_and(ordinary) {
        return Err(ArchiveError::InvalidInput(
            "Choose an existing regular archive file (not a link or folder)".into(),
        ));
    }
    Ok(())
}

fn collision(path: &Path, err: io::Error) -> ArchiveError {
    if err.kind() == io::ErrorKind::AlreadyExists {
        ArchiveError::AlreadyExists(path.display().to_string())
    } else {
        err.into()
    }
}

pub fn rename(path: &Path, name: &str) -> Result<PathBuf> {
    archive_file(path)?;
    archive_name(name)?;
    let dest = path.with_file_name(name);
    if dest == path {
        return Ok(dest);
    }
    if detect_format_from_path(path) != detect_format_from_path(&dest) {
        return Err(ArchiveError::InvalidInput(
            "Keep the archive format when renaming".into(),
        ));
    }
    if metadata(&dest)?.is_some() {
        return Err(ArchiveError::AlreadyExists(dest.display().to_string()));
    }
    // A hard link is atomic and never replaces an existing path; emulated storage
    // may not support links, so use a create-new copy, preserving the original on failure.
    match fs::hard_link(path, &dest) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => return Err(collision(&dest, e)),
        Err(_) => {
            let mut original = fs::File::open(path)?;
            let mut target = fs::File::create_new(&dest).map_err(|e| collision(&dest, e))?;
            let result = io::copy(&mut original, &mut target).and_then(|_| target.sync_all());
            drop(target);
            if let Err(e) = result {
                let _ = fs::remove_file(&dest);
                return Err(e.into());
            }
        }
    }
    // If removal fails, keep both complete copies rather than risking data loss.
    fs::remove_file(path)?;
    Ok(dest)
}

pub fn delete(path: &Path) -> Result<()> {
    archive_file(path)?;
    fs::remove_file(path)?;
    Ok(())
}

/// Configuration shared by Android staging and its filesystem regression tests.
/// Do not exclude a separately selected file. Preserve unrelated archives,
/// and stage outside the selected folder to avoid adding temporary output to itself.
pub fn inside_folder_settings(
    inputs: &[PathBuf],
    destination: &Path,
    settings: &fluxzip_core::CompressionSettings,
) -> Result<(bool, fluxzip_core::CompressionSettings)> {
    let dir = destination
        .parent()
        .ok_or_else(|| ArchiveError::InvalidInput("Choose a destination folder".into()))?
        .canonicalize()?;
    let mut config = settings.clone();
    config.excluded_input = None;
    let existing = metadata(destination)?;
    if let Some(ref meta) = existing {
        if settings.overwrite != fluxzip_core::OverwritePolicy::Overwrite || !ordinary(meta) {
            return Err(ArchiveError::AlreadyExists(
                destination.display().to_string(),
            ));
        }
        let target = destination.canonicalize()?;
        if inputs
            .iter()
            .any(|p| p.canonicalize().is_ok_and(|input| input == target))
        {
            return Err(ArchiveError::InvalidInput(
                "The output archive cannot replace a selected input file".into(),
            ));
        }
    }
    // If the confirmed target disappeared before the operation began, never
    // replace a different file that happens to appear during compression.
    if existing.is_none() {
        config.overwrite = fluxzip_core::OverwritePolicy::Error;
    }
    let inside = inputs
        .iter()
        .any(|p| p.is_dir() && p.canonicalize().is_ok_and(|folder| dir.starts_with(folder)));
    if inside && existing.is_some() {
        config.excluded_input = Some(destination.canonicalize()?);
    }
    Ok((inside, config))
}

/// Desktop counterpart to Android's private staging workflow. The usual
/// router path stays untouched for destinations outside selected folders,
/// notably split-volume archives. For an inside-folder destination, stage only
/// the new archive somewhere outside *all* selected inputs before publishing.
pub fn compress_desktop(
    router: &fluxzip_router::FluxZipRouter,
    inputs: &[PathBuf],
    destination: &Path,
    settings: &fluxzip_core::CompressionSettings,
    token: &CancelToken,
    cb: Option<fluxzip_core::ProgressCallback<'_>>,
) -> Result<fluxzip_core::OperationSummary> {
    use fluxzip_core::{ArchiveEngine, OverwritePolicy};
    let parent = destination
        .parent()
        .ok_or_else(|| ArchiveError::InvalidInput("Choose a destination folder".into()))?
        .canonicalize()?;
    let selected_folders = inputs
        .iter()
        .filter(|p| p.is_dir())
        .map(|p| p.canonicalize())
        .collect::<io::Result<Vec<_>>>()?;
    let inside = selected_folders
        .iter()
        .any(|folder| parent.starts_with(folder));
    if !inside {
        return router.compress(inputs, destination, settings, token, cb);
    }
    if settings.volume_size.is_some() {
        return Err(ArchiveError::Unsupported(
            "For split archives choose a destination outside the selected folder.".into(),
        ));
    }
    if token.is_cancelled() {
        return Err(ArchiveError::Cancelled);
    }
    let started = std::time::Instant::now();
    let (_, mut staged_settings) = inside_folder_settings(inputs, destination, settings)?;
    let publish_policy = staged_settings.overwrite;
    staged_settings.overwrite = OverwritePolicy::Error;
    let name = destination
        .file_name()
        .ok_or_else(|| ArchiveError::InvalidInput("Choose a valid archive name".into()))?;
    // Prefer a same-volume, outside-folder ancestor; if it is unwritable, use the
    // normal system temp directory only if that is also outside every input.
    let mut candidates: Vec<PathBuf> = parent.ancestors().skip(1).map(Path::to_owned).collect();
    if let Ok(temp) = std::env::temp_dir().canonicalize() {
        candidates.push(temp);
    }
    let stage = candidates.into_iter().filter(|root| !selected_folders.iter().any(|folder| root.starts_with(folder)))
        .find_map(|root| tempfile::Builder::new().prefix(".fluxzip-").tempdir_in(root).ok())
        .ok_or_else(|| ArchiveError::InvalidInput("Choose an archive destination outside the selected folder: no writable staging folder is available.".into()))?;
    let staged = stage.path().join(name);
    let mut summary = router.compress(inputs, &staged, &staged_settings, token, cb)?;
    if summary.output_paths.len() != 1
        || summary.output_paths[0].canonicalize()? != staged.canonicalize()?
    {
        return Err(ArchiveError::Other(
            "Unexpected staged archive output".into(),
        ));
    }
    if token.is_cancelled() {
        return Err(ArchiveError::Cancelled);
    }
    let final_path = parent.join(name);
    if publish_policy == OverwritePolicy::Overwrite && metadata(&final_path)?.is_some() {
        replace(&staged, &final_path, token)?;
    } else {
        publish_new_desktop(&staged, &final_path, token)?;
    }
    summary.destination_dir = Some(parent);
    summary.output_paths = vec![final_path];
    summary.elapsed_ms = started.elapsed().as_millis().max(1) as u64;
    summary.speed_bytes_per_sec =
        summary.input_bytes as f64 / started.elapsed().as_secs_f64().max(0.001);
    Ok(summary)
}

fn publish_new_desktop(source: &Path, destination: &Path, token: &CancelToken) -> Result<()> {
    if token.is_cancelled() {
        return Err(ArchiveError::Cancelled);
    }
    match fs::hard_link(source, destination) {
        Ok(()) => return Ok(()),
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
            return Err(collision(destination, e));
        }
        Err(_) => {}
    }
    // When staging on another filesystem, first copy to a sibling temporary file.
    // persist_noclobber prevents a race from replacing another file.
    let staged = copy_to_sibling(source, destination, token)?;
    if token.is_cancelled() {
        return Err(ArchiveError::Cancelled);
    }
    staged
        .persist_noclobber(destination)
        .map_err(|e| collision(destination, e.error))?;
    Ok(())
}

fn copy_to_sibling(
    source: &Path,
    destination: &Path,
    token: &CancelToken,
) -> Result<tempfile::NamedTempFile> {
    let mut staged = tempfile::NamedTempFile::new_in(
        destination
            .parent()
            .ok_or_else(|| ArchiveError::InvalidInput("Invalid destination".into()))?,
    )?;
    let mut input = fs::File::open(source)?;
    let mut buf = vec![0; 256 * 1024];
    loop {
        if token.is_cancelled() {
            return Err(ArchiveError::Cancelled);
        }
        let count = input.read(&mut buf)?;
        if count == 0 {
            break;
        }
        staged.write_all(&buf[..count])?;
    }
    staged.as_file().sync_all()?;
    Ok(staged)
}

// The old destination remains intact until the complete new archive is ready.
// A sibling temporary file ensures the final replacement is on the same filesystem.
pub fn replace(source: &Path, destination: &Path, token: &CancelToken) -> Result<()> {
    if !metadata(destination)?.as_ref().is_some_and(ordinary) {
        return Err(ArchiveError::InvalidInput(
            "Only an existing regular file can be replaced".into(),
        ));
    }
    let staged = copy_to_sibling(source, destination, token)?;
    if token.is_cancelled() {
        return Err(ArchiveError::Cancelled);
    }
    if !metadata(destination)?.as_ref().is_some_and(ordinary) {
        return Err(ArchiveError::InvalidInput(
            "Destination changed before replacement".into(),
        ));
    }
    staged.persist(destination).map_err(|e| e.error)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn numbers_compound_names_and_skips_used_suffixes() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("Årsrapport.tar.zst");
        fs::write(&p, b"old").unwrap();
        fs::write(dir.path().join("Årsrapport (1).tar.zst"), b"old").unwrap();
        let c = check(&p, "Årsrapport.tar.zst").unwrap();
        assert!(c.exists && c.can_replace && c.checkable);
        assert_eq!(c.suggested_output, "Årsrapport (2).tar.zst");
    }
    #[test]
    fn rename_no_overwrite_and_delete_only_file() {
        let dir = tempfile::tempdir().unwrap();
        let a = dir.path().join("a.zip");
        let b = dir.path().join("b.zip");
        fs::write(&a, b"a").unwrap();
        fs::write(&b, b"b").unwrap();
        assert!(matches!(
            rename(&a, "b.zip"),
            Err(ArchiveError::AlreadyExists(_))
        ));
        assert_eq!(fs::read(&b).unwrap(), b"b");
        assert!(rename(&a, "../b.zip").is_err());
        assert!(rename(&a, "b.7z").is_err());
        let c = rename(&a, "c.zip").unwrap();
        assert!(!a.exists());
        assert_eq!(fs::read(&c).unwrap(), b"a");
        let folder = dir.path().join("dir.zip");
        fs::create_dir(&folder).unwrap();
        assert!(delete(&folder).is_err());
        delete(&c).unwrap();
        assert!(!c.exists());
        assert!(folder.exists());
    }
    #[test]
    fn replacement_keeps_original_if_cancelled() {
        let dir = tempfile::tempdir().unwrap();
        let a = dir.path().join("a.zip");
        let b = dir.path().join("b.zip");
        fs::write(&a, b"new").unwrap();
        fs::write(&b, b"old").unwrap();
        let token = CancelToken::new();
        token.cancel();
        assert!(replace(&a, &b, &token).is_err());
        assert_eq!(fs::read(&b).unwrap(), b"old");
        replace(&a, &b, &CancelToken::new()).unwrap();
        assert_eq!(fs::read(&b).unwrap(), b"new");
    }
    #[test]
    fn zip_router_collision_keep_both_replace_and_rename_roundtrip() {
        use fluxzip_core::{ArchiveEngine, CompressionSettings, ExtractOptions, OverwritePolicy};
        use fluxzip_router::FluxZipRouter;
        let temp = tempfile::tempdir().unwrap();
        let data = temp.path().join("Årsrapport.txt");
        let archive = temp.path().join("Arkiv.zip");
        let settings = CompressionSettings::default();
        let router = FluxZipRouter::new();
        let cancel = CancelToken::new();
        fs::write(&data, b"old report").unwrap();
        router
            .compress(&[data.clone()], &archive, &settings, &cancel, None)
            .unwrap();
        let original = fs::read(&archive).unwrap();

        fs::write(&data, b"new report").unwrap();
        assert!(matches!(
            router.compress(&[data.clone()], &archive, &settings, &cancel, None),
            Err(ArchiveError::AlreadyExists(_))
        ));
        assert_eq!(fs::read(&archive).unwrap(), original);
        let sibling = PathBuf::from(
            check(&archive, &archive.to_string_lossy())
                .unwrap()
                .suggested_output,
        );
        assert_eq!(sibling.file_name().unwrap(), "Arkiv (1).zip");
        router
            .compress(&[data.clone()], &sibling, &settings, &cancel, None)
            .unwrap();
        assert_eq!(fs::read(&archive).unwrap(), original);

        // Model the Android publication step: a completed archive from private
        // staging replaces the original only after confirmation and successful copy.
        replace(&sibling, &archive, &cancel).unwrap();
        let renamed = rename(&archive, "Rapport.zip").unwrap();
        let out = temp.path().join("extract");
        router
            .extract(
                &renamed,
                &ExtractOptions {
                    output_dir: out.clone(),
                    include: vec![],
                    threads: 0,
                    password: None,
                    overwrite: OverwritePolicy::Error,
                },
                &cancel,
                None,
            )
            .unwrap();
        assert_eq!(fs::read(out.join("Årsrapport.txt")).unwrap(), b"new report");
        delete(&renamed).unwrap();
        assert!(sibling.is_file() && !renamed.exists());
    }
    #[test]
    fn replace_inside_selected_folder_excludes_only_exact_old_archive_all_native_formats() {
        use fluxzip_core::{ArchiveEngine, CompressionSettings, ExtractOptions, OverwritePolicy};
        use fluxzip_router::FluxZipRouter;
        for format in [
            ArchiveFormat::Zip,
            ArchiveFormat::SevenZip,
            ArchiveFormat::TarZst,
        ] {
            let temp = tempfile::tempdir().unwrap();
            let download = temp.path().join("Download");
            let nested = download.join("nested");
            fs::create_dir_all(&nested).unwrap();
            fs::create_dir(download.join("empty")).unwrap();
            let name = format!("Download{}", format.default_extension());
            let archive = download.join(&name);
            let other = download.join("other.zip");
            let duplicate = nested.join(&name);
            let payload = download.join("Årsrapport.txt");
            let seed = temp.path().join("old.txt");
            fs::write(&seed, b"old report").unwrap();
            fs::write(&payload, b"new report").unwrap();
            fs::write(&other, b"other archive bytes").unwrap();
            fs::write(&duplicate, b"same name different path").unwrap();
            let router = FluxZipRouter::new();
            let token = CancelToken::new();
            let fresh = CompressionSettings {
                format,
                threads: 2,
                ..Default::default()
            };
            router
                .compress(&[seed], &archive, &fresh, &token, None)
                .unwrap();
            let old = fs::read(&archive).unwrap();

            // Keep both: output does not exist and the original archive is valid
            // selected content. It must not be excluded.
            let keep_name = check(&archive, &archive.to_string_lossy())
                .unwrap()
                .suggested_output;
            let (inside, keep_config) =
                inside_folder_settings(&[download.clone()], Path::new(&keep_name), &fresh).unwrap();
            assert!(inside && keep_config.excluded_input.is_none());
            let staged_keep = temp
                .path()
                .join(format!("keep{}", format.default_extension()));
            let keep = router
                .compress(
                    &[download.clone()],
                    &staged_keep,
                    &keep_config,
                    &token,
                    None,
                )
                .unwrap();
            assert_eq!(keep.files_count, 4);
            let old_entry = format!("Download/{name}");
            let listing = router.list(&staged_keep, None).unwrap();
            assert!(listing.entries.iter().any(|e| e.path == old_entry));

            // Confirmed replacement: stage new archive outside the input root.
            let overwrite = CompressionSettings {
                overwrite: OverwritePolicy::Overwrite,
                ..fresh
            };
            let (inside, config) =
                inside_folder_settings(&[download.clone()], &archive, &overwrite).unwrap();
            assert!(inside && config.excludes_input(&archive));
            assert!(!config.excludes_input(&duplicate) && !config.excludes_input(&other));
            assert!(
                inside_folder_settings(&[download.clone(), archive.clone()], &archive, &overwrite)
                    .is_err()
            );
            let staged = temp
                .path()
                .join(format!("new{}", format.default_extension()));
            let summary = router
                .compress(&[download.clone()], &staged, &config, &token, None)
                .unwrap();
            assert_eq!(summary.files_count, 3, "{format:?}");
            assert_eq!(summary.directories_count, Some(3), "{format:?}");
            assert_eq!(summary.input_bytes, 53, "{format:?}");
            assert_eq!(
                fs::read(&archive).unwrap(),
                old,
                "{format:?}: original changed while compressing"
            );
            let listing = router.list(&staged, None).unwrap();
            assert!(
                !listing.entries.iter().any(|e| e.path == old_entry),
                "{format:?}"
            );
            assert_eq!(listing.entries.iter().filter(|e| !e.is_dir).count(), 3);
            let cancel = CancelToken::new();
            cancel.cancel();
            assert!(replace(&staged, &archive, &cancel).is_err());
            assert_eq!(fs::read(&archive).unwrap(), old);
            replace(&staged, &archive, &token).unwrap();
            let out = temp.path().join("out");
            router
                .extract(
                    &archive,
                    &ExtractOptions {
                        output_dir: out.clone(),
                        include: vec![],
                        threads: 2,
                        password: None,
                        overwrite: OverwritePolicy::Error,
                    },
                    &token,
                    None,
                )
                .unwrap();
            let extracted = out.join("Download");
            assert_eq!(
                fs::read(extracted.join("Årsrapport.txt")).unwrap(),
                b"new report"
            );
            assert_eq!(
                fs::read(extracted.join("other.zip")).unwrap(),
                b"other archive bytes"
            );
            assert_eq!(
                fs::read(extracted.join("nested").join(&name)).unwrap(),
                b"same name different path"
            );
            assert!(!extracted.join(&name).exists());
            assert!(extracted.join("empty").is_dir());
        }
    }
    #[test]
    fn desktop_inside_folder_publish_keep_both_replace_all_native_formats() {
        use fluxzip_core::{ArchiveEngine, CompressionSettings, ExtractOptions, OverwritePolicy};
        use fluxzip_router::FluxZipRouter;
        for format in [
            ArchiveFormat::Zip,
            ArchiveFormat::SevenZip,
            ArchiveFormat::TarZst,
        ] {
            let temp = tempfile::tempdir().unwrap();
            let input = temp.path().join("Download");
            let nested = input.join("nested");
            fs::create_dir_all(&nested).unwrap();
            fs::create_dir(input.join("empty")).unwrap();
            let name = format!("Download{}", format.default_extension());
            let archive = input.join(&name);
            let duplicate = nested.join(&name);
            let data = input.join("Årsrapport.txt");
            fs::write(&duplicate, b"same name different path").unwrap();
            fs::write(&data, b"first").unwrap();
            let router = FluxZipRouter::new();
            let token = CancelToken::new();
            let fresh = CompressionSettings {
                format,
                threads: 2,
                ..Default::default()
            };
            // Initial archive can be placed inside the selected folder.
            let initial =
                compress_desktop(&router, &[input.clone()], &archive, &fresh, &token, None)
                    .unwrap();
            assert_eq!(initial.files_count, 2);
            assert_eq!(initial.directories_count, Some(3));
            let original = fs::read(&archive).unwrap();
            // The output's sibling name is unique; existing archive stays a selected input.
            let sibling = PathBuf::from(
                check(&archive, &archive.to_string_lossy())
                    .unwrap()
                    .suggested_output,
            );
            fs::write(&data, b"second").unwrap();
            let keep = compress_desktop(&router, &[input.clone()], &sibling, &fresh, &token, None)
                .unwrap();
            assert_eq!(keep.files_count, 3);
            assert_eq!(fs::read(&archive).unwrap(), original);
            let sibling_bytes = fs::read(&sibling).unwrap();
            // Explicit replacement excludes just the old target, never unrelated siblings.
            let overwrite = CompressionSettings {
                overwrite: OverwritePolicy::Overwrite,
                ..fresh
            };
            let cancelled = CancelToken::new();
            cancelled.cancel();
            assert!(
                compress_desktop(
                    &router,
                    &[input.clone()],
                    &archive,
                    &overwrite,
                    &cancelled,
                    None
                )
                .is_err()
            );
            assert_eq!(fs::read(&archive).unwrap(), original);
            assert!(
                compress_desktop(
                    &router,
                    &[input.clone(), archive.clone()],
                    &archive,
                    &overwrite,
                    &token,
                    None
                )
                .is_err()
            );
            fs::write(&data, b"third").unwrap();
            let replaced = compress_desktop(
                &router,
                &[input.clone()],
                &archive,
                &overwrite,
                &token,
                None,
            )
            .unwrap();
            assert_eq!(replaced.files_count, 3);
            assert_eq!(replaced.directories_count, Some(3));
            assert_eq!(fs::read(&sibling).unwrap(), sibling_bytes);
            let out = temp.path().join("extract");
            router
                .extract(
                    &archive,
                    &ExtractOptions {
                        output_dir: out.clone(),
                        include: vec![],
                        threads: 2,
                        password: None,
                        overwrite: OverwritePolicy::Error,
                    },
                    &token,
                    None,
                )
                .unwrap();
            let extracted = out.join("Download");
            assert_eq!(
                fs::read(extracted.join("Årsrapport.txt")).unwrap(),
                b"third"
            );
            assert_eq!(
                fs::read(extracted.join("nested").join(&name)).unwrap(),
                b"same name different path"
            );
            assert_eq!(
                fs::read(extracted.join(sibling.file_name().unwrap())).unwrap(),
                sibling_bytes
            );
            assert!(!extracted.join(&name).exists());
            assert!(extracted.join("empty").is_dir());
            assert!(!fs::read_dir(temp.path()).unwrap().any(|e| {
                e.unwrap()
                    .file_name()
                    .to_string_lossy()
                    .starts_with(".fluxzip-")
            }));
        }
    }

    #[test]
    fn desktop_split_archive_outside_source_still_roundtrips() {
        use fluxzip_core::{ArchiveEngine, CompressionSettings, ExtractOptions, OverwritePolicy};
        use fluxzip_router::FluxZipRouter;
        let temp = tempfile::tempdir().unwrap();
        let input = temp.path().join("input");
        fs::create_dir(&input).unwrap();
        let bytes = (0..256 * 1024).map(|i| (i % 251) as u8).collect::<Vec<_>>();
        fs::write(input.join("test.bin"), &bytes).unwrap();
        let router = FluxZipRouter::new();
        let token = CancelToken::new();
        let settings = CompressionSettings {
            volume_size: Some(64 * 1024),
            level: 0,
            ..Default::default()
        };
        assert!(matches!(
            compress_desktop(
                &router,
                &[input.clone()],
                &input.join("split.zip"),
                &settings,
                &token,
                None
            ),
            Err(ArchiveError::Unsupported(_))
        ));
        let summary = compress_desktop(
            &router,
            &[input],
            &temp.path().join("split.zip"),
            &settings,
            &token,
            None,
        )
        .unwrap();
        assert!(summary.output_paths.len() > 1);
        let out = temp.path().join("extract");
        router
            .extract(
                &summary.output_paths[0],
                &ExtractOptions {
                    output_dir: out.clone(),
                    include: vec![],
                    threads: 2,
                    password: None,
                    overwrite: OverwritePolicy::Error,
                },
                &token,
                None,
            )
            .unwrap();
        assert_eq!(fs::read(out.join("input/test.bin")).unwrap(), bytes);
    }
    #[cfg(unix)]
    #[test]
    fn link_not_replaced_or_deleted() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("target");
        fs::write(&target, b"safe").unwrap();
        let link = dir.path().join("link.zip");
        std::os::unix::fs::symlink(&target, &link).unwrap();
        assert!(!check(&link, "link.zip").unwrap().can_replace);
        assert!(delete(&link).is_err());
        assert!(rename(&link, "x.zip").is_err());
        assert_eq!(fs::read(&target).unwrap(), b"safe");
    }
}
