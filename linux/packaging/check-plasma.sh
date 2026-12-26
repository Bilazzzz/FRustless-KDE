#!/usr/bin/env bash
# Check a system installation or an uninstalled staging tree without a Plasma session.
set -euo pipefail
prefix=${1:-/usr}
plugin="$prefix/share/plasma/wallpapers/io.github.Bilazzzz.frustless_kde.wallpaper"
ui="$plugin/contents/ui"
for file in "$plugin/metadata.json" "$ui"/{Display,main}.qml "$ui"/bridge/{Desktop.qml,qmldir} \
    "$ui"/input/{qmldir,libfrustlessinput.so}; do
    [[ -s $file ]] || { echo "missing: $file" >&2; exit 1; }
done
grep -qx 'plugin frustlessinput' "$ui/input/qmldir"
linked=$(ldd -r "$ui/input/libfrustlessinput.so" 2>&1)
if grep -Eq 'not found|undefined symbol' <<<"$linked"; then
    echo "$linked" >&2
    exit 1
fi
grep -q 'libQt6WaylandCompositor' <<<"$linked"
if [[ $prefix == /usr ]]; then
    modules=(/usr/lib*/qt6/qml /usr/lib/*/qt6/qml /usr/share/qt6/qml)
    for dir in "${modules[@]}"; do
        [[ -s $dir/QtWayland/Compositor/XdgShell/qmldir && -s $dir/QtQuick/qmldir ]] && exit 0
    done
    echo 'missing QML imports: QtWayland.Compositor.XdgShell or QtQuick' >&2
    exit 1
fi
