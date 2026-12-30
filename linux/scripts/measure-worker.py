#!/usr/bin/env python3
"""Sample a single Linux wallpaper process; do not include KWin or the manager."""
from pathlib import Path
import os, sys, subprocess, time, statistics, json


def resident_bytes(value):
    # DRM can switch from KiB to MiB for a single sample or client.
    number, *units = value.split()
    unit = units[0] if units else 'B'
    return int(number) * {'B': 1, 'KiB': 1024, 'MiB': 1024**2, 'GiB': 1024**3}[unit]


def sample(pid):
    root = Path('/proc') / str(pid)
    stat = (root / 'stat').read_text().rsplit(')', 1)[1].split()
    cpu = (int(stat[11]) + int(stat[12])) / os.sysconf('SC_CLK_TCK')
    with open('/proc/stat') as f:
        capacity = sum(map(int, f.readline().split()[1:9])) / os.sysconf('SC_CLK_TCK')
    pss = next(int(x.split()[1]) for x in (root / 'smaps_rollup').read_text().splitlines() if x.startswith('Pss:'))
    clients = {}
    for fd in (root / 'fdinfo').iterdir():
        try:
            lines = fd.read_text().splitlines()
        except FileNotFoundError:
            continue
        info = {k: v.strip() for k, _, v in (s.partition(':') for s in lines) if k.startswith('drm-')}
        if 'drm-client-id' in info:
            clients[info.get('drm-pdev'), info['drm-client-id']] = info
    def total(key):
        return sum(int(c[key].split()[0]) for c in clients.values() if key in c)
    if not clients:
        raise RuntimeError('No DRM client')
    memory = [c.get('drm-resident-vram', c.get('drm-resident-local0')) for c in clients.values()]
    if not any(memory):
        raise RuntimeError('No DRM resident VRAM counters')
    vram = sum(resident_bytes(value) for value in memory if value) / 1024**2
    return (time.monotonic(), cpu, pss / 1024, vram,
            total('drm-engine-gfx'), total('drm-engine-dec'), capacity)


def measure(pid):
    points = [sample(pid)]
    for _ in range(20):
        time.sleep(.5)
        points.append(sample(pid))
    elapsed = points[-1][0] - points[0][0]
    def pct(i, scale=1):
        return round((points[-1][i] - points[0][i]) / elapsed * 100 / scale, 2)
    def mean(i):
        return round(statistics.mean(s[i] for s in points), 1)
    # Keep cpu_pct in historical top units. cpu_total_pct uses the manager's scale.
    capacity = points[-1][6] - points[0][6]
    share = 100 * (points[-1][1] - points[0][1]) / capacity if capacity > 0 else None
    return dict(cpu_pct=pct(1), cpu_total_pct=round(min(100, share), 2) if share is not None else None,
                pss_mib=mean(2), resident_vram_mib=mean(3),
                gfx_pct=pct(4, 1e9), dec_pct=pct(5, 1e9))


if __name__ == '__main__':
    with subprocess.Popen(sys.argv[1:], stdout=sys.stderr) as worker:
        try:
            time.sleep(5)
            if worker.poll() is not None:
                raise RuntimeError('Worker exited before sampling')
            metrics = measure(worker.pid)
            if worker.wait(timeout=15) != 0:
                raise RuntimeError('Worker failed')
            print(json.dumps(metrics), flush=True)
        finally:
            if worker.poll() is None:
                worker.kill()
