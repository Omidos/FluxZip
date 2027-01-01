# FluxFiles desktop and mobile integration

FluxFiles is the display name. Keep the existing repository, application identifier, signing identity, update URLs and installer product key during this transition. Test upgrades from FluxZip before renaming any installer or bundle. See [file manager integration](FILE-MANAGER.md) and [transfer engine](ADAPTIVE-ENGINE.md).

## Installation contract

Normal installation and operation must work as a standard user. Windows uses currentUser NSIS. Verify clean install, upgrade, WebView runtime availability and uninstall with a standard account. Offer the portable archive for Linux and test extraction into a user-owned folder on supported distributions. A deb can require system installation. Test macOS under ~/Applications and Android as a normal app. No privileged helpers, kernel modules, services, policy workarounds, driver installs or mandatory hypervisor changes. Report missing capabilities and keep ordinary file handling available.

## Branch implementation and manual checks

* Desktop ZIP mount is a session bookmark in the file manager, registered only after the archive index succeeds. Open, browse, preview, close, reopen and eject. Reindex when reopened, never retain a password. Check cancellation, damaged ZIP, archive replacement and duplicate labels. No system mount, editing or drive letter. Closing Files clears these mounts.
* ISO extraction uses the existing archive route where supported. Test a known ISO with and without the optional format backend. Windows and macOS request a read-only system mount after confirmation. Eject through the OS. Respect policy denials. Verify cancellation, unsupported images and read-only state on standard accounts.
* Boot trusted x86 ISO images only. The optional QEMU action requires an existing approved binary in a supported location. It uses TCG, 2 GiB RAM, two virtual CPUs, a raw read-only virtual CD, no virtual hard disk and no guest network adapter. No persistent install. Verify on a bootable x86 image, a nonbootable ISO and a filename with spaces and commas. Check QEMU version and host policy. Do not treat emulation as a security boundary. KVM, WHPX, HVF and existing VirtualBox integration are future options only where already usable without elevation.
* Android Share stages one file up to 512 MiB in a private cache and uses a read grant with ACTION_SEND. Android decides the available targets, including LocalSend if installed and compatible. Copies over 24 hours old are pruned on the next launch. Test an SAF file, a local archive, cancellation, cache pressure and missing targets. The chooser opening does not confirm delivery.

## Remaining work

* Implement direct LocalSend protocol v2 send and receive interoperability, explicit peer approval, HTTPS, PIN support, cancellation, filename validation and collision handling. No automatic firewall changes. Test against unmodified clients on multiple platforms. Add Android multi-share and incoming shares, iOS share sheet and share extension in an iOS target.
* Support FTP and explicit FTPS with clear warnings for plaintext, SFTP, WebDAV over HTTPS and SMB2/3 using approved OS sessions where available. Never downgrade automatically or request administrator credentials.
* Present documents from a local read-only renderer with macros and external resource loading disabled. Start with PDF and images, then PPTX slides, DOCX pages and XLSX print areas or user-selected sheets. Support legacy Office formats through approved local converters. Show a preview, disclose layout limitations and let the user choose the exact display and pages. Do not send hidden sheets, notes or unrelated windows.
* Use a dedicated presentation window for wired displays, AirPlay and Miracast through supported OS controls. For Google Cast, render compatible media locally, provide an explicitly started short-lived receiver session and stop serving when disconnected. Never expose a whole directory. Test separate presenter controls, stop/blank, offline behavior and blocked networks. Do not claim direct native Office playback, animations or universal projector support.
