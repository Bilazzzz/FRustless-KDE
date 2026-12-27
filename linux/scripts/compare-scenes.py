#!/usr/bin/env python3
"""Compare two Linux workers on local scenes without publishing paths or frames (Pillow)."""
import argparse
import json
from pathlib import Path
import subprocess
from tempfile import TemporaryDirectory

from PIL import Image, ImageChops, ImageStat


STATS = ('Layers', 'Textures', 'Shaders', 'Effects', 'Particles', 'Puppets', 'Text/Script', 'Audio/Light')


def render(worker, scene, out, args, api, aa):
    # Use a fresh process and a fresh image, including when a prior render failed.
    out.unlink(missing_ok=True)
    cmd = [worker, 'render-scene', scene, '--we-assets', args.we_assets,
           '--size', args.size, '--time', str(args.time), '--backend', api, '--aa', aa, '--out', out]
    if args.warm_pointer:
        cmd.append('--demo-pointer-move')
    result = subprocess.run(cmd, stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
                            text=True, errors='replace', timeout=60)
    if result.returncode != 0:
        raise ValueError(f'worker exit {result.returncode}')
    report = {}
    for line in result.stdout.splitlines():
        key, _, value = line.partition(':')
        report[key.strip()] = value.strip()
    # An unavailable Vulkan driver normally falls back to GL. That is not an A/B test.
    expected = '(Vulkan,' if api == 'vulkan' else '(Gl,'
    if expected not in report.get('GPU', '') or report.get('AA', '').lower() != aa:
        raise ValueError('unexpected API or AA (check device support and fallback)')
    if not all(report.get(key) for key in STATS):
        raise ValueError('missing layer statistics')
    with Image.open(out) as png:
        if '%dx%d' % png.size != args.size:
            raise ValueError('unexpected image size')
        image = png.convert('RGBA')
    return image, report


def compare(args, scene, out, api, aa):
    a, first = render(args.before, scene, out, args, api, aa)
    b, second = render(args.after, scene, out, args, api, aa)
    diff = ImageStat.Stat(ImageChops.difference(a, b))
    return {
        'max_rgba': [hi for _, hi in diff.extrema],
        'mean_abs_rgb': sum(diff.mean[:3]) / 3,
        'changed_stats': [k for k in (*STATS, 'GPU') if first[k] != second[k]],
        'flat_rgb': any(all(lo == hi for lo, hi in im.getextrema()[:3]) for im in (a, b)),
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('before')
    parser.add_argument('after')
    parser.add_argument('scenes', nargs='+')
    parser.add_argument('--we-assets', required=True)
    parser.add_argument('--backend', choices=['vulkan', 'opengl'], action='append')
    parser.add_argument('--aa', choices=['off', 'fxaa', 'msaa2x', 'msaa4x', 'msaa8x'], action='append')
    parser.add_argument('--size', default='960x540')
    parser.add_argument('--time', type=float, default=6)
    parser.add_argument('--warm-pointer', action='store_true',
                        help='render 18 full-size frames with pointer motion and button changes before capture')
    args = parser.parse_args()
    if args.warm_pointer and args.time < 0.6:
        parser.error('--warm-pointer requires --time >= 0.6')
    status = 0
    with TemporaryDirectory() as tmp:
        for api in args.backend or ['vulkan', 'opengl']:
            for aa in args.aa or ['off', 'msaa4x']:
                for index, scene in enumerate(args.scenes, start=1):
                    row = dict(scene=index, backend=api, aa=aa)
                    if args.warm_pointer:
                        row['warm_pointer'] = True
                    try:
                        row.update(compare(args, scene, Path(tmp) / 'frame.png', api, aa))
                        if row['flat_rgb'] or any(row['max_rgba']) or row['changed_stats']:
                            status = max(status, 1)
                    except (OSError, ValueError, subprocess.TimeoutExpired) as error:
                        row['error'] = str(error) if isinstance(error, ValueError) else type(error).__name__
                        status = 2
                    print(json.dumps(row), flush=True)
    return status


if __name__ == '__main__':
    raise SystemExit(main())
