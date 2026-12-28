#!/bin/sh
# Repackage the exact public amd64 Debian release without installing it or
# running maintainer scripts. Called by flatpak-builder after source download.
set -eu
pkg="${1:?expected v0.4.1 .deb path}"
prefix="${2:?expected installation prefix}"
case "$prefix" in /*) ;; *) echo "Absolute installation prefix required" >&2; exit 1;; esac
expected=487c8eabef6a13baba30ce8293b8c95318555e22e3a41f9e0fadc452b3b1ab6e
printf '%s  %s\n' "$expected" "$pkg" | sha256sum -c -
tmp=$(mktemp -d)
trap 'rm -rf -- "$tmp"' EXIT HUP INT TERM
ar p "$pkg" data.tar.gz > "$tmp/data.tar.gz"
tar -xzf "$tmp/data.tar.gz" -C "$tmp"
# /app/bin/../lib/FluxZip is an existing directory, so Tauri's Linux resource
# resolver finds the same relative structure as /usr/bin/../lib/FluxZip.
install -Dm755 "$tmp/usr/bin/fluxzip-desktop" "$prefix/bin/fluxzip-desktop"
mkdir -p "$prefix/lib/FluxZip"
cp -R "$tmp/usr/lib/FluxZip/." "$prefix/lib/FluxZip/"
test -x "$prefix/lib/FluxZip/7zip/7zz"
test -f "$prefix/lib/FluxZip/7zip/License.txt"
test -f "$prefix/lib/FluxZip/gstreamer-1.0/libgsttauriasset.so"
# Publish only app-ID-prefixed metadata and icons in the Flatpak exports.
app_id=com.omidos.fluxzip
for icon in "$tmp"/usr/share/icons/hicolor/*/apps/fluxzip-desktop.png; do
    size=$(basename "$(dirname "$(dirname "$icon")")")
    install -Dm644 "$icon" "$prefix/share/icons/hicolor/$size/apps/$app_id.png"
done
test -f "$prefix/share/icons/hicolor/128x128/apps/$app_id.png"
install -Dm644 "$app_id.desktop" "$prefix/share/applications/$app_id.desktop"
install -Dm644 "$app_id.metainfo.xml" "$prefix/share/metainfo/$app_id.metainfo.xml"
install -Dm644 LICENSE "$prefix/share/licenses/$app_id/LICENSE"
install -Dm644 THIRD-PARTY-NOTICES.txt "$prefix/share/licenses/$app_id/THIRD-PARTY-NOTICES.txt"
