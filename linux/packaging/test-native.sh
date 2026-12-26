#!/usr/bin/env bash
# Optional local reproduction of the CI matrix. No installation on the host.
set -euo pipefail
image=${1:?usage: test-native.sh ubuntu:24.04|ubuntu:26.04|debian:13|fedora:44|fedora:45}
case "$image" in
    ubuntu:24.04|ubuntu:26.04|debian:13) format=deb ;;
    fedora:44|fedora:45) format=rpm ;;
    *) echo "unsupported image: $image" >&2; exit 2 ;;
esac
engine=${CONTAINER_ENGINE:-docker}
repo=$(cd "$(dirname "$0")/../.." && pwd)
out="$repo/dist/${image/:/-}"
mkdir -p "$out"
# Do not expose the source checkout, .git credentials or host build outputs to the builder.
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
git -C "$repo" archive HEAD >"$work/source.tar"
# shellcheck disable=SC2016 # Expand FORMAT and HOME inside the container, not on the host.
"$engine" run --rm -v "$work/source.tar:/source.tar:ro" -v "$out:/out" -e FORMAT="$format" \
    "docker.io/library/$image" bash -euc '
    if [[ $FORMAT == deb ]]; then
        apt-get update -qq
        apt-get install -y --no-install-recommends ca-certificates curl
    else
        dnf install -y tar gzip ca-certificates
        command -v curl || dnf install -y curl
    fi
    mkdir /src && cd /src
    tar -xf /source.tar
    if [[ $FORMAT == deb ]]; then linux/scripts/ci-build-deps.sh; else linux/scripts/fedora-build-deps.sh; fi
    curl --proto "=https" --tlsv1.2 -fsS https://sh.rustup.rs -o /tmp/rustup.sh
    sh /tmp/rustup.sh -y --profile minimal --default-toolchain stable
    export PATH="$HOME/.cargo/bin:$PATH"
    linux/packaging/build-"$FORMAT".sh --out /out
'
# Keep the test environment free of build dependencies. Refuse stale multiple packages.
packages=("$out"/*."$format")
[[ ${#packages[@]} == 1 && -s ${packages[0]} ]] || { echo "check $out" >&2; exit 1; }
"$engine" run --rm -v "${packages[0]}:/tmp/pkg.$format:ro" -v "$repo/linux/packaging:/qa:ro" \
    "docker.io/library/$image" bash "/qa/test-$format.sh" "/tmp/pkg.$format"
