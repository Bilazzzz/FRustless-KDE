#!/usr/bin/env bash
# End-to-end check. Run from a Plasma session. Never send events to the real desktop.
set -euo pipefail
cd "$(dirname "$0")/../../.."
worker=${WORKER:-$PWD/target/release/frame-tools}
# --shm keeps GPU rendering but forces the nested compositor to accept only CPU buffers.
mode=${1:-input}
[[ $mode == input || $mode == --shm || $mode == --resize ]] || { echo "Usage: $0 [--shm|--resize]" >&2; exit 2; }
tmp=$(mktemp -d /tmp/frk.XXXXXXXX)
export XDG_RUNTIME_DIR=$tmp XDG_CONFIG_HOME=$tmp/config XDG_CACHE_HOME=$tmp/cache
export XDG_STATE_HOME=$tmp/state XDG_DATA_HOME=$tmp/data WAYLAND_DISPLAY=bench
export QT_QPA_PLATFORM=wayland XDG_CURRENT_DESKTOP=KDE QT_FORCE_STDERR_LOGGING=1
export QT_WAYLAND_HARDWARE_INTEGRATION=linux-dmabuf-v1
cleanup() {
    if [[ -n ${qml:-} ]]; then kill "$qml" 2>/dev/null || true; fi
    if [[ -n ${kwin:-} ]]; then pkill -P "$kwin" -x kwin_wayland 2>/dev/null || true; fi
    rm -rf "$tmp"
}
trap cleanup EXIT
cp -r linux/plasma/io.github.*/contents/ui linux/plasma/tests/{Input,Resize}.qml "$tmp/"
linux/plasma/build-input.sh "$tmp/ui"
mkdir -p "$tmp/web"
echo '{"title":"Pointer QA","file":"index.html","type":"web"}' >"$tmp/web/project.json"
cat >"$tmp/web/index.html" <<'HTML'
<body style="background:#ff0000"><script>
let pressed = false;
document.addEventListener('mousedown', () => { pressed = true; });
document.addEventListener('mouseup', () => { if (pressed) document.body.style.background = '#00ff00'; });
</script>
HTML
dbus-run-session -- kwin_wayland --virtual --no-kactivities --no-lockscreen --no-global-shortcuts \
    --width 1920 --height 1080 -s bench >"$tmp/kwin.log" 2>&1 & kwin=$!
for _ in {1..100}; do [[ -S $tmp/bench ]] && break; sleep .05; done
qt_env=(QT_SCALE_FACTOR=1.5)
if [[ $mode == --shm ]]; then
    qt_env+=(QT_WAYLAND_HARDWARE_INTEGRATION=none QT_QUICK_BACKEND=software)
fi
start_host() {
    env "${qt_env[@]}" qml6 "$tmp/$1.qml" "$tmp/$2" >"$tmp/desktop.log" 2>&1 & qml=$!
    for _ in {1..100}; do
        if compgen -G "$tmp/frustless-kde-plasma-*[0-9]" >/dev/null; then return; fi
        sleep .05
    done
    cat "$tmp/desktop.log" >&2
    exit 1
}
if [[ $mode != --resize ]]; then start_host Input current.png; fi
if [[ $mode == --shm || $mode == --resize ]]; then
    mkdir -p "$tmp/scene" "$XDG_CONFIG_HOME/frustless-kde"
    cat >"$tmp/scene/scene.json" <<'JSON'
{"general":{"clearcolor":"0 0 0","orthogonalprojection":{"width":640,"height":360}},"objects":[
 {"name":"Marker","text":"FRustless","color":"1 0 0","origin":"320 180 0","size":"500 200","pointsize":54}]}
JSON
    for api in vulkan opengl; do
        rm -f "$tmp/current.png"
        printf '{"graphics_api":"%s"}' "$api" >"$XDG_CONFIG_HOME/frustless-kde/settings.json"
        duration=3
        if [[ $mode == --resize ]]; then
            duration=6
            start_host Resize "$api-"
        fi
        RUST_LOG=info timeout 15 "$worker" run-scene "$tmp/scene" --fps 30 --seconds "$duration" --no-tray --no-pause --mute \
            2>&1 | tee "$tmp/worker.log"
        if [[ $mode == --resize ]]; then
            kill "$qml"; wait "$qml" || true; qml=
            # SIGTERM can leave a stale socket in the private runtime directory.
            rm -f "$tmp"/frustless-kde-plasma-*
            grep -q 'viewport 1920x1080' "$tmp/worker.log"
            grep -q 'Scene viewport resized to 1440x810' "$tmp/worker.log"
            grep -q 'Scene viewport resized to 1920x1080' "$tmp/worker.log"
        else
            grep -q 'Plasma does not advertise DMA-BUF' "$tmp/worker.log"
        fi
        backend=Vulkan
        if [[ $api == opengl ]]; then backend=Gl; fi
        grep -q "GPU .*($backend," "$tmp/worker.log"
        python3 - "$tmp" "$api" "$mode" <<'PY'
from pathlib import Path
from PIL import Image
import sys
folder, api, mode = sys.argv[1:]
frames = [('current.png', (1920, 1080))]
if mode == '--resize':
    frames = [(f'{api}-{i}.png', size) for i, size in enumerate([(1920, 1080), (1440, 810), (1920, 1080)])]
for name, size in frames:
    im = Image.open(Path(folder) / name).convert('RGB')
    assert im.size == size, im.size
    red, green, blue = im.getextrema()
    assert red == (0, 255) and green == blue == (0, 0), (red, green, blue)
    print(api, im.size, im.getextrema())
PY
    done
    exit 0
fi
for state in interactive no-interactive; do
    rm -f "$tmp/current.png"
    timeout 15 "$worker" run-web "$tmp/web" "--$state" --seconds 4 --no-tray --no-pause --mute
    python3 - "$tmp/current.png" "$state" <<'PY'
from PIL import Image
import sys
im = Image.open(sys.argv[1]).convert('RGB')
assert im.size == (1920, 1080), im.size
rgb = im.getpixel((500, 500))
assert rgb == ((0,255,0) if sys.argv[2] == 'interactive' else (255,0,0)), rgb
print(sys.argv[2], im.size, rgb)
PY
done
grep -q 'desktop click 640 360' "$tmp/desktop.log"
