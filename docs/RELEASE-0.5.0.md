# FluxZip v0.5.0 — file manager test pre-release

This version is a test preview on the path to v1.0. It is not a completed
v1.0 or a claim that every optional feature has been implemented. Published
release artifacts must come from the matching GitHub Actions run. The previous v0.4.1 release remains available.

## What’s new

- A single application for browsing files, compressing and opening archives.
- Platform-aligned desktop file-manager layouts, while retaining Android's
  existing Material 3 interactions.
- File-management operations (create, copy, move, rename, delete), explicit
  destination conflicts and preserving existing data unless replacement is
  confirmed.
- Offline archive browsing and file previews, tabs and optional split view.
- A Debian Open With entry for ZIP, 7z and TAR.ZST; the installer includes
  the archive companion engine. The Flatpak manifest is a separate prototype,
  not an included or verified Flatpak release.
- Version-locked Rust and npm dependencies, reproducible artifact checksum
  publication, and the same persistent Android signing certificate.

## Published and verified on 28 December 2026

- [GitHub pre-release v0.5.0](https://github.com/Omidos/FluxZip/releases/tag/v0.5.0), immutable source commit `60cd4750b082e033cb996c7a9c7b571d29adbc5a`.
- [CI run 52271734399](https://github.com/Omidos/FluxZip/actions/runs/52271734399): all seven required jobs passed, including Linux/Windows/macOS workspace tests, installed Linux X11 and Wayland GUI, and four platform builds. The initially canceled macOS test succeeded on rerun.
- Installed Linux verified real ZIP roundtrip, Unicode paths, archive member preview, copy/move/rename/delete, conflict keep-both, source preservation and Unicode Open With startup.
- [Publication run 52279229431](https://github.com/Omidos/FluxZip/actions/runs/52279229431) passed. All eight public binary/package assets downloaded and matched both GitHub asset digests and the published SHA-256 list.
- Signed [Android ARM64 APK](https://github.com/Omidos/FluxZip/releases/download/v0.5.0/fluxzip-0.5.0-android-arm64.apk) · [SHA-256 checksums](https://github.com/Omidos/FluxZip/releases/download/v0.5.0/SHA256SUMS.txt) · [Full verification matrix](TESTING.md).

## Verified locally on the development candidate

- 24 workspace Rust tests passed; the actual native Tauri library test run
  passed 26 tests, with one cross-device test initially ignored because it
  needs two separate filesystems. That test passed in a separate run on two
  filesystems: 51 total automated Rust tests passed across the suites.
- The production frontend built successfully. Four platform-specific frontend
  rendering/interaction checks passed with a mock platform/data bridge,
  including batch rename, local PDF canvas and no external network requests.
  The six development screenshots are derived from those actual renders.
- A real Linux **debug** Tauri .deb was built from a saved development snapshot.
  Its package name, version, architecture, GTK/WebKit dependencies, executable,
  7-Zip companion and license notices, and Desktop/MIME entry passed inspection.
  The extracted executable had no unresolved libraries using the local Debian
  sysroot; the bundled 7-Zip reported the expected 26.06. It was not installed
  as a native system package or GUI-tested. This is build feasibility evidence,
  not the final optimized release package or an installed runtime test.
- Pages passed responsive rendering at 1280×800, 800×960, 393×852 and 360×640;
  all four screenshot tabs worked and no overflow or page errors occurred.
- Automatic release-gate logic passed six mocked regression cases, including
  refusal of stale CI, missing GUI check and tag-query errors; later versions and
  existing tags skip automatic publication. No release was published locally.

## Known limitations in this preview

- Android scoped Storage Access Framework supports regular-file copy/move only;
  provider targets cannot be replaced. SAF directory moves and batch rename
  are not supported. Broad-access and provider behavior require device tests.
- Tabs and split panes are desktop UI features. Archive VFS is a read-only
  modal browser with bounded, on-demand member previews, not general writable
  mounted filesystem integration. Archive drag-out is not implemented.
- Current operations run off the UI thread with progress, conflict handling and
  cancellation; full multi-job concurrency/queue management is not implemented.
- Flatpak prototype is not installed/tested, and physical-device acceptance
  for all operating systems remains pending. Benchmarks for this candidate
  have not been fabricated or inferred from older versions.

## Publication verification

The one-time automatic v0.5.0 pre-release is gated by a successful CI push on main; later releases require manual review and dispatch. No existing release tag is overwritten. The release workflow verifies the exact source SHA, a successful main-branch
CI run, the installed Linux GUI test steps on X11 and Wayland, expected
installers for all four platforms, and all artifact SHA-256 hashes. The native
GUI regression test opens the installed application, exercises actual archives
and file operations in disposable fixtures, and compares original and extracted
bytes. It also checks startup with a Unicode ZIP filename through Open With.
The workflow rejects absent, unsigned or unexpectedly signed Android APKs.

A successful hosted CI run is **not** actual physical-device verification.
Android storage providers/large folders and install updates, macOS Gatekeeper,
Windows SmartScreen and physical GUI, Linux removable drives, and Wild OS
Flatpak execution remain specific hardware acceptance tasks. Do not treat
mock browser previews or historical benchmark values as results of this build.
See [hardware test plan](HARDWARE-TEST-1.0.md), [packaging](LINUX-PACKAGING.md),
[signing](SIGNING.md), and [roadmap](ROADMAP-1.0.md).

Published download assets:

- Windows: per-user NSIS installer (x64).
- macOS: universal DMG (ad-hoc signing; verify checksum and read signing guidance).
- Linux: Debian package and portable archive (x64; GTK/WebKitGTK runtime required).
- Android: signed ARM64 APK (same persistent signer as v0.4.1).
- Standalone CLI binaries for desktop systems, plus `SHA256SUMS.txt`.
