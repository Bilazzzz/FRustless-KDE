"""Observe real worker memory reads by the Qt manager in pause.sh's private KWin."""
import ctypes
import json
import os
from pathlib import Path
import select
import subprocess
import sys
import time


def bus(path, method, *args):
    return subprocess.check_output(['qdbus6', 'org.kde.KWin', path, 'org.kde.kwin.' + method, *args], text=True).strip()


def window(action):
    peer = next(int(pid) for task in Path(f'/proc/{manager.pid}/task').glob('*/children')
                for pid in task.read_text().split() if Path(f'/proc/{pid}/exe').resolve().name=='frustless-kde-quick')
    script = temp / 'metrics.js'
    script.write_text(f'const w=workspace.windowList().find(x=>x.pid==={peer});if(w){{{action}}}')
    sid = bus('/Scripting', 'Scripting.loadScript', str(script), 'test-metrics')
    bus('/Scripting/Script' + sid, 'Script.run')
    bus('/Scripting', 'Scripting.unloadScript', 'test-metrics')


def worker_process():
    for _ in range(100):
        for task in Path(f'/proc/{manager.pid}/task').glob('*/children'):
            try:
                for child in task.read_text().split():
                    proc = Path('/proc') / child
                    if (proc / 'exe').resolve().name in ('frame-tools', 'frustless-kde-tools'):
                        return proc
            except FileNotFoundError:
                continue
        time.sleep(.1)
    raise RuntimeError('no scene worker')


def measure(state, seconds, minimum, maximum):
    time.sleep(.6)  # allow Qt focus notification to propagate
    while select.select([watch], [], [], 0)[0]:
        os.read(watch, 4096)
    opens = 0
    deadline = time.monotonic() + seconds
    while select.select([watch], [], [], max(0, deadline - time.monotonic()))[0]:
        # No filename in the event: watching a single file, not a directory.
        opens += len(os.read(watch, 4096)) // 16
    print(f'{state}: {opens} smaps_rollup opens in {seconds}s', flush=True)
    if manager.poll() is not None or not proc.exists() or not minimum <= opens <= maximum:
        raise RuntimeError(f'Unexpected sampling in {state}')


temp = Path(os.environ['XDG_RUNTIME_DIR'])
if not temp.name.startswith('frpause.') or os.environ['XDG_CONFIG_HOME'] != str(temp / 'config'):
    raise SystemExit('run with METRICS_MANAGER=... linux/plasma/tests/pause.sh')
scene = temp / 'scene'
(scene / 'project.json').write_text('{"file":"scene.json","type":"scene","title":"Counter"}')
(temp / 'config/frustless-kde/settings.json').write_text(json.dumps({
    'check_for_updates': False, 'onboarding_completed': True, 'global_hotkeys_enabled': False,
    'pause_on_fullscreen': False, 'pause_on_maximized': False, 'close_to_tray': True,
    'monitors': {'default': {'wallpaper_path': str(scene)}}, 'extra_library_dirs': [str(temp)],
}))
libc = ctypes.CDLL(None, use_errno=True)
watch = libc.inotify_init1(os.O_NONBLOCK | os.O_CLOEXEC)
with subprocess.Popen([sys.argv[1]]) as manager:
    try:
        proc = worker_process()
        if libc.inotify_add_watch(watch, os.fsencode(proc / 'smaps_rollup'), 0x20) < 0:  # IN_OPEN
            raise OSError(ctypes.get_errno(), 'cannot observe worker')
        time.sleep(2)
        window('workspace.activeWindow=w;')
        measure('active', 6, 2, 3)
        window('w.minimized=true;')
        measure('minimized', 5, 0, 0)
        window('w.minimized=false;workspace.activeWindow=w;')
        measure('restored', 5, 2, 3)
        window('w.closeWindow();')
        measure('tray', 5, 0, 0)
        subprocess.run([sys.argv[1]], check=True, timeout=5)
        time.sleep(1)
        window('workspace.activeWindow=w;')
        measure('reopened', 5, 2, 3)
    finally:
        manager.terminate()
