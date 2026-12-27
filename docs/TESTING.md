# v0.4.0 verification matrix

## Checked locally in the development environment

- Rust workspace tests: 24 passed, including native ZIP, 7z, TAR.ZST roundtrips, Unicode and empty folders, encryption, split ZIP, cancellation/unsafe paths, supplied symlinks, declared archive size and output conflicts. Both with and without the external 7-Zip helper. Release CLI also verified as non-root with read-only destination rejection and byte-identical extraction.
- Desktop destination resolver tests: 2 passed. Desktop Tauri Rust library typechecked on Debian 13 with extracted GTK/WebKit development libraries.
- Browser-preview UI: real Qt WebEngine rendering at 1280×800, 800×640, 390×844, 360×640 passed file browser, step buttons, result, destination, grid and dual-pane. Android-specific UI contract at 360×640 passed with a MOCK bridge only; not native storage verification.
- Android manifest/Kotlin preparation: fixture verified idempotence; Kotlin source and Rust Android bridge still require actual SDK/compiler and Android device testing.
- CLI reference benchmark: `benchmarks/compare_zip_v04.py`, same test files, SHA-256 verification, same ZIP format and each engine's level 6. Results file records a pre-integration development revision (not installed GUI timing).

## CI evidence (2026-12-27)

[CI run 52182125450](https://github.com/Omidos/FluxZip/actions/runs/52182125450) verifies the actual installed Linux app using WebKitGTK WebDriver on both X11 and Wayland. Both flows selected a file and directory, compressed as ZIP, extracted into an automatically created destination, verified Unicode names, empty directories, and identical SHA-256 hashes. The optimized Debian package and portable archive were produced. This is an Ubuntu CI test, not a physical Wild OS device test.

The Windows installer and universal macOS DMG built successfully; the Android ARM64 app built successfully (including bundled Rust library). These builds are not installed-GUI tests. A repeat with persistent Android signing is required before publication.

## Release acceptance (not verified by a successful build alone)

The installed X11/Wayland Linux ZIP regression passed in CI as above. Other formats, physical devices, and additional error/permission flows still remain for GUI validation.

- Linux `.deb` and portable layout: install/extract, run as normal user, test ZIP/7z/TAR.ZST from GUI, verify output bytes, destination selection and failed permission cases; X11 and Wayland.
- Android API 29 and API 30+ physical device / emulator: allow and deny all-files permission, return from settings, choose Download root with permission, choose files/subfolder without permission, direct and content-URI data, large files, cancellation, archive verification, signed APK upgrade from the same certificate.
- Windows x64 and macOS Intel/Apple Silicon: install normal-user package, test GUI file picker and archive operation, delete temporary artifacts, verify identical extracted files; theme and display scaling.
- Security: test malicious paths, directory traversal, archive expansion and no unintended overwrite. Staging and path validation mitigate common cases but do not constitute a formal security audit. For SAF exports provider-specific behavior still needs physical testing.

Do not present unchecked platforms as verified. Release workflow is manual and verifies checksums, signed Android artifact, commit and version; operator confirms GUI checks and disclosed limitations separately.
