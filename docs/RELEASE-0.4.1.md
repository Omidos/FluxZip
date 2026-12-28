# FluxZip v0.4.1 — workflow and usability preview

- Select files first; review the archive name, format and destination in a single Android screen. Advanced compression parameters remain available.
- Retain the selected files, name, format, level and destination while going back and recovering from an error.
- Detect destination collisions and offer rename, numbered copy (`Download (1).zip`) and explicit replacement on supported storage. No replacement is attempted without an explicit confirmation; storage providers without safe replacement offer alternatives.
- Rename archive files and delete after confirmation, without silently overwriting files or deleting directories.
- Remove manually entered competitor time comparisons. Published historical benchmark data remains a separate reference, never a prediction for current files or a device.
- New magnetic-field app identity, including adaptive launcher icons; native Android system-bar, display-cutout and keyboard insets.

This is a pre-release candidate. Frontend geometry and interactions are tested using real WebView rendering with a mocked Android bridge. Backend tests verify actual archive operations on Linux. Native Android compilation and physical-device system bars, permission flows, storage provider behavior and install/update tests require the built APK and a device. Full release CI, including signed APK and installed Linux GUI, is required before publication.

## Candidate verification

- Production frontend build passed.
- 24 existing workspace Rust tests and six archive-file source-module tests passed. The latter include real ZIP, 7z and TAR.ZST extraction round trips, cancellation, atomic replacement, unique naming, Unicode, symlinks and exact exclusion of an existing output archive from the selected source folder.
- Android workflow preview: 22 states at 360×640, 393×851 and 412×915 logical pixels, 66 real WebView captures, 589 interactive control measurements, 112 row measurements and 126 toolbar measurements; zero geometry audit violations. The bridge and file data are simulated, not physical-device tests.
- Compact file browser tests, permission/resume and compression/extraction IPC preview tests, desktop browser preview at 1280×800, 800×640, 390×844 and 360×640, Android project preparation fixture and system-bar bridge tests passed.
- No manual comparison input remains. Historic benchmark figures remain separate from per-operation results.
- Packaging, actual hardware and native WebView system bars remain to be verified before release.

The normal Android flow requires three action taps for the current entire folder (Skapa arkiv → Välj den här mappen → Komprimera nu). Existing archive names prompt the user rather than starting an error screen. Returning to the file picker or retrying after an error retains the draft. Replacing an archive within the input directory does not include that same old destination archive in the newly staged output; other selected archives remain untouched.

### Review refinement: clear interactive rows
Following user feedback, the Android home action group now has a subtle tonal surface and 1dp dividers. Archive actions, file lists and interactive settings have inset separators and press/focus state layers, without adding clicks or changing functionality. Static About information is not presented as a button. Rebuilt frontend and reran the complete mock Android workflow at all three screen sizes: 69 screenshots (615 controls, 112 rows, 129 toolbars), zero geometry violations; divider presence verified in both themes and action sheets. Physical-device validation is still required.

## Desktop parity and platform-aligned design

- On Linux, macOS and Windows, start by selecting files/folders, then review file selection, format and destination in a single screen; default simple filenames save to the system Downloads directory or Home fallback. Edit the selection, go back or retry without clearing the draft. Advanced options remain available, including split archives outside the selected source.
- In the desktop file manager, a compact places sidebar, path and view/sort toolbar, file-type icons, optional grid and dual panes follow the Cutefish/Finder references; Windows uses Fluent-inspired squared controls and Windows blue. Light/dark are retained. The approved Android layout is unchanged.
- Direct extract, rename and confirmed delete are available from the desktop archive actions; no manual competitor time entry.
- Desktop compression inside a selected folder now safely stages the new unsplit archive externally. ZIP, 7z and TAR.ZST support keep-both and confirmed replacement; exactly the replaced destination is excluded from the new archive, not other archives. Split-volume output must remain outside source folders.
- Production build, 69 Android mock UI captures at three sizes with zero measured violations, and six desktop browser previews including Linux, macOS and Windows style emulation passed. 24 workspace tests plus eight backend source-module tests passed, including genuine ZIP/7z/TAR.ZST round trips and split ZIP outside source. CI is required to validate the actual installer; physical Windows/macOS/Android runtime tests remain unverified. Linux CI installed X11/Wayland regression checks include retained selection, collision and archive rename/delete/direct extraction.
