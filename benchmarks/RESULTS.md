# FluxZip Benchmark Results

Measured on **2026-12-27** using `benchmarks/run_benchmark.sh` (release build `cargo build --release -p fluxzip-cli`).

## Environment
- **CPU:** Intel(R) Xeon(R) CPU @ 2.30GHz (4 logical cores)
- **Memory:** 15Gi
- **7-Zip:** 64-bit locale=en_US.UTF-8 Threads:4 OPEN_MAX:1024

## 1. Single 256 MiB Database-Like File

| Tool / Format | Compress Time | Compress Speed | Extract Time (Speed) | Archive Size (Ratio) | Peak RSS |
|---|---:|---:|---:|---:|---:|
| FluxZip `.zip` (parallel, L6) | 2.50 s | 103 MB/s | 3.75 s (68 MB/s) | 37.63 MiB (14.70%) | 15.5 MiB |
| FluxZip `.tar.zst` (native mt, L3) | 0.26 s | 988 MB/s | 1.53 s (168 MB/s) | 2.46 MiB (0.96%) | 62.4 MiB |
| FluxZip `.7z` (7z LZMA2 mt, L5) | 69.92 s | 4 MB/s | 5.96 s (43 MB/s) | 0.19 MiB (0.07%) | 462.9 MiB |
| 7-Zip `.zip` (default L5) | 53.80 s | 5 MB/s | 3.79 s (68 MB/s) | 31.03 MiB (12.12%) | 9.5 MiB |

All extracted files were verified with **SHA-256** against the original input.

## 2. 2,000 Small Mixed Files (22.9 MiB total)

| Tool / Format | Compress Time | Compress Speed | Archive Size (Ratio) | Peak RSS |
|---|---:|---:|---:|---:|
| FluxZip `.zip` (L6) | 0.89 s | 26 MB/s | 0.57 MiB (2.50%) | 9.2 MiB |
| FluxZip `.tar.zst` (L3) | 0.12 s | 198 MB/s | 0.04 MiB (0.16%) | 28.8 MiB |
| 7-Zip `.zip` (L5) | 0.65 s | 35 MB/s | 0.52 MiB (2.27%) | 23.3 MiB |

> Note: Single run on a virtualized Linux VM; absolute throughput varies with disk and CPU speed, while relative ratios between engines remain consistent.
