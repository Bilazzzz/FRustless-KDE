#!/usr/bin/env python3
"""Regression probe for Workshop scene 3389307845 (local copy, default properties).

Subtract a stationary capture, then look for isolated hot spots along the
ribbon. A missing ribbon must not pass. Requires Pillow; no assets shipped.
"""
import argparse
import json
import math
from pathlib import Path
import subprocess
import tempfile

from PIL import Image, ImageChops


def replay(args, backend, fps, shape, path):
    steps = []
    frames = round(1.1 * fps)
    for i in range(frames + 1):
        if shape == 'sparse' and i % 2:
            continue
        if shape in ('rest', 'loop'):
            r = 96 if shape == 'loop' else 0
            angle = math.tau * i / (frames + 1)
            x, y = (490 + r * math.cos(angle)) / 1920, (745 + r * math.sin(angle)) / 1080
        else:
            x, y = .1 + i / frames * .726, .65
        steps.append(f'{max(0, i / fps - .00001)} {x} {y}')
    command = [args.worker, 'render-scene', args.scene, '--we-assets', args.assets,
               '--backend', backend, '--size', '1920x1080', '--aa', 'off',
               '--time', str(frames / fps), '--pointer', ';'.join(steps), '--out', path]
    # Earlier builds support only 30 Hz; never silently mislabel their output.
    if fps != 30:
        command.extend(['--pointer-fps', str(fps)])
    result = subprocess.run(command, check=True, text=True, stdout=subprocess.PIPE, timeout=90)
    gpu = next(line for line in result.stdout.splitlines() if line.startswith('GPU '))
    if ('(Vulkan,' if backend == 'vulkan' else '(Gl,') not in gpu:
        raise RuntimeError(gpu)
    if fps != 30 and not any(line.lstrip().startswith(f'{1 / fps:.2f}  (')
                             for line in result.stdout.splitlines()) and shape == 'straight':
        raise RuntimeError('worker does not support this --pointer-fps')
    with Image.open(path) as image:
        return image.getchannel('R')


def measure(diff, shape):
    pixel = diff.load()
    if shape == 'loop':
        points = [max(pixel[round(490 + r * math.cos(a)), round(745 + r * math.sin(a))]
                      for r in range(88, 103)) for a in (math.tau * i / 600 for i in range(600))]
    else:
        points = [max(pixel[x, y] for y in range(699, 705)) for x in range(520, 1340)]
    spike = max(points[i] - max(points[i-3], points[i+3]) for i in range(3, len(points)-3))
    return spike, sum(value >= 5 for value in points) / len(points)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('worker')
    parser.add_argument('scene')
    parser.add_argument('assets')
    parser.add_argument('--fps', nargs='+', type=int, choices=(24, 30, 60), default=[30])
    args = parser.parse_args()
    failed = False
    with tempfile.TemporaryDirectory() as tmp:
        path = Path(tmp) / 'frame.png'
        for backend in ('vulkan', 'opengl'):
            for fps in args.fps:
                background = replay(args, backend, fps, 'rest', path)
                for shape in ('straight', 'sparse', 'loop'):
                    frame = replay(args, backend, fps, shape, path)
                    spike, coverage = measure(ImageChops.subtract(frame, background), shape)
                    print(json.dumps(dict(backend=backend, fps=fps, shape=shape,
                                          spike=spike, coverage=round(coverage, 3))), flush=True)
                    failed |= spike > 20 or coverage < .25
    return int(failed)


if __name__ == '__main__':
    raise SystemExit(main())
