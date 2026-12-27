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
from preview_youzipet import (sprite_path, appearance_rgb, load_appearance, load_catalog, outfit_layers, resize_rgba,
                              save_appearance, render_sprite_rgba, round_eye_image, write_outfit_bundle,
                              FANG_ID, EYE_WHITE_ID,
                              _hair_gradient_setting, _gradient_parameters, gradient_indices, _dual_colors,
                              dual_indices, gradient_direction as normalized_direction,
                              _can_dye_item, _item_color_index, item_palette_index,
                              STACK_CATEGORIES, selected_ids, stack_limit, accessory_offset,
                              accessory_flipped, accessory_rotation, transform_accessory,
                              posed_ear_halves, clip_tail, paired_tail, tail_sides, layer_order_ids, editor_layers,
                              normalize_appearance_parts, skin_settings, skin_linked, skin_overrides_dye, legacy_wardrobe_slots,
                              load_free_colors, register_free_color, _free_color, _replace_save,
                              _disk_colors, _palette_lock,
                              wardrobe_defaults, initial_wardrobe_look, side_hair_source, dominant_opaque_color)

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
    # Asset updates can preserve both size and mtime. Track atomic replacements
    # by file identity and in-place rewrites by the Linux change timestamp.
    return (str(path), stat.st_mtime_ns, stat.st_size,
            stat.st_dev, stat.st_ino, stat.st_ctime_ns)


@lru_cache(maxsize=64)
def _source_dominant(revision):
    return dominant_opaque_color(_load_source_rgba(revision))


class _DyeExchange:
    """Pair the two sizes of one selection without retaining native images across edits."""
    def __init__(self, limit=12 * 1024 * 1024):
        self.lock = threading.Lock()
        self.entries = OrderedDict()
        self.remaining = limit

    def __call__(self, revision, effect, paint):
        key = revision, effect
        with self.lock:
            match = self.entries.pop(key, None)
            if match is None:
                future = Future()
                self.entries[key] = future, 0
            else:
                future, cost = match
                self.remaining += cost
        if match is not None:
            return future.result()
        try:
            image = paint()
        except BaseException as exc:
            future.set_exception(exc)
            with self.lock:
                if self.entries.get(key) == (future, 0):
                    del self.entries[key]
            raise
        future.set_result(image)
        with self.lock:
            if self.entries.get(key) == (future, 0):
                if image is None:  # Effect declined; each size uses its own tint fallback.
                    del self.entries[key]
                    return None
                cost = image.width * image.height * 4
                self.entries[key] = future, cost
                self.remaining -= cost
                while self.remaining < 0:
                    _, (_, released) = self.entries.popitem(last=False)
                    self.remaining += released
        return image


def _write_tracked_bundle(root, catalog, appearance, bundle, cancel, revisions, exchange=None):
    # Native effects bypass the scaled cache but still invalidate prefetched bundles.
    def revision(path):
        if path not in revisions:
            revisions[path] = _source_key(path)
        return revisions[path]

    return write_outfit_bundle(
        root, catalog, appearance, bundle, canceled=cancel.is_set, animate_ears=True, tracked_mouth=True,
        load_scaled=lambda path, size: _scaled_for_key(revision(path), size),
        load_rgba=lambda path: _load_source_rgba(revision(path)),
        dominant_for_path=lambda path: _source_dominant(revision(path)),
        share_dye=None if exchange is None else lambda path, key, paint: exchange(revision(path), key, paint))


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
    category = group['key']
    return [key for key in group['ids']
            if key in items and key != FANG_ID and not items[key].get('skin')
            and items[key].get('category', category) == category]


def linked_colors(colors, key, value, enabled):
    colors[key] = value
    if enabled and key in ('top', 'sleeves'):
        colors['top'] = value
        colors['sleeves'] = value


def sync_sleeve_color(colors, enabled):
    if enabled:
        linked_colors(colors, 'top', colors.get('top') or 0, True)


def sleeve_link_path(appearance_path):
    return Path(appearance_path).resolve().with_name('wardrobe-settings.json')


def load_sleeve_link(appearance_path):
    try:
        value = json.loads(sleeve_link_path(appearance_path).read_text(encoding='utf-8'))
        return value.get('linkSleeves') is not False if isinstance(value, dict) else True
    except (OSError, ValueError, RecursionError):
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


def _preset_name(text):
    # HTML maxlength counts UTF-16 units. Never leave a split surrogate in GTK or JSON.
    # JavaScript trim() also removes U+FEFF, including mixed whitespace runs.
    whitespace = ('\t\n\v\f\r \xa0\u1680\u2000\u2001\u2002\u2003\u2004\u2005\u2006\u2007'
                  '\u2008\u2009\u200a\u2028\u2029\u202f\u205f\u3000\ufeff')
    units = text.strip(whitespace).encode('utf-16-le', errors='ignore')[:32]
    return units.decode('utf-16-le', errors='ignore').strip(whitespace)


def load_wardrobe_presets(path, defaults, *, catalog=None):
    try:
        return _read_preset_slots(path, defaults, catalog)
    except (OSError, ValueError, TypeError, RecursionError):
        return deepcopy(defaults)


def _read_preset_slots(path, defaults, catalog):
    try:
        saved = json.loads(Path(path).read_text(encoding='utf-8'))
    except FileNotFoundError:
        return deepcopy(defaults)
    except RecursionError as exc:
        raise ValueError('预设嵌套过深') from exc
    if not isinstance(saved, list) or len(saved) != len(defaults):
        raise ValueError('预设槽位数量或格式不正确')
    return _normalize_slots(saved, defaults, catalog)


def _slot_key(slot):
    # Python dict equality conflates True/1 and False/0, unlike Android's
    # strict effect switches. Ignore object key order but preserve list order.
    return json.dumps(slot, sort_keys=True, separators=(',', ':'))


# Android 2.165.0 wardrobe legacy58 / legacy61, in original slot order.
_LEGACY_ANDROID_SLOTS = (
    {
        'name': '奶茶来信', 'hint': '奶茶棕 · 奶油白 · 软软兽耳',
        'selected': {
            'top': 'l41', 'sleeves': 'l39', 'bottom': 'l37', 'dress': '', 'topAcc': 'l45',
            'legAcc': '', 'shoes': 'l33', 'front': 'l62', 'back': 'l09', 'ponytail': 'l12',
            'tuft': 'l07', 'headwear': 'l70', 'ears': 'l22', 'tail': 'l00', 'glasses': 'l69',
            'eyes': 'l51', 'mouth': 'l58',
        },
        'colors': {
            'top': 6, 'sleeves': 6, 'bottom': 9, 'topAcc': 9, 'shoes': 9, 'front': 9, 'back': 9,
            'ponytail': 9, 'tuft': 9, 'headwear': 20, 'ears': 4, 'tail': 9, 'glasses': 7, 'eyes': 31,
        },
    },
    {
        'name': '丁香晚风', 'hint': '雾蓝发 · 藏蓝礼裙 · 莓粉领巾',
        'selected': {
            'top': '', 'sleeves': 'n058', 'bottom': '', 'dress': 'l35', 'topAcc': 'n062',
            'legAcc': 'l32', 'shoes': 'l33', 'front': 'l62', 'back': 'l08', 'sideHair': 'n083',
            'headwear': ['l71', 'l18'], 'eyeHighlight': 'n068', 'eyes': 'l51', 'mouth': 'l58',
        },
        'colors': {
            'sleeves': 6, 'dress': 0, 'topAcc': 0, 'legAcc': 6, 'shoes': 7, 'headwear': 7,
        },
    },
    {
        'name': '晴蓝日常', 'hint': '樱花粉发 · 奶白花边 · 浅蓝下装',
        'selected': {
            'top': 'l42', 'sleeves': 'n058', 'bottom': 'l36', 'topAcc': 'n062', 'legAcc': 'l32',
            'shoes': 'l33', 'front': 'l61', 'back': 'l05', 'ponytail': 'n014',
            'headwear': ['n024', 'n108'], 'hairAcc': 'l20', 'eyes': 'l51', 'mouth': 'l58',
        },
        'colors': {
            'top': 0, 'sleeves': 6, 'bottom': 1, 'topAcc': 0, 'legAcc': 6, 'shoes': 7, 'front': 28,
            'back': 20, 'ponytail': 29, 'headwear': 7, 'hairAcc': 0,
        },
    },
    {
        'name': '奶茶来信', 'hint': '奶茶卷发 · 奶油衬衣 · 可可百褶裙',
        'selected': {
            'top': 'l41', 'sleeves': 'p57_036', 'bottom': 'l36', 'dress': '', 'topAcc': 'l45',
            'legAcc': 'l32', 'shoes': 'l33', 'front': 'p57_067', 'back': 'p52_006',
            'sideHair': 'n082', 'headwear': ['p57_085'], 'ears': ['l22'], 'glasses': ['l69'],
            'eyes': 'l51', 'mouth': 'l58',
        },
        'colors': {
            'top': 6, 'sleeves': 6, 'bottom': 10, 'topAcc': 9, 'legAcc': 6, 'shoes': 10, 'front': 9,
            'back': 9, 'sideHair': 9, 'headwear': 20, 'ears': 12, 'glasses': 10, 'eyes': 31,
        },
    },
    {
        'name': '丁香晚风', 'hint': '浅丁香发 · 雾紫礼裙 · 小小羽翼',
        'selected': {
            'top': '', 'sleeves': 'n058', 'bottom': '', 'dress': 'l35', 'topAcc': ['n062'],
            'legAcc': 'l32', 'shoes': 'l33', 'front': 'l65', 'back': 'l05', 'sideHair': 'n083',
            'headwear': ['l18'], 'wings': 'p57_024', 'eyeHighlight': ['n071'], 'eyes': 'l51',
            'mouth': 'l58',
        },
        'colors': {
            'sleeves': 6, 'dress': 27, 'topAcc': 29, 'legAcc': 6, 'shoes': 7, 'headwear': 18,
            'front': 18, 'back': 18, 'sideHair': 18, 'wings': 6, 'eyeHighlight': 6, 'eyes': 31,
        },
    },
    {
        'name': '晴蓝日常', 'hint': '雾蓝短发 · 浅蓝背带裤 · 小星星发饰',
        'selected': {
            'top': 'l42', 'sleeves': 'l39', 'bottom': 'p57_035', 'dress': '', 'topAcc': [],
            'legAcc': 'l32', 'shoes': 'l33', 'front': 'p57_066', 'back': 'l05', 'tuft': 'l06',
            'headwear': ['p57_084'], 'eyes': 'l51', 'mouth': 'l58',
        },
        'colors': {
            'top': 6, 'sleeves': 6, 'bottom': 25, 'legAcc': 6, 'shoes': 7, 'front': 15, 'back': 15,
            'tuft': 15, 'headwear': 23, 'eyes': 31,
        },
    },
)


def _is_legacy_android_slot(index, slot, catalog):
    # Android also resets slot 3 by name alone. Linux slots are user-editable:
    # require matching contents so a renamed or recolored outfit survives.
    if index >= 3:
        return False
    for old in _LEGACY_ANDROID_SLOTS[index::3]:
        if slot.get('name') != old['name']:
            continue
        candidate = deepcopy(old)
        if 'hint' not in slot:
            candidate.pop('hint')
        if _slot_key(slot) == _slot_key(candidate):
            return True
        normalize_appearance_parts(candidate, catalog=catalog)
        if _slot_key(slot) == _slot_key(candidate):
            return True
    return False


def _normalize_slots(saved, defaults, catalog):
    presets = deepcopy(defaults)
    # Android restores each slot at its own index. One missing or malformed
    # entry must not replace the other user outfits on the next save.
    legacy = legacy_wardrobe_slots(catalog, defaults)
    for index, slot in enumerate(saved):
        if not isinstance(slot, dict) or not isinstance(slot.get('selected'), dict):
            continue
        # Like Android's same58 check, compare only at the original index. Match
        # both prior Linux formats without normalizing away user edits first.
        if legacy and _is_legacy_android_slot(index, slot, catalog):
            continue
        if legacy and slot.get('name') == legacy[index]['name']:
            old = deepcopy(legacy[index])
            if _slot_key(slot) == _slot_key(old):
                continue
            if isinstance(old.get('selected'), dict):
                normalize_appearance_parts(old, catalog=catalog)
                if _slot_key(slot) == _slot_key(old):
                    continue
        if not isinstance(slot.setdefault('colors', {}), dict):
            continue
        try:
            normalize_appearance_parts(slot, catalog=catalog)
        except (ValueError, TypeError):
            continue
        name = _preset_name(str(slot.get('name') or defaults[index].get('name', '')))
        slot['name'] = name or defaults[index].get('name', f'预设{index + 1}')
        # Android 2.165.0 repairs the old Cherry Cream slot only when both
        # raccoon parts are absent. Do not invent IDs in custom NES catalogs.
        selected = slot['selected']
        if (name == '樱桃奶油' and not selected.get('ears') and not selected.get('tail')
                and catalog is not None):
            categories = {item['id']: item['category'] for item in catalog.get('items', [])}
            if categories.get('p52_031') == 'ears' and categories.get('p52_030') == 'tail':
                selected.update(ears=['p52_031'], tail=['p52_030'])
        # json.loads accepts nonfinite numbers and unpaired surrogate escapes.
        # Check after name repair: one unwritable slot would block all four saves.
        try:
            json.dumps(slot, ensure_ascii=False, allow_nan=False).encode('utf-8')
        except (ValueError, RecursionError):
            continue
        presets[index] = slot
    return presets


def load_favorite_colors(path):
    try:
        return _disk_colors(path, ())
    except OSError:
        return []  # A damaged file must not prevent the wardrobe from opening.


def update_favorite_color(path, value, *, remove=False):
    """Apply one action to the latest favorites, never a stale window snapshot."""
    value = _free_color(value)
    if value is None:
        raise ValueError('无效的收藏颜色')
    with _palette_lock(path.parent):
        latest = _disk_colors(path, ())
        updated = [color for color in latest if color != value]
        if not remove:
            updated.insert(0, value)
        if updated != latest:
            _replace_save(path, json.dumps(updated).encode('utf-8'))
        return updated


def update_preset_slot(path, defaults, catalog, index, previous, value):
    """Merge independent slot edits, but never overwrite a concurrent same-slot edit."""
    path = Path(path)
    with _palette_lock(path.parent):
        latest = _read_preset_slots(path, defaults, catalog)
        current_key = _slot_key(latest[index])
        if current_key != _slot_key(previous) and current_key != _slot_key(value):
            raise ValueError('此预设已在其他窗口更新，请重新打开衣橱')
        latest[index] = deepcopy(value)
        normalized = _normalize_slots(deepcopy(latest), defaults, catalog)
        save_wardrobe_presets(path, latest)
        return normalized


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


class _EditStatus(str):
    """Generated name, preserved across undo but serialized as an ordinary string."""


def randomize_appearance(catalog, appearance, rng):
    candidate = deepcopy(appearance)
    candidate['name'] = _EditStatus('随机换了一身！（未保存）')
    items = {item['id']: item for item in catalog['items']}
    for group in wardrobe_groups(catalog):
        if not group['ids']:
            continue
        key = group['key']
        choices = wearable_ids(group, items)
        if group.get('optional') is not False:
            choices.append('')
        if not choices:
            continue  # Preserve the current required part in partial asset packs.
        candidate['selected'][key] = rng.choice(choices)
        candidate['colors'][key] = (rng.choice(catalog['palettes'])['color']
                                    if rng.randrange(10) == 0 else '')
    # Apply Android's dress exclusion after all draws, independent of group order.
    selected = candidate['selected']
    if selected.get('dress'):
        select_part(selected, 'dress', selected['dress'])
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
    # Android clears to l51/l58 and the first hair IDs, then normalizes
    # against each group. Partial packs may omit those defaults.
    items = {item['id']: item for item in catalog.get('items', ())}
    for group in catalog['groups']:
        key = group['key']
        if key not in ('front', 'back', 'eyes', 'mouth'):
            continue
        choices = group.get('ids', [])
        if 'items' in catalog and choices:
            choices = wearable_ids(group, items)
        if selected[key] not in choices:
            selected[key] = choices[0] if choices else ''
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


def _ear_droop(age, amplitude):
    if not 0 <= age <= 1.65:
        return 0.0
    if age < 0.30:
        u = age / 0.30
        return amplitude * u * u * (3 - 2 * u)
    if age < 0.43:
        return amplitude
    u = age - 0.43
    return amplitude * math.exp(-5.32 * u) * (
        math.cos(12.95 * u) + 5.32 / 12.95 * math.sin(12.95 * u))


def _ear_preview_angle(side, seconds):
    # The 32-frame preview loops with the breath cycle. Use Android's initial
    # amplitude, lag and asymmetry rather than rerolling during cache warming.
    age = seconds - 0.8 - side * 0.1
    drop = _ear_droop(age, 16 * (0.94 if side else 1))
    return (drop if side else -drop) + math.sin(seconds * 1.2 + side * 0.8) * 0.35


def prepare_preview_rig(root, catalog, appearance, size=PREVIEW_SIZE, cancel=None, *,
                        native_canvas=False, exchange=None):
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
    ears = {}
    revisions = {}
    items = {item['id']: item for item in catalog['items']}
    if cancel is not None and cancel.is_set():
        return None

    def dominant_for_path(path):
        revisions[path] = _source_key(path)
        return _source_dominant(revisions[path])

    front_color = side_hair_source(root, catalog, appearance, dominant_for_path=dominant_for_path)
    for sprite, tint, _, order in sorted(layers, key=lambda layer: layer[3]):
        if cancel is not None and cancel.is_set():
            return None
        source = sprite_path(root, sprite)
        target = max(1, round(sprite['w'] * scale_x)), max(1, round(sprite['h'] * scale_y))
        if source not in revisions:
            revisions[source] = _source_key(source)
        item = items.get(sprite.get('itemId'), {})
        image = render_sprite_rgba(sprite, item, appearance, catalog, tint, front_color,
                                   revisions[source], target, _load_source_rgba, _scaled_for_key,
                                   dominant_for_source=_source_dominant, share_dye=exchange)
        image = clip_tail(image, sprite, item, appearance, catalog, scale_x)
        original = image
        image, dx, dy = transform_accessory(image, sprite, item, appearance, catalog, scale_x, scale_y)
        x = x0 + (sprite['x'] + dx) * scale_x
        y = y0 + (sprite['y'] + dy) * scale_y
        bone = sprite.get('bone', 'root')
        if item.get('category') == 'ears':
            for part, px, py, motion in posed_ear_halves(
                    original, image, x, y, sprite, item, items, appearance, catalog, scale_x, scale_y):
                ears[len(prepared)] = motion
                prepared.append((bone, [(part, px, py)]))
            continue
        if prepared and prepared[-1][0] == bone and len(prepared) - 1 not in ears:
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
    return {'size': size, 'layers': groups, 'pivots': pivots, 'ears': ears,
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


def _preview_geometry(rig):
    return {key: rig[key] for key in ('layers', 'pivots', 'ears')}


def _restore_preview(geometry, frame, revisions):
    return {**geometry, 'size': frame.size, 'transformed': [None] * len(geometry['layers']),
            'frames': {0: frame}, 'revisions': revisions, 'cancel': threading.Event()}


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


def _cancel_preview_rig(rig):
    rig['cancel'].set()
    if 'warm_allowed' in rig:
        rig['warm_allowed'].set()  # Wake a paused worker so it can observe cancellation.


def warm_preview_rig(rig, start_seconds):
    start_key = _preview_frame_key(start_seconds)
    cancel = rig['cancel']
    allowed = rig['warm_allowed'] = threading.Event()
    allowed.set()

    def build():
        try:
            thread_id = threading.get_native_id()
            priority = os.getpriority(os.PRIO_PROCESS, thread_id)
            os.setpriority(os.PRIO_PROCESS, thread_id, min(19, priority + 2))
        except (AttributeError, OSError):
            pass
        for offset in range(PREVIEW_PHASE_FRAMES):
            allowed.wait()
            if cancel.is_set():
                break
            key = (start_key + offset) % PREVIEW_PHASE_FRAMES
            if key not in rig['frames']:
                elapsed = key * (4.0 * 60.0 / (PREVIEW_PHASE_FRAMES * 88.0))
                render_preview_rig_frame(rig, elapsed)
            cancel.wait(0.005)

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
        ear = rig.get('ears', {}).get(index)
        if ear:
            side, pivot, sign = ear
            seconds = frame_key * (4.0 * 60.0 / (PREVIEW_PHASE_FRAMES * 88.0))
            key += (round(sign * _ear_preview_angle(side, seconds) * 10),)
        cached = rig['transformed'][index]
        if cached is None or cached[0] != key:
            image = source
            center = (x + image.width * 0.5, y + image.height * 0.5)
            if ear:
                image, center = _rotate_about(image, center, pivot, key[-1] / 10.0)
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
                sprite_path(root, sprite))))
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
    # Android falls back to the ordinary thumbnail if any piece is missing.
    rounded = item.get('roundEdges') is True and len(layers) == len(item['sprites'])
    for sprite, source in layers:
        if rounded:
            source = round_eye_image(source)
        image = resize_rgba(source, (max(1, round(sprite['w'] * scale)),
                                     max(1, round(sprite['h'] * scale))))
        canvas.alpha_composite(image, (x0 + round((sprite['x'] - left) * scale),
                                       y0 + round((sprite['y'] - top) * scale)))
    return canvas


def theme_ink(dark):
    return '#f9efd6' if dark else '#725d42'


def theme_css(dark):
    ink = theme_ink(dark)
    bg, panel, hover, border, mint, focus, shadow, stage = (
        ('#292821', '#39372d', '#254d45', '#5c5644', '#61dfcc', '#ffdb71', '#15665d', '#333428') if dark else
        ('#f8f8f0', '#fffdf5', '#e6f9f6', '#e1d7be', '#13877c', '#ce9116', '#118076', '#f1efd9'))
    return f"""
    #nes-wardrobe {{ background-color: {bg}; color: {ink}; }}
    #nes-wardrobe, #nes-wardrobe * {{
        font-family: "Nunito", "Noto Sans CJK SC", "Source Han Sans SC", "WenQuanYi Micro Hei", sans-serif;
    }}
    #nes-wardrobe label {{ color: {ink}; }}
    #nes-wardrobe headerbar {{ background-image: none; background-color: {panel};
                               color: {ink}; border-color: {border}; }}
    #nes-wardrobe headerbar button {{ color: {ink}; -gtk-icon-shadow: none; }}
    #nes-wardrobe checkbutton check {{ border-radius: 6px; border-color: {border}; }}
    #nes-wardrobe checkbutton check:checked {{ background-image: none; background-color: {mint};
                                             color: {bg}; border-color: {mint}; }}
    #nes-wardrobe, #nes-wardrobe button, #nes-wardrobe entry, #wardrobe-preview {{
        transition: background-color 180ms ease-out, border-color 150ms ease-out,
                    color 160ms ease-out, box-shadow 150ms ease-out;
    }}
    #nes-wardrobe button, #nes-wardrobe entry {{
        background-image: none; background-color: {panel}; color: {ink};
        border-color: {border}; border-radius: 50px; box-shadow: none; text-shadow: none;
    }}
    #nes-wardrobe button:hover, #nes-wardrobe button:checked {{
        background-color: {hover}; border-color: {mint};
    }}
    #wardrobe-preview {{ background-color: {stage}; border-radius: 20px; }}
    #wardrobe-part, #wardrobe-part flowboxchild {{ background-color: {bg}; padding: 0; }}
    #wardrobe-part button {{ padding: 4px 6px; border-radius: 14px; border: 2px solid {border}; }}
    #nes-wardrobe button.swatch {{ min-width: 22px; min-height: 24px;
                                  padding: 2px 3px; border: 2px solid {border}; border-radius: 12px; }}
    #wardrobe-part button:checked, #nes-wardrobe button.swatch:checked {{
        border-color: {mint}; background-color: {hover}; box-shadow: inset 0 0 0 1px {mint};
    }}
    #nes-wardrobe button:active {{ box-shadow: inset 0 2px 3px rgba(65, 50, 25, 0.18); }}
    #nes-wardrobe button.commit {{ background-color: #19c8b9; border-color: #19c8b9;
        font-weight: 700; box-shadow: 0 3px 0 {shadow}; }}
    #nes-wardrobe button.commit:hover {{ background-color: #3dd4c6; }}
    #nes-wardrobe button.commit:active {{ background-color: #16b6a8; box-shadow: 0 1px 0 {shadow}; }}
    #nes-wardrobe button.commit label {{ color: #173c34; }}

    menu.island-popup {{ background: {panel}; color: {ink}; border: 1px solid {border}; border-radius: 12px; padding: 4px; }}
    menu.island-popup menuitem {{ background: {panel}; color: {ink}; border-radius: 8px; padding: 7px 10px; }}
    menu.island-popup menuitem:hover {{ background: {hover}; }}
    popover.island-popup treeview {{ background: {panel}; color: {ink}; }}
    popover.island-popup treeview:selected {{ background: {hover}; color: {ink}; }}
    /* Compact scrollable menus for keyboard, touch and tablet screens. */
    .island-combo, .island-popup {{ font-family: "Nunito", "Noto Sans CJK SC", "Source Han Sans SC", "WenQuanYi Micro Hei", sans-serif; }}
    .island-combo label, .island-popup label {{ color: {ink}; }}
    popover.island-popup {{ background: {panel}; border: 1px solid {border}; border-radius: 14px; padding: 3px; color: {ink}; box-shadow: 0 3px 9px rgba(48, 37, 20, 0.15); }}
    popover.island-popup scrolledwindow, popover.island-popup list {{ background: {panel}; color: {ink}; }}
    popover.island-popup row {{ background: {panel}; color: {ink}; border-radius: 10px; min-height: 28px; }}
    popover.island-popup row:hover, popover.island-popup row:selected {{ background: {hover}; color: {ink}; }}
    .island-check {{ color: {mint}; opacity: 0; }}
    popover.island-popup row:selected .island-check {{ opacity: 1; }}
    .island-arrow {{ color: {mint}; }}
    .island-studio, .island-studio viewport {{ background-color: {bg}; color: {ink}; }}
    .island-studio label {{ color: {ink}; }}
    .island-studio combobox {{
        font-family: "Nunito", "Noto Sans CJK SC", "Source Han Sans SC", "WenQuanYi Micro Hei", sans-serif;
    }}
    #nes-wardrobe combobox button, .island-studio button.island-drop, #nes-wardrobe button.island-drop {{
        background: {panel}; color: {ink}; border: 1px solid {border}; border-radius: 15px;
        padding: 4px 10px; min-height: 22px; text-shadow: none;
        box-shadow: 0 2px 0 alpha({border}, 0.45);
        transition: background-color 140ms ease-out, border-color 140ms ease-out, box-shadow 140ms ease-out;
    }}
    #nes-wardrobe combobox button:hover, .island-studio button.island-drop:hover,
    #nes-wardrobe button.island-drop:hover, #nes-wardrobe combobox button:checked,
    .island-studio button.island-drop:checked, #nes-wardrobe button.island-drop:checked {{
        background-color: {hover}; border-color: {mint}; box-shadow: inset 0 0 0 1px alpha({mint}, 0.35);
    }}
    .island-studio button.island-drop:focus {{ outline: 2px solid {focus}; outline-offset: -3px; }}
    #nes-wardrobe combobox arrow, .island-studio combobox arrow {{
        color: {mint}; min-width: 12px; min-height: 12px; -gtk-icon-shadow: none;
    }}
    #nes-wardrobe combobox:disabled, .island-studio combobox:disabled {{ opacity: 0.55; }}
    #nes-wardrobe button:disabled label {{ opacity: 0.5; }}
    #nes-wardrobe button:disabled label {{ opacity: 0.5; }}
    #nes-wardrobe button:focus, #nes-wardrobe entry:focus {{
        outline: 2px solid {focus}; outline-offset: -3px;
    }}
    """.encode('ascii')


def ordered_layer_ids(catalog, appearance):
    """Bottom to top; insert newly visible pieces without disturbing saved slots."""
    owners = None
    ranks = {}
    for sprite, _, _, rank in editor_layers(catalog, appearance):
        key = sprite.get('itemId')
        if not key:
            # Only legacy sprites need a reverse index over the whole pack.
            if owners is None:
                owners = {sid: it['id'] for it in catalog['items'] for sid in it['sprites']}
            key = owners.get(sprite['id'])
        if key:
            ranks.setdefault(key, rank)
    result = [key for key in layer_order_ids(appearance) if key in ranks]
    if not result:
        return sorted(ranks, key=ranks.get)
    if len(result) == len(ranks):
        return result
    for key in sorted(ranks, key=ranks.get):
        if key not in result:
            at = next((i for i, other in enumerate(result) if ranks[other] > ranks[key]), len(result))
            result.insert(at, key)
    return result


def appearance_key(appearance, palettes, *, items=None):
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
        dual.append((True, *_dual_colors(value, palettes)))
    gradient = appearance.get('hairGradient')
    if not isinstance(gradient, dict) or gradient.get('enabled') is not True:
        gradient_key = (False,)
    else:
        gradient_key = (True, *_gradient_parameters(gradient, palettes))
    item_colors = appearance.get('itemColors')
    rendered_item_colors = tuple(sorted(
        (item_id, index) for item_id, value in item_colors.items()
        if (index := item_palette_index(value, palettes)) is not None
    )) if isinstance(item_colors, dict) else ()
    offsets = frozenset((item_id, delta) for key, ids in parts if key in STACK_CATEGORIES
                        for item_id in ids if (delta := accessory_offset(appearance, item_id)) != (0, 0))
    flipped = frozenset(item_id for key, ids in parts if key in STACK_CATEGORIES
                        for item_id in ids if accessory_flipped(appearance, item_id))
    rotations = frozenset((item_id, angle) for key, ids in parts if key in STACK_CATEGORIES
                          for item_id in ids if (angle := accessory_rotation(appearance, item_id)))
    tails = appearance.get('ponytailSides')
    tail_key = frozenset((k, tail_sides(appearance, k)) for k in tails
                         if tail_sides(appearance, k) != (True, True)) if isinstance(tails, dict) else frozenset()
    tone, custom, links = skin_settings(appearance)
    # Explicit Android original skin bypasses the legacy skin multiplier and
    # ordinary dyes on linked accessories. Without either, reverting a trial
    # to the default must still compare equal to a missing tone field.
    legacy = 'skinTone' not in appearance and 'customSkinColor' not in appearance
    legacy_dye = False
    if legacy:
        dyed_categories = {key for key, _ in colors}
        dyed_items = {item_id for item_id, index in rendered_item_colors if index}
        legacy_dye = 'skin' in dyed_categories or any(
            (key in dyed_categories or item_id in dyed_items)
            and (key in ('humanEars', 'ears') if items is None else
                 skin_linked(items.get(item_id, {}), appearance))
            for key, ids in parts for item_id in ids)
    skin_key = (tone, custom, frozenset(links.items()), legacy_dye)
    return (parts, colors, tail_key, layer_order_ids(appearance), tuple(dual), gradient_key, rendered_item_colors, offsets, flipped,
            rotations, appearance.get('sideHairFollowsFront') is True, appearance.get('fangEnabled') is True, skin_key)


def push_undo_snapshot(history, previous, current, palettes, *, items=None):
    """Remember a distinct rendered outfit, retaining the newest 24 states."""
    if appearance_key(previous, palettes, items=items) == appearance_key(current, palettes, items=items):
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
    gi.require_version('Gdk', '3.0')
    gi.require_version('GdkPixbuf', '2.0')
    from gi.repository import Gdk, GdkPixbuf, GLib, Gtk, Pango
    from island_combo import IslandCombo

    import language as i18n
    language = i18n.current_language()
    tr = i18n.translator(language)
    if not Gtk.init_check()[0]:
        raise RuntimeError(tr('无法打开 GTK 显示'))
    from parts_studio import load_custom_parts
    catalog = load_catalog(root)
    load_custom_parts(catalog, saved.parent)
    load_free_colors(catalog['palettes'], saved)
    default_presets = wardrobe_defaults(catalog)
    preset_file = wardrobe_presets_path(saved)
    # Keep the original static presets available for legacy migration on every read.
    preset_catalog = catalog.copy()
    presets = load_wardrobe_presets(preset_file, default_presets, catalog=preset_catalog)
    catalog['presets'] = presets
    window = Gtk.Window(title=tr('YouZiPet Linux — 换装'))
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
    action_icons = []

    def refresh_icons():
        # Keep labels usable even on GTK installations without the SVG loader.
        ink = theme_ink(dark).encode('ascii')
        for button, svg in action_icons:
            try:
                loader = GdkPixbuf.PixbufLoader.new_with_type('svg')
                loader.set_size(16, 16)
                loader.write(svg.replace(b'currentColor', ink))
                loader.close()
                button.set_image(Gtk.Image.new_from_pixbuf(loader.get_pixbuf()))
                button.set_always_show_image(True)
            except GLib.Error:
                button.set_image(None)

    def apply_theme():
        refresh_icons()
        provider.load_from_data(theme_css(dark))
        theme.set_label(tr('日间') if dark else tr('夜间'))
        theme.set_tooltip_text(tr('切换到浅色模式') if dark else tr('切换到深色模式'))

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
    combo = IslandCombo(Gtk, )
    combo.set_name('wardrobe-preset')
    combo.append_text(tr('选择原版预设…'))
    for preset in presets:
        combo.append_text(preset['name'])
    combo.set_active(0)
    toolbar = Gtk.Box(spacing=8)
    toolbar.pack_start(combo, True, True, 0)
    manage_presets = Gtk.ToggleButton(label=tr('管理预设'))
    manage_presets.set_name('wardrobe-preset-manage')
    toolbar.pack_start(manage_presets, False, False, 0)
    commit = Gtk.Button(label=tr('保存并关闭'))
    commit.get_style_context().add_class('commit')
    commit.set_sensitive(False)
    toolbar.pack_end(commit, False, False, 0)
    toolbar.pack_end(theme, False, False, 0)
    languages = IslandCombo(Gtk, )
    languages.set_name('wardrobe-language')
    languages.get_accessible().set_name('语言 / 言語 / Language')
    languages.set_tooltip_text(tr('重启桌宠后生效'))
    for code, label in i18n.LANGUAGES.items():
        languages.append(code, label)
    # The running pet may still use the previous language until restart.
    selected_language = i18n.saved_language(language)
    languages.set_active_id(selected_language)

    def choose_language(widget):
        nonlocal selected_language
        code = widget.get_active_id()
        if not code or code == selected_language:
            return
        try:
            i18n.save_language(code)
        except OSError as exc:
            widget.set_active_id(selected_language)
            status.set_text(tr('无法保存：{exc}', exc=exc))
            return
        selected_language = code
        status.set_text(i18n.translator(code)('重启桌宠后生效'))

    languages.connect('changed', choose_language)
    toolbar.pack_end(languages, False, False, 0)
    box.pack_start(toolbar, False, False, 0)
    preset_actions = Gtk.Box(spacing=8)
    preset_actions.set_no_show_all(True)
    save_slot_button = Gtk.Button(label=tr('保存当前到槽位'))
    save_slot_button.set_name('wardrobe-preset-save')
    rename_slot_button = Gtk.Button(label=tr('改名'))
    rename_slot_button.set_name('wardrobe-preset-rename')
    reset_slot_button = Gtk.Button(label=tr('恢复默认'))
    reset_slot_button.set_name('wardrobe-preset-reset')
    for slot_button in (save_slot_button, rename_slot_button, reset_slot_button):
        preset_actions.pack_start(slot_button, True, True, 0)
        slot_button.show()
    box.pack_start(preset_actions, False, False, 0)
    # Reuse the category counts' scan; saved off-grid items stay outfit-specific.
    category_parts = {}
    items = {item['id']: item for item in catalog['items']}
    category = IslandCombo(Gtk, )
    category.set_name('wardrobe-category')
    def fill_categories(active=None):
        category_parts.clear()
        category.remove_all()
        for group in wardrobe_groups(catalog):
            choices = tuple(wearable_ids(group, items))
            category_parts[group['key']] = group, choices, frozenset(choices)
            category.append(group['key'], f"{tr(group['name'])}  {len(choices)}")
        if not active or not category.set_active_id(active):
            category.set_active(0)

    fill_categories()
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
    layer_panel = Gtk.Expander(label=tr('图层（从上到下）'))
    layer_panel.set_name('wardrobe-layers')
    browser.pack_start(layer_panel, False, False, 0)
    layer_box = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=4)
    layer_panel.add(layer_box)
    layer_choice = IslandCombo(Gtk, )
    layer_choice.set_name('wardrobe-layer')
    layer_header = Gtk.Box(spacing=4)
    layer_box.pack_start(layer_header, False, False, 0)
    layer_header.pack_start(layer_choice, True, True, 0)
    drag_menu = Gtk.MenuButton(label=tr('拖动排序'))
    drag_menu.set_name('wardrobe-layer-drag')
    drag_menu.set_tooltip_text(tr('拖动图层调整顺序（上方在前）'))
    layer_header.pack_start(drag_menu, False, False, 0)
    drag_panel = Gtk.Popover.new(drag_menu)
    drag_menu.set_popover(drag_panel)
    drag_menu.get_style_context().add_class('island-drop')
    drag_panel.get_style_context().add_class('island-popup')
    drag_scroll = Gtk.ScrolledWindow()
    drag_scroll.set_policy(Gtk.PolicyType.NEVER, Gtk.PolicyType.AUTOMATIC)
    drag_scroll.set_size_request(220, 240)
    drag_panel.add(drag_scroll)
    drag_model = Gtk.ListStore(str, str)
    drag_view = Gtk.TreeView(model=drag_model)
    drag_view.set_reorderable(True)
    drag_view.set_headers_visible(False)
    drag_view.set_tooltip_column(0)
    drag_view.append_column(Gtk.TreeViewColumn(tr('图层'), Gtk.CellRendererText(
        ellipsize=Pango.EllipsizeMode.END, ypad=6), text=0))
    drag_scroll.add(drag_view)
    drag_scroll.show_all()
    layer_buttons = {}
    for actions in [(('up', tr('上移')), ('down', tr('下移'))), (('top', tr('置顶')), ('bottom', tr('置底'))),
                    (('reset', tr('恢复默认顺序')),)]:
        row = Gtk.Box(spacing=4, homogeneous=True)
        layer_box.pack_start(row, False, False, 0)
        for action, label in actions:
            button = Gtk.Button(label=label)
            button.set_name('wardrobe-layer-' + action)
            row.pack_start(button, True, True, 0)
            layer_buttons[action] = button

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

    accessory = IslandCombo(Gtk, )
    accessory.set_name('wardrobe-accessory')
    accessory.set_no_show_all(True)
    accessory.get_accessible().set_name(tr('选择要调整的配饰'))
    accessory_bar = Gtk.Box(spacing=5)
    accessory_bar.set_no_show_all(True)
    box.pack_start(accessory_bar, False, False, 0)
    accessory_bar.pack_start(accessory, True, True, 0)
    position_toggle = Gtk.ToggleButton(label=tr('位置微调'))
    position_toggle.set_name('wardrobe-position-toggle')
    accessory_bar.pack_end(position_toggle, False, False, 0)
    position_toggle.show()
    focused_item = None
    position_row = Gtk.Box(spacing=5)
    position_row.set_no_show_all(True)
    position_toggle.connect('toggled', lambda button: position_row.set_visible(
        accessory_bar.get_visible() and button.get_active()))
    box.pack_start(position_row, False, False, 0)
    position_label = Gtk.Label()
    position_row.pack_start(position_label, False, False, 0)
    color = Gtk.Box(spacing=4)
    color.set_name('wardrobe-color')
    skin = Gtk.Box(spacing=4)
    skin.set_name('wardrobe-skin')
    free_picker = Gtk.Button()
    free_picker.set_name('wardrobe-free-color')
    picker_rgb = (196, 180, 205)
    skin_picker = Gtk.ColorButton()
    skin_picker.set_name('wardrobe-custom-skin')
    skin_picker.set_title(tr('自定义肤色'))
    skin_picker.set_tooltip_text(tr('自定义肤色'))
    for label, control in [(tr('染色'), color), (tr('肤色'), skin)]:
        row = Gtk.Box(spacing=8)
        caption = Gtk.Label(label=label)
        caption.set_mnemonic_widget(control)
        row.pack_start(caption, False, False, 0)
        if control is color:
            dye_row = row
            dye_caption = caption
            dye_caption.set_name('wardrobe-dye-caption')
            dye_caption.set_ellipsize(Pango.EllipsizeMode.END)
            dye_caption.set_max_width_chars(12)
            strip = Gtk.ScrolledWindow()
            strip.set_policy(Gtk.PolicyType.AUTOMATIC, Gtk.PolicyType.NEVER)
            strip_content = Gtk.Box(spacing=4)
            save_color = Gtk.Button(label=tr('保存颜色'))
            save_color.set_name('wardrobe-save-color')
            favorite_row = Gtk.Box(spacing=4)
            favorite_row.set_name('wardrobe-favorites')
            strip_content.pack_start(save_color, False, False, 0)
            strip_content.pack_start(favorite_row, False, False, 0)
            strip_content.pack_start(control, False, False, 0)
            strip.add(strip_content)
            row.pack_start(strip, True, True, 0)
        else:
            row.pack_start(control, True, True, 0)
        row.pack_end(skin_picker if control is skin else free_picker, False, False, 0)
        box.pack_start(row, False, False, 0)
    link_sleeves = load_sleeve_link(saved)
    sleeve_link = Gtk.CheckButton(label=tr('衣袖跟随上衣配色'))
    sleeve_link.set_name('wardrobe-link-sleeves')
    sleeve_link.set_active(link_sleeves)
    options = Gtk.Box(spacing=6)
    box.pack_start(options, False, False, 0)
    options.pack_start(sleeve_link, False, False, 0)
    skin_link = Gtk.CheckButton(label=tr('随肤色一起变化'))
    skin_link.set_name('wardrobe-link-skin')
    skin_link.set_no_show_all(True)
    options.pack_start(skin_link, False, False, 0)
    side_link = Gtk.CheckButton(label=tr('侧发跟随前发配色'))
    side_link.set_name('wardrobe-link-side-hair')
    side_link.set_no_show_all(True)
    options.pack_start(side_link, False, False, 0)
    tail_buttons = {}
    for side, label in [('left', tr('左马尾')), ('right', tr('右马尾'))]:
        button = Gtk.CheckButton(label=label)
        button.set_name('wardrobe-ponytail-' + side)
        button.set_no_show_all(True)
        options.pack_start(button, False, False, 0)
        tail_buttons[side] = button
    fang_toggle = Gtk.CheckButton(label=tr('虎牙（仅元气笑口）'))
    fang_toggle.set_name('wardrobe-fang')
    fang_toggle.set_no_show_all(True)
    options.pack_start(fang_toggle, False, False, 0)
    white_toggle = Gtk.CheckButton(label=tr('启用眼白'))
    white_toggle.set_name('wardrobe-eye-white')
    white_toggle.set_no_show_all(True)
    options.pack_start(white_toggle, False, False, 0)
    dual_fields = {'eyes': 'heterochromia', 'pupil': 'pupilHeterochromia'}
    dual_toggle = Gtk.CheckButton(label=tr('异瞳'))
    dual_side = Gtk.ToggleButton(label=tr('画面左眼'))
    for name, widget in [('enabled', dual_toggle), ('side', dual_side)]:
        widget.set_name('wardrobe-dual-' + name)
        widget.set_no_show_all(True)
        options.pack_start(widget, False, False, 0)
    gradient_toggle = Gtk.CheckButton(label=tr('头发渐变'))
    gradient_stop = Gtk.ToggleButton(label=tr('起点'))
    gradient_swap = Gtk.Button(label=tr('交换'))
    gradient_direction = Gtk.Button(label=tr('垂直'))
    directions = {'vertical': tr('垂直'), 'horizontal': tr('水平'), 'tips': tr('发梢')}
    gradient_controls = {'enabled': gradient_toggle, 'stop': gradient_stop,
                         'swap': gradient_swap, 'direction': gradient_direction}
    for name, widget in gradient_controls.items():
        widget.set_name('wardrobe-gradient-' + name)
        widget.set_no_show_all(True)
        options.pack_start(widget, False, False, 0)
    def display_name(appearance):
        name = appearance['name']
        return tr(name) if isinstance(name, _EditStatus) else name

    status = Gtk.Label(wrap=True, max_width_chars=46)
    status.set_name('wardrobe-status')
    box.pack_start(status, False, False, 0)
    buttons = Gtk.Box(spacing=8)
    box.pack_start(buttons, False, False, 0)
    import_button = Gtk.Button(label=tr('导入原版存档…'))
    export_button = Gtk.Button(label=tr('导出搭配…'))
    png_button = Gtk.Button(label=tr('导出透明 PNG…'))
    random_button = Gtk.Button(label=tr('随机搭配'))
    random_button.set_name('wardrobe-random')
    clear_button = Gtk.Button(label=tr('清空穿搭'))
    clear_button.set_name('wardrobe-clear')
    clear_button.set_tooltip_text(tr('卸下服饰与配件，保留默认前后发'))
    clear_button.set_sensitive(False)
    undo_button = Gtk.Button(label=tr('撤销'))
    undo_button.set_name('wardrobe-undo')
    undo_button.set_sensitive(False)
    icon_dir = Path(__file__).parent / 'icons' / 'lucide'
    for button, icon in ((random_button, 'shuffle'), (clear_button, 'eraser'), (undo_button, 'undo-2'),
                         (import_button, 'file-input'), (export_button, 'file-output'), (png_button, 'image-down')):
        try:
            action_icons.append((button, (icon_dir / f'{icon}.svg').read_bytes()))
        except OSError:
            continue
    refresh_icons()
    save_button = Gtk.Button(label=tr('保存为启动装扮'))
    save_button.set_name('wardrobe-save-default')
    save_button.set_sensitive(False)
    # Separate file actions from outfit edits so their minimum widths don't add up.
    files = Gtk.Box(spacing=8)
    box.pack_start(files, False, False, 0)
    files.pack_start(import_button, True, True, 0)
    files.pack_start(export_button, True, True, 0)
    files.pack_start(png_button, True, True, 0)
    create = Gtk.MenuButton(label=tr('创作工具 ▴'))
    create.set_name('wardrobe-create')
    create.get_style_context().add_class('island-drop')
    files.pack_start(create, False, False, 0)
    buttons.pack_start(random_button, True, True, 0)
    buttons.pack_start(clear_button, True, True, 0)
    buttons.pack_start(undo_button, True, True, 0)
    buttons.pack_start(save_button, True, True, 0)
    current = None
    undo_history = []
    pending_undo_snapshots = []
    pending_undo_restore = None
    preview_valid = False
    preview_pending = False
    close_after_preview = False
    preview_rig = None
    last_valid_appearance = None
    preview_started = time.monotonic()
    preview_displayed = None
    preview_size = None
    preview_pixbufs = OrderedDict()
    preview_cache = OrderedDict()
    preview_cache_bytes = 0
    prefetch_cancel = threading.Event()
    prefetch_candidates = iter(presets[:PREVIEW_CACHE_ENTRIES])
    editor_parts = None
    accessory_rows = None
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
        # Position and layer edits also sync the palette. Keep unchanged pixels.
        state = (rgb, name)
        if getattr(button, '_swatch_state', None) == state:
            return
        image = button.get_image()
        if rgb is None:
            if image is not None:
                button.set_image(None)
            button.set_label(tr('原色'))
        else:
            pixels = bytes((*rgb, 255)) * (20 * 20)
            pixbuf = pixbuf_data(pixels, 20, 20)
            if image is None:
                if button.get_label():
                    button.set_label('')
                button.set_image(Gtk.Image.new_from_pixbuf(pixbuf))
                button.set_always_show_image(True)
            else:
                image.set_from_pixbuf(pixbuf)
        button.set_tooltip_text(name)
        button.get_accessible().set_name(name)
        button._swatch_state = state

    tint_widgets = {}
    tint_mode = 'normal'

    def order_tints(key):
        nonlocal tint_mode
        hair = key in ('front', 'back', 'ponytail', 'tuft', 'streak', 'sideHair', 'hairHighlight')
        # Short custom catalogs do not have Android's complete eye palette.
        dual = dual_values(key).get('enabled') is True and 31 in tint_widgets
        mode = 'dual' if dual else 'hair' if hair else 'normal'
        if mode == tint_mode:
            return
        tint_mode = mode
        preferred = ()
        if dual:
            preferred = (31, 7, 15, 3, 5, 4, 2, 8)
        elif hair:
            preferred = (0, 9, 10, 11, 12, 14, 15, 16, 17, 13, 18, 27, 30)
        order = dict.fromkeys((*preferred, *tint_widgets))
        for position, index in enumerate(i for i in order if i in tint_widgets):
            button = tint_widgets[index]
            hidden = dual and index not in preferred
            button.set_no_show_all(hidden)
            button.set_visible(not hidden)
            color.reorder_child(button, position)

    def make_palette(row, palette):
        buttons = {}
        first = None
        for index, entry in enumerate(palette):
            if row is color and entry.get('custom'):
                continue
            rgb = appearance_rgb(entry['color'], palette)
            button = Gtk.RadioButton.new_from_widget(first)
            if first is None:
                first = button
            button.set_mode(False)
            button.get_style_context().add_class('swatch')
            paint_swatch(button, rgb, entry['name'])
            # A click on the active color can still change its linked counterpart.
            signal = 'clicked' if row is color else 'toggled'
            button.connect(signal, change_color, row, entry['color'], index)
            row.pack_start(button, False, False, 0)
            if row is color:
                tint_widgets[index] = button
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

    def gradient_values():
        value = current.get('hairGradient')
        return value if isinstance(value, dict) else {}

    def gradient_active(key):
        return _hair_gradient_setting({'category': key}, current) is not None

    def sync_gradient(key):
        visible = key in ('front', 'back', 'ponytail', 'tuft', 'sideHair')
        active = gradient_active(key)
        gradient_toggle.set_active(active)
        for name, widget in gradient_controls.items():
            widget.set_visible(visible if name == 'enabled' else active)
        # Android routes swatches to the selected side hair before gradient stops.
        gradient_stop.set_visible(active and dye_target(key) is None)
        gradient_stop.set_label(tr('终点') if gradient_stop.get_active() else tr('起点'))
        direction = normalized_direction(gradient_values())
        gradient_direction.set_label(directions[direction])

    def dual_values(key):
        value = current.get(dual_fields.get(key))
        return value if isinstance(value, dict) else {}

    def sync_dual(key):
        enabled = dual_values(key).get('enabled') is True
        dual_toggle.set_visible(key in dual_fields)
        dual_toggle.set_label(tr('瞳孔异色') if key == 'pupil' else tr('异瞳'))
        dual_toggle.set_active(enabled)
        dual_side.set_visible(enabled)
        dual_side.set_label(tr('画面右眼') if dual_side.get_active() else tr('画面左眼'))
        if 0 in tint_widgets:
            tint_widgets[0].set_sensitive(not enabled)

    def sync_palette(controls, key):
        nonlocal picker_rgb
        buttons, custom = controls
        # Numeric IDs in imported appearances use the same palette as the renderer.
        target = dye_target(key)
        if controls is tints:
            label = (target.get('label') or target.get('name') or focused_item) if target else None
            title = tr('{label}的颜色', label=label) if label else tr('染色')
            # Never turn an unavailable single-item dye into a category edit.
            blocked = None
            stacked = key in STACK_CATEGORIES
            selected_id = focused_item if stacked else current['selected'].get(key)
            item = items.get(selected_id) if isinstance(selected_id, str) else None
            # A saved ID from another category has no individual dye target.
            # Never fall back to recoloring the whole stack in that case.
            if stacked and selected_id and (item is None or item.get('category') != key):
                blocked = tr('配饰缺失')
            elif item and item.get('category') == key:
                # Single slots such as humanEars also follow explicit skin tones.
                if skin_overrides_dye(item, current):
                    blocked = tr('随肤色一起变化')
                elif stacked and item.get('fixedColor') is True:
                    blocked = tr('固定颜色')
            dye_row.set_sensitive(blocked is None)
            if blocked:
                title = blocked
            dye_caption.set_text(title)
            dye_caption.set_tooltip_text(title if label else None)
            color.get_accessible().set_name(title)
        index = _item_color_index(target, current, catalog['palettes']) if target else None
        color_key = 'front' if key == 'sideHair' and side_link.get_active() else key
        value = current['colors'].get(color_key, '') if index is None else index
        rgb = appearance_rgb(value, catalog['palettes'])
        if gradient_active(key) and target is None:
            stops = _gradient_parameters(gradient_values(), catalog['palettes'])
            rgb = stops[int(gradient_stop.get_active())]
        if dual_values(key).get('enabled') is True:
            sides = _dual_colors(dual_values(key), catalog['palettes'])
            rgb = sides[int(dual_side.get_active())]
        if key == 'skin':
            if 'skinTone' in current or 'customSkinColor' in current:
                tone, hex_color, _ = skin_settings(current, catalog)
                rgb = appearance_rgb(hex_color or tone, catalog['skinPalettes'])
            r, g, b = rgb or (255, 245, 238)
            skin_picker.set_rgba(Gdk.RGBA(r / 255, g / 255, b / 255, 1.0))
        else:
            picker_rgb = rgb or (196, 180, 205)
            paint_swatch(free_picker, picker_rgb, tr('自由选色 · HEX / RGB'))
        selected = buttons.get(rgb)
        if selected is None or selected.get_no_show_all():
            paint_swatch(custom, rgb, tr('存档配色（自定义）'))
            custom.show()
            selected = custom
        else:
            custom.hide()
        selected.set_active(True)

    def add_tile(item_id, label, *, visible=True):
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
        if visible:
            part.add(button)
            button.get_parent().set_can_focus(False)
        part_tiles[item_id] = button, icon

    def update_layer_actions(choice):
        # The selector lists the frontmost layer first, unlike serialized order.
        index = choice.get_active()
        last = len(choice.get_model()) - 1
        for action in ('up', 'top'):
            layer_buttons[action].set_sensitive(index > 0)
        for action in ('down', 'bottom'):
            layer_buttons[action].set_sensitive(0 <= index < last)
        choice.set_tooltip_text(choice.get_active_text())

    layer_choice.connect('changed', update_layer_actions)

    layer_list_key = None

    def refresh_layers(*_):
        nonlocal layer_list_key
        if current is None or not layer_panel.get_expanded():
            return
        # Dye, position and temporary fang substitutions do not change selected slots.
        selection = tuple((key, tuple(selected_ids(key, value)))
                          for key, value in current['selected'].items() if value)
        signature = (selection, layer_order_ids(current))
        if signature == layer_list_key:
            return
        selected = layer_choice.get_active_id()
        layer_choice.remove_all()
        for key in reversed(ordered_layer_ids(catalog, current)):
            item = items.get(key, {})
            layer_choice.append(key, item.get('label') or item.get('name') or key)
        if not selected or not layer_choice.set_active_id(selected):
            layer_choice.set_active(0)
        if layer_choice.get_active() < 0:
            update_layer_actions(layer_choice)
        layer_buttons['reset'].set_sensitive(bool(signature[1]))
        layer_list_key = signature
        drag_menu.set_sensitive(len(layer_choice.get_model()) > 1)

    def populate_drag_list(*_):
        drag_model.clear()
        for row in layer_choice.get_model():
            drag_model.append((row[0], row[1]))

    def finish_layer_drag(*_):
        # GTK finishes a move as an insert/delete pair. Never persist the intermediate copy.
        if closed or syncing or current is None or not drag_panel.get_visible():
            return
        before = [row[1] for row in layer_choice.get_model()]
        after = [row[1] for row in drag_model]
        if before == after:
            return
        if len(before) != len(after) or set(before) != set(after):
            populate_drag_list()
            return
        candidate = deepcopy(current)
        candidate['layerOrder'] = after[::-1]
        apply_edit(candidate)

    def cancel_layer_drag(*_):
        # GTK also sends drag-end on failure. Restore the last committed order
        # first so that event cannot publish a cancelled move or add an undo step.
        if not closed and drag_panel.get_visible():
            populate_drag_list()
        return False  # Preserve GTK's standard failure feedback.

    drag_panel.connect('show', populate_drag_list)
    drag_view.connect('drag-failed', cancel_layer_drag)
    drag_view.connect_after('drag-end', finish_layer_drag)

    def move_layer(button, action):
        if syncing or closed or current is None:
            return
        order = []
        if action != 'reset':
            order = ordered_layer_ids(catalog, current)
            key = layer_choice.get_active_id()
            if key not in order:
                return
            at = order.index(key)
            to = {'top': len(order) - 1, 'bottom': 0, 'up': at + 1, 'down': at - 1}[action]
            if to == at or not 0 <= to < len(order):
                return
            order.insert(to, order.pop(at))
        candidate = deepcopy(current)
        candidate['layerOrder'] = order
        apply_edit(candidate)

    layer_panel.connect('notify::expanded', refresh_layers)
    for action, button in layer_buttons.items():
        button.connect('clicked', move_layer, action)

    def skin_link_target():
        key = category.get_active_id()
        equipped = selected_ids(key, current['selected'].get(key, ''))
        target = focused_item if focused_item in equipped else next(iter(equipped), None)
        item = items.get(target)
        if (item and item.get('skinLinked') and item.get('category') == key
                and key != 'humanEars' and not item.get('skin')):
            return item
        return None

    def refresh_editor():
        nonlocal syncing, thumbnail_generation, thumbnail_cancel, thumbnail_future, editor_parts
        nonlocal deferred_thumbnails, focused_item, accessory_rows
        if current is None:
            return
        key = category.get_active_id()
        group, ids, known = category_parts.get(key, (None, (), ()))
        chosen = current['selected'].get(key, '') if group else ''
        equipped = selected_ids(key, chosen)
        orphans = tuple(entry for entry in equipped if entry not in known)
        syncing = True
        try:
            refresh_layers()
            removable = (not group or group.get('optional') is not False
                         or key in ('front', 'back')
                         or (key == 'top' and bool(current['selected'].get('dress'))))
            if editor_parts != (key, orphans, removable):
                editor_parts = key, orphans, removable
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
                # An off-grid radio keeps incomplete saves from selecting the first item.
                add_tile('', tr('无'), visible=removable)
                for item_id in ids + orphans:
                    label = items.get(item_id, {}).get('label', item_id)
                    if item_id in orphans:
                        label += tr('（存档）')
                    add_tile(item_id, label)
                    if item_id in items and item_id not in thumbnails:
                        deferred_thumbnails.append(item_id)
                part.show_all()
                scroll.get_vadjustment().set_value(0)
            # Catalog labels and language are fixed for the window's lifetime.
            rows = (key, tuple(equipped)) if key in STACK_CATEGORIES else None
            if rows != accessory_rows:
                accessory.remove_all()
                if rows is not None:
                    for entry in equipped:
                        label = items.get(entry, {}).get('label', entry)
                        accessory.append(entry, tr('单独调整：{label}（{count}/{limit}）',
                                                   label=label, count=len(equipped), limit=stack_limit(key)))
                accessory_rows = rows
            if key in STACK_CATEGORIES:
                for entry, (button, _) in part_tiles.items():
                    button.set_active(entry in equipped if entry else not equipped)
                if focused_item not in equipped:
                    focused_item = next(iter(equipped), None)
                if focused_item and accessory.get_active_id() != focused_item:
                    accessory.set_active_id(focused_item)
            else:
                part_tiles[chosen][0].set_active(True)
            accessory.set_visible(key in STACK_CATEGORIES and len(equipped) > 1)
            movable = (key in STACK_CATEGORIES and focused_item in equipped
                       and items.get(focused_item, {}).get('category') == key)
            # An unavailable saved item must not hide the way back to a valid one.
            position_toggle.set_visible(movable)
            accessory_bar.set_visible(movable or accessory.get_visible())
            if not movable:
                position_toggle.set_active(False)
            position_row.set_visible(movable and position_toggle.get_active())
            if movable:
                title = tr('位置微调')
                if key == 'faceAcc':
                    label = items[focused_item].get('label') or ''
                    title = tr('调整痣') if '痣' in label else tr('调整配饰')
                position_toggle.set_label(title)
                x, y = accessory_offset(current, focused_item)
                position_label.set_text(tr('位置 ({x:g}, {y:g})', x=x, y=y))
                flip_button.set_active(accessory_flipped(current, focused_item))
                angle = accessory_rotation(current, focused_item)
                rotation.set_value(angle - math.copysign(360, angle) if abs(angle) > 180 else angle)
            fang_toggle.set_visible(key == 'mouth' and FANG_ID in items)
            fang_toggle.set_active(current.get('fangEnabled') is True)
            white_toggle.set_visible(key == 'eyeWhite' and EYE_WHITE_ID in ids)
            white_toggle.set_active(current['selected'].get('eyeWhite') == EYE_WHITE_ID)
            linked_item = skin_link_target()
            skin_link.set_visible(linked_item is not None)
            skin_link.set_active(linked_item is not None and skin_linked(linked_item, current))
            side_link.set_visible(key == 'sideHair')
            side_link.set_active(current.get('sideHairFollowsFront') is True)
            tail = current['selected'].get('ponytail')
            visible = key == 'ponytail' and isinstance(tail, str) and paired_tail(items.get(tail, {}))
            for button in tail_buttons.values():
                button.set_visible(visible)
            if visible:
                for button, enabled in zip(tail_buttons.values(), tail_sides(current, tail)):
                    button.set_active(enabled)
            sync_gradient(key)
            sync_dual(key)
            order_tints(key)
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
            status.set_text(tr('缩略图不可用：{error}', error=error))
        return False

    def show(appearance, *, record_undo=False, reconcile_layers=False):
        nonlocal current, preview_rig, preview_generation, preview_cancel
        nonlocal preview_source, preview_valid, preview_pending, close_after_preview
        nonlocal handoff_future, pending_undo_restore
        # Android persist() reconciles manual slots with the edited outfit. Do this
        # before queuing preview/undo, never on passive loads or undo restoration.
        if reconcile_layers and layer_order_ids(appearance):
            appearance = dict(appearance, layerOrder=ordered_layer_ids(catalog, appearance))
        if not record_undo:
            pending_undo_snapshots.clear()
        elif pending_undo_restore is not None:
            pending_undo_restore = None
        if handoff_future is not None:
            handoff_future.cancel()
            handoff_future = None
        # A failed preview stays editable for retry, but must not become an
        # undo target. Keep intermediate edits within a pending burst intact.
        previous = current if preview_pending or preview_valid else last_valid_appearance
        preview_valid = False
        preview_pending = True
        thumbnails_allowed.clear()
        close_after_preview = False
        if preview_rig is not None:
            _cancel_preview_rig(preview_rig)
        preview_cancel.set()
        if preview_future is not None:
            preview_future.cancel()
        preview_cancel = threading.Event()
        preview_generation += 1
        preview_rig = None
        sync_preview_motion()
        preview_pixbufs.clear()
        commit.set_label(tr('保存并关闭'))
        commit.set_sensitive(current is not None)
        undo_button.set_sensitive(False)
        # Android's final preset handler restores independent dyes. Only a dye
        # edit or explicitly enabling the link should synchronize the sleeves.
        next_appearance = deepcopy(appearance)
        if record_undo and previous is not None:
            # A drag or key repeat may cancel previews indefinitely. Bound distinct
            # snapshots immediately, but publish only after successful validation.
            push_undo_snapshot(pending_undo_snapshots, previous, next_appearance,
                               catalog['palettes'], items=items)
        current = next_appearance
        save_button.set_sensitive(False)
        status.set_text(tr('{name}（预览载入中）', name=display_name(appearance)))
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
        key = appearance_key(appearance, catalog['palettes'], items=items)
        sync_preset_selection(key)
        cancel_prefetched_bundles(except_key=key)
        # Stage in parallel; only a successfully previewed and saved generation can publish.
        cached = preview_cache.get(key)
        exchange = None
        if handoff_pool is not None and key != stored_key:
            if cached is None and key not in prefetched_bundles:
                exchange = _DyeExchange()
            handoff_future = handoff_pool.submit(prepare_handoff, generation, appearance, cancel, exchange)

        def build_preview():
            if cancel.is_set():
                return
            try:
                rig = prepare_preview_rig(root, catalog, appearance, cancel=cancel, exchange=exchange)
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
            geometry, frame, revisions, _ = cached
            if not _sources_current(revisions):
                build_preview()
                return
            # The cached image is immutable. Each visit owns its animation state.
            rig = _restore_preview(geometry, frame, revisions)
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

        try:
            bundle = Path(tempfile.mkdtemp(prefix='preset-', dir=scratch))
            if _write_tracked_bundle(root, catalog, preset, bundle, stop, revisions) is not None:
                prefetched_bundles[key] = bundle, revisions
        except (OSError, ValueError, KeyError):
            # Partial output stays private; a later explicit selection can retry.
            return

    def prepare_handoff(generation, appearance, cancel, exchange):
        # Single producer; only the last saved generation can be published.
        for previous in scratch.iterdir():
            if previous.name.isdecimal():
                shutil.rmtree(previous)
        bundle = scratch / str(generation)
        key = appearance_key(appearance, catalog['palettes'], items=items)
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
        if _write_tracked_bundle(root, catalog, appearance, bundle, cancel, {}, exchange) is not None:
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
        preview_cache[key] = _preview_geometry(rig), frame, rig['revisions'], cost
        preview_cache_bytes += cost
        return True

    def prefetch_next():
        if prefetch_cancel.is_set() or show_pipe is None:
            return
        for preset in prefetch_candidates:
            key = appearance_key(preset, catalog['palettes'], items=items)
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

    # Use the compositor clock only during transitions. A newer change replaces
    # the previous target, starting at the last painted frame, not its endpoint.
    transitions = {}

    def stop_transition(widget, *, finish=False):
        active = transitions.pop(widget, None)
        if active is not None:
            callback, paint = active
            widget.remove_tick_callback(callback)
            if finish:
                paint(1.0)

    def sync_preview_motion(*_):
        nonlocal timer_source
        motion = not closed and window.get_mapped() and motion_settings.props.gtk_enable_animations
        if not motion:
            # Unmapped widgets have no frame ticks to finish an in-flight fade.
            for widget in tuple(transitions):
                stop_transition(widget, finish=not closed)
        if not motion or preview_rig is None:
            if preview_rig is not None and 'warm_allowed' in preview_rig and not preview_rig['cancel'].is_set():
                preview_rig['warm_allowed'].clear()
            if timer_source is not None:
                GLib.source_remove(timer_source)
                timer_source = None
            return
        if 'warm_allowed' in preview_rig:
            preview_rig['warm_allowed'].set()
        else:
            warm_preview_rig(preview_rig, 0.0)
        if timer_source is None:
            timer_source = GLib.timeout_add(33, animate_preview)

    motion_settings = window.get_settings()
    motion_handler = motion_settings.connect('notify::gtk-enable-animations', sync_preview_motion)
    window.connect('destroy', lambda _: motion_settings.disconnect(motion_handler))

    def transition(widget, duration_ms, paint):
        stop_transition(widget)
        if not widget.get_mapped() or not widget.get_settings().props.gtk_enable_animations:
            paint(1.0)
            return
        start = widget.get_frame_clock().get_frame_time()

        def tick(_, clock):
            t = min(1.0, max(0, clock.get_frame_time() - start) / (duration_ms * 1000))
            if t == 1.0:
                transitions.pop(widget, None)
            paint(1 - (1 - t) ** 3)
            return t < 1.0

        paint(0.0)
        transitions[widget] = (widget.add_tick_callback(tick), paint)

    preview.transitioning = False

    def change_preview(frame, *, immediate=False):
        previous = preview_displayed
        if immediate or previous is None or previous is frame or previous.size != frame.size:
            preview.transitioning = False
            stop_transition(preview)
            display_frame(frame)
            return
        # Premultiplied alpha avoids dark fringes around disappearing accessories.
        pair = None

        def blend(amount):
            nonlocal pair
            preview.transitioning = amount < 1.0
            if amount == 1.0:
                display_frame(frame)
            elif amount > 0:
                if pair is None:
                    pair = previous.convert('RGBa'), frame.convert('RGBa')
                display_frame(Image.blend(*pair, amount).convert('RGBA'), transient=True)

        transition(preview, 160, blend)

    def apply_preview(generation, appearance_key, rig, frame, error):
        nonlocal preview_rig, preview_started, preview_valid, preview_pending
        nonlocal close_after_preview, pending_undo_restore, last_valid_appearance
        if generation != preview_generation or preview_cancel.is_set():
            return False
        preview_pending = False
        should_close = close_after_preview
        close_after_preview = False
        commit.set_sensitive(True)
        if error is not None:
            # Don't let a held arrow overwrite the failed edit before a retry.
            stop_move()
            preview_cancel.set()
            thumbnails_allowed.set()
            if pending_undo_restore is not None:
                undo_history.append(pending_undo_restore)
                pending_undo_restore = None
            pending_undo_snapshots.clear()
            undo_button.set_sensitive(bool(undo_history))
            status.set_text(tr('无法预览，未保存：{error}', error=error))
            commit.set_label(tr('重试预览'))
            return False
        preview_valid = True
        last_valid_appearance = deepcopy(current)
        clear_button.set_sensitive(True)
        if pending_undo_restore is not None:
            pending_undo_restore = None
        else:
            undo_history.extend(pending_undo_snapshots)
            del undo_history[:-UNDO_HISTORY_LIMIT]
        pending_undo_snapshots.clear()
        undo_button.set_sensitive(bool(undo_history))
        # Validation is complete. A closing window won't paint another frame.
        if should_close and persist():
            window.destroy()
            return False
        save_button.set_sensitive(True)
        cache_preview(appearance_key, rig, frame)
        preview_rig = rig
        preview_started = time.monotonic()
        change_preview(frame, immediate=should_close)
        if not should_close:  # Preserve the save error while showing the new preview.
            status.set_text(display_name(current))
        thumbnails_allowed.set()
        if window.get_visible():
            sync_preview_motion()
        elif show_pipe is not None:
            prefetch_next()
        return False

    def change_skin(index, custom_color=''):
        candidate = deepcopy(current)
        candidate['skinTone'] = index
        candidate['customSkinColor'] = custom_color
        # Clear the old NES tint in the same undo transaction.
        candidate['colors']['skin'] = ''
        apply_edit(candidate)

    def choose_skin(button):
        if syncing or current is None:
            return
        rgba = button.get_rgba()
        change_skin(0, '#%02x%02x%02x' % tuple(round(v * 255) for v in
                                              (rgba.red, rgba.green, rgba.blue)))

    skin_picker.connect('color-set', choose_skin)

    def change_color(button, row, value, index):
        if syncing or current is None or not button.get_active():
            return
        if row is skin:
            change_skin(index)
            return
        apply_dye(value, index)

    def apply_dye(value, index):
        if not dye_row.get_sensitive():
            refresh_editor()
            return
        key = category.get_active_id()
        target = dye_target(key)
        if dual_values(key).get('enabled') is True:
            if index:
                change_dual({'right' if dual_side.get_active() else 'left': index})
        elif target:
            edit('itemColors', target['id'], index, unlink_side=key == 'sideHair')
        elif gradient_active(key):
            change_gradient({'to' if gradient_stop.get_active() else 'from': index})
        else:
            edit('colors', key, value, unlink_side=key == 'sideHair')

    tints = make_palette(color, catalog['palettes'])
    tones = make_palette(skin, catalog['skinPalettes'])

    def choose_free_color(rgb):
        if closed or syncing or current is None or not dye_row.get_sensitive():
            return
        palette = catalog['palettes']
        try:
            index = register_free_color(palette, saved, '#%02x%02x%02x' % rgb)
        except OSError as exc:
            status.set_text(tr('无法加入色板：{exc}', exc=exc))
            refresh_editor()
            return
        # Reuse the current-color preview instead of allocating a radio button
        # for every intermediate slider value (Android renderSwatches skips custom).
        apply_dye(palette[index]['color'], index)

    def open_rgb(_button):
        if current is None or syncing or not dye_row.get_sensitive():
            return
        dialog = Gtk.Dialog(title=tr('自由选色'), transient_for=window, modal=True,
                            destroy_with_parent=True)
        dialog.set_name('wardrobe-rgb-dialog')
        dialog.add_button(tr('保存颜色'), Gtk.ResponseType.APPLY)
        dialog.add_button(tr('完成'), Gtk.ResponseType.OK)
        grid = Gtk.Grid(column_spacing=12, row_spacing=8, margin=12)
        dialog.get_content_area().add(grid)
        preview = Gtk.Image()
        entry = Gtk.Entry(max_length=7, width_chars=9)
        entry.set_name('wardrobe-rgb-hex')
        grid.attach(Gtk.Label(label='HEX'), 0, 0, 1, 1)
        grid.attach(entry, 1, 0, 1, 1)
        grid.attach(preview, 2, 0, 1, 1)
        scales = []
        for row, channel in enumerate('RGB', 1):
            scale = Gtk.Scale.new_with_range(Gtk.Orientation.HORIZONTAL, 0, 255, 1)
            scale.set_digits(0)
            scale.set_value_pos(Gtk.PositionType.RIGHT)
            scale.set_size_request(230, -1)
            scale.set_name('wardrobe-rgb-' + channel)
            scale.get_accessible().set_name(channel)
            grid.attach(Gtk.Label(label=channel), 0, row, 1, 1)
            grid.attach(scale, 1, row, 2, 1)
            scales.append(scale)

        updating = False
        pending = None
        value = picker_rgb

        def cancel_timer(*_args):
            nonlocal pending
            if pending is not None:
                GLib.source_remove(pending)
                pending = None

        def apply():
            nonlocal pending
            pending = None
            choose_free_color(value)
            return False

        def sync(rgb):
            nonlocal updating, value
            updating = True
            value = rgb
            entry.set_text('#%02x%02x%02x' % rgb)
            for scale, n in zip(scales, rgb):
                scale.set_value(n)
            preview.set_from_pixbuf(pixbuf_data(bytes((*rgb, 255)) * 900, 30, 30))
            updating = False

        def slide(_scale):
            nonlocal pending
            if updating:
                return
            sync(tuple(round(scale.get_value()) for scale in scales))
            # Bound palette writes and preview rebuilds during a continuous drag.
            if pending is None:
                pending = GLib.timeout_add(80, apply)

        def commit_hex(*_args):
            text = _free_color(entry.get_text())
            rgb = tuple(bytes.fromhex(text[1:])) if text else value
            changed = rgb != value
            sync(rgb)
            if changed or pending is not None:
                cancel_timer()
                apply()
            return False

        def respond(control, response):
            commit_hex()
            if response == Gtk.ResponseType.APPLY:
                update_favorites('#%02x%02x%02x' % value)
            else:
                control.destroy()

        sync(value)
        for scale in scales:
            scale.connect('value-changed', slide)
        entry.connect('activate', commit_hex)
        entry.connect('focus-out-event', commit_hex)
        dialog.connect('response', respond)
        dialog.connect('destroy', cancel_timer)
        dialog.show_all()

    free_picker.connect('clicked', open_rgb)

    # Favorites are independent of palette indexes referenced by saved outfits.
    favorites_path = Path(saved).with_name('wardrobe-favorites.json')
    favorites = load_favorite_colors(favorites_path)

    def update_favorites(value, remove=False):
        try:
            updated = update_favorite_color(favorites_path, value, remove=remove)
        except OSError as exc:
            status.set_text(tr('无法更新收藏：{exc}', exc=exc))
            return
        favorites[:] = updated
        render_favorites()
        status.set_text(tr('颜色已删除') if remove else tr('颜色已保存'))

    def save_current_color(_button):
        update_favorites('#%02x%02x%02x' % picker_rgb)

    def favorite_button(value):
        button = Gtk.Button()
        button.get_style_context().add_class('swatch')
        paint_swatch(button, tuple(bytes.fromhex(value[1:])), tr('已保存颜色 {value} · 长按删除', value=value))
        timer = None
        held = False

        def confirm():
            nonlocal timer, held
            timer = None
            held = True
            dialog = Gtk.MessageDialog(transient_for=window, modal=True, destroy_with_parent=True,
                                       text=tr('删除这个颜色？'), secondary_text=value)
            dialog.add_buttons(tr('取消'), Gtk.ResponseType.CANCEL, tr('删除'), Gtk.ResponseType.OK)
            dialog.set_default_response(Gtk.ResponseType.CANCEL)

            def respond(control, response):
                control.destroy()
                if response == Gtk.ResponseType.OK:
                    update_favorites(value, remove=True)

            dialog.connect('response', respond)
            dialog.show_all()
            return False

        def cancel(*_args):
            nonlocal timer
            if timer is not None:
                GLib.source_remove(timer)
                timer = None

        def press(_button):
            nonlocal timer, held
            cancel()
            held = False
            timer = GLib.timeout_add(500, confirm)

        def apply(_button):
            nonlocal held
            cancel()
            if not held:
                choose_free_color(tuple(bytes.fromhex(value[1:])))
            held = False

        button.connect('pressed', press)
        for signal in ('released', 'leave-notify-event', 'grab-broken-event', 'unmap', 'destroy'):
            button.connect(signal, cancel)
        button.connect('clicked', apply)
        return button

    def render_favorites():
        for child in favorite_row.get_children():
            child.destroy()
        for value in favorites:
            favorite_row.pack_start(favorite_button(value), False, False, 0)
        favorite_row.show_all()

    save_color.connect('clicked', save_current_color)
    render_favorites()

    def focus_accessory(control):
        nonlocal focused_item
        if not syncing and control.get_active_id():
            focused_item = control.get_active_id()
            refresh_editor()

    accessory.connect('changed', focus_accessory)

    def move_accessory(button, dx, dy):
        if closed or syncing or current is None or not position_row.get_visible():
            return
        candidate = deepcopy(current)
        offsets = candidate.get('headwearOffsets')
        if not isinstance(offsets, dict):
            offsets = candidate['headwearOffsets'] = {}
        if button is flip_button or button is rotation:
            entry = offsets.get(focused_item)
            if not isinstance(entry, dict):
                entry = offsets[focused_item] = {'x': 0, 'y': 0}
            if button is flip_button:
                entry['flip'] = button.get_active()
            else:
                entry['rotation'] = rotation.get_value_as_int()
        elif dx == dy == 0:
            if focused_item not in offsets:
                return
            del offsets[focused_item]
        else:
            x, y = accessory_offset(current, focused_item)
            entry = offsets.get(focused_item)
            if not isinstance(entry, dict):
                entry = offsets[focused_item] = {}
            entry.update(x=x + dx, y=y + dy)
            if accessory_offset(candidate, focused_item) != (x + dx, y + dy):
                status.set_text(tr('已达到配饰移动范围上限'))
                return
        apply_edit(candidate)
        return True

    move_timer = None

    def stop_move(*_args):
        nonlocal move_timer
        if move_timer is not None:
            GLib.source_remove(move_timer)
            move_timer = None
        return False

    def start_move(button, event, dx, dy):
        nonlocal move_timer
        if event.get_button()[1] != 1:
            return False
        stop_move()
        selected = focused_item
        key = category.get_active_id()

        def repeat():
            nonlocal move_timer
            if (not closed and selected == focused_item and key == category.get_active_id()
                    and button.get_mapped()):
                # Never supersede a move before its preview can report failure.
                if preview_pending or move_accessory(button, dx, dy):
                    return True
            move_timer = None
            return False

        move_timer = GLib.timeout_add(90, repeat)
        return False  # GTK still delivers the normal click on release.

    for name, label, dx, dy, title in [
            ('left', '←', -10, 0, tr('向左移动')),
            ('up', '↑', 0, -10, tr('向上移动')),
            ('down', '↓', 0, 10, tr('向下移动')),
            ('right', '→', 10, 0, tr('向右移动')),
            ('reset', tr('位置复原'), 0, 0, None)]:
        move = Gtk.Button(label=label)
        move.set_name('wardrobe-move-' + name)
        move.connect('clicked', move_accessory, dx, dy)
        if title:
            move.get_accessible().set_name(title)
            move.set_tooltip_text(title)
        if dx or dy:
            move.connect('button-press-event', start_move, dx, dy)
            for signal in ('button-release-event', 'leave-notify-event', 'grab-broken-event', 'unmap'):
                move.connect(signal, stop_move)
        position_row.pack_start(move, False, False, 0)
    flip_button = Gtk.ToggleButton(label=tr('水平翻转'))
    flip_button.set_name('wardrobe-flip')
    flip_button.connect('toggled', move_accessory, 0, 0)
    position_row.pack_start(flip_button, False, False, 0)
    rotation = Gtk.SpinButton.new_with_range(-180, 180, 1)
    rotation.set_name('wardrobe-rotation')
    rotation.get_accessible().set_name(tr('配饰旋转角度'))
    rotation.connect('value-changed', move_accessory, 0, 0)
    position_row.pack_start(Gtk.Label(label=tr('旋转°')), False, False, 0)
    position_row.pack_start(rotation, False, False, 0)
    for child in position_row.get_children():
        child.show()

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
                    status.set_text(tr('这一类最多 {limit} 件，请先取消一件', limit=stack_limit(key)))
                    return
                focused_item = item_id
        elif not button.get_active():
            return
        edit('selected', key, item_id)

    def toggle_effect(button, field):
        if not syncing and not closed and current is not None:
            candidate = deepcopy(current)
            candidate[field] = button.get_active()
            apply_edit(candidate)

    def toggle_tail(button, side):
        if syncing or closed or current is None:
            return
        tail = current['selected'].get('ponytail')
        if not isinstance(tail, str) or not paired_tail(items.get(tail, {})):
            return
        candidate = deepcopy(current)
        if not isinstance(candidate.get('ponytailSides'), dict):
            candidate['ponytailSides'] = {}
        value = dict(zip(('left', 'right'), tail_sides(current, tail)))
        value[side] = button.get_active()
        candidate['ponytailSides'][tail] = value
        apply_edit(candidate)

    for side, button in tail_buttons.items():
        button.connect('toggled', toggle_tail, side)
    def toggle_skin_link(button):
        if syncing or closed or current is None:
            return
        target = skin_link_target()
        if target is not None:
            edit('skinLinks', target['id'], button.get_active())

    skin_link.connect('toggled', toggle_skin_link)
    side_link.connect('toggled', toggle_effect, 'sideHairFollowsFront')
    fang_toggle.connect('toggled', toggle_effect, 'fangEnabled')

    def edit(field, key, value, *, unlink_side=False):
        previous = current.get(field)
        unlink_side = unlink_side and current.get('sideHairFollowsFront') is True
        sync_pair = (field == 'colors' and link_sleeves and key in ('top', 'sleeves')
                     and previous.get('sleeves' if key == 'top' else 'top', '') != value)
        if (not sync_pair and not unlink_side and not (field == 'selected' and key in STACK_CATEGORIES)
                and isinstance(previous, dict) and previous.get(key, '') == value
                and (field != 'itemColors' or item_palette_index(previous[key], catalog['palettes']) is not None)):
            return
        candidate = deepcopy(current)
        if unlink_side:
            candidate['sideHairFollowsFront'] = False
        if field == 'selected':
            select_part(candidate[field], key, value)
        elif field == 'colors':
            linked_colors(candidate[field], key, value, link_sleeves)
        else:
            if not isinstance(previous, dict):
                candidate[field] = {}
            candidate[field][key] = value
        apply_edit(candidate)

    def toggle_white(button):
        if not syncing and not closed and current is not None and button.get_visible():
            edit('selected', 'eyeWhite', EYE_WHITE_ID if button.get_active() else '')

    white_toggle.connect('toggled', toggle_white)

    def change_dual(changes):
        key = category.get_active_id()
        if syncing or closed or current is None or key not in dual_fields:
            return
        candidate = deepcopy(current)
        value = {**dual_values(key), **changes}
        left, right = dual_indices(value, catalog['palettes'])
        candidate[dual_fields[key]] = {'enabled': value.get('enabled') is True,
                                       'left': left, 'right': right}
        apply_edit(candidate)

    dual_toggle.connect('toggled', lambda button: change_dual({'enabled': button.get_active()}))
    dual_side.connect('toggled', lambda button: refresh_editor())

    def change_gradient(changes):
        if syncing or closed or current is None:
            return
        candidate = deepcopy(current)
        value = {**gradient_values(), **changes}
        start, end = gradient_indices(value, catalog['palettes'])
        candidate['hairGradient'] = {'enabled': value.get('enabled') is True,
                                     'from': start, 'to': end, 'direction': normalized_direction(value)}
        apply_edit(candidate)

    def swap_gradient(button):
        start, end = gradient_indices(gradient_values(), catalog['palettes'])
        change_gradient({'from': end, 'to': start})

    def cycle_direction(button):
        direction = normalized_direction(gradient_values())
        keys = list(directions)
        change_gradient({'direction': keys[(keys.index(direction) + 1) % len(keys)]})

    gradient_toggle.connect('toggled', lambda button: change_gradient({'enabled': button.get_active()}))
    gradient_stop.connect('toggled', lambda button: refresh_editor())
    gradient_swap.connect('clicked', swap_gradient)
    gradient_direction.connect('clicked', cycle_direction)

    def apply_edit(candidate):
        candidate['name'] = _EditStatus('自定义装扮（未保存）')
        try:
            changed_parts = candidate['selected'] != current['selected']
            show(candidate, record_undo=True, reconcile_layers=changed_parts)
        except (OSError, ValueError, KeyError) as exc:
            refresh_editor()
            status.set_text(tr('无法预览：{exc}', exc=exc))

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
            status.set_text(tr('无法保存衣袖配色偏好：{exc}', exc=exc))
            return
        link_sleeves = enabled
        if enabled and current is not None:
            candidate = deepcopy(current)
            sync_sleeve_color(candidate['colors'], True)
            try:
                show(candidate, record_undo=True)
            except (OSError, ValueError, KeyError) as exc:
                status.set_text(tr('无法预览：{exc}', exc=exc))

    sleeve_link.connect('toggled', toggle_sleeve_link)

    def selected_slot():
        index = combo.get_active() - 1
        return index if 0 <= index < len(presets) else None

    def matching_slot(key):
        return next((i for i, preset in enumerate(presets)
                     if appearance_key(preset, catalog['palettes'], items=items) == key), None)

    def sync_preset_selection(key):
        nonlocal syncing
        if manage_presets.get_active():
            return  # Editing must not change the chosen save destination.
        index = matching_slot(key)
        if selected_slot() != index:
            syncing = True
            try:
                combo.set_active(index + 1 if index is not None else 0)
            finally:
                syncing = False

    def refresh_preset_combo(active_index=None):
        nonlocal syncing
        syncing = True
        combo.remove_all()
        combo.append_text(tr('选择目标槽位…') if manage_presets.get_active() else tr('选择预设…'))
        for preset in presets:
            combo.append_text(preset['name'])
        combo.set_active(active_index + 1 if active_index is not None else 0)
        syncing = False

    def persist_slot(index, value):
        updated = update_preset_slot(preset_file, default_presets, preset_catalog,
                                     index, presets[index], value)
        presets[:] = updated
        catalog['presets'] = presets
        refresh_preset_combo(index)

    def toggle_preset_management(button):
        active = button.get_active()
        button.set_label(tr('完成') if active else tr('管理预设'))
        if active:
            refresh_preset_combo(selected_slot())
            # no_show_all protects this row during window startup, including
            # recursive show_all() calls on the row itself. Show it explicitly.
            preset_actions.show()
        else:
            preset_actions.hide()
            # A save target is not a try-on. Reflect only a matching outfit on exit.
            match = None
            if current is not None:
                key = appearance_key(current, catalog['palettes'], items=items)
                match = matching_slot(key)
            refresh_preset_combo(match)
        slot_changed(combo)
        status.set_text(tr('选择槽位保存或改名；恢复默认会重置该槽位。') if active
                        else display_name(current) if current is not None else '')

    def slot_changed(_widget):
        index = selected_slot()
        buttons = (save_slot_button, rename_slot_button, reset_slot_button)
        if index is None:
            labels = [button.get_label() for button in buttons]
        else:
            name = presets[index]['name']
            labels = (tr('保存当前搭配到{name}', name=name), tr('改名{name}', name=name),
                      tr('恢复{name}默认搭配', name=default_presets[index]['name']))
        for button, label in zip(buttons, labels):
            button.set_sensitive(index is not None)
            button.get_accessible().set_name(label)
            button.set_tooltip_text(label if index is not None else None)

    def save_current_to_slot(_button):
        index = selected_slot()
        if index is None or current is None or preview_pending or not preview_valid:
            status.set_text(tr('先选择一个预设槽位，并等待当前预览完成。'))
            return
        value = deepcopy(current)
        value['name'] = presets[index]['name']
        # Android slot save replaces the previous outfit hint; rename keeps it.
        value['hint'] = '我的搭配 · 随时再穿'
        try:
            persist_slot(index, value)
            status.set_text(tr('已保存到「{name}」。', name=value["name"]))
        except (OSError, ValueError, TypeError) as exc:
            status.set_text(tr('无法保存预设：{exc}', exc=exc))

    def rename_slot(_button):
        index = selected_slot()
        if index is None:
            return
        dialog = Gtk.Dialog(title=tr('给搭配改名'), transient_for=window, modal=True)
        dialog.add_button(tr('取消'), Gtk.ResponseType.CANCEL)
        dialog.add_button(tr('保存名字'), Gtk.ResponseType.ACCEPT)
        entry = Gtk.Entry()
        entry.set_max_length(16)
        entry.set_activates_default(True)
        dialog.set_default_response(Gtk.ResponseType.ACCEPT)

        def validate_name(widget):
            value = widget.get_text()
            name = _preset_name(value)
            if name != value.strip():
                widget.set_text(name)
            dialog.set_response_sensitive(Gtk.ResponseType.ACCEPT, bool(name))

        entry.connect('changed', validate_name)
        entry.set_text(presets[index]['name'])
        validate_name(entry)
        dialog.get_content_area().pack_start(entry, True, True, 12)
        dialog.show_all()
        entry.grab_focus()
        response = dialog.run()
        name = _preset_name(entry.get_text())
        dialog.destroy()
        if response != Gtk.ResponseType.ACCEPT or not name:
            return
        value = deepcopy(presets[index])
        value['name'] = name
        try:
            persist_slot(index, value)
            status.set_text(tr('预设名称已保存。'))
        except (OSError, ValueError, TypeError) as exc:
            status.set_text(tr('无法保存预设名称：{exc}', exc=exc))

    def reset_slot(_button):
        index = selected_slot()
        if index is None:
            return
        try:
            persist_slot(index, default_presets[index])
            status.set_text(tr('已恢复「{name}」默认搭配。', name=default_presets[index]["name"]))
        except (OSError, ValueError, TypeError) as exc:
            status.set_text(tr('无法恢复预设：{exc}', exc=exc))

    def choose_preset(widget):
        if syncing or manage_presets.get_active():
            return
        index = widget.get_active() - 1
        if index >= 0:
            try:
                show(presets[index], record_undo=True)
            except (OSError, ValueError, KeyError) as exc:
                widget.set_active(0)
                status.set_text(tr('无法预览：{exc}', exc=exc))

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

    def export_file(_):
        dialog = Gtk.FileChooserDialog(title=tr('导出装扮 JSON'), transient_for=window,
                                       action=Gtk.FileChooserAction.SAVE)
        dialog.set_do_overwrite_confirmation(True)
        dialog.set_current_name('youzipet-outfit.json')
        dialog.add_buttons(tr('取消'), Gtk.ResponseType.CANCEL, tr('保存'), Gtk.ResponseType.ACCEPT)
        try:
            if dialog.run() == Gtk.ResponseType.ACCEPT:
                export_appearance(Path(dialog.get_filename()), current)
                status.set_text(tr('搭配 JSON 已导出。'))
        except (OSError, ValueError) as exc:
            status.set_text(tr('无法导出：{exc}', exc=exc))
        finally:
            dialog.destroy()

    def export_png(_):
        nonlocal png_future
        if current is None or not preview_valid:
            status.set_text(tr('请等待当前搭配预览完成后再导出。'))
            return
        dialog = Gtk.FileChooserDialog(title=tr('导出透明 PNG'), transient_for=window,
                                       action=Gtk.FileChooserAction.SAVE)
        dialog.set_do_overwrite_confirmation(True)
        dialog.set_current_name('棉糖搭配.png')
        png_filter = Gtk.FileFilter()
        png_filter.set_name(tr('PNG 图片'))
        png_filter.add_mime_type('image/png')
        png_filter.add_pattern('*.png')
        dialog.add_filter(png_filter)
        dialog.add_buttons(tr('取消'), Gtk.ResponseType.CANCEL, tr('保存'), Gtk.ResponseType.ACCEPT)
        try:
            if dialog.run() == Gtk.ResponseType.ACCEPT:
                target = Path(dialog.get_filename())
                if target.suffix.lower() != '.png':
                    target = target.with_suffix('.png')
                snapshot = deepcopy(current)
                elapsed = time.monotonic() - preview_started
                png_button.set_sensitive(False)
                status.set_text(tr('正在生成透明 PNG…'))
                png_future = png_executor.submit(
                    export_transparent_png, target, root, catalog, snapshot, elapsed)

                def finish_export():
                    if not png_future.done():
                        return not closed
                    try:
                        png_future.result()
                        status.set_text(tr('透明 PNG 已导出。'))
                    except Exception as exc:
                        status.set_text(tr('无法导出透明 PNG：{exc}', exc=exc))
                    finally:
                        png_button.set_sensitive(preview_valid and not closed)
                    return False

                GLib.timeout_add(40, finish_export)
        except (OSError, ValueError, KeyError) as exc:
            status.set_text(tr('无法导出透明 PNG：{exc}', exc=exc))
        finally:
            dialog.destroy()

    def choose_file(_):
        dialog = Gtk.FileChooserDialog(title=tr('导入原版装扮'), transient_for=window,
                                       action=Gtk.FileChooserAction.OPEN)
        dialog.add_buttons(tr('取消'), Gtk.ResponseType.CANCEL, tr('打开'), Gtk.ResponseType.ACCEPT)
        try:
            if dialog.run() == Gtk.ResponseType.ACCEPT:
                show(load_appearance(Path(dialog.get_filename()), catalog=catalog), record_undo=True)
        except (OSError, ValueError, KeyError) as exc:
            status.set_text(tr('无法导入：{exc}', exc=exc))
        finally:
            dialog.destroy()

    def persist(*, explicit=False):
        nonlocal stored_key, saved_changed, saved_bytes
        if not preview_valid:
            return False
        try:
            key = appearance_key(current, catalog['palettes'], items=items)
            promote = explicit and not saved_changed and (trial_path or not saved.exists())
            if key != stored_key or promote:
                saved_bytes = save_appearance(saved, current)
                stored_key = key
                saved_changed = True
            status.set_text(tr('已保存。关闭换装窗口后应用。'))
            return True
        except (OSError, ValueError) as exc:
            status.set_text(tr('无法保存：{exc}', exc=exc))
            return False

    def save_before_close(_window, _event):
        nonlocal close_after_preview
        if preview_pending:
            close_after_preview = True
            commit.set_sensitive(False)
            status.set_text(tr('正在完成预览并保存…'))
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

    def display_frame(frame, *, transient=False):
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
            if transient:
                preview.set_from_pixbuf(pixbuf)
                return
            preview_pixbufs[key] = pixbuf
            while len(preview_pixbufs) > max(1, PREVIEW_PIXBUF_LIMIT // pixbuf.get_byte_length()):
                preview_pixbufs.popitem(last=False)
        preview_pixbufs.move_to_end(key)
        preview.set_from_pixbuf(preview_pixbufs[key])

    def resize_static_preview(widget, allocation):
        # Reduced motion stops the periodic redraw, not layout updates.
        if (not closed and preview_displayed is not None
                and not motion_settings.props.gtk_enable_animations):
            display_frame(preview_displayed)

    preview.connect('size-allocate', resize_static_preview)

    def animate_preview():
        if closed:
            return False
        if not window.get_visible() or preview_rig is None or preview in transitions:
            return True
        frame = cached_preview_rig_frame(
            preview_rig, time.monotonic() - preview_started)
        display_frame(frame)
        return True

    def replace_outfit(make_candidate, *args):
        if current is None:
            return
        try:
            candidate = make_candidate(catalog, current, *args)
            # Packs with only optional sprites can lose their last layer on
            # clear or randomize. Keep the current outfit and undo history.
            if not catalog['skinIds'] and not outfit_layers(catalog, candidate):
                return
            show(candidate, record_undo=True, reconcile_layers=True)
        except (OSError, ValueError, KeyError) as exc:
            status.set_text(tr('无法预览：{exc}', exc=exc))

    def randomize(_):
        replace_outfit(randomize_appearance, random)

    def clear_current(_button):
        replace_outfit(clear_appearance)

    def change_category(_):
        position_toggle.set_active(False)
        refresh_editor()
        start = min(part.get_opacity(), 0.65)
        transition(part, 130, lambda t: part.set_opacity(start + (1 - start) * t))

    def reload_parts():
        nonlocal catalog, items, sprites, editor_parts, accessory_rows
        # Replace whole indices: preview workers may still hold the previous lists.
        updated = load_catalog(root)
        load_custom_parts(updated, saved.parent)
        new_items = {it['id']: it for it in updated['items']}
        added = new_items.keys() - items.keys()
        removed = items.keys() - new_items.keys()
        if not added and not removed:
            return
        updated['palettes'] = catalog['palettes']
        updated['presets'] = presets
        catalog, items = updated, new_items
        for key in ('items', 'sprites', 'groups'):
            preset_catalog[key] = catalog[key]
        sprites = {s['id']: s for s in catalog['sprites']}
        editor_parts = accessory_rows = None
        for key in removed:
            thumbnails.pop(key, None)
        new_part = next((it for it in reversed(catalog['items']) if it['id'] in added), None)
        active = new_part['category'] if new_part else category.get_active_id()
        with category.handler_block(category_changed):
            fill_categories(active)
        candidate = deepcopy(current)
        for key, value in candidate['selected'].items():
            if isinstance(value, list):
                candidate['selected'][key] = [v for v in value if v not in removed]
            elif isinstance(value, str) and value in removed:
                candidate['selected'][key] = ''
        if removed:
            undo_history.clear()
        if candidate != current:
            show(candidate, reconcile_layers=True)
        elif new_part:
            change_category(category)
        else:
            refresh_editor()

    def open_tool(entry, kind):
        if current is None or closed:
            return
        dialog = Gtk.Window(title=entry.get_label(), transient_for=window, modal=True,
                            destroy_with_parent=True)
        dialog.set_name('studio-' + kind)
        dialog.get_style_context().add_class('island-studio')
        dialog.set_default_size(720, 560)
        view = Gtk.ScrolledWindow()
        dialog.add(view)
        try:
            if kind == 'audio':
                from audio_studio import build_panel
            elif kind == 'meme':
                from meme_studio import build_panel
            else:
                from parts_studio import build_panel
            panel = build_panel(Gtk, root, deepcopy(catalog), deepcopy(current), saved.parent, tr)
            view.add(panel)
        except (ImportError, OSError, ValueError, KeyError, RuntimeError) as exc:
            dialog.destroy()
            status.set_text(tr('无法打开创作工具：{exc}', exc=exc))
            return

        def finish(_):
            if kind == 'parts' and not closed:
                try:
                    reload_parts()
                except (OSError, ValueError, KeyError) as exc:
                    status.set_text(tr('无法刷新自定义部件：{exc}', exc=exc))

        dialog.connect('destroy', finish)
        dialog.connect('key-press-event', lambda w, e: (w.close() or True)
                       if e.keyval == Gdk.KEY_Escape else False)
        dialog.show_all()
        dialog.present()

    tools = Gtk.Menu()
    tools.get_style_context().add_class('island-popup')
    for kind, title in [('audio', tr('音乐与音效工作台')), ('meme', tr('Meme / 表情编辑')),
                        ('parts', tr('自定义部件'))]:
        entry = Gtk.MenuItem(label=title)
        entry.set_name('wardrobe-tool-' + kind)
        entry.connect('activate', open_tool, kind)
        tools.append(entry)
    tools.show_all()
    create.set_popup(tools)
    category_changed = category.connect('changed', change_category)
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
                or appearance_key(current, catalog['palettes'], items=items) != stored_key):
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
        stop_move()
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
            _cancel_preview_rig(preview_rig)
        preview_executor.shutdown(wait=False, cancel_futures=True)
        png_executor.shutdown(wait=False, cancel_futures=True)
        thumbnail_executor.shutdown(wait=False, cancel_futures=True)
        Gtk.main_quit()

    def map_preview(_window):
        # A hidden edit may have replaced the rig without painting its first
        # frame. Reduced motion has no periodic redraw to repair stale pixels.
        if preview_rig is not None:
            display_frame(preview_rig['frames'][0])
        sync_preview_motion()

    window.connect('map', map_preview)
    window.connect('unmap', sync_preview_motion)
    window.connect('destroy', close_window)
    def read_initial():
        try:
            return load_appearance(saved, catalog=catalog)
        except (OSError, ValueError, KeyError) as exc:
            if not isinstance(exc, FileNotFoundError):
                status.set_text(tr('无法读取已存装扮，正在显示默认预设：{exc}', exc=exc))
            return initial_wardrobe_look(default_presets, presets)

    trial_path = os.environ.get('YOUZIPET_TRIAL_APPEARANCE')
    initial_appearance = load_appearance(Path(trial_path), catalog=catalog) if trial_path else read_initial()
    stored_key = appearance_key(initial_appearance, catalog['palettes'], items=items)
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
            nonlocal show_pipe, pipe_source, initial_appearance, stored_key, dark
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
            latest = initial_appearance if trial_path else read_initial()
            latest_key = appearance_key(latest, catalog['palettes'], items=items)
            if latest_key != stored_key:
                initial_appearance = latest
                stored_key = latest_key
                if current is not None:
                    show(latest)
            else:
                refresh_editor()

            return False

        if show_pipe is None:
            window.show_all()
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
