# Kodsignering & Antivirus-förtroende (Windows)

FluxZip undviker vanliga orsaker till falsklarm. Ingen garanti ges för att antivirusprogram eller Windows Defender aldrig visar en varning:

## Vad som redan är inbyggt
1. **Ingen packer/UPX:** Binärerna komprimeras aldrig med UPX eller andra obfuscators som ofta triggar heuristiska antiviruslarm.
2. **Komplett Windows PE-metadata:** Produktnamn, utgivare (`Omidos`), version, beskrivning och copyright bäddas in i EXE/installerare via `tauri.conf.json`. `strip = "none"` behålls i Tauri release-profilen.
3. **Användarinstallation (ingen admin / UAC):** NSIS-installeraren använder `installMode: "currentUser"`, vilket installerar FluxZip i `%LOCALAPPDATA%\FluxZip` utan att begära administratörsrättigheter.
4. **Dold konsol för `7z` (`CREATE_NO_WINDOW`):** När 7-Zip körs från GUI:t öppnas inga blinkande kommandofönster.
5. **Verifierbara byggen:** GitHub Actions publicerar `SHA256SUMS.txt` och kryptografiska **Build Provenance Attestations** (`actions/attest-build-provenance`).

## Så aktiverar du äkta Windows-kodsignering (kan bidra till SmartScreen-förtroende)

Eftersom **Omidos/FluxZip** är ett publikt open source-repo har du tre bra alternativ:

### Alternativ A: SignPath Foundation (Gratis för open source)
1. Ansök på [signpath.io](https://signpath.io) om ett gratis open source-certifikat för `github.com/Omidos/FluxZip`.
2. Koppla deras GitHub Action till `.github/workflows/ci.yml` vid taggade releaser.

### Alternativ B: Azure Trusted Signing (Låg månadskostnad, Microsoft-betrott)
1. Skapa ett *Trusted Signing Account* i Azure.
2. Lägg till Azure-nycklar som GitHub Secrets och signera `fluxzip.exe` och NSIS-installeraren i `build-windows`-jobbet.

### Alternativ C: Eget OV/EV `.pfx`-certifikat via GitHub Secrets
Lägg till dessa secrets i GitHub → **Settings → Secrets and variables → Actions**:
- `WINDOWS_CERTIFICATE`: base64-kodad `.pfx`-fil
- `WINDOWS_CERTIFICATE_PASSWORD`: lösenordet till `.pfx`-filen

GitHub Actions-flödet (`.github/workflows/ci.yml`) känner automatiskt av om dessa secrets finns och signerar då både `fluxzip.exe` och `FluxZip_*_x64-setup.exe` med `signtool` + RFC 3161-tidsstämpel.

## Om Windows Defender flaggar en helt ny osignerad version
Skicka in den rena filen till [Microsoft Defender Security Intelligence](https://www.microsoft.com/en-us/wdsi/filesubmission) som *"Software developer → Incorrectly detected"*. Invänta Microsofts analys; någon viss svarstid kan inte garanteras.

---

# English Summary

FluxZip avoids common AV false-positive triggers (no UPX/packers, full Windows PE metadata, per-user `currentUser` NSIS installer with no UAC elevation, `CREATE_NO_WINDOW` when invoking `7z`, `SHA256SUMS.txt`, and GitHub Build Provenance Attestations).

Authenticode signing can help establish publisher trust, but does not guarantee that SmartScreen will suppress warnings. Signing options include:
- **SignPath Foundation** (free for public open-source repos)
- **Azure Trusted Signing**
- **Standard OV/EV `.pfx` certificate** configured via `WINDOWS_CERTIFICATE` (base64) and `WINDOWS_CERTIFICATE_PASSWORD` repository secrets — `.github/workflows/ci.yml` will automatically sign the CLI and NSIS installer when present.

# Android – one persistent signing key

Versions through 0.3.0 were signed with a disposable key for each CI run. A new
certificate cannot update an already installed app signed by a different key.
Back up any app-private data before the one-time uninstall/reinstall if Android
rejects the update. Shared Download files should not be removed during app
uninstallation. Thereafter keep the same certificate and increasing versionCode.

Create and securely back up one keystore (alias `fluxzip`, same key/store
password), using a strong password. Store it privately; **never commit the
keystore or password**. In the authenticated GitHub CLI on a trusted machine:

```sh
# Run only once if there is no existing key. This prompts for a strong password.
keytool -genkeypair -keystore fluxzip.jks -alias fluxzip -keyalg RSA -keysize 3072 -validity 10000 -dname 'CN=FluxZip, O=Omidos, C=SE'
# Use the existing key for every subsequent build.
base64 -w0 fluxzip.jks | gh secret set ANDROID_KEYSTORE_B64 --repo Omidos/FluxZip
gh secret set ANDROID_KEYSTORE_PASSWORD --repo Omidos/FluxZip
```

The CI build signs only with those persistent secrets. Without them it produces
an explicitly unsigned test artifact; GitHub Release will not publish it.
The signing certificate SHA-256 printed by `apksigner verify --print-certs`
should stay constant across releases. Do not upload if it changes unexpectedly.

The repository workflow pins the public SHA-256 fingerprint of the permanent Android signing certificate. A change to this certificate causes signing validation to fail; do not generate a replacement silently.


# macOS: ad-hoc signing and Gatekeeper

The CI DMG uses ad-hoc signing unless a properly configured Developer ID and
notarization workflow is introduced. Ad-hoc signing establishes code integrity,
not a trusted publisher identity. Before installing, verify the release SHA-256
and provenance. Open the downloaded DMG and drag FluxZip to Applications. If
Gatekeeper blocks this known, verified package, inspect the reason and follow
Apple’s [official guidance](https://support.apple.com/en-us/102445) for a
per-application exception when appropriate. Do not disable Gatekeeper globally
or remove quarantine recursively. Record the observed prompt and result in the
hardware test matrix; this guide is not evidence that a specific macOS machine
has accepted the package.
