# FluxZip

**Fast parallel ZIP/Zip64, native multi-threaded Zstandard, and 7-Zip format support — in one modern desktop app and CLI.**

Built with **Rust** + **Tauri 2** (light & dark themes, Swedish & English UI, animated BlockGrid progress, and **per-user Windows installation** with no administrator rights required).

## Measured Benchmarks

Measured on a 4-core VM (`Intel(R) Xeon(R) CPU @ 2.30GHz`, release build) via `benchmarks/run_benchmark.sh` — full report in [`benchmarks/RESULTS.md`](benchmarks/RESULTS.md).

### Single 256 MiB Database-Like File

| Tool / Format | Compress Time | Speed | Extract Time (Speed) | Archive Size (Ratio) | Peak RSS |
|---|---:|---:|---:|---:|---:|
| **FluxZip `.zip`** (parallel, L6) | **2.50 s** | **103 MB/s** | 3.75 s (68 MB/s) | 37.63 MiB (14.70%) | 15.5 MiB |
| **FluxZip `.tar.zst`** (native mt, L3) | **0.26 s** | **988 MB/s** | **1.53 s (168 MB/s)** | 2.46 MiB (0.96%) | 62.4 MiB |
| **FluxZip `.7z`** (7-Zip LZMA2 mt, L5) | 69.92 s | 4 MB/s | 5.96 s (43 MB/s) | **0.19 MiB (0.07%)** | 462.9 MiB |
| 7-Zip `.zip` (default L5) | 53.80 s | 5 MB/s | 3.79 s (68 MB/s) | 31.03 MiB (12.12%) | 9.5 MiB |

On the 256 MiB single-file test, **FluxZip `.zip` is 21.5× faster than 7-Zip `.zip`** while staying under 16 MiB RAM and remaining 100% compatible with `7z` and `unzip`. Every extracted file was verified with **SHA-256**.

## Features

- **Parallel ZIP / Zip64 engine (pure Rust):** splits large files into independent blocks compressed across all CPU cores with `rayon` + `zlib-rs`, combines CRC-32 via `crc32_combine`, and embeds an optional block index extra field for parallel extraction. Other tools (`7z`, Windows Explorer, `unzip`) safely ignore the extra field.
- **WinZip AE-2 AES-256 encryption** and **split volumes** (`.zip.001`, `.zip.002`, …).
- **Native multi-threaded `.tar.zst`** (Zstandard) for ultra-fast local backups.
- **7-Zip backend (`7zz` / `7z` sidecar, LGPL-2.1):** creates `.7z` (LZMA2 + optional `-mhe=on` header encryption), `.tar.gz`, `.tar.xz`, `.tar.bz2`, `.tar`, and extracts `.rar`, `.iso`, `.wim`, `.cab`, `.msi`, plus legacy Deflate64 / ZipCrypto ZIPs.
- **Modern Tauri 2 desktop app:** Light & Dark themes (follows OS + toggle), **Svenska & English**, 3 human-friendly profiles, archive browser with search & selective extraction, and the 64-cell teal-to-amber **BlockGrid** progress visualization.
- **Per-user Windows installer:** NSIS configured with `installMode: "currentUser"` — installs into `%LOCALAPPDATA%\FluxZip` without UAC/administrator prompts.
- **AV-friendly & signing-ready builds:** No UPX/packers, full Windows PE metadata, `CREATE_NO_WINDOW` when invoking `7z`, `SHA256SUMS.txt`, and GitHub Build Provenance Attestations. See [`docs/SIGNING.md`](docs/SIGNING.md).
- **Scriptable CLI** with `--json` (NDJSON) events and standard exit codes (`0` ok, `1` error, `2` usage, `3` password, `4` corrupt, `5` cancelled).

## Architecture

```text
FluxZip/
├── crates/
│   ├── core/              # Shared models, ArchiveEngine trait, format detection, error codes
│   ├── zip-engine/        # Native parallel ZIP/Zip64, AES-256, CRC32 combine, split volumes
│   ├── sevenzip-engine/   # 7-Zip (7zz/7z) LGPL sidecar adapter + native multi-threaded TAR.ZST
│   ├── router/            # Dispatches ZIP -> zip-engine, TAR.ZST -> zstd, others -> 7-Zip
│   └── cli/               # Standalone `fluxzip` CLI with NDJSON (--json) protocol
├── apps/desktop/          # Tauri 2 + React + TypeScript desktop UI (SV/EN, Light/Dark, BlockGrid)
├── benchmarks/            # Reproducible benchmark script & measured results
├── docs/SIGNING.md        # Windows code signing & antivirus trust guide
└── .github/workflows/     # CI/CD: Linux + Windows tests, CLI, .deb, per-user NSIS installer
```

## CLI Usage

```bash
# Compress (format auto-detected from output extension)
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

## Development & Building

```bash
# Run unit, integration, and cross-compatibility tests (7z / unzip)
cargo build -p fluxzip-cli
cargo test --workspace

# Build release CLI
cargo build --release -p fluxzip-cli

# Run reproducible benchmarks
./benchmarks/run_benchmark.sh

# Build desktop app (requires Node 22 + Tauri 2 system deps)
cd apps/desktop
npm install
npm run build
npx tauri build --bundles deb    # Linux
npx tauri build --bundles nsis   # Windows (per-user, no admin required)
```

## Downloads (Windows & Linux)

Pre-built artifacts are produced on every push to `main` via **GitHub Actions**:
- `fluxzip-windows-x64-per-user` — Windows per-user NSIS installer (`.exe`, no admin required), standalone `fluxzip-windows-x64.exe` CLI, and `SHA256SUMS.txt`.
- `fluxzip-linux-x64` — Debian/Ubuntu `.deb`, standalone `fluxzip-linux-x64` CLI, and `SHA256SUMS.txt`.

## License

MIT License (see [`LICENSE`](LICENSE)). External `7zz`/`7z` integration is documented in [`THIRD-PARTY-NOTICES.txt`](THIRD-PARTY-NOTICES.txt).
