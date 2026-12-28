# v1.0 release verification
Each result records device model, OS build, package SHA-256, exact steps, expected and actual output, date and evidence. Use PASS / FAIL / BLOCKED / NOT RUN. All rows start NOT RUN; the 0.4.1 checks are historical, not evidence for a new build.
| Area | Acceptance | Result |
|---|---|---|
| Android APK | Upgrade with persistent certificate; SAF and optional broad permission; Download alternatives on Android 11+; removable media; >2GB folder; permission revocation; rotation; background job behavior | NOT RUN |
| Windows NSIS | Standard user install/upgrade; SmartScreen and publisher status honestly recorded; light/dark; ZIP64; Unicode/long paths; USB; Explorer associations | NOT RUN |
| macOS DMG | Apple Silicon and Intel; Gatekeeper/signing status; Finder layout, Cmd shortcuts; external volumes; upgrade | NOT RUN |
| Linux .deb | Install/update using native package utility; Wayland and X11; host window controls and light/dark; USB/GVFS; MIME; no external 7z | NOT RUN |
| Linux Flatpak | Install/update, same GUI tests; host volumes permitted, sandbox boundaries, MIME and portal integration | NOT RUN |
| All | Create/copy/cut/paste/move/rename/delete, multi-select, batch rename, tab/split/filter/preview, shortcuts, accessible touch targets | NOT RUN |
| All | Replace/keep/skip/apply all, cancel/restart, permission errors, disk full, concurrent jobs, suspend/resume, no unexpected file loss | NOT RUN |
| All | ZIP64/7z/TAR.ZST round trips, encrypted archives, empty directories, large filenames, Unicode; per-file SHA-256 equality, no extra files | NOT RUN |
| All | Archive VFS metadata-only browsing, single-file open/drag, cache cleanup; corruption, malicious paths, links, bombs and stale archive | NOT RUN |
| All | Offline, no external archive programs, high DPI/text scaling, dark/light screenshots, no clipping or overlap | NOT RUN |

## Reproducible benchmarks
Generate synthetic fixtures locally in a new directory:
```sh
python3 benchmarks/v1/generate.py /path/to/fluxzip-fixtures
```
A is a 5 GiB mixed entropy file. B has 10,000 files of varying sizes, Unicode names and an empty directory. C is a high-entropy (incompressible) synthetic file; supplement it with a freely licensed already-compressed media fixture, recording provenance/hash. The generator writes a per-file SHA-256 manifest and fixture JSON. Never use private user files.

Run at least three measured repetitions per engine/format/level/threads on identical hardware, storage, filesystem, inputs, power and cache conditions. Warmup separately. Use the same input directory boundaries and compare equivalent compression levels; document differences or omit comparison. Measure wall time and process-tree peak memory (Linux RSS/PSS definition, Windows/macOS/Android documented tooling). CLI and GUI results are separate. Verify output hashes, relative paths and empty directories after timing. Record output size and median/range; calculate MB/s = bytes / seconds / 1e6, savings percentage = 100*(1-output/input). Include methodology, tool commit/version, evidence; no simulated or manually entered competitor times. Fill benchmarks/v1/results.csv. On landing page include Android alongside desktop, exact package links, SHA-256, current measurement methodology.

## Release gate
Unit/integration/UI CI passes, all required real hardware checks pass, screenshots approved, zero open data-loss or critical security bugs, install/update/rollback documented, Android signing continuity verified, macOS/Windows signing and Gatekeeper/SmartScreen described accurately. Publish checksummed artifacts and release notes only after appropriate verification.
