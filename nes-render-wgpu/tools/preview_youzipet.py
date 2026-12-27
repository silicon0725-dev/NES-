#!/usr/bin/env python3
"""Decode local YouZiPet layers for the NES example; never vendor source artwork."""
import argparse
import contextlib
from collections import Counter
from copy import deepcopy
import json
import math
import os
import re
from pathlib import Path
import struct
import subprocess
import sys
import tempfile

from PIL import Image, ImageChops, ImageColor, ImageFilter, ImageOps


# Android 2.165.0 wardrobe initializes these colors after loading the stock JSON.
_STOCK_COLORS = ('', '#7fa5df', '#e994b4', '#76c4b6', '#d8b47b', '#a78bda',
                 '#fff5eb', '#455879', '#a58274')
_ANDROID_COLORS = ('', '#a4bdd6', '#e4b9c7', '#b9d6c6', '#e4cba7', '#c9bdd7',
                   '#fff6eb', '#46516c', '#bfa79b')
_EXTRA_COLORS = (
    ('奶茶灰棕', '#b09788'), ('可可深棕', '#988780'), ('栗子红棕', '#bc9a8f'),
    ('暖米金', '#d7c19f'), ('烟粉棕', '#d2b5bd'), ('亚麻灰', '#cdc7b8'),
    ('雾霭蓝', '#a0b6ce'), ('午夜靛', '#7c86a3'), ('青灰绿', '#b0c3b0'),
    ('粉雾紫', '#c9bbd2'), ('奶杏白', '#f2e7d6'), ('草莓奶盖', '#e3b7c6'),
    ('樱桃红', '#cf96a7'), ('黄油米', '#f1e1b5'), ('抹茶奶绿', '#d1ddb9'),
    ('海盐青', '#bdd7d1'), ('雾海蓝', '#c0d5e3'), ('灰丁香', '#d9cce2'),
    ('深巧克力', '#8c8088'), ('樱花淡粉', '#edd0d5'), ('玫瑰灰', '#c4a9ad'),
    ('柔黑', '#4b4e58'), ('墨黑', '#0b0c10'),
)


FANG_ID = 'p52_069'
EYE_WHITE_ID = 'p52_062'


def _fang_available(root, catalog, fang):
    keys = fang.get('sprites')
    if not keys:
        return False
    sprites = {sprite['id']: sprite for sprite in catalog['sprites']}
    for key in keys:
        src = sprites.get(key, {}).get('src')
        if not src or not (root / 'assets/parts' / Path(src).name).is_file():
            return False
    return True


_LOOK_COLORS = ['#839583', '#8c9c8b', '#e1dce5', '#ede3f2']


# Android 2.165.0 replaces the four static catalog slots at runtime. The first
# look's saved RGB references use the four colors registered by load_catalog.
_ANDROID_LOOKS = [
    {
        'allowEmptyWear': True,
        'selected': {'top': '', 'sleeves': '', 'bottom': '', 'dress': 'p52_048', 'topAcc': ['p52_051', 'p83_032'],
                     'legAcc': 'p83_021', 'shoes': 'l33', 'front': 'p66_086', 'back': 'l08', 'ponytail': '',
                     'tuft': '', 'streak': ['p57_080'], 'headwear': ['l04'], 'hairAcc': ['l17', 'p52_112'],
                     'ears': [], 'tail': [], 'glasses': [], 'faceAcc': [], 'eyes': 'p52_066', 'brows': 'l52',
                     'mouth': 'l58', 'sideHair': 'p52_074', 'hairHighlight': ['n096'], 'eyeHighlight': [],
                     'wings': '', 'gloves': '', 'humanEars': '', 'eyeWhite': '', 'pupil': 'p66_072',
                     'skinTone': ''},
        'colors': {'top': 0, 'sleeves': 0, 'bottom': 0, 'dress': 0, 'topAcc': 0, 'legAcc': 0, 'shoes': 0,
                     'front': 23, 'back': 32, 'ponytail': 0, 'tuft': 0, 'streak': 0, 'headwear': 0, 'hairAcc': 0,
                     'ears': 0, 'tail': 0, 'glasses': 0, 'faceAcc': 0, 'eyes': 0, 'brows': 28, 'mouth': 0,
                     'sideHair': 33, 'hairHighlight': 0, 'eyeHighlight': 0, 'wings': 0, 'gloves': 0,
                     'humanEars': 0, 'eyeWhite': 0, 'pupil': 0, 'skinTone': 0},
        'skinTone': 0,
        'skinLinks': {},
        'heterochromia': {'enabled': False, 'left': 7, 'right': 5},
        'hairGradient': {'enabled': False, 'from': 0, 'to': 28, 'direction': 'vertical'},
        'itemColors': {'p83_032': 23, 'p57_080': 34, 'l04': 35},
        'headwearOffsets': {},
        'fangEnabled': False,
        'sideHairFollowsFront': False,
        'name': '青莓来信',
        'hint': '我的保存搭配 · 青莓来信',
    },
    {
        'selected': {'top': '', 'sleeves': 'n058', 'bottom': '', 'dress': 'l35', 'topAcc': ['n062'],
                     'legAcc': 'l32', 'shoes': 'l33', 'front': 'l66', 'back': 'l08', 'ponytail': '', 'tuft': '',
                     'streak': ['n092'], 'headwear': [], 'hairAcc': ['l02'], 'ears': [], 'tail': [], 'glasses': [],
                     'faceAcc': [], 'eyes': 'l51', 'brows': '', 'mouth': 'l58', 'sideHair': 'n083',
                     'hairHighlight': [], 'eyeHighlight': [], 'wings': '', 'gloves': '', 'humanEars': '',
                     'eyeWhite': '', 'pupil': 'p52_091', 'skinTone': ''},
        'colors': {'top': 0, 'sleeves': 6, 'bottom': 0, 'dress': 0, 'topAcc': 0, 'legAcc': 6, 'shoes': 7,
                     'front': 28, 'back': 0, 'ponytail': 0, 'tuft': 0, 'streak': 0, 'headwear': 0, 'hairAcc': 0,
                     'ears': 0, 'tail': 0, 'glasses': 0, 'faceAcc': 0, 'eyes': 0, 'brows': 0, 'mouth': 0,
                     'sideHair': 0, 'hairHighlight': 0, 'eyeHighlight': 0, 'wings': 0, 'gloves': 0, 'humanEars': 0,
                     'eyeWhite': 0, 'pupil': 0, 'skinTone': 0},
        'skinTone': 0,
        'skinLinks': {},
        'heterochromia': {'enabled': False, 'left': 7, 'right': 5},
        'hairGradient': {'enabled': False, 'from': 0, 'to': 28, 'direction': 'vertical'},
        'itemColors': {'l02': 0},
        'headwearOffsets': {},
        'fangEnabled': False,
        'name': '丁香晚风',
        'hint': '我的保存搭配 · 丁香晚风',
    },
    {
        'name': '暮色绒兔',
        'hint': '可可卷发 · 绒兔耳 · 蝴蝶结小礼服',
        'selected': {'top': 'p57_033', 'sleeves': 'p57_036', 'bottom': 'p57_032', 'dress': '',
                     'topAcc': ['p57_043'], 'legAcc': 'p57_037', 'shoes': '', 'front': 'p57_067', 'back': 'l05',
                     'ponytail': 'p57_005', 'tuft': '', 'streak': [], 'headwear': ['p57_072', 'p57_086', 'l20'],
                     'ears': ['p57_014'], 'tail': [], 'glasses': [], 'faceAcc': ['p57_074'], 'eyes': 'p57_050',
                     'brows': '', 'mouth': 'l58', 'sideHair': '', 'hairHighlight': [], 'eyeHighlight': [],
                     'wings': '', 'gloves': '', 'humanEars': '', 'eyeWhite': '', 'pupil': ''},
        'colors': {'top': 0, 'sleeves': 0, 'bottom': 0, 'dress': 0, 'topAcc': 0, 'legAcc': 0, 'shoes': 7,
                     'front': 10, 'back': 10, 'ponytail': 10, 'tuft': 15, 'streak': 0, 'headwear': 23, 'ears': 0,
                     'tail': 0, 'glasses': 0, 'faceAcc': 0, 'eyes': 30, 'brows': 0, 'mouth': 0, 'sideHair': 10,
                     'hairHighlight': 0, 'eyeHighlight': 0, 'wings': 0, 'gloves': 0, 'humanEars': 0, 'eyeWhite': 0,
                     'pupil': 0},
        'itemColors': {'p57_072': 30, 'p57_086': 0, 'l20': 0, 'p57_043': 30, 'p57_074': 5},
    },
    {
        'name': '樱桃奶油',
        'hint': '蓝色短发 · 浣熊耳尾 · 樱桃奶油',
        'selected': {'top': 'l43', 'sleeves': 'l40', 'bottom': 'l36', 'topAcc': 'l44', 'legAcc': 'l32',
                     'shoes': 'l33', 'front': 'l61', 'back': 'l05', 'ponytail': 'l11', 'headwear': ['l18', 'n105'],
                     'ears': ['p52_031'], 'tail': ['p52_030'], 'eyes': 'l51', 'mouth': 'l58'},
        'colors': {'top': 6, 'sleeves': 6, 'bottom': 7, 'topAcc': 2, 'legAcc': 6, 'shoes': 7, 'headwear': 0,
                     'front': 0, 'back': 0, 'ponytail': 0},
    },
]


_STATIC_LOOK_NAMES = ['晴蓝日常', '可可奶茶', '丁香小礼服', '莓糖学院']


def legacy_wardrobe_slots(catalog, defaults):
    """Previous Linux releases saved the full static catalog even for a one-slot edit."""
    static = catalog.get('presets', []) if catalog else []
    if ([p.get('name') for p in static] == _STATIC_LOOK_NAMES
            and [p.get('name') for p in defaults] == [p['name'] for p in _ANDROID_LOOKS]):
        return static
    return []


def wardrobe_defaults(catalog):
    defaults = catalog['presets']
    if ([p.get('name') for p in defaults] != _STATIC_LOOK_NAMES
            or [p['color'] for p in catalog.get('palettes', [])[32:36]] != _LOOK_COLORS):
        return deepcopy(defaults)
    ids = {item['id'] for item in catalog['items']}
    looks = deepcopy(_ANDROID_LOOKS)
    for look in looks:
        for key, value in look['selected'].items():
            if not set(selected_ids(key, value)) <= ids:
                return deepcopy(defaults)
        normalize_appearance_parts(look, catalog=catalog)
    return looks


def initial_wardrobe_look(defaults, presets):
    # Android readyUI prefers the built-in look even after its slot is overwritten.
    for choices in (defaults, presets):
        for look in choices:
            if look.get('name') == '樱桃奶油':
                return deepcopy(look)
    return deepcopy(presets[0])


def _free_color_path(saved):
    return Path(saved).with_name('wardrobe-colors.json')


def _free_color(value):
    if isinstance(value, str) and re.fullmatch(r'#[0-9a-fA-F]{6}', value):
        return value.lower()
    return None


def _disk_colors(path, base):
    try:
        values = json.loads(path.read_text(encoding='utf-8'))
    except FileNotFoundError:
        return []
    except (ValueError, RecursionError) as exc:
        raise OSError('无法解析自定义色板') from exc
    if not isinstance(values, list):
        raise OSError('自定义色板格式错误')
    known = {_free_color(entry.get('color')) for entry in base}
    colors = []
    for value in values:
        color = _free_color(value)
        if color and color not in known:
            colors.append(color)
            known.add(color)
    return colors


def _append_colors(palette, colors):
    palette.extend({'name': '自由选色', 'color': color, 'custom': True} for color in colors)


def load_free_colors(palette, saved):
    try:
        _append_colors(palette, _disk_colors(_free_color_path(saved), palette))
    except OSError:
        return  # A broken palette must not prevent desktop startup.


@contextlib.contextmanager
def _palette_lock(directory):
    directory.mkdir(mode=0o700, parents=True, exist_ok=True)
    if not sys.platform.startswith('linux'):
        yield
        return
    import fcntl
    # Lock a stable inode, not the JSON file replaced by each atomic write.
    fd = os.open(directory, os.O_RDONLY | os.O_DIRECTORY)
    try:
        fcntl.flock(fd, fcntl.LOCK_EX)
        yield
    finally:
        os.close(fd)


def register_free_color(palette, saved, value):
    color = _free_color(value)
    if not color:
        return 0
    for index, entry in enumerate(palette):
        if not entry.get('custom') and _free_color(entry.get('color')) == color:
            return index
    path = _free_color_path(saved)
    base = [entry for entry in palette if not entry.get('custom')]
    local = [entry['color'] for entry in palette if entry.get('custom')]
    with _palette_lock(path.parent):
        colors = _disk_colors(path, base)
        if colors[:len(local)] != local:
            raise OSError('自定义色板已被替换，请重新打开衣橱')
        if color not in colors:
            colors.append(color)
            _replace_save(path, json.dumps(colors).encode('utf-8'))
        _append_colors(palette, colors[len(local):])
        return len(base) + colors.index(color)


def load_catalog(root):
    catalog = json.loads((root / 'data/character_catalog.json').read_text(encoding='utf-8'))
    # Android 2.165.0 unlocks the stock eye white at runtime, not on disk.
    for item in catalog.get('items', []):
        if item.get('id') == EYE_WHITE_ID and item.get('category') == 'eyeWhite':
            item['fixedColor'] = False
            break
    # A partial asset pack must not break both the base mouth and expression sheet.
    fang = next((item for item in catalog.get('items', []) if item['id'] == FANG_ID), None)
    if fang and not _fang_available(root, catalog, fang):
        catalog['items'].remove(fang)
        for group in catalog.get('groups', []):
            if group['key'] == 'mouth':
                group['ids'] = [key for key in group['ids'] if key != FANG_ID]
    palette = catalog.get('palettes', [])
    if tuple(entry['color'] for entry in palette) == _STOCK_COLORS:
        for entry, color in zip(palette, _ANDROID_COLORS):
            entry['color'] = color
        palette.extend({'name': name, 'color': color} for name, color in _EXTRA_COLORS)
        # Preserve the registration order for 青莓来信 across preview and handoff.
        for index, color in enumerate(_LOOK_COLORS, 1):
            palette.append({'name': f'青莓来信 {index}', 'color': color})
    return catalog


def _palette_number(text):
    """Android Number(text) for palette indices, without Python-only digit syntax."""
    text = text.strip()
    if not text:
        return 0
    if not text.isascii() or '_' in text:
        raise ValueError('invalid palette index')
    return int(text, 0) if text.lower().startswith(('0x', '0b', '0o')) else float(text)


def appearance_rgb(value, palettes):
    # Legacy NES accepts bare RGB strings. JSON numbers, even six-digit ones,
    # are palette indices. Android coerces category colors before testing integrality.
    if isinstance(value, str):
        value = value.strip()
        if re.fullmatch('[0-9a-fA-F]{6}', value):
            value = '#' + value
    if not isinstance(value, str) or not value.startswith('#'):
        if isinstance(value, str):
            try:
                value = _palette_number(value)
            except ValueError:
                return None
        index = item_palette_index(value, palettes)
        value = palettes[index]['color'] if index is not None else ''
    if not value:
        return None
    try:
        return ImageColor.getrgb(value)[:3]
    except ValueError:
        return None


def sprite_path(root, sprite):
    """Only a local registry can supply Path objects; JSON always supplies strings."""
    src = sprite['src']
    if isinstance(src, Path) and src.is_absolute():
        return src
    return root / 'assets/parts' / Path(src).name


def side_hair_source(root, catalog, appearance, load_rgba=None, *, dominant_for_path=None):
    """Find the first front sprite's dominant opaque color once per outfit."""
    selected = appearance['selected']
    if (appearance.get('sideHairFollowsFront') is not True or not selected.get('sideHair')
            or _hair_gradient_setting({'category': 'front'}, appearance)
            or appearance_rgb(appearance.get('colors', {}).get('front', ''), catalog['palettes'])):
        return None
    front = next((i for i in catalog['items'] if i['id'] == selected.get('front')), None)
    if not front or not front['sprites']:
        return None
    sprite = next((s for s in catalog['sprites'] if s['id'] == front['sprites'][0]), None)
    if not sprite:
        return None
    path = sprite_path(root, sprite)
    if dominant_for_path is not None:
        return dominant_for_path(path)
    if load_rgba is None:
        with Image.open(path) as source:
            image = source.convert('RGBA')
    else:
        image = load_rgba(path)
    return dominant_opaque_color(image)


def dominant_opaque_color(image):
    # Pillow counts RGBA in native code. Merge alpha variants before choosing
    # the mode, but never use histogram order to break a tie.
    histogram = image.getcolors(8192)
    if histogram is not None:
        totals = Counter()
        for count, (r, g, b, alpha) in histogram:
            if alpha > 240:
                totals[r, g, b] += count
        leaders = totals.most_common(2)
        if not leaders:
            return None
        if len(leaders) == 1 or leaders[0][1] > leaders[1][1]:
            return leaders[0][0]

    # High-diversity images and ties: the first RGB to reach the winning
    # count in scan order wins, not necessarily the first RGB encountered.
    counts = Counter()
    best, color = 0, None
    for r, g, b, alpha in struct.iter_unpack('4B', image.tobytes()):
        if alpha > 240:
            rgb = (r, g, b)
            counts[rgb] += 1
            if counts[rgb] > best:
                best, color = counts[rgb], rgb
    return color


def linked_side_rgba(image, color):
    # A sampled front color replaces the side color without the normal 8% source mix.
    return _shade_pixels(image, color, 162, mix_source=False)


def _category_rgb(item, preset, palettes):
    skin = item.get('skin', False)
    value = preset.get('colors', {}).get('skin' if skin else item['category'], '')
    rgb = appearance_rgb(value, palettes)
    if item['category'] == 'sideHair' and preset.get('sideHairFollowsFront') is True:
        rgb = appearance_rgb(preset.get('colors', {}).get('front', ''), palettes) or rgb
    return rgb


def layer_tint(item, preset, palettes):
    rgb = _category_rgb(item, preset, palettes)
    if rgb is None:
        return None
    strength = 0.65 if item.get('skin') else 0.55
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


def accessory_offset(appearance, item_id):
    """Keep imported offsets within one canvas to bound bone composite allocations."""
    offsets = appearance.get('headwearOffsets')
    value = offsets.get(item_id) if isinstance(offsets, dict) else None
    if not isinstance(value, dict):
        return 0, 0

    def axis(key, limit):
        try:
            number = float(value.get(key, 0))
        except (TypeError, ValueError, OverflowError):
            return 0
        return number if abs(number) <= limit else 0

    return axis('x', 1525), axis('y', 2048)


def accessory_flipped(appearance, item_id):
    offsets = appearance.get('headwearOffsets')
    value = offsets.get(item_id) if isinstance(offsets, dict) else None
    return isinstance(value, dict) and value.get('flip') is True


def accessory_rotation(appearance, item_id):
    offsets = appearance.get('headwearOffsets')
    value = offsets.get(item_id) if isinstance(offsets, dict) else None
    try:
        angle = float(value.get('rotation', 0)) if isinstance(value, dict) else 0
    except (TypeError, ValueError, OverflowError):
        return 0
    return math.fmod(angle, 360) if math.isfinite(angle) else 0


PAIRED_TAILS = frozenset({
    'l10', 'l11', 'l12', 'l15', 'l16', 'n014', 'n015',
    'n017', 'p52_005', 'p52_015', 'p52_016', 'p52_017', 'p52_018', 'p52_020',
    'p52_027', 'p52_028', 'p52_029', 'p57_005', 'p66_005', 'p66_006', 'p66_020',
    'p66_021', 'p66_022', 'p66_025', 'p66_030', 'p66_031', 'p83_003', 'p83_004',
})


def paired_tail(item):
    return (item.get('category') == 'ponytail'
            and (item.get('sourceTemplate') or item.get('id')) in PAIRED_TAILS)


def tail_sides(appearance, item_id):
    settings = appearance.get('ponytailSides')
    value = settings.get(item_id) if isinstance(settings, dict) else None
    if not isinstance(value, dict):
        return True, True
    return value.get('left') is not False, value.get('right') is not False


def ear_halves(image, sprite, item, items, canvas_width):
    """Yield (side, pixels, source x, pivot, angle sign) before accessory transforms.

    Pivots are in original canvas units. Round the cut there first, then map it
    to the raster so scaled halves share one boundary without a duplicated column.
    """
    if item.get('category') != 'ears':
        return
    ref = items.get(item.get('sourceTemplate')) or item
    label = ref.get('label') or ref.get('name') or ''
    drooping = ref.get('id') == 'p57_083' or bool(re.search('垂|折耳|绵羊|羊耳', label))
    x, y, w, h = (sprite[k] for k in ('x', 'y', 'w', 'h'))
    if w <= 0 or h <= 0:
        return
    hanging = drooping and y >= 480
    pivot_y = y + h * (0.16 if hanging else 0.88)
    cut = min(w, max(0, math.floor(canvas_width / 2 - x + 0.5)))
    boundary = math.floor(cut / w * image.width + 0.5)
    for side, (left, right) in enumerate(((0, boundary), (boundary, image.width))):
        if left == right:
            continue
        pivot_x = x + w * ((0.26, 0.74) if hanging else (0.17, 0.83))[side]
        pixels = image if right - left == image.width else image.crop((left, 0, right, image.height))
        yield side, pixels, left, (pivot_x, pivot_y), -1 if drooping else 1


def posed_ear_halves(original, image, x, y, sprite, item, items, appearance, catalog, scale_x, scale_y):
    flip = accessory_flipped(appearance, item['id'])
    angle = accessory_rotation(appearance, item['id'])
    c, s = math.cos(math.radians(angle)), math.sin(math.radians(angle))
    # transform_accessory already moved the sheet center around the item.
    # Map local pivots and half centers through the same flip and rotation.
    def mapped(u, v):
        u -= original.width / 2
        v -= original.height / 2
        if flip:
            u = -u
        return (x + image.width / 2 + c * u - s * v,
                y + image.height / 2 + s * u + c * v)

    for side, part, start, (px, py), sign in ear_halves(
            original, sprite, item, items, catalog.get('canvas', (1525, 2048))[0]):
        pivot = mapped((px - sprite['x']) * scale_x, (py - sprite['y']) * scale_y)
        center = mapped(start + part.width / 2, part.height / 2)
        if flip:
            part = part.transpose(Image.Transpose.FLIP_LEFT_RIGHT)
        if angle:
            part = part.rotate(-angle, resample=Image.Resampling.BICUBIC, expand=True)
        yield (part, center[0] - part.width / 2, center[1] - part.height / 2,
               (side, pivot, -sign if flip else sign))


def clip_tail(image, sprite, item, appearance, catalog, scale):
    if not paired_tail(item):
        return image
    left, right = tail_sides(appearance, item['id'])
    if left and right:
        return image
    # Clip in canvas coordinates, not at the center of an asymmetric sprite.
    split = round((catalog.get('canvas', [1525])[0] // 2 - sprite['x']) * scale)
    split = min(image.width, max(0, split))
    result = image.copy()
    result.paste((0, 0, 0, 0), (split if left else 0, 0, split if right else image.width, image.height))
    return result


def transform_accessory(image, sprite, item, appearance, catalog, scale_x=1, scale_y=1):
    """Apply Android's flip, clockwise rotation and translation, in that order."""
    if item.get('category') not in STACK_CATEGORIES:
        return image, 0, 0
    dx, dy = accessory_offset(appearance, item['id'])
    flip = accessory_flipped(appearance, item['id'])
    angle = accessory_rotation(appearance, item['id'])
    if not flip and not angle:
        return image, dx, dy
    # Rotate each layer's center about the entire accessory, not its own bounds.
    if len(item['sprites']) > 1:
        ids = set(item['sprites'])
        parts = [s for s in catalog['sprites'] if s['id'] in ids]
        cx = (min(s['x'] for s in parts) + max(s['x'] + s['w'] for s in parts)) / 2
        cy = (min(s['y'] for s in parts) + max(s['y'] + s['h'] for s in parts)) / 2
        x = sprite['x'] + sprite['w'] / 2 - cx
        y = sprite['y'] + sprite['h'] / 2 - cy
        u = -x if flip else x
        c, s = math.cos(math.radians(angle)), math.sin(math.radians(angle))
        dx += u * c - y * s - x
        dy += u * s + y * c - y
    if flip:
        image = image.transpose(Image.Transpose.FLIP_LEFT_RIGHT)
    if angle:
        width, height = image.size
        image = image.rotate(-angle, resample=Image.Resampling.BICUBIC, expand=True)
        dx += (width - image.width) / (2 * scale_x)
        dy += (height - image.height) / (2 * scale_y)
    return image, dx, dy


def _can_dye_item(item, appearance):
    if item.get('skin') or item.get('fixedColor') is True:
        return False
    if item.get('category') == 'pupil' and _heterochromia_setting(item, appearance) is not None:
        return False
    return item.get('category') in STACK_CATEGORIES


def item_palette_index(value, palettes):
    """Match Android Number.isInteger: JSON 1.0 is 1, but true and '1' are not."""
    if type(value) is int or (type(value) is float and value.is_integer()):
        if 0 <= value < len(palettes):
            return int(value)
    return None


def _item_color_index(item, appearance, palettes):
    if not _can_dye_item(item, appearance):
        return None
    item_id = item.get('id')
    colors = appearance.get('itemColors')
    if not isinstance(colors, dict):
        return None
    return item_palette_index(colors.get(item_id), palettes)


def _item_color_rgba(image, sprite, item, index, palettes):
    return _shade_rgba(image, sprite, item, appearance_rgb(str(index), palettes))


def _shade_rgba(image, sprite, item, color):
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
    return _shade_pixels(image, color, base_lum, mix_source=True)


def _shade_pixels(image, color, base_lum, *, mix_source):
    pixels = bytearray(image.tobytes())
    # Native words are opaque RGBA keys, never decoded by bit position. Keep alpha
    # in the key and bound this per-sprite table even for high-entropy imports.
    words = memoryview(pixels).cast('I')
    shaded = {}
    for index, original in enumerate(words):
        if original == 0:  # Transparent padding dominates many full-sheet sprites.
            continue
        cached = shaded.get(original)
        if cached is not None:
            words[index] = cached
            continue
        offset = index * 4
        if pixels[offset + 3] == 0:
            continue
        red, green, blue = pixels[offset:offset + 3]
        lum = red * 0.2126 + green * 0.7152 + blue * 0.0722
        shade = (lum - base_lum) * 0.85
        for channel, source in enumerate((red, green, blue)):
            value = color[channel] + shade
            if mix_source:
                value = source * 0.08 + value * 0.92
            pixels[offset + channel] = max(0, min(255, round(value)))
        # Keep exploiting local runs after the first high-detail region fills the table.
        if len(shaded) >= 4096:
            shaded.clear()
        shaded[original] = words[index]
    return Image.frombytes('RGBA', image.size, bytes(pixels))


def resize_rgba(image, size):
    """Use an integer reduction before Lanczos on large, alpha-correct downscales."""
    if image.width >= size[0] * 4 and image.height >= size[1] * 4:
        # Pillow's automatic RGBA premultiplication does not forward reducing_gap.
        return image.convert('RGBa').resize(size, Image.Resampling.LANCZOS,
                                            reducing_gap=2.0).convert('RGBA')
    return image.resize(size, Image.Resampling.LANCZOS)


def category_dye(sprite, item, appearance, palettes):
    # Older NES sheets without a luminance reference keep their multiplicative tint.
    category = item.get('category')
    if (category not in ('eyes', 'brows', 'mouth', 'glasses', 'pupil', 'eyeWhite',
                         'eyeHighlight', 'faceAcc', 'top', 'bottom', 'dress', 'sleeves',
                         'topAcc', 'legAcc', 'gloves', 'shoes', 'headwear', 'hairAcc',
                         'ears', 'humanEars', 'tail', 'wings', 'hairHighlight', 'streak',
                         'front', 'back', 'ponytail', 'tuft', 'sideHair')
            or _hair_gradient_setting(item, appearance) is not None
            or item.get('skin')
            or item.get('fixedColor') or item.get('id') == 'l53'
            or _heterochromia_setting(item, appearance) is not None):
        return None
    base = sprite.get('baseLum')
    if type(base) not in (int, float) or not 0 <= base <= 255:
        return None
    return _category_rgb(item, appearance, palettes)


def shade_category(image, sprite, item, color):
    colored = _shade_rgba(image, sprite, item, color)
    return _restore_teeth(image, colored) if item.get('id') == FANG_ID else colored


def rounded_eye_rgba(image, tint, sprite, item, appearance, catalog, item_color):
    """Android roundEyeImage: tint at native resolution, then soften the silhouette."""
    palettes = catalog['palettes']
    if item_color is not None:
        colored = image if item_color == 0 else _item_color_rgba(
            image, sprite, item, item_color, palettes)
    else:
        colored = _heterochromia_rgba(image, sprite, item, appearance, palettes,
                                      catalog.get('canvas', (1525, 2048))[0])
        if colored is None:
            dye = category_dye(sprite, item, appearance, palettes)
            colored = shade_category(image, sprite, item, dye) if dye else tint_rgba(image, tint)
    return round_eye_image(colored)


def round_eye_image(image):
    """Soften a native sprite before scaling, with or without wardrobe dyes."""
    # Canvas blurs premultiplied pixels against transparent space beyond the edges.
    padded = ImageOps.expand(image.convert('RGBa'), border=4, fill=0)
    blurred = padded.filter(ImageFilter.GaussianBlur(1.1))
    result = blurred.crop((4, 4, image.width + 4, image.height + 4)).convert('RGBA')
    alpha = result.getchannel('A').point(
        [max(0, min(255, math.floor((a - 25.5) / .8 + .5))) for a in range(256)])
    result.putalpha(alpha)
    return result


def tint_fang(image, tint):
    if tint is None:
        return image
    return _restore_teeth(image, tint_rgba(image, tint))


def _restore_teeth(image, colored):
    # Restore the original white teeth before resampling the mouth.
    red, green, blue, _ = image.split()
    minimum = ImageChops.darker(ImageChops.darker(red, green), blue)
    mask = minimum.point([0] * 231 + [255] * 25)
    return Image.composite(image, colored, mask)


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


def _effect_index(value, fallback, palettes, *, allow_original=False):
    """Effect indices accept integral numeric strings; only gradients allow zero."""
    try:
        if isinstance(value, str):
            value = _palette_number(value)
        numeric = 0.0 if value is None else float(value)
    except (TypeError, ValueError, OverflowError):
        return fallback
    minimum = 0 if allow_original else 1
    return int(numeric) if numeric.is_integer() and minimum <= numeric < len(palettes) else fallback


def dual_indices(setting, palettes):
    return (_effect_index(setting.get('left'), 7, palettes),
            _effect_index(setting.get('right'), 5, palettes))


def _effect_colors(indices, palettes):
    return tuple(appearance_rgb(str(i), palettes) if 0 < i < len(palettes) else None
                 for i in indices)


def _dual_colors(setting, palettes):
    return _effect_colors(dual_indices(setting, palettes), palettes)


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

    left, right = _dual_colors(setting, palettes)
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
    # A column belongs to one eye. Equal source pixels on opposite sides must
    # never share a tinted result, even when the split is inside one sprite.
    origin = float(sprite.get('x', 0))
    strength = 1.0 if pupil else 0.72
    left_cache, right_cache = {}, {}
    words = memoryview(pixels).cast('I')
    for x in range(width):
        if origin + x * scale_x < eye_midpoint:
            color, cache = left, left_cache
        else:
            color, cache = right, right_cache
        for index in range(x, len(words), width):
            offset = index * 4
            if pixels[offset + 3] == 0:
                continue
            original = words[index]
            cached = cache.get(original)
            if cached is not None:
                words[index] = cached
                continue
            red, green, blue = pixels[offset:offset + 3]
            luminance = red * 0.2126 + green * 0.7152 + blue * 0.0722
            if pupil or luminance <= 225:
                shade = (luminance - base_lum) * 0.85
                for channel, source in enumerate((red, green, blue)):
                    target = source * 0.08 + (color[channel] * strength + shade) * 0.92
                    pixels[offset + channel] = max(0, min(255, round(target)))
            if len(cache) < 2048:
                cache[original] = words[index]
    return Image.frombytes('RGBA', image.size, bytes(pixels))


def _hair_gradient_setting(item, appearance):
    setting = appearance.get('hairGradient')
    if (item.get('category') in {'front', 'back', 'ponytail', 'tuft', 'sideHair'}
            and isinstance(setting, dict) and setting.get('enabled') is True):
        return setting
    return None


def gradient_indices(setting, palettes):
    """Resolve each endpoint's own fallback before editing or swapping colors."""
    return (_effect_index(setting.get('from'), 0, palettes, allow_original=True),
            _effect_index(setting.get('to', 28), 28, palettes, allow_original=True))


def gradient_direction(setting):
    direction = setting.get('direction')
    return direction if direction in ('vertical', 'horizontal', 'tips') else 'vertical'


def _gradient_parameters(setting, palettes):
    """Normalize imported gradient values for both rendering and cache identity."""
    start, end = _effect_colors(gradient_indices(setting, palettes), palettes)
    return start, end, gradient_direction(setting)


def _selected_hair_sprites(appearance, catalog):
    selected_ids = set()
    for category in ('front', 'back', 'ponytail', 'tuft', 'sideHair'):
        value = appearance.get('selected', {}).get(category, '')
        if isinstance(value, list):
            selected_ids.update(entry for entry in value if entry)
        elif isinstance(value, str) and value:
            selected_ids.add(value)
    return (entry for entry in catalog['sprites'] if entry.get('itemId') in selected_ids)


def _hair_gradient_rgba(image, sprite, item, appearance, palettes, catalog):
    """Apply Android's outfit-wide hair gradient to native source pixels."""
    setting = _hair_gradient_setting(item, appearance)
    if setting is None:
        return None
    start, end, direction = _gradient_parameters(setting, palettes)
    selected_sprites = list(_selected_hair_sprites(appearance, catalog))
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
    # A whole row (or column) shares one smoothstep and one color mapping.
    width, height = image.size
    if direction == 'horizontal':
        count, length, stride, step = width, height, 1, width
        origin, start_at, span = float(sprite.get('x', 0)), left, max(1, right - left)
        scale = float(sprite.get('w', width)) / max(1, width)
    else:
        count, length, stride, step = height, width, width, 1
        origin, start_at, span = float(sprite.get('y', 0)), top, max(1, bottom - top)
        scale = float(sprite.get('h', height)) / max(1, height)
    pixels = bytearray(image.tobytes())
    words = memoryview(pixels).cast('I')
    previous_t = None
    shaded = {}
    for line in range(count):
        t = (origin + line * scale - start_at) / span
        if direction == 'tips':
            t = (t - 0.55) / 0.45
        t = max(0.0, min(1.0, t))
        if (t == 0 and start is None) or (t == 1 and end is None):
            continue
        # In tips mode all rows through 55% of the outfit's hair height
        # share the start color. Drop the table as soon as the blend changes.
        if t != previous_t:
            shaded.clear()
            previous_t = t
        t = t * t * (3.0 - 2.0 * t)
        begin = line * stride
        for index in range(begin, begin + length * step, step):
            offset = index * 4
            if pixels[offset + 3] == 0:
                continue
            original = words[index]
            cached = shaded.get(original)
            if cached is not None:
                words[index] = cached
                continue
            red, green, blue = pixels[offset:offset + 3]
            luminance = red * 0.2126 + green * 0.7152 + blue * 0.0722
            shade = (luminance - base_lum) * 0.85
            for channel, source in enumerate((red, green, blue)):
                first = (source * 0.08 + (start[channel] + shade) * 0.92
                         if start is not None else source)
                second = (source * 0.08 + (end[channel] + shade) * 0.92
                          if end is not None else source)
                pixels[offset + channel] = max(0, min(255, round(first * (1 - t) + second * t)))
            if len(shaded) >= 4096:
                shaded.clear()
            shaded[original] = words[index]
    return Image.frombytes('RGBA', image.size, bytes(pixels))


def load_appearance(path, *, catalog=None):
    return parse_appearance(path.read_bytes(), path.name, catalog=catalog)


def _migrate_headwear(data, catalog):
    # Resolve old mixed headwear stacks before applying the per-category limit.
    selected = data['selected']
    slots = ('ears', 'headwear', 'hairAcc')
    if not any(selected.get(key) for key in slots):
        return
    categories = {it['id']: it['category'] for it in catalog['items']}
    # Older NES packs may define only their own categories (e.g. "hat").
    if not any(category in slots for category in categories.values()):
        return
    stacks = {key: [] for key in slots}
    missing = {key: [] for key in slots}
    for source in slots:
        value = selected.get(source, '')
        if isinstance(value, str):
            value = [value]
        if not isinstance(value, list) or not all(isinstance(k, str) for k in value):
            raise ValueError(f'invalid equipped item ID: {source}')
        for key in value:
            target = categories.get(key)
            if target not in slots:
                # Never equip known non-accessories twice. Keep unknown IDs only
                # in spare slots so unavailable art cannot displace valid pieces.
                if key and key not in categories and len(missing[source]) < stack_limit(source):
                    if key not in missing[source]:
                        missing[source].append(key)
                continue
            stack = stacks[target]
            if not key or key in stack or len(stack) >= stack_limit(target):
                continue
            stack.append(key)
            if source != target:
                if not isinstance(data.get('itemColors'), dict):
                    data['itemColors'] = {}
                data['itemColors'].setdefault(key, data.get('colors', {}).get(source) or 0)
    for slot, stack in stacks.items():
        stack.extend(missing[slot][:stack_limit(slot) - len(stack)])
        if slot in selected or stack:
            if isinstance(selected.get(slot), str) and len(stack) <= 1:
                selected[slot] = stack[0] if stack else ''
            else:
                selected[slot] = stack


_OPTIONAL_APPEARANCE_FIELDS = (
    'heterochromia', 'pupilHeterochromia', 'hairGradient', 'itemColors', 'headwearOffsets',
    'sideHairFollowsFront', 'fangEnabled', 'ponytailSides', 'skinTone', 'customSkinColor', 'skinLinks',
)


def skin_settings(data, catalog=None):
    """Android 2.165.0 skin fields; keep explicit false links distinct from defaults."""
    tone = data.get('skinTone', 0)
    if tone == 6:
        tone = 5
    count = len((catalog or {}).get('skinPalettes', ())) or 6
    tone = item_palette_index(tone, range(count)) or 0
    color = data.get('customSkinColor')
    color = color.lower() if isinstance(color, str) and re.fullmatch('#[0-9A-Fa-f]{6}', color) else ''
    links = data.get('skinLinks')
    valid = None
    if links and catalog is not None and 'items' in catalog:
        valid = {item['id'] for item in catalog['items']}
    flags = {key: value for key, value in links.items()
             if isinstance(key, str) and isinstance(value, bool) and (valid is None or key in valid)
             } if isinstance(links, dict) else {}
    return tone, color, flags


def normalize_appearance_parts(data, *, catalog=None):
    """Normalize a decoded, privately owned appearance without dropping preset metadata."""
    for key, value in zip(('skinTone', 'customSkinColor', 'skinLinks'), skin_settings(data, catalog)):
        if key in data:
            data[key] = value
    if catalog is not None:
        _migrate_headwear(data, catalog)
    for category, key in data['selected'].items():
        if not isinstance(key, str):
            data['selected'][category] = selected_ids(category, key)
    selected = data['selected']
    # Android normalize() keeps top accessories, unlike manually selecting a
    # dress. Never discard separates for a missing dress in a partial pack.
    dress = selected.get('dress')
    if catalog is not None and dress and (selected.get('top') or selected.get('bottom')):
        group = next((g for g in catalog.get('groups', ()) if g['key'] == 'dress'), None)
        if (group is None or dress in group['ids']) and any(
                item['id'] == dress and item.get('category') == 'dress' and not item.get('skin')
                for item in catalog['items']):
            selected.update(top='', bottom='')
    # Android migrateHeadwearInput moved the short wig out of the back-hair slot.
    wig = 'p57_007'
    if selected.get('back') == wig:
        hats = selected_ids('headwear', selected.get('headwear', ''))
        if wig not in hats:
            hats = hats[:stack_limit('headwear') - 1] + [wig]
        selected['headwear'] = hats
        selected['back'] = 'l05'
        if not isinstance(data.get('itemColors'), dict):
            data['itemColors'] = {}
        data['itemColors'].setdefault(wig, data.get('colors', {}).get('back') or 0)
    # Android moved this legacy eye part into the face accessory stack.
    if selected.get('eyes') == 'p57_064':
        previous = selected_ids('faceAcc', selected.get('faceAcc', ''))
        selected['eyes'] = 'l51'
        selected['faceAcc'] = [key for key in previous if key != 'p57_064'][:2] + ['p57_064']
    if selected.get('mouth') == FANG_ID:
        selected['mouth'] = 'l58'
        data['fangEnabled'] = True
    if 'layerOrder' in data:
        data['layerOrder'] = list(layer_order_ids(data))


def parse_appearance(payload, name, *, catalog=None):
    try:
        data = json.loads(payload.decode('utf-8-sig'))
    except RecursionError as exc:
        raise ValueError('appearance nesting is too deep') from exc
    if not isinstance(data, dict) or not isinstance(data.get('selected'), dict):
        raise ValueError('appearance must contain a selected object')
    colors = data.get('colors', {})
    if not isinstance(colors, dict):
        raise ValueError('appearance colors must be an object')
    normalize_appearance_parts(data, catalog=catalog)
    appearance = {'selected': data['selected'], 'colors': colors}
    for key in _OPTIONAL_APPEARANCE_FIELDS:
        if key in data:
            appearance[key] = data[key]
    if 'layerOrder' in data:
        appearance['layerOrder'] = data['layerOrder']
    # Validate only retained fields. JSON decoding accepts lone surrogates and
    # nonfinite numbers that the UTF-8 save format cannot represent.
    try:
        json.dumps(appearance, ensure_ascii=False, allow_nan=False).encode('utf-8')
    except RecursionError as exc:
        raise ValueError('appearance nesting is too deep') from exc
    return {'name': name, **appearance}


def layer_order_ids(appearance):
    ids = appearance.get('layerOrder')
    if not isinstance(ids, list):
        return ()
    return tuple(dict.fromkeys(key for key in ids if isinstance(key, str) and key))


def appearance_payload(appearance):
    payload = {key: appearance[key] for key in ('selected', 'colors')}
    payload.update((key, appearance[key]) for key in
                   _OPTIONAL_APPEARANCE_FIELDS
                   if key in appearance)
    if 'layerOrder' in appearance:
        payload['layerOrder'] = list(layer_order_ids(appearance))
    return (json.dumps(payload, ensure_ascii=False, indent=2, allow_nan=False) + '\n').encode('utf-8')


def save_appearance(path, appearance):
    """Replace the app-owned save only after the new payload is complete."""
    return _replace_save(path, appearance_payload(appearance))


def _replace_save(path, encoded):
    path.parent.mkdir(mode=0o700, parents=True, exist_ok=True)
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


def _mouth_variant(item, fang, appearance):
    if item['id'] == 'l56' and appearance.get('fangEnabled') is True and fang and fang.get('sprites'):
        return fang
    return item


def _foreground_rank(catalog, sprites):
    """Android compresses foreground ranks before adding tiny hair detail offsets."""
    def item_order(item):
        if 'order' in item:
            return float(item['order'])
        first = next(iter(item.get('sprites', ())), None)
        return float(sprites.get(first, {}).get('order', 0))

    count = catalog.get('sourceLayerCount')
    start = min((item_order(it) for it in catalog['items'] if it['category'] == 'sideHair'),
                default=float('inf'))

    def rank(order):
        if count is not None and order >= start:
            return count + 5 + order * .001
        return order

    return rank, item_order


def _equipped_items(catalog, appearance):
    selected = appearance['selected']
    # Old saves may reference the same ID from multiple slots. Composite
    # each catalog item once, retaining its sprites and catalog draw order.
    equipped = set(catalog['skinIds'])
    for key, value in selected.items():
        if key != 'skin':
            equipped.update(selected_ids(key, value))
    return [item for item in catalog['items'] if item['id'] in equipped]


def _default_rank(catalog, appearance, sprites, items, rank, item_order, anchors):
    selected = appearance['selected']
    dress_id = selected.get('dress')
    dress = next((item for item in items if item['id'] == dress_id), None) if dress_id else None
    first_dress_sprite = sprites.get(dress['sprites'][0]) if dress and dress['sprites'] else None
    dress_order = float(first_dress_sprite.get('order', 0)) if first_dress_sprite else -1
    eyes = next((item for item in items if item['category'] == 'eyes'), {})
    # Compute each catalog-wide anchor only if a sprite or manual slot uses it.
    eye_top = front_top = head_top = None
    top = next((it for it in items if it['id'] == selected.get('top')), None)
    candidates = items + anchors
    if any(it['category'] == 'topAcc' for it in candidates):
        bows = {it['id'] for it in catalog['items'] if it['category'] == 'topAcc'
                and (it['id'] == 'n062' or re.search('蝴蝶.*结|领结', it.get('label') or ''))}
        if dress:
            dress_floor = min((item_order(it) for it in catalog['items'] if it['category'] == 'dress'),
                              default=float('inf'))
        bow_front = None
    # Android uses every garment sprite, including unselected multi-sheet outfits.
    # Legacy catalogs without a PSD layer count retain their original dress-relative order.
    garment_ranks = []
    if 'sourceLayerCount' in catalog and any(it['category'] == 'sleeves' for it in candidates):
        garment_ranks = [rank(float(sprites[sid].get('order', 0))) for it in catalog['items']
                         if it['category'] in ('top', 'dress') for sid in it['sprites'] if sid in sprites]

    def default(item, raw):
        nonlocal bow_front, eye_top, front_top, head_top
        base = item.get('sourceTemplate') or item['id']
        cape_anchor = None
        if item.get('rearCape') or base == 'u171_cape':
            back = next((it for it in items if it['id'] == selected.get('back')), None)
            cape_anchor = rank(item_order(back)) if back else max(
                (rank(item_order(it)) for it in catalog['items'] if it['category'] == 'back'),
                default=None)
        if base == 'p66_016':
            # A ponytail can span both rear and foreground sheets (e.g. p52_023).
            hair_top = max((rank(float(sprites[sid].get('order', 0))) for hair in items
                            if hair['category'] in ('back', 'ponytail') for sid in hair['sprites']
                            if sid in sprites), default=float('-inf'))
        order = 2 * rank(raw)
        if cape_anchor is not None:
            order = 2 * (cape_anchor + .15)
        elif base == 'p66_016':
            order = 2 * (max(rank(raw), hair_top) + .15)
        elif base == 'p57_035' and top:
            order = max(order, 2 * (rank(item_order(top)) + .20))
        elif item['category'] == 'topAcc':
            # Lift only accessories in the dress band; rear capes keep their hair anchor.
            z = rank(raw)
            if dress and dress_floor <= z < rank(item_order(dress)):
                z = rank(item_order(dress)) + .10 + (z % 1) * .01
            if base in bows:
                if bow_front is None:
                    bow_front = max(rank(item_order(it)) for it in catalog['items']) + 20
                z = bow_front + z * .001
            order = 2 * z
        elif item['category'] == 'pupil' and eyes:
            offset = {'p66_071': .05, 'p66_072': .051}.get(base, .10 + (raw % 1) * .001)
            order = 2 * (rank(item_order(eyes)) + offset)
        elif item['category'] == 'eyeHighlight':
            if eye_top is None:
                eye_top = max((rank(item_order(it)) for it in catalog['items']
                               if it['category'] == 'eyes'), default=0)
            order = max(order, 2 * eye_top + .5) + (raw % 1) * .002
        elif item['category'] in ('streak', 'hairHighlight'):
            if front_top is None:
                front_top = max((rank(float(sprites[sid].get('order', 0)))
                                 for it in catalog['items'] if it['category'] == 'front'
                                 for sid in it['sprites'] if sid in sprites), default=float('-inf'))
            offset = .00002 if item['category'] == 'hairHighlight' else .00001
            order = max(order, 2 * (front_top + offset + raw * .00000001))
        elif item['category'] == 'tuft':
            if head_top is None:
                head_top = max((rank(item_order(it)) for it in catalog['items']
                                if it['category'] == 'headwear'), default=float('-inf')) + 1
            order = max(order, 2 * head_top + order * .0001)
        elif item['category'] == 'sleeves':
            if dress_order >= 0:
                order = 2 * dress_order - 1
            if garment_ranks:
                if base == 'l48':
                    order = 2 * (max(garment_ranks) + .05)
                else:
                    order = min(order, 2 * (min(garment_ranks) - 1 + raw * .00001))
        return order

    return default


def _layer_ranks(catalog, appearance, sprites, rank, item_order, equipped):
    # Android wardrobe paintRank: explicit items form slots; unlisted items
    # occupy the gap before the first higher original rank. NES doubles ranks.
    ids = layer_order_ids(appearance)
    items = {it['id']: it for it in catalog['items']} if ids else {}
    slots = {key: i for i, key in enumerate(key for key in ids if key in items)}
    ordered = [items[key] for key in slots]
    default_rank = _default_rank(catalog, appearance, sprites, equipped, rank, item_order, ordered)
    if not slots:
        return default_rank, None
    anchors = [default_rank(it, item_order(it)) for it in ordered]

    def custom(item, sprite, default):
        index = slots.get(item['id'])
        if index is not None:
            delta = float(sprite.get('order', 0)) - item_order(item)
            return 2 * (1000 + index + delta * .000001)
        gap = next((i for i, anchor in enumerate(anchors) if anchor > default), len(slots))
        return 2 * (1000 + gap - .1)

    return default_rank, custom


# Android mouthDefinition: the selected copy replaces only its own state.
# l60 closes to p57_059, but selecting p57_059 opens to p57_060.
_MOUTH_FAMILIES = {
    'l56': ('l58', 'l56'), 'l58': ('l58', 'l56'),
    'l57': ('l57', 'l59'), 'l59': ('l57', 'l59'),
    'l60': ('p57_059', 'l60'), FANG_ID: ('l58', FANG_ID),
    'p57_059': ('p57_059', 'p57_060'), 'p57_060': ('p57_059', 'p57_060'),
}


def _tracked_mouth_pair(item):
    selected = item['id']
    if item.get('mouthOpen'):
        return selected, item['mouthOpen']
    template = item.get('sourceTemplate') or selected
    closed, opened = _MOUTH_FAMILIES.get(template, _MOUTH_FAMILIES['l58'])
    return (closed, selected) if template == opened else (selected, opened)


def expression_layers(catalog, appearance, *, tracked_mouth=False):
    """Return the original expression overrides that are not part of the outfit."""
    items = {item['id']: item for item in catalog['items']}
    sprites = {sprite['id']: sprite for sprite in catalog['sprites']}
    rank, item_order = _foreground_rank(catalog, sprites)
    custom = None
    if layer_order_ids(appearance):
        _, custom = _layer_ranks(catalog, appearance, sprites, rank, item_order,
                                 _equipped_items(catalog, appearance))
    return _expression_layers(catalog, appearance, items, sprites, rank, custom, tracked_mouth)


def _expression_layers(catalog, appearance, items, sprites, rank, custom, tracked_mouth=False):
    variants = []
    roles = [('l55', 'smile_eyes'), ('l56', 'open_mouth'), ('l53', 'wow_eyes'),
             ('l57', 'wow_mouth'), ('l54', 'closed_eyes'), ('u141_closed', 'idle_blink')]
    if tracked_mouth:
        selected = appearance.get('selected', {}).get('mouth') or 'l58'
        mouth = items.get(selected) if isinstance(selected, str) else None
        if mouth and mouth['category'] == 'mouth':
            for key, role in zip(_tracked_mouth_pair(mouth), ('tracked_closed', 'tracked_open')):
                if isinstance(key, str) and items.get(key, {}).get('category') == 'mouth':
                    roles.append((key, role))
    for item_id, role in roles:
        item = items.get(item_id)
        if item is None:
            continue
        item = _mouth_variant(item, items.get(FANG_ID), appearance)
        for key in item['sprites']:
            sprite = sprites.get(key)
            if sprite is None:
                continue
            order = 2 * rank(float(sprite.get('order', 0)))
            if custom:
                order = custom(item, sprite, order)
            variants.append((sprite, layer_tint(item, appearance, catalog['palettes']),
                             item['category'] in ('eyes', 'eyeHighlight'), order, role))
    return variants


def outfit_layers(catalog, appearance):
    layers, _ = _ranked_layers(catalog, appearance)
    return layers


def editor_layers(catalog, appearance):
    """Rank equipped parts before manual ordering, including temporarily hidden eye details."""
    layers, _ = _ranked_layers(catalog, dict(appearance, layerOrder=[]), inspecting=True)
    return layers


def _ranked_layers(catalog, appearance, *, inspecting=False, expression_items=None, tracked_mouth=False):
    """Share the same sprite index and rank functions for all layers of one bundle."""
    items = _equipped_items(catalog, appearance)
    sprites = {sprite['id']: sprite for sprite in catalog['sprites']}
    fang = next((item for item in catalog['items'] if item['id'] == FANG_ID), None)
    # Only filter the rendered layers: switching eyes must restore saved details.
    eyes = next((item for item in items if item['category'] == 'eyes'), {})
    # Android marks the two historic closed sheets at runtime, including their copies.
    template = eyes.get('sourceTemplate')
    closed = (eyes.get('closedEyes') is True or eyes.get('id') in ('l54', 'l55')
              or template in ('l54', 'l55') or (template and any(
                  it['id'] == template and it.get('closedEyes') is True for it in catalog['items'])))
    rank, item_order = _foreground_rank(catalog, sprites)
    default, custom = _layer_ranks(catalog, appearance, sprites, rank, item_order, items)
    normal = (eyes.get('id') == 'l51' or (eyes.get('sourceTemplate') or eyes.get('id')) == 'p52_066'
              or eyes.get('normalEyes') is True)
    layers = []
    for item in items:
        if not inspecting:
            # The editor lists the selected mouth, not the temporary fang sheet.
            item = _mouth_variant(item, fang, appearance)
            if item['category'] in ('pupil', 'eyeWhite') and not normal:
                continue
            if item['category'] == 'eyeHighlight' and closed:
                continue
            # Android skips drawing a paired ponytail with both sides hidden.
            # Keep its editor slot and rank anchors, but avoid decoding its sheets.
            if item['category'] == 'ponytail' and paired_tail(item) and not any(tail_sides(appearance, item['id'])):
                continue
        for key in item['sprites']:
            sprite = sprites[key]
            raw = item_order(item) if inspecting else float(sprite.get('order', 0))
            order = default(item, raw)
            if custom:
                order = custom(item, sprite, order)
            layers.append((sprite, layer_tint(item, appearance, catalog['palettes']),
                           item['category'] in ('eyes', 'eyeHighlight', 'pupil', 'eyeWhite'), order))
    variants = []
    if expression_items is not None:
        variants = _expression_layers(catalog, appearance, expression_items, sprites, rank, custom, tracked_mouth)
    return layers, variants


def manifest_role(category, item_id):
    """Return the animation role for one outfit sprite."""
    # The l48 cape must stay above clothing when the arms lift (role 10, not 8).
    if category == 'sleeves' and item_id == 'l48':
        return 'dynamic_accessory'
    return {
        'sleeves': 'dynamic_sleeves',
        'top': 'dynamic_clothes',
        'dress': 'dynamic_clothes',
        'topAcc': 'dynamic_accessory',
        # These details belong to the base eye, not to the replacement expression sheets.
        'pupil': 'base_eyes',
        'eyeWhite': 'base_eyes',
        'eyeHighlight': 'eye_highlight',
    }.get(category, 'dynamic_hands' if item_id in ('l28', 'l29') else
            'base_eyes' if category == 'eyes' else
            'base_mouth' if category == 'mouth' else '')


def skin_linked(item, appearance):
    if item.get('skin') or item.get('category') == 'humanEars':
        return True
    links = appearance.get('skinLinks')
    override = links.get(item.get('id')) if isinstance(links, dict) else None
    return override if isinstance(override, bool) else bool(item.get('skinLinked'))


def skin_overrides_dye(item, appearance):
    """Explicit Android skin settings override dyes, including original tone 0."""
    if not skin_linked(item, appearance):
        return False
    links = appearance.get('skinLinks')
    return ('skinTone' in appearance or 'customSkinColor' in appearance
            or (isinstance(links, dict) and links.get(item.get('id')) is True))


def skin_rgba(image, color, *, body, reference=None):
    """Android skinImage: preserve half the RGB difference from the opaque mode."""
    if reference is None:
        reference = dominant_opaque_color(image) or (0, 0, 0)
    channels = image.split()
    mask = channels[3].point([0] + [255] * 255)
    if not body:
        # Linked accessories retain dark linework, unlike actual body sheets.
        maximum = ImageChops.lighter(ImageChops.lighter(channels[0], channels[1]), channels[2])
        mask = ImageChops.darker(mask, maximum.point([0] * 70 + [255] * 186))
    tables = [max(0, min(255, round(target + (value - base) * .5)))
              for target, base in zip(color, reference) for value in range(256)]
    return Image.composite(image.point(tables + list(range(256))), image, mask)


def render_sprite_rgba(sprite, item, appearance, catalog, tint, front_color,
                       source, size, load_native, load_scaled=None, *, dominant_for_source=None, share_dye=None):
    """Resolve native effects once for both wardrobe previews and desktop bundles.

    The source is opaque: a bundle path or a preview cache revision. Plain tints
    can use scaled pixels directly; native effects must run before resizing.
    """
    item_id = item.get('id', sprite.get('itemId'))

    def scaled_source():
        if load_scaled is not None:
            return load_scaled(source, size)
        return resize_rgba(load_native(source), size)

    def dyed(kind, parameters, paint):
        if share_dye is None:
            return paint()
        # The exchange is scoped to one outfit. A source can still occur in
        # multiple positions, with different eye sides or gradient coordinates.
        geometry = tuple(sprite.get(k) for k in ('x', 'y', 'w', 'h'))
        key = (kind, item_id, item.get('category'), repr(sprite.get('baseLum')),
               geometry, tuple(parameters))
        return share_dye(source, key, paint)

    if skin_overrides_dye(item, appearance):
        tone, custom, _ = skin_settings(appearance)
        color = appearance_rgb(custom or tone, catalog.get('skinPalettes', []))
        if color is not None:
            def paint_skin():
                reference = None
                if dominant_for_source is not None:
                    # No opaque pixels is a cached result too; Android uses black then.
                    reference = dominant_for_source(source) or (0, 0, 0)
                return skin_rgba(load_native(source), color, body=bool(item.get('skin')),
                                 reference=reference)

            return resize_rgba(dyed('skin', color, paint_skin), size)
        # Explicit Android original skin suppresses category dyes. Legacy NES
        # outfits without tone fields retain their colors.skin multiplier.
        return scaled_source()
    if item_id == 'l53' or item.get('fixedColor') is True:
        return scaled_source()

    palettes = catalog['palettes']
    item_color = _item_color_index(item, appearance, palettes)
    if item.get('category') == 'eyes' and item.get('roundEdges') is True:
        rounded = dyed('rounded', (item_color, repr(tint)), lambda: rounded_eye_rgba(
            load_native(source), tint, sprite, item, appearance, catalog, item_color))
        return resize_rgba(rounded, size)

    if front_color is not None and item.get('category') == 'sideHair':
        return resize_rgba(dyed('linked', front_color, lambda: linked_side_rgba(
            load_native(source), front_color)), size)
    if item_color is not None:
        if item_color == 0:
            return scaled_source()
        colored = dyed(
            'item', (item_color,), lambda: _item_color_rgba(
                load_native(source), sprite, item, item_color, palettes))
        return resize_rgba(colored, size)

    setting = _hair_gradient_setting(item, appearance)
    if setting is not None:
        # Android blends the original with itself at 0 → 0. A valid gradient
        # still overrides the category tint; missing hair keeps the fallback.
        if gradient_indices(setting, palettes) == (0, 0):
            if next(_selected_hair_sprites(appearance, catalog), None) is not None:
                return scaled_source()
            return tint_rgba(scaled_source(), tint)
        gradient = dyed('gradient', (), lambda: _hair_gradient_rgba(
            load_native(source), sprite, item, appearance, palettes, catalog))
        if gradient is not None:
            return resize_rgba(gradient, size)
    elif _heterochromia_setting(item, appearance) is not None:
        dual = dyed('dual', (), lambda: _heterochromia_rgba(
            load_native(source), sprite, item, appearance, palettes,
            catalog.get('canvas', (1525, 2048))[0]))
        if dual is not None:
            return resize_rgba(dual, size)
    elif tint is not None:
        dye = category_dye(sprite, item, appearance, palettes)
        if dye is not None:
            return resize_rgba(dyed('category', dye, lambda: shade_category(
                load_native(source), sprite, item, dye)), size)
        if item_id == FANG_ID:
            return resize_rgba(tint_fang(load_native(source), tint), size)

    return tint_rgba(scaled_source(), tint)


def write_outfit_bundle(root, catalog, preset, scratch, *, canceled=lambda: False,
                        load_rgba=None, load_scaled=None, dominant_for_path=None, animate_ears=False,
                        share_dye=None, tracked_mouth=False):
    """Write one bundle into a caller-owned directory; canceled bundles are not usable."""
    item_by_id = {item['id']: item for item in catalog['items']}
    layers, variants = _ranked_layers(catalog, preset, expression_items=item_by_id,
                                       tracked_mouth=tracked_mouth)
    prepared_layers = []
    for layer, tint, eye_pair, order in layers:
        item = item_by_id.get(layer.get('itemId'), {})
        category = item.get('category')
        role_id = layer.get('itemId')
        if category == 'sleeves':
            role_id = item.get('sourceTemplate') or role_id
        role = manifest_role(category, role_id)
        prepared_layers.append((layer, tint, eye_pair, order, role))
    prepared_layers.extend(variants)
    # The manifest accepts i32 only. Rank the combined set so expression overrides
    # and fractional outfit layers share the same ordering without changing file IDs.
    ranks = {z: i for i, z in enumerate(sorted({row[3] for row in prepared_layers}))}
    if all(z == int(z) for z in ranks):
        ranks = {z: int(z) for z in ranks}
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
                'eye_highlight': 12, 'idle_blink': 13,
                'tracked_closed': 14, 'tracked_open': 15}
    if canceled():
        return None

    def native_image(path):
        if load_rgba is not None:
            return load_rgba(path)
        with Image.open(path) as image:
            return image.convert('RGBA')

    front_color = side_hair_source(root, catalog, preset, native_image,
                                   dominant_for_path=dominant_for_path)
    ear_records = []
    mouth_images = {}
    for layer, tint, eye_pair, order, role in prepared_layers:
        if canceled():
            return None
        item = item_by_id.get(layer.get('itemId'), {})
        w = max(1, round(layer['w'] * scale))
        h = max(1, round(layer['h'] * scale))
        src = sprite_path(root, layer)
        # Base, reaction and live roles can reference the same catalog sprite.
        # Keep separate manifest entries, but render each mouth only once per bundle.
        mouth_key = (id(layer), tuple(tint) if tint is not None else None) if item.get('category') == 'mouth' else None
        rgba = mouth_images.get(mouth_key)
        if rgba is None:
            rgba = render_sprite_rgba(layer, item, preset, catalog, tint, front_color,
                                      src, (w, h), native_image, load_scaled,
                                      dominant_for_source=dominant_for_path, share_dye=share_dye)
            if mouth_key is not None:
                mouth_images[mouth_key] = rgba
        rgba = clip_tail(rgba, layer, item, preset, catalog, scale)
        original = rgba
        rgba, dx, dy = transform_accessory(rgba, layer, item, preset, catalog, scale, scale)
        w, h = rgba.size
        x = origin_x + (layer['x'] - left + dx) * scale
        y = origin_y + (layer['y'] - top + dy) * scale
        parts = [(0, w)]
        if eye_pair:
            # Android eyeLayer clips at the canvas midline, not the center of
            # the sprite. Include accessory translation and rotated bounds.
            canvas = catalog.get('canvas')
            cut = w // 2 if not canvas else math.floor(
                (canvas[0] * 0.5 - layer['x'] - dx) * scale + 0.5)
            if 0 < cut < w:
                parts = [(0, cut), (cut, w)]
        bone = {'head': 1, 'hair': 2, 'armL': 3, 'armR': 4, 'legL': 5, 'legLLower': 6,
                 'legR': 7, 'legRLower': 8, 'tail': 9}.get(layer.get('bone'), 0)
        if animate_ears and item.get('category') == 'ears' and bone == 1:
            for part, px, py, (side, (cx, cy), sign) in posed_ear_halves(
                    original, rgba, x, y, layer, item, item_by_id, preset, catalog, scale, scale):
                index = len(records)
                (scratch / f'{index}.rgba').write_bytes(part.tobytes())
                records.append(f'{ranks[order]} {px:.6f} {py:.6f} {part.width} {part.height} 0 1 0')
                ear_records.append(f'{index} {side} {cx:.6f} {cy:.6f} {sign}')
            continue
        for start, end in parts:
            index = len(records)
            part = rgba if start == 0 and end == w else rgba.crop((start, 0, end, h))
            (scratch / f'{index}.rgba').write_bytes(part.tobytes())
            records.append(f"{ranks[order]} {x + start:.6f} {y:.6f} "
                           f"{end - start} {h} {int(eye_pair)} "
                           f"{bone} {role_ids[role]}")
    if animate_ears or (scratch / 'ears.txt').exists():
        (scratch / 'ears.txt').write_text('\n'.join(ear_records), encoding='ascii')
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


def main(binary=None, run=None, appearance_path=None, argv=None, *, extend_catalog=None):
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
    catalog = load_catalog(root)
    if extend_catalog is not None:
        extend_catalog(catalog)
    if appearance_path is not None:
        load_free_colors(catalog.get('palettes', []), appearance_path)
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
            preset = parse_appearance(source_payload, args.appearance.name, catalog=catalog)
        except (OSError, ValueError) as exc:
            parser.error(f'cannot import appearance: {exc}')
    elif args.preset is None and appearance_path is not None:
        try:
            preset = load_appearance(appearance_path, catalog=catalog)
        except (OSError, ValueError) as exc:
            if not isinstance(exc, FileNotFoundError):
                print(f'Cannot read saved outfit; using the default preset: {exc}', file=sys.stderr)
            preset = initial_wardrobe_look(wardrobe_defaults(catalog), catalog['presets'])
    manifest = Path(__file__).resolve().parent.parent / 'Cargo.toml'
    if args.output_dir is None:
        scratch_context = tempfile.TemporaryDirectory(prefix='nes-youzipet-')
    else:
        args.output_dir.mkdir(mode=0o700)
        scratch_context = contextlib.nullcontext(args.output_dir)
    with scratch_context as scratch:
        scratch = Path(scratch)
        count, total = write_outfit_bundle(root, catalog, preset, scratch,
                                           animate_ears=appearance_path is not None,
                                           tracked_mouth=appearance_path is not None)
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
