#!/usr/bin/env bash
# Install a checkout as the current user. Never change the desktop, ~/.config or startup.
set -euo pipefail
cd "$(dirname "$0")/.."
source linux/packaging/common.sh
[[ $EUID != 0 ]] || die 'Run as a regular user, without sudo.'
prefix=${PREFIX:-$HOME/.local}
[[ $prefix =~ ^/[a-zA-Z0-9_./+@\ -]+$ ]] || die 'Use an absolute installation path without shell metacharacters.'
prefix=$(realpath -m -- "$prefix")
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
# Use the same path remapping as DEB and RPM builds, including native dependencies.
build_binaries
install_tree "$work/usr"
# The desktop launcher need not have ~/.local/bin on PATH. Use the actual binary,
# including for the helper desktop entry. Do not install a GNOME extension on Plasma.
python3 - "$work/usr" "$prefix" <<'PY'
from pathlib import Path
import sys
src, prefix = Path(sys.argv[1]), Path(sys.argv[2])
for entry in (src/'share/applications').glob('*.desktop'):
    lines = entry.read_text().splitlines()
    for i, line in enumerate(lines):
        if line.startswith('Exec='):
            exe = str(prefix/'bin'/line[5:]).replace('%', '%%')
            lines[i] = f'Exec="{exe}"'
    entry.write_text('\n'.join(lines)+'\n')
PY
# Replacing rather than truncating files also protects running managers and mapped Qt plugins.
cd "$work/usr"
for tree in bin lib share/{applications,icons,metainfo,plasma,doc}; do
    while IFS= read -r -d '' file; do
        dir="$prefix/$(dirname "$file")"
        [[ $(realpath -m -- "$dir") == "$dir" ]] || die "Unexpected symlink in $dir"
        mkdir -p "$dir"
        staging=$(mktemp -d "$dir/.frustless-install.XXXXXX")
        cp -a "$file" "$staging/new"
        mv -fT "$staging/new" "$prefix/$file"
        rmdir "$staging"
    done < <(find "$tree" \( -type f -o -type l \) -print0)
done
if [[ $prefix == "$HOME/.local" ]] && command -v kbuildsycoca6 >/dev/null; then kbuildsycoca6; fi
echo "Installed FRustless-KDE in $prefix. Select FRustless-KDE under Desktop and Wallpaper."
echo "Start the manager with $prefix/bin/frustless-kde. After upgrading a loaded plugin, log out and back in."
