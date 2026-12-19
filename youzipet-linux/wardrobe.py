"""GTK wardrobe preview with the desktop pet's articulated breath pose."""
from copy import deepcopy
from collections import OrderedDict, deque
from concurrent.futures import Future, ThreadPoolExecutor, wait
from functools import lru_cache
import json
import math
import os
import random
import shutil
import tempfile
import sys
from pathlib import Path
import threading
import time

from PIL import Image
from preview_youzipet import (appearance_rgb, load_appearance, outfit_layers, resize_rgba,
                              save_appearance, tint_rgba, write_outfit_bundle,
                              _hair_gradient_rgba, _hair_gradient_setting,
                              _heterochromia_rgba, _heterochromia_setting,
                              _can_dye_item, _item_color_index, _item_color_rgba,
                              STACK_CATEGORIES, selected_ids, stack_limit)

PREVIEW_PHASE_FRAMES = 32
PREVIEW_CONTENT = (1430, 1730)
PNG_LOGICAL_SIZE = (1525, 2048)
PNG_EXPORT_SIZE = (2143, 2877)
PREVIEW_SIZE = (429, 519)  # 30% of the original studio content box.
PREVIEW_FLOOR = 0.94
PREVIEW_CACHE_LIMIT = 8 * 1024 * 1024
PREVIEW_CACHE_ENTRIES = 6
PREVIEW_PIXBUF_LIMIT = 20 * 1024 * 1024
HANDOFF_GRACE_SECONDS = 0.5
UNDO_HISTORY_LIMIT = 24
SOURCE_CACHE_LIMIT = 24 * 1024 * 1024
SOURCE_CACHE_ENTRY_LIMIT = 3 * 1024 * 1024
_source_images = OrderedDict()
_source_decodes = {}
_source_images_bytes = 0
_source_images_lock = threading.Lock()


def load_source_rgba(path):
    """Decode small local sprites once, with a strict process-wide memory cap."""
    key = _source_key(path)
    return _load_source_rgba(key)


def _source_key(path):
    path = Path(path).resolve()
    stat = path.stat()
    return str(path), stat.st_mtime_ns, stat.st_size


def _sources_current(revisions):
    try:
        return all(_source_key(path) == revision for path, revision in revisions.items())
    except OSError:
        return False


def _load_source_rgba(key):
    global _source_images_bytes
    with _source_images_lock:
        cached = _source_images.get(key)
        if cached is not None:
            _source_images.move_to_end(key)
            return cached
        pending = _source_decodes.get(key)
        if pending is None:
            decode = _source_decodes[key] = Future()
    # A preview, thumbnail and pet bundle can request the same revision at once.
    # Wait outside the lock so unrelated images can still decode in parallel.
    if pending is not None:
        return pending.result()
    try:
        with Image.open(key[0]) as source:
            image = source.convert('RGBA')
        size = image.width * image.height * 4
        if size <= SOURCE_CACHE_ENTRY_LIMIT:
            with _source_images_lock:
                _source_images[key] = image
                _source_images_bytes += size
                while _source_images_bytes > SOURCE_CACHE_LIMIT:
                    _, evicted = _source_images.popitem(last=False)
                    _source_images_bytes -= evicted.width * evicted.height * 4
        decode.set_result(image)
        return image
    except BaseException as exc:
        decode.set_exception(exc)
        raise
    finally:
        with _source_images_lock:
            del _source_decodes[key]


def load_scaled_sprite(path, size):
    return _scaled_for_key(_source_key(path), size)


def _scaled_for_key(key, size):
    if size[0] * size[1] > 32_768:
        return resize_rgba(_load_source_rgba(key), size)
    return _resize_sprite(key, size)


@lru_cache(maxsize=128)
def _resize_sprite(source_key, size):
    # Both consumers tint after resizing; never cache a particular outfit's colors.
    return resize_rgba(_load_source_rgba(source_key), size)


def _lower_worker_priority():
    try:
        thread_id = threading.get_native_id()
        priority = os.getpriority(os.PRIO_PROCESS, thread_id)
        os.setpriority(os.PRIO_PROCESS, thread_id, min(19, priority + 4))
    except (AttributeError, OSError):
        pass

# Original PartCatalog.UiCategories order, not JSON group order.
UI_CATEGORIES = (
    'front', 'back', 'ponytail', 'sideHair', 'tuft', 'streak', 'hairHighlight',
    'headwear', 'hairAcc', 'ears', 'humanEars', 'eyes', 'pupil', 'eyeWhite',
    'eyeHighlight', 'brows', 'mouth', 'glasses', 'faceAcc', 'dress', 'top',
    'sleeves', 'bottom', 'shoes', 'gloves', 'topAcc', 'legAcc', 'tail', 'wings',
)


def wardrobe_groups(catalog):
    groups = {group['key']: group for group in catalog['groups']}
    return [groups[key] for key in UI_CATEGORIES if key in groups]


def wearable_ids(group, items):
    return [key for key in group['ids'] if key in items and not items[key].get('skin')]


def linked_colors(colors, key, value, enabled):
    colors[key] = value
    if enabled and key in ('top', 'sleeves'):
        colors['top'] = value
        colors['sleeves'] = value


def sync_sleeve_color(colors, enabled):
    if enabled and 'top' in colors:
        colors['sleeves'] = colors['top']


def sleeve_link_path(appearance_path):
    return Path(appearance_path).resolve().with_name('wardrobe-settings.json')


def load_sleeve_link(appearance_path):
    try:
        value = json.loads(sleeve_link_path(appearance_path).read_text(encoding='utf-8'))
        return value.get('linkSleeves') is not False if isinstance(value, dict) else True
    except (OSError, ValueError):
        return True


def save_sleeve_link(appearance_path, enabled):
    path = sleeve_link_path(appearance_path)
    path.parent.mkdir(mode=0o700, parents=True, exist_ok=True)
    temporary = None
    try:
        with tempfile.NamedTemporaryFile(mode='w', encoding='utf-8', dir=path.parent,
                                         prefix='.wardrobe-settings-', delete=False) as stream:
            temporary = Path(stream.name)
            json.dump({'linkSleeves': bool(enabled)}, stream)
            stream.write('\n')
            stream.flush()
            os.fsync(stream.fileno())
        temporary.replace(path)
    finally:
        if temporary is not None:
            temporary.unlink(missing_ok=True)


def wardrobe_presets_path(appearance_path):
    return Path(appearance_path).resolve().with_name('wardrobe-presets.json')


def load_wardrobe_presets(path, defaults):
    presets = deepcopy(defaults)
    try:
        saved = json.loads(Path(path).read_text(encoding='utf-8'))
        if not isinstance(saved, list) or len(saved) != len(defaults):
            return presets
        loaded = []
        for index, slot in enumerate(saved):
            if (not isinstance(slot, dict) or not isinstance(slot.get('selected'), dict)
                    or not isinstance(slot.get('colors'), dict)):
                return deepcopy(defaults)
            value = deepcopy(slot)
            for key, entry in slot['selected'].items():
                if not isinstance(entry, str):
                    value['selected'][key] = selected_ids(key, entry)
            name = str(value.get('name') or defaults[index].get('name', '')).strip()[:16]
            value['name'] = name or defaults[index].get('name', f'预设{index + 1}')
            loaded.append(value)
        return loaded
    except (OSError, ValueError, TypeError):
        return presets


def save_wardrobe_presets(path, presets):
    path = Path(path)
    path.parent.mkdir(mode=0o700, parents=True, exist_ok=True)
    encoded = json.dumps(presets, ensure_ascii=False, indent=2, allow_nan=False) + '\n'
    temporary = None
    try:
        with tempfile.NamedTemporaryFile(mode='w', encoding='utf-8', dir=path.parent,
                                         prefix='.wardrobe-presets-', delete=False) as stream:
            temporary = Path(stream.name)
            stream.write(encoded)
            stream.flush()
            os.fsync(stream.fileno())
        temporary.replace(path)
    finally:
        if temporary is not None:
            temporary.unlink(missing_ok=True)


def select_part(selected, key, item_id):
    """Apply Android's manual wardrobe rules without touching stored dyes."""
    if key in STACK_CATEGORIES:
        previous = selected.get(key, '')
        ids = selected_ids(key, previous)
        if not item_id:
            ids.clear()
        elif item_id in ids:
            ids.remove(item_id)
        elif len(ids) < stack_limit(key):
            ids.append(item_id)
        else:
            return
        selected[key] = ids if isinstance(previous, list) or len(ids) > 1 else next(iter(ids), '')
        return
    selected[key] = item_id
    if not item_id:
        return
    if key == 'dress':
        selected.update(top='', bottom='', topAcc='')
    elif key in ('top', 'bottom'):
        selected['dress'] = ''
        if not selected.get('top'):
            selected['top'] = 'l43'


def randomize_appearance(catalog, appearance, rng):
    candidate = deepcopy(appearance)
    candidate['name'] = '随机换了一身！（未保存）'
    items = {item['id']: item for item in catalog['items']}
    for group in wardrobe_groups(catalog):
        if not group['ids']:
            continue
        key = group['key']
        candidate['selected'][key] = rng.choice(wearable_ids(group, items) + [''])
        candidate['colors'][key] = (rng.choice(catalog['palettes'])['color']
                                    if rng.randrange(10) == 0 else '')
    return candidate


def clear_appearance(catalog, appearance):
    """Clear wearable state while retaining the Android baseline face and hair."""
    candidate = deepcopy(appearance)
    selected = {}
    colors = {}
    for group in catalog['groups']:
        key = group['key']
        # NES appearance JSON accepts one string ID per category; keep that public shape.
        selected[key] = ''
        colors[key] = 0
    selected['eyes'] = 'l51'
    selected['mouth'] = 'l58'
    for key in ('front', 'back'):
        group = next((group for group in catalog['groups'] if group['key'] == key), None)
        if group and group.get('ids'):
            selected[key] = group['ids'][0]
    candidate.update({
        'allowEmptyWear': True,
        'selected': selected,
        'colors': colors,
        'itemColors': {},
        'headwearOffsets': {},
        'skinLinks': {},
        'fangEnabled': False,
        'sideHairFollowsFront': False,
        'hairGradient': {'enabled': False},
        'heterochromia': {'enabled': False},
    })
    return candidate


def export_appearance(path, appearance):
    return save_appearance(Path(path), appearance)


def export_transparent_png(path, root, catalog, appearance, elapsed_seconds=0.0):
    """Export the current outfit on Android's full transparent source canvas."""
    target = Path(path)
    target.parent.mkdir(parents=True, exist_ok=True)
    rig = prepare_preview_rig(root, catalog, appearance, size=PNG_EXPORT_SIZE,
                              native_canvas=True)
    frame = render_preview_rig_frame(rig, elapsed_seconds)
    temporary = None
    try:
        with tempfile.NamedTemporaryFile(mode='w+b', dir=target.parent,
                                         prefix='.youzipet-png-', delete=False) as stream:
            temporary = Path(stream.name)
            frame.save(stream, format='PNG')
            stream.flush()
            os.fsync(stream.fileno())
        temporary.replace(target)
        return target
    finally:
        if temporary is not None:
            temporary.unlink(missing_ok=True)


def save_on_close(path, appearance):
    if appearance is None:
        return False
    save_appearance(path, appearance)
    return True


def reload_marker_path(appearance_path):
    return Path(appearance_path).resolve().parent / 'reload-after-wardrobe'


def request_pet_reload(appearance_path):
    marker = reload_marker_path(appearance_path)
    marker.parent.mkdir(mode=0o700, parents=True, exist_ok=True)
    temporary = marker.with_name(f'.{marker.name}.{os.getpid()}.tmp')
    # The pet owns this unique name. Never publish or consume it as a path.
    handoff = os.environ.get('YOUZIPET_WARDROBE_HANDOFF')
    message = f'reload {Path(handoff).name}\n' if handoff else 'reload\n'
    temporary.write_text(message, encoding='utf-8')
    if 'YOUZIPET_PERF' in os.environ:
        print(f'YouZiPet perf: wardrobe publishing ns={time.time_ns()}', file=sys.stderr, flush=True)
    temporary.replace(marker)
    return marker


def _breath_pose_at_phase(phase):
    breath = math.sin(phase / 4.0)
    return 1.0 + breath * 0.012, breath * 1.5, math.sin(phase / 4.0 - 0.5) * 0.5


def breath_pose(elapsed_seconds):
    phase = elapsed_seconds * (88.0 / 60.0) * math.tau
    return _breath_pose_at_phase(phase)


def preview_fit(size):
    width, height = size
    return min(width / PREVIEW_CONTENT[0], height / PREVIEW_CONTENT[1])


def preview_display_size(width, height):
    scale = preview_fit((width, height))
    return tuple(max(1, round(side * scale)) for side in PREVIEW_CONTENT)


def prepare_preview_rig(root, catalog, appearance, size=PREVIEW_SIZE, cancel=None, *,
                        native_canvas=False):
    layers = outfit_layers(catalog, appearance)
    if not layers:
        raise ValueError('没有可预览的部件')
    if not any(sprite['w'] > 0 and sprite['h'] > 0 for sprite, *_ in layers):
        raise ValueError('部件尺寸无效')
    if native_canvas:
        scale_x = size[0] / PNG_LOGICAL_SIZE[0]
        scale_y = size[1] / PNG_LOGICAL_SIZE[1]
        x0 = y0 = 0.0
    else:
        scale_x = scale_y = preview_fit(size)
        x0 = size[0] * 0.5 - 762.0 * scale_x
        y0 = size[1] * PREVIEW_FLOOR - 1684.0 * scale_y
    prepared = []
    revisions = {}
    items = {item['id']: item for item in catalog['items']}
    for sprite, tint, _, order in sorted(layers, key=lambda layer: layer[3]):
        if cancel is not None and cancel.is_set():
            return None
        source = root / 'assets/parts' / Path(sprite['src']).name
        target = max(1, round(sprite['w'] * scale_x)), max(1, round(sprite['h'] * scale_y))
        revisions[source] = _source_key(source)
        item = items.get(sprite.get('itemId'), {})
        raw_eye = item.get('id', sprite.get('itemId')) == 'l53' or item.get('fixedColor') is True
        item_color = _item_color_index(item, appearance, catalog['palettes'])
        if (raw_eye or item_color is not None
                or _hair_gradient_setting(item, appearance) is not None
                or _heterochromia_setting(item, appearance) is not None):
            native = _load_source_rgba(revisions[source])
            if raw_eye:
                image = resize_rgba(native, target)
            elif item_color is not None:
                colored = native if item_color == 0 else _item_color_rgba(
                    native, sprite, item, item_color, catalog['palettes'])
                image = resize_rgba(colored, target)
            elif _hair_gradient_setting(item, appearance) is not None:
                gradient = _hair_gradient_rgba(native, sprite, item, appearance,
                                               catalog['palettes'], catalog)
                image = (resize_rgba(gradient, target) if gradient is not None
                         else tint_rgba(_scaled_for_key(revisions[source], target), tint))
            else:
                heterochromia = _heterochromia_rgba(
                    native, sprite, item, appearance, catalog['palettes'],
                    catalog.get('canvas', (1525, 2048))[0])
                image = (resize_rgba(heterochromia, target) if heterochromia is not None
                         else tint_rgba(_scaled_for_key(revisions[source], target), tint))
        else:
            image = tint_rgba(_scaled_for_key(revisions[source], target), tint)
        x = x0 + sprite['x'] * scale_x
        y = y0 + sprite['y'] * scale_y
        bone = sprite.get('bone', 'root')
        if prepared and prepared[-1][0] == bone:
            prepared[-1][1].append((image, x, y))
        else:
            prepared.append((bone, [(image, x, y)]))
    groups = []
    for bone, members in prepared:
        left = min(x for _, x, _ in members)
        top = min(y for _, _, y in members)
        right = max(x + image.width for image, x, _ in members)
        bottom = max(y + image.height for image, _, y in members)
        bounds = (math.floor(left), math.floor(top), math.ceil(right), math.ceil(bottom))
        group = Image.new('RGBA', (bounds[2] - bounds[0], bounds[3] - bounds[1]))
        for image, x, y in members:
            group.alpha_composite(image, (round(x - bounds[0]), round(y - bounds[1])))
        groups.append((group, bounds[0], bounds[1], bone))
    pivots = {
        name: (x0 + px * scale_x, y0 + py * scale_y)
        for name, (px, py) in {
            'root': (762.0, 1684.0),
            'head': (762.0, 985.0),
            'hair': (762.0, 680.0),
        }.items()
    }
    return {'size': size, 'layers': groups, 'pivots': pivots,
            'transformed': [None] * len(groups), 'frames': {}, 'revisions': revisions,
            'cancel': threading.Event()}


def _rotate_about(image, center, pivot, degrees):
    if abs(degrees) < 1e-8:
        return image, center
    radians = math.radians(degrees)
    sine, cosine = math.sin(radians), math.cos(radians)
    dx, dy = center[0] - pivot[0], center[1] - pivot[1]
    rotated_center = (pivot[0] + cosine * dx - sine * dy,
                      pivot[1] + sine * dx + cosine * dy)
    rotated = image.rotate(-degrees, resample=Image.Resampling.BICUBIC, expand=True,
                           fillcolor=(0, 0, 0, 0))
    return rotated, rotated_center


def _preview_frame_key(elapsed_seconds):
    phase = elapsed_seconds * (88.0 / 60.0) * math.tau
    breath_cycle = 4.0 * math.tau
    return round((phase % breath_cycle) * PREVIEW_PHASE_FRAMES / breath_cycle) % PREVIEW_PHASE_FRAMES


def cached_preview_rig_frame(rig, elapsed_seconds):
    key = _preview_frame_key(elapsed_seconds)
    frame = rig['frames'].get(key)
    if frame is not None:
        return frame
    available = rig['frames']
    # The warmer can add frames while GTK is choosing the nearest one.
    nearest = min(tuple(available), key=lambda candidate:
                  min((key - candidate) % PREVIEW_PHASE_FRAMES, (candidate - key) % PREVIEW_PHASE_FRAMES))
    return available[nearest]


def warm_preview_rig(rig, start_seconds):
    start_key = _preview_frame_key(start_seconds)
    cancel = rig['cancel']

    def build():
        try:
            thread_id = threading.get_native_id()
            priority = os.getpriority(os.PRIO_PROCESS, thread_id)
            os.setpriority(os.PRIO_PROCESS, thread_id, min(19, priority + 2))
        except (AttributeError, OSError):
            pass
        for offset in range(PREVIEW_PHASE_FRAMES):
            if cancel.is_set():
                break
            key = (start_key + offset) % PREVIEW_PHASE_FRAMES
            if key not in rig['frames']:
                elapsed = key * (4.0 * 60.0 / (PREVIEW_PHASE_FRAMES * 88.0))
                render_preview_rig_frame(rig, elapsed)
            time.sleep(0.005)

    worker = threading.Thread(target=build, name='wardrobe-preview-cache', daemon=True)
    worker.start()
    return worker


def render_preview_rig_frame(rig, elapsed_seconds):
    frame_key = _preview_frame_key(elapsed_seconds)
    cached_frame = rig['frames'].get(frame_key)
    if cached_frame is not None:
        return cached_frame
    scale_y, head_degrees, hair_degrees = _breath_pose_at_phase(
        frame_key * (4.0 * math.tau) / PREVIEW_PHASE_FRAMES)
    canvas = Image.new('RGBA', rig['size'])
    root_pivot = rig['pivots']['root']
    head_pivot = rig['pivots']['head']
    hair_pivot = rig['pivots']['hair']
    for index, (source, x, y, bone) in enumerate(rig['layers']):
        key = (round(head_degrees * 10),
               round(hair_degrees * 10) if bone == 'hair' else 0) \
            if bone in ('head', 'hair') else ()
        cached = rig['transformed'][index]
        if cached is None or cached[0] != key:
            image = source
            center = (x + image.width * 0.5, y + image.height * 0.5)
            if bone == 'head' or bone == 'hair':
                image, center = _rotate_about(image, center, head_pivot, key[0] / 10.0)
            if bone == 'hair':
                image, center = _rotate_about(image, center, hair_pivot, key[1] / 10.0)
            cached = (key, image, center)
            rig['transformed'][index] = cached
        _, image, center = cached
        canvas.alpha_composite(image, (round(center[0] - image.width * 0.5),
                                       round(center[1] - image.height * 0.5)))
    if abs(scale_y - 1.0) < 1e-8:
        rig['frames'][frame_key] = canvas
        return canvas
    inverse_scale = 1.0 / scale_y
    frame = canvas.transform(
        rig['size'], Image.Transform.AFFINE,
        (1.0, 0.0, 0.0, 0.0, inverse_scale,
         root_pivot[1] * (1.0 - inverse_scale)),
        resample=Image.Resampling.BICUBIC, fillcolor=(0, 0, 0, 0))
    rig['frames'][frame_key] = frame
    return frame


def render_preview(root, catalog, appearance, size=(320, 400)):
    rig = prepare_preview_rig(root, catalog, appearance, size)
    return render_preview_rig_frame(rig, 0.0)


def render_thumbnail(root, sprites, item, size=(200, 150)):
    canvas_width, canvas_height = size
    if canvas_width <= 0 or canvas_height <= 0:
        raise ValueError('缩略图尺寸必须为正数')
    layers = []
    for key in item['sprites']:
        sprite = sprites.get(key)
        if not sprite or not sprite.get('src') or sprite['w'] <= 0 or sprite['h'] <= 0:
            continue
        try:
            layers.append((sprite, load_source_rgba(
                root / 'assets/parts' / Path(sprite['src']).name)))
        except OSError:
            continue
    if not layers:
        return None
    left = min(s['x'] for s, _ in layers)
    top = min(s['y'] for s, _ in layers)
    width = max(s['x'] + s['w'] for s, _ in layers) - left
    height = max(s['y'] + s['h'] for s, _ in layers) - top
    scale = min(canvas_width * 0.89 / width, canvas_height * (128 / 150) / height)
    x0, y0 = round((canvas_width - width * scale) / 2), round((canvas_height - height * scale) / 2)
    canvas = Image.new('RGBA', size)
    for sprite, source in layers:
        image = resize_rgba(source, (max(1, round(sprite['w'] * scale)),
                                     max(1, round(sprite['h'] * scale))))
        canvas.alpha_composite(image, (x0 + round((sprite['x'] - left) * scale),
                                       y0 + round((sprite['y'] - top) * scale)))
    return canvas


def theme_css(dark):
    bg, panel, ink, hover, border = (
        ('#211c1f', '#2b2528', '#f2e7eb', '#3a3135', '#3d3339') if dark else
        ('#f7edeb', '#ffffff', '#3d2f35', '#fbe3e8', '#f0dcd8'))
    return f"""
    #nes-wardrobe {{ background-color: {bg}; color: {ink}; }}
    #nes-wardrobe label {{ color: {ink}; }}
    #nes-wardrobe button {{ background-image: none; background-color: {panel};
                            color: {ink}; border-color: {border}; }}
    #nes-wardrobe button:hover {{ background-color: {hover}; }}
    #wardrobe-part, #wardrobe-part flowboxchild {{ background-color: {bg}; padding: 0; }}
    #wardrobe-part button {{ padding: 4px 6px; border-radius: 6px;
                             border: 2px solid {border}; }}
    #wardrobe-part button:checked {{ background-color: {hover}; border-color: #d06e8a; }}
    #wardrobe-part button:checked label {{ font-weight: bold; }}
    #nes-wardrobe button.swatch {{ min-width: 22px; min-height: 24px;
                                  padding: 2px 3px; border: 2px solid {border};
                                  border-radius: 6px; }}
    #nes-wardrobe button.swatch:checked {{ border-color: #d06e8a; background-color: {hover}; }}
    #nes-wardrobe button.commit {{ background-color: #d06e8a; }}
    #nes-wardrobe button.commit label {{ color: #ffffff; }}
    #nes-wardrobe button:disabled label {{ opacity: 0.5; }}
    """.encode('ascii')


def appearance_key(appearance, palettes):
    """Compare all currently rendered outfit state without rewriting imported saves."""
    parts = frozenset((key, tuple(selected_ids(key, item)))
                      for key, item in appearance['selected'].items() if item)
    colors = frozenset(
        (key, rgb) for key, value in appearance['colors'].items()
        if (rgb := appearance_rgb(value, palettes)) is not None
    )
    dual = []
    for key in ('heterochromia', 'pupilHeterochromia'):
        value = appearance.get(key)
        if not isinstance(value, dict) or value.get('enabled') is not True:
            dual.append((False,))
            continue
        indexes = []
        for side, fallback in (('left', 7), ('right', 5)):
            try:
                index = int(value.get(side, fallback))
                if float(value.get(side, fallback)) != index or index <= 0 or index >= len(palettes):
                    index = fallback
            except (TypeError, ValueError, OverflowError):
                index = fallback
            indexes.append(appearance_rgb(str(index), palettes))
        dual.append((True, *indexes))
    gradient = appearance.get('hairGradient')
    if not isinstance(gradient, dict) or gradient.get('enabled') is not True:
        gradient_key = (False,)
    else:
        def gradient_index(side, fallback):
            try:
                index = int(gradient.get(side, fallback))
                if float(gradient.get(side, fallback)) != index or not 0 <= index < len(palettes):
                    index = fallback
            except (TypeError, ValueError, OverflowError):
                index = fallback
            return appearance_rgb(str(index), palettes) if index else None
        direction = gradient.get('direction', 'vertical')
        if direction not in {'vertical', 'horizontal', 'tips'}:
            direction = 'vertical'
        gradient_key = (True, gradient_index('from', 0), gradient_index('to', 28), direction)
    item_colors = appearance.get('itemColors')
    rendered_item_colors = tuple(sorted(
        (item_id, index) for item_id, index in item_colors.items()
        if type(index) is int and 0 <= index < len(palettes)
    )) if isinstance(item_colors, dict) else ()
    return parts, colors, tuple(dual), gradient_key, rendered_item_colors


def push_undo_snapshot(history, previous, current, palettes):
    """Remember a distinct rendered outfit, retaining the newest 24 states."""
    if appearance_key(previous, palettes) == appearance_key(current, palettes):
        return False
    history.append(deepcopy(previous))
    del history[:-UNDO_HISTORY_LIMIT]
    return True


def open_wardrobe(root, saved, *, show_pipe=None):
    handoff = os.environ.get('YOUZIPET_WARDROBE_HANDOFF')
    if handoff is None:
        return _open_wardrobe(root, saved, show_pipe=show_pipe)
    handoff = Path(handoff)
    with tempfile.TemporaryDirectory(prefix='.wardrobe-', dir=handoff.parent) as scratch:
        return _open_wardrobe(root, saved, show_pipe=show_pipe,
                              handoff=handoff, scratch=Path(scratch))


def _open_wardrobe(root, saved, *, show_pipe=None, handoff=None, scratch=None):
    import gi
    gi.require_version('Gtk', '3.0')
    gi.require_version('GdkPixbuf', '2.0')
    from gi.repository import GdkPixbuf, GLib, Gtk, Pango

    if not Gtk.init_check()[0]:
        raise RuntimeError('无法打开 GTK 显示')
    catalog = json.loads((root / 'data/character_catalog.json').read_text(encoding='utf-8'))
    default_presets = deepcopy(catalog['presets'])
    preset_file = wardrobe_presets_path(saved)
    presets = load_wardrobe_presets(preset_file, default_presets)
    catalog['presets'] = presets
    window = Gtk.Window(title='YouZiPet Linux — 换装')
    window.set_name('nes-wardrobe')
    provider = Gtk.CssProvider()
    screen = window.get_screen()
    theme = Gtk.Button()
    theme.set_name('wardrobe-theme')
    # Each GTK process has its own handoff, but the private parent lasts for one pet.
    theme_path = handoff.parent / 'wardrobe-theme' if handoff is not None else None

    def read_theme():
        if theme_path is None:
            return False
        try:
            return theme_path.read_bytes() == b'dark'
        except OSError:
            return False

    dark = read_theme()

    def apply_theme():
        provider.load_from_data(theme_css(dark))
        theme.set_label('日间' if dark else '夜间')
        theme.set_tooltip_text('切换到浅色模式' if dark else '切换到深色模式')

    def toggle_theme(_):
        nonlocal dark
        dark = not dark
        apply_theme()
        if theme_path is not None:
            try:
                pending = scratch / 'theme'
                pending.write_bytes(b'dark' if dark else b'light')
                pending.replace(theme_path)
            except OSError as exc:
                print(f'Cannot remember wardrobe theme: {exc}', file=sys.stderr)

    apply_theme()
    theme.connect('clicked', toggle_theme)
    box = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=8, margin=12)
    window.add(box)
    combo = Gtk.ComboBoxText()
    combo.append_text('选择原版预设…')
    for preset in presets:
        combo.append_text(preset['name'])
    combo.set_active(0)
    toolbar = Gtk.Box(spacing=8)
    toolbar.pack_start(combo, True, True, 0)
    manage_presets = Gtk.ToggleButton(label='管理预设')
    manage_presets.set_name('wardrobe-preset-manage')
    toolbar.pack_start(manage_presets, False, False, 0)
    commit = Gtk.Button(label='保存并关闭')
    commit.get_style_context().add_class('commit')
    commit.set_sensitive(False)
    toolbar.pack_end(commit, False, False, 0)
    toolbar.pack_end(theme, False, False, 0)
    box.pack_start(toolbar, False, False, 0)
    preset_actions = Gtk.Box(spacing=8)
    preset_actions.set_no_show_all(True)
    save_slot_button = Gtk.Button(label='保存当前到槽位')
    save_slot_button.set_name('wardrobe-preset-save')
    rename_slot_button = Gtk.Button(label='改名')
    rename_slot_button.set_name('wardrobe-preset-rename')
    reset_slot_button = Gtk.Button(label='恢复默认')
    reset_slot_button.set_name('wardrobe-preset-reset')
    for slot_button in (save_slot_button, rename_slot_button, reset_slot_button):
        preset_actions.pack_start(slot_button, True, True, 0)
    box.pack_start(preset_actions, False, False, 0)
    groups = wardrobe_groups(catalog)
    items = {item['id']: item for item in catalog['items']}
    category = Gtk.ComboBoxText()
    category.set_name('wardrobe-category')
    for group in groups:
        category.append(group['key'], f"{group['name']}  {len(wearable_ids(group, items))}")
    category.set_active(0)
    window.set_default_size(854, 640)
    studio = Gtk.Box(spacing=12)
    box.pack_start(studio, True, True, 0)
    browser = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=8)
    studio.pack_start(browser, True, True, 0)
    browser.pack_start(category, False, False, 0)
    scroll = Gtk.ScrolledWindow()
    scroll.set_policy(Gtk.PolicyType.NEVER, Gtk.PolicyType.AUTOMATIC)
    scroll.set_min_content_width(168)
    browser.pack_start(scroll, True, True, 0)
    part = Gtk.FlowBox()
    part.set_name('wardrobe-part')
    part.set_selection_mode(Gtk.SelectionMode.NONE)
    part.set_min_children_per_line(1)
    part.set_max_children_per_line(6)
    part.set_homogeneous(True)
    part.set_column_spacing(4)
    part.set_row_spacing(4)
    part.set_valign(Gtk.Align.START)
    scroll.add(part)

    class PreviewImage(Gtk.Image):
        # The displayed pixbuf must not raise the minimum size after enlarging.
        preferred_width = 320
        resize_source = None

        def fit_panel(self, studio, allocation):
            width, _ = preview_display_size(round(allocation.width * 0.42), allocation.height)
            width = max(240, width)
            if width != self.preferred_width:
                self.preferred_width = width
                # GTK may ignore queue_resize() inside size-allocate.
                if self.resize_source is None:
                    self.resize_source = GLib.idle_add(self.request_layout)

        def request_layout(self):
            self.resize_source = None
            self.queue_resize()
            return False

        def do_get_preferred_width(self):
            return 240, self.preferred_width

        def do_get_preferred_height(self):
            return 300, 400

    preview = PreviewImage()
    preview.set_name('wardrobe-preview')
    preview.props.yalign = PREVIEW_FLOOR
    studio.pack_end(preview, False, True, 0)
    studio.connect('size-allocate', preview.fit_panel)
    sprites = {sprite['id']: sprite for sprite in catalog['sprites']}
    thumbnails = {}

    def pixbuf_data(data, width, height):
        return GdkPixbuf.Pixbuf.new_from_bytes(
            GLib.Bytes.new(data), GdkPixbuf.Colorspace.RGB, True, 8,
            width, height, width * 4)

    accessory = Gtk.ComboBoxText()
    accessory.set_name('wardrobe-accessory')
    accessory.set_no_show_all(True)
    accessory.get_accessible().set_name('选择要调色的配饰')
    box.pack_start(accessory, False, False, 0)
    focused_item = None
    color = Gtk.Box(spacing=4)
    color.set_name('wardrobe-color')
    skin = Gtk.Box(spacing=4)
    skin.set_name('wardrobe-skin')
    for label, control in [('染色', color), ('肤色', skin)]:
        row = Gtk.Box(spacing=8)
        caption = Gtk.Label(label=label)
        caption.set_mnemonic_widget(control)
        row.pack_start(caption, False, False, 0)
        row.pack_start(control, True, True, 0)
        box.pack_start(row, False, False, 0)
    link_sleeves = load_sleeve_link(saved)
    sleeve_link = Gtk.CheckButton(label='衣袖跟随上衣配色')
    sleeve_link.set_name('wardrobe-link-sleeves')
    sleeve_link.set_active(link_sleeves)
    box.pack_start(sleeve_link, False, False, 0)
    status = Gtk.Label(wrap=True, max_width_chars=46)
    box.pack_start(status, False, False, 0)
    buttons = Gtk.Box(spacing=8)
    box.pack_start(buttons, False, False, 0)
    import_button = Gtk.Button(label='导入原版存档…')
    export_button = Gtk.Button(label='导出搭配…')
    png_button = Gtk.Button(label='导出透明 PNG…')
    random_button = Gtk.Button(label='随机搭配')
    clear_button = Gtk.Button(label='清空穿搭')
    clear_button.set_name('wardrobe-clear')
    clear_button.set_tooltip_text('卸下服饰与配件，保留默认前后发')
    clear_button.set_sensitive(False)
    undo_button = Gtk.Button(label='↶ 撤销')
    undo_button.set_name('wardrobe-undo')
    undo_button.set_sensitive(False)
    save_button = Gtk.Button(label='保存为启动装扮')
    save_button.set_sensitive(False)
    buttons.pack_start(import_button, True, True, 0)
    buttons.pack_start(export_button, True, True, 0)
    buttons.pack_start(png_button, True, True, 0)
    buttons.pack_start(random_button, True, True, 0)
    buttons.pack_start(clear_button, True, True, 0)
    buttons.pack_start(undo_button, True, True, 0)
    buttons.pack_start(save_button, True, True, 0)
    current = None
    undo_history = []
    pending_undo_transitions = []
    pending_undo_restore = None
    preview_valid = False
    preview_pending = False
    close_after_preview = False
    preview_rig = None
    preview_started = time.monotonic()
    preview_displayed = None
    preview_size = None
    preview_pixbufs = OrderedDict()
    preview_cache = OrderedDict()
    preview_cache_bytes = 0
    prefetch_cancel = threading.Event()
    prefetch_candidates = iter(presets[:PREVIEW_CACHE_ENTRIES])
    editor_parts = None
    deferred_thumbnails = []
    syncing = False
    preview_generation = 0
    thumbnail_generation = 0
    preview_cancel = threading.Event()
    thumbnail_cancel = threading.Event()
    thumbnails_allowed = threading.Event()
    part_tiles = {}
    preview_executor = ThreadPoolExecutor(max_workers=1, thread_name_prefix='wardrobe-preview')
    png_executor = ThreadPoolExecutor(max_workers=1, thread_name_prefix='wardrobe-png',
                                      initializer=_lower_worker_priority)
    thumbnail_executor = ThreadPoolExecutor(max_workers=1, thread_name_prefix='wardrobe-thumbs',
                                           initializer=_lower_worker_priority)
    preview_future = None
    png_future = None
    preview_source = None
    thumbnail_future = None
    handoff_pool = (ThreadPoolExecutor(max_workers=1, thread_name_prefix='wardrobe-outfit',
                                       initializer=_lower_worker_priority) if scratch else None)
    prefetched_bundles = {}  # Owned only by the single handoff worker.
    bundle_cancels = {}  # GTK owns the mapping; workers only read their own event.
    handoff_future = None
    saved_bytes = None
    closed = False
    saved_changed = False
    stored_key = None
    pipe_source = None
    timer_source = None

    def paint_swatch(button, rgb, name):
        button.set_tooltip_text(name)
        button.get_accessible().set_name(name)
        if rgb is None:
            button.set_label('原色')
        else:
            pixels = bytes((*rgb, 255)) * (20 * 20)
            button.set_image(Gtk.Image.new_from_pixbuf(pixbuf_data(pixels, 20, 20)))
            button.set_always_show_image(True)

    def make_palette(row, palette):
        buttons = {}
        first = None
        for index, entry in enumerate(palette):
            rgb = appearance_rgb(entry['color'], palette)
            button = Gtk.RadioButton.new_from_widget(first)
            if first is None:
                first = button
            button.set_mode(False)
            button.get_style_context().add_class('swatch')
            paint_swatch(button, rgb, entry['name'])
            button.connect('toggled', change_color, row, entry['color'], index)
            row.pack_start(button, False, False, 0)
            buttons.setdefault(rgb, button)
        custom = Gtk.RadioButton.new_from_widget(first)
        custom.set_mode(False)
        custom.get_style_context().add_class('swatch')
        custom.set_no_show_all(True)
        row.pack_start(custom, False, False, 0)
        return buttons, custom

    def dye_target(key):
        if key not in STACK_CATEGORIES:
            return None
        item = items.get(focused_item, {})
        if item.get('category') == key and _can_dye_item(item, current):
            return item
        return None

    def sync_palette(controls, key):
        buttons, custom = controls
        # Numeric IDs in imported appearances use the same palette as the renderer.
        target = dye_target(key)
        index = _item_color_index(target, current, catalog['palettes']) if target else None
        value = current['colors'].get(key, '') if index is None else index
        rgb = appearance_rgb(value, catalog['palettes'])
        selected = buttons.get(rgb)
        if selected is None:
            paint_swatch(custom, rgb, '存档配色（自定义）')
            custom.show()
            selected = custom
        else:
            custom.hide()
        selected.set_active(True)

    def add_tile(item_id, label):
        if category.get_active_id() in STACK_CATEGORIES:
            button = Gtk.ToggleButton()
        else:
            first = part_tiles[''][0] if part_tiles else None
            button = Gtk.RadioButton.new_from_widget(first)
            button.set_mode(False)
        button.set_size_request(148, 48)
        button.set_tooltip_text(label)
        button.get_accessible().set_name(label)
        content = Gtk.Box(spacing=6)
        icon = Gtk.Image()
        icon.set_size_request(48, 36)
        if not item_id:
            icon.set_from_icon_name('edit-clear-symbolic', Gtk.IconSize.BUTTON)
        elif thumbnails.get(item_id) is not None:
            icon.set_from_pixbuf(thumbnails[item_id])
        content.pack_start(icon, False, False, 0)
        caption = Gtk.Label(label=label, xalign=0)
        caption.set_ellipsize(Pango.EllipsizeMode.END)
        caption.set_max_width_chars(9)
        content.pack_start(caption, True, True, 0)
        button.add(content)
        button.connect('toggled', change_part, item_id)
        part.add(button)
        button.get_parent().set_can_focus(False)
        part_tiles[item_id] = button, icon

    def refresh_editor():
        nonlocal syncing, thumbnail_generation, thumbnail_cancel, thumbnail_future, editor_parts
        nonlocal deferred_thumbnails, focused_item
        if current is None:
            return
        key = category.get_active_id()
        group = next((g for g in groups if g['key'] == key), None)
        chosen = current['selected'].get(key, '') if group else ''
        ids = wearable_ids(group, items) if group else []
        equipped = selected_ids(key, chosen)
        orphans = tuple(entry for entry in equipped if entry not in ids)
        syncing = True
        try:
            if editor_parts != (key, orphans):
                editor_parts = key, orphans
                thumbnail_cancel.set()
                if thumbnail_future is not None:
                    thumbnail_future.cancel()
                thumbnail_cancel = threading.Event()
                thumbnail_generation += 1
                deferred_thumbnails = []
                part_tiles.clear()
                for child in part.get_children():
                    child.destroy()
                part.set_sensitive(group is not None)
                add_tile('', '无')
                for item_id in ids + list(orphans):
                    label = items.get(item_id, {}).get('label', item_id)
                    if item_id in orphans:
                        label += '（存档）'
                    add_tile(item_id, label)
                    if item_id in items and item_id not in thumbnails:
                        deferred_thumbnails.append(item_id)
                part.show_all()
                scroll.get_vadjustment().set_value(0)
            accessory.remove_all()
            if key in STACK_CATEGORIES:
                for entry, (button, _) in part_tiles.items():
                    button.set_active(entry in equipped if entry else not equipped)
                if focused_item not in equipped:
                    focused_item = next(iter(equipped), None)
                for entry in equipped:
                    label = items.get(entry, {}).get('label', entry)
                    accessory.append(entry, f'单独调色：{label}（{len(equipped)}/{stack_limit(key)}）')
                if focused_item:
                    accessory.set_active_id(focused_item)
            else:
                part_tiles[chosen][0].set_active(True)
            accessory.set_visible(key in STACK_CATEGORIES and len(equipped) > 1)
            sync_palette(tints, key)
            sync_palette(tones, 'skin')
        finally:
            syncing = False
        # The hidden window shares its thumbnail worker with preset prefetch.
        if show_pipe is None and deferred_thumbnails:
            pending, deferred_thumbnails = deferred_thumbnails, []
            cancel, generation = thumbnail_cancel, thumbnail_generation

            def build_thumbnails():
                for item_id in pending:
                    # Yield between images while the selected outfit needs the decoder.
                    thumbnails_allowed.wait()
                    if cancel.is_set():
                        break
                    try:
                        image = render_thumbnail(root, sprites, items[item_id], (48, 36))
                        result = (image.tobytes(), image.width, image.height) if image else None
                        error = None
                    except (OSError, ValueError, KeyError) as exc:
                        result, error = None, str(exc)
                    GLib.idle_add(apply_thumbnail, generation, item_id, result, error)
            thumbnail_future = thumbnail_executor.submit(build_thumbnails)

    def apply_thumbnail(generation, item_id, result, error):
        if generation != thumbnail_generation or thumbnail_cancel.is_set():
            return False
        image = pixbuf_data(*result) if result is not None else None
        thumbnails[item_id] = image
        if image is not None:
            part_tiles[item_id][1].set_from_pixbuf(image)
        if error and preview_valid:
            status.set_text(f'缩略图不可用：{error}')
        return False

    def show(appearance, *, record_undo=False):
        nonlocal current, preview_rig, preview_generation, preview_cancel
        nonlocal preview_source, preview_valid, preview_pending, close_after_preview
        nonlocal handoff_future, pending_undo_restore
        if not record_undo:
            pending_undo_transitions.clear()
        elif pending_undo_restore is not None:
            pending_undo_restore = None
        if handoff_future is not None:
            handoff_future.cancel()
            handoff_future = None
        preview_valid = False
        preview_pending = True
        thumbnails_allowed.clear()
        close_after_preview = False
        if preview_rig is not None:
            preview_rig['cancel'].set()
        preview_cancel.set()
        if preview_future is not None:
            preview_future.cancel()
        preview_cancel = threading.Event()
        preview_generation += 1
        preview_rig = None
        preview_pixbufs.clear()
        commit.set_label('保存并关闭')
        commit.set_sensitive(current is not None)
        undo_button.set_sensitive(False)
        next_appearance = deepcopy(appearance)
        sync_sleeve_color(next_appearance['colors'], link_sleeves)
        if record_undo and current is not None:
            pending_undo_transitions.append((deepcopy(current), deepcopy(next_appearance)))
        current = next_appearance
        save_button.set_sensitive(False)
        status.set_text(f"{appearance['name']}（预览载入中）")
        refresh_editor()
        # Keep controls synchronous, but submit only the last selection in this input burst.
        if preview_source is None:
            preview_source = GLib.idle_add(start_preview, priority=GLib.PRIORITY_HIGH_IDLE)

    def start_preview():
        nonlocal preview_source, preview_future, handoff_future
        preview_source = None
        if closed:
            return False
        appearance, generation, cancel = current, preview_generation, preview_cancel
        key = appearance_key(appearance, catalog['palettes'])
        cancel_prefetched_bundles(except_key=key)
        # Stage in parallel; only a successfully previewed and saved generation can publish.
        if handoff_pool is not None and key != stored_key:
            handoff_future = handoff_pool.submit(prepare_handoff, generation, appearance, cancel)
        cached = preview_cache.get(key)

        def build_preview():
            if cancel.is_set():
                return
            try:
                rig = prepare_preview_rig(root, catalog, appearance, cancel=cancel)
                if rig is None or cancel.is_set():
                    return
                frame = render_preview_rig_frame(rig, 0.0)
                error = None
            except Exception as exc:
                rig, frame, error = None, None, str(exc)
            if not cancel.is_set():
                GLib.idle_add(apply_preview, generation, key, rig, frame, error,
                              priority=GLib.PRIORITY_HIGH_IDLE)

        def validate_preview():
            if cancel.is_set():
                return
            layers, pivots, frame, revisions, _ = cached
            if not _sources_current(revisions):
                build_preview()
                return
            # The cached image is immutable. Each visit owns its animation state.
            rig = {'size': frame.size, 'layers': layers, 'pivots': pivots,
                   'transformed': [None] * len(layers), 'frames': {0: frame},
                   'revisions': revisions, 'cancel': threading.Event()}
            if not cancel.is_set():
                GLib.idle_add(apply_preview, generation, key, rig, frame, None,
                              priority=GLib.PRIORITY_HIGH_IDLE)

        preview_future = preview_executor.submit(validate_preview if cached else build_preview)
        return False

    def cancel_prefetched_bundles(except_key=None):
        for key, stop in bundle_cancels.items():
            if key != except_key:
                stop.set()

    def prefetch_bundle(key, preset, stop):
        # Reveal stops queued work. Let the one running writer finish unless
        # a different selection, exit or the handoff deadline supersedes it.
        if prefetch_cancel.is_set() or stop.is_set():
            return
        revisions = {}

        def load(path, size):
            revision = _source_key(path)
            revisions[path] = revision
            return _scaled_for_key(revision, size)

        try:
            bundle = Path(tempfile.mkdtemp(prefix='preset-', dir=scratch))
            if write_outfit_bundle(root, catalog, preset, bundle,
                                   canceled=stop.is_set, load_scaled=load) is not None:
                prefetched_bundles[key] = bundle, revisions
        except (OSError, ValueError, KeyError):
            # Partial output stays private; a later explicit selection can retry.
            return

    def prepare_handoff(generation, appearance, cancel):
        # Single producer; only the last saved generation can be published.
        for previous in scratch.iterdir():
            if previous.name.isdecimal():
                shutil.rmtree(previous)
        bundle = scratch / str(generation)
        key = appearance_key(appearance, catalog['palettes'])
        cached = prefetched_bundles.pop(key, None)
        if cached is not None:
            directory, revisions = cached
            try:
                if _sources_current(revisions):
                    return directory.rename(bundle)
            except OSError:
                pass  # Rebuild from the current sources or let the pet handle failure.
        if cancel.is_set():
            return None
        bundle.mkdir(mode=0o700)
        if write_outfit_bundle(root, catalog, appearance, bundle,
                               canceled=cancel.is_set, load_scaled=load_scaled_sprite) is not None:
            return bundle
        return None

    def cache_preview(key, rig, frame, *, speculative=False):
        nonlocal preview_cache_bytes
        if key in preview_cache:
            previous = preview_cache.pop(key)
            preview_cache_bytes -= previous[-1]
        cost = 4 * (frame.width * frame.height + sum(
            image.width * image.height for image, *_ in rig['layers']))
        if cost > PREVIEW_CACHE_LIMIT:
            return False
        while (preview_cache_bytes + cost > PREVIEW_CACHE_LIMIT
               or len(preview_cache) >= PREVIEW_CACHE_ENTRIES):
            if speculative:
                return False  # Never evict a selection for an unseen preset.
            _, removed = preview_cache.popitem(last=False)
            preview_cache_bytes -= removed[-1]
        preview_cache[key] = rig['layers'], rig['pivots'], frame, rig['revisions'], cost
        preview_cache_bytes += cost
        return True

    def prefetch_next():
        if prefetch_cancel.is_set() or show_pipe is None:
            return
        for preset in prefetch_candidates:
            key = appearance_key(preset, catalog['palettes'])
            if key not in preview_cache:
                thumbnail_executor.submit(prefetch_preset, key, preset)
                break

    def prefetch_preset(key, preset):
        if prefetch_cancel.is_set():
            return
        try:
            rig = prepare_preview_rig(root, catalog, preset, cancel=prefetch_cancel)
            if rig is None or prefetch_cancel.is_set():
                return
            frame = render_preview_rig_frame(rig, 0.0)
        except (OSError, ValueError, KeyError):
            # A broken optional preset is reported only if explicitly selected.
            rig = frame = None
        if not prefetch_cancel.is_set():
            GLib.idle_add(accept_prefetch, key, preset, rig, frame)

    def accept_prefetch(key, preset, rig, frame):
        # Keep the cache and its byte budget entirely on the GTK thread.
        if prefetch_cancel.is_set():
            return False
        if rig is not None:
            if not cache_preview(key, rig, frame, speculative=True):
                return False
            if handoff_pool is not None:
                stop = bundle_cancels[key] = threading.Event()
                handoff_pool.submit(prefetch_bundle, key, preset, stop)
        prefetch_next()
        return False

    def apply_preview(generation, appearance_key, rig, frame, error):
        nonlocal preview_rig, preview_started, preview_valid, preview_pending
        nonlocal close_after_preview, pending_undo_transitions, pending_undo_restore
        if generation != preview_generation or preview_cancel.is_set():
            return False
        preview_pending = False
        should_close = close_after_preview
        close_after_preview = False
        commit.set_sensitive(True)
        if error is not None:
            preview_cancel.set()
            thumbnails_allowed.set()
            if pending_undo_restore is not None:
                undo_history.append(pending_undo_restore)
                pending_undo_restore = None
            pending_undo_transitions.clear()
            undo_button.set_sensitive(bool(undo_history))
            status.set_text(f'无法预览，未保存：{error}')
            commit.set_label('重试预览')
            return False
        preview_valid = True
        clear_button.set_sensitive(True)
        if pending_undo_restore is not None:
            pending_undo_restore = None
        else:
            for previous, next_appearance in pending_undo_transitions:
                push_undo_snapshot(undo_history, previous, next_appearance,
                                   catalog['palettes'])
        pending_undo_transitions.clear()
        undo_button.set_sensitive(bool(undo_history))
        # Validation is complete. A closing window won't paint another frame.
        if should_close and persist():
            window.destroy()
            return False
        save_button.set_sensitive(True)
        cache_preview(appearance_key, rig, frame)
        preview_rig = rig
        preview_started = time.monotonic()
        display_frame(frame)
        if not should_close:  # Preserve the save error while showing the new preview.
            status.set_text(current['name'])
        thumbnails_allowed.set()
        if window.get_visible():
            warm_preview_rig(rig, 0.0)
        elif show_pipe is not None:
            prefetch_next()
        return False

    def change_color(button, row, value, index):
        if syncing or current is None or not button.get_active():
            return
        key = 'skin' if row is skin else category.get_active_id()
        target = dye_target(key)
        if target:
            edit('itemColors', target['id'], index)
        else:
            edit('colors', key, value)

    tints = make_palette(color, catalog['palettes'])
    tones = make_palette(skin, catalog['skinPalettes'])

    def focus_accessory(control):
        nonlocal focused_item
        if not syncing and control.get_active_id():
            focused_item = control.get_active_id()
            refresh_editor()

    accessory.connect('changed', focus_accessory)

    def change_part(button, item_id):
        nonlocal focused_item
        if syncing or closed or current is None:
            return
        key = category.get_active_id()
        if key in STACK_CATEGORIES:
            equipped = selected_ids(key, current['selected'].get(key, ''))
            if not item_id and not equipped:
                refresh_editor()
                return
            if item_id and item_id not in equipped:
                if len(equipped) >= stack_limit(key):
                    refresh_editor()
                    status.set_text(f'这一类最多 {stack_limit(key)} 件，请先取消一件')
                    return
                focused_item = item_id
        elif not button.get_active():
            return
        edit('selected', key, item_id)

    def edit(field, key, value):
        previous = current.get(field)
        if (not (field == 'selected' and key in STACK_CATEGORIES)
                and isinstance(previous, dict) and previous.get(key, '') == value
                and (field != 'itemColors' or type(previous[key]) is int)):
            return
        candidate = deepcopy(current)
        if field == 'selected':
            select_part(candidate[field], key, value)
        elif field == 'colors':
            linked_colors(candidate[field], key, value, link_sleeves)
        else:
            if not isinstance(previous, dict):
                candidate[field] = {}
            candidate[field][key] = value
        candidate['name'] = '自定义装扮（未保存）'
        try:
            show(candidate, record_undo=True)
            combo.set_active(0)
        except (OSError, ValueError, KeyError) as exc:
            refresh_editor()
            status.set_text(f'无法预览：{exc}')

    def toggle_sleeve_link(button):
        nonlocal link_sleeves, syncing
        if syncing:
            return
        enabled = button.get_active()
        try:
            save_sleeve_link(saved, enabled)
        except OSError as exc:
            syncing = True
            button.set_active(link_sleeves)
            syncing = False
            status.set_text(f'无法保存衣袖配色偏好：{exc}')
            return
        link_sleeves = enabled
        if enabled and current is not None:
            candidate = deepcopy(current)
            sync_sleeve_color(candidate['colors'], True)
            try:
                show(candidate, record_undo=True)
                combo.set_active(0)
            except (OSError, ValueError, KeyError) as exc:
                status.set_text(f'无法预览：{exc}')

    sleeve_link.connect('toggled', toggle_sleeve_link)

    def selected_slot():
        index = combo.get_active() - 1
        return index if 0 <= index < len(presets) else None

    def refresh_preset_combo(active_index=None):
        nonlocal syncing
        syncing = True
        combo.remove_all()
        combo.append_text('选择预设…')
        for preset in presets:
            combo.append_text(preset['name'])
        combo.set_active(active_index + 1 if active_index is not None else 0)
        syncing = False

    def persist_slot(index, value):
        updated = deepcopy(presets)
        updated[index] = deepcopy(value)
        save_wardrobe_presets(preset_file, updated)
        presets[:] = updated
        catalog['presets'] = presets
        refresh_preset_combo(index)

    def toggle_preset_management(button):
        active = button.get_active()
        button.set_label('完成' if active else '管理预设')
        if active:
            preset_actions.show_all()
        else:
            preset_actions.hide()
        enabled = selected_slot() is not None
        for action in (save_slot_button, rename_slot_button, reset_slot_button):
            action.set_sensitive(enabled)
        status.set_text('选择槽位保存或改名；恢复默认会重置该槽位。' if active
                        else current['name'] if current is not None else '')

    def slot_changed(widget):
        enabled = selected_slot() is not None
        for action in (save_slot_button, rename_slot_button, reset_slot_button):
            action.set_sensitive(enabled)

    def save_current_to_slot(_button):
        index = selected_slot()
        if index is None or current is None or preview_pending or not preview_valid:
            status.set_text('先选择一个预设槽位，并等待当前预览完成。')
            return
        value = deepcopy(current)
        value['name'] = presets[index]['name']
        try:
            persist_slot(index, value)
            status.set_text(f'已保存到「{value["name"]}」。')
        except (OSError, ValueError, TypeError) as exc:
            status.set_text(f'无法保存预设：{exc}')

    def rename_slot(_button):
        index = selected_slot()
        if index is None:
            return
        dialog = Gtk.Dialog(title='给搭配改名', transient_for=window, modal=True)
        dialog.add_button('取消', Gtk.ResponseType.CANCEL)
        dialog.add_button('保存名字', Gtk.ResponseType.ACCEPT)
        entry = Gtk.Entry()
        entry.set_max_length(16)
        entry.set_text(presets[index]['name'])
        dialog.get_content_area().pack_start(entry, True, True, 12)
        dialog.show_all()
        entry.grab_focus()
        response = dialog.run()
        name = entry.get_text().strip()[:16]
        dialog.destroy()
        if response != Gtk.ResponseType.ACCEPT or not name:
            return
        value = deepcopy(presets[index])
        value['name'] = name
        try:
            persist_slot(index, value)
            status.set_text('预设名称已保存。')
        except (OSError, ValueError, TypeError) as exc:
            status.set_text(f'无法保存预设名称：{exc}')

    def reset_slot(_button):
        index = selected_slot()
        if index is None:
            return
        try:
            persist_slot(index, default_presets[index])
            status.set_text(f'已恢复「{default_presets[index]["name"]}」默认搭配。')
        except (OSError, ValueError, TypeError) as exc:
            status.set_text(f'无法恢复预设：{exc}')

    def choose_preset(widget):
        if syncing:
            return
        index = widget.get_active() - 1
        slot_changed(widget)
        if index >= 0:
            try:
                show(presets[index], record_undo=True)
            except (OSError, ValueError, KeyError) as exc:
                widget.set_active(0)
                status.set_text(f'无法预览：{exc}')

    manage_presets.connect('toggled', toggle_preset_management)
    combo.connect('changed', slot_changed)
    save_slot_button.connect('clicked', save_current_to_slot)
    rename_slot_button.connect('clicked', rename_slot)
    reset_slot_button.connect('clicked', reset_slot)

    def undo_last_change(_button):
        nonlocal pending_undo_restore
        if preview_pending or not undo_history:
            return
        pending_undo_restore = deepcopy(undo_history.pop())
        undo_button.set_sensitive(False)
        show(pending_undo_restore)
        combo.set_active(0)

    def export_file(_):
        dialog = Gtk.FileChooserDialog(title='导出装扮 JSON', transient_for=window,
                                       action=Gtk.FileChooserAction.SAVE)
        dialog.set_do_overwrite_confirmation(True)
        dialog.set_current_name('youzipet-outfit.json')
        dialog.add_buttons('取消', Gtk.ResponseType.CANCEL, '保存', Gtk.ResponseType.ACCEPT)
        try:
            if dialog.run() == Gtk.ResponseType.ACCEPT:
                export_appearance(Path(dialog.get_filename()), current)
                status.set_text('搭配 JSON 已导出。')
        except (OSError, ValueError) as exc:
            status.set_text(f'无法导出：{exc}')
        finally:
            dialog.destroy()

    def export_png(_):
        nonlocal png_future
        if current is None or not preview_valid:
            status.set_text('请等待当前搭配预览完成后再导出。')
            return
        dialog = Gtk.FileChooserDialog(title='导出透明 PNG', transient_for=window,
                                       action=Gtk.FileChooserAction.SAVE)
        dialog.set_do_overwrite_confirmation(True)
        dialog.set_current_name('棉糖搭配.png')
        png_filter = Gtk.FileFilter()
        png_filter.set_name('PNG 图片')
        png_filter.add_mime_type('image/png')
        png_filter.add_pattern('*.png')
        dialog.add_filter(png_filter)
        dialog.add_buttons('取消', Gtk.ResponseType.CANCEL, '保存', Gtk.ResponseType.ACCEPT)
        try:
            if dialog.run() == Gtk.ResponseType.ACCEPT:
                target = Path(dialog.get_filename())
                if target.suffix.lower() != '.png':
                    target = target.with_suffix('.png')
                snapshot = deepcopy(current)
                elapsed = time.monotonic() - preview_started
                png_button.set_sensitive(False)
                status.set_text('正在生成透明 PNG…')
                png_future = png_executor.submit(
                    export_transparent_png, target, root, catalog, snapshot, elapsed)

                def finish_export():
                    if not png_future.done():
                        return not closed
                    try:
                        png_future.result()
                        status.set_text('透明 PNG 已导出。')
                    except Exception as exc:
                        status.set_text(f'无法导出透明 PNG：{exc}')
                    finally:
                        png_button.set_sensitive(preview_valid and not closed)
                    return False

                GLib.timeout_add(40, finish_export)
        except (OSError, ValueError, KeyError) as exc:
            status.set_text(f'无法导出透明 PNG：{exc}')
        finally:
            dialog.destroy()

    def choose_file(_):
        dialog = Gtk.FileChooserDialog(title='导入原版装扮', transient_for=window,
                                       action=Gtk.FileChooserAction.OPEN)
        dialog.add_buttons('取消', Gtk.ResponseType.CANCEL, '打开', Gtk.ResponseType.ACCEPT)
        try:
            if dialog.run() == Gtk.ResponseType.ACCEPT:
                show(load_appearance(Path(dialog.get_filename())), record_undo=True)
                combo.set_active(0)
        except (OSError, ValueError, KeyError) as exc:
            status.set_text(f'无法导入：{exc}')
        finally:
            dialog.destroy()

    def persist(*, explicit=False):
        nonlocal stored_key, saved_changed, saved_bytes
        if not preview_valid:
            return False
        try:
            key = appearance_key(current, catalog['palettes'])
            promote = explicit and not saved_changed and (trial_path or not saved.exists())
            if key != stored_key or promote:
                saved_bytes = save_appearance(saved, current)
                stored_key = key
                saved_changed = True
            status.set_text('已保存。关闭换装窗口后应用。')
            return True
        except (OSError, ValueError) as exc:
            status.set_text(f'无法保存：{exc}')
            return False

    def save_before_close(_window, _event):
        nonlocal close_after_preview
        if preview_pending:
            close_after_preview = True
            commit.set_sensitive(False)
            status.set_text('正在完成预览并保存…')
            return True
        return preview_valid and not persist()

    def commit_or_retry(_):
        if preview_pending:
            # Record the request before a queued preview result can arrive.
            save_before_close(window, None)
        elif preview_valid:
            window.close()
        elif current is not None:
            show(current)

    def display_frame(frame):
        nonlocal preview_displayed, preview_size
        if not window.get_visible():
            return
        size = preview_display_size(preview.get_allocated_width(), preview.get_allocated_height())
        if size != preview_size:
            preview_pixbufs.clear()
            preview_size = size
        elif frame is preview_displayed:
            return
        preview_displayed = frame
        key = id(frame)
        if key not in preview_pixbufs:
            pixbuf = pixbuf_data(frame.tobytes(), *frame.size)
            if size != frame.size:
                pixbuf = pixbuf.scale_simple(*size, GdkPixbuf.InterpType.BILINEAR)
            preview_pixbufs[key] = pixbuf
            while len(preview_pixbufs) > max(1, PREVIEW_PIXBUF_LIMIT // pixbuf.get_byte_length()):
                preview_pixbufs.popitem(last=False)
        preview_pixbufs.move_to_end(key)
        preview.set_from_pixbuf(preview_pixbufs[key])

    def animate_preview():
        if closed:
            return False
        if not window.get_visible() or preview_rig is None:
            return True
        frame = cached_preview_rig_frame(
            preview_rig, time.monotonic() - preview_started)
        display_frame(frame)
        return True

    def randomize(_):
        if current is None:
            return
        try:
            show(randomize_appearance(catalog, current, random), record_undo=True)
            combo.set_active(0)
        except (OSError, ValueError, KeyError) as exc:
            status.set_text(f'无法预览：{exc}')

    def clear_current(_button):
        if current is None:
            return
        try:
            show(clear_appearance(catalog, current), record_undo=True)
            combo.set_active(0)
        except (OSError, ValueError, KeyError) as exc:
            status.set_text(f'无法预览：{exc}')

    category.connect('changed', lambda _: refresh_editor())
    combo.connect('changed', choose_preset)
    import_button.connect('clicked', choose_file)
    export_button.connect('clicked', export_file)
    png_button.connect('clicked', export_png)
    random_button.connect('clicked', randomize)
    clear_button.connect('clicked', clear_current)
    undo_button.connect('clicked', undo_last_change)
    save_button.connect('clicked', lambda _: persist(explicit=True))
    commit.connect('clicked', commit_or_retry)
    window.connect('delete-event', save_before_close)

    def publish_handoff():
        if (not closed or not preview_valid or saved_bytes is None or handoff_future is None
                or appearance_key(current, catalog['palettes']) != stored_key):
            return
        try:
            # Cancellation is cooperative between layers. We must join the worker
            # before deleting scratch anyway, so keep a completed final layer.
            _, pending = wait([handoff_future], timeout=HANDOFF_GRACE_SECONDS)
            if pending:
                cancel_prefetched_bundles()
                preview_cancel.set()
                if handoff_future.cancel():
                    return
            bundle = handoff_future.result()
            if bundle is not None and bundle.name == str(preview_generation):
                (bundle / 'saved.json').write_bytes(saved_bytes)
                bundle.rename(handoff)
        except Exception as exc:
            print(f'Cannot stage wardrobe outfit: {exc}', file=sys.stderr)

    def close_window(_):
        nonlocal closed
        if 'YOUZIPET_PERF' in os.environ:
            print(f'YouZiPet perf: wardrobe closed ns={time.time_ns()}', file=sys.stderr, flush=True)
        closed = True
        prefetch_cancel.set()
        if not preview_valid or saved_bytes is None or handoff_future is None:
            cancel_prefetched_bundles()
        if not preview_valid:
            preview_cancel.set()
        thumbnail_cancel.set()
        thumbnails_allowed.set()
        if preview_future is not None:
            preview_future.cancel()
        if thumbnail_future is not None:
            thumbnail_future.cancel()
        if preview_rig is not None:
            preview_rig['cancel'].set()
        preview_executor.shutdown(wait=False, cancel_futures=True)
        png_executor.shutdown(wait=False, cancel_futures=True)
        thumbnail_executor.shutdown(wait=False, cancel_futures=True)
        Gtk.main_quit()

    window.connect('destroy', close_window)
    def read_initial():
        try:
            return load_appearance(saved)
        except FileNotFoundError:
            return presets[0]
        except (OSError, ValueError, KeyError) as exc:
            status.set_text(f'无法读取已存装扮，正在显示默认预设：{exc}')
            return presets[0]

    trial_path = os.environ.get('YOUZIPET_TRIAL_APPEARANCE')
    initial_appearance = load_appearance(Path(trial_path)) if trial_path else read_initial()
    stored_key = appearance_key(initial_appearance, catalog['palettes'])
    Gtk.StyleContext.add_provider_for_screen(screen, provider, Gtk.STYLE_PROVIDER_PRIORITY_APPLICATION)
    realize_source = None

    def realize_batch(queue):
        nonlocal realize_source
        if closed or show_pipe is None:
            realize_source = None
            return False
        # Realize parents first, without mapping the top-level or starting animation.
        deadline = time.monotonic() + 0.004
        for _ in range(12):
            widget = queue.popleft()
            if widget is window or widget.get_visible():
                if not widget.get_realized():
                    widget.realize()
                if isinstance(widget, Gtk.Container):
                    widget.forall(queue.append)
            if not queue:
                realize_source = None
                return False
            if time.monotonic() >= deadline:
                break
        return True

    try:
        def initialize():
            nonlocal realize_source
            if not closed:
                show(initial_appearance)
                if show_pipe is not None:
                    box.show_all()
                    realize_source = GLib.idle_add(realize_batch, deque([window]),
                                                   priority=GLib.PRIORITY_LOW)
            return False

        def reveal(pipe, _condition):
            nonlocal show_pipe, pipe_source, initial_appearance, stored_key, timer_source, dark
            nonlocal realize_source
            pipe_source = None
            if realize_source is not None:
                GLib.source_remove(realize_source)
                realize_source = None
            prefetch_cancel.set()
            if pipe.readline() != 'show\n':
                window.destroy()
                return False
            show_pipe = None
            if (latest_dark := read_theme()) != dark:
                dark = latest_dark
                apply_theme()
            window.show_all()
            window.present()
            timer_source = GLib.timeout_add(33, animate_preview)
            latest = initial_appearance if trial_path else read_initial()
            latest_key = appearance_key(latest, catalog['palettes'])
            if latest_key != stored_key:
                initial_appearance = latest
                stored_key = latest_key
                if current is not None:
                    show(latest)
            else:
                refresh_editor()
                if preview_rig is not None:
                    display_frame(preview_rig['frames'][0])
                    warm_preview_rig(preview_rig, 0.0)
            return False

        if show_pipe is None:
            window.show_all()
            timer_source = GLib.timeout_add(33, animate_preview)
        else:
            pipe_source = GLib.io_add_watch(show_pipe, GLib.PRIORITY_DEFAULT,
                                           GLib.IO_IN | GLib.IO_HUP | GLib.IO_ERR, reveal)
        initial_source = GLib.idle_add(initialize)
        try:
            Gtk.main()
        finally:
            for source in (initial_source, timer_source, pipe_source, preview.resize_source,
                           preview_source, realize_source):
                if source is not None and GLib.MainContext.default().find_source_by_id(source):
                    GLib.source_remove(source)
        publish_handoff()
    finally:
        prefetch_cancel.set()
        cancel_prefetched_bundles()
        preview_cancel.set()
        thumbnail_cancel.set()
        thumbnails_allowed.set()
        if handoff_pool is not None:
            handoff_pool.shutdown(wait=True, cancel_futures=True)
        Gtk.StyleContext.remove_provider_for_screen(screen, provider)
    return saved_changed
