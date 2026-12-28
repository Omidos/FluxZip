# FluxZip roadmap: v0.4.1 → v1.0
Status: [v0.5.1 test pre-release published](https://github.com/Omidos/FluxZip/releases/tag/v0.5.1) with all required CI jobs green. The roadmap remains an acceptance contract; see [v0.5.0 release notes](RELEASE-0.5.0.md) and [v0.5.1 Android fix](RELEASE-0.5.1.md) for implemented scope and outstanding limitations. Passing builds are not proof of hardware behavior.

## v0.5
- Preserve existing engine, archive formats, offline privacy, signed APK identity, Swedish/English, platform styles and existing archive workflows.
- File tools: create empty files and folders, copy/cut/paste, move, rename, delete with confirmation, selection, properties. Respect OS path permissions and Android SAF provider capabilities.
- One pane initially; optional split Ctrl/Cmd+Shift+D; independent tabs, selection, sort, filter, history, scroll positions; accessible keyboard focus. F5/F6 transfer to other pane, F2 rename, Ctrl/Cmd+T/W tabs, C/X/V clipboard, Esc clears filter. No interception of a text field or dialog. On small screens use one pane.
- Typing filters the focused view. Long press selects; compact actions exposed by icons with accessible text. Never sacrifice file-name space for redundant action text.
- Read-only indexed archive filesystem: ZIP64 central directory, 7z headers, TAR.ZST sequential metadata scan. No automatic extraction or execution. Solid archives can require decoding preceding bytes. Page entries, cap indexing and preview resource use, explicit cancellation. Validate paths, link types, archive identity, available space; private leased cache, no password in logs. Drag/extract selected files to explicit destination; unsupported features fail clearly.
- Backend operation state: Queued → Preparing → Running → Paused / Waiting for conflict → Running → Completed / Cancelled / Failed. Show live bytes, speed, ETA and applicable space savings. Pause only if the engine/provider supports it; cancel cleans incomplete output.
- Replace / Keep Both / Skip, apply-to-all scoped to one job and conflict type. Replace verified staged file only; no pre-delete. Keep Both numbers filename. Never overwrite silently, never delete original before verified move destination. Separate folder collision policy (no implicit recursive merge).
- Android Material 3, Windows Fluent with host window buttons, macOS Finder-inspired HIG, Linux Cutefish with host window controls/theme. Keep touch and keyboard availability. Visual and accessibility review before push.

## v0.7
- Batch rename live Before→After, prefix/suffix, numbering, date, case changes, detect conflicts and invalid names before mutation; transactional staging where supported. No clobber, reversible rollback plan.
- Quick Look: Space opens safe image/text/code/PDF/archive preview, arrows previous/next, Esc closes, no execution, no external network, capped decoding and cache size. Graceful unsupported types.
- Keyboard consistency and robust back/forward navigation. App state retains drafts. Add regression tests for every new interaction.

## v1.0
- Installable .deb + Flatpak, native per-user Windows and universal macOS packages, persistent APK signer. MIME association and incoming file activation; no external archive tool required.
- Hardware acceptance suite and reproducible benchmark results, not estimates. Full source and fixture hashes, package hashes, installation/upgrade notes. Actual platform screenshots. No v1.0 label if critical tests fail or remain unverified.
- Prioritize data safety, correctness and accessibility above additional feature count.
