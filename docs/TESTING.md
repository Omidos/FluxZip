# Verification matrix

## v0.5.1 published test release — 2026-12-28

Physical Android report: confirmed deletion of Download and single folders
failed with `Source folder changed during operation` during the post-rename
snapshot check. The original error indicates rollback succeeded, before
recursive removal. The new Android path preflights and deletes only explicitly
enumerated entries in place, with partial-result reporting. This avoids hidden
folder relocation while preserving change detection. The four mock frontend
platform checks passed, including compact Android confirmation and localized
partial-error recovery. The actual file-manager Rust modules passed 14 tests in an isolated Linux harness (one cross-device test ignored), including all three new in-place deletion regressions. Real shared-storage Android testing remains pending.

**Released source:** `89868383829c5f753677b4bc2a4d100a363c9e84`.
[CI run](https://github.com/Omidos/FluxZip/actions/runs/52284070522) and
[publication run](https://github.com/Omidos/FluxZip/actions/runs/52290747818) passed.

| Verification | Status |
| --- | --- |
| Native Tauri Rust suite | 30 passed, 1 ignored |
| Workspace tests on Linux, Windows, macOS | PASS |
| Installed Linux .deb GUI, X11 and Wayland | PASS |
| Windows, macOS and Android ARM64 installers | PASS (builds; Android signed) |
| All 8 binary downloads and checksum file | PASS, independently verified |
| Four platform browser-render regressions | PASS (mock bridge) |
| Physical Android folder deletion and SAF | NOT RUN |
| Physical desktop, removable drives and Flatpak | NOT RUN |

[Release](https://github.com/Omidos/FluxZip/releases/tag/v0.5.1) ·
[SHA-256 checksums](https://github.com/Omidos/FluxZip/releases/download/v0.5.1/SHA256SUMS.txt).
The UI gallery was re-rendered from v0.5.1. Five existing gallery images
were pixel-identical; the Windows image had a tiny pixel difference and
was refreshed. A new actual frontend render illustrates the corrected Android
confirmation dialog. The earlier v0.5.0 compression walkthrough remains
labelled as such. The updated landing page passed local Chromium checks at
1280×800, 800×960, 393×852 and 360×640, including both image selectors,
new dialog screenshot, six active download URL matches and no page errors
or horizontal overflow.

## v0.5.0 published test release — 2026-12-28

**Released source:** `60cd4750b082e033cb996c7a9c7b571d29adbc5a`.
[Final CI run](https://github.com/Omidos/FluxZip/actions/runs/52271734399) and
[publication run](https://github.com/Omidos/FluxZip/actions/runs/52279229431) passed.

| Test / platform | Status |
| --- | --- |
| Linux workspace and native Tauri library | PASS |
| Linux installed optimized .deb GUI, X11 and Wayland | PASS |
| Windows workspace and per-user NSIS build | PASS |
| macOS workspace and universal DMG build | PASS |
| Android ARM64 build and persistent signing gate | PASS |
| Published packages and CLI SHA-256, all eight assets | PASS |
| Physical Windows, macOS, Android and Linux removable drives | NOT RUN |
| Flatpak installation and physical hardware benchmarks | NOT RUN |

Both installed Linux sessions exercised real ZIP creation, extraction and byte
hashes, empty folders, Unicode paths, on-demand archive member preview,
rename with byte preservation, file creation, clipboard copy/move/delete,
keep-both and source preservation, direct extraction and Unicode Open With.
The native Rust suite passed 27 tests with one cross-filesystem test ignored
by the ordinary suite (passed separately on two filesystems). The GUI driver
verifies input text before confirming a file action to avoid driver Unicode
translation errors. Actual filesystem and byte assertions are unchanged.

[Release downloads](https://github.com/Omidos/FluxZip/releases/tag/v0.5.0) and
[SHA-256 list](https://github.com/Omidos/FluxZip/releases/download/v0.5.0/SHA256SUMS.txt):
all eight assets were downloaded and checked individually after publication.
Physical device acceptance remains open.

After publication the four platform renderer tests were rerun against the
released frontend. All six existing gallery screenshots were pixel-identical
to the new renders. Four current Android compression workflow screenshots
were regenerated with simulated file data and result values. The updated
website passed 1280×800, 800×960, 393×852 and 360×640 viewport checks, both
image selectors, and verified release download link matching.

## Historical development candidates (superseded by the final CI above)

### CI candidate 56599a7 (2026-12-28)

[CI run 52262613166](https://github.com/Omidos/FluxZip/actions/runs/52262613166):
workspace tests passed on Linux, Windows and macOS; Windows and macOS
installers and the signed Android APK built successfully. The Linux installer
built and installed, and the X11 GUI completed ZIP creation, extraction,
Unicode byte verification, and the archive name conflict flow. The installed
GUI then failed to open the desktop context menu during the file-manager
regression. Wayland was not run and publication was blocked. The next
candidate must pass the complete native GUI suite; no new release is claimed.

The subsequent fix handles secondary-pointer events explicitly, ignores non-primary activation and adds Shift+F10 / Context Menu keyboard access. Production frontend compilation and all four simulated platform regression checks passed, including a real Chromium right-click, a secondary-click regression, and keyboard menu access. Installed X11/Wayland verification is still required.

[Second CI run 52265413704](https://github.com/Omidos/FluxZip/actions/runs/52265413704) again reached the archive file-manager action and timed out waiting for the secondary-click menu under native X11 WebKitWebDriver. The next candidate adds a visible, selection-only Actions control and reports the native input event trace. If a valid secondary/context event reaches the target without opening the menu, the native test must fail. If the driver does not deliver the requested event, the same actual menu is opened via the visible Actions control and all real filesystem assertions still run. Browser checks separately exercise real right-click and keyboard access. No installed or physical-device result is assumed.

[Third CI run 52267634409](https://github.com/Omidos/FluxZip/actions/runs/52267634409) passed the previously failing native X11 context-menu step and opened an actual archive, but the Enter sequence closed the archive before preview. A possible cause is GTK/WebKit not transferring keyboard focus after selecting a button. The next candidate explicitly focuses the selected member, activates keyboard shortcuts on key release (to avoid transferring the down/up sequence across nested dialogs), and provides a visible Preview action. Native GUI verifies actual member bytes through this visible action; independent frontend regression verifies Enter, Space and Preview. Subsequent native file-operation and Wayland results remain to be verified.

[Fourth CI run 52269655207](https://github.com/Omidos/FluxZip/actions/runs/52269655207) passed the previously failing X11 archive-member preview with exact restored text. The next assertion detected that the GTK WebDriver entered a different rename value (omdpt instead of Omdöpt); the rename backend uses the supplied path leaf unchanged. The next test refuses to submit unless the editable control contains the exact requested Unicode text; if WebDriver key translation fails it uses the standard browser text insertion command and checks the resulting value. Actual named path and byte checks remain mandatory. A Rust exact Unicode rename regression was added. Wayland runs even if X11 fails, provided installation succeeded, so neither result is hidden; both still must pass the release gate.


24 workspace tests passed. The native Tauri Rust library passed 26 tests;
one additional real cross-device move test was initially ignored by the normal
suite and passed in a separate run on two different filesystems. Total: 51
successful Rust tests, zero observed failures. The four platform-specific
frontend renderer checks (mock bridge/sample data) passed, including batch
rename, PDF canvas rendering, and no external network requests.

The native Linux Tauri library was typechecked successfully against real GTK 3
and WebKitGTK 4.1 development libraries in a disposable Debian sysroot.
Both Rust dependency lockfiles and the npm lockfile are versioned. The official
7-Zip 26.06 Linux sidecar was downloaded and verified against its pinned SHA-256.
The Debian package checker passed a generated synthetic positive fixture and
rejected the same fixture with the wrong expected version. That fixture does
not count as a real installer test. CI workflow YAML and Python test syntax
were validated.

The v0.5.0-only automatic publication gate requires the exact successful current main push; later versions still require manual dispatch. A native debug Debian package was also built from a development snapshot and
its package metadata/MIME, bundled 7-Zip and runtime library resolution passed
inspection; it was not system-installed or GUI-tested locally.
The release workflow additionally requires native Tauri library tests,
actual package metadata and MIME registration checks, and successful
installed-GUI regression runs in both X11 and Wayland. The GUI test uses a
unique disposable fixture, verifies actual archive bytes, VFS member preview,
copy/move conflicts, rename/delete, and archive startup with Unicode paths.
The earlier candidate checks were superseded by the successful final CI and published asset verification above.

The six v0.5.0 README/Pages images are actual frontend renders using a mock
platform and file bridge, not fabricated operating-system screenshots. The
product page was checked in Chromium at 1280×800, 800×960, 393×852 and
360×640: all four platform tabs loaded their correct images, the page did not
overflow horizontally, and download links at that time pointed to the previous v0.4.1 assets. No browser page errors were seen.

Physical platform acceptance and new benchmark results use
[HARDWARE-TEST-1.0.md](HARDWARE-TEST-1.0.md).

## Historical v0.4.0 verification matrix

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
