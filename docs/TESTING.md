# v0.4.0 verification matrix

## Checked locally in the development environment

- Rust workspace tests: 24 passed, including native ZIP, 7z, TAR.ZST roundtrips, Unicode and empty folders, encryption, split ZIP, cancellation/unsafe paths, supplied symlinks, declared archive size and output conflicts. Both with and without the external 7-Zip helper. Release CLI also verified as non-root with read-only destination rejection and byte-identical extraction.
- Desktop destination resolver tests: 2 passed. Desktop Tauri Rust library typechecked on Debian 13 with extracted GTK/WebKit development libraries.
- Browser-preview UI: real Qt WebEngine rendering at 1280×800, 800×640, 390×844, 360×640 passed file browser, step buttons, result, destination, grid and dual-pane. Android-specific UI contract at 360×640 passed with a MOCK bridge only; not native storage verification.
- Android manifest/Kotlin preparation: fixture verified idempotence; Kotlin source and Rust Android bridge still require actual SDK/compiler and Android device testing.
- CLI reference benchmark: `benchmarks/compare_zip_v04.py`, same test files, SHA-256 verification, same ZIP format and each engine's level 6. Results file records a pre-integration development revision (not installed GUI timing).

## Release acceptance (not verified by a successful build alone)

Local Xvfb and Wayland Weston could not create display sockets in the restricted build environment. Native GUI verification was not achieved here. CI has installed-package X11 and Wayland test steps; results must be checked.

- Linux `.deb` and portable layout: install/extract, run as normal user, test ZIP/7z/TAR.ZST from GUI, verify output bytes, destination selection and failed permission cases; X11 and Wayland.
- Android API 29 and API 30+ physical device / emulator: allow and deny all-files permission, return from settings, choose Download root with permission, choose files/subfolder without permission, direct and content-URI data, large files, cancellation, archive verification, signed APK upgrade from the same certificate.
- Windows x64 and macOS Intel/Apple Silicon: install normal-user package, test GUI file picker and archive operation, delete temporary artifacts, verify identical extracted files; theme and display scaling.
- Security: test malicious paths, directory traversal, archive expansion and no unintended overwrite. Staging and path validation mitigate common cases but do not constitute a formal security audit. For SAF exports provider-specific behavior still needs physical testing.

Do not present unchecked platforms as verified. Release workflow is manual and verifies checksums, signed Android artifact, commit and version; operator confirms GUI checks and disclosed limitations separately.
