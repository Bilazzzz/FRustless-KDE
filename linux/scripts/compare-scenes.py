#!/usr/bin/env python3
"""Compare two Linux workers on local scenes without publishing paths or frames (Pillow)."""
import argparse
import json
from pathlib import Path
import subprocess
from tempfile import TemporaryDirectory

from PIL import Image, ImageChops, ImageStat


STATS = ('Layers', 'Textures', 'Shaders', 'Effects', 'Particles', 'Puppets', 'Text/Script', 'Audio/Light')


def check_box(box, size):
    x0, y0, x1, y1 = box
    if not (0 <= x0 < x1 <= size[0] and 0 <= y0 < y1 <= size[1]):
        raise ValueError('region must have positive area and be inside the image')
    return tuple(box)


def load_reference(args):
    if len(args.scenes) != 1:
        raise ValueError('a reference applies to exactly one scene')
    width, height = map(int, args.size.split('x'))
    if width <= 0 or height <= 0 or width * height > Image.MAX_IMAGE_PIXELS:
        raise ValueError('invalid reference output size')
    with Image.open(args.reference) as src:
        if args.reference_crop:
            src = src.crop(check_box(args.reference_crop, src.size))
        if src.width * height != src.height * width:
            raise ValueError('crop reference to match the output aspect ratio')
        image = src.convert('RGB').resize((width, height), Image.Resampling.BICUBIC)
    regions = args.region or [(0, 0, width, height)]
    return [(check_box(box, image.size), image.crop(tuple(box))) for box in regions]


def reference_error(image, box, target):
    diff = ImageChops.difference(image.crop(box).convert('RGB'), target)
    return sum(ImageStat.Stat(diff).mean) / 3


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


def render_without_effect(args, scene, out, api, aa):
    # For the stock preview layouts only. Never modify Steam files, not even
    # transiently. In particular, do not write through a scene.json symlink.
    source = scene / 'scene.json'
    try:
        doc = json.loads(source.read_text(encoding='utf-8-sig'))
        effects = [e for obj in doc['objects'] for e in obj.get('effects') or []]
        name = scene.parent.name.lower()
        targets = [e for e in effects if len(effects) == 1 or
                   name in e.get('file', '').replace('\\', '/').lower().split('/')]
        if not targets or (scene / 'scene.pkg').exists():
            raise ValueError('cannot isolate preview effect')
        for effect in targets:
            effect['visible'] = False
    except (KeyError, AttributeError, TypeError, UnicodeError, json.JSONDecodeError) as exc:
        raise ValueError('invalid preview JSON') from exc
    with TemporaryDirectory() as tmp:
        dest = Path(tmp)
        (dest / 'scene.json').write_text(json.dumps(doc), encoding='utf-8')
        for item in scene.iterdir():
            if item != source:
                (dest / item.name).symlink_to(item.absolute())
        return render(args.after, dest, out, args, api, aa)[0]


def compare(args, scene, out, api, aa):
    a, first = render(args.before, scene, out, args, api, aa)
    b, second = render(args.after, scene, out, args, api, aa)
    diff = ImageStat.Stat(ImageChops.difference(a, b))
    row = {
        'max_rgba': [hi for _, hi in diff.extrema],
        'mean_abs_rgb': sum(diff.mean[:3]) / 3,
        'changed_stats': [k for k in (*STATS, 'GPU') if first[k] != second[k]],
        'flat_rgb': any(all(lo == hi for lo, hi in im.getextrema()[:3]) for im in (a, b)),
    }
    if args.effect_previews:
        disabled = render_without_effect(args, scene, out, api, aa)
        effect = ImageChops.difference(b.convert('RGB'), disabled.convert('RGB'))
        row['effect_mae_rgb'] = sum(ImageStat.Stat(effect).mean) / 3
    if args.reference:
        # The same frame can improve globally but regress locally. Keep every
        # region separate; do not turn one screenshot into a pass/fail oracle.
        row['reference_mae_rgb'] = [
            dict(box=box, before=reference_error(a, box, target), after=reference_error(b, box, target))
            for box, target in args.reference
        ]
    return row


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('before')
    parser.add_argument('after')
    parser.add_argument('scenes', nargs='*')
    parser.add_argument('--effect-previews', action='store_true',
                        help='use local effects/*/preview*/ scenes and also compare with each effect off')
    parser.add_argument('--we-assets', required=True)
    parser.add_argument('--backend', choices=['vulkan', 'opengl'], action='append')
    parser.add_argument('--aa', choices=['off', 'fxaa', 'msaa2x', 'msaa4x', 'msaa8x'], action='append')
    parser.add_argument('--size', default='960x540')
    parser.add_argument('--time', type=float, default=6)
    parser.add_argument('--warm-pointer', action='store_true',
                        help='render 18 full-size frames with pointer motion and button changes before capture')
    parser.add_argument('--reference', type=Path, help='local WE screenshot for one scene')
    bounds = ('LEFT', 'TOP', 'RIGHT', 'BOTTOM')
    parser.add_argument('--reference-crop', type=int, nargs=4, metavar=bounds,
                        help='crop screenshot before resizing (exclusive right and bottom)')
    parser.add_argument('--region', type=int, nargs=4, metavar=bounds, action='append',
                        help='measure one box in output pixels; repeat for additional boxes')
    args = parser.parse_args()
    if args.effect_previews:
        if args.scenes or args.reference:
            parser.error('--effect-previews replaces the scene list and cannot use --reference')
        previews = Path(args.we_assets).glob('effects/*/preview*/scene.json')
        args.scenes = sorted(path.parent for path in previews)
    if not args.scenes:
        parser.error('no scenes found')
    if args.reference:
        try:
            args.reference = load_reference(args)
        except (OSError, ValueError, Image.DecompressionBombError) as error:
            parser.error(str(error) if isinstance(error, ValueError) else 'cannot read reference')
    elif args.reference_crop or args.region:
        parser.error('--reference-crop and --region require --reference')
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
                        if (row['flat_rgb'] or any(row['max_rgba']) or row['changed_stats']
                                or row.get('effect_mae_rgb') == 0):
                            status = max(status, 1)
                    except (OSError, ValueError, subprocess.TimeoutExpired) as error:
                        row['error'] = str(error) if isinstance(error, ValueError) else type(error).__name__
                        status = 2
                    print(json.dumps(row), flush=True)
    return status


if __name__ == '__main__':
    raise SystemExit(main())
