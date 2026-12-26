#!/usr/bin/env bash
# Native Fedora binary package; build on the same Fedora series as the target.
set -euo pipefail
# shellcheck source=common.sh
source "$(dirname "${BASH_SOURCE[0]}")/common.sh"
out="$REPO_DIR/dist"
while (($#)); do
    case "$1" in
        --profile) PROFILE="${2:?--profile needs a name}"; shift 2 ;;
        --out) out="${2:?--out needs a directory}"; shift 2 ;;
        *) die "unknown option $1" ;;
    esac
done
command -v rpmbuild >/dev/null || die 'install rpm-build on Fedora'
[[ $(uname -m) == x86_64 ]] || die 'only x86_64 packages are supported'
version=$(workspace_version)
[[ $version =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || die 'invalid workspace version'
build_binaries
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
mkdir -p "$work"/{BUILD,BUILDROOT,RPMS,SOURCES,SPECS,SRPMS,stage}
install_tree "$work/stage/usr"
install -Dm644 "$REPO_DIR/LICENSE" "$work/stage/usr/share/licenses/frustless-kde/LICENSE"
# Include a self-contained payload as Source0, without the checkout or Cargo cache.
tar -C "$work/stage" -cf "$work/SOURCES/payload.tar" usr
rpmbuild -bb --define "_topdir $work" --define "app_version $version" \
    "$PACKAGING_DIR/frustless-kde.spec"
mkdir -p "$out"
for rpm in "$work"/RPMS/x86_64/frustless-kde-"$version"-*.rpm; do
    install -m644 "$rpm" "$out/"
    echo "$out/${rpm##*/}"
done
