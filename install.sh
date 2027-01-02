#!/usr/bin/env bash
# Source checkout installer. Only the distribution package manager needs root.
set -euo pipefail
cd -- "$(dirname -- "$0")"

usage() {
    cat <<'HELP'
Usage: ./install.sh [install|deps|update|uninstall] [--no-deps] [--dry-run]
  install      Install distro dependencies, then build and install in ~/.local (default)
  deps         Install only build/runtime dependencies and Rust stable
  update       Fast-forward a clean main checkout from Bilazzzz/FRustless-KDE, then install
  uninstall    Remove local program files only. Keep settings, data and system packages.
  --no-deps    Never invoke sudo, a package manager or the toolchain installer
  --dry-run    Print the plan without downloading, building or changing files
Run as your normal user. Use PREFIX=/absolute/path for a staging tree.
HELP
}
fail() { echo "install: $*" >&2; exit 1; }
run() {
    if ((dry)); then printf '  '; printf '%q ' "$@"; printf '\n'; else "$@"; fi
}
cmd='' dry=0 deps=1
for arg; do
    case "$arg" in
        install|deps|update|uninstall) [[ -z $cmd ]] || fail 'Choose one command.'; cmd=$arg ;;
        --dry-run) dry=1 ;;
        --no-deps) deps=0 ;;
        -h|--help) usage; exit 0 ;;
        *) usage >&2; fail "Unknown argument: $arg" ;;
    esac
done
cmd=${cmd:-install}
[[ $cmd != deps || $deps == 1 ]] || fail 'deps conflicts with --no-deps.'
((dry || EUID != 0)) || fail 'Do not run the installer with sudo.'
[[ $(uname -s) == Linux ]] || fail 'Linux is required.'
export PREFIX=${PREFIX:-$HOME/.local}
[[ $PREFIX =~ ^/[a-zA-Z0-9_./+@\ -]+$ ]] || fail 'Use an absolute path without shell metacharacters.'
prefix=$(realpath -m -- "$PREFIX")
case $prefix in /|/usr|/usr/*|/etc|/etc/*|/bin|/lib|/opt) fail 'Choose a per-user prefix, not a system directory.';; esac
export PREFIX=$prefix

remove_local() {
    local app=io.github.Bilazzzz.frustless_kde.Manager wp=io.github.Bilazzzz.frustless_kde.wallpaper
    local ui="share/plasma/wallpapers/$wp/contents/ui" file dir
    # Also covers checkouts installed before install.sh. Never delete a whole directory
    # of user files or follow a changed parent symlink outside the staging prefix.
    local files=(bin/frustless-kde{,-tools} lib/frustless-kde/frustless-kde{,-tools,-web,-qt,-quick,-text}
        "share/applications/$app.desktop" share/applications/io.github.Bilazzzz.frustless_kde.Wallpaper.desktop
        "share/metainfo/$app.metainfo.xml" share/icons/hicolor/{32x32,48x48,64x64,128x128,256x256}/apps/"$app.png"
        share/doc/frustless-kde/{copyright,THIRD_PARTY_NOTICES.txt.gz}
        "share/plasma/wallpapers/$wp/metadata.json" "$ui"/{main,Display,config}.qml
        "$ui"/bridge/{Desktop.qml,qmldir} "$ui"/input/{libfrustlessinput.so,qmldir})
    for file in "${files[@]}"; do
        dir="$prefix/${file%/*}"
        [[ $(realpath -m -- "$dir") == "$dir" ]] || fail "Unexpected symlink in $dir"
    done
    echo 'Select a different Plasma wallpaper, disable autostart and quit via the tray before removal.'
    for file in "${files[@]}"; do run rm -f -- "$prefix/$file"; done
    for dir in "$ui"/{bridge,input} "$ui" "${ui%/*}" "share/plasma/wallpapers/$wp" lib/frustless-kde share/doc/frustless-kde; do
        run rmdir --ignore-fail-on-non-empty -- "$prefix/$dir" 2>/dev/null || :
    done
    if [[ $prefix == "$HOME/.local" ]] && command -v kbuildsycoca6 >/dev/null; then run kbuildsycoca6; fi
    echo 'Profile, library, autostart configuration and distro packages are untouched.'
}
if [[ $cmd == uninstall ]]; then remove_local; exit; fi

if [[ $cmd == update ]]; then
    [[ $(git branch --show-current) == main && -z $(git status --porcelain) ]] || fail 'Update requires a clean main checkout. Back up your changes first.'
    case $(git remote get-url origin) in
        https://github.com/Bilazzzz/FRustless-KDE|https://github.com/Bilazzzz/FRustless-KDE.git|git@github.com:Bilazzzz/FRustless-KDE.git) ;;
        *) fail 'Unexpected origin. Update your checkout manually and run ./install.sh install.' ;;
    esac
    run git fetch --no-tags origin refs/heads/main
    if ((!dry)); then
        git merge-base --is-ancestor HEAD FETCH_HEAD || fail 'Local commits found. Reconcile them manually.'
        git merge --ff-only FETCH_HEAD
        # Execute the updated installer, including any new dependency rules.
        if ((deps)); then exec ./install.sh install; else exec ./install.sh install --no-deps; fi
    fi
    run git merge --ff-only FETCH_HEAD
fi

install_deps() {
    local release=/etc/os-release id like rust=() packages=() installer=()
    # Test another distribution's plan without sourcing arbitrary scripts.
    if ((dry)); then release=${OS_RELEASE_FILE:-$release}; fi
    [[ -r $release ]] || fail 'Missing os-release. Install dependencies manually and use --no-deps.'
    id=$(sed -n 's/^ID=//p' "$release" | tr -d "\"'")
    like=$(sed -n 's/^ID_LIKE=//p' "$release" | tr -d "\"'")
    echo "Distribution: $id. Package changes are handled by the system package manager."
    if ! command -v rustup >/dev/null && ! command -v cargo >/dev/null; then rust=(rustup); fi
    case " $id $like " in
        *' arch '*|*' cachyos '*|*' manjaro '*)
            installer=(pacman -S --needed)
            packages=(base-devel git python imagemagick qt6-declarative qt6-wayland cmake
                qt6-webengine kio kwindowsystem ffmpeg mpv alsa-lib libpulse wayland vulkan-icd-loader libglvnd ttf-dejavu) ;;
        *' ubuntu '*|*' linuxmint '*|*' debian '*)
            installer=(apt-get install --no-install-recommends)
            packages=(build-essential git python3 pkg-config imagemagick qt6-wayland-dev qt6-declarative-dev
                qml6-module-qtwayland-compositor qml6-module-qtquick qml6-module-qtquick-controls qml6-module-qtquick-layouts qml6-module-qtquick-window qml6-module-qtquick-templates qml6-module-qtqml-workerscript qt6-wayland libasound2-dev libwayland-dev
                cmake qt6-base-dev libqt6opengl6-dev libqt6sql6-sqlite qt6-webengine-dev libavformat-dev libavcodec-dev libavutil-dev libmpv2 libvulkan1 libegl1 libpulse0 fonts-dejavu-core)
            run sudo apt-get update
            # Noble / Mint 22 lack KF6 in the base archive. Use Qt platform
            # dialogs there; the actual wallpaper plugin still needs Plasma 6.
            if ((dry)) || apt-cache show libkf6kio-dev >/dev/null 2>&1; then
                packages+=(libkf6kio-dev libkf6windowsystem-dev)
            fi ;;
        *' fedora '*)
            installer=(dnf install)
            packages=(gcc gcc-c++ make git python3 pkgconf-pkg-config ImageMagick binutils findutils gzip
                qt6-qtwayland-devel qt6-qtdeclarative-devel alsa-lib-devel wayland-devel cmake qt6-qtwebengine-devel kf6-kio-devel kf6-kwindowsystem-devel
                'pkgconfig(libavformat)' 'pkgconfig(libavcodec)' 'pkgconfig(libavutil)'
                mpv-libs vulkan-loader libglvnd-egl pulseaudio-libs dejavu-sans-fonts) ;;
        *) fail "No tested package mapping for $id. Install dependencies manually and use --no-deps." ;;
    esac
    run sudo "${installer[@]}" "${packages[@]}" ca-certificates xdg-utils "${rust[@]}"
    if [[ ${#rust[@]} != 0 ]] || command -v rustup >/dev/null; then
        if ((dry)) || ! rustup run stable rustc -V >/dev/null 2>&1; then
            run rustup toolchain install stable --profile minimal
        fi
    fi
}
if ((deps)); then install_deps; fi
if [[ $cmd != deps ]]; then
    if ((!dry)); then
        command -v cargo >/dev/null || fail 'Install Rust stable with Cargo first.'
        pkg-config --exists Qt6WaylandCompositor Qt6Quick Qt6Qml || fail 'Missing Qt 6 Wayland Compositor or Qt Quick development files.'
    fi
    echo "Installing FRustless-KDE in $prefix (no desktop or profile changes)."
    run ./linux/install-local.sh
fi
