# FluxZip v0.4.0

- Desktop paths explicitly resolve to the user's chosen destination, with safe user-folder fallback for filenames.
- Native ZIP, 7z and TAR.ZST engines; desktop build stages a checksum-verified, separately replaceable 7-Zip helper for additional supported formats. Android does not need external archive apps.
- File browser, separate operation steps, platform-specific visual design and measured operation summaries.
- Android optional broad storage access alongside Storage Access Framework. Android 11+ restricts choosing the Download root in SAF; broad access is optional and user-controlled.
- Security: path/symlink checks, staged output, overwrite checks, resource limits and cancellation cleanup.
- Persistent APK signing configuration. Older releases used randomly regenerated keys, so installing the first new-signer APK may require a one-time reinstall. Never remove the old app before backing up private data.

## Verification

Build/test logs and platform tests must be checked before release. An installer being generated does not by itself establish that its GUI works on its target platform. See TESTING.md for the test matrix and known limits.
