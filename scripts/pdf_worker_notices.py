"""Collect audited notices for the opt-in Linux x86_64 PDF worker only.

No new registry dependencies or network fetches: Cargo's already downloaded
source archives are checked against Cargo.lock and the reviewed inventory.
"""
import argparse
import hashlib
import io
import json
from pathlib import Path, PurePosixPath
import platform
import subprocess
import sys
import tarfile
import tomllib

ROOT = Path(__file__).resolve().parents[1]
TARGET = "x86_64-unknown-linux-gnu"
WORKER = Path("apps/desktop/pdf-worker")
BINARIES = Path("apps/desktop/src-tauri/binaries")
NOTICES = BINARIES / "pdf-worker-notices"
IMAGE = BINARIES / f"fluxpdf-worker-embedded-{TARGET}"
CONFIG = Path("apps/desktop/src-tauri/tauri-sidecar.json")
FILES = {"PDF-WORKER-NOTICES.txt", "RUST-STD-COPYRIGHT.html", "RUST-LICENSES.txt", "BUILD-INFO.json"}
MAX_NOTICE = 16 * 1024 * 1024


def digest(data):
    return hashlib.sha256(data).hexdigest()


def checked_file(path, limit=MAX_NOTICE):
    if path.is_symlink() or not path.is_file() or not 0 < path.stat().st_size <= limit:
        raise ValueError(f"Missing or invalid notice file: {path.name}")
    return path.read_bytes()


def header(title, content):
    return f"\n--- {title} ({digest(content)}) ---\n".encode() + content + b"\n"


def audited_crate_notices(root):
    worker = root / WORKER
    lock_bytes = checked_file(worker / "Cargo.lock")
    lock = tomllib.loads(lock_bytes.decode())
    audit = json.loads(checked_file(worker / "license-audit.json"))
    if audit["target"] != TARGET or audit["lock_sha256"] != digest(lock_bytes):
        raise ValueError("PDF worker lockfile changed: independent notice review required")
    metadata = json.loads(subprocess.check_output([
        "cargo", "metadata", "--locked", "--offline", "--format-version", "1",
        "--filter-platform", TARGET, "--manifest-path", str(worker / "Cargo.toml")
    ]))
    resolved = {node["id"] for node in metadata["resolve"]["nodes"]}
    active = {(p["name"], p["version"]): p for p in metadata["packages"]
              if p["id"] in resolved and p["source"] is not None}
    entries = {(p["name"], p["version"]): p for p in audit["packages"]}
    locked = {(p["name"], p["version"]): p for p in lock["package"] if "source" in p}
    excluded = {(p["name"], p["version"]) for p in audit["excluded_locked_packages"]}
    if set(active) != set(entries) or set(locked) != set(active) | excluded or set(active) & excluded:
        raise ValueError("PDF worker dependency inventory does not match the reviewed Linux graph")
    if len(entries) != len(audit["packages"]):
        raise ValueError("Duplicate reviewed PDF worker packages")
    result = [b"FluxFiles opt-in PDF worker: third-party license notices\n"
              b"Applies only to the independently source-built Linux x86_64 helper.\n"
              b"Includes all reviewed locked target graph packages (including build/proc-macro dependencies);\n"
              b"listing a package is not a claim that every portion is linked into the executable.\n"
              b"License text SHA-256 values are included below. Rust runtime notices are separate.\n"]
    inventory = []
    for key, entry in sorted(entries.items()):
        package = active[key]
        if package["source"] != "registry+https://github.com/rust-lang/crates.io-index" or package["license"] != entry["license"] or locked[key]["checksum"] != entry["archive_sha256"]:
            raise ValueError(f"License/source/checksum mismatch: {key}")
        name, version = key
        result.append(f"\n===== {name} {version} =====\nLicense: {entry['license']}\nSource: https://crates.io/crates/{name}/{version}\nArchive SHA-256: {entry['archive_sha256']}\n".encode())
        for notice in entry.get("source_notices", []):
            result.append(f"Source-header attribution: {notice}\n".encode())
        # Cargo's registry src/<index>/<crate>-<version>/Cargo.toml and cache/<index>/<crate>-<version>.crate are peers.
        source = Path(package["manifest_path"]).parent
        archive = source.parents[2] / "cache" / source.parent.name / (source.name + ".crate")
        # Verify the archive itself, not just files in Cargo's unpacked source tree.
        archive_bytes = checked_file(archive, 128 * 1024 * 1024)
        if digest(archive_bytes) != entry["archive_sha256"]:
            raise ValueError(f"Cargo archive checksum mismatch: {name} {version}")
        included = {}
        with tarfile.open(fileobj=io.BytesIO(archive_bytes), mode="r:gz") as tar:
            for relative in entry["files"]:
                relative = PurePosixPath(relative)
                if relative.is_absolute() or ".." in relative.parts:
                    raise ValueError("Invalid audited legal path")
                member_name = f"{name}-{version}/{relative}"
                matches = [member for member in tar.getmembers() if member.name == member_name]
                if len(matches) != 1 or not matches[0].isfile() or not 0 < matches[0].size <= MAX_NOTICE:
                    raise ValueError(f"Missing reviewed archive notice: {member_name}")
                data = tar.extractfile(matches[0]).read()
                if len(data) != matches[0].size:
                    raise ValueError("Truncated archive notice")
                included[str(relative)] = digest(data)
                result.append(header(str(relative), data))
        for supplemental in entry.get("supplemental", []):
            relative = PurePosixPath(supplemental["file"])
            if relative.is_absolute() or ".." in relative.parts:
                raise ValueError("Invalid supplemental notice path")
            data = checked_file(worker / relative)
            if digest(data) != supplemental["sha256"]:
                raise ValueError(f"Supplemental notice checksum mismatch: {name} {version}")
            included[str(relative)] = digest(data)
            result.append(f"\nSupplement: {supplemental['reason']}\nSource: {supplemental['source']}\n".encode())
            result.append(header(str(relative), data))
        if not included:
            raise ValueError(f"No retained notice for {name} {version}")
        inventory.append({"name": name, "version": version, "license": entry["license"],
                          "archive_sha256": entry["archive_sha256"], "included_files": included})
    return b"".join(result), inventory, digest(lock_bytes)


def expected_bundle(root, worker_image):
    if sys.platform != "linux" or platform.machine() not in ("x86_64", "AMD64"):
        raise ValueError("PDF worker notices are scoped to Linux x86_64")
    image = checked_file(worker_image, 32 * 1024 * 1024)
    if not image.startswith(b"\x7fELF"):
        raise ValueError("Expected the source-built worker ELF")
    crate_notices, packages, lock_hash = audited_crate_notices(root)
    # The standard library may be linked into the worker. Use notices installed
    # by the actual compiler's Rust distribution, not an unrelated release.
    rust_info = subprocess.check_output(["rustc", "--version", "--verbose"], text=True)
    sysroot = Path(subprocess.check_output(["rustc", "--print", "sysroot"], text=True).strip())
    rust_docs = sysroot / "share/doc/rust"
    rust_copyright = checked_file(rust_docs / "COPYRIGHT-library.html")
    license_dir = rust_docs / "licenses"
    rust_files = sorted(p for p in license_dir.glob("*.txt"))
    if not {"Apache-2.0.txt", "MIT.txt", "LLVM-exception.txt"}.issubset({p.name for p in rust_files}):
        raise ValueError("Compiler's installed standard-library license texts are incomplete")
    rust_licenses = [b"License texts from the actual Rust toolchain installation; see RUST-STD-COPYRIGHT.html.\n"
                     b"Retention does not assert that every listed Rust component is linked into this worker.\n"]
    for path in rust_files:
        rust_licenses.append(header(path.name, checked_file(path)))
    bundle = {"PDF-WORKER-NOTICES.txt": crate_notices,
              "RUST-STD-COPYRIGHT.html": rust_copyright,
              "RUST-LICENSES.txt": b"".join(rust_licenses)}
    manifest = {"target": TARGET, "worker_sha256": digest(image), "worker_lock_sha256": lock_hash,
                "compiler": rust_info.strip(), "package_count": len(packages), "packages": packages,
                "notice_sha256": {name: digest(data) for name, data in bundle.items()}}
    bundle["BUILD-INFO.json"] = (json.dumps(manifest, indent=2, ensure_ascii=False) + "\n").encode()
    return bundle


def write_bundle(root, worker_image):
    bundle = expected_bundle(root, worker_image)
    directory = root / NOTICES
    directory.mkdir(parents=True, exist_ok=True)
    if directory.is_symlink() or {p.name for p in directory.iterdir()} - FILES:
        raise ValueError("Unexpected generated PDF worker notice directory content")
    for name, data in bundle.items():
        path = directory / name
        if path.is_symlink() or (path.exists() and not path.is_file()):
            raise ValueError("Unexpected generated notice file type")
        path.write_bytes(data)
    return bundle


def checked_bundle(root):
    image = root / IMAGE
    if checked_file(image.with_name(image.name + ".sha256")).decode().strip() != digest(checked_file(image, 32 * 1024 * 1024)):
        raise ValueError("Embedded worker digest mismatch")
    expected = expected_bundle(root, image)
    directory = root / NOTICES
    if directory.is_symlink() or {p.name for p in directory.iterdir()} != FILES:
        raise ValueError("PDF worker notice set mismatch")
    for name, value in expected.items():
        if checked_file(directory / name) != value:
            raise ValueError(f"PDF worker notice changed: {name}")
    return expected


def stage_config(root):
    checked_bundle(root)
    path = root / CONFIG
    config = json.loads(checked_file(path))
    resources = config.get("bundle", {}).get("resources", {})
    if not isinstance(resources, dict) or resources.get("binaries/7zip/") != "7zip/":
        raise ValueError("Expected previously staged 7-Zip resource config")
    if resources.get("binaries/pdf-worker-notices/", "pdf-worker-notices/") != "pdf-worker-notices/":
        raise ValueError("Unexpected existing PDF worker notice resource mapping")
    resources["binaries/pdf-worker-notices/"] = "pdf-worker-notices/"
    path.write_text(json.dumps(config))


def verify_deb(root, deb):
    expected = checked_bundle(root)
    seen = {}
    product_name = json.loads(checked_file(root / "apps/desktop/src-tauri/tauri.conf.json"))["productName"]
    if not product_name or product_name in (".", "..") or "/" in product_name:
        raise ValueError("Invalid product resource directory")
    # Exact resource directory used by Tauri v2.13.1 (linux/debian.rs copy_resource_files).
    parent = PurePosixPath("usr/lib") / product_name / "pdf-worker-notices"
    # Read the package's filesystem tar without extracting anything.
    with subprocess.Popen(["dpkg-deb", "--fsys-tarfile", str(deb)], stdout=subprocess.PIPE) as process:
        with tarfile.open(fileobj=process.stdout, mode="r|*") as tar:
            for member in tar:
                path = PurePosixPath(member.name)
                if "pdf-worker-notices" not in path.parts:
                    continue
                if path == parent and member.isdir():
                    continue
                if (path.parent.name != "pdf-worker-notices" or path.name not in expected or
                        path.name in seen or not member.isfile() or member.size != len(expected[path.name]) or
                        path.parent != parent):
                    raise ValueError("Unexpected PDF worker notice entry in DEB")
                data = tar.extractfile(member).read()
                if data != expected[path.name]:
                    raise ValueError(f"Packaged notice differs: {path.name}")
                seen[path.name] = digest(data)
        if process.wait() != 0:
            raise ValueError("Cannot inspect DEB filesystem")
    if set(seen) != FILES:
        raise ValueError("Packaged PDF worker notices missing")
    print(f"Verified exact PDF worker notice files in DEB ({len(seen)}): {seen}")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    sub = parser.add_subparsers(dest="action", required=True)
    sub.add_parser("stage-config")
    sub.add_parser("verify-deb").add_argument("deb", type=Path)
    args = parser.parse_args()
    if args.action == "stage-config":
        stage_config(ROOT)
    else:
        verify_deb(ROOT, args.deb)
