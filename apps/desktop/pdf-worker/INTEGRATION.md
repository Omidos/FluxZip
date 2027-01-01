# Opt-in embedded PDF sidecar (Linux x86_64 test only)

Base d4774b3058a3ef8515094bc097c395c80c10c854. The original isolated proof remains documented in README.md; this integration is a **disabled-default feature** named `pdf-page-worker`. It must not be enabled in a public release until actual native CI, independent review and physical native picker/cancel/job tests pass.

- `scripts/prepare-pdf-worker.py` runs the pinned Cargo.lock source release build (Linux x86_64-unknown-linux-gnu, no proof-probe feature), copies the resulting ELF image and SHA256 into ignored local build files. Main binary embeds both via `include_bytes!`/digest only in opt-in feature. No executable lookup, external download of opaque binaries, separately installed tool, PATH, renderer shell plugin or new webview permissions. CI stages exact source before opt-in native test and unsigned test DEB. The binary image and digest are **not committed**. Recipe is locked/reproducible from pinned sources and recorded toolchain; no claim of byte-for-byte identical output across toolchains/hosts.
- Trusted supervisor verifies digest of embedded image, creates anonymous memfd, seals writes/grow/shrink/seal, reopens read-only through verified procfs and executes that exact held image as child; original memory/path cannot substitute executable after seal. Kernel must support memfd executable sealing, procfs, close_range, resource limits and seccomp; failure closes safely, no alternate parser/renderer. Probe modes are opt-in standalone tests only; release image accepts fixed `--worker`. Worker bytes are never supplied by renderer. Shared host includes protocol/supervisor only, not lopdf parser.
- Native main-window operation accepts an opaque ID and up to eight page specifications, never bytes/paths/destination/executable. Each source is individually selected in native dialog in displayed order; page indices/ranges expand to at most 256 explicit pages (blank means all). Sources are bound before final confirmation using existing Linux FluxProtect descriptor-pinned local file identity, aggregate 8 MiB. Native new .pdf destination is bound before explicit confirmation, with exact path and all ordered page selections shown. Data is read only after confirmation, verifies source identity and originals unchanged; no overwrite. Output uses existing FluxProtect descriptor-pinned local directory/O_TMPFILE, exact readback, fsync, no-clobber publication and shared verified commit. Global job selection + legacy lease held through dialogs, worker, cancellation, verification and commit. Independent PDF cancellation controller uses the already reviewed scoped lifecycle; pre-dispatch cancellation and unmount cleanup suppress abandoned work. Stale errors don't reveal paths. One new subset/combined output per task, not multi-file transactional split.
- Capability command returns false on default/native unsupported builds. Renderer launcher only appears when native opt-in capability verifies embedded image and memfd. Worker itself verifies full sandbox before reading any document. Unavailable kernel/sandbox or unsupported source fails, no fallback. UI explicitly limited pilot, no redaction, original files protected. See original README.md for raw/Flate-only PDF and encrypted/format/action omissions. Results still untrusted to downstream PDF renderers.
- Original direct license texts retained. The reviewed x86_64 Linux graph (58 registry crates including build/proc-macro dependencies) now has an exact source-archive checksum inventory and explicit upstream supplements for missing alloc-stdlib BSD and Google/Brotli MIT notices. The source-build script stages complete retained notice texts and the actual toolchain standard-library copyright/license materials; package inspection verifies byte-exact resource inclusion. Other FluxFiles dependencies are outside this helper-specific notice review. No new desktop parser dependency: desktop uses existing locked sha2/libc, helper has separate Cargo.lock. Source build produced 1,454,168-byte embedded ELF in tested release-mode build, SHA256 fff4f9ce4311e95eb0e736c5dd74f0fc121e211bb9361a144c8feed69678035d; exact size/digest depend on toolchain/build. Production release rejected each proof-only argument with exit 74 and no stdout. Tested x86_64 Linux only.

Actual local checks at this candidate: standalone locked proof-probes suite 7/7, including real kernel limits, encrypted/bomb/active cases and immutable sealed helper after source bytes changed/digest mismatch. Production release worker built without probe features; actual synthetic native selection/shared commit harness 65 tests passed, one pre-existing ignored, including real embedded worker/selected inputs, source/directory swap and cancel, and no existing overwrite. Actual React DOM capability and ordering/range-only IPC, early cancellation/unmount/scoped cancellation/stale result passed; strict TS/Vite build passed. Full native Tauri compile and physical native picker/device unavailable here (GTK/WebKit prerequisites missing); proposed read-only CI feature gate still required.

## Opt-in license packaging gate

Use the same locked build and compiler for the notice files and worker ELF:

```sh
python scripts/prepare-pdf-worker.py
python scripts/prepare-7zip.py
python scripts/pdf_worker_notices.py stage-config
(cd apps/desktop && npx tauri build --config src-tauri/tauri-sidecar.json --bundles deb --features pdf-page-worker -- --locked)
python scripts/pdf_worker_notices.py verify-deb <single-built-deb>
```

The 7-Zip resource mapping is preserved. The PDF-worker mapping is added only
for the opt-in Linux package; default Windows/Android CI and feature activation
are unchanged. Stale/missing/changed generated notices, a changed lock or
resolved graph, archive checksum mismatch, or missing Rust standard-library
license files stop the notice gate. The DEB verifier reads its tar stream and
compares every notice file under `usr/lib/FluxZip/pdf-worker-notices` (the
resource path of the pinned Tauri 2.13.1 Debian bundler) to actual generated
bytes; it does not install
the package. `r-efi` is locked but absent from the audited Linux target graph.
This covers retained licenses for the helper's reviewed target graph and Rust
runtime; full product redistribution/physical acceptance and owner approval
remain separate gates.
