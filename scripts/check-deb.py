#!/usr/bin/env python3
"""Validate the actual release .deb before installing it in the GUI test runner."""
import argparse
import configparser
from pathlib import Path
import shlex
import subprocess
import tempfile

p = argparse.ArgumentParser(description=__doc__)
p.add_argument('package', type=Path)
p.add_argument('version')
a = p.parse_args()


def run(*args):
    return subprocess.check_output(args, text=True).strip()


for field, expected in {'Package': 'flux-zip', 'Version': a.version, 'Architecture': 'amd64'}.items():
    actual = run('dpkg-deb', '-f', a.package, field)
    assert actual == expected, (field, actual, expected)
deps = run('dpkg-deb', '-f', a.package, 'Depends')
assert ('libwebkit2gtk-4.1' in deps or 'libwebkitgtk' in deps) and 'libgtk-3' in deps, deps
with tempfile.TemporaryDirectory(prefix='fluxzip-deb-') as tmp:
    root = Path(tmp)
    subprocess.run(['dpkg-deb', '-x', a.package, root], check=True)
    for binary in ['usr/bin/fluxzip-desktop', 'usr/lib/FluxZip/7zip/7zz']:
        f = root / binary
        assert f.is_file() and f.stat().st_size > 0 and f.stat().st_mode & 0o111, f
    for notice in ['License.txt', 'readme.txt', 'SOURCE.txt']:
        assert (root / 'usr/lib/FluxZip/7zip' / notice).stat().st_size > 0
    desktop = root / 'usr/share/applications/FluxZip.desktop'
    subprocess.run(['desktop-file-validate', desktop], check=True)
    config = configparser.ConfigParser(interpolation=None)
    config.read(desktop, encoding='utf-8')
    entry = config['Desktop Entry']
    args = shlex.split(entry['Exec'])
    assert Path(args[0]).name == 'fluxzip-desktop' and args[1:] == ['%f'], args
    required = {'application/zip', 'application/x-7z-compressed', 'application/x-zstd-compressed-tar'}
    assert required == set(entry['MimeType'].rstrip(';').split(';')), entry['MimeType']
    assert entry['Terminal'] == 'false'
print(f'PASS {a.package.name}: version, dependency metadata, executable, bundled archive engine and Open With entry')
