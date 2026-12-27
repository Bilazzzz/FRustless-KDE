#!/usr/bin/env bash
# Smoke-test a locally built, trusted Arch package without installing it.
set -euo pipefail

package="${1:?usage: test-arch.sh PACKAGE.pkg.tar.zst}"
root="$(mktemp -d)"
trap 'rm -rf -- "$root"' EXIT
app_id=io.github.Bilazzzz.frustless_kde.Manager
uuid=frustless-kde@bilazzzz.github.io

fail() { echo "FAIL: $*" >&2; exit 1; }

bsdtar -xf "$package" -C "$root"
grep -Fxq 'pkgname = frustless-kde-git' "$root/.PKGINFO" || fail 'package name'
grep -Fxq 'arch = x86_64' "$root/.PKGINFO" || fail 'package architecture'
for dependency in mpv gtk-layer-shell vulkan-icd-loader libglvnd webkit2gtk-4.1 libpulse ttf-dejavu bubblewrap xdg-dbus-proxy; do
    grep -Fxq "depend = $dependency" "$root/.PKGINFO" || fail "missing dependency: $dependency"
done

for program in frustless-kde frustless-kde-tools; do
    link="$root/usr/bin/$program"
    [[ -L "$link" && "$(readlink "$link")" == "../lib/frustless-kde/$program" ]] || fail "symlink: $program"
    [[ -x "$link" ]] || fail "not executable: $program"
    linked="$(ldd "$link")"
    ! grep -q 'not found' <<<"$linked" || fail "missing libraries for $program: $linked"
    "$link" --help >/dev/null || fail "$program --help"
done

for desktop in "$root/usr/share/applications/$app_id.desktop" \
    "$root/usr/share/applications/io.github.Bilazzzz.frustless_kde.Wallpaper.desktop"; do
    desktop-file-validate "$desktop" || fail "invalid desktop entry: $desktop"
done
appstreamcli validate --no-net "$root/usr/share/metainfo/$app_id.metainfo.xml"
[[ -s "$root/usr/share/icons/hicolor/256x256/apps/$app_id.png" ]] || fail 'missing app icon'
[[ -s "$root/usr/share/gnome-shell/extensions/$uuid/extension.js" ]] || fail 'missing GNOME extension'
[[ -s "$root/usr/share/gnome-shell/extensions/$uuid/metadata.json" ]] || fail 'missing extension metadata'
[[ -s "$root/usr/share/licenses/frustless-kde-git/LICENSE" ]] || fail 'missing license'
[[ -s "$root/usr/share/doc/frustless-kde/THIRD_PARTY_NOTICES.txt.gz" ]] || fail 'missing notices'
[[ -s "$root/usr/share/plasma/wallpapers/io.github.Bilazzzz.frustless_kde.wallpaper/contents/ui/input/libfrustlessinput.so" ]] || fail 'missing Plasma plugin'
echo 'ok: package contents, linked libraries and CLI entry points'
