#!/usr/bin/env bash
# Exercise the actual KWin observer, including changes without switching focus.
# The test shell doubles as the covering window. Never touch the user's session.
set -euo pipefail
cd "$(dirname "$0")/../../.."
if [[ ${1:-} != --isolated ]]; then
    exec dbus-run-session -- bash linux/plasma/tests/pause.sh --isolated
fi
worker=${WORKER:-$PWD/target/release/frame-tools}
tmp=$(mktemp -d /tmp/frpause.XXXXXXXX)
export XDG_RUNTIME_DIR=$tmp XDG_CONFIG_HOME=$tmp/config XDG_CACHE_HOME=$tmp/cache
export XDG_STATE_HOME=$tmp/state XDG_DATA_HOME=$tmp/data WAYLAND_DISPLAY=bench
export QT_QPA_PLATFORM=wayland XDG_CURRENT_DESKTOP=KDE QT_NO_XDG_DESKTOP_PORTAL=1
export QT_WAYLAND_HARDWARE_INTEGRATION=linux-dmabuf-v1 RUST_LOG=info
cleanup() {
    status=$?
    if ((status)); then tail -n 20 "$tmp"/*.log >&2 || true; fi
    for pid in "${running:-}" "${qml:-}" "${kwin:-}"; do
        if [[ -n $pid ]]; then kill "$pid" 2>/dev/null || true; fi
    done
    rm -rf "$tmp"
}
trap cleanup EXIT
mkdir -p "$tmp/scene" "$XDG_CONFIG_HOME/frustless-kde"
cp -R linux/plasma/io.github.*/contents/ui "$tmp/"
linux/plasma/build-input.sh "$tmp/ui"
cat >"$tmp/Window.qml" <<'QML'
import QtQuick
import "ui"
Window {
    title: "FRustless pause test"
    visibility: Window.FullScreen
    visible: true
    Display { anchors.fill: parent }
}
QML
echo '{"pause_on_fullscreen":true,"pause_on_maximized":true}' >"$XDG_CONFIG_HOME/frustless-kde/settings.json"
cat >"$tmp/scene/scene.json" <<'JSON'
{"general":{"orthogonalprojection":{"width":640,"height":360}},"objects":[
 {"name":"Counter","origin":"320 180 0","size":"240 64","pointsize":24,
 "text":{"value":"0","script":"export function update(){return String(Math.floor(engine.runtime*30));}"}}]}
JSON
kwin_wayland --virtual --no-kactivities --no-lockscreen --no-global-shortcuts \
    --width 1280 --height 720 -s bench >"$tmp/kwin.log" 2>&1 & kwin=$!
for _ in {1..100}; do [[ -S $tmp/bench ]] && break; sleep .05; done
qml6 "$tmp/Window.qml" >"$tmp/desktop.log" 2>&1 & qml=$!
for _ in {1..100}; do compgen -G "$tmp/frustless-kde-plasma-*[0-9]" >/dev/null && break; sleep .05; done
sleep .5
# Use only the test bus, and address only our own window. Fail closed if the
# KWin process behind the service isn't the one we just started.
owner=$(qdbus6 org.freedesktop.DBus /org/freedesktop/DBus org.freedesktop.DBus.GetConnectionUnixProcessID org.kde.KWin)
[[ $owner == "$kwin" ]]
action() {
    local id
    printf 'const w=workspace.windowList().find(x=>x.pid===%s);if(w){%s}\n' "$qml" "$1" >"$tmp/action.js"
    id=$(qdbus6 org.kde.KWin /Scripting org.kde.kwin.Scripting.loadScript "$tmp/action.js" test-action)
    qdbus6 org.kde.KWin "/Scripting/Script$id" org.kde.kwin.Script.run
    qdbus6 org.kde.KWin /Scripting org.kde.kwin.Scripting.unloadScript test-action >/dev/null
}
if [[ -n ${METRICS_MANAGER:-} ]]; then
    export HOME=$tmp/home QT_QPA_PLATFORM=wayland
    mkdir -p "$HOME"
    python3 linux/plasma/tests/metrics.py "$METRICS_MANAGER" 2>"$tmp/manager.log"
    exit
fi
run() {
    timeout 25 "$worker" run-scene "$tmp/scene" --fps 30 --seconds "$1" --no-tray --mute
}
run 3 >"$tmp/fullscreen.log" 2>&1
grep -q 'BorderlessFullscreen' "$tmp/fullscreen.log"
grep -E 'rendered_frames=0, paused_ticks=[1-9]' "$tmp/fullscreen.log"
run 16 >"$tmp/changes.log" 2>&1 & running=$!
expect_state() {
    for _ in {1..50}; do
        if grep -q "$1" < <(grep 'pause states changed' "$tmp/changes.log" | tail -1); then return; fi
        sleep .1
    done
    echo "Missing state $1" >&2; exit 1
}
expect_state BorderlessFullscreen
action 'w.fullScreen=false;'
sleep .5
action 'w.setMaximize(false,false); w.frameGeometry={x:45,y:60,width:800,height:480};'
expect_state Active
# Simulate KWin losing the session script while the wallpaper is playing.
# Resolve only this test worker on the isolated bus (the script includes its bus name).
detached=false
while read -r name pid; do
    plugin="frustless-kde-$pid-$name"
    if [[ $(qdbus6 org.kde.KWin /Scripting org.kde.kwin.Scripting.isScriptLoaded "$plugin") == true ]]; then
        [[ $(qdbus6 org.kde.KWin /Scripting org.kde.kwin.Scripting.unloadScript "$plugin") == true ]]
        detached=true
        break
    fi
done < <(busctl --user --no-pager --no-legend list | awk '$1 ~ /^:/ && $2 ~ /^[0-9]+$/ { print $1, $2 }')
[[ $detached == true ]]
action 'w.setMaximize(true,true);'
expect_state MaximizedWindow
grep -q "KWin pause observer restored" "$tmp/changes.log"
sleep 1
action 'w.minimized=true;'
expect_state Active
sleep 1
action 'w.minimized=false;'
expect_state MaximizedWindow
sleep 1
action 'w.setMaximize(false,false);'
expect_state Active
wait "$running"; running=
grep -E 'rendered_frames=[1-9][0-9]+, paused_ticks=[1-9]' "$tmp/changes.log"
