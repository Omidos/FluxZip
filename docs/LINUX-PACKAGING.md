# Linux distribution preparation (v1.0 roadmap)

**Status:** [v0.5.0](https://github.com/Omidos/FluxZip/releases/tag/v0.5.0) amd64 Debian package and portable build are published. The installed optimized Debian package passed both X11 and Wayland GUI checks in [final CI](https://github.com/Omidos/FluxZip/actions/runs/52271734399). Published SHA-256 for the .deb: `b874bed02f7d53acca2e9fe1f18d3cdd7c21749835eeb7e3a0a4d0d19a2aa52b`. Historical v0.4.1 analysis below is retained for comparison.
The Flatpak manifest is an **unpublished local-build prototype**, not a
finished package, a Flathub acceptance, or a claim that the current roadmap
work is in the old binary. Native Wild OS runtime tests are outstanding.

## Existing Debian package and actual layout

The package downloaded during the earlier preparation from the public [v0.4.1 release](https://github.com/Omidos/FluxZip/releases/tag/v0.4.1)
on 28 December 2026 was `FluxZip_0.4.1_amd64.deb` (7,445,892 bytes).
Its SHA-256 matches the published `SHA256SUMS.txt`:

```
487c8eabef6a13baba30ce8293b8c95318555e22e3a41f9e0fadc452b3b1ab6e
```

`dpkg-deb -I` and `dpkg-deb -c` confirmed:

- Package `flux-zip`, version `0.4.1`, architecture `amd64`, installed size
  20,062 KiB; Debian control dependencies `libwebkit2gtk-4.1-0, libgtk-3-0`.
- Launcher `/usr/share/applications/FluxZip.desktop`, executable
  `/usr/bin/fluxzip-desktop`, icon files under
  `/usr/share/icons/hicolor/{32x32,128x128,256x256@2,512x512}/apps/fluxzip-desktop.png`.
- Embedded companion binary and notices:
  `/usr/lib/FluxZip/7zip/{7zz,License.txt,readme.txt,SOURCE.txt}`.
- Tauri asset plugin: `/usr/lib/FluxZip/gstreamer-1.0/libgsttauriasset.so`.
- ELF symbol inspection: highest referenced glibc symbol version in desktop
  executable is `GLIBC_2.39`. Therefore the current binary cannot simply be
  advertised for an older Debian/Ubuntu distribution without testing, even
  if its package manager satisfies the two declared dependencies.

### Debian deliverable checklist

1. Build on a Linux environment compatible with the **oldest supported**
   target OS, not merely the newest CI runner. Confirm Wild OS's actual OS
   version and WebKitGTK availability (including package-name transitions).
   Prefer the existing Tauri 2 packaging workflow:
   ```sh
   # On a supported amd64 Linux build machine with Tauri build prerequisites.
   cd apps/desktop
   npm ci
   python3 ../../scripts/prepare-7zip.py
   npx tauri build --config src-tauri/tauri-sidecar.json --bundles deb -- --locked
   ```
   The script provisions the version-pinned official 7-Zip companion, not
   an end-user dependency. On ARM64 use a genuine ARM64 build and archive
   binary, never the existing amd64 .deb.
2. Keep the existing Debian package name `flux-zip`, version upgrade
   semantics, binary/resource paths, and Tauri identifier
   `com.omidos.fluxzip`. Audit GTK/WebKitGTK/GStreamer and glibc dependencies
   via `readelf -d`, `readelf --version-info`, `dpkg-deb -I` and package
   metadata; use `dpkg-shlibdeps` in the target distro when available.
   Resolve missing dependencies before publication; do not copy host
   system libraries into the app.
3. Validate `dpkg-deb -c package.deb`, file modes, desktop entry, icons and
   included license texts; run `lintian package.deb` when available.
   The published v0.4.1 package has no AppStream/MIME metadata. The
   v0.5 candidate includes a [Debian launcher template](../apps/desktop/src-tauri/linux/fluxzip.desktop.hbs)
   for ZIP, 7z and TAR.ZST and a [package checker](../scripts/check-deb.py).
   This is gated by actual package and installed Open With tests on X11
   and Wayland. AppStream/store integration remains a roadmap task.
4. In a disposable clean VM, install old version followed by new with
   `sudo apt install ./package.deb` (system package installation only).
   Verify executable/desktop launch and permissions as a regular user
   without sudo. Test installed GUI on X11 and Wayland, select files with
   spaces/Unicode, nested paths and removable disks, open archive, ZIP/7z/
   TAR.ZST, cancel, collision handling, extraction integrity, rename/delete,
   and opening output folders. Ensure no external archiver is installed.
5. On the actual Wild OS version targeted for store delivery, confirm
   dependency install, GUI, DPI, theme, hardware-accelerated rendering and
   normal-user access to Download and plugged-in drives; run offline.
   Record distro, architecture, desktop session, app build and results.
6. Verify new package SHA-256, final release assets and existing CI
   provenance. Publish only after successful native tests. A .deb is a
   normal distribution package; it does not make FluxZip independent of
   OS libraries or grant permissions to files owned by another user.

## Local Flatpak prototype

[Manifest](../packaging/flatpak/com.omidos.fluxzip.yml) uses app ID
`com.omidos.fluxzip` and GNOME runtime/SDK branch `50`, a maintained GNOME
series as of this preparation. GNOME 50's upstream build metadata explicitly
contains [WebKitGTK 4.1 (GTK 3)](https://gitlab.gnome.org/GNOME/gnome-build-meta/-/raw/gnome-50/elements/sdk/webkit2gtk-4.1.bst).
See the [GNOME release calendar](https://release.gnome.org/calendar/) and
[Flatpak runtime guidance](https://docs.flathub.org/docs/for-app-authors/runtimes).
The live Flathub x86_64 OSTree [Platform ref](https://dl.flathub.org/repo/refs/heads/runtime/org.gnome.Platform/x86_64/50) and [SDK ref](https://dl.flathub.org/repo/refs/heads/runtime/org.gnome.Sdk/x86_64/50) both resolved on 28 December 2026. Branch 50 is currently old-stable; for a final release review branch 51 and migrate after testing. Confirm runtime ABI with the actual builder, and do **not** disable WebKit's sandbox to make it start.

The initial repack module downloads the published immutable amd64 .deb by
pinned SHA-256. It extracts the package (no package installation or Debian
maintainer scripts) and maps the GUI to
`/app/bin/fluxzip-desktop`, resources to
`/app/lib/FluxZip/{7zip,gstreamer-1.0}`, app-ID-named icons, desktop
file and metainfo to their appropriate `/app/share` subdirectories,
and notices to `/app/share/licenses/com.omidos.fluxzip`.
Tauri's Linux resource resolution checks the executable-relative
`../lib/{productName}` directory, which preserves the bundled 7-Zip lookup.

No `--share=network`, unrestricted D-Bus or `--device=all` permission
is requested. Wayland/X11 fallback, IPC and GPU access support the GTK/WebKit
GUI. The prototype deliberately grants `--filesystem=host` because
FluxZip's file manager lists/manipulates actual user-selected directories
and nested archive trees, including removable-drive mounts such as
`/media` and `/run/media`. This is broad access, not root access. Explain
it in any submission and assess a narrowed portal-based alternative before
public distribution. See [Flatpak sandbox permissions](https://docs.flatpak.org/en/latest/sandbox-permissions.html).
Explicit `--filesystem=xdg-run/gvfs` exposes host GVfs FUSE-mounted paths, typically under `/run/user/$UID/gvfs`, to the app's native-path backend. This does **not** implement direct GIO URI (`smb://`, `sftp://`, etc.) support or guarantee that a remote share remains available offline. The host must mount it first. GIO remote URI support would require a separately implemented and tested GIO backend and only then the appropriate narrowly scoped `--talk-name=org.gtk.vfs.*` and `--filesystem=xdg-run/gvfsd` grants; neither is granted by this prototype.
There is no need for USB raw-device access or permission to mount drives; the host handles mounting.

### Local build commands (not yet run in this environment)

On a Linux host with Flatpak and flatpak-builder installed, as a normal user:

```sh
flatpak remote-add --user --if-not-exists flathub https://flathub.org/repo/flathub.flatpakrepo
flatpak install --user flathub org.gnome.Platform//50 org.gnome.Sdk//50
flatpak remote-info --user flathub org.gnome.Platform//50
flatpak-builder --user --arch=x86_64 --force-clean --install-deps-from=flathub --install build-flatpak packaging/flatpak/com.omidos.fluxzip.yml
flatpak run --user com.omidos.fluxzip
flatpak info --user --show-permissions com.omidos.fluxzip
```

The first build needs internet for the SDK and pinned source; the runtime
application is intentionally offline. Confirm library and sidecar resolution
inside the sandbox with:

```sh
flatpak run --command=sh com.omidos.fluxzip -c 'ldd /app/bin/fluxzip-desktop; /app/lib/FluxZip/7zip/7zz | head'
```

Repeat clean native-GUI workflow tests above in Flatpak, including with no
host-installed external 7-Zip and both X11 and Wayland sessions. Confirm
drag-and-drop and native document-picker paths, home directories, mounted
external media and already-mounted GVfs FUSE paths, inaccessible directories, output-folder opening, archive
integrity, offline operation, desktop entry/icon at a real desktop, and
whether reduced permissions still work with the portal. Do not ignore
unresolved libraries. If a binary is incompatible with the runtime, rebuild
from source against the runtime SDK, not by sharing host libraries.

For an offline, shareable prototype bundle after successful tests, build
with `--repo=local-repo`, then use
`flatpak build-bundle local-repo FluxZip-x86_64.flatpak com.omidos.fluxzip`;
the appropriate runtime must still be present on the receiving computer.

### Before Flathub/store submission

- Confirm ownership or an accepted application-ID verification pathway for
  `com.omidos.fluxzip`; preserve the existing Tauri application identifier.
  Follow [Flathub requirements](https://docs.flathub.org/docs/for-app-authors/requirements);
  do not infer acceptance from the existence of a template.
- Prefer reproducible offline source build against the current SDK. Pin a
  release source commit, Cargo dependency sources, npm dependency archives,
  Rust/Node SDK extensions compatible with the runtime, and native
  dependencies. Use offline dependency manifests and lockfiles, including
  checksummed 7-Zip companion source/binary. No network during the build
  commands. If distributing a repackaged binary, disclose this to Flathub,
  justify it against their current source-build guidance, and update the
  pinned URL, hash, release info and script together for each version.
- Copy any relative repository license sources into the actual submission
  repo and adjust their manifest paths, keeping source license texts and
  sidecar notices. Review redistributed dependency licensing.
- AppStream and desktop templates are present. Validate with
  `appstreamcli validate --no-net packaging/flatpak/com.omidos.fluxzip.metainfo.xml`,
  `desktop-file-validate packaging/flatpak/com.omidos.fluxzip.desktop`,
  and Flathub's [metadata linter](https://docs.flathub.org/docs/for-app-authors/metainfo-guidelines).
  Capture real installed Flatpak screenshots and add them to the MetaInfo;
  no simulated screenshot is claimed as a tested store screenshot.
- Current v0.4.1 Tauri frontend accepts drag-and-drop and opens an archive
  after selection but does not implement startup archive-path arguments.
  [MIME-ASSOCIATIONS.txt](../packaging/flatpak/MIME-ASSOCIATIONS.txt) is
  intentionally **not installed**. Implement safe Open With handling, then
  run single/multiple launch, spaces/Unicode and document-portal tests;
  only then add the desktop MIME declaration and AppStream claims.
- Request user approval before any external store submission. Confirm
  whether Wild OS uses Flathub or Debian in the targeted version and follow
  the store's actual onboarding workflow.

### What has been verified here

For v0.5.0 development, a real debug amd64 Debian package was produced from a saved candidate snapshot. The package check passed version, dependency metadata, executable modes, included 7-Zip companion/license notices, and desktop file/MIME validation; the extracted executable had no unresolved shared libraries in the development sysroot. No native package installation or desktop session was claimed. The matching optimized v0.5.0 release artifact subsequently passed both CI installation and X11/Wayland regression tests.


- Public .deb downloaded and release SHA-256 verified; actual package
  metadata, layout, ELF dependencies and glibc symbol version inspected.
- Repack install script run against **that actual .deb** into a temporary
  fake `/app` tree; the executable and all bundled resource files match
  byte-for-byte, icons are correctly renamed, notices preserved, installed
  7-Zip executable reports 26.06 on the Linux host, desktop entry passes
  desktop-file-validate. Negative test rejects a corrupted package.
- Repeat with:
  `python3 packaging/flatpak/check-repack.py /path/to/FluxZip_0.4.1_amd64.deb`
  (requires PyYAML and standard Debian/binutils tools).
- Live GNOME runtime/SDK branch 50 refs were verified, but Flatpak/flatpak-builder, appstreamcli and lintian are unavailable in this
  environment. No actual Flatpak bundle, Flatpak native GUI, Wild OS
  installation, store submission or new release has been verified here.
