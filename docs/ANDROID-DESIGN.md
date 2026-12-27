# Android design review (development, not approved for push)

The Android WebView uses Material 3 semantic color roles/typography, a small top app bar, content-first list rows, action hierarchy, accessible icon targets, full-screen file selection, contextual selection, native-style radio controls, outlined text fields, dialogs, determinate progress, an error state, and a concise result list. Mobile uses 48 CSS-pixel minimum touch targets as a practical dp-equivalent in the Android WebView; device font/display scaling and TalkBack still require physical testing. Android 12+ wallpaper-derived system color roles are read through a native plugin, with safe local light/dark palette fallback. No personal wallpaper content is read.

Official references:
- https://m3.material.io/components/lists/guidelines
- https://m3.material.io/components/app-bars/guidelines
- https://m3.material.io/components/search/guidelines
- https://developer.android.com/design/ui/mobile/guides/foundations/accessibility
- https://developer.android.com/design/ui/mobile/guides/foundations/system-bars

Screens: home, file manager, search, overflow, list/grid, selection, three-step compress wizard, advanced settings, archive contents, extraction destination, progress, result, comparison detail, error, permission, password, settings and dark mode. Capture from the actual local frontend with a mock storage/operation bridge, not screenshots of a physical Android device. User design review is required before pushing this iteration. No changes were made to desktop-specific design or archive engine behavior.

## Second review — exact reference and measurement checks (2026-12-28)

The initial review was not acceptable: the old grid used 72dp tracks for children that could extend past 110dp, and desktop CSS leaked into button widths, typography and color. The revised Android-only implementation uses official Material Symbols (44 vector assets, Apache-2.0), a bundled Google Roboto family (OFL), and Material Color Utilities 0.4.0 generated palette (blue seed #1474ba). Wallpaper-derived native color roles are optional in Settings. Desktop remains on its existing style and Lucide. Reference source downloaded from https://github.com/material-components/material-components-android (commit `3271f491bca411ef2945b1187f0dba2bb32e89d0`); the list geometry image was downloaded directly from https://m3.material.io/components/lists/specs. The app is a Tauri WebView implementation, not a native Jetpack Compose implementation.

| Baseline Material 3 geometry | Earlier render | Revised render (393 CSS px, DPR 2) |
| --- | ---: | ---: |
| Two-line row height 72dp | 72 | 72 |
| Start margin 16dp | 12 | 16 |
| Leading slot 40dp | 42 | 40 (78 fully colored pixels; 80 logical with smoothed edges) |
| Leading-to-content gap 16dp | 12 | 16 |
| Label typography 16sp/24sp | 16/20 | 16/24 |
| Supporting 14sp/20sp | 12/16 | 14/20 |
| Toolbar icon 24dp | variable | 24 |
| Minimum action hit area 48dp | 45.2dp 'Klar' and other failures | 48dp minimum among checked controls |
| Filled button visual height 40dp, touch 48dp | 48/48 | 40/48 (raster: 80/96 physical px) |
| Grid track grows for content | 72dp, entries overflow | 176dp minimum; no observed overflow |

Reproduce the 90 visual captures: build `apps/desktop` with `npm ci && npm run build`, run `tests/capture_android_design.py <directory>` (PySide6 Qt WebEngine, mocked Tauri file/operation data). Set `QT_SCALE_FACTOR=2`, `FLUX_VIEWPORT=393x851`, `360x640`, or `412x915`, `FLUX_STRICT=1`, and a separate `FLUX_PORT` for concurrent runs. `tests/android_geometry.js` logs control bounds, color-independent text/icon intersection, row and toolbar geometry, and FAB/content overlap into JSON. The first design recorded 105 issues across its 23 screens (100 grid child containment failures and five touch-size findings). After adjustments, all 30 distinct captured screens per viewport passed: 90 screenshots, 1,153 fully visible control measurements, zero reported issues in the checked conditions. The captures use simulated storage, archive output, and native colors; actual packaged Android execution, system font scaling, TalkBack and physical GPU/device verification remain outstanding. This is a pre-push review, not a published APK or release.

Additional frontend checks passed: the mocked Android permission/whole-folder/archive-destination flow, the compact browser with 5/8/9 complete visible rows at the three phone sizes (the reserved 80dp bottom area deliberately prevents the FAB from obscuring files), and desktop preview workflows at 1280×800, 800×640, 390×844, and 360×640. The existing compact-browser percentage assertion was replaced with the exact app-bar + breadcrumb + dock dimensions and a no-cover assertion, retaining filename/scroll/selection checks. Frontend TypeScript/Vite production build succeeded. No Android APK or device test is claimed.
