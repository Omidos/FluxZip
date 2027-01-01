"""Opt-in Linux x86_64 TEST build: compile pinned source, embed exact worker.
No downloaded prebuilt artifact, separate install, shell plugin, or publication.
"""
import hashlib, pathlib, platform, shutil, subprocess, sys
from pdf_worker_notices import write_bundle
if sys.platform!="linux" or platform.machine() not in ("x86_64","AMD64"):
    raise SystemExit("Embedded PDF worker proof is Linux x86_64 only")
root=pathlib.Path(__file__).resolve().parents[1]
manifest=root/"apps/desktop/pdf-worker/Cargo.toml"
target=root/"apps/desktop/pdf-worker/target"
triple="x86_64-unknown-linux-gnu"
subprocess.run(["cargo","build","--locked","--release","--target",triple,"--target-dir",str(target),"--manifest-path",str(manifest)],check=True)
source=target/triple/"release/fluxpdf-worker"
data=source.read_bytes()
if not data.startswith(b"\x7fELF") or not 0<len(data)<=32*1024*1024:
    raise RuntimeError("Unexpected embedded worker executable")
dest=root/"apps/desktop/src-tauri/binaries"/f"fluxpdf-worker-embedded-{triple}"
dest.parent.mkdir(parents=True,exist_ok=True)
write_bundle(root, source)
shutil.copyfile(source,dest)
dest.with_name(dest.name+".sha256").write_text(hashlib.sha256(data).hexdigest()+"\n")
print(f"Embedded source-built PDF worker: {len(data)} bytes; SHA256 {hashlib.sha256(data).hexdigest()}")
