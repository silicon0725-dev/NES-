"""Local template-based PNG parts. Geometry and rig data always come from the catalog."""
import json
from pathlib import Path
import re
import uuid

from PIL import Image, ImageChops, ImageFilter
from preview_youzipet import _palette_lock, _replace_save, sprite_path

CANVAS = (1525, 2048)
REGISTRY = 'custom-parts.json'
MAX_FILE = 8 * 1024 * 1024


def records(directory):
    try:
        data = json.loads((directory / REGISTRY).read_text(encoding='utf-8'))
    except FileNotFoundError:
        return []
    except RecursionError as exc:
        raise ValueError('JSON') from exc
    if not isinstance(data, list) or len(data) > 20:
        raise ValueError('JSON')
    for r in data:
        if (not isinstance(r, dict) or not isinstance(r.get('id'), str)
                or not re.fullmatch('user_[a-f0-9]{32}', r['id'])
                or not isinstance(r.get('templateId'), str) or r.get('mode') not in ('free', 'pattern')
                or not isinstance(r.get('name'), str) or not r['name'].strip()
                or len(r['name'].encode('utf-16-le')) > 32
                or type(r.get('count')) is not int or not 1 <= r['count'] <= 8):
            raise ValueError('JSON')
    return data


def part_path(directory, key, index):
    folder = directory.absolute() / 'custom-parts'
    path = folder / f'{key}_{index}.png'
    if folder.is_symlink() or path.is_symlink():
        raise ValueError('PNG')
    return path


def read_png(path, size):
    if not path.is_file() or path.stat().st_size > MAX_FILE:
        raise ValueError('PNG ≤ 8 MB')
    try:
        with Image.open(path, formats=['PNG']) as image:
            if image.size != size or getattr(image, 'is_animated', False):
                raise ValueError('PNG %d×%d' % size)
            return image.convert('RGBA')
    except (Image.DecompressionBombError, SyntaxError) as exc:
        raise ValueError('PNG') from exc


def geometry(sprite, mode):
    if mode == 'free':
        return 0, 0, *CANVAS
    return sprite['x'] - 4, sprite['y'] - 4, sprite['w'] + 8, sprite['h'] + 8


def load_custom_parts(catalog, config_dir):
    try:
        rows = records(config_dir)
    except (OSError, ValueError):
        return []
    if not rows:
        return []
    items = {it['id']: it for it in catalog['items']}
    sprites = {s['id']: s for s in catalog['sprites']}
    groups = {g['key']: g for g in catalog['groups']}
    loaded = []
    for r in rows:
        key = r['id']
        ref = items.get(r['templateId'])
        if (key in items or not ref or ref.get('skin') or ref.get('custom')
                or ref['category'] not in groups or len(ref['sprites']) != r['count']):
            continue
        layers = []
        try:
            for i, original in enumerate(ref['sprites']):
                base = sprites[original]
                x, y, w, h = geometry(base, r['mode'])
                path = part_path(config_dir, key, i)
                read_png(path, (w, h))
                if path.stem in sprites:
                    raise ValueError('id')
                layers.append(dict(base, id=path.stem, itemId=key, src=path, x=x, y=y, w=w, h=h))
        except (KeyError, OSError, ValueError):
            continue
        item = dict(ref, id=key, label=r['name'], custom=True, sourceTemplate=ref['id'],
                    normalEyes=ref['id'] == 'l51' or bool(ref.get('normalEyes')),
                    sprites=[s['id'] for s in layers])
        item.pop('sourcePSD', None)
        items[key] = item
        catalog['items'].append(item)
        catalog['sprites'].extend(layers)
        groups[item['category']]['ids'].append(key)
        loaded.append(key)
    return loaded


def prepare(source, sprite, root, mode, tr):
    image = read_png(source, CANVAS)
    alpha = image.getchannel('A')
    transparent = alpha.histogram()[0]
    pixels = CANVAS[0] * CANVAS[1]
    if mode == 'free':
        if pixels - transparent < 16 or transparent < pixels * .05:
            raise ValueError(tr('至少绘制 16 像素，并保留 5% 透明背景'))
        return image
    x, y, w, h = geometry(sprite, mode)
    with Image.open(sprite_path(root, sprite)) as base:
        mask = Image.new('L', (w, h))
        mask.paste(base.convert('RGBA').getchannel('A'), (4, 4))
    allowed = mask.point(lambda v: 255 if v else 0).filter(ImageFilter.MaxFilter(9))
    canvas = Image.new('L', CANVAS)
    canvas.paste(allowed, (x, y))
    if transparent < pixels * .5 or ImageChops.subtract(alpha, canvas).getbbox():
        raise ValueError(tr('请保留 50% 透明背景，描边不得超出模板 4 像素'))
    box = (x, y, x + w, y + h)
    covered = ImageChops.darker(alpha.crop(box), mask)
    if sum(covered.histogram()[128:]) < sum(mask.histogram()[128:]) * .65:
        raise ValueError(tr('请覆盖至少 65% 的模板主体'))
    return image.crop(box)


def register(root, directory, ref, sprites, paths, name, mode, tr=str):
    name = name.strip()
    if not name or len(name.encode('utf-16-le')) > 32:
        raise ValueError(tr('名称长度须为 1–16 个字符'))
    if (mode not in ('free', 'pattern') or ref.get('custom') or ref.get('skin')
            or not 1 <= len(paths) <= 8 or len(paths) != len(ref['sprites']) or not all(paths)):
        raise ValueError(tr('请为每个分片选择 PNG'))
    key = 'user_' + uuid.uuid4().hex
    written = []
    try:
        for i, source in enumerate(paths):
            image = prepare(source, sprites[ref['sprites'][i]], root, mode, tr)
            path = part_path(directory, key, i)
            path.parent.mkdir(parents=True, exist_ok=True, mode=0o700)
            with path.open('xb') as stream:
                written.append(path)
                image.save(stream, format='PNG')
            if path.stat().st_size > MAX_FILE:
                raise ValueError('PNG ≤ 8 MB')
        with _palette_lock(directory):
            rows = records(directory)
            if len(rows) >= 20:
                raise ValueError(tr('最多保存 20 个自定义部件'))
            rows.append(dict(id=key, name=name, mode=mode, templateId=ref['id'], count=len(paths)))
            _replace_save(directory / REGISTRY, json.dumps(rows, ensure_ascii=False).encode())
    except Exception:
        for path in written:
            path.unlink(missing_ok=True)
        raise
    return key


def remove(directory, key):
    with _palette_lock(directory):
        rows = records(directory)
        target = next((r for r in rows if r['id'] == key), None)
        if not target:
            return
        paths = [part_path(directory, key, i) for i in range(target['count'])]
        rows.remove(target)
        _replace_save(directory / REGISTRY, json.dumps(rows, ensure_ascii=False).encode())
        for path in paths:
            path.unlink(missing_ok=True)


def build_panel(Gtk, root, catalog, appearance, config_dir, tr):
    from island_combo import IslandCombo
    from gi.repository import GdkPixbuf, GLib
    from wardrobe import wardrobe_groups, wearable_ids
    items = {it['id']: it for it in catalog['items'] if not it.get('custom')}
    sprites = {s['id']: s for s in catalog['sprites']}
    panel = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=10, margin=14)

    def row(*widgets):
        box = Gtk.Box(spacing=8)
        for widget in widgets:
            box.add(widget)
        panel.pack_start(box, False, False, 0)

    category, template, mode = (IslandCombo(Gtk, hexpand=True) for _ in range(3))
    groups = {}
    for group in wardrobe_groups(catalog):
        choices = wearable_ids(group, items)
        if choices:
            groups[group['key']] = choices
            category.append(group['key'], tr(group['name']))
    mode.append('free', tr('修改版型'))
    mode.append('pattern', tr('修改花纹'))
    mode.set_active(0)
    row(category, template, mode)
    row(Gtk.Label(label=tr('每片使用 1525×2048 透明 PNG，最大 8 MB。关闭后在衣橱试穿。'), wrap=True))
    sheets = Gtk.Box(spacing=10, homogeneous=True)
    row(sheets)
    name = Gtk.Entry(placeholder_text=tr('部件名称'), hexpand=True, max_length=16)
    add = Gtk.Button(label=tr('登记部件'), sensitive=False)
    row(name, add)
    status = Gtk.Label(xalign=0, wrap=True, max_width_chars=58)
    row(status)
    listing = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=5)
    panel.add(listing)
    paths = []

    def refresh():
        for child in listing.get_children():
            child.destroy()
        for record in records(config_dir):
            box = Gtk.Box(spacing=8)
            box.add(Gtk.Label(label=record['name'], xalign=0, hexpand=True))
            button = Gtk.Button(label=tr('移除'))
            button.connect('clicked', delete, record['id'])
            box.add(button)
            listing.add(box)
        listing.show_all()

    def delete(_, key):
        try:
            remove(config_dir, key)
            refresh()
            status.set_text(tr('已移除部件'))
        except (ValueError, OSError) as exc:
            status.set_text(str(exc))

    def choose(button, index, image):
        chooser = Gtk.FileChooserDialog(title=tr('选择 PNG'), transient_for=panel.get_toplevel(),
                                        action=Gtk.FileChooserAction.OPEN, modal=True)
        chooser.add_buttons(tr('取消'), Gtk.ResponseType.CANCEL, tr('打开'), Gtk.ResponseType.OK)
        filt = Gtk.FileFilter()
        filt.add_mime_type('image/png')
        chooser.add_filter(filt)
        try:
            if chooser.run() != Gtk.ResponseType.OK or not chooser.get_filename():
                return
            path = Path(chooser.get_filename())
            read_png(path, CANVAS)
            image.set_from_pixbuf(GdkPixbuf.Pixbuf.new_from_file_at_scale(str(path), 130, 160, True))
            paths[index] = path
            status.set_text(path.name)
            add.set_sensitive(all(paths))
        except (OSError, ValueError, GLib.Error) as exc:
            status.set_text(f"{tr('导入失败')}：{exc}")
        finally:
            chooser.destroy()

    def select(*_):
        for child in sheets.get_children():
            child.destroy()
        paths.clear()
        add.set_sensitive(False)
        ref = items.get(template.get_active_id())
        if not ref:
            return
        name.set_text(ref.get('label', ref['id'])[:16])
        for i, sid in enumerate(ref['sprites']):
            paths.append(None)
            box = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=6)
            image = Gtk.Image()
            try:
                path = sprite_path(root, sprites[sid])
                image.set_from_pixbuf(GdkPixbuf.Pixbuf.new_from_file_at_scale(str(path), 130, 160, True))
            except (KeyError, GLib.Error):
                pass
            box.add(image)
            button = Gtk.Button(label=f"{tr('选择 PNG')} · {i+1}")
            button.connect('clicked', choose, i, image)
            box.add(button)
            sheets.add(box)
        sheets.show_all()

    def change(*_):
        template.remove_all()
        for key in groups.get(category.get_active_id(), ()):
            template.append(key, items[key].get('label', key))
        template.set_active(0)

    def save(*_):
        try:
            register(root, config_dir, items[template.get_active_id()], sprites, paths,
                     name.get_text(), mode.get_active_id(), tr)
            status.set_text(tr('已登记：') + name.get_text())
            select()
            refresh()
        except (ValueError, OSError, KeyError) as exc:
            status.set_text(f"{tr('导入失败')}：{exc}")

    category.connect('changed', change)
    template.connect('changed', select)
    add.connect('clicked', save)
    category.set_active(0)
    refresh()
    return panel
