"""Verify the Android initialization step installs both Kotlin sources and
preserves the original manifest (safe to repeat after fresh Tauri generation).
This fixture is not an Android SDK compilation or hardware test.
"""
from pathlib import Path
import json
import shutil
import subprocess
import sys
import tempfile
import xml.etree.ElementTree as ET

desktop = Path(__file__).resolve().parents[1]
source = desktop / "src-tauri/android-support"
# Display branding is deliberately separate from package/installer identity.
config = json.loads((desktop / "src-tauri/tauri.conf.json").read_text(encoding="utf-8"))
assert config["productName"] == "FluxZip"
assert config["identifier"] == "com.omidos.fluxzip"
assert config["app"]["windows"][0]["title"] == "FluxFiles"
assert config["bundle"]["windows"]["nsis"]["installMode"] == "currentUser"
assert "Name=FluxFiles" in (desktop / "src-tauri/linux/fluxzip.desktop.hbs").read_text(encoding="utf-8")
assert "StartupWMClass=fluxzip-desktop" in (desktop / "src-tauri/linux/fluxzip.desktop.hbs").read_text(encoding="utf-8")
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
    values = main / "res/values/strings.xml"
    values.parent.mkdir(parents=True)
    values.write_text('<resources><string name="app_name">FluxZip</string><string name="package_name">com.omidos.fluxzip</string></resources>')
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
        strings = {n.get("name"): n.text for n in ET.parse(values).getroot().findall("string")}
        assert strings == {"app_name": "FluxFiles", "package_name": "com.omidos.fluxzip"}
        provider = doc.find("application/provider")
        ns = "{http://schemas.android.com/apk/res/android}"
        assert provider.get(ns + "name") == ".OutgoingProvider"
        assert provider.get(ns + "authorities") == "${applicationId}.outgoing"
        assert provider.get(ns + "exported") == "false"
        assert provider.get(ns + "grantUriPermissions") == "true"
        metadata = provider.find("meta-data")
        assert metadata.get(ns + "resource") == "@xml/fluxzip_share_paths"
        cache_path = ET.parse(main / "res/xml/fluxzip_share_paths.xml").getroot().find("cache-path")
        assert cache_path.attrib == {"name": "outgoing", "path": "outgoing/"}
        plugin = (package / "StorageAccessPlugin.kt").read_text(encoding="utf-8")
        for required in (
            "package com.omidos.fluxzip",
            'java.io.File(activity.cacheDir, "outgoing").canonicalFile',
            'require(file.parentFile?.parentFile == root && file.isFile)',
            'FileProvider.getUriForFile(activity, activity.packageName + ".outgoing", file)',
            'putExtra(Intent.EXTRA_STREAM, uri)',
            'ClipData.newRawUri("FluxFiles", uri)',
            'addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)',
        ):
            assert required in plugin, required
        assert "FLAG_GRANT_WRITE_URI_PERMISSION" not in plugin
    print("PASS Android initialization: actual activity replacement, display labels, stable package/provider/cache and read-only URI grant, idempotent permission.")
