#!/usr/bin/env bash
# Installs the Ubuntu packages needed to build the Linux .deb, on a CI runner or in a container.
# Rust itself is not installed here.

set -euo pipefail
sudo=()
((EUID)) && sudo=(sudo)
"${sudo[@]}" apt-get update
"${sudo[@]}" env DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends \
    build-essential qt6-wayland-dev qt6-declarative-dev ca-certificates pkg-config dpkg-dev imagemagick \
    libavcodec-dev libavformat-dev libavutil-dev libasound2-dev libwayland-dev cmake qt6-base-dev libqt6opengl6-dev libqt6sql6-sqlite qt6-webengine-dev
if apt-cache show libkf6kio-dev >/dev/null 2>&1; then
    "${sudo[@]}" apt-get install -y --no-install-recommends libkf6kio-dev libkf6windowsystem-dev
fi
