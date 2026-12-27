#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
CLI="$ROOT_DIR/target/release/fluxzip"
TMP_DIR="$ROOT_DIR/benchmarks/tmp"
RESULTS="$ROOT_DIR/benchmarks/RESULTS.md"

if [[ ! -x "$CLI" ]]; then
    echo "Release CLI not found at $CLI. Build with: cargo build --release -p fluxzip-cli" >&2
    exit 1
fi

rm -rf "$TMP_DIR"
mkdir -p "$TMP_DIR/small_files" "$TMP_DIR/extract"

echo "Generating reproducible benchmark data..."
python3 - "$TMP_DIR" <<'PY'
import os, sys, hashlib
tmp = sys.argv[1]

# 256 MiB synthetic database-like binary file (repeating structured records + semi-random fields)
big_path = os.path.join(tmp, "db_256m.bin")
chunk_size = 1024 * 1024
pattern = bytearray()
for i in range(chunk_size // 64):
    rec = (
        f"ROW|{i:08d}|USER_{i%5000:04d}|STATUS_{['ACTIVE','CLOSED','PENDING','DRAFT'][i%4]}|"
        f"VAL={(i*2654435761)&0xFFFF:04x}|TXT=Nordic archive benchmark payload\n"
    ).encode()
    pattern.extend(rec[:64])
pattern = bytes(pattern[:chunk_size])

h = hashlib.sha256()
with open(big_path, "wb") as f:
    for m in range(256):
        # Slight variation per MiB so dedup doesn't collapse everything identically
        header = f"BLK{m:04d}".encode()
        blk = header + pattern[7:]
        f.write(blk)
        h.update(blk)
with open(os.path.join(tmp, "db_256m.sha256"), "w") as f:
    f.write(h.hexdigest() + "\n")

# 2,000 small mixed text/json files (~12 KiB each = ~24 MiB)
small_dir = os.path.join(tmp, "small_files")
for i in range(2000):
    sub = os.path.join(small_dir, f"group_{i % 20:02d}")
    os.makedirs(sub, exist_ok=True)
    with open(os.path.join(sub, f"item_{i:04d}.json"), "w") as f:
        f.write('{"id":' + str(i) + ',"data":"' + ('abcdefghij0123456789' * 600) + '"}\n')

print("Data ready.")
PY

ORIG_SHA="$(cat "$TMP_DIR/db_256m.sha256")"
BIG_SIZE="$(stat -c%s "$TMP_DIR/db_256m.bin")"
CORES="$(nproc)"
CPU_MODEL="$(grep -m1 'model name' /proc/cpuinfo | cut -d: -f2 | xargs || echo "Unknown CPU")"
MEM_TOTAL="$(free -h | awk '/Mem:/{print $2}')"
SEVENZ_VER="$(7z | head -n 3 | tail -n 1 | xargs || echo "7z")"

measure() {
    local label="$1"
    shift
    python3 - "$label" "$@" <<'PY'
import subprocess, time, resource, sys, os
label = sys.argv[1]
cmd = sys.argv[2:]
t0 = time.perf_counter()
proc = subprocess.Popen(cmd, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
_, status, rusage = os.wait4(proc.pid, 0)
elapsed = time.perf_counter() - t0
if status != 0:
    print(f"ERROR: {label} exited with status {status}", file=sys.stderr)
    sys.exit(1)
rss_mb = rusage.ru_maxrss / 1024.0
print(f"{elapsed:.3f}|{rss_mb:.1f}")
PY
}

echo "Running compression benchmarks on 256 MiB file ($CORES cores)..."

RES_FZ_ZIP="$(measure "fluxzip-zip" "$CLI" compress "$TMP_DIR/db_256m.bin" -o "$TMP_DIR/fz.zip" --level 6 --overwrite)"
RES_FZ_ZST="$(measure "fluxzip-zst" "$CLI" compress "$TMP_DIR/db_256m.bin" -o "$TMP_DIR/fz.tar.zst" --level 3 --overwrite)"
RES_FZ_7Z="$(measure "fluxzip-7z" "$CLI" compress "$TMP_DIR/db_256m.bin" -o "$TMP_DIR/fz.7z" --level 5 --overwrite)"
RES_7Z_ZIP="$(measure "7z-zip" 7z a -tzip -mx=5 -y "$TMP_DIR/7z.zip" "$TMP_DIR/db_256m.bin")"

SZ_FZ_ZIP="$(stat -c%s "$TMP_DIR/fz.zip")"
SZ_FZ_ZST="$(stat -c%s "$TMP_DIR/fz.tar.zst")"
SZ_FZ_7Z="$(stat -c%s "$TMP_DIR/fz.7z")"
SZ_7Z_ZIP="$(stat -c%s "$TMP_DIR/7z.zip")"

echo "Running extraction benchmarks on 256 MiB archive..."
mkdir -p "$TMP_DIR/extract/fz_zip" "$TMP_DIR/extract/7z_zip" "$TMP_DIR/extract/fz_zst" "$TMP_DIR/extract/fz_7z"
EXT_FZ_ZIP="$(measure "ext-fz-zip" "$CLI" extract "$TMP_DIR/fz.zip" -d "$TMP_DIR/extract/fz_zip" --overwrite)"
EXT_7Z_ZIP="$(measure "ext-7z-zip" 7z x -y -o"$TMP_DIR/extract/7z_zip" "$TMP_DIR/fz.zip")"
EXT_FZ_ZST="$(measure "ext-fz-zst" "$CLI" extract "$TMP_DIR/fz.tar.zst" -d "$TMP_DIR/extract/fz_zst" --overwrite)"
EXT_FZ_7Z="$(measure "ext-fz-7z" "$CLI" extract "$TMP_DIR/fz.7z" -d "$TMP_DIR/extract/fz_7z" --overwrite)"

echo "Verifying SHA-256 checksums..."
for d in fz_zip 7z_zip fz_zst fz_7z; do
    f="$TMP_DIR/extract/$d/db_256m.bin"
    got="$(sha256sum "$f" | awk '{print $1}')"
    if [[ "$got" != "$ORIG_SHA" ]]; then
        echo "SHA-256 MISMATCH in $d: expected $ORIG_SHA got $got" >&2
        exit 1
    fi
done
echo "All SHA-256 checks PASSED."

echo "Running 2,000 small files benchmark..."
RES_SMALL_FZ_ZIP="$(measure "small-fz-zip" "$CLI" compress "$TMP_DIR/small_files" -o "$TMP_DIR/small_fz.zip" --level 6 --overwrite)"
RES_SMALL_FZ_ZST="$(measure "small-fz-zst" "$CLI" compress "$TMP_DIR/small_files" -o "$TMP_DIR/small_fz.tar.zst" --level 3 --overwrite)"
RES_SMALL_7Z_ZIP="$(measure "small-7z-zip" 7z a -tzip -mx=5 -y "$TMP_DIR/small_7z.zip" "$TMP_DIR/small_files")"

SMALL_BYTES="$(du -sb "$TMP_DIR/small_files" | awk '{print $1}')"
SZ_SMALL_FZ_ZIP="$(stat -c%s "$TMP_DIR/small_fz.zip")"
SZ_SMALL_FZ_ZST="$(stat -c%s "$TMP_DIR/small_fz.tar.zst")"
SZ_SMALL_7Z_ZIP="$(stat -c%s "$TMP_DIR/small_7z.zip")"

python3 - "$RESULTS" "$CPU_MODEL" "$CORES" "$MEM_TOTAL" "$SEVENZ_VER" \
    "$BIG_SIZE" "$RES_FZ_ZIP" "$SZ_FZ_ZIP" "$EXT_FZ_ZIP" \
    "$RES_FZ_ZST" "$SZ_FZ_ZST" "$EXT_FZ_ZST" \
    "$RES_FZ_7Z" "$SZ_FZ_7Z" "$EXT_FZ_7Z" \
    "$RES_7Z_ZIP" "$SZ_7Z_ZIP" "$EXT_7Z_ZIP" \
    "$SMALL_BYTES" "$RES_SMALL_FZ_ZIP" "$SZ_SMALL_FZ_ZIP" \
    "$RES_SMALL_FZ_ZST" "$SZ_SMALL_FZ_ZST" \
    "$RES_SMALL_7Z_ZIP" "$SZ_SMALL_7Z_ZIP" <<'PY'
import sys, datetime

(
    out_path, cpu, cores, mem, sz_ver,
    big_sz, r_fz_zip, s_fz_zip, e_fz_zip,
    r_fz_zst, s_fz_zst, e_fz_zst,
    r_fz_7z, s_fz_7z, e_fz_7z,
    r_7z_zip, s_7z_zip, e_7z_zip,
    sm_sz, r_sm_fz_zip, s_sm_fz_zip,
    r_sm_fz_zst, s_sm_fz_zst,
    r_sm_7z_zip, s_sm_7z_zip,
) = sys.argv[1:]

def fmt_row(tool, total_bytes, comp_res, arch_bytes, ext_res=None):
    ct, crss = [float(x) for x in comp_res.split("|")]
    tb = float(total_bytes)
    ab = float(arch_bytes)
    mb = tb / (1024 * 1024)
    speed = mb / max(ct, 0.001)
    ratio = ab / tb * 100.0
    if ext_res is not None:
        et, erss = [float(x) for x in ext_res.split("|")]
        espeed = mb / max(et, 0.001)
        return f"| {tool} | {ct:.2f} s | {speed:.0f} MB/s | {et:.2f} s ({espeed:.0f} MB/s) | {ab/1024/1024:.2f} MiB ({ratio:.2f}%) | {max(crss, erss):.1f} MiB |"
    return f"| {tool} | {ct:.2f} s | {speed:.0f} MB/s | {ab/1024/1024:.2f} MiB ({ratio:.2f}%) | {crss:.1f} MiB |"

today = datetime.date.today().isoformat()
md = f"""# FluxZip Benchmark Results

Measured on **{today}** using `benchmarks/run_benchmark.sh` (release build `cargo build --release -p fluxzip-cli`).

## Environment
- **CPU:** {cpu} ({cores} logical cores)
- **Memory:** {mem}
- **7-Zip:** {sz_ver}

## 1. Single 256 MiB Database-Like File

| Tool / Format | Compress Time | Compress Speed | Extract Time (Speed) | Archive Size (Ratio) | Peak RSS |
|---|---:|---:|---:|---:|---:|
{fmt_row("FluxZip `.zip` (parallel, L6)", big_sz, r_fz_zip, s_fz_zip, e_fz_zip)}
{fmt_row("FluxZip `.tar.zst` (native mt, L3)", big_sz, r_fz_zst, s_fz_zst, e_fz_zst)}
{fmt_row("FluxZip `.7z` (7z LZMA2 mt, L5)", big_sz, r_fz_7z, s_fz_7z, e_fz_7z)}
{fmt_row("7-Zip `.zip` (default L5)", big_sz, r_7z_zip, s_7z_zip, e_7z_zip)}

All extracted files were verified with **SHA-256** against the original input.

## 2. 2,000 Small Mixed Files ({float(sm_sz)/1024/1024:.1f} MiB total)

| Tool / Format | Compress Time | Compress Speed | Archive Size (Ratio) | Peak RSS |
|---|---:|---:|---:|---:|
{fmt_row("FluxZip `.zip` (L6)", sm_sz, r_sm_fz_zip, s_sm_fz_zip)}
{fmt_row("FluxZip `.tar.zst` (L3)", sm_sz, r_sm_fz_zst, s_sm_fz_zst)}
{fmt_row("7-Zip `.zip` (L5)", sm_sz, r_sm_7z_zip, s_sm_7z_zip)}

> Note: Single run on a virtualized Linux VM; absolute throughput varies with disk and CPU speed, while relative ratios between engines remain consistent.
"""

with open(out_path, "w") as f:
    f.write(md)
print(md)
PY

rm -rf "$TMP_DIR"
echo "Benchmark complete. Cleaned up $TMP_DIR."
