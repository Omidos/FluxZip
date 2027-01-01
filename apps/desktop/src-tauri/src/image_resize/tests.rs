use super::*;

fn fixture(name: &str) -> &'static [u8] {
    match name {
        "oriented.jpg" => include_bytes!("fixtures/oriented.jpg"),
        "alpha.png" => include_bytes!("fixtures/alpha.png"),
        "alpha.webp" => include_bytes!("fixtures/alpha.webp"),
        "rgb.bmp" => include_bytes!("fixtures/rgb.bmp"),
        "animated.png" => include_bytes!("fixtures/animated.png"),
        "animated.webp" => include_bytes!("fixtures/animated.webp"),
        "animated.gif" => include_bytes!("fixtures/animated.gif"),
        "16bit.png" => include_bytes!("fixtures/16bit.png"),
        "invalid.png" => include_bytes!("fixtures/invalid.png"),
        "truncated.png" => include_bytes!("fixtures/truncated.png"),
        "oversize.png" => include_bytes!("fixtures/oversize.png"),
        _ => panic!("Unknown fixture"),
    }
}
fn put(dir: &Path, name: &str) -> PathBuf {
    let target = dir.join(name);
    fs::write(&target, fixture(name)).unwrap();
    target
}
fn opts(mode: SizeMode) -> ResizeOptions { ResizeOptions { mode, ..ResizeOptions::default() } }

#[test]
fn exact_dimensions_and_caps() {
    let cases = [
        ((4000, 3000), SizeMode::Percent(50), (2000,1500)),
        ((6, 12), SizeMode::Width(3), (3,6)),
        ((6, 12), SizeMode::Height(3), (2,3)),
        ((6, 12), SizeMode::Longest(4), (2,4)),
        ((6, 12), SizeMode::Box { width:5,height:7 }, (4,7)),
        ((1,9), SizeMode::Percent(1), (1,1)),
        ((12,6), SizeMode::Width(1000), (12,6)),
    ];
    for (input, mode, expected) in cases { assert_eq!(target_dimensions(input,opts(mode)).unwrap(), expected); }
    let expand=ResizeOptions{mode:SizeMode::Percent(200),allow_upscale:true,keep_aspect:true};
    assert_eq!(target_dimensions((12,6),expand).unwrap(),(24,12));
    let distort=ResizeOptions{mode:SizeMode::Box{width:3,height:5},allow_upscale:false,keep_aspect:false};
    assert_eq!(target_dimensions((12,6),distort).unwrap(),(3,5));
    let huge=ResizeOptions{mode:SizeMode::Width(u32::MAX),allow_upscale:true,keep_aspect:true};
    assert!(target_dimensions((12,6),huge).is_err());
    assert!(target_dimensions((0,6),opts(SizeMode::Percent(10))).is_err());
    assert!(target_dimensions((5000,5000),opts(SizeMode::Percent(10))).is_err());
    assert!(target_dimensions((4,4),opts(SizeMode::Percent(0))).is_err());
    assert!(target_dimensions((4,4),opts(SizeMode::Box{width:0,height:1})).is_err());
}

#[test]
fn mixed_formats_orientation_alpha_and_originals() {
    let input=tempfile::tempdir().unwrap();
    let output=tempfile::tempdir().unwrap();
    let paths: Vec<_>=["oriented.jpg","alpha.png","alpha.webp","rgb.bmp"].iter().map(|n|put(input.path(),n)).collect();
    let options=opts(SizeMode::Percent(50));
    let cancel=AtomicBool::new(false);
    let p=preview(&paths[0],output.path(),options,&cancel).unwrap();
    assert_eq!(p.original,(6,12));
    assert_eq!(p.target,(3,6));
    assert_eq!(fs::read_dir(output.path()).unwrap().count(),0);
    let mut progress=Vec::new();
    let outcomes=resize_batch(&paths,output.path(),options,&cancel,|done,total,_|progress.push((done,total))).unwrap();
    assert_eq!(progress,vec![(1,4),(2,4),(3,4),(4,4)]);
    for (i,outcome) in outcomes.iter().enumerate() {
        let FileState::Saved(plan)=&outcome.state else { panic!("Unexpected state {:?}",outcome.state) };
        let decoded=image::open(&plan.destination).unwrap();
        assert_eq!((decoded.width(),decoded.height()),plan.target);
        assert_eq!(fs::read(&paths[i]).unwrap(),fixture(paths[i].file_name().unwrap().to_str().unwrap()));
        if i==0 {
            assert_eq!(plan,&p);
            let px=decoded.to_rgb8();
            // Source red was left, blue right. EXIF orientation 6 makes red top.
            assert!(px.get_pixel(1,0).0[0]>px.get_pixel(1,0).0[2]);
            assert!(px.get_pixel(1,5).0[2]>px.get_pixel(1,5).0[0]);
        }
        if matches!(i,1|2) {
            let rgba=decoded.to_rgba8();
            assert!(rgba.get_pixel(0,0).0[3]>200);
            assert!(rgba.get_pixel(3,0).0[3]<55);
            // Transparent red source cannot bleed strongly into opaque green.
            assert!(rgba.get_pixel(0,0).0[1]>rgba.get_pixel(0,0).0[0]);
        }
    }
}

#[test]
fn unsupported_animation_high_depth_and_corrupt_are_not_flattened() {
    let input=tempfile::tempdir().unwrap();
    let output=tempfile::tempdir().unwrap();
    let names=["animated.png","animated.webp","animated.gif","16bit.png","invalid.png"];
    let paths:Vec<_>=names.iter().map(|n|put(input.path(),n)).collect();
    let results=resize_batch(&paths,output.path(),ResizeOptions::default(),&AtomicBool::new(false),|_,_,_|{}).unwrap();
    assert!(results[..4].iter().all(|result|matches!(result.state,FileState::Skipped(ResizeError::Unsupported(_)))));
    assert!(matches!(results[4].state,FileState::Skipped(_)|FileState::Failed(_)));
    assert_eq!(fs::read_dir(output.path()).unwrap().count(),0);
    for (i,path) in paths.iter().enumerate(){assert_eq!(fs::read(path).unwrap(),fixture(names[i]));}
}

#[test]
fn collision_never_overwrites_or_erases_source() {
    let input=tempfile::tempdir().unwrap(); let output=tempfile::tempdir().unwrap();
    let path=put(input.path(),"alpha.png"); let cancel=AtomicBool::new(false);
    let plan=preview(&path,output.path(),ResizeOptions::default(),&cancel).unwrap();
    fs::write(&plan.destination,b"existing user file").unwrap();
    assert!(matches!(resize_one(&path,output.path(),ResizeOptions::default(),&cancel),Err(ResizeError::Conflict(_))));
    assert_eq!(fs::read(&plan.destination).unwrap(),b"existing user file");
    assert_eq!(fs::read(&path).unwrap(),fixture("alpha.png"));
    assert_eq!(fs::read_dir(output.path()).unwrap().count(),1);
}

#[test]
fn same_dir_safe_and_cancellation_does_not_forge_saved_jobs() {
    let dir=tempfile::tempdir().unwrap(); let path=put(dir.path(),"alpha.png");
    let second=put(dir.path(),"alpha.webp");
    let cancel=AtomicBool::new(false);
    let results=resize_batch(&[path.clone(),second.clone()],dir.path(),ResizeOptions::default(),&cancel,|done,_,_|{if done==1{cancel.store(true,Ordering::Release)}}).unwrap();
    assert!(matches!(results[0].state,FileState::Saved(_)));
    assert!(matches!(results[1].state,FileState::Cancelled));
    assert_eq!(fs::read(&path).unwrap(),fixture("alpha.png"));
    assert_eq!(fs::read(&second).unwrap(),fixture("alpha.webp"));
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(),3);
}

#[cfg(unix)]
#[test]
fn rejects_symlink_source_and_destination_collision() {
    use std::os::unix::fs::symlink;
    let dir=tempfile::tempdir().unwrap(); let output=tempfile::tempdir().unwrap();
    let source=put(dir.path(),"alpha.png"); let link=dir.path().join("linked.png"); symlink(&source,&link).unwrap();
    let cancel=AtomicBool::new(false);
    assert!(matches!(resize_one(&link,output.path(),ResizeOptions::default(),&cancel),Err(ResizeError::Invalid(_))));
    let plan=preview(&source,output.path(),ResizeOptions::default(),&cancel).unwrap();
    symlink(dir.path().join("missing"),&plan.destination).unwrap();
    assert!(matches!(resize_one(&source,output.path(),ResizeOptions::default(),&cancel),Err(ResizeError::Conflict(_))));
    assert!(!dir.path().join("missing").exists());
    assert!(fs::symlink_metadata(&plan.destination).unwrap().file_type().is_symlink());
}

#[test]
fn malformed_real_headers_and_resource_bombs_leave_no_output() {
    let input=tempfile::tempdir().unwrap(); let output=tempfile::tempdir().unwrap();
    let names=["truncated.png","oversize.png"];
    for name in names {
        let source=put(input.path(),name);
        assert!(resize_one(&source,output.path(),ResizeOptions::default(),&AtomicBool::new(false)).is_err());
        assert_eq!(fs::read(source).unwrap(),fixture(name));
    }
    assert_eq!(fs::read_dir(output.path()).unwrap().count(),0);
}

#[test]
fn parallel_colliding_names_commit_only_one_copy() {
    use std::sync::{Arc, Barrier};
    let a=tempfile::tempdir().unwrap(); let b=tempfile::tempdir().unwrap(); let out=tempfile::tempdir().unwrap();
    let sources=[put(a.path(),"alpha.png"),put(b.path(),"alpha.png")];
    let sync=Arc::new(Barrier::new(2));
    let mut workers=Vec::new();
    for path in sources.clone() {
        let sync=sync.clone(); let output=out.path().to_path_buf();
        workers.push(std::thread::spawn(move || {
            sync.wait(); resize_one(&path,&output,ResizeOptions::default(),&AtomicBool::new(false))
        }));
    }
    let states:Vec<_>=workers.into_iter().map(|w|w.join().unwrap()).collect();
    assert_eq!(states.iter().filter(|s|s.is_ok()).count(),1);
    assert_eq!(states.iter().filter(|s|matches!(s,Err(ResizeError::Conflict(_)))).count(),1);
    assert_eq!(fs::read_dir(out.path()).unwrap().count(),1);
    for source in sources {assert_eq!(fs::read(&source).unwrap(),fixture("alpha.png"));}
}

#[test]
fn alpha_bmp_uses_png_if_codec_exposes_alpha() {
    let input=tempfile::tempdir().unwrap(); let output=tempfile::tempdir().unwrap();
    let path=input.path().join("alpha-bmp.bmp");
    let pixels=image::RgbaImage::from_pixel(8,4,image::Rgba([4,220,10,64]));
    DynamicImage::ImageRgba8(pixels).save_with_format(&path,ImageFormat::Bmp).unwrap();
    let original=fs::read(&path).unwrap();
    let source=image::open(&path).unwrap();
    assert!(source.has_alpha(),"The fixture must exercise BMP alpha");
    let plan=resize_one(&path,output.path(),ResizeOptions::default(),&AtomicBool::new(false)).unwrap();
    assert_eq!(plan.format,ImageFormat::Png);
    assert_eq!(plan.destination.extension().unwrap(),"png");
    let saved=image::open(&plan.destination).unwrap().to_rgba8();
    assert_eq!(saved.get_pixel(1,1).0[3],64);
    assert_eq!(fs::read(path).unwrap(),original);
}

#[test]
fn extreme_aspect_intermediate_is_rejected_without_allocation() {
    // Input and output individually fit the 16MP cap. Image crate would allocate
    // a 16,000 × 16,000 floating RGBA intermediate (4.096GB) without this guard.
    let options=ResizeOptions{mode:SizeMode::Box{width:1000,height:16000},keep_aspect:false,allow_upscale:true};
    let error=target_dimensions((16000,1000),options).unwrap_err();
    assert!(matches!(error,ResizeError::Invalid("Resize would exceed the working-memory budget")));
    assert_eq!(target_dimensions((4000,3000),opts(SizeMode::Percent(50))).unwrap(),(2000,1500));
}

#[test]
fn adapter_identity_guard_can_abort_at_commit_without_leaving_copy() {
    use std::sync::atomic::AtomicUsize;
    let input=tempfile::tempdir().unwrap();let out=tempfile::tempdir().unwrap();
    let source=put(input.path(),"alpha.png");let checks=AtomicUsize::new(0);
    let result=resize_one_checked(&source,out.path(),ResizeOptions::default(),&AtomicBool::new(false),||{
        if checks.fetch_add(1,Ordering::Relaxed)==2 {Err(ResizeError::Invalid("Identity changed"))}else{Ok(())}
    });
    assert!(matches!(result,Err(ResizeError::Invalid("Identity changed"))));
    assert_eq!(checks.load(Ordering::Relaxed),3);
    assert_eq!(fs::read_dir(out.path()).unwrap().count(),0);
    assert_eq!(fs::read(&source).unwrap(),fixture("alpha.png"));
}
