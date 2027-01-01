#!/usr/bin/env bash
# Test source installation with local Git remotes, a private HOME and no system writes.
set -euo pipefail
cd -- "$(dirname -- "$0")/../.."
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
export HOME=$tmp/home XDG_CONFIG_HOME=$tmp/config XDG_DATA_HOME=$tmp/data XDG_CACHE_HOME=$tmp/cache
export PREFIX="$tmp/staged tree" OS_RELEASE_FILE=$tmp/os-release
mkdir -p "$HOME" "$tmp/bin" "$XDG_CONFIG_HOME/frustless-kde"
export PATH="$tmp/bin:$PATH" GIT_CONFIG_NOSYSTEM=1
# Don't talk to the real Plasma session, GitHub or a package manager.
printf '#!/bin/sh\nexit 0\n' >"$tmp/bin/kbuildsycoca6"
printf '#!/bin/sh\nexit 99\n' >"$tmp/bin/sudo"
chmod +x "$tmp"/bin/*
for pair in arch:pacman cachyos:pacman fedora:dnf debian:apt-get ubuntu:apt-get linuxmint:apt-get derivative:apt-get; do
    printf 'ID=%s\n' "${pair%:*}" >"$OS_RELEASE_FILE"
    if [[ $pair == derivative:* ]]; then echo 'ID_LIKE="debian ubuntu"' >>"$OS_RELEASE_FILE"; fi
    plan=$(./install.sh deps --dry-run)
    [[ $plan == *"sudo ${pair#*:} "* && $plan != *install-local* ]]
done
echo 'ID=unknown' >"$OS_RELEASE_FILE"
if ./install.sh --dry-run 2>/dev/null; then exit 1; fi
if ./install.sh uninstall --dry-run --oops 2>/dev/null; then exit 1; fi
if PREFIX=/usr ./install.sh uninstall --dry-run 2>/dev/null; then exit 1; fi
printf 'untouched' >"$XDG_CONFIG_HOME/frustless-kde/settings.json"
for name in manager worker web; do printf 'stub' >"$tmp/$name"; done
export FRAME_UI_BIN=$tmp/manager FRAME_TOOLS_BIN=$tmp/worker FRAME_WEB_BIN=$tmp/web
mkdir -p "$tmp/src/linux"
cp install.sh Cargo.toml THIRD_PARTY_NOTICES.txt "$tmp/src/"
mkdir -p "$tmp/src/crates/ui/assets"
cp -R crates/ui/assets/{logo.png,i18n} "$tmp/src/crates/ui/assets/"
cp -R linux/{packaging,plasma,qt,*.desktop,install-local.sh} "$tmp/src/linux/"
cd "$tmp/src"
git init -q -b main
git config user.name test
git config user.email test@example.invalid
git add . && git commit -qm base
git clone --bare -q . "$tmp/origin.git"
./install.sh install --no-deps
[[ -x $PREFIX/bin/frustless-kde && -L $PREFIX/bin/frustless-kde-tools ]]
lib=$PREFIX/lib/frustless-kde
[[ -x $lib/frustless-kde-qt && -x $lib/frustless-kde-quick && -x $lib/frustless-kde-text ]]
printf 'keep' >"$lib/extra-file"
mv "$lib" "$tmp/moved"
ln -s "$tmp/moved" "$lib"
if ./install.sh uninstall 2>/dev/null; then exit 1; fi
if ./install.sh install --no-deps 2>/dev/null; then exit 1; fi
[[ -f $tmp/moved/frustless-kde-tools ]]
rm "$lib"
mv "$tmp/moved" "$lib"
git remote add origin "$tmp/origin.git"
if ./install.sh update --no-deps 2>/dev/null; then exit 1; fi
# A real fast-forward, with the canonical URL mapped to a test repository.
echo '# update' >>install.sh
git commit -qam updated
git push -q origin main
git checkout -qb previous HEAD~1
git branch -M main
url=https://github.com/Bilazzzz/FRustless-KDE.git
git remote set-url origin "$url"
# Keep the resolver check intact; substitute only the transport in the test.
real_git=$(command -v git)
export real_git
cat >"$tmp/bin/git" <<'MOCK'
#!/usr/bin/env bash
if [[ $1 == fetch && $2 == --no-tags && $3 == origin ]]; then
    exec "$real_git" fetch --no-tags "$HOME/../origin.git" "$4"
fi
exec "$real_git" "$@"
MOCK
chmod +x "$tmp/bin/git"
touch dirty
if ./install.sh update --no-deps 2>/dev/null; then exit 1; fi
rm dirty
printf 'new' >"$tmp/worker"
GIT_ALLOW_PROTOCOL='file' ./install.sh update --no-deps
[[ $(git log -1 --format=%s) == updated && $(cat "$lib/frustless-kde-tools") == new ]]
./install.sh uninstall
./install.sh uninstall
[[ ! -L $PREFIX/bin/frustless-kde && ! -f $lib/frustless-kde-web ]]
[[ $(find "$PREFIX" \( -type f -o -type l \)) == "$lib/extra-file" ]]
[[ $(cat "$XDG_CONFIG_HOME/frustless-kde/settings.json") == untouched ]]
echo 'PASS: distro plans, staged install, guarded fast-forward, uninstall and preserved files'
