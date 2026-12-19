#!/usr/bin/env python3
"""Decode local YouZiPet layers for the NES example; never vendor source artwork."""
import argparse
import contextlib
from collections import Counter
import json
import math
import os
from pathlib import Path
import subprocess
import sys
import tempfile

from PIL import Image, ImageColor


def appearance_rgb(value, palettes):
    value = str(value).strip()
    if len(value) == 6 and all(c in '0123456789abcdefABCDEF' for c in value):
        value = '#' + value
    if not value.startswith('#'):
        try:
            index = int(value)
        except ValueError:
            return None
        value = palettes[index]['color'] if 0 <= index < len(palettes) else ''
    if not value:
        return None
    try:
        return ImageColor.getrgb(value)[:3]
    except ValueError:
        return None


def layer_tint(item, preset, palettes):
    skin = item.get('skin', False)
    value = preset.get('colors', {}).get('skin' if skin else item['category'], '')
    rgb = appearance_rgb(value, palettes)
    if rgb is None:
        return None
    strength = 0.65 if skin else 0.55
    return tuple(1 + (channel / 255 - 1) * strength for channel in rgb)


STACK_CATEGORIES = {'headwear', 'hairAcc', 'ears', 'tail', 'glasses', 'faceAcc',
                  'topAcc', 'streak', 'hairHighlight', 'eyeHighlight', 'sideHair', 'pupil'}


def stack_limit(key):
    return 2 if key in ('sideHair', 'pupil') else 5


def selected_ids(key, value):
    """Keep legacy scalar slots; normalize Android stacks in selection order."""
    if isinstance(value, str):
        return [value] if value else []
    if (key not in STACK_CATEGORIES or not isinstance(value, list)
            or not all(isinstance(entry, str) for entry in value)):
        raise ValueError(f'invalid equipped item ID: {key}')
    return list(dict.fromkeys(entry for entry in value if entry))[:stack_limit(key)]


def _can_dye_item(item, appearance):
    if item.get('skin') or item.get('fixedColor') is True:
        return False
    if item.get('category') == 'pupil':
        dual = appearance.get('pupilHeterochromia')
        if isinstance(dual, dict) and dual.get('enabled'):
            return False
    return item.get('category') in STACK_CATEGORIES


def _item_color_index(item, appearance, palettes):
    if not _can_dye_item(item, appearance):
        return None
    item_id = item.get('id')
    colors = appearance.get('itemColors')
    if not isinstance(colors, dict):
        return None
    index = colors.get(item_id)
    if type(index) is not int or not 0 <= index < len(palettes):
        return None
    return index


def _item_color_rgba(image, sprite, item, index, palettes):
    color = appearance_rgb(str(index), palettes)
    if color is None:
        return image
    if item.get('category') in {'eyes', 'brows', 'mouth', 'glasses'}:
        color = tuple(channel * 0.72 for channel in color)
    base_lum = 162 if item.get('category') in {
        'front', 'back', 'ponytail', 'tuft', 'sideHair', 'streak'} else sprite.get('baseLum', 0)
    try:
        base_lum = float(base_lum)
    except (TypeError, ValueError):
        base_lum = 0.0
    pixels = bytearray(image.tobytes())
    for offset in range(0, len(pixels), 4):
        if pixels[offset + 3] == 0:
            continue
        red, green, blue = pixels[offset:offset + 3]
        lum = red * 0.2126 + green * 0.7152 + blue * 0.0722
        shade = (lum - base_lum) * 0.85
        for channel, source in enumerate((red, green, blue)):
            pixels[offset + channel] = max(0, min(255, round(
                source * 0.08 + (color[channel] + shade) * 0.92)))
    return Image.frombytes('RGBA', image.size, bytes(pixels))


def resize_rgba(image, size):
    """Use an integer reduction before Lanczos on large, alpha-correct downscales."""
    if image.width >= size[0] * 4 and image.height >= size[1] * 4:
        # Pillow's automatic RGBA premultiplication does not forward reducing_gap.
        return image.convert('RGBa').resize(size, Image.Resampling.LANCZOS,
                                            reducing_gap=2.0).convert('RGBA')
    return image.resize(size, Image.Resampling.LANCZOS)


def tint_rgba(image, tint):
    if tint is None:
        return image
    lut = [round(value * factor) for factor in tint for value in range(256)]
    return image.point(lut + list(range(256)))


def _heterochromia_setting(item, appearance):
    item_id = item.get('id')
    category = item.get('category')
    if category == 'pupil':
        key = 'pupilHeterochromia'
    elif category == 'eyes' and item_id != 'l53' and (item_id == 'l51' or item.get('normalEyes')):
        key = 'heterochromia'
    else:
        return None
    setting = appearance.get(key)
    return setting if isinstance(setting, dict) and setting.get('enabled') is True else None


def _heterochromia_rgba(image, sprite, item, appearance, palettes, canvas_width):
    """Apply Android's eye tint to original pixels; preserve alpha."""
    item_id = item.get('id', sprite.get('itemId'))
    if item_id == 'l53':
        return None
    setting = _heterochromia_setting(item, appearance)
    if setting is None:
        return None
    category = item.get('category')
    pupil = category == 'pupil'

    def side_color(side, fallback):
        value = setting.get(side, fallback)
        try:
            numeric = float(value)
        except (TypeError, ValueError):
            numeric = float(fallback)
        if not numeric.is_integer() or numeric <= 0 or numeric >= len(palettes):
            numeric = float(fallback)
        if numeric <= 0 or numeric >= len(palettes):
            return None
        return appearance_rgb(str(int(numeric)), palettes)

    left, right = side_color('left', 7), side_color('right', 5)
    base_lum = sprite.get('baseLum')
    try:
        base_lum = float(base_lum)
        canvas_width = float(canvas_width)
    except (TypeError, ValueError):
        return None
    if (left is None or right is None or not math.isfinite(base_lum)
            or not math.isfinite(canvas_width) or canvas_width <= 0):
        return None

    pixels = bytearray(image.tobytes())
    width = image.width
    scale_x = float(sprite.get('w', width)) / max(1, width)
    eye_midpoint = canvas_width * 0.5
    for offset in range(0, len(pixels), 4):
        alpha = pixels[offset + 3]
        if alpha == 0:
            continue
        red, green, blue = pixels[offset:offset + 3]
        luminance = red * 0.2126 + green * 0.7152 + blue * 0.0722
        if not pupil and luminance > 225:
            continue
        source_x = (offset // 4) % width
        canvas_x = float(sprite.get('x', 0)) + source_x * scale_x
        color = left if canvas_x < eye_midpoint else right
        strength = 1.0 if pupil else 0.72
        shade = (luminance - base_lum) * 0.85
        for channel, source in enumerate((red, green, blue)):
            target = source * 0.08 + (color[channel] * strength + shade) * 0.92
            pixels[offset + channel] = max(0, min(255, round(target)))
    return Image.frombytes('RGBA', image.size, bytes(pixels))


def _hair_gradient_setting(item, appearance):
    setting = appearance.get('hairGradient')
    if (item.get('category') in {'front', 'back', 'ponytail', 'tuft', 'sideHair'}
            and isinstance(setting, dict) and setting.get('enabled') is True):
        return setting
    return None


def _hair_gradient_rgba(image, sprite, item, appearance, palettes, catalog):
    """Apply Android's outfit-wide hair gradient to native source pixels."""
    setting = _hair_gradient_setting(item, appearance)
    if setting is None:
        return None
    count = len(palettes)

    def palette_color(value, fallback):
        try:
            index = int(value)
            if float(value) != index or not 0 <= index < count:
                index = fallback
        except (TypeError, ValueError, OverflowError):
            index = fallback
        return appearance_rgb(str(index), palettes) if index else None

    start = palette_color(setting.get('from', 0), 0)
    end = palette_color(setting.get('to', 28), 28)
    direction = setting.get('direction', 'vertical')
    if direction not in {'vertical', 'horizontal', 'tips'}:
        direction = 'vertical'
    selected_ids = set()
    for category in ('front', 'back', 'ponytail', 'tuft', 'sideHair'):
        value = appearance.get('selected', {}).get(category, '')
        if isinstance(value, list):
            selected_ids.update(entry for entry in value if entry)
        elif isinstance(value, str) and value:
            selected_ids.add(value)
    selected_sprites = [entry for entry in catalog['sprites']
                        if entry.get('itemId') in selected_ids]
    if not selected_sprites:
        return None
    left = min(entry['x'] for entry in selected_sprites)
    top = min(entry['y'] for entry in selected_sprites)
    right = max(entry['x'] + entry['w'] for entry in selected_sprites)
    bottom = max(entry['y'] + entry['h'] for entry in selected_sprites)
    item_id = item.get('id', sprite.get('itemId'))
    base_lum = 162 if item.get('category') in {
        'front', 'back', 'ponytail', 'tuft', 'sideHair'} else sprite.get('baseLum')
    try:
        base_lum = float(base_lum)
    except (TypeError, ValueError):
        return None
    if not math.isfinite(base_lum):
        return None
    px_width, px_height = image.size
    scale_x = float(sprite.get('w', px_width)) / max(1, px_width)
    scale_y = float(sprite.get('h', px_height)) / max(1, px_height)
    pixels = bytearray(image.tobytes())
    for offset in range(0, len(pixels), 4):
        if pixels[offset + 3] == 0:
            continue
        source_x, source_y = (offset // 4) % px_width, (offset // 4) // px_width
        gx = float(sprite.get('x', 0)) + source_x * scale_x
        gy = float(sprite.get('y', 0)) + source_y * scale_y
        t = ((gx - left) / max(1, right - left) if direction == 'horizontal'
             else (gy - top) / max(1, bottom - top))
        if direction == 'tips':
            t = (t - 0.55) / 0.45
        t = max(0.0, min(1.0, t))
        t = t * t * (3.0 - 2.0 * t)
        red, green, blue = pixels[offset:offset + 3]
        luminance = red * 0.2126 + green * 0.7152 + blue * 0.0722
        shade = (luminance - base_lum) * 0.85
        for channel, source in enumerate((red, green, blue)):
            first = (source * 0.08 + (start[channel] + shade) * 0.92
                     if start is not None else source)
            second = (source * 0.08 + (end[channel] + shade) * 0.92
                      if end is not None else source)
            pixels[offset + channel] = max(0, min(255, round(first * (1 - t) + second * t)))
    return Image.frombytes('RGBA', image.size, bytes(pixels))


def load_appearance(path):
    return parse_appearance(path.read_bytes(), path.name)


def parse_appearance(payload, name):
    data = json.loads(payload.decode('utf-8-sig'))
    if not isinstance(data, dict) or not isinstance(data.get('selected'), dict):
        raise ValueError('appearance must contain a selected object')
    colors = data.get('colors', {})
    if not isinstance(colors, dict):
        raise ValueError('appearance colors must be an object')
    for category, key in data['selected'].items():
        if not isinstance(key, str):
            data['selected'][category] = selected_ids(category, key)
    appearance = {'name': name, 'selected': data['selected'], 'colors': colors}
    for key in ('heterochromia', 'pupilHeterochromia', 'hairGradient', 'itemColors'):
        if key in data:
            appearance[key] = data[key]
    return appearance


def appearance_payload(appearance):
    payload = {key: appearance[key] for key in ('selected', 'colors')}
    payload.update((key, appearance[key]) for key in
                   ('heterochromia', 'pupilHeterochromia', 'hairGradient', 'itemColors')
                   if key in appearance)
    return (json.dumps(payload, ensure_ascii=False, indent=2, allow_nan=False) + '\n').encode('utf-8')


def save_appearance(path, appearance):
    """Replace the app-owned save only after the new payload is complete."""
    path.parent.mkdir(mode=0o700, parents=True, exist_ok=True)
    encoded = appearance_payload(appearance)
    temporary = None
    try:
        with tempfile.NamedTemporaryFile(mode='wb', dir=path.parent,
                                         prefix='.appearance-', delete=False) as stream:
            temporary = Path(stream.name)
            stream.write(encoded)
            stream.flush()
            os.fsync(stream.fileno())
        temporary.replace(path)
        return encoded
    finally:
        if temporary is not None:
            temporary.unlink(missing_ok=True)


def expression_layers(catalog, appearance):
    """Return the original expression overrides that are not part of the outfit."""
    items = {item['id']: item for item in catalog['items']}
    sprites = {sprite['id']: sprite for sprite in catalog['sprites']}
    variants = []
    for item_id in ('l55', 'l56', 'l53', 'l57', 'l54', 'u141_closed'):
        item = items.get(item_id)
        if item is None:
            continue
        for key in item['sprites']:
            sprite = sprites.get(key)
            if sprite is None:
                continue
            if item_id == 'u141_closed':
                role = 'idle_blink'
            elif item_id == 'l54':
                role = 'closed_eyes'
            elif item_id in ('l55', 'l53'):
                role = 'smile_eyes' if item_id == 'l55' else 'wow_eyes'
            else:
                role = 'open_mouth' if item_id == 'l56' else 'wow_mouth'
            order = 2 * int(sprite.get('order', 0))
            variants.append((sprite, layer_tint(item, appearance, catalog['palettes']),
                             item['category'] in ('eyes', 'eyeHighlight'), order, role))
    return variants


def outfit_layers(catalog, appearance):
    # Match Godot: equip by ID, not by slot name; missing IDs are skipped.
    selected = appearance['selected']
    equipped = Counter(catalog['skinIds'])
    for key, value in selected.items():
        if key != 'skin':
            equipped.update(selected_ids(key, value))
    dress = next((item for item in catalog['items'] if item['id'] == selected.get('dress')), None)
    items = [item for item in catalog['items'] for _ in range(equipped[item['id']])]
    sprites = {sprite['id']: sprite for sprite in catalog['sprites']}
    first_dress_sprite = sprites.get(dress['sprites'][0]) if dress and dress['sprites'] else None
    dress_order = int(first_dress_sprite.get('order', 0)) if first_dress_sprite else -1
    layers = []
    for item in items:
        for key in item['sprites']:
            sprite = sprites[key]
            order = 2 * int(sprite.get('order', 0))
            if dress_order >= 0 and item['category'] == 'sleeves':
                order = 2 * dress_order - 1
            layers.append((sprite, layer_tint(item, appearance, catalog['palettes']),
                           item['category'] in ('eyes', 'eyeHighlight'), order))
    return layers


def manifest_role(category, item_id):
    """Return the animation role for one outfit sprite."""
    return {
        'sleeves': 'dynamic_sleeves',
        'top': 'dynamic_clothes',
        'dress': 'dynamic_clothes',
        'topAcc': 'dynamic_accessory',
        'eyeHighlight': 'eye_highlight',
    }.get(category, 'dynamic_hands' if item_id in ('l28', 'l29') else
            'base_eyes' if category == 'eyes' else
            'base_mouth' if category == 'mouth' else '')


def write_outfit_bundle(root, catalog, preset, scratch, *, canceled=lambda: False,
                        load_rgba=None, load_scaled=None):
    """Write one bundle into a caller-owned directory; canceled bundles are not usable."""
    layers = outfit_layers(catalog, preset)
    item_by_id = {item['id']: item for item in catalog['items']}
    prepared_layers = []
    for layer, tint, eye_pair, order in layers:
        category = item_by_id.get(layer.get('itemId'), {}).get('category')
        role = manifest_role(category, layer.get('itemId'))
        prepared_layers.append((layer, tint, eye_pair, order, role))
    prepared_layers.extend(expression_layers(catalog, preset))
    bounds = [layer for layer, _, _, _, _ in prepared_layers]
    if not bounds or any(layer['w'] <= 0 or layer['h'] <= 0 for layer in bounds):
        raise ValueError('invalid catalog bounds')
    left = min(layer['x'] for layer in bounds)
    top = min(layer['y'] for layer in bounds)
    width = max(layer['x'] + layer['w'] for layer in bounds) - left
    height = max(layer['y'] + layer['h'] for layer in bounds) - top
    scale = min(212 / width, 156 / height)
    origin_x, origin_y = (288 - width * scale) / 2, 62
    records = []
    role_ids = {'': 0, 'base_eyes': 1, 'base_mouth': 2,
                'smile_eyes': 3, 'open_mouth': 4,
                'wow_eyes': 5, 'wow_mouth': 6, 'closed_eyes': 7,
                'dynamic_sleeves': 8, 'dynamic_clothes': 9,
                'dynamic_accessory': 10, 'dynamic_hands': 11,
                'eye_highlight': 12, 'idle_blink': 13}
    for layer, tint, eye_pair, order, role in prepared_layers:
        if canceled():
            return None
        x = origin_x + (layer['x'] - left) * scale
        y = origin_y + (layer['y'] - top) * scale
        w = max(1, round(layer['w'] * scale))
        h = max(1, round(layer['h'] * scale))
        src = root / 'assets/parts' / Path(layer['src']).name
        item = item_by_id.get(layer.get('itemId'), {})
        item_id = item.get('id', layer.get('itemId'))
        raw_eye = item_id == 'l53' or item.get('fixedColor') is True
        item_color = _item_color_index(item, preset, catalog['palettes'])
        if raw_eye:
            if load_rgba is None:
                with Image.open(src) as image:
                    native = image.convert('RGBA')
            else:
                native = load_rgba(src)
            rgba = resize_rgba(native, (w, h))
        elif item_color is not None:
            if load_rgba is None:
                with Image.open(src) as image:
                    native = image.convert('RGBA')
            else:
                native = load_rgba(src)
            colored = native if item_color == 0 else _item_color_rgba(
                native, layer, item, item_color, catalog['palettes'])
            rgba = resize_rgba(colored, (w, h))
        elif _hair_gradient_setting(item, preset) is not None:
            if load_rgba is None:
                with Image.open(src) as image:
                    native = image.convert('RGBA')
            else:
                native = load_rgba(src)
            gradient = _hair_gradient_rgba(native, layer, item, preset,
                                           catalog['palettes'], catalog)
            if gradient is not None:
                rgba = resize_rgba(gradient, (w, h))
            elif load_scaled is not None:
                rgba = tint_rgba(load_scaled(src, (w, h)), tint)
            else:
                rgba = tint_rgba(resize_rgba(native, (w, h)), tint)
        elif _heterochromia_setting(item, preset) is not None:
            if load_rgba is None:
                with Image.open(src) as image:
                    native = image.convert('RGBA')
            else:
                native = load_rgba(src)
            heterochromia = _heterochromia_rgba(
                native, layer, item, preset, catalog['palettes'],
                catalog.get('canvas', (1525, 2048))[0])
            if heterochromia is not None:
                rgba = resize_rgba(heterochromia, (w, h))
            elif load_scaled is not None:
                rgba = tint_rgba(load_scaled(src, (w, h)), tint)
            else:
                rgba = tint_rgba(resize_rgba(native, (w, h)), tint)
        elif load_scaled is not None:
            rgba = tint_rgba(load_scaled(src, (w, h)), tint)
        else:
            with Image.open(src) as image:
                rgba = tint_rgba(resize_rgba(image.convert('RGBA'), (w, h)), tint)
        cut = w // 2
        parts = [(0, w)] if not eye_pair or cut == 0 else [(0, cut), (cut, w)]
        bone = {'head': 1, 'hair': 2, 'armL': 3, 'armR': 4, 'legL': 5, 'legLLower': 6,
                 'legR': 7, 'legRLower': 8, 'tail': 9}.get(layer.get('bone'), 0)
        for start, end in parts:
            index = len(records)
            (scratch / f'{index}.rgba').write_bytes(rgba.crop((start, 0, end, h)).tobytes())
            records.append(f"{order} {x + start:.6f} {y:.6f} "
                           f"{end - start} {h} {int(eye_pair)} "
                           f"{bone} {role_ids[role]}")
    (scratch / 'layers.txt').write_text('\n'.join(records), encoding='ascii')
    # Godot's root, head, hair, left arm and right arm, hip and knee pivots in PSD coordinates.
    pivots = [(origin_x + (x - left) * scale, origin_y + (y - top) * scale)
              for x, y in ((762, 1305), (762, 985), (762, 680), (708, 1086), (817, 1086),
                           (700, 1280), (675, 1500), (825, 1280), (851, 1500))]
    (scratch / 'rig-scale.txt').write_text(f'{scale:.9f}', encoding='ascii')
    (scratch / 'root-pivot.txt').write_text(
        ' '.join(f'{v:.6f}' for point in pivots for v in point), encoding='ascii')
    # HeadCanvasRect uses the first l49 face sprite, not the equipped hat or hair.
    face = item_by_id.get('l49', {}).get('sprites', [])
    head = next((sprite for sprite in catalog['sprites']
                 if face and sprite['id'] == face[0]), None)
    if head is None:
        center_x, head_top = catalog.get('canvas', (1525, 2048))[0] / 2, 150
        head_w, head_h = 800, 800
    else:
        center_x, head_top = head['x'] + head['w'] / 2, head['y'] - 90
        head_w, head_h = head['w'] + 180, head['h'] + 180
    # Hit testing uses the unposed outfit bounds, excluding expression overrides.
    equipped = [layer for layer, *_ in layers]
    if equipped:
        def canvas_rect(x0, y0, x1, y1):
            return (origin_x + (x0 - left) * scale, origin_y + (y0 - top) * scale,
                    origin_x + (x1 - left) * scale, origin_y + (y1 - top) * scale)

        body_rect = canvas_rect(min(s['x'] for s in equipped), min(s['y'] for s in equipped),
                                max(s['x'] + s['w'] for s in equipped),
                                max(s['y'] + s['h'] for s in equipped))
        head_rect = canvas_rect(center_x - head_w / 2, head_top,
                                center_x + head_w / 2, head_top + head_h)
        (scratch / 'interaction-bounds.txt').write_text(
            ' '.join(f'{v:.6f}' for v in (*body_rect, *head_rect)), encoding='ascii')
    (scratch / 'heart-anchor.txt').write_text(
        f'{origin_x + (center_x - left) * scale:.6f} '
        f'{origin_y + (head_top - top) * scale:.6f} {130 * scale:.6f}',
        encoding='ascii')
    return len(records), len(prepared_layers)


def main(binary=None, run=None, appearance_path=None, argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('checkout', type=Path, help='directory containing data/ and assets/')
    parser.add_argument('--static', action='store_true', help='freeze the open-eyed rest pose')
    parser.add_argument('--prepare-only', action='store_true',
                        help='write a validated layer bundle without launching the renderer')
    parser.add_argument('--output-dir', type=Path, metavar='DIR',
                        help='new directory for a --prepare-only layer bundle')
    selection = parser.add_mutually_exclusive_group()
    selection.add_argument('--appearance', type=Path, metavar='FILE', help='read an original appearance save')
    selection.add_argument('--preset', metavar='NAME', help='select an original wardrobe preset by name')
    selection.add_argument('--list-presets', action='store_true', help='list original wardrobe presets and exit')
    if appearance_path is not None:
        parser.add_argument('--save-appearance', action='store_true',
                            help='save the explicitly selected outfit as the startup outfit')
    if argv is None:
        argv = sys.argv[1:]
    args = parser.parse_args(argv)
    save = getattr(args, 'save_appearance', False)
    if args.output_dir is not None and not args.prepare_only:
        parser.error('--output-dir requires --prepare-only')
    if args.prepare_only and args.output_dir is None:
        parser.error('--prepare-only requires --output-dir')
    if args.output_dir is not None and args.output_dir.exists():
        parser.error(f'output directory already exists: {args.output_dir}')
    if save and args.appearance is None and args.preset is None:
        parser.error('--save-appearance requires --appearance or --preset')
    root = args.checkout
    catalog = json.loads((root / 'data/character_catalog.json').read_text(encoding='utf-8'))
    presets = {entry['name']: entry for entry in catalog['presets']}
    if args.list_presets:
        for name in presets:
            print(name)
        return
    if args.preset is not None and args.preset not in presets:
        parser.error(f'unknown preset {args.preset!r}; use --list-presets')
    preset = presets[args.preset] if args.preset is not None else catalog['presets'][0]
    source_payload = None
    if args.appearance is not None:
        try:
            source_payload = args.appearance.read_bytes()
            preset = parse_appearance(source_payload, args.appearance.name)
        except (OSError, ValueError) as exc:
            parser.error(f'cannot import appearance: {exc}')
    elif args.preset is None and appearance_path is not None:
        try:
            preset = load_appearance(appearance_path)
        except FileNotFoundError:
            pass
        except (OSError, ValueError) as exc:
            print(f'Cannot read saved outfit; using the default preset: {exc}', file=sys.stderr)
    manifest = Path(__file__).resolve().parent.parent / 'Cargo.toml'
    if args.output_dir is None:
        scratch_context = tempfile.TemporaryDirectory(prefix='nes-youzipet-')
    else:
        args.output_dir.mkdir(mode=0o700)
        scratch_context = contextlib.nullcontext(args.output_dir)
    with scratch_context as scratch:
        scratch = Path(scratch)
        count, total = write_outfit_bundle(root, catalog, preset, scratch)
        if save:
            try:
                if args.appearance is None or args.appearance.resolve() != appearance_path.resolve():
                    save_appearance(appearance_path, preset)
            except (OSError, ValueError, RuntimeError) as exc:
                parser.error(f'cannot save appearance: {exc}')
        print(f"Prepared {count} drawable layers from {total} local layers for {preset['name']}", flush=True)
        if args.prepare_only:
            if source_payload is not None:
                (scratch / 'saved.json').write_bytes(source_payload)
            return
        trial_path = None
        if not save and (args.appearance is not None or args.preset is not None):
            trial_path = scratch / 'trial-appearance.json'
            trial_path.write_bytes(appearance_payload(preset))
        command = ['cargo', 'run', '--manifest-path', str(manifest), '--example',
                   'x11_desktop_pet', '--', str(scratch)]
        if binary is not None:
            command = [str(binary), str(scratch)]
        if args.static:
            command.append('--static')
        if trial_path is not None:
            previous = os.environ.get('YOUZIPET_TRIAL_APPEARANCE')
            os.environ['YOUZIPET_TRIAL_APPEARANCE'] = str(trial_path)
            try:
                if run is None:
                    subprocess.run(command, check=True)
                else:
                    run(command)
            finally:
                if previous is None:
                    os.environ.pop('YOUZIPET_TRIAL_APPEARANCE', None)
                else:
                    os.environ['YOUZIPET_TRIAL_APPEARANCE'] = previous
        elif run is None:
            subprocess.run(command, check=True)
        else:
            run(command)


if __name__ == '__main__':
    main()
