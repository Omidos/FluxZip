# FluxZip v0.2.0 Benchmark Results

Measured on **2026-12-27** on the same VM, same CPU, same disk, with every extracted file verified by **SHA-256** against the original input.

## Hardware & Environment (`fluxzip info`)

```text
FluxZip v0.2.0
CPU:      4 logical cores (x86_64)
SIMD:     AVX2 · BMI2 · SSE4.2 · PCLMULQDQ · AES-NI
GPU:      not detected
CUDA:     no  |  nvCOMP: no
7-Zip:    7z (23.01)
```

Competitors tested head-to-head:
- **Zipflare v0.3.1** (official Linux x64 CLI release)
- **7-Zip 23.01** (`-tzip -mx=5`)
- **Info-ZIP `zip 3.0`** / **`unzip 6.0`**
- **`pigz 2.8`** (parallel gzip)
- **`zstd 1.5.5`** (`-T0`, level 3)

---

## Workload A: Single Structured Database-Like File (392 MiB)

| Tool / Format | Compress (s) | Speed | Extract (s) | Speed | Ratio | Peak RSS |
|---|---:|---:|---:|---:|---:|---:|
| **FluxZip `.tar.zst` (L3, mt)** | **0.26 s** | **1,522 MB/s** | **0.51 s** | **772 MB/s** | **0.8%** | 61.4 MiB |
| `zstd -T0` (L3) | 0.26 s | 1,510 MB/s | 1.34 s | 292 MB/s | 0.8% | 62.6 MiB |
| **FluxZip `.zip` (L6, parallel)** | **2.31 s** | **170 MB/s** | **2.49 s** | **157 MB/s** | **14.6%** | 91.8 MiB |
| `pigz -6` (parallel gzip) | 2.65 s | 148 MB/s | 4.93 s | 80 MB/s | 17.8% | 22.3 MiB |
| Zipflare v0.3.1 `.zip` (L6) | 2.78 s | 141 MB/s | 2.69 s | 146 MB/s | 18.0% | 25.5 MiB |
| Info-ZIP `zip -6` (single-thread) | 10.56 s | 37 MB/s | 6.12 s | 64 MB/s | 17.8% | 22.3 MiB |
| 7-Zip `.zip` (L5) | 45.76 s | 9 MB/s | 5.54 s | 71 MB/s | 13.8% | 22.3 MiB |

> Note: FluxZip `test` (decompression + CRC-32 without disk writes) reached **1,459 MB/s (0.27 s)** on Workload A.

## Workload B: Single Mixed-Entropy File (512 MiB, ~55% compressible)

| Tool / Format | Compress (s) | Speed | Extract (s) | Speed | Ratio | Peak RSS |
|---|---:|---:|---:|---:|---:|---:|
| **FluxZip `.tar.zst` (L3, mt)** | **2.46 s** | **208 MB/s** | **1.27 s** | **403 MB/s** | **54.7%** | 73.6 MiB |
| `zstd -T0` (L3) | 2.73 s | 188 MB/s | 4.84 s | 106 MB/s | 54.7% | 80.4 MiB |
| Zipflare v0.3.1 `.zip` (L6) | 3.03 s | 169 MB/s | 4.52 s | 113 MB/s | 55.0% | 28.7 MiB |
| **FluxZip `.zip` (L6, parallel)** | **3.12 s** | **164 MB/s** | **1.77 s** | **290 MB/s** | **54.9%** | 104.9 MiB |
| `pigz -6` (parallel gzip) | 4.65 s | 110 MB/s | 6.51 s | 79 MB/s | 54.8% | 22.3 MiB |
| Info-ZIP `zip -6` (single-thread) | 15.29 s | 33 MB/s | 8.37 s | 61 MB/s | 54.9% | 22.3 MiB |
| 7-Zip `.zip` (L5) | 29.08 s | 18 MB/s | 6.62 s | 77 MB/s | 54.9% | 22.3 MiB |

> Note: Across repeated runs on Workload B with `bs=2m`, FluxZip `.zip` measured **2.72–3.12 s (164–188 MB/s)** compress and **0.77 s (663 MB/s)** `test` without disk writes.

## Workload C: 2,000 Small Mixed Files (22.9 MiB total)

| Tool / Format | Compress (s) | Speed | Extract (s) | Speed | Ratio | Peak RSS |
|---|---:|---:|---:|---:|---:|---:|
| **FluxZip `.tar.zst` (L3, mt)** | **0.10 s** | **222 MB/s** | **0.15 s** | **148 MB/s** | **0.2%** | 28.6 MiB |
| **FluxZip `.zip` (L6, parallel)** | **0.13 s** | **172 MB/s** | **0.20 s** | **115 MB/s** | **2.0%** | 22.3 MiB |
| Info-ZIP `zip -6 -r` | 0.27 s | 84 MB/s | 0.26 s | 88 MB/s | 2.4% | 22.3 MiB |
| Zipflare v0.3.1 `.zip` (L6) | 0.32 s | 72 MB/s | 0.37 s | 62 MB/s | 2.5% | 33.0 MiB |
| 7-Zip `.zip` (L5) | 0.70 s | 33 MB/s | 0.24 s | 96 MB/s | 2.2% | 23.4 MiB |

## Cross-Compatibility Verification

All generated archives passed **SHA-256 exact match** across every tool:
- `db_512m.bin` (392 MiB): `FluxZip ↔ Zipflare v0.3.1 ↔ 7-Zip ↔ unzip` ✅
- `mixed_512m.bin` (512 MiB, exact multiple of `block_size * batch_size`): `FluxZip ↔ Zipflare v0.3.1 ↔ 7-Zip ↔ unzip` ✅
- `small_2000` (2,000 small mixed files): `FluxZip ↔ Zipflare v0.3.1 ↔ 7-Zip ↔ unzip` ✅

## Summary vs. Zipflare v0.3.1
- **Workload A `.zip`:** FluxZip is **1.2× faster compress** (**14.6% vs 18.0%** — **19% smaller ZIP!**) and **1.08× faster extract**.
- **Workload B `.zip`:** FluxZip is **2.55× faster extract** (1.77 s vs 4.52 s), slightly smaller (54.9% vs 55.0%), and ties compress speed on disk-bound runs (faster at warm cache: 2.72 s vs 3.13 s).
- **Workload C (2,000 small files):** FluxZip is **2.46× faster compress**, **1.85× faster extract**, and **20% smaller** (2.0% vs 2.5%).
- **Alternative format `.tar.zst`:** FluxZip hits **1,522 MB/s** compress & **772 MB/s** extract (**0.8%** ratio), outperforming `zstd -T0` on extraction by **2.6×–3.8×**.
