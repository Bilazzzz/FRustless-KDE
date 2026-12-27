#!/usr/bin/env bash
# Only for a clean Fedora container: install without weak dependencies and remove.
set -euo pipefail
[[ -f /.dockerenv || -f /run/.containerenv ]] || { echo 'refusing: not in a container' >&2; exit 2; }
[[ $EUID == 0 ]] || exit 2
pkg=$(realpath -e "${1:?usage: test-rpm.sh PACKAGE.rpm}")
[[ $(rpm -qp --qf '%{NAME}' "$pkg") == frustless-kde ]]
[[ $(rpm -qp --qf '%{EPOCH}' "$pkg") == 1 ]]
dnf install -y --setopt=install_weak_deps=False "$pkg"
rpm -V frustless-kde
installed=$(rpm -ql frustless-kde)
frustless-kde-tools --help >/dev/null
frustless-kde --help >/dev/null
bash "$(dirname "$0")/check-plasma.sh"
bash "$(dirname "$0")/check-workers.sh"
cache=$(ldconfig -p)
for lib in libmpv.so.2 libvulkan.so.1 libEGL.so.1 libwayland-client.so.0 libwayland-egl.so.1; do
    grep -qF "$lib " <<<"$cache" || { echo "missing $lib" >&2; exit 1; }
done
dnf remove -y --setopt=clean_requirements_on_remove=False frustless-kde
while IFS= read -r path; do
    [[ ! -L $path && ! -f $path ]] || { echo "left behind: $path" >&2; exit 1; }
done <<<"$installed"
