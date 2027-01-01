use std::path::Path;
use std::process::Command;

fn image_path(raw: &str) -> Result<String, String> {
    let path=Path::new(raw);
    let iso=|p:&Path| p.extension().and_then(|s|s.to_str()).is_some_and(|s|s.eq_ignore_ascii_case("iso"));
    if !path.is_absolute() || !iso(path) || !path.symlink_metadata().map_err(|e|e.to_string())?.is_file() {
        return Err("Select a regular local ISO file".into());
    }
    #[cfg(windows)]
    if raw.starts_with("\\\\") || raw.starts_with("//") || raw.get(2..).is_some_and(|s|s.contains(':')) {
        return Err("Select a local ISO file on a drive".into());
    }
    let resolved=path.canonicalize().map_err(|e|e.to_string())?;
    if !iso(&resolved) || !resolved.is_file() {return Err("Invalid ISO path".into());}
    #[cfg(windows)]
    return Ok(raw.to_owned());
    #[cfg(not(windows))]
    resolved.into_os_string().into_string().map_err(|_|"Invalid ISO filename".into())
}

fn qemu_arguments(path:&str)->Vec<String>{
    // Use a file node and explicit raw format. Never interpret the name as QEMU options.
    let drive=serde_json::json!({"driver":"raw","node-name":"disc","read-only":true,
        "file":{"driver":"file","filename":path,"read-only":true}});
    vec!["-no-user-config","-accel","tcg","-m","2048","-smp","2","-nic","none",
        "-monitor","none","-serial","none","-boot","order=d","-blockdev"]
        .into_iter().map(str::to_owned).chain([drive.to_string(),"-device".into(),"ide-cd,drive=disc".into()]).collect()
}

fn run(raw:String, action:String)->Result<(),String>{
    let image=image_path(&raw)?;
    if action=="boot" {
        #[cfg(windows)]
        let binaries=[r"C:\Program Files\qemu\qemu-system-x86_64.exe"];
        #[cfg(not(windows))]
        let binaries=["/usr/bin/qemu-system-x86_64","/usr/local/bin/qemu-system-x86_64","/opt/homebrew/bin/qemu-system-x86_64"];
        let binary=binaries.iter().find(|p|Path::new(p).is_file()).ok_or("QEMU x86_64 is unavailable in the supported locations.")?;
        let mut child=Command::new(binary).args(qemu_arguments(&image)).spawn().map_err(|e|e.to_string())?;
        let status=child.wait().map_err(|e|e.to_string())?;
        return if status.success(){Ok(())}else{Err(format!("QEMU exited with {status}"))};
    }
    if action!="mount" {return Err("Unsupported ISO action".into());}
    #[cfg(windows)]
    let mut command={
        use std::os::windows::process::CommandExt;
        let mut cmd=Command::new(r"C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe");
        cmd.creation_flags(0x08000000).env("FLUXZIP_ISO_PATH",&image)
            .args(["-NoProfile","-NonInteractive","-Command",
                "Mount-DiskImage -ImagePath $env:FLUXZIP_ISO_PATH -StorageType ISO -Access ReadOnly -ErrorAction Stop | Out-Null"]);
        cmd
    };
    #[cfg(target_os="macos")]
    let mut command={
        let mut cmd=Command::new("/usr/bin/hdiutil");
        cmd.args(["attach","-readonly","-noautoopen"]).arg(&image);
        cmd
    };
    #[cfg(any(windows,target_os="macos"))]
    {
        let output=command.output().map_err(|e|e.to_string())?;
        if output.status.success(){Ok(())}else{Err(String::from_utf8_lossy(&output.stderr).chars().take(500).collect())}
    }
    #[cfg(not(any(windows,target_os="macos")))]
    Err("Mounting is unavailable on this platform".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn raw_readonly_cd_without_network() {
        let path="/tmp/ISO,ä=1.iso";
        let args=qemu_arguments(path);
        assert!(args.windows(2).any(|s|s==["-nic","none"]));
        let index=args.iter().position(|v|v=="-blockdev").unwrap();
        let data:serde_json::Value=serde_json::from_str(&args[index+1]).unwrap();
        assert_eq!(data["file"]["filename"],path);
        assert_eq!(data["driver"],"raw");
        assert_eq!(data["read-only"],true);
        assert!(image_path("relative.iso").is_err());
    }
}

pub async fn handle(path:String,action:String,reservation:Option<crate::jobs_dispatch::LegacyReservation>)->Result<(),String>{
    tauri::async_runtime::spawn_blocking(move||{
        let _reservation=reservation;
        run(path,action)
    }).await.map_err(|e|e.to_string())?
}
