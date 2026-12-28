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
