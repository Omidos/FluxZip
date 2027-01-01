"""Verify the Android initialization step installs both Kotlin sources and
preserves the original manifest (safe to repeat after fresh Tauri generation).
This fixture is not an Android SDK compilation or hardware test.
"""
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import xml.etree.ElementTree as ET

source = Path(__file__).resolve().parents[1] / "src-tauri/android-support"
with tempfile.TemporaryDirectory() as tmp:
    base = Path(tmp)
    support = base / "android-support"
    shutil.copytree(source, support)
    main = base / "gen/android/app/src/main"
    package = main / "java/com/omidos/fluxzip"
    package.mkdir(parents=True)
    (package / "MainActivity.kt").write_text("class MainActivity : TauriActivity() {}")
    manifest = main / "AndroidManifest.xml"
    manifest.write_text("""<manifest xmlns:android="http://schemas.android.com/apk/res/android">
    <uses-permission android:name="android.permission.INTERNET" />
    <application android:label="FluxZip"><activity android:name=".MainActivity" /></application>
</manifest>""")
    # Simulate the paths produced by the real Tauri CLI icon command.
    icons = base / "icons/android"
    resources = {
        "mipmap-anydpi-v26/ic_launcher.xml": b"<adaptive-icon />",
        "mipmap-mdpi/ic_launcher.png": b"legacy",
        "mipmap-mdpi/ic_launcher_foreground.png": b"foreground",
        "mipmap-mdpi/ic_launcher_background.png": b"background",
        "mipmap-mdpi/ic_launcher_monochrome.png": b"monochrome",
    }
    for path, data in resources.items():
        dest = icons / path
        dest.parent.mkdir(parents=True, exist_ok=True)
        dest.write_bytes(data)
    for run in range(2):
        subprocess.run([sys.executable, support / "prepare.py"], check=True)
        for name in ("StorageAccessPlugin.kt", "MainActivity.kt"):
            assert (package / name).read_bytes() == (source / name).read_bytes(), name
        for name, data in resources.items():
            assert (main / "res" / name).read_bytes() == data, name
        doc = ET.parse(manifest).getroot()
        key = "{http://schemas.android.com/apk/res/android}name"
        assert [node.get(key) for node in doc.findall("uses-permission")] == [
            "android.permission.INTERNET", "android.permission.MANAGE_EXTERNAL_STORAGE"
        ]
        assert doc.find("application/activity").get(key) == ".MainActivity"
        assert doc.find("application").get("{http://schemas.android.com/apk/res/android}label") == "FluxFiles"
    print("PASS Android initialization: actual activity replacement, storage plugin, idempotent permission.")
