#!/usr/bin/env bash
# Build against the local Plasma stack, not against a bundled browser.
set -euo pipefail
src=$(cd -- "$(dirname -- "$0")" && pwd)
out=${1:?specify the output directory}
mode=OFF
if [[ ${2:-} == --live-tests ]]; then mode=ON; fi
build=$(mktemp -d)
trap 'rm -rf -- "$build"' EXIT
cmake -S "$src" -B "$build" -DCMAKE_BUILD_TYPE=Release -DFRUSTLESS_LIVE_TESTS="$mode"
cmake --build "$build"
install -Dm755 "$build/frustless-kde-qt" "$out/frustless-kde-qt"
install -Dm755 "$build/frustless-kde-quick" "$out/frustless-kde-quick"
"$src/build-text.sh" "$build"
install -Dm755 "$build/frustless-kde-text" "$out/frustless-kde-text"
