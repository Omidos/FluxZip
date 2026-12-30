# Actual product screenshot policy

The homepage and README must represent the version users can download, not a mockup, a future design or a browser render with a simulated platform/file bridge.

- Record release tag, exact package filename, published package SHA-256, runtime platform/display environment, and capture date for each image.
- Run the actual distributed program with disposable sample files, not personal data. Do not edit the depicted interface or add functionality to the captured image.
- Capture the real Start page, file manager and compression workflow where possible. Describe the actual environment; a VM/test display is not a physical hardware test.
- Never mix screenshots from a development branch with a published release's gallery. Label historical development renders explicitly outside the product presentation.
- When a platform has no real verified image, leave it without a screenshot and state the gap. A build or simulated bridge test is not a runtime screenshot.
- Update the gallery, version labels and release notes together, verify visually on mobile and desktop, and keep evidence in this document.

## v0.5.1

Earlier gallery images in `docs/assets/v05-*`, `v051-*` and `android-*` were development UI renders with example files and a simulated platform or file bridge, as already documented in `TESTING.md`. They are preserved for historical reference but not presented as current released-product screenshots.

### Verified native Linux captures — 30 December 2026

- Release: `v0.5.1`, source recorded in release documentation `89868383829c5f753677b4bc2a4d100a363c9e84`.
- Published artifact: [FluxZip_0.5.1_amd64.deb](https://github.com/Omidos/FluxZip/releases/download/v0.5.1/FluxZip_0.5.1_amd64.deb).
- SHA-256 verified against the [published SHA256SUMS](https://github.com/Omidos/FluxZip/releases/download/v0.5.1/SHA256SUMS.txt): `ece116c2028a1dd1df7502b9930d878232361980d21049f748eb5fefa465cd8d`. Package metadata: `flux-zip` version `0.5.1`.
- Environment: Debian 13.7 test VM, X11 virtual display, GTK/WebKit native runtime, English/light theme. Extracted the exact published .deb and launched its native executable with a disposable synthetic home at `/tmp/fluxzip-demo`. No system installation was performed. Window chrome is not included; it depends on the desktop environment.
- Start and Files captured at 1280 × 780, opening **My files** in the actual GUI. Selected the synthetic 42-byte notes.txt file, clicked the current lower-right Compress action, reviewed the archive and clicked Compress now. The native app created notes.zip (174 bytes incl. ZIP overhead). Python zipfile verified integrity and extracted member bytes matched input. This is a functional proof only, not a benchmark. All captures use test data; no personal data or app modifications, mock bridge, UI edits or generated imagery. WebP conversions preserve the captured JPEG content.

| Image | Observed view | SHA-256 |
| --- | --- | --- |
| [v051-linux-native-start.webp](assets/v051-linux-native-start.webp) | Actual Start screen | `08afa9b81a4db632342c9c354768d98ce2d41fe8d3fbf7b110511075f1f24777` |
| [v051-linux-native-files.webp](assets/v051-linux-native-files.webp) | Actual file manager, compression action at lower right | `d063967b56d3e276e02047ed263dc9540a61336897a17200d760dee2af4b623e` |
| [v051-linux-native-compress.webp](assets/v051-linux-native-compress.webp) | Actual compression review | `bda859efcb6f33d0b4a2b376e6eecdcb958a14c636532394debaee69fd9fb985` |
| [v051-linux-native-result.webp](assets/v051-linux-native-result.webp) | Actual finished compression, small test input; not marketing or benchmark data | `09c09d667c12ae410a0943507a6f276bf53523035f82183181a36807a4a935b3` |

This is a runtime visual capture, not a physical-hardware performance test. Actual Windows, macOS and Android screenshots are pending, so their rendered previews are withheld. See the [verification matrix](TESTING.md) for additional test status.
