#!/usr/bin/env python3
"""Exercise the Flatpak repack installer using the actual public .deb.
Requires Python 3, PyYAML, ar, tar, sha256sum, dpkg-deb, and optionally
desktop-file-validate. No Flatpak build or runtime is tested here."""
from pathlib import Path
import hashlib
import shutil
import stat
import subprocess
import sys
import tempfile
import xml.etree.ElementTree as ET

import yaml

here = Path(__file__).resolve().parent
repo = here.parents[1]
identifier = "com.omidos.fluxzip"
manifest = yaml.safe_load((here / f"{identifier}.yml").read_text())
assert manifest["id"] == identifier
assert manifest["command"] == "fluxzip-desktop"
assert manifest["runtime"] == "org.gnome.Platform"
assert "--filesystem=host" in manifest["finish-args"]
assert "--filesystem=xdg-run/gvfs" in manifest["finish-args"]
assert "--filesystem=xdg-run/gvfsd" not in manifest["finish-args"]
assert "--share=network" not in manifest["finish-args"]
assert "--device=all" not in manifest["finish-args"]
assert not any("session-bus" in p or "system-bus" in p for p in manifest["finish-args"])
source = manifest["modules"][0]["sources"][0]
pkg = Path(sys.argv[1]).resolve()
assert pkg.is_file(), pkg
assert hashlib.sha256(pkg.read_bytes()).hexdigest() == source["sha256"]
assert subprocess.check_output(["dpkg-deb", "-f", pkg, "Architecture"], text=True).strip() == "amd64"
metainfo = ET.parse(here / f"{identifier}.metainfo.xml")
assert metainfo.findtext("id") == identifier
assert metainfo.findtext("launchable") == f"{identifier}.desktop"
with tempfile.TemporaryDirectory() as work:
    work = Path(work)
    build = work / "sources"
    build.mkdir()
    for entry in manifest["modules"][0]["sources"][1:]:
        shutil.copyfile(here / entry["path"], build / Path(entry["path"]).name)
    app = work / "app"
    subprocess.run(["sh", "install-release.sh", pkg, app], cwd=build, check=True)
    original = work / "deb"
    subprocess.run(["dpkg-deb", "-x", pkg, original], check=True)
    for path in (original / "usr/lib/FluxZip").rglob("*"):
        if path.is_file():
            repacked = app / path.relative_to(original / "usr")
            assert repacked.read_bytes() == path.read_bytes(), repacked
    executable = app / "bin/fluxzip-desktop"
    assert executable.read_bytes() == (original / "usr/bin/fluxzip-desktop").read_bytes()
    assert executable.stat().st_mode & stat.S_IXUSR
    for p in (original / "usr/share/icons/hicolor").glob("*/apps/fluxzip-desktop.png"):
        target = app / "share/icons/hicolor" / p.parent.parent.name / "apps" / f"{identifier}.png"
        assert p.read_bytes() == target.read_bytes(), target
    assert (app / f"share/licenses/{identifier}/LICENSE").read_bytes() == (repo / "LICENSE").read_bytes()
    if shutil.which("desktop-file-validate"):
        subprocess.run(["desktop-file-validate", app / f"share/applications/{identifier}.desktop"], check=True)
    bad = work / "invalid.deb"
    bad.write_bytes(b"invalid")
    result = subprocess.run(["sh", "install-release.sh", bad, work / "bad-app"], cwd=build)
    assert result.returncode != 0 and not (work / "bad-app").exists(), "Corrupt .deb accepted"
print("PASS: real released .deb SHA-256, amd64, Tauri layout, archive sidecar, icons, licenses, metadata, corrupt-package rejection.")
