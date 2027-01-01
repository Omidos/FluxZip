# File manager integration

This proposal extends [the complete Adaptive Engine plan](ADAPTIVE-ENGINE.md). All milestones A through F remain in scope, including the transfer queue, resumable downloads and uploads, cloud providers, streaming workflows, delta transfers, synchronization, verified backups, recovery, nearby sharing and optional CPU/GPU acceleration. Follow the [hardware acceptance matrix](HARDWARE-TEST-1.0.md).

## Desktop changes in this branch

* Right-click one or more files in Browse mode. Copy to… and Move to… open the system folder picker and use the existing transfer confirmation and conflict handling. F5/F6 remain available between panes.
* Create ZIP here uses default compression without a password. Extract to new folder reserves a sibling directory first. Existing names receive a numeric suffix. Keep the advanced actions for passwords, formats and destinations. Failed extraction can leave an empty or partially populated folder. No automatic recursive cleanup.
* Pin a folder already available to your operating system. Paths are saved locally until unpinned. A file operation in a synced folder can trigger the approved client's download or synchronization and a move can remove the synced original. Local success does not confirm a cloud upload.
* Separate desktop file browser appearance preferences from light/dark mode. Windows and macOS presets are initial visual adjustments. The OS shell and associations are unchanged.

## Next slices

1. Make Files an optional start view, remember pane count and tabs per user, support address entry, keyboard shortcuts, accessible context menus, compact details and a resizable preview pane. Use distinct FluxZip branding, native controls where possible and familiar conventions. Offer explicit archive associations through supported OS settings. Test with standard accounts and high DPI.
2. Keep the default application handoff for ordinary files where permitted. Preview PDF, images and bounded UTF-8 text. Add JSON tree with raw fallback, HTML source and isolated offline rendering without scripts or external loads, SQL syntax highlighting without execution and DOCX text extraction with archive limits. Handle legacy DOC separately via approved local readers. No macros. Cap preview bytes, time, rows and memory. Offer clear fallback on unsupported formats.
3. Identify SQLite by header, open a read-only snapshot, list tables and page rows without arbitrary SQL or extensions. Treat SQL/MySQL dumps as text. Use deliberate user-selected IndexedDB exports, never open live browser profiles. A live MySQL connection needs a separate opt-in connector, read-only credentials and approved network access.
4. Support approved OneDrive and Google Drive folders exposed by the OS first. Add offline/placeholder status and explicit download consent where available. Never impersonate the system shell, borrow sessions or bypass access policies. Use provider-approved SSO only when tenant policy and app registration permit it. Surface blocked access. Test offline, revoked, online-only and delayed sync cases.
5. Apply transfer engine milestones to desktop and Android with independent device tests. Gate new providers by actual capabilities. Include conflict, cancellation, read-only paths, duplicate names, multi-select, same folder in both panes, interrupted quick extraction, theme contrast and keyboard checks.

## Focused tests

From apps/desktop, compile with the project's TypeScript compiler and run the assertions using Node in a temporary CommonJS output folder outside the package.

```sh
out=$(mktemp -d)
./node_modules/.bin/tsc --skipLibCheck --target es2022 --module commonjs --strict --outDir "$out" src/components/fileActions.ts
node tests/fileActions.cjs "$out"
```
