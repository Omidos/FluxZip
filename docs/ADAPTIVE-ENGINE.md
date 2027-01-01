# FluxZip Adaptive Engine — proposed engineering plan

Status: design proposal / implementation backlog, 2027-01-01. No feature in this document is presented as shipped. Existing release and hardware acceptance gates in [ROADMAP-1.0.md](ROADMAP-1.0.md) and [HARDWARE-TEST-1.0.md](HARDWARE-TEST-1.0.md) remain in force. Do not delay the stable file/archive manager by enabling experimental features by default.

## Vision

One native Rust engine to browse, transfer, transform, verify and protect files, whether local, in an archive, on another device or at a user-authorized remote endpoint. Offline-first; no required account, server, GPU, external archiver, admin access or telemetry. Keep the current lightweight, OS-specific UI. Add optional backends under feature flags and expose only capabilities that are actually available.

## Audited baseline

Reviewed main at `b88869623ef28c992f5394dd4a9c2c527b26ed7e` (workspace version 0.5.1).
- `crates/zip-engine/src/writer.rs`: bounded overlapped I/O, Rayon workers and reused compressor buffers; CPU path remains the reliable baseline.
- `crates/core/src/engine.rs`: shared cancellation/progress and archive trait. Reuse these contracts where appropriate; do not make providers implement irrelevant archive operations.
- `crates/core/src/hardware.rs`: hardware/SIMD and CUDA/nvCOMP presence detection, **not an executing GPU codec**. Detect driver/runtime availability and successful self-test separately from presence.
- `apps/desktop/src-tauri/src/file_manager.rs`: sequential 256 KiB read/write and per-file staging, sync, metadata/source consistency checks, directory snapshots, no-clobber publication, quarantine/rollback and same-filesystem rename. Retain all safety semantics; existing metadata checks are not a full destination byte-hash verification.
- `apps/desktop/src-tauri/src/lib.rs`: single active cancel token, blocking worker execution and pause flag; existing operations must keep working. Consolidate jobs incrementally.
- Android SAF/native providers have narrower capabilities than local desktop paths; respect the selected provider and scoped permissions. Never bypass restrictions.

## Architecture

```
File manager / archive browser / transfer queue / CLI
             |
Job planner + resource scheduler + conflict resolver + recovery journal
             |
Source provider -> bounded blocks -> optional transforms -> destination stage
             |            |                         |
        range reads    CPU/GPU codec/hash     verification + commit
             |
Local FS / Android SAF / archive VFS / HTTPS / SFTP / WebDAV / object storage / peer
```

- Define a separate shared `fluxzip-transfer` crate, with typed endpoints, source identity/version, capabilities (seek, range, server copy, resumable write, atomic commit, listing/metadata etc.) and a safe local adapter. No blanket assumption that remote providers support rename, exclusive create or content hashes. Keep paths and provider IDs distinct.
- Job DAG: preflight -> read -> optional hash/compress/encrypt -> write to staged target -> verify -> commit -> optional source cleanup. One resource budget across concurrent jobs, bounded channels and buffer reuse, cancellation and backpressure, per-endpoint limits, no nested unbounded pools. Job-scoped pause, timeout and conflict decisions; persistent recovery journal with no secrets. UI progress reports logical bytes, bytes actually transferred, verified bytes, speed, ETA and method independently. Do not confuse logical clone size with actual transfer throughput.
- Prefer the shortest safe path, not highest CPU/GPU utilization. Automatically choose native rename/clone/offload, sequential or parallel I/O, CPU SIMD, or validated GPU codecs. Measure end-to-end throughput including CPU↔GPU traffic, verification and memory. Fall back safely with the same format and results.
- Source/target races, symlinks/reparse points, parent traversal, sparse files, Unicode/path limits, Android content URIs, permissions and remote ETags/version IDs are explicit design concerns. No silent overwrite, merge, or destructive cleanup. For unverified remote destination, preserve source and report incomplete move. Any recovery data remains discoverable.

## Delivery sequence

### A. Safe local engine (first functional milestone, before networking)

1. Extract/reuse existing staging, validation, no-clobber/quarantine and progress contracts with regression tests first. Add immutable transfer plan and per-job cancellation, progress and resource budget without changing output.
2. Introduce bounded parallel file batches, precreate parent directories safely, defer restrictive directory metadata until children are written, preserve supported file timestamps/mode, aggregate progress atomically and join all workers before commit. Default conservative if volume topology is unknown. Same rotating disk sequential; test parallel files/blocks on SSD/NVMe and separate devices. Avoid racing conflict dialogs.
3. Native fast paths, with feature detection and safe fallback:
   - Same-filesystem no-clobber rename (already exists) for moves.
   - Linux reflink (FICLONE), copy_file_range and optional io_uring; macOS clonefile/copyfile; Windows CopyFile2/overlapped I/O, optional supported filesystem clone/offload. Never use hard links as ordinary copies. Test cross-filesystem, sparse data and unsupported/error cases.
   - Baseline portable buffered copy and bounded offset I/O for large files where benchmarks support it. Kernel fast paths must not bypass user cancellation/verification or metadata safety.
4. Implement BLAKE3/SHA-256 verification modes, independently read staged destination for byte-level validation when required; existing source fingerprint checks remain. For cross-volume moves verify matching bytes and source identity before deletion. A verified clone/OS transaction may use a documented equivalent integrity guarantee only if supported and tested. Keep standard ZIP CRC and format checks.
5. Tests: empty and 10k+ small files; large files; mixed sizes; disk full, removal, permission denied, source mutation, corruption, interruption/power-loss simulation, ambiguous commit, symlink/path races, case-insensitive collisions. Preserve original until verified publish. Report failed/retained paths. CI and real device matrix before release.

### B. FluxTransfer (downloads and uploads)

- Start with HTTPS download URL entered explicitly in the existing file manager. Copy directly into chosen folder; temporary partial + verified atomic publication. HTTP Range only when server actually supports it; validate Content-Range and identity (ETag/Last-Modified plus length; strong validator for safe resume), otherwise restart safely. Concurrency per host; bounded memory, redirect/TLS validation, rate limit, retries with backoff, user cancel and resume across restart. Optional advertised SHA-256/BLAKE3 or signed manifest. Never execute downloaded files automatically.
- Add optional SFTP (host-key verification), WebDAV over HTTPS and S3-compatible storage, followed by selected cloud providers only after capability/authentication tests. Evaluate Apache OpenDAL for common Rust data access; use feature-specific backends, evaluate auth SDKs, no unbounded dependency set. Add tus resumable uploads and S3 multipart (abort abandoned uploads; record remote part IDs) only where compatible. Use server-side copy where authenticated destination/provider supports it; otherwise stream normally.
- Add explicit local-to-remote/remote-to-local copy, transfer queue, retry only failed blocks, optional network limits and schedule; no hidden network, no default sharing, no background upload. Credentials in OS vault/keystore, minimize scopes, no secrets in logs/journal or remote URL export. Validate content, restrict unsafe schemes and unexpected redirects, protect against SSRF/credential leakage when processing arbitrary URLs and archives.
- Android: Android SAF/Download limitations, user-selected destination, foreground/background job permissions and battery/thermal behavior; no bypass of scoped storage.

### C. Stream workflows (FluxFlow)

- Download -> verify -> extract selected entries, compress local folder -> upload, compress -> encrypt -> send, and archive -> archive conversion without full intermediate file where format permits. Explicit pipeline preview and destination; no automatic overwrite or extraction of untrusted archives. ZIP final central directory, solid 7z, TAR.ZST and provider seek/resume limitations must be reflected in the planner. For nonstreamable formats use capped secure staging and report required disk space.
- Archive files/windows/cloud objects as browsable providers; use range reads for ZIP metadata and selected entries if server supports them, without downloading the whole archive where feasible. Respect encryption, data integrity, bomb size/time limits, traversal, and preview isolation; no remote file execution.
- Reusable user-created recipes (e.g. Download to folder -> verify -> extract -> retain or explicitly delete archive), with dry run, limits, and recoverable journal. No unattended destructive recipes by default.

### D. Smart transfer and safety (FluxDelta / FluxRecover)

- Compare and reuse already-known blocks within a user-authorized source/destination pair; investigate content-defined chunking (FastCDC/Rabin), BLAKE3 and rsync-style delta transfers. Reuse local blocks rather than send them when verified; peer/server cooperation required for arbitrary remote delta, do not claim support for generic HTTP upload. For opaque, encrypted or already compressed media, skip wasteful transforms.
- Chunk-level recovery and resume only against verified source identity. Optional encrypted snapshot/backup and version history with explicit retention; never silently replace the normal copy format with a proprietary store. Dedupe by full hash and size before suggesting actions; no automatic deletion/hardlink dedup. Local manifest generation, file/folder comparison, integrity scan and corruption reporting.
- Reversible transactions: job history, restore/undo for explicitly retained backups where filesystem/provider permits, crash recovery assistant; never promise universal undo. Add redundancy/parity repair as opt-in standalone feature after format/ecosystem review.
- Distinctive idea: transfer receipt shows data reused, physical bytes sent, method, checksums, duration and verified destination; a user can audit why a transfer was fast and retry only what failed.

### E. FluxLink (nearby device transfer and sync)

- Optional LAN-only device discovery / QR pairing / PIN confirmation; explicit sender and receiver approval, authenticated encrypted transport, expiry, no relay or internet exposure by default. Evaluate existing open protocol interoperability (LocalSend) before introducing a new protocol.
- Send files or selected archive entries directly to another authorized FluxZip device, optional compress-while-send and verify; receive directly into safe destination; delta sync for paired endpoints. Add one-way sync preview first; two-way conflicts/versioning later. Keep offline local file functions independent. No automatic peer trust or exposure.

### F. GPU and hardware acceleration (separate experimental track)

- Baseline CPU SIMD and Rayon, use format-specific optimizations that already pass interoperability. Test NVIDIA nvCOMP runtime plugin under its actual version's licensing/redistribution terms; no bundled proprietary runtime without license approval. nvCOMP supports several standard compression algorithms but container compatibility is not automatic: prove valid ZIP Deflate/Zstd/etc output and standard extractor round-trip before offering it. Do not confuse GPU-internal codecs with ZIP/7z/TAR.ZST compatibility.
- Evaluate wgpu compute on Intel/AMD/NVIDIA and Apple/ARM where available; implement/profile only well-suited batch hashing or lossless transforms, no claim of universal GPU kernels/format support. Support optional CPU+GPU concurrent batches only if end-to-end tests win; GPU memory limits, device loss, thermal/battery fallback, deterministic format/checksum results. Hardware presence, backend available, verified acceleration and actively used are separate UI states.
- Hardware-aware planner learns only from local measurements, can be reset. Mini benchmark opt-in using generated fixtures, not user files. Automatic balanced default, optional quiet/energy/performance modes; avoid extra settings for normal users. Do not send hardware or filenames remotely.

## UX

Keep the existing single/dual-pane file manager; add user-added Local, Archive, Device and Remote locations without duplicating screens. New actions contextually available: Download, Send, Sync, Backup/Verify; use accessible icons, with a single persistent operation queue showing actual status and allowed actions. No mandatory account, no new clutter. Swedish and English; native platform design patterns and accessibility. Explain when a backend cannot pause/resume, verify or commit atomically.

## References to investigate (not adopted dependencies)

- [FastCopy](https://fastcopy.jp/) — adaptive I/O and verification; inspiration, not copied implementation.
- [parcopy](https://github.com/lucifer1004/parcopy) and [xcp](https://github.com/tarka/xcp) — inspect API, security, license and maintenance before reuse.
- [aria2 manual](https://aria2.github.io/manual/en/html/README.html) — segmented download and Metalink; use ideas and standards, not GPL source in MIT code without license review.
- [rclone documentation](https://rclone.org/docs/) — adaptive multi-stream transfer; avoid assuming multi-thread local copy is always faster.
- [Apache OpenDAL](https://opendal.apache.org/) — Rust provider abstraction and range/parallel operations; Apache-2.0 notices and dependency review.
- [tus](https://tus.io/) — resumable HTTP uploads to compatible servers.
- [Syncthing](https://docs.syncthing.net/) and [restic](https://restic.readthedocs.io/) — block reuse and chunk-deduplication concepts.
- [LocalSend](https://localsend.org/) — device-to-device LAN transfer.
- [BLAKE3](https://github.com/BLAKE3-team/BLAKE3) — parallel SIMD hashing.
- [wgpu](https://github.com/gfx-rs/wgpu) and [NVIDIA nvCOMP](https://developer.nvidia.com/nvcomp) — experimental GPU compute and codec path.

Check exact selected versions, SPDX licenses and transitive dependencies; maintain THIRD-PARTY-NOTICES. Prefer MIT/Apache/BSD-compatible crates and independently implemented standards. No closed runtime required. Do not copy GPL code into MIT core.

## Release and performance gate

Advance each slice only after existing Rust/GUI regressions plus new unit/integration/fault-injection tests pass; expand existing benchmarks and record medians, resource consumption and verified output with reproducible fixtures. Include Windows/Linux/macOS/Android, CPU-only and GPU-capable hardware, HDD/SSD/NVMe/USB, local/remote with controlled latency/loss, and no-admin/scoped-storage tests. Compare with native system copy, FastCopy, rclone or aria2 on equivalent jobs and verification policy. Record not-tested platforms honestly. No benchmark claims from theoretical GPU throughput or detected device presence. No release/version bump until the agreed acceptance criteria are met.

Immediate next task: milestone A.1/A.2 design/tests, then local adaptive copy. Develop experimental GPU and networking as opt-in slices after validating safety contracts. Do not roll out all capabilities in one release.
