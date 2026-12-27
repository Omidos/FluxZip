#!/usr/bin/env python3
"""Download pinned upstream 7-Zip, verify SHA256, stage only required files.
No external archiver is installed on the user's computer. This is build-time only.
"""
import hashlib, json, os, pathlib, shutil, subprocess, sys, tarfile, tempfile, urllib.request

VERSION = '26.06'
ASSETS = {
    'linux': ('7z2606-linux-x64.tar.xz', '2b539cf067b2ad48e1baa5093dbaa8818b73542d1222a0ffde9dc5f2922ea62e'),
    'macos-arm': ('7z2606-mac.tar.xz', 'b6f17920b4240940461dac8ef4009891881ac44d2a5ead625ede2ec8472185dd'),
    'macos-x64': ('7z2606-mac-x64.tar.xz', '3af68b124052da7fc2a246c96b0bea6a68bfee389baa788f4cead1a133445586'),
    'windows': ('7z2606-x64.msi', '6dc822569e777d9a3ecd5ffcbc22b55600af87e6c5d9810a64e8566cf5a4af9f'),
}
ROOT = pathlib.Path(__file__).resolve().parents[1] / 'apps/desktop/src-tauri'
DEST = ROOT / 'binaries/7zip'

def fetch(kind, tmp):
    name, expected = ASSETS[kind]
    path = tmp / name
    url = f'https://github.com/ip7z/7zip/releases/download/{VERSION}/{name}'
    with urllib.request.urlopen(url, timeout=90) as response, path.open('wb') as f:
        shutil.copyfileobj(response, f)
    if hashlib.sha256(path.read_bytes()).hexdigest() != expected:
        raise RuntimeError(f'Checksum mismatch: {name}')
    extracted = tmp / kind
    extracted.mkdir()
    if kind == 'windows':
        # MSI administrative extraction to a private build directory, not installation.
        subprocess.run(['msiexec.exe', '/a', str(path), '/qn', f'TARGETDIR={extracted}'], check=True)
    else:
        with tarfile.open(path) as archive:
            archive.extractall(extracted, filter='data')
    return extracted

def find(root, name):
    paths = [p for p in root.rglob('*') if p.is_file() and p.name.lower() == name.lower()]
    if len(paths) != 1:
        raise RuntimeError(f'Expected one {name} in {root}; got {len(paths)}')
    return paths[0]

kind = {'linux':'linux', 'darwin':'macos', 'win32':'windows'}.get(sys.platform)
if not kind:
    raise SystemExit('Unsupported build platform')
DEST.mkdir(parents=True, exist_ok=True)
with tempfile.TemporaryDirectory() as temp:
    tmp = pathlib.Path(temp)
    if kind == 'macos':
        arm, x64 = fetch('macos-arm', tmp), fetch('macos-x64', tmp)
        # mac.tar.xz may itself be universal; create a known universal binary from slices.
        a, b = tmp/'arm64', tmp/'x86_64'
        for file, arch, out in [(find(arm,'7zz'), 'arm64', a), (find(x64,'7zz'), 'x86_64', b)]:
            arches = subprocess.check_output(['lipo','-archs',str(file)], text=True).split()
            if arches == [arch]:
                shutil.copy2(file, out)
            elif arch in arches:
                subprocess.run(['lipo',str(file),'-thin',arch,'-output',str(out)],check=True)
            else:
                raise RuntimeError(f'Missing {arch}: {file}')
        subprocess.run(['lipo','-create',str(a),str(b),'-output',str(DEST/'7zz')],check=True)
        source = arm
    elif kind == 'linux':
        source = fetch('linux', tmp)
        shutil.copy2(find(source,'7zz'), DEST/'7zz')
    else:
        source = fetch('windows', tmp)
        for file in ('7z.exe', '7z.dll'):
            shutil.copy2(find(source,file), DEST/file)
    for name in ('License.txt', 'readme.txt'):
        shutil.copy2(find(source,name), DEST/name)
    if kind != 'windows':
        os.chmod(DEST/'7zz', 0o755)
    (DEST/'SOURCE.txt').write_text(f'7-Zip {VERSION}, unmodified upstream binaries. GNU LGPL and other terms: see License.txt. Corresponding source: https://github.com/ip7z/7zip/releases/tag/{VERSION}\nhttps://www.7-zip.org/\n')
config = {'bundle': {'resources': {'binaries/7zip/': '7zip/'}}}
(ROOT/'tauri-sidecar.json').write_text(json.dumps(config))
print(f'Verified 7-Zip {VERSION} for {kind}; staged in {DEST.name}')
