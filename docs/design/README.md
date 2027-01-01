# FluxFiles desktop design reference

Open [fluxfiles.html](fluxfiles.html) locally in a browser. This is a standalone,
Swedish-language interaction reference using an entirely synthetic in-memory
filesystem. It is not the native application, does not access the user's files,
and demonstrates rather than implements file operations. Personal examples and
network fonts have been removed from the original combined design for repository
publication; the layout and interaction reference are preserved.

## Implementation direction

Build on `apps/desktop` (React + Tauri) and the existing Rust engines in `crates/`
and `apps/desktop/src-tauri`. The native filesystem, archive and preview
capabilities remain behind the existing checked Rust interfaces, not the mock
HTML's invented state or simulated job progress. Do not copy the prototype's
simulated file operations into the native application.

- File browser and quick access first; tools and settings secondary.
- Compact sky-blue interface with clear readable text in light and dark themes.
- Ordinary Explorer interaction: context menu and keyboard clipboard, rename,
  delete; no redundant toolbar copies. Preserve confirmations and mutation guards.
- A small icon centered above the actual pane divider swaps the two panes.
- Adjustable pane widths via dividers and accessible keyboard alternatives.
- Delayed, dismissible file hover preview, enabled by default with a settings
  toggle; only actual supported, bounded previews via existing native checks.
- Native capabilities/platform limits must be reflected honestly. Never make a
  simulated/archive/mock feature look production-ready.

The first native implementation slice is deliberately bounded to desktop pane
layout and keeps the existing Rust file operations and navigation identities.
Additional design details need implementation, independent review and native
acceptance before integration or release.
