use serde::{Deserialize, Serialize};
#[cfg(any(target_os = "linux", target_os = "windows"))]
use std::path::Path;
use std::process::{Command, Stdio};

/// Runtime-detected CPU SIMD, crypto, and GPU capabilities.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HardwareInfo {
    pub cpu_cores: usize,
    pub arch: String,
    pub simd_features: Vec<String>,
    pub gpu_name: Option<String>,
    pub cuda_available: bool,
    pub nvcomp_available: bool,
    pub acceleration_summary: String,
}

/// Detect available CPU instruction extensions and optional GPU acceleration libraries.
pub fn detect_hardware() -> HardwareInfo {
    let cpu_cores = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(1);
    let arch = std::env::consts::ARCH.to_string();
    let simd_features = detect_simd_features();
    let gpu_name = detect_gpu_name();
    let cuda_available = detect_cuda();
    let nvcomp_available = detect_nvcomp();

    let mut summary_parts = simd_features.clone();
    if nvcomp_available {
        summary_parts.push("nvCOMP GPU".to_string());
    } else if cuda_available {
        summary_parts.push("CUDA ready".to_string());
    }
    let acceleration_summary = if summary_parts.is_empty() {
        format!("{arch} baseline")
    } else {
        summary_parts.join(" · ")
    };

    HardwareInfo {
        cpu_cores,
        arch,
        simd_features,
        gpu_name,
        cuda_available,
        nvcomp_available,
        acceleration_summary,
    }
}

fn detect_simd_features() -> Vec<String> {
    #[allow(unused_mut)]
    let mut features = Vec::new();

    #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
    {
        if std::arch::is_x86_feature_detected!("avx512f") {
            features.push("AVX-512F".to_string());
        }
        if std::arch::is_x86_feature_detected!("avx2") {
            features.push("AVX2".to_string());
        }
        if std::arch::is_x86_feature_detected!("bmi2") {
            features.push("BMI2".to_string());
        }
        if std::arch::is_x86_feature_detected!("sse4.2") {
            features.push("SSE4.2".to_string());
        }
        if std::arch::is_x86_feature_detected!("pclmulqdq") {
            features.push("PCLMULQDQ".to_string());
        }
        if std::arch::is_x86_feature_detected!("aes") {
            features.push("AES-NI".to_string());
        }
        if std::arch::is_x86_feature_detected!("sha") {
            features.push("SHA-NI".to_string());
        }
    }

    #[cfg(target_arch = "aarch64")]
    {
        if std::arch::is_aarch64_feature_detected!("neon") {
            features.push("NEON".to_string());
        }
        if std::arch::is_aarch64_feature_detected!("aes") {
            features.push("AES".to_string());
        }
        if std::arch::is_aarch64_feature_detected!("crc") {
            features.push("CRC".to_string());
        }
        if std::arch::is_aarch64_feature_detected!("sha2") {
            features.push("SHA2".to_string());
        }
    }

    features
}

fn quiet_command(program: &str) -> Command {
    #[cfg_attr(not(windows), allow(unused_mut))]
    let mut cmd = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

fn detect_gpu_name() -> Option<String> {
    // Prefer NVIDIA name via nvidia-smi if available
    if let Ok(out) = quiet_command("nvidia-smi")
        .args(["--query-gpu=name", "--format=csv,noheader"])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        && out.status.success()
    {
        let line = String::from_utf8_lossy(&out.stdout)
            .lines()
            .next()
            .map(str::trim)
            .unwrap_or("")
            .to_string();
        if !line.is_empty() {
            return Some(line);
        }
    }

    #[cfg(target_os = "linux")]
    {
        if let Ok(entries) = std::fs::read_dir("/sys/class/drm") {
            for entry in entries.flatten() {
                let name = entry.file_name();
                let name_str = name.to_string_lossy();
                if !name_str.starts_with("card") || name_str.contains('-') {
                    continue;
                }
                let uevent_path = entry.path().join("device/uevent");
                if let Ok(content) = std::fs::read_to_string(uevent_path) {
                    for line in content.lines() {
                        if let Some(driver) = line.strip_prefix("DRIVER=") {
                            let driver = driver.trim();
                            if !driver.is_empty() && driver != "simple-framebuffer" {
                                return Some(format!("DRM ({driver})"));
                            }
                        }
                    }
                }
            }
        }
    }

    #[cfg(target_os = "windows")]
    {
        if let Ok(out) = quiet_command("powershell")
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-Command",
                "(Get-CimInstance Win32_VideoController | Select-Object -First 1 -ExpandProperty Name)",
            ])
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()
            && out.status.success()
        {
            let name = String::from_utf8_lossy(&out.stdout)
                .lines()
                .next()
                .map(str::trim)
                .unwrap_or("")
                .to_string();
            if !name.is_empty() {
                return Some(name);
            }
        }
    }

    None
}

fn detect_cuda() -> bool {
    #[cfg(target_os = "linux")]
    {
        for path in [
            "/usr/lib/x86_64-linux-gnu/libcuda.so.1",
            "/usr/lib64/libcuda.so.1",
            "/usr/local/cuda/lib64/libcudart.so",
        ] {
            if Path::new(path).exists() {
                return true;
            }
        }
    }

    #[cfg(target_os = "windows")]
    {
        if Path::new(r"C:\Windows\System32\nvcuda.dll").exists() {
            return true;
        }
    }

    quiet_command("nvidia-smi")
        .arg("-L")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

fn detect_nvcomp() -> bool {
    // Check beside the running executable first (optional user-supplied plugin)
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        for name in ["libnvcomp.so", "libnvcomp.so.4", "libnvcomp.so.3", "nvcomp.dll", "nvcomp64_4.dll", "nvcomp64_3.dll"] {
            if dir.join(name).exists() {
                return true;
            }
        }
    }

    #[cfg(target_os = "linux")]
    {
        for path in [
            "/usr/lib/x86_64-linux-gnu/libnvcomp.so",
            "/usr/lib/x86_64-linux-gnu/libnvcomp.so.4",
            "/usr/local/cuda/lib64/libnvcomp.so",
            "/usr/local/lib/libnvcomp.so",
        ] {
            if Path::new(path).exists() {
                return true;
            }
        }
    }

    #[cfg(target_os = "windows")]
    {
        if let Ok(cuda_path) = std::env::var("CUDA_PATH") {
            let bin = Path::new(&cuda_path).join("bin");
            for name in ["nvcomp.dll", "nvcomp64_4.dll", "nvcomp64_3.dll"] {
                if bin.join(name).exists() {
                    return true;
                }
            }
        }
    }

    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_cpu_and_arch() {
        let info = detect_hardware();
        assert!(info.cpu_cores >= 1);
        assert!(!info.arch.is_empty());
        assert!(!info.acceleration_summary.is_empty());
    }
}
