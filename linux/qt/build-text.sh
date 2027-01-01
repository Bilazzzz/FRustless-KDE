#!/usr/bin/env bash
set -euo pipefail
read -ra flags <<<"$(pkg-config --cflags --libs Qt6Gui)"
"${CXX:-c++}" -std=c++17 -O2 -fPIC "$(dirname "$0")/music-text.cpp" -o "$1/frustless-kde-text" "${flags[@]}"
