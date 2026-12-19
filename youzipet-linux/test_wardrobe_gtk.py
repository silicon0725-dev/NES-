"""Opt-in GTK integration tests using a temporary synthetic outfit."""
import json
import os
from pathlib import Path
import sys
from tempfile import TemporaryDirectory
from threading import Event
import time
import unittest
from unittest.mock import patch

from PIL import Image

import launch  # Adds preview_youzipet to the module path.
import wardrobe


@unittest.skipUnless(os.getenv('YOUZIPET_TEST_GTK') == '1', 'requires an interactive GTK display')
class WardrobeWindowTest(unittest.TestCase):
    def setUp(self):
        import gi
        gi.require_version('Gtk', '3.0')
        from gi.repository import GLib, Gtk
        self.Gtk, self.GLib = Gtk, GLib
        temp = TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        self.saved = self.root / 'config' / 'appearance.json'
        self.trial = self.root / 'trial.json'
        self.initial = {'name': 'Test', 'selected': {'front': 'hair'},
                        'colors': {'front': '#123456', 'skin': '#ffccaa'}}
        self.trial.write_text(json.dumps(self.initial))
        catalog = {
            'presets': [self.initial], 'skinIds': [],
            'groups': [{'key': 'front', 'name': 'Hair', 'ids': ['hair']}],
            'items': [{'id': 'hair', 'category': 'front', 'sprites': ['sample']}],
            'sprites': [{'id': 'sample', 'src': 'sample.png', 'x': 650, 'y': 680,
                         'w': 200, 'h': 300, 'order': 1}],
            'palettes': [{'name': 'Original', 'color': ''}, {'name': 'Blue', 'color': '#3377cc'}],
            'skinPalettes': [{'name': 'Default', 'color': ''}, {'name': 'Tan', 'color': '#ffccaa'}],
        }
        (self.root / 'data').mkdir()
        (self.root / 'data/character_catalog.json').write_text(json.dumps(catalog))
        parts = self.root / 'assets/parts'
        parts.mkdir(parents=True)
        Image.new('RGBA', (20, 30), 'white').save(parts / 'sample.png')

    def exercise(self, actions, trial=True, *, handoff=None, show_pipe=None, wait_ready=True):
        Gtk, GLib = self.Gtk, self.GLib
        failures = []
        deadline = time.monotonic() + 10

        def drive():
            window = next(w for w in Gtk.Window.list_toplevels() if w.get_name() == 'nes-wardrobe')
            try:
                if time.monotonic() >= deadline:
                    action = actions[0].__name__ if actions else 'close'
                    self.fail(f'GTK timeout: {action}, {len(actions)} remaining, window {tuple(window.get_size())}')
                widgets = list(window.get_child().get_children())
                for widget in widgets:
                    if isinstance(widget, (Gtk.Box, Gtk.ScrolledWindow, Gtk.Viewport)):
                        widgets.extend(widget.get_children())
                commit = next(w for w in widgets if w.get_style_context().has_class('commit'))
                save = next(w for w in widgets if isinstance(w, Gtk.Button)
                            and w.get_label() == '保存为启动装扮')
                if window.get_mapped() and (not wait_ready or save.get_sensitive()):
                    controls = {w.get_name(): w for w in widgets}
                    if actions and actions[0](controls, commit, widgets):
                        actions.pop(0)
                return True  # Keep the deadline live until the window actually closes.
            except Exception as error:
                failures.append(error)
                window.destroy()
                return False

        with patch.dict(os.environ):
            os.environ.pop('YOUZIPET_WARDROBE_HANDOFF', None)
            if handoff is not None:
                os.environ['YOUZIPET_WARDROBE_HANDOFF'] = str(handoff)
            os.environ.pop('YOUZIPET_TRIAL_APPEARANCE', None)
            if trial:
                os.environ['YOUZIPET_TRIAL_APPEARANCE'] = str(self.trial)
            source = GLib.timeout_add(20, drive)
            try:
                changed = wardrobe.open_wardrobe(self.root, self.saved, show_pipe=show_pipe)
            finally:
                if GLib.MainContext.default().find_source_by_id(source):
                    GLib.source_remove(source)
        if failures:
            raise failures[0]
        self.assertFalse(actions)
        return changed

    def test_theme_follows_pet_session_not_outfit_or_process(self):
        def check(label, toggle=False):
            def inspect(controls, commit, widgets):
                theme = controls['wardrobe-theme']
                self.assertEqual(theme.get_label(), label)
                if toggle:
                    theme.clicked()
                    self.assertEqual(theme.get_label(), '日间' if label == '夜间' else '夜间')
                commit.clicked()
                return True
            return inspect

        first, other = self.root / 'pet1', self.root / 'pet2'
        first.mkdir()
        other.mkdir()
        self.assertFalse(self.exercise([check('夜间', True)], handoff=first / 'cold'))
        self.assertFalse(self.exercise([check('夜间')], handoff=other / 'cold'))
        self.assertFalse(self.exercise([check('夜间')]))
        read_fd, write_fd = os.pipe()
        with os.fdopen(read_fd) as reader, os.fdopen(write_fd, 'w') as writer:
            writer.write('show\n')
            writer.flush()
            self.assertFalse(self.exercise([check('日间', True)], handoff=first / 'warm',
                                           show_pipe=reader))
        self.assertFalse(self.exercise([check('夜间')], handoff=first / 'reopen'))
        self.assertEqual(list(other.iterdir()), [])
        self.assertEqual(list(first.iterdir()), [first / 'wardrobe-theme'])
        self.assertFalse(self.saved.parent.exists())

    def test_interrupt_hidden_realization_on_show_or_pipe_close(self):
        idle_add = self.GLib.idle_add

        def intercept(callback, *args, **kwargs):
            if getattr(callback, '__name__', '') != 'realize_batch':
                return idle_add(callback, *args, **kwargs)

            def interrupt(queue):
                window = queue[0].get_toplevel()
                more = callback(queue)
                batches.append((more, window.get_realized(), window.get_mapped()))
                if len(batches) == 1:
                    window.connect('map', lambda _: mappings.append(True))
                    if reveal:
                        writer.write('show\n')
                        writer.flush()
                    else:
                        writer.close()
                return more

            source = idle_add(interrupt, *args, **kwargs)
            sources.append(source)
            return source

        def close(controls, commit, widgets):
            self.assertIsNotNone(controls['wardrobe-preview'].get_pixbuf())
            commit.clicked()
            return True

        for reveal in (True, False):
            with self.subTest(reveal=reveal):
                batches, sources, mappings = [], [], []
                read_fd, write_fd = os.pipe()
                with os.fdopen(read_fd) as reader, os.fdopen(write_fd, 'w') as writer, \
                        patch.object(self.GLib, 'idle_add', intercept):
                    actions = [close] if reveal else []
                    self.assertFalse(self.exercise(actions, show_pipe=reader))
                self.assertEqual(batches, [(True, True, False)])
                self.assertEqual(mappings, [True] if reveal else [])
                self.assertIsNone(self.GLib.MainContext.default().find_source_by_id(sources[0]))
                self.assertFalse(self.saved.exists())

    def test_hidden_grid_reuses_tiles_and_defers_thumbnails_until_reveal(self):
        hidden_tiles = []
        decode = wardrobe.render_thumbnail
        read_fd, write_fd = os.pipe()

        def inspect_hidden():
            window = next(w for w in self.Gtk.Window.list_toplevels()
                          if w.get_name() == 'nes-wardrobe')
            widgets = [window]
            for widget in widgets:
                if isinstance(widget, self.Gtk.Container):
                    widgets.extend(widget.get_children())
            if not any(isinstance(w, self.Gtk.Button) and w.get_label() == '保存为启动装扮'
                       and w.get_sensitive() for w in widgets):
                return True
            grid = next(w for w in widgets if w.get_name() == 'wardrobe-part')
            hidden_tiles.extend(tile.get_child() for tile in grid.get_children())
            observations.append((window.get_mapped(), render.call_count))
            writer.write('show\n')
            writer.flush()
            return False

        def verify(controls, commit, widgets):
            tiles = [tile.get_child() for tile in controls['wardrobe-part'].get_children()]
            self.assertEqual(observations, [(False, 0)])
            self.assertEqual(len(hidden_tiles), 2)
            self.assertIs(tiles[1], hidden_tiles[1])
            self.assertTrue(tiles[1].get_active())
            if tiles[1].get_child().get_children()[0].get_pixbuf() is None:
                return False
            self.assertIsNotNone(controls['wardrobe-preview'].get_pixbuf())
            commit.clicked()
            return True

        observations = []
        with os.fdopen(read_fd) as reader, os.fdopen(write_fd, 'w') as writer, \
                patch.object(wardrobe, 'render_thumbnail', wraps=decode) as render:
            source = self.GLib.timeout_add(20, inspect_hidden)
            try:
                self.assertFalse(self.exercise([verify], show_pipe=reader))
            finally:
                if self.GLib.MainContext.default().find_source_by_id(source):
                    self.GLib.source_remove(source)
            render.assert_called_once()

    def test_hidden_prefetch_reuses_ready_preset_and_stops_on_reveal(self):
        path = self.root / 'data/character_catalog.json'
        catalog = json.loads(path.read_text())
        for name, color in [('Blue', '#3377cc'), ('Blocked', ''), ('Unused', '#ffaa00')]:
            catalog['presets'].append(dict(self.initial, name=name, colors={'front': color}))
        path.write_text(json.dumps(catalog))
        prepare = wardrobe.prepare_preview_rig
        calls = []
        stopped = Event()

        def observe(root, catalog, appearance, *, cancel):
            calls.append(appearance['name'])
            if appearance['name'] == 'Blocked':
                writer.write('show\n')
                writer.flush()
                if cancel.wait(5):
                    stopped.set()
                return None
            return prepare(root, catalog, appearance, cancel=cancel)

        def choose(controls, commit, widgets):
            if not stopped.is_set():
                return False
            self.assertFalse(self.saved.exists())
            self.assertTrue(controls['wardrobe-color'].get_children()[-1].get_active())
            combo = next(w for w in widgets if isinstance(w, self.Gtk.ComboBoxText)
                         and w.get_name() != 'wardrobe-category')
            combo.set_active(2)
            commit.clicked()
            return True

        read_fd, write_fd = os.pipe()
        with os.fdopen(read_fd) as reader, os.fdopen(write_fd, 'w') as writer, \
                patch.object(wardrobe, 'prepare_preview_rig', observe):
            self.assertTrue(self.exercise([choose], trial=False, show_pipe=reader,
                                          handoff=self.root / 'ready'))
        self.assertEqual(calls, ['Test', 'Blue', 'Blocked'])
        self.assertEqual(json.loads(self.saved.read_bytes())['colors'], {'front': '#3377cc'})
        self.assertEqual((self.root / 'ready/saved.json').read_bytes(), self.saved.read_bytes())

    def exercise_inflight_bundle(self, action):
        path = self.root / 'data/character_catalog.json'
        catalog = json.loads(path.read_text())
        catalog['presets'].append(dict(self.initial, name='Original', colors={}))
        path.write_text(json.dumps(catalog))
        ready = self.root / 'ready'
        write = wardrobe.write_outfit_bundle
        submit = wardrobe.ThreadPoolExecutor.submit
        selected = Event()
        writes, canceled = [], []

        def observe(pool, fn, *args, **kwargs):
            future = submit(pool, fn, *args, **kwargs)
            if fn.__name__ == 'prepare_handoff':
                selected.set()
            return future

        def pause(root, catalog, appearance, bundle, **kwargs):
            writes.append(appearance['name'])
            if len(writes) == 1:
                writer.write('show\n')
                writer.flush()
                if action == 'close':
                    deadline = time.monotonic() + 3
                    while not kwargs['canceled']() and time.monotonic() < deadline:
                        time.sleep(0.005)
                else:
                    selected.wait(5)
                canceled.append(kwargs['canceled']())
            return write(root, catalog, appearance, bundle, **kwargs)

        def choose(controls, commit, widgets):
            if action == 'match':
                combo = next(w for w in widgets if isinstance(w, self.Gtk.ComboBoxText)
                             and w.get_name() != 'wardrobe-category')
                combo.set_active(2)
            elif action == 'switch':
                controls['wardrobe-color'].get_children()[1].clicked()
            commit.clicked()
            return True

        read_fd, write_fd = os.pipe()
        with os.fdopen(read_fd) as reader, os.fdopen(write_fd, 'w') as writer, \
                patch.object(wardrobe.ThreadPoolExecutor, 'submit', observe), \
                patch.object(wardrobe, 'write_outfit_bundle', pause):
            self.assertEqual(self.exercise([choose], trial=False, show_pipe=reader, handoff=ready),
                             action != 'close')
        self.assertEqual(canceled, [action != 'match'])
        self.assertEqual(len(writes), 2 if action == 'switch' else 1)
        if action == 'close':
            self.assertFalse(self.saved.exists() or ready.exists())
        else:
            self.assertEqual((ready / 'saved.json').read_bytes(), self.saved.read_bytes())
            self.assertEqual((ready / '0.rgba').read_bytes()[:4] == b'\xff' * 4, action == 'match')

    def test_inflight_bundle_survives_matching_selection(self):
        self.exercise_inflight_bundle('match')

    def test_inflight_bundle_canceled_on_switch(self):
        self.exercise_inflight_bundle('switch')

    def test_inflight_bundle_canceled_on_close(self):
        self.exercise_inflight_bundle('close')

    def exercise_prefetched_bundle(self, replace_source):
        path = self.root / 'data/character_catalog.json'
        catalog = json.loads(path.read_text())
        catalog['presets'].append(dict(self.initial, name='Original', colors={}))
        path.write_text(json.dumps(catalog))
        ready = self.root / 'ready'
        write = wardrobe.write_outfit_bundle
        writes = []

        def observe(root, catalog, appearance, bundle, **kwargs):
            result = write(root, catalog, appearance, bundle, **kwargs)
            writes.append(bundle.name.startswith('preset-'))
            if len(writes) == 1:
                writer.write('show\n')
                writer.flush()
            return result

        def choose(controls, commit, widgets):
            self.assertEqual(writes, [True])
            self.assertFalse(self.saved.exists() or ready.exists())
            if replace_source:
                src = self.root / 'assets/parts/sample.png'
                Image.new('RGBA', (48, 32), 'blue').save(src)
            combo = next(w for w in widgets if isinstance(w, self.Gtk.ComboBoxText)
                         and w.get_name() != 'wardrobe-category')
            combo.set_active(2)
            return True

        def verify(controls, commit, widgets):
            preview = controls['wardrobe-preview'].get_pixbuf()
            # The synthetic sprite is the only opaque area in the frame.
            pixels = preview.get_pixels()
            offset = pixels[3::4].index(255) * 4
            self.assertEqual(pixels[offset:offset + 4], expected)
            commit.clicked()
            return True

        expected = bytes((0, 0, 255, 255)) if replace_source else b'\xff' * 4
        read_fd, write_fd = os.pipe()
        with os.fdopen(read_fd) as reader, os.fdopen(write_fd, 'w') as writer, \
                patch.object(wardrobe, 'write_outfit_bundle', observe):
            self.assertTrue(self.exercise([choose, verify], trial=False, show_pipe=reader, handoff=ready))
        self.assertEqual(writes, [True, False] if replace_source else [True])
        self.assertEqual((ready / 'saved.json').read_bytes(), self.saved.read_bytes())
        self.assertEqual((ready / '0.rgba').read_bytes(), expected * (104 * 156))
        self.assertFalse(list(self.root.glob('.wardrobe-*')))

    def test_reuses_hidden_bundle_without_reencoding(self):
        self.exercise_prefetched_bundle(replace_source=False)

    def test_changed_sprite_invalidates_hidden_bundle(self):
        self.exercise_prefetched_bundle(replace_source=True)

    def test_preview_fits_after_growing_and_shrinking_without_reloading(self):
        sizes = []

        def shrink(controls, commit, widgets):
            controls['wardrobe-preview'].get_toplevel().resize(570, 610)
            return True

        def check(controls, commit, widgets):
            preview = controls['wardrobe-preview']
            width, height = preview.get_allocated_width(), preview.get_allocated_height()
            if width != preview.preferred_width:
                return False  # Wait for the deferred allocation, not the previous frame.
            pixbuf = preview.get_pixbuf()
            if pixbuf is None:
                return False
            shown = pixbuf.get_width(), pixbuf.get_height()
            scale = min(width / 1430, height / 1730)
            if shown != (round(scale * 1430), round(scale * 1730)):
                return False
            if len(sizes) == 1:
                if shown[0] <= sizes[0][0] or shown[1] <= sizes[0][1]:
                    return False
            elif shown[0] > 260:
                return False
            self.assertAlmostEqual(preview.props.yalign, 0.94, places=5)
            self.assertLessEqual(shown[0], width)
            self.assertLessEqual(shown[1], height)
            sizes.append(shown)
            if len(sizes) == 1:
                preview.get_toplevel().resize(950, 710)
            elif len(sizes) == 2:
                shrink(controls, commit, widgets)
            else:
                self.assertEqual(sizes[0], sizes[2])
                commit.clicked()
            return True

        with patch.object(wardrobe, 'prepare_preview_rig', wraps=wardrobe.prepare_preview_rig) as prepare:
            self.assertFalse(self.exercise([shrink, check, check, check]))
            prepare.assert_called_once()
        self.assertFalse(self.saved.exists())

    def test_grid_reflows_and_keeps_selection_while_scrolling(self):
        path = self.root / 'data/character_catalog.json'
        catalog = json.loads(path.read_text())
        for i in range(30):
            key = f'part-{i}'
            catalog['groups'][0]['ids'].append(key)
            catalog['items'].append({'id': key, 'category': 'front', 'sprites': ['sample']})
        path.write_text(json.dumps(catalog))

        def narrow(controls, commit, widgets):
            grid = controls['wardrobe-part']
            tiles = grid.get_children()
            self.assertEqual(len(tiles), 32)
            self.assertTrue(tiles[1].get_child().get_active())
            tiles[2].get_child().clicked()
            grid.get_toplevel().resize(570, 640)
            return True

        def widen(controls, commit, widgets):
            grid = controls['wardrobe-part']
            if grid.get_allocated_width() >= 300:
                return False
            tiles = grid.get_children()
            self.assertEqual(len({t.get_allocation().x for t in tiles}), 1)
            adjustment = grid.get_ancestor(self.Gtk.ScrolledWindow).get_vadjustment()
            self.assertGreater(adjustment.get_upper(), adjustment.get_page_size())
            adjustment.set_value(adjustment.get_upper() - adjustment.get_page_size())
            self.assertGreater(adjustment.get_value(), 0)
            grid.get_toplevel().resize(950, 640)
            return True

        def verify(controls, commit, widgets):
            grid = controls['wardrobe-part']
            if grid.get_allocated_width() < 450:
                return False
            tiles = grid.get_children()
            columns = len({t.get_allocation().x for t in tiles})
            self.assertTrue(2 <= columns <= 6, columns)
            self.assertEqual([i for i, t in enumerate(tiles) if t.get_child().get_active()], [2])
            self.assertTrue(controls['wardrobe-preview'].get_mapped())
            commit.clicked()
            return True

        self.assertTrue(self.exercise([narrow, widen, verify]))
        self.assertEqual(json.loads(self.saved.read_text())['selected'], {'front': 'part-0'})

    def exercise_thumbnail_priority(self, outcome):
        started, release, thumbnail = Event(), Event(), Event()
        prepare = wardrobe.prepare_preview_rig
        workers = []
        submit = wardrobe.ThreadPoolExecutor.submit

        def observe(pool, fn, *args, **kwargs):
            job = submit(pool, fn, *args, **kwargs)
            if fn.__name__ == 'build_thumbnails':
                workers.append(job)
            return job

        def delayed(*args, **kwargs):
            started.set()
            if not release.wait(5):
                raise AssertionError('preview was not released')
            if outcome == 'failure':
                raise OSError('preview unavailable')
            return prepare(*args, **kwargs)

        def decode(*args):
            thumbnail.set()
            return Image.new('RGBA', (48, 36), 'blue')

        def resume(controls, commit, widgets):
            if not started.is_set() or not workers or not workers[0].running():
                return False
            self.assertFalse(thumbnail.is_set())
            if outcome == 'destroy':
                commit.get_toplevel().destroy()
            release.set()
            return True

        def close(controls, commit, widgets):
            if not thumbnail.is_set():
                return False
            self.assertEqual(commit.get_label(), '重试预览' if outcome == 'failure' else '保存并关闭')
            commit.get_toplevel().close()
            return True

        actions = [resume] if outcome == 'destroy' else [resume, close]
        try:
            with patch.object(wardrobe, 'prepare_preview_rig', delayed), \
                    patch.object(wardrobe, 'render_thumbnail', decode), \
                    patch.object(wardrobe.ThreadPoolExecutor, 'submit', observe):
                self.assertFalse(self.exercise(actions, wait_ready=False))
        finally:
            release.set()
        workers[0].result(timeout=3)
        self.assertEqual(thumbnail.is_set(), outcome != 'destroy')
        self.assertFalse(self.saved.exists())

    def test_thumbnails_wait_for_preview_and_release_on_exit(self):
        for outcome in ('success', 'failure', 'destroy'):
            with self.subTest(outcome=outcome):
                self.exercise_thumbnail_priority(outcome)

    def test_grid_discards_late_thumbnails_and_unequips_by_id(self):
        path = self.root / 'data/character_catalog.json'
        catalog = json.loads(path.read_text())
        catalog['groups'].append({'key': 'back', 'name': 'Back', 'ids': ['braid']})
        catalog['items'].append({'id': 'braid', 'category': 'back', 'sprites': ['sample']})
        path.write_text(json.dumps(catalog))
        started, release = Event(), Event()
        errors = []

        def thumbnail(root, sprites, item, size):
            if item['id'] == 'hair':
                started.set()
                release.wait(5)
                return Image.new('RGBA', size, 'red')
            return Image.new('RGBA', size, 'blue')

        def switch(controls, commit, widgets):
            if not started.is_set():
                return False
            controls['wardrobe-category'].set_active_id('back')
            release.set()
            return True

        def equip(controls, commit, widgets):
            empty, braid = (t.get_child() for t in controls['wardrobe-part'].get_children())
            image = braid.get_child().get_children()[0].get_pixbuf()
            if image is None:
                return False
            self.assertEqual(image.get_pixels()[:4], b'\x00\x00\xff\xff')
            self.assertTrue(empty.get_active())
            braid.clicked()
            return True

        def remove(controls, commit, widgets):
            controls['wardrobe-category'].set_active_id('front')
            empty, hair = (t.get_child() for t in controls['wardrobe-part'].get_children())
            self.assertTrue(hair.get_active())
            empty.clicked()
            return True

        def close(controls, commit, widgets):
            commit.clicked()
            return True

        with patch.object(wardrobe, 'render_thumbnail', thumbnail), \
                patch.object(sys, 'excepthook', lambda kind, exc, tb: errors.append(exc)):
            self.assertTrue(self.exercise([switch, equip, remove, close]))
        self.assertFalse(errors)
        self.assertEqual(json.loads(self.saved.read_text())['selected'], {'front': '', 'back': 'braid'})

    def exercise_pending_close(self, fail):
        release = Event()
        prepare = wardrobe.prepare_preview_rig
        attempts = []
        prior = b'{"selected":{},"colors":{}}'
        self.saved.parent.mkdir()
        self.saved.write_bytes(prior)

        def delayed(root, catalog, appearance, **kwargs):
            if appearance['colors']['front'] == '#3377cc':
                attempts.append(appearance['colors'].copy())
                if not release.wait(5):
                    raise AssertionError('close request did not reach GTK')
                if fail and len(attempts) == 1:
                    raise OSError('part unavailable')
            return prepare(root, catalog, appearance, **kwargs)

        def choose(controls, commit, widgets):
            if not commit.get_sensitive():
                return False
            original, blue, _ = controls['wardrobe-color'].get_children()
            original.clicked()
            blue.clicked()
            if fail:
                commit.get_toplevel().close()
            else:
                self.assertTrue(commit.get_sensitive())
                commit.clicked()
            return True

        def finish(controls, commit, widgets):
            if not any(isinstance(w, self.Gtk.Label) and '正在完成预览' in w.get_text() for w in widgets):
                return False
            self.assertEqual(self.saved.read_bytes(), prior)
            release.set()
            return True

        def retry(controls, commit, widgets):
            if not any(isinstance(w, self.Gtk.Label) and 'part unavailable' in w.get_text() for w in widgets):
                return False
            self.assertEqual(self.saved.read_bytes(), prior)
            self.assertTrue(controls['wardrobe-color'].get_children()[1].get_active())
            self.assertEqual(commit.get_label(), '重试预览')
            commit.clicked()
            return True

        def close(controls, commit, widgets):
            if not any(isinstance(w, self.Gtk.Button) and w.get_label() == '保存为启动装扮'
                       and w.get_sensitive() for w in widgets):
                return False
            self.assertEqual(commit.get_label(), '保存并关闭')
            self.assertEqual(self.saved.read_bytes(), prior)
            commit.clicked()
            return True

        actions = [choose, finish] + ([retry, close] if fail else [])
        try:
            with patch.object(wardrobe, 'prepare_preview_rig', delayed), \
                    patch.object(wardrobe, 'save_appearance', wraps=wardrobe.save_appearance) as save:
                self.assertTrue(self.exercise(actions, wait_ready=False))
                save.assert_called_once()
        finally:
            release.set()
        self.assertEqual(len(attempts), 2 if fail else 1)
        self.assertEqual(json.loads(self.saved.read_bytes())['colors'], attempts[-1])

    def test_pending_close_preserves_failed_selection_for_retry(self):
        self.exercise_pending_close(fail=True)

    def test_pending_commit_saves_latest_selection_once(self):
        self.exercise_pending_close(fail=False)

    def exercise_burst(self, revert):
        handoff = self.root / 'outfit'
        jobs = []
        submit = wardrobe.ThreadPoolExecutor.submit

        def observe(pool, fn, *args, **kwargs):
            if fn.__name__ in ('prepare_handoff', 'build_preview'):
                jobs.append(fn.__name__)
            return submit(pool, fn, *args, **kwargs)

        def choose(controls, commit, widgets):
            jobs.clear()  # Exclude initial loading.
            original, blue, _ = controls['wardrobe-color'].get_children()
            blue.clicked()
            original.clicked()
            blue.clicked()
            self.assertTrue(blue.get_active())
            self.assertTrue(commit.get_sensitive())
            commit.clicked()
            self.assertFalse(self.saved.exists())
            return True

        if revert:
            self.initial['colors']['front'] = '#3377cc'
            self.trial.write_text(json.dumps(self.initial))
        with patch.object(wardrobe.ThreadPoolExecutor, 'submit', observe):
            self.assertEqual(self.exercise([choose], handoff=handoff), not revert)
        if revert:
            self.assertFalse(self.saved.exists() or handoff.exists())
            self.assertEqual(jobs, [])
        else:
            self.assertCountEqual(jobs, ['build_preview', 'prepare_handoff'])
            self.assertEqual((handoff / 'saved.json').read_bytes(), self.saved.read_bytes())
            self.assertEqual(json.loads(self.saved.read_bytes())['colors']['front'], '#3377cc')

    def test_burst_commits_only_final_selection(self):
        self.exercise_burst(revert=False)

    def test_burst_reverting_to_initial_preview_skips_workers(self):
        self.exercise_burst(revert=True)

    def test_pending_commit_prepares_layers_before_preview_finishes(self):
        handoff = self.root / 'outfit'
        ready, release = Event(), Event()
        prepare, write = wardrobe.prepare_preview_rig, wardrobe.write_outfit_bundle

        def delayed(root, catalog, appearance, **kwargs):
            if appearance['colors']['front'] == '#3377cc' and not release.wait(3):
                raise AssertionError('outfit did not run alongside preview')
            return prepare(root, catalog, appearance, **kwargs)

        def record(*args, **kwargs):
            result = write(*args, **kwargs)
            if result is not None:
                ready.set()
            return result

        def choose(controls, commit, widgets):
            if not commit.get_sensitive():
                return False
            controls['wardrobe-color'].get_children()[1].clicked()
            commit.clicked()
            return True

        def finish(controls, commit, widgets):
            self.assertNotEqual(commit.get_label(), '重试预览')
            if not ready.is_set():
                return False
            self.assertFalse(self.saved.exists())
            self.assertFalse(handoff.exists())
            release.set()
            return True

        try:
            with patch.object(wardrobe, 'prepare_preview_rig', delayed), \
                    patch.object(wardrobe, 'write_outfit_bundle', record):
                self.assertTrue(self.exercise([choose, finish], handoff=handoff, wait_ready=False))
        finally:
            release.set()
        self.assertEqual((handoff / 'saved.json').read_bytes(), self.saved.read_bytes())
        self.assertEqual(json.loads(self.saved.read_bytes())['colors']['front'], '#3377cc')

    def exercise_late_bundle(self, timeout, finish_last=False):
        handoff = self.root / 'outfit'
        started, destroyed, canceled = Event(), Event(), Event()
        write = wardrobe.write_outfit_bundle

        def delayed(*args, **kwargs):
            started.set()
            if not destroyed.wait(3):
                return None
            result = write(*args, **kwargs) if finish_last else None
            if timeout:
                deadline = time.monotonic() + 2
                while not kwargs['canceled']() and time.monotonic() < deadline:
                    time.sleep(0.005)
            if kwargs['canceled']():
                canceled.set()
                return result
            return write(*args, **kwargs)

        def choose(controls, commit, widgets):
            commit.get_toplevel().connect('destroy', lambda _: destroyed.set())
            controls['wardrobe-color'].get_children()[1].clicked()
            return True

        def close(controls, commit, widgets):
            if not started.is_set():
                return False
            self.assertFalse(handoff.exists())
            commit.clicked()
            return True

        with patch.object(wardrobe, 'write_outfit_bundle', delayed):
            self.assertTrue(self.exercise([choose, close], handoff=handoff))
        self.assertTrue(destroyed.is_set())
        self.assertEqual(json.loads(self.saved.read_bytes())['colors']['front'], '#3377cc')
        self.assertEqual(canceled.is_set(), timeout)
        self.assertEqual(handoff.exists(), not timeout or finish_last)
        if handoff.exists():
            self.assertEqual((handoff / 'saved.json').read_bytes(), self.saved.read_bytes())

    def test_saved_bundle_can_finish_after_destroy(self):
        self.exercise_late_bundle(timeout=False)

    def test_late_bundle_timeout_keeps_save_for_reload(self):
        self.exercise_late_bundle(timeout=True)

    def test_timeout_keeps_complete_last_layer(self):
        self.exercise_late_bundle(timeout=True, finish_last=True)

    def test_edit_after_pending_commit_requires_new_confirmation(self):
        handoff = self.root / 'outfit'
        jobs = []
        submit = wardrobe.ThreadPoolExecutor.submit

        def observe(pool, fn, *args, **kwargs):
            future = submit(pool, fn, *args, **kwargs)
            if fn.__name__ == 'prepare_handoff':
                jobs.append(future)
            return future

        def replace(controls, commit, widgets):
            original, blue, _ = controls['wardrobe-color'].get_children()
            blue.clicked()
            commit.clicked()
            self.assertFalse(commit.get_sensitive())
            original.clicked()
            self.assertTrue(commit.get_sensitive())
            return True

        def confirm(controls, commit, widgets):
            if not jobs or not jobs[-1].done():
                return False
            self.assertIsNotNone(jobs[-1].result())
            self.assertFalse(self.saved.exists())
            self.assertTrue(controls['wardrobe-color'].get_children()[0].get_active())
            commit.clicked()
            return True

        with patch.object(wardrobe.ThreadPoolExecutor, 'submit', observe), \
                patch.object(wardrobe, 'save_appearance', wraps=wardrobe.save_appearance) as save:
            self.assertTrue(self.exercise([replace, confirm], handoff=handoff))
            save.assert_called_once()
        self.assertEqual(json.loads(self.saved.read_bytes())['colors']['front'], '')
        self.assertEqual((handoff / 'saved.json').read_bytes(), self.saved.read_bytes())
        self.assertEqual((handoff / '0.rgba').read_bytes()[:4], b'\xff' * 4)

    def test_immediate_commit_write_failure_shows_current_preview_and_retries(self):
        prior = b'{"selected":{},"colors":{}}'
        self.saved.parent.mkdir()
        self.saved.write_bytes(prior)
        ready = self.root / 'ready'

        def choose(controls, commit, widgets):
            controls['wardrobe-color'].get_children()[0].clicked()
            commit.clicked()
            self.assertFalse(commit.get_sensitive())
            return True

        def retry(controls, commit, widgets):
            self.assertTrue(any(isinstance(w, self.Gtk.Label) and 'disk full' in w.get_text()
                                for w in widgets))
            self.assertTrue(commit.get_sensitive())
            self.assertEqual(self.saved.read_bytes(), prior)
            self.assertFalse(ready.exists())
            pixels = controls['wardrobe-preview'].get_pixbuf().get_pixels()
            offset = pixels[3::4].index(255) * 4
            self.assertEqual(pixels[offset:offset + 4], b'\xff' * 4)
            commit.clicked()
            return True

        with patch.object(wardrobe, 'save_appearance', wraps=wardrobe.save_appearance,
                          side_effect=[OSError('disk full'), unittest.mock.DEFAULT]) as save:
            self.assertTrue(self.exercise([choose, retry], handoff=ready))
        self.assertEqual(save.call_count, 2)
        self.assertEqual(json.loads(self.saved.read_bytes())['colors']['front'], '')
        self.assertEqual((ready / 'saved.json').read_bytes(), self.saved.read_bytes())
        self.assertEqual((ready / '0.rgba').read_bytes(), b'\xff' * (104 * 156 * 4))

    def test_swatches_preserve_category_and_retry_failed_save(self):
        def edit(controls, commit, widgets):
            original, blue, custom = controls['wardrobe-color'].get_children()
            default, tan, _ = controls['wardrobe-skin'].get_children()
            self.assertTrue(custom.get_active() and custom.get_visible())
            self.assertTrue(tan.get_active())
            blue.clicked()
            original.clicked()
            blue.clicked()
            default.clicked()
            self.assertEqual(controls['wardrobe-category'].get_active_id(), 'front')
            self.assertTrue(blue.get_active() and default.get_active())
            self.assertFalse(custom.get_visible())
            return True

        def fail(controls, commit, widgets):
            commit.clicked()
            return True

        def retry(controls, commit, widgets):
            if not any(isinstance(w, self.Gtk.Label) and '无法保存' in w.get_text() for w in widgets):
                return False
            commit.clicked()
            return True

        with patch.object(wardrobe, 'save_appearance', side_effect=[OSError('disk full'),
                          unittest.mock.DEFAULT], wraps=wardrobe.save_appearance) as save:
            self.assertTrue(self.exercise([edit, fail, retry]))
            self.assertEqual(save.call_count, 2)
        self.assertEqual(json.loads(self.saved.read_text())['colors'], {'front': '#3377cc', 'skin': ''})
        self.assertEqual(json.loads(self.trial.read_text()), self.initial)

    def test_reverting_indexed_tint_and_missing_skin_does_not_save_trial(self):
        self.initial['colors'] = {'front': 1}
        self.trial.write_text(json.dumps(self.initial))
        self.saved.parent.mkdir()
        prior = b'{"selected":{},"colors":{"front":"#bbccdd"}}'
        self.saved.write_bytes(prior)

        def revert(controls, commit, widgets):
            original, blue, _ = controls['wardrobe-color'].get_children()
            default, tan, _ = controls['wardrobe-skin'].get_children()
            self.assertTrue(blue.get_active() and default.get_active())
            original.clicked()
            tan.clicked()
            blue.clicked()
            default.clicked()
            return True

        def close(controls, commit, widgets):
            commit.clicked()
            return True

        self.assertFalse(self.exercise([revert, close]))
        self.assertEqual(self.saved.read_bytes(), prior)

    def test_explicit_save_persists_unchanged_trial_once(self):
        def save_and_close(controls, commit, widgets):
            save = next(w for w in widgets if isinstance(w, self.Gtk.Button)
                        and w.get_label() == '保存为启动装扮')
            save.clicked()
            self.assertEqual(json.loads(self.saved.read_text())['colors'], self.initial['colors'])
            commit.clicked()
            return True

        with patch.object(wardrobe, 'save_appearance', wraps=wardrobe.save_appearance) as save:
            self.assertTrue(self.exercise([save_and_close]))
            save.assert_called_once()

    def test_unchanged_trial_close_preserves_default(self):
        def close(controls, commit, widgets):
            commit.clicked()
            return True

        self.assertFalse(self.exercise([close]))
        self.assertFalse(self.saved.exists())
