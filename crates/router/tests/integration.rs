use fluxzip_core::{
    ArchiveEngine, ArchiveError, ArchiveFormat, CancelToken, CompressionSettings, ExtractOptions,
    OverwritePolicy,
};
use fluxzip_router::FluxZipRouter;
use std::fs;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use tempfile::tempdir;

fn make_extract_opts(dir: PathBuf, password: Option<String>) -> ExtractOptions {
    ExtractOptions {
        output_dir: dir,
        include: vec![],
        threads: 0,
        password,
        overwrite: OverwritePolicy::Error,
    }
}

fn find_7z() -> Option<&'static str> {
    for bin in ["7zz", "7z"] {
        if Command::new(bin)
            .arg("--help")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|s| s.success())
        {
            return Some(bin);
        }
    }
    None
}

fn has_unzip() -> bool {
    Command::new("unzip")
        .arg("-v")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

#[test]
fn parallel_zip_cross_compat_with_7z_and_unzip() {
    let dir = tempdir().unwrap();
    let src = dir.path().join("database_mock.bin");
    // 3.5 MiB multi-block compressible data
    let mut data = Vec::with_capacity(3_500_000);
    for i in 0..3_500_000u32 {
        data.push(((i % 197) ^ ((i / 256) % 19)) as u8);
    }
    fs::write(&src, &data).unwrap();

    let zip_path = dir.path().join("compat.zip");
    let router = FluxZipRouter::new();
    let settings = CompressionSettings {
        format: ArchiveFormat::Zip,
        level: 6,
        block_size: 512 * 1024,
        ..Default::default()
    };

    router
        .compress(&[src], &zip_path, &settings, &CancelToken::new(), None)
        .unwrap();

    // Verify with FluxZip itself
    router
        .test(&zip_path, None, 0, &CancelToken::new(), None)
        .unwrap();

    // Verify with 7z if available
    if let Some(bin) = find_7z() {
        let out = Command::new(bin).arg("t").arg(&zip_path).output().unwrap();
        assert!(
            out.status.success(),
            "7z t failed: stdout={} stderr={}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
    }

    // Verify with unzip if available
    if has_unzip() {
        let out = Command::new("unzip").arg("-t").arg(&zip_path).output().unwrap();
        assert!(
            out.status.success(),
            "unzip -t failed: stdout={} stderr={}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
    }

    // Extract with FluxZip and verify byte-exact equality
    let out_dir = dir.path().join("out");
    router
        .extract(&zip_path, &make_extract_opts(out_dir.clone(), None), &CancelToken::new(), None)
        .unwrap();
    assert_eq!(fs::read(out_dir.join("database_mock.bin")).unwrap(), data);
}

#[test]
fn winzip_aes256_cross_compat_with_7z() {
    let dir = tempdir().unwrap();
    let src = dir.path().join("hemligt_dokument.txt");
    let content = "Känslig testdata med åäöÅÄÖ och mellanslag!\n".repeat(4000);
    fs::write(&src, content.as_bytes()).unwrap();

    // ASCII password ensures identical bytes across Linux UTF-8 and Windows ANSI CLI codepages
    let pw = "FluxZipAES256!2026";
    let zip_path = dir.path().join("aes.zip");
    let router = FluxZipRouter::new();
    let settings = CompressionSettings {
        format: ArchiveFormat::Zip,
        level: 6,
        password: Some(pw.into()),
        ..Default::default()
    };

    router
        .compress(&[src.clone()], &zip_path, &settings, &CancelToken::new(), None)
        .unwrap();

    // Wrong password must fail
    let bad = router.test(&zip_path, Some("wrong-pw"), 0, &CancelToken::new(), None);
    assert!(matches!(bad, Err(ArchiveError::WrongPassword)));

    // Right password works with 7z on both Linux and Windows
    if let Some(bin) = find_7z() {
        let out = Command::new(bin)
            .arg("t")
            .arg(format!("-p{pw}"))
            .arg(&zip_path)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "7z t AES-256 failed: stdout={} stderr={}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
    }

    // Extract with FluxZip
    let out_dir = dir.path().join("out");
    router
        .extract(
            &zip_path,
            &make_extract_opts(out_dir.clone(), Some(pw.into())),
            &CancelToken::new(),
            None,
        )
        .unwrap();
    assert_eq!(
        fs::read_to_string(out_dir.join("hemligt_dokument.txt")).unwrap(),
        content
    );

    // Also verify Swedish Unicode password roundtrip in FluxZip itself
    let uni_pw = "FluxZipAES256!åäö";
    let uni_zip = dir.path().join("aes_unicode.zip");
    router
        .compress(
            &[src],
            &uni_zip,
            &CompressionSettings {
                format: ArchiveFormat::Zip,
                level: 6,
                password: Some(uni_pw.into()),
                ..Default::default()
            },
            &CancelToken::new(),
            None,
        )
        .unwrap();
    router
        .test(&uni_zip, Some(uni_pw), 0, &CancelToken::new(), None)
        .unwrap();
}

#[test]
fn unicode_nested_empty_and_500_small_files() {
    let dir = tempdir().unwrap();
    let root = dir.path().join("Mapp ÅÄÖ");
    fs::create_dir_all(root.join("tom_mapp")).unwrap();
    fs::create_dir_all(root.join("djup/nivå två/tre")).unwrap();
    fs::write(root.join("tom.txt"), b"").unwrap();
    fs::write(root.join("djup/nivå två/tre/svensk fil åäöÅÄÖ.txt"), "Hej världen åäö!".as_bytes())
        .unwrap();

    let small_dir = root.join("många_små");
    fs::create_dir_all(&small_dir).unwrap();
    for i in 0..520 {
        fs::write(
            small_dir.join(format!("fil_{i:04}.txt")),
            format!("innehåll för fil nummer {i}\n").repeat(10),
        )
        .unwrap();
    }

    let zip_path = dir.path().join("edge_cases.zip");
    let router = FluxZipRouter::new();
    router
        .compress(&[root.clone()], &zip_path, &CompressionSettings::default(), &CancelToken::new(), None)
        .unwrap();

    let listing = router.list(&zip_path, None).unwrap();
    assert!(listing.entries.len() >= 522);

    if let Some(bin) = find_7z() {
        let out = Command::new(bin).arg("t").arg(&zip_path).output().unwrap();
        assert!(
            out.status.success(),
            "7z t edge cases failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    let out_dir = dir.path().join("extracted");
    router
        .extract(&zip_path, &make_extract_opts(out_dir.clone(), None), &CancelToken::new(), None)
        .unwrap();

    assert!(out_dir.join("Mapp ÅÄÖ/tom_mapp").is_dir());
    assert_eq!(fs::read(out_dir.join("Mapp ÅÄÖ/tom.txt")).unwrap().len(), 0);
    assert_eq!(
        fs::read_to_string(out_dir.join("Mapp ÅÄÖ/djup/nivå två/tre/svensk fil åäöÅÄÖ.txt"))
            .unwrap(),
        "Hej världen åäö!"
    );
    assert_eq!(
        fs::read_to_string(out_dir.join("Mapp ÅÄÖ/många_små/fil_0519.txt")).unwrap(),
        "innehåll för fil nummer 519\n".repeat(10)
    );
}

#[test]
fn split_volumes_extract_cleanly() {
    let dir = tempdir().unwrap();
    let src = dir.path().join("vol_payload.bin");
    let payload: Vec<u8> = (0..500_000u32).map(|i| ((i * 73 + 17) % 256) as u8).collect();
    fs::write(&src, &payload).unwrap();

    let zip_base = dir.path().join("split_test.zip");
    let router = FluxZipRouter::new();
    let settings = CompressionSettings {
        format: ArchiveFormat::Zip,
        level: 0,
        volume_size: Some(150_000),
        ..Default::default()
    };

    let summary = router
        .compress(&[src], &zip_base, &settings, &CancelToken::new(), None)
        .unwrap();
    assert!(summary.output_paths.len() >= 3);

    let out_dir = dir.path().join("out");
    router
        .extract(
            &summary.output_paths[0],
            &make_extract_opts(out_dir.clone(), None),
            &CancelToken::new(),
            None,
        )
        .unwrap();
    assert_eq!(fs::read(out_dir.join("vol_payload.bin")).unwrap(), payload);
}

#[test]
fn formats_7z_tar_zst_tar_gz_tar_xz_roundtrip() {
    let router = FluxZipRouter::new();
    let dir = tempdir().unwrap();
    let src = dir.path().join("report.txt");
    let content = "Multi-format FluxZip integration check! ".repeat(2000);
    fs::write(&src, content.as_bytes()).unwrap();

    // Always test native TAR.ZST
    let tzst = dir.path().join("out.tar.zst");
    router
        .compress(
            std::slice::from_ref(&src),
            &tzst,
            &CompressionSettings {
                format: ArchiveFormat::TarZst,
                level: 3,
                ..Default::default()
            },
            &CancelToken::new(),
            None,
        )
        .unwrap();
    let out_zst = dir.path().join("out_zst");
    router
        .extract(&tzst, &make_extract_opts(out_zst.clone(), None), &CancelToken::new(), None)
        .unwrap();
    assert_eq!(fs::read_to_string(out_zst.join("report.txt")).unwrap(), content);

    if !router.has_sevenzip() {
        return;
    }

    // .7z with header encryption
    let p7z = dir.path().join("out.7z");
    router
        .compress(
            std::slice::from_ref(&src),
            &p7z,
            &CompressionSettings {
                format: ArchiveFormat::SevenZip,
                level: 5,
                password: Some("HeaderPass123".into()),
                encrypt_headers: true,
                ..Default::default()
            },
            &CancelToken::new(),
            None,
        )
        .unwrap();
    let out_7z = dir.path().join("out_7z");
    router
        .extract(
            &p7z,
            &make_extract_opts(out_7z.clone(), Some("HeaderPass123".into())),
            &CancelToken::new(),
            None,
        )
        .unwrap();
    assert_eq!(fs::read_to_string(out_7z.join("report.txt")).unwrap(), content);

    // .tar.gz
    let tgz = dir.path().join("out.tar.gz");
    router
        .compress(
            std::slice::from_ref(&src),
            &tgz,
            &CompressionSettings {
                format: ArchiveFormat::TarGz,
                level: 5,
                ..Default::default()
            },
            &CancelToken::new(),
            None,
        )
        .unwrap();
    assert!(tgz.exists());
    router.test(&tgz, None, 0, &CancelToken::new(), None).unwrap();

    // .tar.xz
    let txz = dir.path().join("out.tar.xz");
    router
        .compress(
            std::slice::from_ref(&src),
            &txz,
            &CompressionSettings {
                format: ArchiveFormat::TarXz,
                level: 3,
                ..Default::default()
            },
            &CancelToken::new(),
            None,
        )
        .unwrap();
    assert!(txz.exists());
    router.test(&txz, None, 0, &CancelToken::new(), None).unwrap();
}

#[test]
fn cancellation_leaves_no_temp_files() {
    let dir = tempdir().unwrap();
    let src = dir.path().join("cancel_me.bin");
    fs::write(&src, vec![42u8; 2 * 1024 * 1024]).unwrap();

    let zip_path = dir.path().join("cancelled.zip");
    let token = CancelToken::new();
    token.cancel();

    let router = FluxZipRouter::new();
    let res = router.compress(&[src], &zip_path, &CompressionSettings::default(), &token, None);
    assert!(matches!(res, Err(ArchiveError::Cancelled)));
    assert!(!zip_path.exists());

    let leftover: Vec<_> = fs::read_dir(dir.path())
        .unwrap()
        .filter_map(|e| e.ok())
        .filter(|e| e.file_name().to_string_lossy().contains(".tmp"))
        .collect();
    assert!(leftover.is_empty(), "Leftover temp files found: {leftover:?}");
}

#[test]
fn corrupt_archive_and_cli_exit_codes() {
    let dir = tempdir().unwrap();
    let bad_zip = dir.path().join("corrupt.zip");
    fs::write(&bad_zip, b"not a valid zip archive at all!").unwrap();

    let router = FluxZipRouter::new();
    let res = router.test(&bad_zip, None, 0, &CancelToken::new(), None);
    assert!(matches!(res, Err(ArchiveError::CorruptArchive(_))));
    assert_eq!(res.unwrap_err().exit_code(), 4);

    // Check CLI binary exit codes and --json NDJSON format if built
    let cli_bin = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/debug/fluxzip");
    if !cli_bin.exists() {
        return;
    }

    // Corrupt archive -> exit code 4 + JSON error event
    let out = Command::new(&cli_bin)
        .args(["--json", "test"])
        .arg(&bad_zip)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(4));
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("\"event\":\"error\""));
    assert!(stdout.contains("\"code\":\"corrupt_archive\""));

    // Invalid args -> exit code 2
    let out_bad = Command::new(&cli_bin)
        .args(["--json", "compress", "--encrypt", "-o"])
        .arg(dir.path().join("x.zip"))
        .arg(&bad_zip)
        .output()
        .unwrap();
    assert_eq!(out_bad.status.code(), Some(2));

    // Success + --json -> exit code 0 with progress + done events
    let src = dir.path().join("cli_src.txt");
    fs::write(&src, "CLI JSON test! ".repeat(500)).unwrap();
    let good_zip = dir.path().join("cli_good.zip");
    let out_ok = Command::new(&cli_bin)
        .args(["--json", "compress", "-o"])
        .arg(&good_zip)
        .arg(&src)
        .output()
        .unwrap();
    assert_eq!(out_ok.status.code(), Some(0));
    let stdout_ok = String::from_utf8_lossy(&out_ok.stdout);
    assert!(stdout_ok.contains("\"event\":\"done\""));
}

#[test]
fn router_refuses_existing_files_and_leaves_existing_bytes_intact() {
    let scratch = tempdir().unwrap();
    let src = scratch.path().join("original.txt");
    fs::write(&src, b"new data").unwrap();
    let archive = scratch.path().join("archive.zip");
    let router = FluxZipRouter::new();
    let opts = CompressionSettings::default();
    router.compress(&[src.clone()], &archive, &opts, &CancelToken::new(),None).unwrap();
    let original_archive = fs::read(&archive).unwrap();
    fs::write(&src,b"updated data").unwrap();
    assert!(matches!(router.compress(&[src], &archive, &opts, &CancelToken::new(),None),Err(ArchiveError::AlreadyExists(_))));
    assert_eq!(fs::read(&archive).unwrap(),original_archive);
    let dst = scratch.path().join("out");
    fs::create_dir(&dst).unwrap();
    fs::write(dst.join("original.txt"),b"keep").unwrap();
    assert!(matches!(router.extract(&archive,&make_extract_opts(dst.clone(),None),&CancelToken::new(),None),Err(ArchiveError::AlreadyExists(_))));
    assert_eq!(fs::read(dst.join("original.txt")).unwrap(),b"keep");
    assert_eq!(fs::read_dir(dst).unwrap().count(),1);
}

#[cfg(unix)]
#[test]
fn router_never_follows_archive_destination_symlinks_or_input_links() {
    use std::os::unix::fs::symlink;
    let scratch = tempdir().unwrap();
    let folder = scratch.path().join("input");
    fs::create_dir(&folder).unwrap();
    fs::write(folder.join("test.txt"), b"new").unwrap();
    let archive = scratch.path().join("archive.zip");
    let router = FluxZipRouter::new();
    router.compress(&[folder.clone()],&archive,&CompressionSettings::default(),&CancelToken::new(),None).unwrap();
    let dst = scratch.path().join("out");
    let external = scratch.path().join("outside");
    fs::create_dir(&dst).unwrap(); fs::create_dir(&external).unwrap();
    fs::write(external.join("test.txt"),b"keep").unwrap();
    symlink(&external,dst.join("input")).unwrap();
    let mut options = make_extract_opts(dst,None); options.overwrite = OverwritePolicy::Overwrite;
    assert!(router.extract(&archive,&options,&CancelToken::new(),None).is_err());
    assert_eq!(fs::read(external.join("test.txt")).unwrap(),b"keep");
    symlink(external.join("test.txt"),folder.join("link")).unwrap();
    assert!(router.compress(&[folder],&scratch.path().join("bad.zip"),&CompressionSettings::default(),&CancelToken::new(),None).is_err());
    assert!(!scratch.path().join("bad.zip").exists());
}

#[test]
fn corrupt_zip_paths_and_oversized_entries_do_not_publish() {
    let scratch = tempdir().unwrap();
    let src = scratch.path().join("okay.txt");
    fs::write(&src, b"small content").unwrap();
    let archive = scratch.path().join("archive.zip");
    let router = FluxZipRouter::new();
    router.compress(&[src], &archive, &CompressionSettings::default(), &CancelToken::new(),None).unwrap();
    let zip = fs::read(&archive).unwrap();
    let central = zip.windows(4).position(|w| w == [0x50,0x4b,0x01,0x02]).unwrap();
    let mut traversal = zip.clone();
    traversal[central+46..central+54].copy_from_slice(b"../x.txt");
    let bad = scratch.path().join("traversal.zip");
    fs::write(&bad, traversal).unwrap();
    let out = scratch.path().join("out");
    assert!(router.extract(&bad,&make_extract_opts(out.clone(),None),&CancelToken::new(),None).is_err());
    assert!(!scratch.path().join("x.txt").exists());
    let mut oversized = zip.clone();
    oversized[central+24..central+28].copy_from_slice(&0xF0000000u32.to_le_bytes());
    let bad = scratch.path().join("oversized.zip");
    fs::write(&bad, oversized).unwrap();
    assert!(router.extract(&bad,&make_extract_opts(out.clone(),None),&CancelToken::new(),None).is_err());
    let mut undersized=zip;
    undersized[central+24..central+28].copy_from_slice(&1u32.to_le_bytes());
    let bad = scratch.path().join("undersized.zip");
    fs::write(&bad,undersized).unwrap();
    assert!(router.extract(&bad,&make_extract_opts(out.clone(),None),&CancelToken::new(),None).is_err());
    assert_eq!(fs::read_dir(out).unwrap().count(),0);
}

#[test]
fn router_7z_folder_roundtrip_counts_and_merges_empty_directories() {
    let scratch=tempdir().unwrap();
    let input=scratch.path().join("folder");
    fs::create_dir_all(input.join("empty")).unwrap();
    fs::write(input.join("hello à 😊.txt"),b"nordic").unwrap();
    fs::write(input.join("second.txt"),b"again").unwrap();
    let router=FluxZipRouter::new();
    let archive=scratch.path().join("data.7z");
    let summary=router.compress(&[input],&archive,&CompressionSettings {format: ArchiveFormat::SevenZip,..Default::default()},&CancelToken::new(),None).unwrap();
    assert_eq!(summary.files_count,2);
    let listing=router.list(&archive,None).unwrap();
    assert!(listing.entries.iter().any(|e| e.is_dir && e.path.trim_end_matches('/') == "folder/empty"));
    let out=scratch.path().join("out");
    fs::create_dir_all(out.join("folder/empty")).unwrap();
    let summary=router.extract(&archive,&make_extract_opts(out.clone(),None),&CancelToken::new(),None).unwrap();
    assert_eq!(summary.files_count,2);
    assert_eq!(summary.output_bytes,11);
    assert_eq!(fs::read(out.join("folder/hello à 😊.txt")).unwrap(),b"nordic");
}

#[test]
fn tar_zst_unsupported_encryption_and_split_never_publish() {
    let router = FluxZipRouter::new();
    let dir = tempdir().unwrap();
    let source = dir.path().join("synthetic.txt");
    fs::write(&source, b"synthetic confidential fixture").unwrap();
    for (name, password, encrypt_headers, volume_size) in [
        ("password", Some("fixture-password".to_owned()), false, None),
        ("empty-password", Some(String::new()), false, None),
        ("blank-password", Some("  ".to_owned()), false, None),
        ("headers", None, true, None),
        ("split", None, false, Some(100 * 1024 * 1024)),
    ] {
        let destination = dir.path().join(name).join("new.tar.zst");
        let settings = CompressionSettings {
            format: ArchiveFormat::TarZst, password, encrypt_headers, volume_size,
            ..Default::default()
        };
        let result = router.compress(std::slice::from_ref(&source), &destination, &settings, &CancelToken::new(), None);
        assert!(matches!(result, Err(ArchiveError::Unsupported(_))), "{name}: {result:?}");
        assert!(!destination.parent().unwrap().exists(), "{name} created a staging directory");
        assert_eq!(fs::read(&source).unwrap(), b"synthetic confidential fixture");
    }
}

#[test]
fn invalid_explicit_compression_options_preserve_existing_output() {
    let router = FluxZipRouter::new();
    let dir = tempdir().unwrap();
    let source = dir.path().join("source.txt");
    fs::write(&source, b"synthetic source").unwrap();
    let invalid = [
        (ArchiveFormat::Zip, Some(String::new()), false, None),
        (ArchiveFormat::SevenZip, Some("  ".into()), false, None),
        (ArchiveFormat::Zip, Some("fixture-pass".into()), true, None),
        (ArchiveFormat::SevenZip, None, true, None),
        (ArchiveFormat::Tar, Some("fixture-pass".into()), false, None),
        (ArchiveFormat::TarGz, Some("fixture-pass".into()), false, None),
        (ArchiveFormat::TarXz, None, false, Some(100*1024*1024)),
        (ArchiveFormat::TarBz2, None, false, Some(100*1024*1024)),
    ];
    for (i,(format,password,encrypt_headers,volume_size)) in invalid.into_iter().enumerate() {
        let parent=dir.path().join(format!("new-{i}"));
        let target=parent.join(format!("result{}",format.default_extension()));
        let settings=CompressionSettings{format,password,encrypt_headers,volume_size,overwrite:OverwritePolicy::Overwrite,..Default::default()};
        let err=router.compress(std::slice::from_ref(&source), &target, &settings, &CancelToken::new(), None);
        assert!(matches!(err,Err(ArchiveError::Unsupported(_)|ArchiveError::PasswordRequired)), "{i}: {err:?}");
        assert!(!parent.exists());
        fs::create_dir(&parent).unwrap();fs::write(&target,b"previous archive sentinel").unwrap();
        let err=router.compress(std::slice::from_ref(&source), &target, &settings, &CancelToken::new(), None);
        assert!(matches!(err,Err(ArchiveError::Unsupported(_)|ArchiveError::PasswordRequired)), "{i}: {err:?}");
        assert_eq!(fs::read(&target).unwrap(),b"previous archive sentinel");
        assert_eq!(fs::read_dir(&parent).unwrap().count(),1);
        assert_eq!(fs::read(&source).unwrap(),b"synthetic source");
    }
}
