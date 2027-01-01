# Clean Web (bounded desktop preview; issue #39)

Clean Web is deliberately a **browser-owned settings guide**, not a browser-data cleaner. It does not profile, scan, calculate, delete, or change browser data. It performs no browser launch or automatic navigation. No browser process, WebDriver/CDP, external request, shell, saved profile path, browser installation path, registry values, or URL appears in the IPC output.

## Implemented

- Tools → Clean Web beside CleanDisk. Explicit **Identify browsers** action invokes a no-argument native command scoped to the main window; only five fixed browser IDs and detection hints are returned. The action does not run when opening the dialog.
- Windows: presence hints from known App Paths registration keys for the current user and local-machine application registrations (not other user hives). No values (including executable paths or commands) are read. Check registry views; registration presence is not proof of installation or availability.
- Linux: metadata-only O_PATH checks of fixed conventional program-file candidates beneath the root using openat2 with no symlink, magic-link, or mount traversal. Conservatively allow only ordinary local root filesystems. No PATH, home, profile, Snap/Flatpak, or directory search; no executable content read or run. Older kernels/packaging variants can be unverified.
- Chrome, Edge, Firefox, Brave: selectable local instructions for their own desktop cache-only cleanup dialog, conditional on user being able to isolate cache and verify the intended local profile/policy. A user must independently open their browser, verify the scope, inspect the browser's own choices, and decide whether to confirm. No automatic clipboard, executable, URI, or cleanup handoff. Safari's standard website-data/history options are not a verified cache-only mechanism; guide explains why it is unsupported rather than directing deletion.
- Clear warning to leave all other data categories (cookies, site data, history including synchronized history, offline data, credentials, sessions, downloaded files, etc.) untouched. No setting changes, policy bypass, synchronized clearing, or automatic exit cleanup. No estimate of bytes or claims of cleanup; FluxFiles deletes zero bytes.

## Not implemented or verified

Individual browser profile discovery, cache-size analysis, cache or data deletion, time/site filtering by FluxFiles itself, account/sync/enterprise-policy inspection, automated system UI launch, native Mac/mobile detection are **not implemented**. Existing browser-only instructions are version-dependent; if a separate cache choice or local profile scope is unclear, stop. User-initiated cache clearing may still affect offline use. The installation result is a limited hint; manual selection is always available without detection. Windows native registry behavior and physical browser/device acceptance must be tested separately using disposable profiles; do not claim those tests from the isolated Linux tests.

## Primary sources (checked 2027-01-01)

- [Google Chrome: browsing data](https://support.google.com/chrome/answer/2392709) distinguishes cache, cookies, account/synced data and settings.
- [Microsoft Edge: browser history/data](https://support.microsoft.com/en-us/edge/view-and-delete-browser-history-in-microsoft-edge) distinguishes device and sync scopes. [Windows application registrations](https://learn.microsoft.com/en-us/windows/win32/shell/app-registration) documents App Paths; [RegOpenKeyExW](https://learn.microsoft.com/en-us/windows/win32/api/winreg/nf-winreg-regopenkeyexw) documents opening existing keys.
- [Mozilla: Firefox cache](https://support.mozilla.org/en-US/kb/how-clear-firefox-cache) documents choosing only temporary cached files/pages.
- [Brave: browser data](https://support.brave.app/hc/en-us/articles/4413256282765-How-do-I-delete-my-data-in-Brave) documents its own cleanup UI. [Brave cookies/site data](https://support.brave.app/hc/en-us/articles/360048833872-How-Do-I-Clear-Cookies-And-Site-Data-In-Brave) distinguishes cached files from cookies and exit cleanup.
- [Apple: Safari website data](https://support.apple.com/guide/safari/manage-cookies-sfri11471/mac) warns deletion can sign users out and affect other apps. [Safari history](https://support.apple.com/en-gb/guide/safari/sfri47acf5d6/27.0/mac/27) warns iCloud history can be removed from other devices.

No proprietary assets or implementation code copied. Uses existing pinned serde/rustix/windows-sys; the Windows Registry API feature is enabled on the existing windows-sys version, and no new lock package/version is required.
