# Kodsignering & Antivirus-förtroende (Windows)

FluxZip är byggt för att **inte** utlösa falsklarm hos antivirusprogram eller Windows Defender:

## Vad som redan är inbyggt
1. **Ingen packer/UPX:** Binärerna komprimeras aldrig med UPX eller andra obfuscators som ofta triggar heuristiska antiviruslarm.
2. **Komplett Windows PE-metadata:** Produktnamn, utgivare (`Omidos`), version, beskrivning och copyright bäddas in i EXE/installerare via `tauri.conf.json`. `strip = "none"` behålls i Tauri release-profilen.
3. **Användarinstallation (ingen admin / UAC):** NSIS-installeraren använder `installMode: "currentUser"`, vilket installerar FluxZip i `%LOCALAPPDATA%\FluxZip` utan att begära administratörsrättigheter.
4. **Dold konsol för `7z` (`CREATE_NO_WINDOW`):** När 7-Zip körs från GUI:t öppnas inga blinkande kommandofönster.
5. **Verifierbara byggen:** GitHub Actions publicerar `SHA256SUMS.txt` och kryptografiska **Build Provenance Attestations** (`actions/attest-build-provenance`).

## Så aktiverar du äkta Windows-kodsignering (tar bort SmartScreen-varning)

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
Skicka in den rena filen till [Microsoft Defender Security Intelligence](https://www.microsoft.com/en-us/wdsi/filesubmission) som *"Software developer → Incorrectly detected"*. Microsoft brukar uppdatera definitionerna inom 1–2 dygn.

---

# English Summary

FluxZip avoids common AV false-positive triggers (no UPX/packers, full Windows PE metadata, per-user `currentUser` NSIS installer with no UAC elevation, `CREATE_NO_WINDOW` when invoking `7z`, `SHA256SUMS.txt`, and GitHub Build Provenance Attestations).

To eliminate Windows SmartScreen warnings on first launch, add a code-signing certificate via:
- **SignPath Foundation** (free for public open-source repos)
- **Azure Trusted Signing**
- **Standard OV/EV `.pfx` certificate** configured via `WINDOWS_CERTIFICATE` (base64) and `WINDOWS_CERTIFICATE_PASSWORD` repository secrets — `.github/workflows/ci.yml` will automatically sign the CLI and NSIS installer when present.
