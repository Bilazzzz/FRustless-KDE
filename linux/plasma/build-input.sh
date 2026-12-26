#!/usr/bin/env bash
# Build against the same Qt as plasmashell. Never load a bundled copy of Qt into Plasma.
set -eu
src=$(cd "$(dirname "$0")" && pwd)
out=${1:?Specify the directory containing Display.qml}
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
qt=(Qt6WaylandCompositor Qt6Quick Qt6Qml)
read -r -a cflags <<< "$(pkg-config --cflags "${qt[@]}")"
read -r -a libs <<< "$(pkg-config --libs "${qt[@]}")"
"$(pkg-config --variable=libexecdir Qt6Core)/moc" "${cflags[@]}" "$src/pointer.cpp" -o "$work/pointer.moc"
"${CXX:-c++}" -std=c++17 -fPIC -shared -O2 -I"$work" "${cflags[@]}" "$src/pointer.cpp" \
    -o "$work/libfrustlessinput.so" "${libs[@]}"
install -Dm755 "$work/libfrustlessinput.so" "$out/input/libfrustlessinput.so"
printf 'plugin frustlessinput\n' >"$out/input/qmldir"
