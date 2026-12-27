#!/usr/bin/env python3
"""Install FluxZip's native storage integration after tauri android init."""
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
target = main / "java/com/omidos/fluxzip/StorageAccessPlugin.kt"
target.parent.mkdir(parents=True, exist_ok=True)
shutil.copyfile(base / "StorageAccessPlugin.kt", target)
print("FluxZip Android storage integration installed")
