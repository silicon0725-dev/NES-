"""Local emote editor. Render from wardrobe parts, never from premade stickers."""
from concurrent.futures import ThreadPoolExecutor
from functools import lru_cache
import math
from pathlib import Path
import subprocess
import threading
import time

from PIL import Image, ImageDraw, ImageFont, ImageOps


# The stock expression pairs are temporary overrides, not a wardrobe change.
FACES = {
    '当前装扮': (), '开心': ('l55', 'l56'), '委屈': ('l51', 'l57', 'p66_070'),
    '生气': ('l51', 'l57', 'p66_104'), '惊讶': ('l53', 'p57_060'), '闭眼': ('l54', 'l58'),
}
MOTIONS = ('轻摇节拍', '静静站好', '元气蹦跳', '左右扭扭', '探头')
BACKGROUNDS = ('透明底', '纯色', '绿幕')


def expression(catalog, appearance, face):
    from wardrobe import STACK_CATEGORIES, selected_ids, stack_limit

    items = {item['id']: item for item in catalog['items']}
    selected = dict(appearance.get('selected', {}))
    for key in FACES[face]:
        if key not in items:  # Older asset packs may omit face accessories.
            continue
        category = items[key]['category']
        current = selected.get(category, '')
        if category in STACK_CATEGORIES:
            others = [v for v in selected_ids(category, current) if v != key]
            selected[category] = others[:stack_limit(category) - 1] + [key]
        elif key != 'l51' or not (current in ('l51', 'p52_066')
                                 or items.get(current, {}).get('normalEyes')):
            selected[category] = key
    if face == '惊讶':
        selected['eyeHighlight'] = []
    return dict(appearance, selected=selected)


@lru_cache(maxsize=1)
def _font_path():
    try:
        return subprocess.check_output(['fc-match', '-f', '%{file}', 'sans:bold:lang=zh'],
                                       text=True, timeout=1).strip()
    except (OSError, subprocess.SubprocessError):
        return ''


@lru_cache(maxsize=8)
def _caption(text, size):
    overlay = Image.new('RGBA', (size, size))
    if not text:
        return overlay
    draw = ImageDraw.Draw(overlay)
    width = max(1, size // 175)
    font_size = size // 10
    for _ in range(3):
        try:
            font = ImageFont.truetype(_font_path() or 'DejaVuSans.ttf', font_size)
        except OSError:
            font = ImageFont.load_default()
        left, top, right, bottom = draw.textbbox((0, 0), text, font=font, stroke_width=width)
        if right - left <= size * .94:
            break
        font_size = max(1, int(font_size * size * .93 / (right - left)))
    draw.text(((size - right - left) / 2, size * .97 - bottom), text, font=font,
              fill='#372f43', stroke_width=width, stroke_fill='white')
    return overlay


def frame(actor, motion, phase, text='', background=None, size=320):
    """One normalized cycle; preview, still and animation share the same composition."""
    canvas = Image.new('RGBA', (size, size), background or (0, 0, 0, 0))
    wave = math.sin(math.tau * phase)
    turn = dx = dy = 0
    height = .79 if text else .89
    if motion == '轻摇节拍':
        turn, dx = wave * 7, wave * .045
    elif motion == '元气蹦跳':
        height -= .1
        dy = -.14 * wave ** 2
    elif motion == '左右扭扭':
        turn, dx = wave * -12, wave * .08
    elif motion == '探头':
        height, turn, dy = 1.28, 8 * wave, .55 + wave * .1
    width = 1.2 if motion == '探头' else .80
    sprite = ImageOps.contain(actor, (round(width * size), round(height * size)),
                              Image.Resampling.LANCZOS)
    if turn:
        sprite = sprite.rotate(turn, resample=Image.Resampling.BICUBIC, expand=True)
    x = round((.5 + dx) * size - sprite.width / 2)
    y = round(((.84 if text else .96) + dy - height / 2) * size - sprite.height / 2)
    canvas.alpha_composite(sprite, (x, y))
    canvas.alpha_composite(_caption(text, size))
    return canvas


def export(path, actor, motion, phase, text, background, speed):
    if path.suffix.lower() == '.png':
        frame(actor, motion, phase, text, background, 768).save(path, format='PNG')
        return
    if path.suffix.lower() != '.gif':
        raise ValueError(path.suffix)
    frames = []
    for index in range(30):
        image = frame(actor, motion, index / 30, text, background)
        palette = image.convert('RGB').quantize(colors=255)
        # Reserve index 255 for transparent pixels, including between frames.
        palette.putpalette((palette.getpalette() + [0] * 768)[:768])
        palette.paste(255, mask=image.getchannel('A').point(lambda a: 255 if a < 128 else 0))
        frames.append(palette)
    frames[0].save(path, format='GIF', save_all=True, append_images=frames[1:],
                   duration=round(10 / speed) * 10, loop=0, disposal=2, optimize=False,
                   transparency=255, background=255)


def build_panel(Gtk, root, catalog, appearance, config_dir, tr):
    from island_combo import IslandCombo
    from gi.repository import Gdk, GdkPixbuf, GLib
    import wardrobe

    panel = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=10)
    row = Gtk.Box(spacing=16)
    panel.pack_start(row, True, True, 0)
    preview = Gtk.Image()
    preview.set_size_request(320, 320)
    row.pack_start(preview, True, True, 0)
    grid = Gtk.Grid(column_spacing=8, row_spacing=8, valign=Gtk.Align.CENTER)
    row.pack_start(grid, True, True, 0)
    status = Gtk.Label(xalign=0, wrap=True, max_width_chars=55, selectable=True)
    panel.pack_start(status, False, False, 0)

    def field(index, label, widget):
        grid.attach(Gtk.Label(label=tr(label), xalign=0), 0, index, 1, 1)
        grid.attach(widget, 1, index, 2, 1)
        return widget

    def choices(index, label, values):
        combo = IslandCombo(Gtk, )
        for value in values:
            combo.append(value, tr(value))
        combo.set_active(0)
        return field(index, label, combo)

    motion = choices(0, '动作模板', MOTIONS)
    face = choices(1, '表情', FACES)
    caption = field(2, '配字', Gtk.Entry(max_length=32, placeholder_text=tr('输入文字（可选）')))
    background = choices(3, '背景', BACKGROUNDS)
    color = Gtk.ColorButton()
    pink = Gdk.RGBA()
    pink.parse('#f5dfe3')
    color.set_rgba(pink)
    grid.attach(color, 1, 4, 2, 1)
    speed = field(5, '动作速度', Gtk.SpinButton.new_with_range(.5, 2.5, .1))
    speed.set_value(1.5)
    play = Gtk.Button(label=tr('暂停动作'))
    grid.attach(play, 0, 6, 3, 1)
    png, gif = Gtk.Button(label=tr('导出 PNG')), Gtk.Button(label=tr('导出 GIF'))
    grid.attach(png, 0, 7, 2, 1)
    grid.attach(gif, 2, 7, 1, 1)

    actor = pending = None
    renderer = ThreadPoolExecutor(max_workers=1, thread_name_prefix='meme-preview')
    checker = Image.new('RGBA', (320, 320), 'white')
    for y in range(0, 320, 16):
        for x in range(y % 32, 320, 32):
            checker.paste('#e2e5e3', (x, y, x + 16, y + 16))
    phase = timer = 0
    playing = True
    closed = False
    last = time.monotonic()

    def options():
        c = color.get_rgba()
        rgb = tuple(round(v * 255) for v in (c.red, c.green, c.blue))
        bg = {'透明底': None, '纯色': rgb, '绿幕': (0, 255, 0)}[background.get_active_id()]
        return actor, motion.get_active_id(), phase, caption.get_text().strip(), bg

    def redraw(*_):
        color.set_sensitive(background.get_active_id() == '纯色')
        if actor is not None:
            image = Image.alpha_composite(checker, frame(*options()))
            pixbuf = GdkPixbuf.Pixbuf.new_from_bytes(GLib.Bytes.new(image.tobytes()),
                GdkPixbuf.Colorspace.RGB, True, 8, image.width, image.height, image.width * 4)
            preview.set_from_pixbuf(pixbuf)

    def prepared(task):
        nonlocal actor, pending
        if closed or task is not pending:
            return
        pending = None
        try:
            image = task.result()
            actor = image.crop(image.getbbox())
            status.set_text('')
            redraw()
        except Exception as exc:
            actor = None
            preview.clear()
            status.set_text(f"{tr('预览失败')}: {exc}")
        png.set_sensitive(actor is not None)
        gif.set_sensitive(actor is not None)

    def prepare(*_):
        nonlocal actor, pending
        if pending is not None:
            pending.cancel()
        actor = None
        gif.set_sensitive(False)
        png.set_sensitive(False)
        preview.clear()
        status.set_text(tr('正在准备预览…'))
        look = expression(catalog, appearance, face.get_active_id())
        pending = renderer.submit(wardrobe.render_preview, root, catalog, look, (640, 768))
        pending.add_done_callback(lambda task: GLib.idle_add(prepared, task))

    def tick():
        nonlocal last, phase
        now = time.monotonic()
        if playing and actor is not None and motion.get_active_id() != '静静站好':
            phase = (phase + (now - last) * speed.get_value() / 3) % 1
            redraw()
        last = now
        return True

    def start(*_):
        nonlocal timer, last
        if actor is None and pending is None:
            prepare()
        last = time.monotonic()
        timer = GLib.timeout_add(80, tick)

    def stop(*_):
        nonlocal timer
        if timer:
            GLib.source_remove(timer)
            timer = 0

    def destroy(*_):
        nonlocal closed
        closed = True
        stop()
        if pending is not None:
            pending.cancel()
        renderer.shutdown(wait=False)

    def toggle(*_):
        nonlocal playing
        playing = not playing
        play.set_label(tr('暂停动作') if playing else tr('继续动作'))

    def save(button, suffix):
        dialog = Gtk.FileChooserDialog(title=button.get_label(), transient_for=panel.get_toplevel(),
                                        action=Gtk.FileChooserAction.SAVE, modal=True)
        dialog.add_buttons(tr('取消'), Gtk.ResponseType.CANCEL, tr('保存'), Gtk.ResponseType.OK)
        dialog.set_current_name('meme' + suffix)
        dialog.set_do_overwrite_confirmation(True)
        try:
            while dialog.run() == Gtk.ResponseType.OK:
                path = Path(dialog.get_filename())
                if path.suffix.lower() == suffix:
                    break
                dialog.set_current_name(path.name + suffix)
            else:
                return
        finally:
            dialog.destroy()
        args = (*options(), speed.get_value())
        grid.set_sensitive(False)
        status.set_text(tr('正在导出…'))

        def finished(error):
            if not closed:
                grid.set_sensitive(True)
                status.set_text(f"{tr('导出失败')}: {error}" if error else f"{tr('已导出')}: {path}")

        def run():
            try:
                export(path, *args)
            except Exception as exc:
                GLib.idle_add(finished, str(exc))
            else:
                GLib.idle_add(finished, None)

        threading.Thread(target=run, name='meme-export').start()

    panel.connect('map', start)
    panel.connect('unmap', stop)
    panel.connect('destroy', destroy)
    face.connect('changed', prepare)
    for widget in (motion, caption, background):
        widget.connect('changed', redraw)
    color.connect('color-set', redraw)
    play.connect('clicked', toggle)
    png.connect('clicked', save, '.png')
    gif.connect('clicked', save, '.gif')
    return panel
