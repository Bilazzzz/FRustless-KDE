#!/usr/bin/env bash
# Check the private web runner without a display. exec must reach the real
# command's input validation rather than return a missing-helper error.
set -euo pipefail
lib=${1:-/usr}/lib/frustless-kde
cli=$lib/frustless-kde-tools
[[ -x $cli && -x $lib/frustless-kde-web ]] || { echo 'missing wallpaper worker' >&2; exit 1; }
for bin in frustless-kde-qt frustless-kde-quick frustless-kde-text frustless-kde frustless-kde-web; do
    [[ -x $lib/$bin ]]
    deps=$(ldd "$lib/$bin")
    if [[ $bin != frustless-kde-qt ]] && grep -q libQt6WebEngine <<<"$deps"; then echo "Browser linked to $bin" >&2; exit 1; fi
    if grep -Eiq 'libgtk-|libwebkit|libjavascriptcoregtk|not found' <<<"$deps"; then
        echo "$deps" >&2
        exit 1
    fi
done
linked=$(ldd "$cli")
if grep -Eiq 'libgtk-|libwebkit|libjavascriptcoregtk|libQt6WebEngine|not found' <<<"$linked"; then
    echo "$linked" >&2
    exit 1
fi
error=$("$cli" run-web 2>&1 || :)
grep -Fq 'missing <web-dir-or-html>' <<<"$error" || { echo "$error" >&2; exit 1; }
