# FluxZip v0.5.1 — Android folder deletion fix

Test pre-release; the previous v0.5.0 remains available.

## Changes

- Android shared-storage folder deletion no longer moves the entire tree to a
  temporary hidden name before comparing its metadata. The v0.5.0 error
  "Source folder changed during operation" occurred at this verification step.
  MediaProvider/FUSE can change the visible tree or metadata after a rename;
  the exact device-side metadata difference has not been measured.
- After explicit permanent-deletion confirmation, a complete preflight
  validates the original tree before deleting only its enumerated entries,
  deepest first. Paths, original parent identities, links and mounted
  filesystems are checked; new files are not recursively swept up. If an
  operation fails after deletion begins, the app reports how many entries
  were removed and refreshes the folder instead of encouraging blind retry.
- Storage-volume roots and the Android system root remain protected. Personal
  folders, including Download and its subfolders, can be selected.
- Swedish messages for changed files/folders and interrupted deletion.
- Compact, content-height Material 3 confirmation dialog, with an explicit
  destructive button and accessible touch targets.

![Android folder deletion confirmation (actual rendered UI, simulated data)](assets/v051-android-delete.webp)

## Verification and limitations

The four platform frontend rendering checks passed, including Android
confirmation dialog geometry, localized partial failure, and no retry
after a partial operation in the simulated bridge.

14 file-manager Rust tests passed locally (one cross-device test ignored) using the actual modules in an isolated test harness. Three new Rust regressions exercise the Android-style deletion implementation on
disposable directories on a desktop filesystem: nested folders, Unicode,
newly appearing files, modified files and symbolic links. The Linux CI
suite and signed Android build must pass before publication. Real Android
shared-storage verification must use a disposable test folder, not valuable
personal data. No Windows/macOS/Android physical test is claimed.

See [test matrix](TESTING.md), [roadmap](ROADMAP-1.0.md),
[release checklist](RELEASE-CHECKLIST.md) and
[previous release](https://github.com/Omidos/FluxZip/releases/tag/v0.5.0).
