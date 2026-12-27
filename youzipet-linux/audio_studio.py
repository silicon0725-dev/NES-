"""GTK3 short sound editor. No bundled tracks or network sources."""

from array import array
from dataclasses import dataclass
import json
import math
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import wave


@dataclass(frozen=True)
class Clip:
    rate: int
    channels: int
    samples: array  # native signed 16-bit, interleaved

    @property
    def seconds(self):
        return len(self.samples) / self.channels / self.rate


def load_wav(path):
    if not path.is_file():
        raise ValueError
    with wave.open(str(path), 'rb') as wav:
        channels, width, rate, frames, compression, _ = wav.getparams()
        if (compression != 'NONE' or channels not in (1, 2) or width not in (1, 2)
                or not 8000 <= rate <= 48000 or not 0 < frames <= rate * 15):
            raise ValueError
        data = wav.readframes(frames)
        if len(data) != frames * width * channels:
            raise ValueError
    if width == 1:
        samples = array('h', ((x - 128) << 8 for x in data))
    else:
        samples = array('h', data)
    return Clip(rate, channels, samples)


def save_wav(path, clip):
    # Write beside the destination so a failed encode cannot truncate a file.
    with tempfile.NamedTemporaryFile(dir=path.parent, delete=False) as tmp:
        name = Path(tmp.name)
    try:
        with wave.open(str(name), 'wb') as wav:
            wav.setparams((clip.channels, 2, clip.rate, 0, 'NONE', ''))
            wav.writeframes(clip.samples.tobytes())
        os.replace(name, path)
    finally:
        name.unlink(missing_ok=True)


def effect(index):
    # Original one-shot chirps: (duration, initial frequency, frequency slope).
    duration, start, slope = ((.12, 360, 4900), (.22, 1250, -4400), (.32, 210, 790))[index]
    rate = 24000
    samples = array('h')
    for i in range(round(rate * duration)):
        t = i / rate
        phase = math.tau * (start * t + slope * t * t / 2)
        envelope = min(1, t / .004) * (1 - t / duration) ** 2
        samples.append(round(12500 * envelope * (math.sin(phase) + .18 * math.sin(2 * phase))))
    return Clip(rate, 1, samples)


NOTES = ('C4', 'C#4', 'D4', 'D#4', 'E4', 'F4', 'F#4', 'G4', 'G#4', 'A4', 'A#4', 'B4', 'C5')
DEFAULT_STEPS = ('D4', '', 'A4', 'F4', '', 'E4', 'C5', 'G4')


def sequence(steps, bpm, loops):
    """Eight eighth notes; round cumulative positions to prevent tempo drift."""
    if len(steps) != 8 or not 60 <= bpm <= 200 or not 1 <= loops <= 4:
        raise ValueError
    rate = 24000
    samples = array('h')
    for pos, note in enumerate(steps, 1):
        count = round(pos * rate * 30 / bpm) - len(samples)
        if not note:
            samples.extend(array('h', [0]) * count)
            continue
        omega = math.tau * 440 * 2 ** ((NOTES.index(note) - 9) / 12) / rate
        for i in range(count):
            envelope = min(1, i / 120) * (1 - i / (count - 1)) ** 2
            wavelet = math.sin(omega * i) + .23 * math.sin(omega * i * 3)
            samples.append(round(14500 * envelope * wavelet))
    return Clip(rate, 1, samples * loops)


VOICES = ('natural', 'soft', 'bright', 'tiny')


def render(clip, volume, voice):
    """Apply a static transfer curve and tape-style pitch/speed shift."""
    pitch, drive = {'natural': (0, 0), 'soft': (-3, -.35),
                    'bright': (1, .85), 'tiny': (4, .25)}[voice]
    if volume == 100 and not pitch:
        return clip
    gain = volume / 100
    # Lookup avoids expensive per-sample math on longer imports.
    def shape(x):
        value = x * gain * (1 + drive * (1 - abs(x) / 32768))
        return max(-32768, min(32767, round(value)))

    if len(clip.samples) < 65536:
        samples = array('h', map(shape, clip.samples))
    else:
        # Negative indices address the signed negative half at the end.
        table = [shape(x) for x in range(32768)] + [shape(x) for x in range(-32768, 0)]
        samples = array('h', [table[x] for x in clip.samples])
    return Clip(round(clip.rate * 2 ** (pitch / 12)), clip.channels, samples)


def settings(path):
    try:
        data = json.loads(path.read_text(encoding='utf-8'))
        volume, voice = data['volume'], data['voice']
        if type(volume) is int and 0 <= volume <= 200 and voice in VOICES:
            return volume, voice
    except (OSError, ValueError, TypeError, KeyError, RecursionError):
        pass
    return 100, 'natural'


class Player:
    def __init__(self, glib, finished):
        self.glib = glib
        self.finished = finished
        self.process = self.file = self.timer = None

    def play(self, clip):
        self.stop()
        if shutil.which('gst-play-1.0'):
            command = ['gst-play-1.0', '--no-interactive', '--quiet', '--no-missing-plugin-installation']
        else:
            command = ['aplay', '-q']
        try:
            with tempfile.NamedTemporaryFile(suffix='.wav', delete=False) as tmp:
                self.file = Path(tmp.name)
            save_wav(self.file, clip)
            self.process = subprocess.Popen(command + [str(self.file)], stdin=subprocess.DEVNULL)
            self.timer = self.glib.timeout_add(100, self.poll)
        except Exception:
            self.stop()
            raise

    def poll(self):
        code = self.process.poll()
        if code is None:
            return True
        self.timer = None
        self.stop()
        self.finished(code)
        return False

    def stop(self):
        if self.timer is not None:
            self.glib.source_remove(self.timer)
            self.timer = None
        if self.process is not None:
            self.process.terminate()
            try:
                self.process.wait(timeout=.2)
            except subprocess.TimeoutExpired:
                self.process.kill()
                self.process.wait()
            self.process = None
        if self.file is not None:
            self.file.unlink(missing_ok=True)
            self.file = None


def build_panel(Gtk, root, catalog, appearance, config_dir, tr):
    from island_combo import IslandCombo
    from gi.repository import GLib, Pango

    prefs = config_dir / 'audio-studio.json'
    level, preset = settings(prefs)
    panel = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=12, margin=14)

    def row(*widgets):
        box = Gtk.Box(spacing=8)
        for widget in widgets:
            box.add(widget)
        panel.pack_start(box, False, False, 0)

    def label(text):
        return Gtk.Label(label=text, xalign=0, wrap=True, max_width_chars=50)

    source = IslandCombo(Gtk, hexpand=True)
    for title in (tr('气泡'), tr('水滴'), tr('弹跳')):
        source.append_text(title)
    source.append_text(tr('八步音序'))
    source.set_active(0)
    browse = Gtk.Button(label=tr('导入 WAV'))
    row(label(tr('声源')), source, browse)
    row(label(tr('支持 15 秒以内的单声道或双声道 PCM WAV（8/16 位，8–48 kHz）')))
    info = label('')
    info.set_ellipsize(Pango.EllipsizeMode.MIDDLE)
    row(info)
    editor = Gtk.Grid(column_spacing=6, row_spacing=6, column_homogeneous=True)
    steps = []
    for i, note in enumerate(DEFAULT_STEPS):
        step = IslandCombo(Gtk, )
        step.append_text(tr('休止'))
        for name in NOTES:
            step.append_text(name)
        step.set_active(NOTES.index(note) + 1 if note else 0)
        editor.attach(Gtk.Label(label=str(i + 1)), i % 4, i // 4 * 2, 1, 1)
        editor.attach(step, i % 4, i // 4 * 2 + 1, 1, 1)
        steps.append(step)
    bpm = Gtk.SpinButton.new_with_range(60, 200, 1)
    bpm.set_value(120)
    loops = Gtk.SpinButton.new_with_range(1, 4, 1)
    editor.attach(label(tr('速度') + ' (BPM)'), 0, 4, 1, 1)
    editor.attach(bpm, 1, 4, 1, 1)
    editor.attach(label(tr('循环次数')), 2, 4, 1, 1)
    editor.attach(loops, 3, 4, 1, 1)
    editor.attach(label(tr('每步半拍，音色会影响实际速度。')), 0, 5, 4, 1)
    panel.pack_start(editor, False, False, 0)
    editor.show_all()
    editor.set_no_show_all(True)
    volume = Gtk.Scale.new_with_range(Gtk.Orientation.HORIZONTAL, 0, 200, 1)
    volume.set_hexpand(True)
    volume.set_value(level)
    volume.connect('format-value', lambda _, n: f'{n:.0f}%')
    row(label(tr('音量')), volume)
    voice = IslandCombo(Gtk, hexpand=True)
    for key, title in zip(VOICES, (tr('原声'), tr('软糯'), tr('元气'), tr('奶声'))):
        voice.append(key, title)
    voice.set_active_id(preset)
    reset = Gtk.Button(label=tr('恢复原声'))
    row(label(tr('音色')), voice, reset)
    row(label(tr('音色会同时改变音高和速度。松手试听，自动记住设置。')))
    play = Gtk.Button(label=tr('试听一下'))
    stop = Gtk.Button(label=tr('停止'))
    export = Gtk.Button(label=tr('导出 WAV'))
    row(play, stop, export)
    status = label('')
    row(status)
    imported = original = None

    def finished(code):
        status.set_text(tr('播放失败，请检查音频设备') if code else tr('试听结束'))

    player = Player(GLib, finished)
    pending = None

    def destroy(*_):
        if pending is not None:
            GLib.source_remove(pending)
            remember()
        player.stop()

    panel.connect('destroy', destroy)

    def select(*_):
        nonlocal original
        player.stop()
        status.set_text('')
        index = source.get_active()
        if index < 0:
            return
        editor.set_visible(index == 3)
        if index == 3:
            original = None  # synthesize only on demand, not while spinning BPM
            duration = 240 * loops.get_value_as_int() / bpm.get_value_as_int()
            info.set_text(f'{duration:.2f} s  ·  24000 Hz')
            return
        original = imported[1] if index == 4 else effect(index)
        title = imported[0].name if index == 4 else tr('原创短音效')
        info.set_text(f'{title}  ·  {original.seconds:.2f} s  ·  {original.rate} Hz')

    def current():
        nonlocal original
        if original is None:
            notes = [step.get_active_text() if step.get_active() else '' for step in steps]
            original = sequence(notes, bpm.get_value_as_int(), loops.get_value_as_int())
        return render(original, round(volume.get_value()), voice.get_active_id())

    def preview(*_):
        try:
            player.play(current())
            status.set_text(tr('正在试听'))
        except OSError:
            status.set_text(tr('试听失败，请检查 gst-play-1.0 或 aplay'))

    def remember(*_):
        try:
            config_dir.mkdir(parents=True, exist_ok=True)
            prefs.write_text(json.dumps(dict(volume=round(volume.get_value()),
                                             voice=voice.get_active_id())), encoding='utf-8')
        except OSError:
            status.set_text(tr('无法保存声音设置'))

    def flush():
        nonlocal pending
        pending = None
        remember()
        return False

    def schedule(*_):
        nonlocal pending
        if pending is not None:
            GLib.source_remove(pending)
        pending = GLib.timeout_add(250, flush)

    def restore(*_):
        volume.set_value(100)
        if voice.get_active_id() == 'natural':
            preview()
        else:
            voice.set_active_id('natural')

    def choose(_, saving):
        nonlocal imported
        parent = panel.get_toplevel()
        dialog = Gtk.FileChooserDialog(title=tr('导出 WAV') if saving else tr('导入 WAV'),
            transient_for=parent if isinstance(parent, Gtk.Window) else None,
            action=Gtk.FileChooserAction.SAVE if saving else Gtk.FileChooserAction.OPEN)
        dialog.add_buttons(tr('取消'), Gtk.ResponseType.CANCEL,
                           tr('保存') if saving else tr('打开'), Gtk.ResponseType.OK)
        if saving:
            dialog.set_current_name('youzipet.wav')
            dialog.set_do_overwrite_confirmation(True)
        else:
            filt = Gtk.FileFilter()
            filt.set_name('WAV')
            filt.add_mime_type('audio/x-wav')
            filt.add_pattern('*.wav')
            filt.add_pattern('*.WAV')
            dialog.add_filter(filt)
        try:
            if dialog.run() != Gtk.ResponseType.OK or not dialog.get_filename():
                return
            path = Path(dialog.get_filename())
        finally:
            dialog.destroy()
        try:
            if saving:
                if path.suffix.lower() != '.wav':
                    status.set_text(tr('请使用 .wav 扩展名'))
                    return
                if imported and path.resolve() == imported[0].resolve():
                    status.set_text(tr('请选择其他文件名，保留导入的原声'))
                    return
                save_wav(path, current())
                status.set_text(tr('已导出 WAV'))
            else:
                clip = load_wav(path)
                if imported is None:
                    source.append_text(tr('本地 WAV'))
                imported = path, clip
                if source.get_active() == 4:
                    select()
                else:
                    source.set_active(4)
        except (OSError, ValueError, EOFError, wave.Error):
            status.set_text(tr('导出失败') if saving else tr('无法读取 WAV，请检查格式和时长'))

    for step in steps:
        step.connect('changed', select)
    for spin in (bpm, loops):
        spin.connect('value-changed', select)
    source.connect('changed', select)
    browse.connect('clicked', choose, False)
    export.connect('clicked', choose, True)
    play.connect('clicked', preview)
    stop.connect('clicked', lambda *_: (player.stop(), status.set_text('')))
    reset.connect('clicked', restore)
    voice.connect('changed', remember)
    voice.connect('changed', preview)
    volume.connect('value-changed', schedule)
    volume.connect('button-release-event', preview)
    select()
    return panel
