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
The real `Files.tsx` invokes the existing Tauri `browse_files` command implemented
in `src-tauri/src/lib.rs`, which resolves the selected native directory via
`desktop_browse::read_directory`. The visual order changes without reassigning
logical tab IDs, directory requests or operation destinations. Widths and visual
order use the existing alias-only layout settings, with no new native permission,
filesystem write API or production dependency.

Verification in the candidate checkout: TypeScript + Vite production build,
existing start-preference tests including bounded geometry, actual React DOM
component tests (synthetic Tauri API only) for swap, resize, persistence, F5/F6
correct destination and existing native picker lifecycle. The actual graphical
WebKit/native application, Windows/Linux device behavior and full design have
not been independently accepted. Additional UI details (including delayed hover
preview and context-only paste) remain to be implemented and tested.
