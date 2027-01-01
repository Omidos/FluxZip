//! Platform-specific shortcut discovery.
pub(crate) use crate::quick_location_core::{QuickLocation, push_existing};
use std::path::PathBuf;

#[cfg(any(target_os = "linux", target_os = "windows", target_os = "macos"))]
pub(crate) fn desktop(app: &tauri::AppHandle) -> Vec<QuickLocation> {
    use tauri::Manager;
    let paths = app.path();
    let mut result = Vec::new();
    let home = paths.home_dir().ok();
    // Tauri resolves platform-defined user directories (including redirection).
    push_existing(&mut result, "home", home.clone(), None);
    push_existing(&mut result, "downloads", paths.download_dir().ok(), None);
    push_existing(&mut result, "documents", paths.document_dir().ok(), None);
    push_existing(&mut result, "desktop", paths.desktop_dir().ok(), None);
    push_existing(&mut result, "pictures", paths.picture_dir().ok(), None);
    push_existing(&mut result, "music", paths.audio_dir().ok(), None);
    push_existing(&mut result, "videos", paths.video_dir().ok(), None);

    #[cfg(target_os = "windows")]
    {
        use windows_sys::Win32::UI::Shell::{
            FOLDERID_LocalAppData, FOLDERID_LocalAppDataLow, FOLDERID_ProgramData,
            FOLDERID_RoamingAppData, FOLDERID_Startup,
        };
        let env = |name| std::env::var_os(name).map(PathBuf::from);
        push_existing(&mut result, "temp", env("TEMP"), Some("%TEMP%"));
        push_existing(&mut result, "tmp", env("TMP"), Some("%TMP%"));
        // Include the actual platform temp directory even if neither variable exists.
        push_existing(&mut result, "system-temp", Some(std::env::temp_dir()), None);
        push_existing(&mut result, "local", known_folder(&FOLDERID_LocalAppData), None);
        push_existing(&mut result, "local-env", env("LOCALAPPDATA"), Some("%LOCALAPPDATA%"));
        push_existing(&mut result, "local-low", known_folder(&FOLDERID_LocalAppDataLow), None);
        push_existing(&mut result, "roaming", known_folder(&FOLDERID_RoamingAppData), None);
        push_existing(&mut result, "roaming-env", env("APPDATA"), Some("%APPDATA%"));
        // AppData itself is a documented profile-relative parent, not the
        // parent of a possibly redirected Local/Roaming location. Omit if absent.
        push_existing(&mut result, "app-data", home.map(|p| p.join("AppData")), None);
        push_existing(&mut result, "program-data", known_folder(&FOLDERID_ProgramData), None);
        push_existing(&mut result, "program-data-env", env("PROGRAMDATA"), Some("%PROGRAMDATA%"));
        push_existing(&mut result, "startup", known_folder(&FOLDERID_Startup), None);
    }
    #[cfg(target_os = "linux")]
    {
        push_existing(&mut result, "temp", std::env::var_os("TMPDIR").map(PathBuf::from), Some("$TMPDIR"));
        push_existing(&mut result, "system-temp", Some(std::env::temp_dir()), None);
        push_existing(&mut result, "tmp", Some(PathBuf::from("/tmp")), None);
        push_existing(&mut result, "var-tmp", Some(PathBuf::from("/var/tmp")), None);
        // Tauri uses the platform XDG base-directory resolver (with defaults).
        push_existing(&mut result, "config", paths.config_dir().ok(), None);
        push_existing(&mut result, "cache", paths.cache_dir().ok(), None);
        push_existing(&mut result, "data", paths.data_dir().ok(), None);
    }
    #[cfg(target_os = "macos")]
    {
        push_existing(&mut result, "temp", std::env::var_os("TMPDIR").map(PathBuf::from), Some("$TMPDIR"));
        push_existing(&mut result, "system-temp", Some(std::env::temp_dir()), None);
        push_existing(&mut result, "tmp", Some(PathBuf::from("/tmp")), None);
        push_existing(&mut result, "library", home.as_ref().map(|p| p.join("Library")), None);
        push_existing(&mut result, "application-support", paths.data_dir().ok(), None);
        push_existing(&mut result, "cache", paths.cache_dir().ok(), None);
        push_existing(&mut result, "preferences", home.map(|p| p.join("Library").join("Preferences")), None);
    }
    result
}

#[cfg(target_os = "windows")]
fn known_folder(id: &windows_sys::core::GUID) -> Option<PathBuf> {
    use std::{ffi::OsString, os::windows::ffi::OsStringExt, ptr};
    use windows_sys::Win32::{
        System::Com::{CoInitializeEx, CoTaskMemFree, CoUninitialize, COINIT_MULTITHREADED},
        UI::Shell::SHGetKnownFolderPath,
    };
    // Balance COM initialization only when this call acquired a reference;
    // a thread with an already initialized different apartment stays unchanged.
    struct ComRef(bool);
    impl Drop for ComRef {
        fn drop(&mut self) {
            if self.0 { unsafe { CoUninitialize() } }
        }
    }
    let _com = ComRef(unsafe { CoInitializeEx(ptr::null(), COINIT_MULTITHREADED as u32) } >= 0);
    let mut raw = ptr::null_mut();
    // Flags 0, current user, never KF_FLAG_CREATE. The documented API returns
    // a NUL-terminated UTF-16 allocation to be freed even upon failure.
    let hr = unsafe { SHGetKnownFolderPath(id, 0, ptr::null_mut(), &mut raw) };
    if raw.is_null() { return None }
    let path = if hr >= 0 {
        let mut len = 0usize;
        while unsafe { *raw.add(len) } != 0 { len += 1; }
        Some(PathBuf::from(OsString::from_wide(unsafe { std::slice::from_raw_parts(raw, len) })))
    } else { None };
    unsafe { CoTaskMemFree(raw.cast()) };
    path
}
