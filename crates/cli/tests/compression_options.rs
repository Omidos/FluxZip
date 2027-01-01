use std::{fs,io::Write,path::{Path,PathBuf},process::{Command,Output,Stdio},time::{SystemTime,UNIX_EPOCH}};
struct Fixture(PathBuf);
impl Fixture {
    fn new()->Self {
        let nonce=SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let path=std::env::temp_dir().join(format!("fluxzip-cli-options-{}-{nonce}",std::process::id()));
        fs::create_dir(&path).unwrap();Self(path)
    }
}
impl Drop for Fixture {fn drop(&mut self){let _=fs::remove_dir_all(&self.0);}}
fn compress(source:&Path,target:&Path,flags:&[&str],stdin:&[u8])->Output {
    let mut child=Command::new(env!("CARGO_BIN_EXE_fluxzip"))
        .args(["--json","compress"]).arg(source).arg("-o").arg(target).args(flags)
        .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
    let mut input=child.stdin.take().unwrap();input.write_all(stdin).unwrap();drop(input);
    child.wait_with_output().unwrap()
}
#[test]
fn explicit_empty_and_unsupported_options_never_publish_plaintext() {
    let fixture=Fixture::new();let source=fixture.0.join("source.txt");
    fs::write(&source,b"synthetic source").unwrap();
    let mut cases:Vec<(&str,Vec<&str>,&[u8])>=Vec::new();
    for ext in ["zip","7z","tar.zst","tar.gz"] {
        for stdin in [b"\n".as_slice(),b"".as_slice(),b"  \t\r\n".as_slice()] {
            cases.push((ext,vec!["--encrypt","--password-stdin"],stdin));
            cases.push((ext,vec!["--password-stdin"],stdin));
        }
    }
    for ext in ["tar","tar.zst","tar.gz","tar.xz","tar.bz2"] {
        cases.push((ext,vec!["--encrypt","--password-stdin"],b"fixture-pass\n"));
        cases.push((ext,vec!["--encrypt-headers"],b""));
    }
    for ext in ["tar.zst","tar.gz","tar.xz","tar.bz2"] {
        cases.push((ext,vec!["--volume-size","100m"],b""));
    }
    cases.push(("7z",vec!["--encrypt-headers"],b""));
    cases.push(("zip",vec!["--encrypt-headers","--password-stdin"],b"fixture-pass\n"));
    cases.push(("zip",vec!["--encrypt"],b""));
    for (i,(ext,flags,stdin)) in cases.into_iter().enumerate() {
        let parent=fixture.0.join(format!("case-{i}"));let target=parent.join(format!("out.{ext}"));
        let result=compress(&source,&target,&flags,stdin);
        assert!(!result.status.success(),"{i}: {ext} {flags:?} exited successfully");
        assert!(!parent.exists(),"{i}: destination parent was created");
        fs::create_dir(&parent).unwrap();fs::write(&target,b"existing sentinel").unwrap();
        let overwrite=[flags,vec!["--overwrite"]].concat();
        let result=compress(&source,&target,&overwrite,stdin);
        assert!(!result.status.success(),"{i}: overwrite succeeded");
        assert_eq!(fs::read(&target).unwrap(),b"existing sentinel");
        assert_eq!(fs::read_dir(&parent).unwrap().count(),1);
        assert_eq!(fs::read(&source).unwrap(),b"synthetic source");
    }
}
