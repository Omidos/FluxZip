"""Synthetic DEB acceptance/negative probes, using actual prepared notice bytes."""
from pathlib import Path
import json
import shutil
import subprocess
import sys
import tempfile

ROOT = Path(__file__).resolve().parents[4]
sys.path.insert(0, str(ROOT / "scripts"))
import pdf_worker_notices as notices


def require_failure(action, expected):
    try:
        action()
    except (ValueError, FileNotFoundError) as error:
        if expected not in str(error):
            raise AssertionError(f"Wrong failure: {error}") from error
    else:
        raise AssertionError("Expected notice verification failure")


def make_deb(parent, name, files, duplicate=False):
    package = parent / name
    control = package / "DEBIAN"
    resource = package / "usr/lib/FluxZip/pdf-worker-notices"
    control.mkdir(parents=True)
    resource.mkdir(parents=True)
    (control / "control").write_text("Package: fluxpdf-notice-fixture\nVersion: 1.0\nArchitecture: all\nMaintainer: Synthetic fixture <test@example.invalid>\nDescription: Synthetic license bundle verification\n")
    for key, data in files.items():
        (resource / key).write_bytes(data)
    if duplicate:
        second = package / "usr/share/fluxfiles/pdf-worker-notices"
        shutil.copytree(resource, second)
    deb = parent / f"{name}.deb"
    subprocess.run(["dpkg-deb", "--build", "--root-owner-group", str(package), str(deb)], check=True)
    return deb


def main():
    bundle = notices.checked_bundle(ROOT)
    info = json.loads(bundle["BUILD-INFO.json"])
    assert info["package_count"] == 58
    assert len(info["packages"]) == 58
    assert sum(len(p["included_files"]) for p in info["packages"]) == 126
    assert all(p["included_files"] for p in info["packages"])
    assert "alloc-stdlib" in {p["name"] for p in info["packages"]}
    text = bundle["PDF-WORKER-NOTICES.txt"]
    assert b"Copyright (c) 2016 Dropbox, Inc." in text
    assert b"Copyright 2013 Google Inc." in text
    assert b"Copyright (c) 2009, 2010, 2013-2016 by the Brotli Authors." in text
    assert b"WHATWG" in text and b"Unicode" in text
    with tempfile.TemporaryDirectory() as temporary:
        base = Path(temporary)
        notices.verify_deb(ROOT, make_deb(base, "valid", bundle))
        incomplete = dict(bundle)
        incomplete.pop("BUILD-INFO.json")
        require_failure(lambda: notices.verify_deb(ROOT, make_deb(base, "missing", incomplete)), "missing")
        tampered = dict(bundle)
        raw = tampered["PDF-WORKER-NOTICES.txt"]
        tampered["PDF-WORKER-NOTICES.txt"] = bytes([raw[0] ^ 1]) + raw[1:]
        require_failure(lambda: notices.verify_deb(ROOT, make_deb(base, "tampered", tampered)), "differs")
        require_failure(lambda: notices.verify_deb(ROOT, make_deb(base, "duplicate", bundle, duplicate=True)), "Unexpected")
        changed = base / notices.WORKER
        changed.mkdir(parents=True)
        shutil.copyfile(ROOT / notices.WORKER / "license-audit.json", changed / "license-audit.json")
        (changed / "Cargo.lock").write_bytes((ROOT / notices.WORKER / "Cargo.lock").read_bytes() + b"\n")
        require_failure(lambda: notices.audited_crate_notices(base), "lockfile changed")
    print("Five actual notice tests passed: complete DEB, missing/tampered/duplicate negatives, stale lock negative.")


if __name__ == "__main__":
    main()
