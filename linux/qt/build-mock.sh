#!/usr/bin/env bash
set -euo pipefail
read -ra flags <<<"$(pkg-config --cflags --libs Qt6DBus)"
"${CXX:-c++}" -std=c++17 -fPIC "$(dirname "$0")/mock-system.cpp" -o "$1" "${flags[@]}"
