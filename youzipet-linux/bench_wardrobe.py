"""Measure a rapid preset burst after the initial preview in fresh GTK processes."""
import argparse
from collections import Counter
from contextlib import nullcontext
import json
import os
from pathlib import Path
import re
import subprocess
import sys
from tempfile import TemporaryDirectory
from threading import current_thread
from time import perf_counter
from unittest.mock import patch

import launch  # Adds the workspace asset tools to sys.path.
import wardrobe
from language import current_language
from preview_youzipet import appearance_payload


def measure(root, warm_ms, *, pet=False, pet_pipe=None):
    import gi
    gi.require_version('Gtk', '3.0')
    from gi.repository import GLib, Gtk

    print(f'wardrobe_language={current_language()}', flush=True)
    jobs = Counter()
    stamps = {}
    errors = []
    submit = wardrobe.ThreadPoolExecutor.submit
    write = wardrobe.write_outfit_bundle
    prepare = wardrobe.prepare_preview_rig

    def record_preview(*args, **kwargs):
        if current_thread().name.startswith('wardrobe-preview_'):
            jobs['render_preview'] += 1
        return prepare(*args, **kwargs)

    def record_write(root, catalog, preset, bundle, **kwargs):
        if bundle.name.isdecimal():
            jobs['rebuild'] += 1
        return write(root, catalog, preset, bundle, **kwargs)

    def observe(pool, fn, *args, **kwargs):
        if fn.__name__ in ('build_preview', 'validate_preview', 'prepare_handoff'):
            jobs[fn.__name__] += 1
        return submit(pool, fn, *args, **kwargs)

    def select():
        window = next((w for w in Gtk.Window.list_toplevels()
                       if w.get_name() == 'nes-wardrobe' and w.get_mapped()), None)
        if not window:
            return True
        try:
            stamps.setdefault('mapped', perf_counter())
            widgets = [window]
            for widget in widgets:
                if isinstance(widget, Gtk.Container):
                    widgets.extend(widget.get_children())
            save = next(w for w in widgets if isinstance(w, Gtk.Button)
                        and w.get_name() == 'wardrobe-save-default')
            preview = next(w for w in widgets if w.get_name() == 'wardrobe-preview')
            if not save.get_sensitive() or not preview.get_mapped() or preview.get_pixbuf() is None:
                return True
            combo = next(w for w in widgets if isinstance(w, Gtk.ComboBoxText)
                         and w.get_name() == 'wardrobe-preset')
            commit = next(w for w in widgets if w.get_style_context().has_class('commit'))
            window.connect('destroy', lambda _: stamps.update(closed=perf_counter()))
            jobs.clear()
            stamps['start'] = perf_counter()
            for index in (2, 4, 3):
                combo.set_active(index)
            stamps['submit'] = perf_counter()
            commit.clicked()
        except Exception as exc:
            errors.append(exc)
            window.destroy()
        return False

    if not pet:
        read_fd, write_fd = os.pipe()
    with (nullcontext(pet_pipe) if pet else os.fdopen(read_fd)) as reader, \
            (nullcontext() if pet else os.fdopen(write_fd, 'w')) as writer, \
            patch.object(wardrobe, 'write_outfit_bundle', record_write), \
            patch.object(wardrobe, 'prepare_preview_rig', record_preview), \
            patch.object(wardrobe.ThreadPoolExecutor, 'submit', observe):
        def reveal():
            stamps['show'] = perf_counter()
            if writer:
                writer.write('show\n')
                writer.flush()
            GLib.timeout_add(10, select)
            return False

        stamps['init'] = perf_counter()
        if warm_ms:
            GLib.timeout_add(warm_ms, reveal)
        else:
            reveal()
        changed = wardrobe.open_wardrobe(root, launch.saved_appearance_path(), show_pipe=reader)
    end = perf_counter()
    if errors:
        raise errors[0]
    if (not changed or jobs['prepare_handoff'] != 1
            or jobs['build_preview'] + jobs['validate_preview'] != 1
            or jobs['render_preview'] > 1 or jobs['rebuild'] > 1):
        raise RuntimeError(f'unexpected result: changed={changed}, jobs={jobs}')
    if pet:
        wardrobe.request_pet_reload(launch.saved_appearance_path())
        return
    print(f"hidden={(stamps['show'] - stamps['init']) * 1000:.1f} ms, "
          f"show_to_mapped={(stamps['mapped'] - stamps['show']) * 1000:.1f} ms, "
          f"show_to_ready={(stamps['start'] - stamps['show']) * 1000:.1f} ms, "
          f"input={(stamps['submit'] - stamps['start']) * 1000:.1f} ms, "
          f"submit_to_destroy={(stamps['closed'] - stamps['submit']) * 1000:.1f} ms, "
          f"destroy_to_return={(end - stamps['closed']) * 1000:.1f} ms, jobs={dict(jobs)}")


# Mirror the centered toolbar in pet_button_position (380 x 280 client).
PET_ACTIONS = ('wardrobe', 'feed', 'dance', 'stand', 'quit')
QUIT_BUTTON = PET_ACTIONS.index('quit')


def button_center_y(index):
    if not 0 <= index < len(PET_ACTIONS):
        raise ValueError(f'Invalid pet button: {index}')
    return 140 + (2 * index - len(PET_ACTIONS) + 1) * 21


def press_button(xid, index):
    center_y = button_center_y(index)
    # XSendEvent targets only the client identified by our child's first-frame log.
    import ctypes as c
    class Button(c.Structure):
        _fields_ = [('type', c.c_int), ('serial', c.c_ulong), ('send', c.c_int),
                    ('display', c.c_void_p), ('window', c.c_ulong), ('root', c.c_ulong),
                    ('subwindow', c.c_ulong), ('time', c.c_ulong), ('x', c.c_int),
                    ('y', c.c_int), ('root_x', c.c_int), ('root_y', c.c_int),
                    ('state', c.c_uint), ('button', c.c_uint), ('same_screen', c.c_int)]

    x = c.CDLL('libX11.so.6')
    x.XOpenDisplay.restype = c.c_void_p
    x.XDefaultRootWindow.argtypes = [c.c_void_p]
    x.XDefaultRootWindow.restype = c.c_ulong
    x.XSendEvent.argtypes = [c.c_void_p, c.c_ulong, c.c_int, c.c_long, c.c_void_p]
    x.XCloseDisplay.argtypes = [c.c_void_p]
    display = x.XOpenDisplay(None)
    if not display:
        raise RuntimeError('no X11 display')
    try:
        event = (c.c_long * 24)()
        button = Button.from_buffer(event)
        button.type, button.display, button.window = 4, display, xid
        button.root = x.XDefaultRootWindow(display)
        button.x, button.y, button.button, button.same_screen = 353, center_y, 1, 1
        if not x.XSendEvent(display, xid, 0, 1 << 2, c.byref(event)):
            raise RuntimeError('cannot send pet button press')
    finally:
        x.XCloseDisplay(display)


def verify_toolbar(xid):
    """Read only the test child's toolbar, never the root window."""
    import gi
    from time import sleep
    gi.require_version('Gdk', '3.0')
    gi.require_version('GdkX11', '3.0')
    from gi.repository import Gdk, GdkX11

    display = Gdk.Display.get_default()
    if not isinstance(display, GdkX11.X11Display):
        raise RuntimeError('toolbar verification requires GDK_BACKEND=x11')
    window = GdkX11.X11Window.foreign_new_for_display(display, xid)
    if window is None or (window.get_width(), window.get_height()) != (380, 280):
        raise RuntimeError('expected the 380x280 test pet window')
    # Present may return before the X server has made the first frame readable.
    deadline = perf_counter() + 3
    while True:
        image = Gdk.pixbuf_get_from_window(window, 334, 0, 38, 280)
        centers = {}
        if image is not None:
            pixels = image.get_pixels()
            stride, channels = image.get_rowstride(), image.get_n_channels()
            for i, action in enumerate(PET_ACTIONS):
                top = button_center_y(i) - 16
                ink = []
                for y in range(top, top + 32):
                    for x in range(38):
                        offset = y * stride + x * channels
                        if min(pixels[offset:offset + 3]) > 170 and (channels == 3 or pixels[offset + 3] > 128):
                            ink.append(x)
                if len(ink) >= 8:
                    centers[action] = 334 + (min(ink) + max(ink) + 1) / 2
        if len(centers) == len(PET_ACTIONS):
            break
        if perf_counter() >= deadline:
            raise RuntimeError(f'missing toolbar glyphs: {centers}')
        sleep(0.03)
    if any(abs(x - 353) > 2 for x in centers.values()):
        raise RuntimeError(f'off-center toolbar glyphs: {centers}')
    print(f'toolbar_centers={centers}', flush=True)


def benchmark_pet(root, runs, warm_ms, *, startup_only=False, check_toolbar=False):
    import queue
    import signal
    import threading
    catalog = wardrobe.load_catalog(root)
    catalog['presets'] = wardrobe.wardrobe_defaults(catalog)
    first, last = catalog['presets'][0], catalog['presets'][2]
    binary = launch.HERE / 'target/release/youzipet-linux'
    with TemporaryDirectory(prefix='nes-pet-bench-') as tmp:
        layers = Path(tmp) / 'layers'
        layers.mkdir()
        wardrobe.write_outfit_bundle(root, catalog, first, layers, animate_ears=True, tracked_mouth=True)
        for i in range(runs):
            folder = Path(tmp) / str(i)
            folder.mkdir(mode=0o700)
            saved = folder / 'config/nes-youzipet/appearance.json'
            env = {k: v for k, v in os.environ.items() if not k.startswith('YOUZIPET_') or k == 'YOUZIPET_LANG'}
            env.update(TMPDIR=str(folder), XDG_RUNTIME_DIR=str(folder), GDK_BACKEND='x11',
                       XDG_CONFIG_HOME=str(folder / 'config'), YOUZIPET_PERF='1',
                       YOUZIPET_BENCH_CHILD='1',
                       YOUZIPET_CHECKOUT=str(root), YOUZIPET_LAUNCHER=str(Path(__file__).resolve()),
                       YOUZIPET_RELOAD_MARKER=str(wardrobe.reload_marker_path(saved)))
            if startup_only:
                env['YOUZIPET_NO_WARDROBE_PREWARM'] = '1'
            lines = queue.Queue()
            stamps = {}
            # Excludes Python asset conversion above, includes child GPU/font/rig setup.
            process_started = perf_counter()
            with subprocess.Popen([binary, layers], env=env, start_new_session=True,
                                  stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True) as pet:
                def drain(stream=pet.stdout, output=lines):
                    for line in stream:
                        output.put(line.strip())
                    output.put(None)

                threading.Thread(target=drain, daemon=True).start()
                deadline = perf_counter() + 45 + warm_ms / 1000
                try:
                    while True:
                        line = lines.get(timeout=max(0, deadline - perf_counter()))
                        if line is None:
                            raise RuntimeError('pet exited before presentation')
                        if 'perf: frame' in line and 'loading' not in stamps:
                            continue
                        print(line, flush=True)
                        if match := re.search(r'X11 window (0x[\da-f]+)\)', line):
                            xid = int(match[1], 16)
                            print(f'process_to_first_present={(perf_counter() - process_started) * 1000:.1f} ms',
                                  flush=True)
                            if check_toolbar:
                                verify_toolbar(xid)
                            if startup_only:
                                press_button(xid, QUIT_BUTTON)
                                if pet.wait(timeout=5) != 0:
                                    raise RuntimeError('pet failed on startup benchmark exit')
                                break
                            try:
                                pet.wait(timeout=warm_ms / 1000)
                            except subprocess.TimeoutExpired:
                                press_button(xid, 0)
                            else:
                                raise RuntimeError('pet quit during warmup')
                        if match := re.search(r'wardrobe (\w+) ns=(\d+)', line):
                            stamps[match[1]] = int(match[2])
                            if match[1] == 'presented':
                                press_button(xid, QUIT_BUTTON)
                                if pet.wait(timeout=5) != 0:
                                    raise RuntimeError('pet failed on exit')
                                break
                finally:
                    if pet.poll() is None:
                        os.killpg(pet.pid, signal.SIGKILL)
                        pet.wait()
            if startup_only:
                if saved.exists():
                    raise ValueError('startup benchmark unexpectedly saved an outfit')
                continue
            if saved.read_bytes() != appearance_payload(last):
                raise ValueError('wrong preset saved')
            names = ('closed', 'publishing', 'received', 'loading', 'presented')
            for a, b in [*zip(names, names[1:]), ('closed', 'presented')]:
                print(f'{a}_to_{b}={(stamps[b] - stamps[a]) / 1e6:.1f} ms', flush=True)


def benchmark(root, runs, warm_ms):
    catalog = wardrobe.load_catalog(root)
    catalog['presets'] = wardrobe.wardrobe_defaults(catalog)
    if len(catalog['presets']) < 4:
        raise ValueError('benchmark requires at least four presets')
    last = catalog['presets'][2]
    with TemporaryDirectory(prefix='nes-wardrobe-bench-') as tmp:
        reference = Path(tmp) / 'reference'
        reference.mkdir()
        count, _ = wardrobe.write_outfit_bundle(root, catalog, last, reference, animate_ears=True, tracked_mouth=True)
        expected = {p.name: p.read_bytes() for p in reference.iterdir()}
        for index in range(runs):
            folder = Path(tmp) / str(index)
            folder.mkdir(mode=0o700)
            ready = folder / 'ready'
            env = {k: v for k, v in os.environ.items() if not k.startswith('YOUZIPET_') or k == 'YOUZIPET_LANG'}
            env.update(TMPDIR=str(folder), XDG_RUNTIME_DIR=str(folder),
                       XDG_CONFIG_HOME=str(folder / 'config'), YOUZIPET_WARDROBE_HANDOFF=str(ready))
            subprocess.run([sys.executable, '-c',
                            'import bench_wardrobe as b, sys; b.measure(b.Path(sys.argv[1]), int(sys.argv[2]))',
                            str(root), str(warm_ms)], cwd=Path(__file__).resolve().parent, env=env,
                           timeout=30 + warm_ms / 1000, check=True)
            saved = (folder / 'config/nes-youzipet/appearance.json').read_bytes()
            if saved != appearance_payload(last):
                raise ValueError('wrong preset saved')
            if not ready.exists():
                print('correct save; background reload required', flush=True)
                continue
            if {p.name: p.read_bytes() for p in ready.iterdir()} != {**expected, 'saved.json': saved}:
                raise ValueError('handoff differs from uncached reference')
            print(f'correct save; {count} layers and metadata match', flush=True)


if __name__ == '__main__':
    if os.environ.get('YOUZIPET_BENCH_CHILD') == '1' and sys.argv[2:] in (['--wardrobe-warm'], ['--wardrobe']):
        pipe = sys.stdin if sys.argv[2] == '--wardrobe-warm' else None
        measure(Path(sys.argv[1]), 0, pet=True, pet_pipe=pipe)
        sys.exit(0)
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--pet', action='store_true', help='exercise the release binary on X11')
    parser.add_argument('--check-toolbar', action='store_true',
                        help='verify all five button glyphs and their horizontal alignment on X11')
    parser.add_argument('--startup-only', action='store_true',
                        help='measure child start to first present return, then exit without opening GTK')
    parser.add_argument('checkout', type=Path)
    parser.add_argument('--runs', type=int, default=3)
    parser.add_argument('--warm-ms', type=int, default=0, help='hidden window time before reveal')
    args = parser.parse_args()
    if args.runs < 1 or args.warm_ms < 0:
        parser.error('runs must be positive and warm-ms nonnegative')
    if args.check_toolbar and not args.pet:
        parser.error('check-toolbar requires --pet')
    if args.startup_only and not args.pet:
        parser.error('startup-only requires --pet')
    if args.pet:
        if args.check_toolbar:
            # The parent also reads the X11 window through GDK.
            os.environ['GDK_BACKEND'] = 'x11'
        benchmark_pet(args.checkout.resolve(), args.runs, args.warm_ms,
                      startup_only=args.startup_only, check_toolbar=args.check_toolbar)
    else:
        benchmark(args.checkout.resolve(), args.runs, args.warm_ms)
