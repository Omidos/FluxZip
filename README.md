<div align="center">

# FluxZip

**[Product website](https://omidos.github.io/FluxZip/)** · **[Download v0.5.1 test release](https://github.com/Omidos/FluxZip/releases/tag/v0.5.1)** · **[Report an issue](https://github.com/Omidos/FluxZip/issues)**

**Blixtsnabb parallell ZIP/Zip64, flertrådad Zstandard och 7-Zip i en modern Rust + Tauri 2-app.**

Fast parallel ZIP/Zip64, native multi-threaded Zstandard, and 7-Zip format support — with SIMD `libdeflate`, 3-stage pipelined I/O, light/dark themes, Swedish & English UI, and **per-user Windows installation** (no admin rights required).

[![CI & Build](https://github.com/Omidos/FluxZip/actions/workflows/ci.yml/badge.svg)](https://github.com/Omidos/FluxZip/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue)](LICENSE)
![Version](https://img.shields.io/badge/version-0.5.1--preview-0062a1)
![Platforms](https://img.shields.io/badge/platform-Windows%20%7C%20macOS%20%7C%20Linux%20%7C%20Android-informational)

</div>

## v0.5.1 — Android folder deletion fix (test pre-release)

- Confirmed Android shared-storage folder deletion now validates and removes enumerated entries in place, avoiding the hidden-folder relocation that triggered a false change-detection error. New entries are not swept up; storage and system roots remain protected.
- Compact Material 3 delete confirmation, Swedish change/error messages and partial deletion reporting.
- All seven CI jobs passed, including native installed Linux X11 and Wayland GUI tests, signed Android APK and all four platform builds. All eight published binaries match their SHA-256 checksums. Physical Android validation remains pending; test a disposable folder before valuable files.

[Release notes](docs/RELEASE-0.5.1.md) · [All packages](https://github.com/Omidos/FluxZip/releases/tag/v0.5.1) · [Previous v0.5.0](https://github.com/Omidos/FluxZip/releases/tag/v0.5.0).

## v0.5.0 — file & archive manager test release

- Published on 28 December 2026: familiar, platform-specific file manager, everyday file operations, desktop tabs and optional split view, keyboard shortcuts and batch rename.
- Browse ZIP/ZIP64, 7z and TAR.ZST archives without extracting everything; preview supported individual members and local images, text and PDFs.
- File operations include explicit destination conflicts, progress and cancellation; Android provider limitations remain.
- All four platform installers built successfully. Workspace tests passed on Linux, Windows and macOS; the installed Linux GUI passed both X11 and Wayland, including ZIP roundtrips, Unicode paths, archive member preview and file operations. All published asset SHA-256 hashes were independently verified.
- This is a **test pre-release**, not v1.0. Physical Android, Windows and macOS installation and use, removable drives and Flatpak still need hardware acceptance.

[Release notes](docs/RELEASE-0.5.0.md) · [Verification](docs/TESTING.md) · [Roadmap](docs/ROADMAP-1.0.md) · [Linux packaging](docs/LINUX-PACKAGING.md) · [Hardware acceptance and benchmarks](docs/HARDWARE-TEST-1.0.md) · [Previous v0.4.1 release](https://github.com/Omidos/FluxZip/releases/tag/v0.4.1).

## v0.4.1 (published preview release)

- Windows, macOS, Linux and Android: select files first, then one compact review screen for archive name, ZIP/7z/TAR.ZST and destination. Advanced parameters remain available. Revisiting selection and recovering from errors preserves the draft.
- Desktop file manager: compact places sidebar, search, list/grid and optional dual panes, with platform-aligned Cutefish/Finder or Fluent-inspired styles.
- Existing archives: explicit Rename, Keep both (numbered filename) or Confirm replacement when the storage provider safely supports it. Archive file manager can rename or delete only after confirmation.
- Manual competitor timing entry removed; the separately measured v0.4.0 reference data remains in the About/Settings area, not as a claim about the current archive.
- New magnetic-field identity and adaptive launcher icons. Android native system-bar and keyboard insets are handled from the OS, not fixed pixel guesses.

- CI successfully built all four platforms; Linux installed GUI tested on X11 and Wayland. Physical-device testing of Windows, macOS and Android remains in progress. See [v0.4.1 release notes](https://github.com/Omidos/FluxZip/releases/tag/v0.4.1).

## v0.4.0 (development and verification)

- Desktop archive destinations use the chosen absolute location; filenames without a directory default to the user's Downloads or home folder, not the current working directory.
- Optional Android all-files access is explained before opening Android Settings; the system picker remains available without it. Android 11+ restricts selecting the Download root in SAF.
- ZIP/Zip64, 7z and TAR.ZST work with native Rust engines. Desktop builds can additionally package official 7-Zip 26.06 as separate, checksum-verified resources, so the end user need not install it. See [notices](THIRD-PARTY-NOTICES.txt).
- Verification status is recorded in [TESTING.md](docs/TESTING.md); builds are not automatically published as releases. [Android signing setup](docs/SIGNING.md#android--one-persistent-signing-key) must be configured before a signed release.
- [Reproducible CLI reference comparison](benchmarks/REFERENCE-0.4.0-cli.json), with source and SHA-256 verification. Reference timings are not device performance predictions.

## Current interface

Real screenshots of the current application frontend, rendered with sample file data and a simulated platform bridge. These are **not** screenshots from the installed operating system packages. See the product website for a sample compression workflow.

<table>
<tr><th>Linux</th><th>macOS</th></tr>
<tr><td><img src="docs/assets/v05-desktop-linux.webp" alt="Linux development file manager" width="480"></td><td><img src="docs/assets/v05-desktop-macos.webp" alt="macOS development file manager" width="480"></td></tr>
<tr><th>Windows</th><th>Android</th></tr>
<tr><td><img src="docs/assets/v051-desktop-windows.webp" alt="Windows development file manager" width="480"></td><td align="center"><img src="docs/assets/v05-android-files.webp" alt="Android development file manager" width="180"></td></tr>
<tr><th>Archive as folder</th><th>PDF Quick Look</th></tr>
<tr><td><img src="docs/assets/v05-archive-preview.webp" alt="Archive as folder development preview" width="480"></td><td><img src="docs/assets/v05-pdf-preview.webp" alt="PDF Quick Look development preview" width="480"></td></tr>
</table>

<p align="center"><img src="docs/assets/v051-android-delete.webp" alt="Compact Android permanent deletion confirmation with simulated test folder" width="180"><br>v0.5.1 Android folder deletion confirmation (rendered sample).</p>

## Historical benchmarks vs. Common Archivers (`v0.2.0`)

These earlier measurements are **not** predictions for the current candidate or another device. New v1.0 benchmarks use the [hardware test and reproducibility template](docs/HARDWARE-TEST-1.0.md); unmeasured result rows stay blank.

Measured head-to-head on **2026-12-27** on the same 4-core VM (`Intel Xeon @ 2.30 GHz`, `AVX2 · BMI2 · SSE4.2 · PCLMULQDQ · AES-NI`). Every extracted file was verified with **SHA-256**. Full details in [`benchmarks/RESULTS.md`](benchmarks/RESULTS.md).

### 1. Single Structured Database File (392 MiB)

| Tool / Format | Compress | Speed | Extract | Speed | Ratio |
|---|---:|---:|---:|---:|---:|
| **FluxZip `.tar.zst` (L3, mt)** | **0.26 s** | **1,522 MB/s** | **0.51 s** | **772 MB/s** | **0.8%** |
| `zstd -T0` (L3) | 0.26 s | 1,510 MB/s | 1.34 s | 292 MB/s | 0.8% |
| **FluxZip `.zip` (L6, parallel)** | **2.31 s** | **170 MB/s** | **2.49 s** | **157 MB/s** | **14.6%** |
| `pigz -6` (parallel gzip) | 2.65 s | 148 MB/s | 4.93 s | 80 MB/s | 17.8% |
| Zipflare v0.3.1 `.zip` (L6) | 2.78 s | 141 MB/s | 2.69 s | 146 MB/s | 18.0% |
| Info-ZIP `zip -6` | 10.56 s | 37 MB/s | 6.12 s | 64 MB/s | 17.8% |
| 7-Zip `.zip` (L5) | 45.76 s | 9 MB/s | 5.54 s | 71 MB/s | 13.8% |

> FluxZip `test` (no disk writes): **1,459 MB/s (0.27 s)**.

### 2. Single Mixed-Entropy File (512 MiB, ~55% compressible)

| Tool / Format | Compress | Speed | Extract | Speed | Ratio |
|---|---:|---:|---:|---:|---:|
| **FluxZip `.tar.zst` (L3, mt)** | **2.46 s** | **208 MB/s** | **1.27 s** | **403 MB/s** | **54.7%** |
| `zstd -T0` (L3) | 2.73 s | 188 MB/s | 4.84 s | 106 MB/s | 54.7% |
| Zipflare v0.3.1 `.zip` (L6) | 3.03 s | 169 MB/s | 4.52 s | 113 MB/s | 55.0% |
| **FluxZip `.zip` (L6, parallel)** | **3.12 s** | **164 MB/s** | **1.77 s** | **290 MB/s** | **54.9%** |
| `pigz -6` (parallel gzip) | 4.65 s | 110 MB/s | 6.51 s | 79 MB/s | 54.8% |
| Info-ZIP `zip -6` | 15.29 s | 33 MB/s | 8.37 s | 61 MB/s | 54.9% |
| 7-Zip `.zip` (L5) | 29.08 s | 18 MB/s | 6.62 s | 77 MB/s | 54.9% |

### 3. 2,000 Small Mixed Files (22.9 MiB)

| Tool / Format | Compress | Speed | Extract | Speed | Ratio |
|---|---:|---:|---:|---:|---:|
| **FluxZip `.tar.zst` (L3, mt)** | **0.10 s** | **222 MB/s** | **0.15 s** | **148 MB/s** | **0.2%** |
| **FluxZip `.zip` (L6, parallel)** | **0.13 s** | **172 MB/s** | **0.20 s** | **115 MB/s** | **2.0%** |
| Info-ZIP `zip -6 -r` | 0.27 s | 84 MB/s | 0.26 s | 88 MB/s | 2.4% |
| Zipflare v0.3.1 `.zip` (L6) | 0.32 s | 72 MB/s | 0.37 s | 62 MB/s | 2.5% |
| 7-Zip `.zip` (L5) | 0.70 s | 33 MB/s | 0.24 s | 96 MB/s | 2.2% |

## Why FluxZip Is So Fast

- **SIMD `libdeflate` for parallel ZIP blocks:** a pure-Rust RFC 1951 `BFINAL`-stripper and byte-aligned sync-flusher (`crates/zip-engine/src/deflate_sync.rs`, 64-bit bit-refills + 11-bit L1 Huffman lookup table) lets FluxZip compress independent 2 MiB blocks with `libdeflate` inside a **100% standard ZIP** stream verified by **Zipflare v0.3.1**, **7-Zip**, and **`unzip`**.
- **Parallel SIMD decompression:** appends the 2-byte RFC 1951 final marker in memory to decode sync-flushed blocks with `libdeflater` at up to **1.46 GB/s** on 4 cores.
- **3-stage bounded overlapping I/O pipeline:** reader thread, Rayon SIMD workers with thread-local reusable compressors & scratch buffers, and 2 MiB buffered writer thread run concurrently with bounded memory.
- **Hardware-aware (`fluxzip info`):** detects `AVX-512F`, `AVX2`, `BMI2`, `SSE4.2`, `PCLMULQDQ`, `AES-NI`, `SHA-NI`, ARM `NEON`/`AES`/`CRC`/`SHA2`, plus GPU / CUDA / `nvCOMP` availability.
- **Native multi-threaded `.tar.zst`** (`zstdmt`), **7-Zip (`7zz`/`7z` LGPL-2.1 sidecar)** on desktop for `.7z` (LZMA2 + `-mhe=on`), `.tar.gz`, `.tar.xz`, `.tar.bz2`, and extracting `.rar`, `.iso`, `.wim`, `.cab`, `.msi`, Deflate64, and ZipCrypto — plus a **pure-Rust `.7z` fallback (`sevenz-rust2`)** with AES-256 header encryption used automatically on Android and systems without `7z`.
- **Per-user Windows installer & AV-friendly builds:** NSIS `installMode: "currentUser"` (no admin/UAC), no UPX/packers, complete PE metadata, `CREATE_NO_WINDOW` for `7z`, `SHA256SUMS.txt`, and GitHub Build Provenance Attestations. See [`docs/SIGNING.md`](docs/SIGNING.md).

## CLI Usage

```bash
# Show detected CPU SIMD, GPU, and backend status
fluxzip info

# Compress (format auto-detected; default block size 2m)
fluxzip compress data.sqlite -o backup.zip --level 6
fluxzip compress folder/ -o backup.tar.zst --level 3
fluxzip compress folder/ -o archive.7z --level 7 --encrypt-headers --password-stdin

# Split volumes & WinZip AES-256
printf '%s\n' "$PW" | fluxzip compress data.sqlite -o secret.zip --volume-size 100m --encrypt --password-stdin

# Inspect, verify & extract
fluxzip list backup.zip
fluxzip test backup.zip
fluxzip extract backup.zip -d restored/ --overwrite
fluxzip --json compress data.sqlite -o backup.zip
```

## Downloads (Windows, macOS, Linux & Android)

Download the verified **[v0.5.1 preview release](https://github.com/Omidos/FluxZip/releases/tag/v0.5.1)**:

| Platform | Installation package |
|---|---|
| Windows x64 | [Per-user NSIS installer](https://github.com/Omidos/FluxZip/releases/download/v0.5.1/FluxZip_0.5.1_x64-setup.exe) |
| macOS | [Universal DMG (Apple Silicon and Intel)](https://github.com/Omidos/FluxZip/releases/download/v0.5.1/FluxZip_0.5.1_universal.dmg) |
| Linux x64 | [Debian/Ubuntu package](https://github.com/Omidos/FluxZip/releases/download/v0.5.1/FluxZip_0.5.1_amd64.deb) or [portable archive](https://github.com/Omidos/FluxZip/releases/download/v0.5.1/fluxzip-0.5.1-linux-x64-portable.tar.gz) |
| Android ARM64 | [Signed APK](https://github.com/Omidos/FluxZip/releases/download/v0.5.1/fluxzip-0.5.1-android-arm64.apk) |

[SHA-256 checksums](https://github.com/Omidos/FluxZip/releases/download/v0.5.1/SHA256SUMS.txt) · [All release files and standalone CLI binaries](https://github.com/Omidos/FluxZip/releases).

The macOS build is ad-hoc signed; see release notes for opening it. Android requires permission to install downloaded APKs. The Windows installer is per-user. This preview release has passed build and automated checks; installed Linux GUI checks passed; real Windows, macOS and Android device acceptance remains outstanding. [Previous v0.4.1](https://github.com/Omidos/FluxZip/releases/tag/v0.4.1) remains available.

## Release process

Every release follows the [release checklist](docs/RELEASE-CHECKLIST.md): update documentation, screenshots and the product website, then verify the published installer links and checksums.

## Development

```bash
cargo build --locked -p fluxzip-cli
cargo test --locked --workspace
cargo build --locked --release -p fluxzip-cli

python3 scripts/prepare-7zip.py  # desktop build, optional extra formats
cd apps/desktop
npm ci && npm run build
npx tauri build --config src-tauri/tauri-sidecar.json --bundles deb -- --locked                    # Linux
npx tauri build --config src-tauri/tauri-sidecar.json --bundles nsis -- --locked                   # Windows (per-user)
npx tauri build --config src-tauri/tauri-sidecar.json --target universal-apple-darwin --bundles dmg -- --locked  # macOS (Universal)

# Android (requires ANDROID_HOME, NDK_HOME, Java 17, rustup target aarch64-linux-android)
npx tauri android init --ci
python3 src-tauri/android-support/prepare.py
npx tauri android build --apk --target aarch64 -- --locked
```

## License

MIT License (see [`LICENSE`](LICENSE)). External `7zz`/`7z` integration is documented in [`THIRD-PARTY-NOTICES.txt`](THIRD-PARTY-NOTICES.txt).
