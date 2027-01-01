#!/usr/bin/env python3
"""Install FluxZip's native storage and safe-area integration after tauri android init."""
from pathlib import Path
import shutil
import xml.etree.ElementTree as ET

base = Path(__file__).resolve().parent
main = base.parent / "gen/android/app/src/main"
manifest = main / "AndroidManifest.xml"
if not manifest.is_file():
    raise SystemExit("Run 'npx tauri android init --ci' first.")

android = "{http://schemas.android.com/apk/res/android}"
source = manifest.read_text(encoding="utf-8")
parsed = ET.fromstring(source)
permission = "android.permission.MANAGE_EXTERNAL_STORAGE"
if not any(node.get(android + "name") == permission for node in parsed.findall("uses-permission")):
    pos = source.index("<application")
    source = source[:pos] + f'<uses-permission android:name="{permission}" />\n    ' + source[pos:]
    manifest.write_text(source, encoding="utf-8")
package = main / "java/com/omidos/fluxzip"
package.mkdir(parents=True, exist_ok=True)
for filename in ("StorageAccessPlugin.kt", "MainActivity.kt"):
    shutil.copyfile(base / filename, package / filename)
# Tauri's launcher manifest references @mipmap/ic_launcher. Copy the generated
# legacy density PNGs and adaptive foreground/background/monochrome resources
# into the fresh Android project explicitly, so tauri android init's placeholder
# resources cannot override the release's app artwork.
icons = base.parent / "icons/android"
if icons.is_dir():
    shutil.copytree(icons, main / "res", dirs_exist_ok=True)
    print("FluxZip Android launcher resources installed")
print("FluxZip Android storage and system-bar safe-area integration installed")

# Only transient outgoing copies can be granted to a selected share target.
if 'android:authorities="${applicationId}.outgoing"' not in source:
    at = source.index("</application>")
    provider = '''<provider android:name=".OutgoingProvider" android:authorities="${applicationId}.outgoing"
            android:exported="false" android:grantUriPermissions="true">
            <meta-data android:name="android.support.FILE_PROVIDER_PATHS" android:resource="@xml/fluxzip_share_paths" />
        </provider>
    '''
    source = source[:at] + provider + source[at:]
    manifest.write_text(source, encoding="utf-8")
xml = main / "res/xml"
xml.mkdir(parents=True, exist_ok=True)
(xml / "fluxzip_share_paths.xml").write_text('<paths><cache-path name="outgoing" path="outgoing/" /></paths>', encoding="utf-8")

# Keep package ID and signing continuity while updating the launcher label.
# Older generated manifests may contain a literal label rather than a resource.
if 'android:label="FluxZip"' in source:
    source = source.replace('android:label="FluxZip"', 'android:label="FluxFiles"')
    manifest.write_text(source, encoding="utf-8")
values = main / "res/values/strings.xml"
if values.is_file():
    values.write_text(values.read_text(encoding="utf-8").replace(">FluxZip<", ">FluxFiles<"), encoding="utf-8")
