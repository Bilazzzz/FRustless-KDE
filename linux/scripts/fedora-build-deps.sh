#!/usr/bin/env bash
# Run as root inside a disposable Fedora container, or explicitly via sudo.
set -euo pipefail
dnf install -y gcc gcc-c++ make pkgconf-pkg-config alsa-lib-devel wayland-devel \
    webkit2gtk4.1-devel gtk3-devel qt6-qtwayland-devel qt6-qtdeclarative-devel \
    'pkgconfig(libavformat)' 'pkgconfig(libavcodec)' 'pkgconfig(libavutil)' \
    rpm-build redhat-rpm-config tar gzip findutils ImageMagick binutils
