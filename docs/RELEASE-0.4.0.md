# FluxZip v0.4.0 — preview release

- Desktop paths explicitly resolve to the user's chosen destination, with safe user-folder fallback for filenames.
- Native ZIP, 7z and TAR.ZST engines; desktop build stages a checksum-verified, separately replaceable 7-Zip helper for additional supported formats. Android does not need external archive apps.
- File browser, separate operation steps, platform-specific visual design and measured operation summaries.
- Android optional broad storage access alongside Storage Access Framework. Android 11+ restricts choosing the Download root in SAF; broad access is optional and user-controlled.
- Security: path/symlink checks, staged output, overwrite checks, resource limits and cancellation cleanup.
- Persistent APK signing configuration. Older releases used randomly regenerated keys, so installing the first new-signer APK may require a one-time reinstall. Never remove the old app before backing up private data.

## Verification

## Verified

- 24 Rust workspace tests, plus 2 desktop destination resolver tests, linked to the new archive safety and result logic.
- Actual installed Linux ZIP workflow on X11 **and** Wayland: file and folder selection, Unicode, automatic destination creation, empty directory, identical SHA-256 hashes ([CI evidence](https://github.com/Omidos/FluxZip/actions/runs/52182125450)).
- Built Windows x64, macOS universal and Android ARM64 packages. The Android release signing certificate is pinned to prevent an accidental change.

## Remaining manual testing

This is a pre-release; real Wild OS, Android (including Download and SAF), Windows and macOS device testing is outstanding. It does not claim that every target GUI, performance or upgrade scenario has been verified. See TESTING.md.

**Android:** the earlier development APK and old 0.3.0 versions used a different certificate. Back up app-private data before removing any earlier installation. The permanent release certificate SHA-256 fingerprint is `c4d7d45ec6f979498841896cdb8dd0af49d117eb1f572ecdf48940a9eb01bb6d`. Future signed release builds must match it.
