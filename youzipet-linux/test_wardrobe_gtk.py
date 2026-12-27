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

    def test_dropdown_surfaces_follow_theme_across_studios(self):
        Gtk = self.Gtk
        settings = Gtk.Settings.get_default()
        animations = settings.get_property('gtk-enable-animations')
        self.addCleanup(settings.set_property, 'gtk-enable-animations', animations)
        settings.set_property('gtk-enable-animations', False)

        def check(c, commit, widgets):
            tools = c['wardrobe-create'].get_popup()
            menus = [tools, c['wardrobe-layer-drag'].get_popover()]
            combos = [w for w in widgets if 'island-combo' in w.get_style_context().list_classes()]
            dialogs = []
            for entry in tools.get_children():
                entry.activate()
                dialog = next(w for w in Gtk.Window.list_toplevels()
                              if w.get_name().startswith('studio-') and w not in dialogs)
                dialogs.append(dialog)
                children = [dialog]
                for child in children:
                    if 'island-combo' in child.get_style_context().list_classes():
                        combos.append(child)
                    elif isinstance(child, Gtk.Container):
                        children.extend(child.get_children())
            self.assertGreaterEqual(len(combos), 20)
            for combo in combos:
                self.assertLessEqual(combo.scroll.get_max_content_height(), combo.max_height)
                combo.set_active(0)
                combo.popover.popup()
                while Gtk.events_pending():
                    Gtk.main_iteration_do(False)
                self.assertLessEqual(combo.popover.get_allocated_height(), combo.max_height)
                menus.append(combo.popover)
            for panel, hover in [('rgb(255,253,245)', 'rgb(230,249,246)'),
                                 ('rgb(57,55,45)', 'rgb(37,77,69)')]:
                for menu in menus:
                    style = menu.get_style_context()
                    self.assertEqual(style.get_property('background-color', Gtk.StateFlags.NORMAL).to_string(), panel)
                    if isinstance(menu, Gtk.Menu) and menu.get_children():
                        item = menu.get_children()[0].get_style_context()
                        self.assertEqual(item.get_property('background-color', Gtk.StateFlags.PRELIGHT).to_string(), hover)
                c['wardrobe-theme'].clicked()
            for dialog in reversed(dialogs):
                dialog.destroy()
            commit.clicked()
            return True

        self.exercise([check])

    def test_studio_menu_register_and_wear_without_restart(self):
        import parts_studio
        Gtk = self.Gtk
        png = self.root / 'user.png'
        image = Image.new('RGBA', parts_studio.CANVAS)
        image.paste('blue', (660, 700, 810, 920))
        image.save(png)

        def open_all(c, commit, widgets):
            entries = c['wardrobe-create'].get_popup().get_children()
            self.assertEqual(len(entries), 3)
            for kind, entry in zip(('audio', 'meme', 'parts'), entries):
                entry.activate()
                window = next(w for w in Gtk.Window.list_toplevels() if w.get_name() == 'studio-' + kind)
                self.assertTrue(window.get_mapped())
                self.assertTrue(window.get_modal())
                if kind == 'parts':
                    children = [window]
                    for widget in children:
                        if isinstance(widget, Gtk.Container):
                            children.extend(widget.get_children())
                    buttons = {w.get_label(): w for w in children if isinstance(w, Gtk.Button)}
                    with patch.object(Gtk, 'FileChooserDialog') as chooser:
                        dialog = chooser.return_value
                        dialog.run.return_value = Gtk.ResponseType.OK
                        dialog.get_filename.return_value = str(png)
                        buttons['选择 PNG · 1'].clicked()
                    self.assertTrue(buttons['登记部件'].get_sensitive())
                    buttons['登记部件'].clicked()
                window.destroy()
            tiles = c['wardrobe-part'].get_children()
            self.assertEqual(len(tiles), 3)
            tiles[-1].get_child().clicked()
            return True

        def finish(c, commit, widgets):
            commit.clicked()
            return True

        with patch.dict(os.environ, YOUZIPET_LANG='zh'):
            self.assertTrue(self.exercise([open_all, finish], timeout=20))
        key = parts_studio.records(self.saved.parent)[0]['id']
        self.assertEqual(json.loads(self.saved.read_text())['selected']['front'], key)

    def test_required_tiles_allow_hair_and_top_only_with_dress(self):
        path = self.root / 'data/character_catalog.json'
        catalog = json.loads(path.read_text())
        catalog['groups'][0]['optional'] = False
        for key in ('back', 'eyes', 'mouth', 'top', 'dress'):
            catalog['groups'].append(dict(key=key, name=key, ids=[key], optional=key == 'dress'))
            catalog['items'].append(dict(id=key, category=key, sprites=['sample']))
        path.write_text(json.dumps(catalog))

        def check(key, removable, click=False):
            def action(controls, commit, widgets):
                controls['wardrobe-category'].set_active_id(key)
                tiles = [child.get_child() for child in controls['wardrobe-part'].get_children()]
                self.assertEqual(len(tiles), 1 + removable, key)
                if not removable:
                    self.assertFalse(tiles[0].get_active(), key)
                if click:
                    tiles[-1].clicked()
                return True
            return action

        def finish(controls, commit, widgets):
            self.assertEqual(len(controls['wardrobe-part'].get_children()), 1)
            commit.clicked()
            return True

        self.assertTrue(self.exercise([check('front', True), check('back', True),
                                       check('eyes', False, True), check('mouth', False),
                                       check('top', False), check('dress', True, True),
                                       check('top', True, True), finish]))
        selected = json.loads(self.saved.read_text())['selected']
        self.assertEqual((selected['eyes'], selected['top'], selected['dress']), ('eyes', 'top', ''))

    def resize_for_test(self, window, width, height):
        window.resize(width, height)
        self.resize_deadline = time.monotonic() + 1.5

    def resize_pending(self, window, width, height):
        # Gtk.Window.resize requests an asynchronous configure from the WM.
        if tuple(window.get_size()) == (width, height):
            return False
        return time.monotonic() < self.resize_deadline

    def require_window_size(self, window, width, height):
        actual = window.get_size()
        if actual[0] < width or actual[1] < height:
            self.skipTest(f'requires a {width}x{height} window; actual size is {actual}')

    def exercise(self, actions, trial=True, *, handoff=None, show_pipe=None, wait_ready=True,
                 timeout=10):
        Gtk, GLib = self.Gtk, self.GLib
        failures = []
        deadline = time.monotonic() + timeout

        def drive():
            window = next(w for w in Gtk.Window.list_toplevels() if w.get_name() == 'nes-wardrobe')
            try:
                if time.monotonic() >= deadline:
                    action = actions[0].__name__ if actions else 'close'
                    self.fail(f'GTK timeout: {action}, {len(actions)} remaining, window {tuple(window.get_size())}')
                widgets = list(window.get_child().get_children())
                for widget in widgets:
                    if isinstance(widget, (Gtk.Box, Gtk.ScrolledWindow, Gtk.Viewport, Gtk.Expander)):
                        widgets.extend(widget.get_children())
                commit = next(w for w in widgets if w.get_style_context().has_class('commit'))
                save = next(w for w in widgets if w.get_name() == 'wardrobe-save-default')
                if window.get_mapped() and (not wait_ready or save.get_sensitive()):
                    controls = {w.get_name(): w for w in widgets}
                    if actions and actions[0](controls, commit, widgets):
                        actions.pop(0)
                return True  # Keep the deadline live until the window actually closes.
            except unittest.SkipTest as reason:
                failures.append(reason)
                window.destroy()
                return False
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

    def test_dual_palette_uses_android_order_and_restores_regular_swatches(self):
        path = self.root / 'data/character_catalog.json'
        catalog = json.loads(path.read_text())
        catalog['palettes'].extend(dict(name=str(i), color=f'#{i:06x}') for i in range(2, 36))
        for key in ('eyes', 'pupil'):
            catalog['groups'].append(dict(key=key, name=key, ids=[key]))
            catalog['items'].append(dict(id=key, category=key, sprites=['sample']))
        path.write_text(json.dumps(catalog))
        self.initial['heterochromia'] = dict(enabled=True, left=12, right=7)
        self.initial['pupilHeterochromia'] = dict(enabled=True, left=3, right=4)
        self.trial.write_text(json.dumps(self.initial))

        def visible(c):
            return [b for b in c['wardrobe-color'].get_children() if b.get_visible()]

        def edit(c, commit, widgets):
            expected = ['31', '7', '15', '3', '5', '4', '2', '8']
            for key in ('eyes', 'pupil'):
                c['wardrobe-category'].set_active_id(key)
                c['wardrobe-color'].show_all()
                buttons = visible(c)
                self.assertEqual([b.get_tooltip_text() for b in buttons[:8]], expected)
                self.assertEqual(len(buttons), 9 if key == 'eyes' else 8)
                if key == 'eyes':
                    self.assertTrue(buttons[-1].get_active())
                buttons[0].clicked()
                self.assertEqual(len(visible(c)), 8)
            c['wardrobe-dual-enabled'].clicked()
            self.assertEqual(len(visible(c)), 36)
            self.assertTrue(visible(c)[0].get_sensitive())
            self.assertEqual(visible(c)[2].get_tooltip_text(), '2')
            return True

        def save(c, commit, widgets):
            commit.clicked()
            return True

        self.assertTrue(self.exercise([edit, save]))
        saved = json.loads(self.saved.read_text())
        for key in ('heterochromia', 'pupilHeterochromia'):
            self.assertEqual(saved[key]['left'], 31)

    def test_effect_edits_save_normalized_indices_for_both_sides(self):
        path = self.root / 'data/character_catalog.json'
        catalog = json.loads(path.read_text())
        catalog['palettes'].extend({'name': str(i), 'color': f'#{i:06x}'} for i in range(2, 9))
        catalog['groups'].append({'key': 'eyes', 'name': 'eyes', 'ids': ['l51']})
        catalog['items'].append({'id': 'l51', 'category': 'eyes', 'sprites': ['l51']})
        catalog['sprites'].append(dict(catalog['sprites'][0], id='l51', itemId='l51', baseLum=100))
        path.write_text(json.dumps(catalog))
        self.initial['selected']['eyes'] = 'l51'
        self.initial['heterochromia'] = {'enabled': False, 'left': '0x3', 'right': 9}
        self.initial['hairGradient'] = {'enabled': False, 'from': '2e0', 'to': None,
                                        'direction': 'diagonal'}
        self.trial.write_text(json.dumps(self.initial))

        def enable(c, commit, widgets):
            c['wardrobe-gradient-enabled'].clicked()
            c['wardrobe-category'].set_active_id('eyes')
            c['wardrobe-dual-enabled'].clicked()
            return True

        def save(c, commit, widgets):
            commit.clicked()
            return True

        self.assertTrue(self.exercise([enable, save]))
        saved = json.loads(self.saved.read_text())
        self.assertEqual(saved['heterochromia'], {'enabled': True, 'left': 3, 'right': 5})
        self.assertEqual(saved['hairGradient'], {'enabled': True, 'from': 2, 'to': 0,
                                                'direction': 'vertical'})

    def test_dual_eyes_and_pupils_edit_independently(self):
        path = self.root / 'data/character_catalog.json'
        catalog = json.loads(path.read_text())
        catalog['palettes'].extend({'name': str(i), 'color': f'#{i:06x}'} for i in range(2, 9))
        for key, item in [('eyes', 'l51'), ('pupil', 'dot')]:
            catalog['groups'].append({'key': key, 'name': key, 'ids': [item]})
            catalog['items'].append({'id': item, 'category': key, 'sprites': [item]})
            catalog['sprites'].append(dict(catalog['sprites'][0], id=item, itemId=item, baseLum=100))
            self.initial['selected'][key] = item
        self.initial['itemColors'] = {'dot': 2}
        self.trial.write_text(json.dumps(self.initial))
        path.write_text(json.dumps(catalog))

        def eyes(controls, commit, widgets):
            controls['wardrobe-category'].set_active_id('eyes')
            controls['wardrobe-dual-enabled'].clicked()
            colors = controls['wardrobe-color'].get_children()
            self.assertFalse(colors[0].get_sensitive())
            self.assertTrue(colors[7].get_active())
            colors[3].clicked()
            controls['wardrobe-dual-side'].clicked()
            self.assertTrue(colors[5].get_active())
            colors[4].clicked()
            return True

        def pupil(controls, commit, widgets):
            controls['wardrobe-category'].set_active_id('pupil')
            colors = controls['wardrobe-color'].get_children()
            self.assertTrue(colors[2].get_active())
            controls['wardrobe-dual-enabled'].clicked()
            colors[6].clicked()
            return True

        def close(controls, commit, widgets):
            commit.clicked()
            return True

        self.assertTrue(self.exercise([eyes, pupil, close]))
        saved = json.loads(self.saved.read_text())
        self.assertEqual(saved['heterochromia'], {'enabled': True, 'left': 3, 'right': 4})
        self.assertEqual(saved['pupilHeterochromia'], {'enabled': True, 'left': 7, 'right': 6})
        self.assertEqual(saved['itemColors'], {'dot': 2})

    def test_eye_white_switch_syncs_with_tiles_and_keeps_dye(self):
        path = self.root / 'data/character_catalog.json'
        catalog = json.loads(path.read_text())
        white = 'p52_062'
        catalog['groups'].append(dict(key='eyeWhite', name='White', ids=[white], optional=True))
        catalog['items'].append(dict(id=white, category='eyeWhite', sprites=['sample']))
        path.write_text(json.dumps(catalog))
        self.initial['colors']['eyeWhite'] = '#3377cc'
        self.trial.write_text(json.dumps(self.initial))

        def enable(c, commit, widgets):
            toggle = c['wardrobe-eye-white']
            self.assertFalse(toggle.get_visible())
            c['wardrobe-category'].set_active_id('eyeWhite')
            self.assertTrue(toggle.get_visible())
            self.assertFalse(toggle.get_active())
            toggle.clicked()
            return True

        def remove(c, commit, widgets):
            empty, white_tile = (t.get_child() for t in c['wardrobe-part'].get_children())
            self.assertTrue(white_tile.get_active())
            empty.clicked()
            return True

        def restore(c, commit, widgets):
            self.assertFalse(c['wardrobe-eye-white'].get_active())
            c['wardrobe-part'].get_children()[1].get_child().clicked()
            return True

        def save(c, commit, widgets):
            self.assertTrue(c['wardrobe-eye-white'].get_active())
            commit.clicked()
            return True

        self.assertTrue(self.exercise([enable, remove, restore, save]))
        saved = json.loads(self.saved.read_text())
        self.assertEqual(saved['selected']['eyeWhite'], white)
        self.assertEqual(saved['colors']['eyeWhite'], '#3377cc')

    def test_fang_toggle_keeps_selected_mouth(self):
        path = self.root / 'data/character_catalog.json'
        catalog = json.loads(path.read_text())
        ids = ['l56', 'p52_069']
        catalog['groups'].append(dict(key='mouth', name='Mouth', ids=ids))
        for key in ids:
            catalog['items'].append(dict(id=key, category='mouth', sprites=[key]))
            catalog['sprites'].append(dict(catalog['sprites'][0], id=key, itemId=key))
        path.write_text(json.dumps(catalog))
        self.initial['selected']['mouth'] = 'l56'
        self.trial.write_text(json.dumps(self.initial))

        def toggle(controls, commit, widgets):
            button = controls['wardrobe-fang']
            self.assertFalse(button.get_visible())
            controls['wardrobe-category'].set_active_id('mouth')
            self.assertTrue(button.get_visible())
            button.clicked()
            return True

        def save(controls, commit, widgets):
            self.assertTrue(controls['wardrobe-fang'].get_active())
            commit.clicked()
            return True

        self.assertTrue(self.exercise([toggle, save]))
        saved = json.loads(self.saved.read_text())
        self.assertTrue(saved['fangEnabled'])
        self.assertEqual(saved['selected']['mouth'], 'l56')

    def test_replacing_hair_reconciles_saved_order_with_panel_closed(self):
        path = self.root / 'data/character_catalog.json'
        catalog = json.loads(path.read_text())
        catalog['skinIds'] = ['body', 'base']
        catalog['groups'][0]['ids'].append('braid')
        for key, order in [('body', 3), ('base', 0), ('braid', 2)]:
            category = 'front' if key == 'braid' else 'skin'
            catalog['items'].append(dict(id=key, category=category, sprites=[key]))
            catalog['sprites'].append(dict(catalog['sprites'][0], id=key, itemId=key, order=order))
        path.write_text(json.dumps(catalog))
        self.initial['layerOrder'] = ['body', 'hair', 'base']
        self.trial.write_text(json.dumps(self.initial))

        def replace(c, commit, widgets):
            self.assertFalse(c['wardrobe-layers'].get_expanded())
            c['wardrobe-part'].get_children()[2].get_child().clicked()
            return True

        def save(c, commit, widgets):
            commit.clicked()
            return True

        self.assertTrue(self.exercise([replace, save]))
        saved = json.loads(self.saved.read_text())
        self.assertEqual(saved['selected']['front'], 'braid')
        self.assertEqual(saved['layerOrder'], ['braid', 'body', 'base'])

    def test_layer_list_reused_after_dye_and_reopen(self):
        def expand(c, commit, widgets):
            c['wardrobe-layers'].set_expanded(True)
            self.assertEqual(c['wardrobe-layer'].get_active_id(), 'hair')
            c['wardrobe-color'].get_children()[1].clicked()
            return True

        def reopen(c, commit, widgets):
            c['wardrobe-layers'].set_expanded(False)
            c['wardrobe-layers'].set_expanded(True)
            self.assertEqual(c['wardrobe-layer'].get_active_id(), 'hair')
            commit.clicked()
            return True

        with patch.object(wardrobe, 'ordered_layer_ids', wraps=wardrobe.ordered_layer_ids) as order:
            self.assertTrue(self.exercise([expand, reopen]))
            self.assertEqual(order.call_count, 1)

    def test_narrow_layer_panel_with_long_label_and_single_item(self):
        path = self.root / 'data/character_catalog.json'
        catalog = json.loads(path.read_text())
        catalog['items'][0]['name'] = '很长的图层名称' * 30
        path.write_text(json.dumps(catalog))

        def expand(c, commit, widgets):
            c['wardrobe-layers'].set_expanded(True)
            self.resize_for_test(commit.get_toplevel(), 570, 610)
            return True

        def check(c, commit, widgets):
            window = commit.get_toplevel()
            if self.resize_pending(window, 570, 610):
                return False
            self.assertLessEqual(window.get_size()[0], 570)
            self.assertTrue(c['wardrobe-layer'].get_mapped())
            self.assertEqual(c['wardrobe-layer'].get_tooltip_text(), catalog['items'][0]['name'])
            self.assertEqual(c['wardrobe-layer'].get_active_id(), 'hair')
            for action in ('up', 'down', 'top', 'bottom', 'reset'):
                button = c['wardrobe-layer-' + action]
                self.assertTrue(button.get_mapped())
                self.assertFalse(button.get_sensitive(), action)
            commit.clicked()
            return True

        self.assertFalse(self.exercise([expand, check]))

    def test_layer_drag_commits_once_on_release(self):
        path = self.root / 'data/character_catalog.json'
        catalog = json.loads(path.read_text())
        catalog['skinIds'] = ['body', 'base']
        for key, order in [('body', 0), ('base', -1)]:
            catalog['items'].append(dict(id=key, category='skin', sprites=[key]))
            catalog['sprites'].append(dict(catalog['sprites'][0], id=key, itemId=key, order=order))
        path.write_text(json.dumps(catalog))

        def start(c, commit, widgets):
            c['wardrobe-layers'].set_expanded(True)
            c['wardrobe-layer-drag'].set_active(True)
            return True

        def drag(c, commit, widgets):
            panel = c['wardrobe-layer-drag'].get_popover()
            view = panel.get_child().get_child()
            if not view.get_mapped():
                return False
            self.assertTrue(view.get_reorderable())
            model = view.get_model()
            self.assertEqual([row[1] for row in model], ['hair', 'body', 'base'])
            # A cancelled drag still emits drag-end. Never commit its tentative order.
            model.reorder([2, 0, 1])
            view.emit('drag-failed', None, self.Gtk.DragResult.USER_CANCELLED)
            view.emit('drag-end', None)
            self.assertEqual([row[1] for row in model], ['hair', 'body', 'base'])
            self.assertFalse(c['wardrobe-layer-reset'].get_sensitive())
            model.reorder([1, 2, 0])
            self.assertEqual(c['wardrobe-layer'].get_active(), 0)
            view.emit('drag-end', None)
            view.emit('drag-end', None)
            panel.popdown()
            return True

        def save(c, commit, widgets):
            self.assertEqual(c['wardrobe-layer'].get_active(), 2)
            commit.clicked()
            return True

        with patch.object(wardrobe, 'push_undo_snapshot', wraps=wardrobe.push_undo_snapshot) as undo:
            self.assertTrue(self.exercise([start, drag, save]))
            self.assertEqual(undo.call_count, 1)
        self.assertEqual(json.loads(self.saved.read_text())['layerOrder'], ['hair', 'base', 'body'])

    def test_layer_controls_reset_undo_save(self):
        path = self.root / 'data/character_catalog.json'
        catalog = json.loads(path.read_text())
        catalog['skinIds'] = ['body', 'base']
        for key, order in [('body', 0), ('base', -1)]:
            catalog['items'].append(dict(id=key, category='skin', sprites=[key]))
            catalog['sprites'].append(dict(catalog['sprites'][0], id=key, itemId=key, order=order))
        path.write_text(json.dumps(catalog))

        def start(c, commit, widgets):
            c['wardrobe-layers'].set_expanded(True)
            self.assertEqual(c['wardrobe-layer'].get_active_id(), 'hair')
            return True

        def step(action, expected):
            def move(c, commit, widgets):
                self.assertEqual([row[1] for row in c['wardrobe-layer'].get_model()], expected.split())
                self.assertEqual(c['wardrobe-layer'].get_active_id(), 'hair')
                index = expected.split().index('hair')
                for direction in ('up', 'top'):
                    self.assertEqual(c['wardrobe-layer-' + direction].get_sensitive(), index > 0)
                for direction in ('down', 'bottom'):
                    self.assertEqual(c['wardrobe-layer-' + direction].get_sensitive(), index < 2)
                c['wardrobe-layer-' + action].clicked()
                return True
            return move

        def undo(c, commit, widgets):
            self.assertFalse(c['wardrobe-layer-reset'].get_sensitive())
            c['wardrobe-undo'].clicked()
            return True

        def save(c, commit, widgets):
            commit.clicked()
            return True

        self.assertTrue(self.exercise([start, step('down', 'hair body base'), step('up', 'body hair base'),
                                       step('bottom', 'hair body base'), step('top', 'body base hair'),
                                       step('bottom', 'hair body base'), step('reset', 'body base hair'),
                                       undo, save]))
        self.assertEqual(json.loads(self.saved.read_text())['layerOrder'], ['hair', 'base', 'body'])

    def test_paired_tail_toggles_undo_and_save(self):
        path = self.root / 'data/character_catalog.json'
        catalog = json.loads(path.read_text())
        catalog['groups'].append({'key': 'ponytail', 'name': 'Tail', 'ids': ['copy']})
        catalog['items'].append(dict(id='copy', category='ponytail', sourceTemplate='l10', sprites=['tail']))
        catalog['sprites'].append(dict(catalog['sprites'][0], id='tail', itemId='copy', order=2))
        path.write_text(json.dumps(catalog))
        self.initial['selected']['ponytail'] = 'copy'
        self.trial.write_text(json.dumps(self.initial))

        def select(controls, commit, widgets):
            left = controls['wardrobe-ponytail-left']
            self.assertFalse(left.get_visible())
            controls['wardrobe-category'].set_active_id('ponytail')
            self.assertTrue(left.get_visible() and left.get_active())
            left.clicked()
            return True

        def hide(controls, commit, widgets):
            controls['wardrobe-ponytail-right'].clicked()
            return True

        def undo(controls, commit, widgets):
            controls['wardrobe-undo'].clicked()
            return True

        def close(controls, commit, widgets):
            self.assertFalse(controls['wardrobe-ponytail-left'].get_active())
            self.assertTrue(controls['wardrobe-ponytail-right'].get_active())
            commit.clicked()
            return True

        self.assertTrue(self.exercise([select, hide, undo, close]))
        self.assertEqual(json.loads(self.saved.read_text())['ponytailSides'],
                         {'copy': {'left': False, 'right': True}})

    def test_side_hair_manual_dye_unlinks_in_one_undo_step(self):
        path = self.root / 'data/character_catalog.json'
        catalog = json.loads(path.read_text())
        catalog['groups'].append({'key': 'sideHair', 'name': 'Side', 'ids': ['lock']})
        catalog['items'].append({'id': 'lock', 'category': 'sideHair', 'sprites': ['lock']})
        catalog['sprites'].append(dict(catalog['sprites'][0], id='lock', itemId='lock', order=2))
        path.write_text(json.dumps(catalog))
        self.initial['selected']['sideHair'] = ['lock']
        self.initial['colors']['front'] = 1
        self.trial.write_text(json.dumps(self.initial))

        def link(controls, commit, widgets):
            button = controls['wardrobe-link-side-hair']
            self.assertFalse(button.get_visible())
            controls['wardrobe-category'].set_active_id('sideHair')
            self.assertTrue(button.get_visible())
            button.clicked()
            return True

        def dye(controls, commit, widgets):
            colors = controls['wardrobe-color'].get_children()
            self.assertTrue(colors[1].get_active())
            colors[0].clicked()
            self.assertFalse(controls['wardrobe-link-side-hair'].get_active())
            return True

        def undo(controls, commit, widgets):
            controls['wardrobe-undo'].clicked()
            return True

        def close(controls, commit, widgets):
            self.assertTrue(controls['wardrobe-link-side-hair'].get_active())
            self.assertTrue(controls['wardrobe-color'].get_children()[1].get_active())
            commit.clicked()
            return True

        self.assertTrue(self.exercise([link, dye, undo, close]))
        saved = json.loads(self.saved.read_text())
        self.assertTrue(saved['sideHairFollowsFront'])
        self.assertNotIn('lock', saved.get('itemColors', {}))

    def test_gradient_swap_uses_displayed_fallback_not_invalid_saved_index(self):
        path = self.root / 'data/character_catalog.json'
        catalog = json.loads(path.read_text())
        catalog['palettes'].extend(dict(name=str(i), color=f'#{i:06x}') for i in range(2, 32))
        path.write_text(json.dumps(catalog))
        self.initial['hairGradient'] = {'enabled': True, 'from': '1e0', 'to': 999,
                                        'direction': 'tips'}
        self.trial.write_text(json.dumps(self.initial))

        def swap(c, commit, widgets):
            c['wardrobe-gradient-swap'].clicked()
            return True

        def save(c, commit, widgets):
            active = next(b for b in c['wardrobe-color'].get_children() if b.get_active())
            self.assertEqual(active.get_tooltip_text(), '28')
            commit.clicked()
            return True

        self.assertTrue(self.exercise([swap, save]))
        self.assertEqual(json.loads(self.saved.read_text())['hairGradient'],
                         {'enabled': True, 'from': 28, 'to': 1, 'direction': 'tips'})

    def test_gradient_controls_swap_undo_and_save(self):
        def enable(controls, commit, widgets):
            controls['wardrobe-gradient-enabled'].clicked()
            return True

        def edit(controls, commit, widgets):
            controls['wardrobe-gradient-stop'].clicked()
            controls['wardrobe-color'].get_children()[1].clicked()
            controls['wardrobe-gradient-swap'].clicked()
            controls['wardrobe-gradient-direction'].clicked()
            return True

        def undo(controls, commit, widgets):
            self.assertEqual(controls['wardrobe-gradient-direction'].get_label(), '水平')
            controls['wardrobe-undo'].clicked()
            return True

        def close(controls, commit, widgets):
            self.assertEqual(controls['wardrobe-gradient-direction'].get_label(), '垂直')
            self.assertTrue(controls['wardrobe-color'].get_children()[0].get_active())
            commit.clicked()
            return True

        self.assertTrue(self.exercise([enable, edit, undo, close]))
        saved = json.loads(self.saved.read_text())
        self.assertEqual(saved['hairGradient'], {'enabled': True, 'from': 1, 'to': 0,
                                                 'direction': 'vertical'})
        self.assertEqual(saved['colors'], self.initial['colors'])

    def test_favorite_colors_save_apply_cancel_and_delete(self):
        path = self.saved.with_name('wardrobe-favorites.json')
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(json.dumps(['#3377CC', False, '#3377cc', '#123456', '#abc']))

        def save(controls, commit, widgets):
            controls['wardrobe-save-color'].clicked()
            self.assertEqual(json.loads(path.read_text()), ['#123456', '#3377cc'])
            commit.clicked()
            return True

        def hold(controls, commit, widgets):
            buttons = controls['wardrobe-favorites'].get_children()
            self.assertEqual(len(buttons), 2)
            buttons[1].emit('pressed')
            return True

        def answer(response):
            def respond(controls, commit, widgets):
                dialog = next((w for w in self.Gtk.Window.list_toplevels()
                               if isinstance(w, self.Gtk.MessageDialog) and w.get_visible()), None)
                if dialog is None:
                    return False
                btn = controls['wardrobe-favorites'].get_children()[1]
                btn.emit('released')
                btn.clicked()
                dialog.response(response)
                return True
            return respond

        def apply(controls, commit, widgets):
            self.assertEqual(json.loads(path.read_text()), ['#123456', '#3377cc'])
            self.assertTrue(controls['wardrobe-color'].get_children()[-1].get_active())
            controls['wardrobe-favorites'].get_children()[1].clicked()
            return True

        def close(controls, commit, widgets):
            self.assertEqual(json.loads(path.read_text()), ['#123456'])
            self.assertTrue(controls['wardrobe-color'].get_children()[1].get_active())
            commit.clicked()
            return True

        self.assertFalse(self.exercise([save]))  # Favorites alone don't dirty the outfit.
        self.assertTrue(self.exercise([hold, answer(self.Gtk.ResponseType.CANCEL), apply,
                                       hold, answer(self.Gtk.ResponseType.OK), close], trial=False))
        self.assertEqual(json.loads(self.saved.read_text())['colors']['front'], '#3377cc')

    def open_rgb_editor(self, controls):
        controls['wardrobe-free-color'].clicked()
        dialog = next(w for w in self.Gtk.Window.list_toplevels()
                      if w.get_name() == 'wardrobe-rgb-dialog')
        grid = next(w for w in dialog.get_content_area().get_children() if isinstance(w, self.Gtk.Grid))
        return dialog, grid.get_child_at(1, 0), [grid.get_child_at(1, n) for n in range(1, 4)]

    def test_rgb_live_slider_and_flush_on_done(self):
        def slide(controls, commit, widgets):
            dialog, entry, scales = self.open_rgb_editor(controls)
            self.assertEqual(entry.get_text(), '#123456')
            entry.set_text('#oops')
            entry.emit('activate')
            self.assertEqual(entry.get_text(), '#123456')
            for scale, value in zip(scales, (255, 0, 170)):
                scale.set_value(value)
            self.assertEqual(entry.get_text(), '#ff00aa')
            return True

        def check_live(controls, commit, widgets):
            buttons = controls['wardrobe-color'].get_children()
            self.assertEqual(len(buttons), 3)
            if bytes(buttons[-1].get_image().get_pixbuf().get_pixels()[:3]).hex() != 'ff00aa':
                return False
            dialog = next(w for w in self.Gtk.Window.list_toplevels()
                          if w.get_name() == 'wardrobe-rgb-dialog')
            dialog.response(self.Gtk.ResponseType.APPLY)
            self.assertTrue(dialog.get_visible())
            self.assertEqual(json.loads(self.saved.with_name('wardrobe-favorites.json').read_text()), ['#ff00aa'])
            grid = next(w for w in dialog.get_content_area().get_children() if isinstance(w, self.Gtk.Grid))
            grid.get_child_at(1, 2).set_value(255)
            dialog.response(self.Gtk.ResponseType.OK)
            return True

        def close(controls, commit, widgets):
            commit.clicked()
            return True

        self.assertTrue(self.exercise([slide, check_live, close]))
        self.assertEqual(json.loads(self.saved.read_text())['colors']['front'], '#ffffaa')
        self.assertEqual(json.loads(self.saved.with_name('wardrobe-colors.json').read_text()),
                         ['#ff00aa', '#ffffaa'])

    def test_registered_colors_do_not_expand_swatch_strip(self):
        self.saved.parent.mkdir(parents=True, exist_ok=True)
        colors = [f'#{i:06x}' for i in range(1024)]
        self.saved.with_name('wardrobe-colors.json').write_text(json.dumps(colors))
        self.initial['colors']['front'] = 1025  # two base entries + last custom index
        self.trial.write_text(json.dumps(self.initial))

        def check(controls, commit, widgets):
            buttons = controls['wardrobe-color'].get_children()
            self.assertEqual(len(buttons), 3)
            self.assertTrue(buttons[-1].get_active())
            pixels = buttons[-1].get_image().get_pixbuf().get_pixels()
            self.assertEqual(bytes(pixels[:3]).hex(), '0003ff')
            commit.clicked()
            return True

        self.exercise([check])

    def test_free_rgb_collection_survives_reopen(self):
        def choose(controls, commit, widgets):
            dialog, entry, scales = self.open_rgb_editor(controls)
            entry.set_text('#336699')
            entry.emit('activate')
            self.assertEqual([s.get_value() for s in scales], [51, 102, 153])
            dialog.response(self.Gtk.ResponseType.OK)
            return True

        def close(controls, commit, widgets):
            buttons = controls['wardrobe-color'].get_children()
            self.assertEqual(len(buttons), 3)
            self.assertTrue(buttons[2].get_active())
            commit.clicked()
            return True

        self.assertTrue(self.exercise([choose, close]))
        self.assertEqual(json.loads(self.saved.read_text())['colors']['front'], '#336699')
        # Selecting the already active RGB must not dirty the outfit.
        self.assertFalse(self.exercise([choose, close], trial=False))
        self.assertEqual(json.loads(self.saved.with_name('wardrobe-colors.json').read_text()), ['#336699'])

    def test_stock_palette_expands_without_modifying_assets(self):
        path = self.root / 'data/character_catalog.json'
        catalog = json.loads(path.read_text())
        colors = ['', '#7fa5df', '#e994b4', '#76c4b6', '#d8b47b', '#a78bda',
                  '#fff5eb', '#455879', '#a58274']
        catalog['palettes'] = [{'name': str(i), 'color': c} for i, c in enumerate(colors)]
        catalog['groups'].append({'key': 'eyes', 'name': 'Eyes', 'ids': ['eye']})
        catalog['items'].append({'id': 'eye', 'category': 'eyes', 'sprites': ['sample']})
        path.write_text(json.dumps(catalog))

        def choose(controls, commit, widgets):
            swatches = controls['wardrobe-color'].get_children()
            self.assertEqual(len(swatches), 37)  # 32 base + 4 青莓来信 + custom slot
            self.assertTrue(swatches[-1].get_no_show_all())
            self.assertEqual([bytes(b.get_image().get_pixbuf().get_pixels()[:3]).hex()
                              for b in swatches[31:36]],
                             ['0b0c10', '839583', '8c9c8b', 'e1dce5', 'ede3f2'])
            category = controls['wardrobe-category']
            category.set_active_id('eyes')
            normal = controls['wardrobe-color'].get_children()
            priority = [0, 9, 10, 11, 12, 14, 15, 16, 17, 13, 18, 27, 30]
            self.assertEqual(swatches, [normal[i] for i in dict.fromkeys(priority + list(range(37)))])
            category.set_active_id('front')
            self.assertEqual(controls['wardrobe-color'].get_children(), swatches)
            swatches[35].clicked()
            return True

        def close(controls, commit, widgets):
            commit.clicked()
            return True

        self.assertTrue(self.exercise([choose, close]))
        self.assertEqual(json.loads(self.saved.read_text())['colors']['front'], '#ede3f2')
        self.assertEqual(json.loads(path.read_text()), catalog)

    def test_hold_moves_until_pointer_leaves(self):
        self.exercise_hold_move(False)

    def test_hold_stops_on_preview_failure_and_allows_retry(self):
        self.exercise_hold_move(True)

    def exercise_hold_move(self, fail):
        from gi.repository import Gdk
        path = self.root / 'data/character_catalog.json'
        catalog = json.loads(path.read_text())
        catalog['groups'].append({'key': 'headwear', 'name': 'Hat', 'ids': ['hat']})
        catalog['items'].append({'id': 'hat', 'category': 'headwear', 'sprites': ['hat']})
        catalog['sprites'].append(dict(catalog['sprites'][0], id='hat', itemId='hat', order=2))
        path.write_text(json.dumps(catalog))
        self.initial['selected']['headwear'] = 'hat'
        self.trial.write_text(json.dumps(self.initial))
        stopped = []

        def press(controls, commit, widgets):
            controls['wardrobe-category'].set_active_id('headwear')
            controls['wardrobe-position-toggle'].set_active(True)
            button = controls['wardrobe-move-right']
            if not button.get_mapped():
                return False
            event = Gdk.Event.new(Gdk.EventType.BUTTON_PRESS)
            event.button.button = 1
            event.button.window = button.get_window()
            button.emit('button-press-event', event)
            return True

        def leave(controls, commit, widgets):
            button = controls['wardrobe-move-right']
            label = button.get_parent().get_children()[0]
            if label.get_text() != '位置 (20, 0)':
                return False
            event = Gdk.Event.new(Gdk.EventType.LEAVE_NOTIFY)
            event.crossing.window = button.get_window()
            button.emit('leave-notify-event', event)
            stopped.append(time.monotonic())
            return True

        def close(controls, commit, widgets):
            if time.monotonic() - stopped[0] < 0.2 or not commit.get_sensitive():
                return False
            commit.clicked()
            return True

        prepare = wardrobe.prepare_preview_rig
        failures = []

        def reject_move(root, catalog, appearance, **kwargs):
            offset = appearance.get('headwearOffsets', {}).get('hat', {})
            if offset.get('x') and not failures:
                failures.append(offset['x'])
                # A second hold tick must not cancel the first failed result.
                time.sleep(.15)
                raise OSError('move unavailable')
            return prepare(root, catalog, appearance, **kwargs)

        def failed(controls, commit, widgets):
            if commit.get_label() != '重试预览':
                return False
            stopped.append(time.monotonic())
            return True

        def resume(controls, commit, widgets):
            if time.monotonic() - stopped[0] < 0.25:
                return False
            self.assertEqual(commit.get_label(), '重试预览')
            self.assertEqual(failures, [10])
            controls['wardrobe-move-right'].clicked()
            return True

        if fail:
            with patch.object(wardrobe, 'prepare_preview_rig', reject_move):
                self.assertTrue(self.exercise([press, failed, resume, close], wait_ready=False))
        else:
            self.assertTrue(self.exercise([press, leave, close], wait_ready=False))
        self.assertEqual(json.loads(self.saved.read_text())['headwearOffsets']['hat']['x'], 20)

    def test_accessory_swatches_override_category_and_undo(self):
        path = self.root / 'data/character_catalog.json'
        catalog = json.loads(path.read_text())
        catalog['groups'].append({'key': 'headwear', 'name': 'Hat', 'ids': ['hat']})
        catalog['items'].append({'id': 'hat', 'category': 'headwear', 'sprites': ['hat']})
        catalog['sprites'].append(dict(catalog['sprites'][0], id='hat', itemId='hat',
                                       baseLum=200, order=2))
        path.write_text(json.dumps(catalog))
        self.initial['selected']['headwear'] = 'hat'
        self.initial['colors']['headwear'] = '#3377cc'
        self.initial['itemColors'] = {'hat': 0}
        self.trial.write_text(json.dumps(self.initial))

        def dye(controls, commit, widgets):
            controls['wardrobe-category'].set_active_id('headwear')
            original, blue, _ = controls['wardrobe-color'].get_children()
            self.assertTrue(original.get_active())
            blue.clicked()
            return True

        def undo(controls, commit, widgets):
            self.assertTrue(controls['wardrobe-color'].get_children()[1].get_active())
            controls['wardrobe-undo'].clicked()
            return True

        def close(controls, commit, widgets):
            commit.clicked()
            return True

        self.assertTrue(self.exercise([dye, undo, dye, close]))
        saved = json.loads(self.saved.read_text())
        self.assertEqual(saved['itemColors'], {'hat': 1})
        self.assertEqual(saved['colors'], self.initial['colors'])

    def test_skin_link_tracks_focused_ears_and_undo(self):
        path = self.root / 'data/character_catalog.json'
        catalog = json.loads(path.read_text())
        for key, ids in [('ears', ['pig', 'cat']), ('humanEars', ['elf'])]:
            catalog['groups'].append(dict(key=key, name=key, ids=ids))
            for name in ids:
                catalog['items'].append(dict(id=name, category=key, sprites=[name], skinLinked=name != 'cat'))
                catalog['sprites'].append(dict(catalog['sprites'][0], id=name, itemId=name))
        path.write_text(json.dumps(catalog))
        self.initial['selected'].update(ears=['pig', 'cat'], humanEars='elf')
        self.initial['skinTone'] = 1
        self.trial.write_text(json.dumps(self.initial))

        def toggle(controls, commit, widgets):
            link = controls['wardrobe-link-skin']
            controls['wardrobe-category'].set_active_id('humanEars')
            self.assertFalse(link.get_visible())
            self.assertFalse(controls['wardrobe-color'].is_sensitive())
            self.assertTrue(controls['wardrobe-skin'].is_sensitive())
            self.assertEqual(controls['wardrobe-dye-caption'].get_text(), '随肤色一起变化')
            controls['wardrobe-color'].get_children()[1].clicked()
            controls['wardrobe-category'].set_active_id('ears')
            focus = controls['wardrobe-accessory']
            focus.set_active_id('cat')
            self.assertFalse(link.get_visible())
            self.assertTrue(controls['wardrobe-color'].is_sensitive())
            focus.set_active_id('pig')
            self.assertTrue(link.get_visible() and link.get_active())
            self.assertFalse(controls['wardrobe-color'].is_sensitive())
            self.assertTrue(controls['wardrobe-skin'].is_sensitive())
            controls['wardrobe-color'].get_children()[1].clicked()
            link.clicked()
            self.assertFalse(link.get_active())
            self.assertTrue(controls['wardrobe-color'].is_sensitive())
            return True

        def undo(controls, commit, widgets):
            if not controls['wardrobe-undo'].get_sensitive():
                return False
            controls['wardrobe-undo'].clicked()
            return True

        def close(controls, commit, widgets):
            commit.clicked()
            return True

        self.assertTrue(self.exercise([toggle, undo, toggle, close]))
        saved = json.loads(self.saved.read_text())
        self.assertEqual(saved['skinLinks'], {'pig': False})
        self.assertNotIn('pig', saved.get('itemColors', {}))
        self.assertEqual(saved['colors'], self.initial['colors'])

    def test_missing_accessory_keeps_other_stack_targets_reachable(self):
        self.check_unavailable_accessory('retired')

    def test_wrong_category_accessory_cannot_recolor_stack(self):
        self.check_unavailable_accessory('hair', 'faceAcc')

    def check_unavailable_accessory(self, unavailable, key='headwear'):
        path = self.root / 'data/character_catalog.json'
        catalog = json.loads(path.read_text())
        catalog['groups'].append(dict(key=key, name='Hat', ids=['hat']))
        catalog['items'].append(dict(id='hat', category=key, label='Hat', sprites=['hat']))
        catalog['sprites'].append(dict(catalog['sprites'][0], id='hat', itemId='hat', order=2))
        path.write_text(json.dumps(catalog))
        self.initial['selected'][key] = [unavailable, 'hat']
        self.trial.write_text(json.dumps(self.initial))

        def select(c, commit, widgets):
            c['wardrobe-category'].set_active_id(key)
            targets = c['wardrobe-accessory']
            toggle = c['wardrobe-position-toggle']
            self.assertTrue(targets.set_active_id('hat'), list(row[1] for row in targets.get_model()))
            self.assertTrue(toggle.get_mapped())
            toggle.clicked()
            self.assertTrue(c['wardrobe-move-right'].get_mapped())
            self.assertTrue(targets.set_active_id(unavailable))
            self.assertTrue(targets.get_mapped())
            self.assertFalse(toggle.get_mapped())
            self.assertFalse(c['wardrobe-move-right'].get_mapped())
            self.assertFalse(toggle.get_active())
            for name in ('wardrobe-color', 'wardrobe-free-color', 'wardrobe-favorites'):
                self.assertFalse(c[name].is_sensitive())
            self.assertTrue(c['wardrobe-skin'].is_sensitive())
            c['wardrobe-color'].get_children()[1].clicked()
            self.assertFalse(c['wardrobe-undo'].get_sensitive())
            self.assertTrue(targets.set_active_id('hat'))
            self.assertTrue(c['wardrobe-color'].is_sensitive())
            self.assertTrue(c['wardrobe-free-color'].is_sensitive())
            self.assertTrue(toggle.get_mapped())
            self.assertFalse(toggle.get_active())
            commit.get_toplevel().destroy()
            return True

        self.exercise([select])

    def test_fixed_accessory_can_move_without_recoloring_its_stack(self):
        path = self.root / 'data/character_catalog.json'
        catalog = json.loads(path.read_text())
        catalog['groups'].append(dict(key='headwear', name='Hat', ids=['pin', 'hat']))
        for order, name in enumerate(('pin', 'hat'), 2):
            catalog['items'].append(dict(id=name, category='headwear', label=name,
                                         sprites=[name], fixedColor=name == 'pin'))
            catalog['sprites'].append(dict(catalog['sprites'][0], id=name, itemId=name, order=order))
        path.write_text(json.dumps(catalog))
        self.initial['selected']['headwear'] = ['pin', 'hat']
        self.trial.write_text(json.dumps(self.initial))

        def edit(c, commit, widgets):
            c['wardrobe-category'].set_active_id('headwear')
            targets = c['wardrobe-accessory']
            self.assertTrue(targets.set_active_id('pin'))
            c['wardrobe-color'].get_children()[1].clicked()
            self.assertFalse(c['wardrobe-color'].is_sensitive())
            self.assertFalse(c['wardrobe-free-color'].is_sensitive())
            self.assertEqual(c['wardrobe-dye-caption'].get_text(), '固定颜色')
            c['wardrobe-position-toggle'].clicked()
            c['wardrobe-move-right'].clicked()
            self.assertTrue(targets.set_active_id('hat'))
            self.assertTrue(c['wardrobe-color'].is_sensitive())
            c['wardrobe-color'].get_children()[1].clicked()
            commit.clicked()
            return True

        self.assertTrue(self.exercise([edit]))
        saved = json.loads(self.saved.read_text())
        self.assertEqual(saved['colors'], self.initial['colors'])
        self.assertEqual(saved['itemColors'], {'hat': 1})
        self.assertEqual(saved['headwearOffsets']['pin']['x'], 10)

    def test_stacked_accessories_can_be_toggled_and_individually_dyed(self):
        path = self.root / 'data/character_catalog.json'
        catalog = json.loads(path.read_text())
        catalog['groups'].append({'key': 'headwear', 'name': 'Hat',
                                  'ids': ['hat', 'bow']})
        catalog['items'].extend([
            {'id': 'hat', 'category': 'headwear', 'label': 'Hat', 'sprites': ['hat']},
            {'id': 'bow', 'category': 'headwear', 'label': 'Bow', 'sprites': ['bow']},
        ])
        catalog['sprites'].extend([
            dict(catalog['sprites'][0], id='hat', itemId='hat', order=2),
            dict(catalog['sprites'][0], id='bow', itemId='bow', order=3),
        ])
        path.write_text(json.dumps(catalog))
        self.initial['selected']['headwear'] = ['hat']
        self.initial['itemColors'] = {'hat': 0}
        self.trial.write_text(json.dumps(self.initial))

        def stack_and_dye(controls, commit, widgets):
            controls['wardrobe-category'].set_active_id('headwear')
            bow = next(child.get_child() for child in controls['wardrobe-part'].get_children()
                       if child.get_child().get_accessible().get_name() == 'Bow')
            bow.clicked()
            self.assertEqual(controls['wardrobe-accessory'].get_active_id(), 'bow')
            model = controls['wardrobe-accessory'].get_model()
            self.assertEqual(len(model), 2)
            changes = []
            for signal in ('row-deleted', 'row-inserted'):
                model.connect(signal, lambda *args, event=signal: changes.append(event))
            caption = controls['wardrobe-dye-caption']
            self.assertEqual(caption.get_text(), 'Bow的颜色')
            self.assertEqual(controls['wardrobe-color'].get_accessible().get_name(), 'Bow的颜色')
            toggle = controls['wardrobe-position-toggle']
            self.assertTrue(toggle.get_mapped())
            self.assertFalse(controls['wardrobe-move-right'].get_mapped())
            toggle.clicked()
            self.assertTrue(controls['wardrobe-move-right'].get_mapped())
            controls['wardrobe-move-right'].clicked()
            controls['wardrobe-move-up'].clicked()
            controls['wardrobe-flip'].clicked()
            controls['wardrobe-rotation'].set_value(45)
            controls['wardrobe-accessory'].set_active_id('hat')
            self.assertTrue(toggle.get_active())
            self.assertEqual(caption.get_text(), 'Hat的颜色')
            self.assertEqual(caption.get_tooltip_text(), 'Hat的颜色')
            self.assertFalse(controls['wardrobe-flip'].get_active())
            self.assertEqual(controls['wardrobe-rotation'].get_value(), 0)
            controls['wardrobe-move-left'].clicked()
            controls['wardrobe-move-reset'].clicked()
            self.assertEqual(len(changes), 0)
            controls['wardrobe-category'].set_active(0)
            self.assertEqual(len(model), 0)
            self.assertFalse(toggle.get_active())
            self.assertEqual(caption.get_text(), '染色')
            self.assertIsNone(caption.get_tooltip_text())
            controls['wardrobe-category'].set_active_id('headwear')
            self.assertEqual(len(model), 2)
            self.assertFalse(controls['wardrobe-move-right'].get_mapped())
            controls['wardrobe-accessory'].set_active_id('hat')
            controls['wardrobe-color'].get_children()[1].clicked()
            return True

        def undo(controls, commit, widgets):
            controls['wardrobe-undo'].clicked()
            return True

        def redo(controls, commit, widgets):
            controls['wardrobe-category'].set_active_id('headwear')
            controls['wardrobe-color'].get_children()[1].clicked()
            commit.clicked()
            return True

        with patch.object(wardrobe, 'wearable_ids', wraps=wardrobe.wearable_ids) as scan:
            self.assertTrue(self.exercise([stack_and_dye, undo, redo]))
        self.assertEqual(sum(call.args[0]['key'] == 'headwear' for call in scan.call_args_list), 1)
        saved = json.loads(self.saved.read_text())
        self.assertEqual(saved['selected']['headwear'], ['hat', 'bow'])
        self.assertEqual(saved['itemColors']['hat'], 1)
        self.assertEqual(saved['headwearOffsets'], {'bow': {'x': 10, 'y': -10, 'flip': True, 'rotation': 45}})

    def test_clear_action_is_undoable_and_preserves_preset_slots(self):
        catalog_path = self.root / 'data/character_catalog.json'
        catalog = json.loads(catalog_path.read_text())
        added_groups = [
            ('back', 'Back', ['back-default', 'back-alt']),
            ('dress', 'Dress', ['dress-a']), ('topAcc', 'Accessory', ['pin-a']),
            ('eyes', 'Eyes', ['l51', 'eyes-alt']), ('mouth', 'Mouth', ['l58', 'mouth-alt']),
            ('headwear', 'Headwear', ['hat-a']),
        ]
        catalog['groups'].extend({'key': key, 'name': name, 'ids': ids}
                                 for key, name, ids in added_groups)
        catalog_path.write_text(json.dumps(catalog))
        self.initial = {
            'name': 'Test',
            'selected': {'front': 'hair', 'back': 'back-alt', 'dress': 'dress-a',
                         'topAcc': 'pin-a', 'eyes': 'eyes-alt', 'mouth': 'mouth-alt',
                         'headwear': 'hat-a'},
            'colors': {'front': '#3377cc', 'back': '#3377cc', 'dress': '#3377cc',
                       'topAcc': '#3377cc', 'eyes': '#3377cc', 'mouth': '#3377cc',
                       'headwear': '#3377cc'},
        }
        self.trial.write_text(json.dumps(self.initial))
        self.saved.parent.mkdir(parents=True, exist_ok=True)
        self.saved.write_text(json.dumps({'selected': self.initial['selected'],
                                          'colors': self.initial['colors']}))
        slots_path = self.saved.with_name('wardrobe-presets.json')
        slots_path.parent.mkdir(parents=True, exist_ok=True)
        slots_payload = json.dumps([{'name': 'Test', 'selected': {'front': 'hair'}, 'colors': {}}])
        slots_path.write_text(slots_payload)
        phase = 0

        def clear_and_undo(controls, commit, widgets):
            nonlocal phase
            undo = controls['wardrobe-undo']
            combo = controls['wardrobe-preset']
            color_buttons = controls['wardrobe-color'].get_children()
            if phase == 0:
                controls['wardrobe-clear'].clicked()
                phase = 1
                return False
            if phase == 1:
                if not undo.get_sensitive():
                    return False
                self.assertTrue(color_buttons[0].get_active())
                undo.clicked()
                phase = 2
                return False
            if phase == 2:
                if undo.get_sensitive():
                    return False
                self.assertTrue(color_buttons[1].get_active())
                self.assertEqual(combo.get_active(), 0)
                self.assertEqual(slots_path.read_text(), slots_payload)
                commit.clicked()
                return True

        self.assertFalse(self.exercise([clear_and_undo]))
        saved = json.loads(self.saved.read_text())
        self.assertEqual(saved['selected'], self.initial['selected'])
        self.assertEqual(saved['colors'], self.initial['colors'])
        self.assertEqual(slots_path.read_text(), slots_payload)

    def test_preset_match_on_dye_and_stable_management_target(self):
        path = self.root / 'data/character_catalog.json'
        catalog = json.loads(path.read_text())
        blue = dict(self.initial['colors'], front='#3377cc')
        catalog['presets'].append(dict(self.initial, name='Blue', colors=blue))
        path.write_text(json.dumps(catalog))

        def match(c, commit, widgets):
            self.assertEqual(c['wardrobe-preset'].get_active(), 1)
            c['wardrobe-color'].get_children()[1].clicked()
            return True

        def change(c, commit, widgets):
            self.assertEqual(c['wardrobe-preset'].get_active(), 2)
            c['wardrobe-preset-manage'].set_active(True)
            c['wardrobe-color'].get_children()[0].clicked()
            return True

        def finish(c, commit, widgets):
            self.assertEqual(c['wardrobe-preset'].get_active(), 2)
            self.assertTrue(c['wardrobe-preset-save'].get_sensitive())
            c['wardrobe-preset-manage'].set_active(False)
            self.assertEqual(c['wardrobe-preset'].get_active(), 0)
            commit.clicked()
            return True

        self.assertTrue(self.exercise([match, change, finish]))

    def test_preset_management_targets_slot_without_trying_it_on(self):
        slots = self.saved.with_name('wardrobe-presets.json')

        def edit(c, commit, widgets):
            c['wardrobe-color'].get_children()[1].clicked()
            return True

        def target(c, commit, widgets):
            c['wardrobe-preset-manage'].set_active(True)
            c['wardrobe-preset'].set_active(1)
            return True

        def store(c, commit, widgets):
            self.assertTrue(c['wardrobe-color'].get_children()[1].get_active())
            c['wardrobe-preset-save'].clicked()
            saved = json.loads(slots.read_text())[0]
            self.assertEqual(saved['name'], 'Test')
            self.assertEqual(saved['colors']['front'], '#3377cc')
            c['wardrobe-preset-reset'].clicked()
            c['wardrobe-preset-manage'].set_active(False)
            self.assertEqual(c['wardrobe-preset'].get_active(), 0)
            self.assertTrue(c['wardrobe-color'].get_children()[1].get_active())
            c['wardrobe-preset'].set_active(1)
            return True

        def finish(c, commit, widgets):
            self.assertFalse(c['wardrobe-color'].get_children()[1].get_active())
            commit.clicked()
            return True

        self.exercise([edit, target, store, finish])

    def test_user_preset_slots_save_rename_and_reset(self):
        slots_path = self.saved.with_name('wardrobe-presets.json')
        phase = 0

        def manage_slot(controls, commit, widgets):
            nonlocal phase
            combo = controls['wardrobe-preset']
            if phase == 0:
                save_slot = controls['wardrobe-preset-save']
                self.assertFalse(save_slot.get_mapped())
                controls['wardrobe-preset-manage'].set_active(True)
                combo.set_active(0)
                self.assertFalse(save_slot.get_sensitive())
                self.assertIsNone(save_slot.get_tooltip_text())
                combo.set_active(1)
                phase = 1
                return False
            if phase == 1:
                if not commit.get_sensitive():
                    return False
                self.assertTrue(controls['wardrobe-preset-save'].get_mapped())
                self.assertEqual(controls['wardrobe-preset-save'].get_accessible().get_name(),
                                 '保存当前搭配到Test')
                controls['wardrobe-preset-save'].clicked()
                saved = json.loads(slots_path.read_text())
                self.assertEqual(saved[0]['name'], 'Test')
                self.assertEqual(saved[0]['hint'], '我的搭配 · 随时再穿')
                self.assertEqual(saved[0]['selected'], self.initial['selected'])
                phase = 2
                return False
            if phase == 2:
                def accept_rename():
                    dialog = next((window for window in self.Gtk.Window.list_toplevels()
                                   if isinstance(window, self.Gtk.Dialog)
                                   and window.get_title() == '给搭配改名'), None)
                    if dialog is None:
                        return True
                    entry = dialog.get_content_area().get_children()[0]
                    save = dialog.get_widget_for_response(self.Gtk.ResponseType.ACCEPT)
                    entry.set_text('   ')
                    blank_enabled = save.get_sensitive()
                    entry.set_text('\ufeff \u3000\ufeff')
                    blank_enabled |= save.get_sensitive()
                    entry.set_text('新搭配' + '🌸' * 7)
                    dialog.response(self.Gtk.ResponseType.CANCEL if blank_enabled or not save.get_sensitive()
                                    else self.Gtk.ResponseType.ACCEPT)
                    return False

                self.GLib.idle_add(accept_rename)
                controls['wardrobe-preset-rename'].clicked()
                phase = 3
                return False
            if phase == 3:
                saved = json.loads(slots_path.read_text())
                self.assertEqual(saved[0]['name'], '新搭配' + '🌸' * 6)
                self.assertEqual(saved[0]['hint'], '我的搭配 · 随时再穿')
                self.assertEqual(controls['wardrobe-preset-rename'].get_accessible().get_name(),
                                 '改名' + saved[0]['name'])
                self.assertEqual(controls['wardrobe-preset-reset'].get_tooltip_text(), '恢复Test默认搭配')
                controls['wardrobe-preset-reset'].clicked()
                phase = 4
                return False
            saved = json.loads(slots_path.read_text())
            self.assertEqual(saved[0]['name'], 'Test')
            self.assertNotEqual(saved[0].get('hint'), '我的搭配 · 随时再穿')
            self.assertEqual(saved[0]['selected'], self.initial['selected'])
            controls['wardrobe-preset-manage'].set_active(False)
            self.assertFalse(controls['wardrobe-preset-save'].get_mapped())
            commit.clicked()
            return True

        self.assertFalse(self.exercise([manage_slot]))

    def test_export_button_writes_portable_outfit_json(self):
        target = self.root / 'exported.json'

        def export(controls, commit, widgets):
            def accept_dialog():
                windows = self.Gtk.Window.list_toplevels()
                dialog = next((window for window in windows
                               if isinstance(window, self.Gtk.FileChooserDialog)), None)
                if dialog is None:
                    return True
                dialog.set_current_folder(str(target.parent))
                dialog.set_current_name(target.name)
                dialog.response(self.Gtk.ResponseType.ACCEPT)
                return False

            self.GLib.idle_add(accept_dialog)
            button = next(widget for widget in widgets
                          if isinstance(widget, self.Gtk.Button)
                          and widget.get_label() == '导出搭配…')
            button.clicked()
            self.assertTrue(target.is_file())
            exported = json.loads(target.read_text())
            self.assertEqual(exported, {key: self.initial[key] for key in ('selected', 'colors')})
            commit.clicked()
            return True

        self.assertFalse(self.exercise([export]))

    def test_undo_reverses_part_and_color_edits_in_order(self):
        catalog_path = self.root / 'data/character_catalog.json'
        catalog = json.loads(catalog_path.read_text())
        catalog['groups'][0]['ids'].append('hair2')
        catalog['items'].append({'id': 'hair2', 'category': 'front', 'sprites': ['sample']})
        catalog_path.write_text(json.dumps(catalog))
        phase = 0

        def undo_edits(controls, commit, widgets):
            nonlocal phase
            undo = controls['wardrobe-undo']
            tiles = controls['wardrobe-part'].get_children()
            if phase == 0:
                self.assertFalse(undo.get_sensitive())
                tiles[2].get_child().clicked()
                phase = 1
                return False
            if phase == 1:
                if not undo.get_sensitive():
                    return False
                controls['wardrobe-color'].get_children()[1].clicked()
                phase = 2
                return False
            if phase == 2:
                if not undo.get_sensitive():
                    return False
                undo.clicked()
                phase = 3
                return False
            if phase == 3:
                if not undo.get_sensitive():
                    return False
                self.assertTrue(tiles[2].get_child().get_active())
                self.assertTrue(controls['wardrobe-color'].get_children()[-1].get_active())
                undo.clicked()
                phase = 4
                return False
            status = next((widget for widget in widgets
                           if isinstance(widget, self.Gtk.Label)
                           and widget.get_text() == 'trial.json'), None)
            if undo.get_sensitive() or status is None:
                return False
            self.assertTrue(tiles[1].get_child().get_active())
            self.assertTrue(controls['wardrobe-color'].get_children()[-1].get_active())
            save = next(widget for widget in widgets if isinstance(widget, self.Gtk.Button)
                        and widget.get_label() == '保存为启动装扮')
            save.clicked()
            commit.clicked()
            return True

        self.assertTrue(self.exercise([undo_edits]))
        saved = json.loads(self.saved.read_text())
        self.assertEqual(saved['selected']['front'], 'hair')
        self.assertEqual(saved['colors']['front'], '#123456')

    def test_undo_restores_previous_preset(self):
        catalog_path = self.root / 'data/character_catalog.json'
        catalog = json.loads(catalog_path.read_text())
        catalog['presets'].append(dict(self.initial, name='Blue', colors={'front': '#3377cc'}))
        catalog_path.write_text(json.dumps(catalog))
        phase = 0

        def undo_preset(controls, commit, widgets):
            nonlocal phase
            undo = controls['wardrobe-undo']
            combo = controls['wardrobe-preset']
            if phase == 0:
                self.assertFalse(undo.get_sensitive())
                self.assertEqual(combo.get_active(), 1)
                combo.set_active(2)
                phase = 1
                return False
            if phase == 1:
                if not undo.get_sensitive():
                    return False
                undo.clicked()
                phase = 2
                return False
            status = next((widget for widget in widgets
                           if isinstance(widget, self.Gtk.Label)
                           and widget.get_text() == 'trial.json'), None)
            if undo.get_sensitive() or status is None:
                return False
            self.assertEqual(combo.get_active(), 1)
            self.assertTrue(controls['wardrobe-color'].get_children()[-1].get_active())
            save = next(widget for widget in widgets if isinstance(widget, self.Gtk.Button)
                        and widget.get_label() == '保存为启动装扮')
            save.clicked()
            commit.clicked()
            return True

        self.assertTrue(self.exercise([undo_preset]))
        saved = json.loads(self.saved.read_text())
        self.assertEqual(saved['colors']['front'], '#123456')

    def test_undo_burst_bounds_snapshots_before_preview(self):
        sizes = []
        original = wardrobe.push_undo_snapshot

        def track(history, *args, **kwargs):
            changed = original(history, *args, **kwargs)
            sizes.append(len(history))
            return changed

        def burst(controls, commit, widgets):
            colors = controls['wardrobe-color'].get_children()
            for i in range(30):
                colors[(i + 1) % 2].clicked()
            self.assertEqual(len(sizes), 30)
            self.assertEqual(max(sizes), wardrobe.UNDO_HISTORY_LIMIT)
            return True

        def undo(controls, commit, widgets):
            controls['wardrobe-undo'].clicked()
            return True

        def save(controls, commit, widgets):
            self.assertTrue(controls['wardrobe-color'].get_children()[1].get_active())
            commit.clicked()
            return True

        with patch.object(wardrobe, 'push_undo_snapshot', track):
            self.assertTrue(self.exercise([burst, undo, save]))
        self.assertEqual(json.loads(self.saved.read_text())['colors']['front'], '#3377cc')

    def test_undo_after_failed_dye_skips_unrenderable_color(self):
        prepare = wardrobe.prepare_preview_rig

        def reject_blue(root, catalog, appearance, **kwargs):
            if appearance['colors'].get('front') == '#3377cc':
                raise OSError('blue unavailable')
            return prepare(root, catalog, appearance, **kwargs)

        def ready(widgets):
            return any(isinstance(w, self.Gtk.Button) and w.get_label() == '保存为启动装扮'
                       and w.get_sensitive() for w in widgets)

        def blue(c, commit, widgets):
            if not ready(widgets):
                return False
            c['wardrobe-color'].get_children()[1].clicked()
            return True

        def original(c, commit, widgets):
            if commit.get_label() != '重试预览':
                return False
            c['wardrobe-color'].get_children()[0].clicked()
            return True

        def undo(c, commit, widgets):
            if not ready(widgets):
                return False
            self.assertTrue(c['wardrobe-undo'].get_sensitive())
            c['wardrobe-undo'].clicked()
            self.assertFalse(c['wardrobe-color'].get_children()[1].get_active())
            return True

        def finish(c, commit, widgets):
            if not ready(widgets):
                return False
            self.assertTrue(c['wardrobe-color'].get_children()[-1].get_active())
            commit.clicked()
            return True

        with patch.object(wardrobe, 'prepare_preview_rig', reject_blue):
            self.exercise([blue, original, undo, finish], wait_ready=False)

    def test_undo_restores_previous_color_and_saves_restored_outfit(self):
        phase = 0

        def undo_color(controls, commit, widgets):
            nonlocal phase
            undo = controls['wardrobe-undo']
            if phase == 0:
                controls['wardrobe-color'].get_children()[1].clicked()
                phase = 1
                return False
            if phase == 1:
                if not undo.get_sensitive():
                    return False
                undo.clicked()
                phase = 2
                return False
            status = next((widget for widget in widgets
                           if isinstance(widget, self.Gtk.Label)
                           and widget.get_text() == 'trial.json'), None)
            if undo.get_sensitive() or status is None:
                return False
            self.assertTrue(controls['wardrobe-color'].get_children()[-1].get_active())
            save = next(widget for widget in widgets if isinstance(widget, self.Gtk.Button)
                        and widget.get_label() == '保存为启动装扮')
            save.clicked()
            commit.clicked()
            return True

        self.assertTrue(self.exercise([undo_color]))
        saved = json.loads(self.saved.read_text())
        self.assertEqual(saved['colors']['front'], '#123456')

    def test_export_button_writes_android_size_transparent_png(self):
        target = self.root / '棉糖搭配.png'
        requested = False

        def export(controls, commit, widgets):
            nonlocal requested
            if not requested:
                requested = True

                def accept_dialog():
                    dialog = next((window for window in self.Gtk.Window.list_toplevels()
                                   if isinstance(window, self.Gtk.FileChooserDialog)), None)
                    if dialog is None:
                        return True
                    dialog.set_current_folder(str(target.parent))
                    dialog.set_current_name(target.name)
                    dialog.response(self.Gtk.ResponseType.ACCEPT)
                    return False

                self.GLib.idle_add(accept_dialog)
                button = next(widget for widget in widgets
                              if isinstance(widget, self.Gtk.Button)
                              and widget.get_label() == '导出透明 PNG…')
                button.clicked()
                return False
            status = next(widget for widget in widgets if isinstance(widget, self.Gtk.Label)
                           and widget.get_property('wrap'))
            message = status.get_text()
            if message.startswith('无法导出透明 PNG'):
                self.fail(f'PNG export failed: {message}')
            if '透明 PNG 已导出' not in message:
                return False
            with Image.open(target) as image:
                self.assertEqual(image.size, wardrobe.PNG_EXPORT_SIZE)
                self.assertEqual(image.mode, 'RGBA')
                self.assertEqual(image.getpixel((0, 0))[3], 0)
                self.assertGreater(image.getchannel('A').getbbox()[2], 0)
            commit.clicked()
            return True

        self.assertFalse(self.exercise([export], timeout=30))

    def test_reselect_active_swatch_links_contrasting_sleeve_dyes(self):
        path = self.root / 'data/character_catalog.json'
        catalog = json.loads(path.read_text())
        for key in ('top', 'sleeves'):
            catalog['groups'].append(dict(key=key, name=key, ids=[key]))
            catalog['items'].append(dict(id=key, category=key, sprites=['sample']))
            self.initial['selected'][key] = key
        path.write_text(json.dumps(catalog))
        self.initial['colors'].update(top='#3377cc', sleeves='')
        self.trial.write_text(json.dumps(self.initial))

        def reselect(key, index):
            def action(c, commit, widgets):
                c['wardrobe-category'].set_active_id(key)
                button = c['wardrobe-color'].get_children()[index]
                self.assertTrue(button.get_active())
                button.clicked()
                return True
            return action

        def undo(c, commit, widgets):
            self.assertTrue(c['wardrobe-undo'].get_sensitive())
            c['wardrobe-category'].set_active_id('sleeves')
            self.assertTrue(c['wardrobe-color'].get_children()[1].get_active())
            c['wardrobe-undo'].clicked()
            return True

        def save(c, commit, widgets):
            self.assertTrue(c['wardrobe-undo'].get_sensitive())
            commit.clicked()
            return True

        self.assertTrue(self.exercise([reselect('top', 1), undo, reselect('sleeves', 0), save]))
        colors = json.loads(self.saved.read_text())['colors']
        self.assertEqual((colors['top'], colors['sleeves']), ('', ''))

    def test_sleeve_link_preserves_preset_dyes_on_load_and_undo(self):
        path = self.root / 'data/character_catalog.json'
        catalog = json.loads(path.read_text())
        self.initial['colors'].update(top='#3377cc', sleeves='#ee8844')
        self.trial.write_text(json.dumps(self.initial))
        colors = dict(self.initial['colors'], sleeves='#778899')
        catalog['presets'] = [self.initial, dict(self.initial, name='Contrast', colors=colors)]
        path.write_text(json.dumps(catalog))

        def choose(c, commit, widgets):
            self.assertTrue(c['wardrobe-link-sleeves'].get_active())
            self.assertEqual(c['wardrobe-preset'].get_active(), 1)
            c['wardrobe-preset'].set_active(2)
            return True

        def relink(c, commit, widgets):
            self.assertEqual(c['wardrobe-preset'].get_active(), 2)
            link = c['wardrobe-link-sleeves']
            link.set_active(False)
            link.set_active(True)
            return True

        def undo(c, commit, widgets):
            self.assertEqual(c['wardrobe-preset'].get_active(), 0)
            c['wardrobe-undo'].clicked()
            return True

        def save(c, commit, widgets):
            self.assertEqual(c['wardrobe-preset'].get_active(), 2)
            commit.clicked()
            return True

        self.assertTrue(self.exercise([choose, relink, undo, save]))
        self.assertEqual(json.loads(self.saved.read_text())['colors'], colors)

    def test_sleeve_link_preference_persists_without_changing_outfit_schema(self):
        def disable(controls, commit, widgets):
            link = controls['wardrobe-link-sleeves']
            self.assertTrue(link.get_active())
            link.set_active(False)
            commit.clicked()
            return True

        self.assertFalse(self.exercise([disable]))
        settings = json.loads(wardrobe.sleeve_link_path(self.saved).read_text())
        self.assertEqual(settings, {'linkSleeves': False})
        self.assertFalse(self.saved.exists())

        def verify(controls, commit, widgets):
            self.assertFalse(controls['wardrobe-link-sleeves'].get_active())
            commit.clicked()
            return True

        self.assertFalse(self.exercise([verify]))

    def test_idle_preview_obeys_system_animation_setting(self):
        settings = self.Gtk.Settings.get_default().props
        self.addCleanup(setattr, settings, 'gtk_enable_animations', settings.gtk_enable_animations)
        settings.gtk_enable_animations = False
        with patch.object(wardrobe, 'cached_preview_rig_frame', wraps=wardrobe.cached_preview_rig_frame) as draw, \
                patch.object(wardrobe, 'warm_preview_rig', wraps=wardrobe.warm_preview_rig) as warm:
            def enable(*_):
                warm.assert_not_called()
                draw.assert_not_called()
                settings.gtk_enable_animations = True
                return True

            def disable(*_):
                if not draw.called:
                    return False
                warm.assert_called_once()
                settings.gtk_enable_animations = False
                draw.reset_mock()
                self.until = time.monotonic() + 0.15
                return True

            def finish(controls, commit, widgets):
                if time.monotonic() < self.until:
                    return False
                draw.assert_not_called()
                commit.clicked()
                return True

            self.assertFalse(self.exercise([enable, disable, finish]))

    def test_category_transition_retargets_and_respects_reduced_motion(self):
        path = self.root / 'data/character_catalog.json'
        catalog = json.loads(path.read_text())
        catalog['groups'].append(dict(key='back', name='Back', ids=['back']))
        catalog['items'].append(dict(id='back', category='back', sprites=['sample']))
        path.write_text(json.dumps(catalog))
        settings = self.Gtk.Settings.get_default().props
        self.addCleanup(setattr, settings, 'gtk_enable_animations', settings.gtk_enable_animations)

        def switch(controls, commit, widgets):
            settings.gtk_enable_animations = True
            category = controls['wardrobe-category']
            for key in ('back', 'front', 'back'):
                category.set_active_id(key)
                self.assertLess(controls['wardrobe-part'].get_opacity(), 1)
            settings.gtk_enable_animations = False
            self.assertEqual(controls['wardrobe-part'].get_opacity(), 1)
            settings.gtk_enable_animations = True
            category.set_active_id('front')
            grid = controls['wardrobe-part']
            self.assertLess(grid.get_opacity(), 1)
            window = grid.get_toplevel()
            window.hide()
            try:
                self.assertEqual(grid.get_opacity(), 1)
            finally:
                window.show()
            category.set_active_id('back')
            self.assertLess(grid.get_opacity(), 1)
            return True

        def finish(controls, commit, widgets):
            grid = controls['wardrobe-part']
            if grid.get_opacity() < 1:
                return False
            settings.gtk_enable_animations = False
            controls['wardrobe-category'].set_active_id('front')
            self.assertEqual(grid.get_opacity(), 1)
            commit.clicked()
            return True

        self.assertFalse(self.exercise([switch, finish]))

    def test_clear_only_optional_layer_keeps_trial_and_undo_state(self):
        path = self.root / 'data/character_catalog.json'
        catalog = json.loads(path.read_text())
        catalog['groups'][0]['key'] = catalog['items'][0]['category'] = 'dress'
        self.initial['selected'] = {'dress': 'hair'}
        catalog['presets'] = [self.initial]
        path.write_text(json.dumps(catalog))
        self.trial.write_text(json.dumps(self.initial))

        def clear(c, commit, widgets):
            c['wardrobe-clear'].clicked()
            self.assertTrue(c['wardrobe-save-default'].get_sensitive())
            self.assertFalse(c['wardrobe-undo'].get_sensitive())
            commit.clicked()
            return True

        self.assertFalse(self.exercise([clear]))
        self.assertFalse(self.saved.exists())

    def test_empty_random_draw_preserves_saveable_outfit_without_base_layers(self):
        def randomize(c, commit, widgets):
            before = c['wardrobe-status'].get_text()
            with patch.object(wardrobe.random, 'choice', side_effect=lambda choices: choices[-1]):
                c['wardrobe-random'].clicked()
            self.assertEqual(c['wardrobe-status'].get_text(), before)
            self.assertTrue(c['wardrobe-save-default'].get_sensitive())
            commit.clicked()
            return True

        # No edit was accepted, so closing must not persist the trial.
        self.assertFalse(self.exercise([randomize]))
        self.assertFalse(self.saved.exists())

    def test_random_status_translates_but_identical_user_name_does_not(self):
        original = '随机换了一身！（未保存）'
        # This fixture has no body layer. Randomly removing its only sprite
        # produces an empty preview, not a translation result.
        path = self.root / 'data/character_catalog.json'
        catalog = json.loads(path.read_text())
        catalog['groups'][0]['optional'] = False
        path.write_text(json.dumps(catalog))
        # The importer uses the filename, not the JSON's name field.
        trial = self.trial.with_name(original)
        trial.write_bytes(self.trial.read_bytes())
        self.trial = trial

        def randomize(c, commit, widgets):
            self.assertEqual(c['wardrobe-status'].get_text(), original)
            c['wardrobe-random'].clicked()
            self.assertIn('Random outfit (unsaved)', c['wardrobe-status'].get_text())
            return True

        def check(c, commit, widgets):
            self.assertEqual(c['wardrobe-status'].get_text(), 'Random outfit (unsaved)')
            c['wardrobe-preset-manage'].clicked()
            c['wardrobe-preset-manage'].clicked()
            self.assertEqual(c['wardrobe-status'].get_text(), 'Random outfit (unsaved)')
            commit.get_toplevel().destroy()
            return True

        with patch.dict(os.environ, YOUZIPET_LANG='en'):
            self.exercise([randomize, check])

    def test_language_selection_persists_without_changing_outfit(self):
        import language
        with TemporaryDirectory() as config, patch.dict(os.environ, XDG_CONFIG_HOME=config):
            os.environ.pop('YOUZIPET_LANG', None)
            for code, label, target in [('zh', '保存并关闭', 'ja'), ('ja', '保存して閉じる', 'en'),
                                        ('en', 'Save & close', 'zh')]:
                def check(c, commit, widgets):
                    selector = c['wardrobe-language']
                    self.assertEqual(selector.get_active_id(), code)
                    expected = {'zh': ('向左移动', '向上移动', '向下移动', '向右移动'),
                                'ja': ('左に移動', '上に移動', '下に移動', '右に移動'),
                                'en': ('Move left', 'Move up', 'Move down', 'Move right')}
                    for direction, title, arrow in zip(('left', 'up', 'down', 'right'),
                                                       expected[code], '←↑↓→'):
                        move = c['wardrobe-move-' + direction]
                        self.assertEqual(move.get_label(), arrow)
                        self.assertEqual(move.get_accessible().get_name(), title)
                        self.assertEqual(move.get_tooltip_text(), title)
                    self.assertEqual(commit.get_label(), label)
                    with patch('language.save_language', side_effect=OSError('read only')):
                        selector.set_active_id(target)
                        self.assertEqual(selector.get_active_id(), code)
                    selector.set_active_id(target)
                    self.assertEqual(language.current_language(), target)
                    commit.clicked()
                    return True
                self.assertFalse(self.exercise([check]))

    def test_action_icons_follow_theme_without_losing_labels(self):
        def check(c, commit, widgets):
            buttons = [w for w in widgets if isinstance(w, self.Gtk.Button)
                       and w.get_label() in ('清空穿搭', '随机搭配', '撤销', '导入原版存档…',
                                             '导出搭配…', '导出透明 PNG…')]
            self.assertEqual(len(buttons), 6)
            def icons():
                result = []
                for button in buttons:
                    self.assertTrue(button.get_always_show_image())
                    pixbuf = button.get_image().get_pixbuf()
                    self.assertEqual((pixbuf.get_width(), pixbuf.get_height()), (16, 16))
                    result.append(pixbuf.get_pixels())
                return result
            day = icons()
            self.assertEqual(len(set(day)), 6)
            c['wardrobe-theme'].clicked()
            for before, after in zip(day, icons()):
                self.assertNotEqual(before, after)
                self.assertEqual(before[3::4], after[3::4])
            commit.clicked()
            return True
        self.assertFalse(self.exercise([check]))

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

        def observe(root, catalog, appearance, *, cancel, **kwargs):
            calls.append(appearance['name'])
            if appearance['name'] == 'Blocked':
                writer.write('show\n')
                writer.flush()
                if cancel.wait(5):
                    stopped.set()
                return None
            return prepare(root, catalog, appearance, cancel=cancel, **kwargs)

        def choose(controls, commit, widgets):
            if not stopped.is_set():
                return False
            self.assertFalse(self.saved.exists())
            self.assertTrue(controls['wardrobe-color'].get_children()[-1].get_active())
            combo = controls['wardrobe-preset']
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
                combo = controls['wardrobe-preset']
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
            combo = controls['wardrobe-preset']
            combo.set_active(2)
            return True

        def verify(controls, commit, widgets):
            if controls['wardrobe-preview'].transitioning:
                return False  # Assert the final pixels, not an intermediate blend.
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

    def test_static_preview_remaps_with_latest_hidden_edit(self):
        settings = self.Gtk.Settings.get_default().props
        self.addCleanup(setattr, settings, 'gtk_enable_animations', settings.gtk_enable_animations)
        settings.gtk_enable_animations = False

        def edit(controls, commit, widgets):
            window = commit.get_toplevel()
            save = next(w for w in widgets if isinstance(w, self.Gtk.Button)
                        and w.get_label() == '保存为启动装扮')
            window.hide()
            controls['wardrobe-color'].get_children()[0].clicked()

            def reopen(*_):
                if save.get_sensitive():
                    self.GLib.idle_add(window.show)

            save.connect('notify::sensitive', reopen)
            reopen()
            return True

        def verify(controls, commit, widgets):
            pixels = controls['wardrobe-preview'].get_pixbuf().get_pixels()
            offset = pixels[3::4].index(255) * 4
            self.assertEqual(pixels[offset:offset + 4], bytes([255]) * 4)
            commit.clicked()
            return True

        self.assertTrue(self.exercise([edit, verify]))

    def test_static_preview_fits_after_resize(self):
        settings = self.Gtk.Settings.get_default().props
        self.addCleanup(setattr, settings, 'gtk_enable_animations', settings.gtk_enable_animations)
        settings.gtk_enable_animations = False
        self.exercise_preview_resize()

    def test_preview_fits_after_growing_and_shrinking_without_reloading(self):
        self.exercise_preview_resize()

    def exercise_preview_resize(self):
        sizes = []

        def shrink(controls, commit, widgets):
            self.resize_for_test(controls['wardrobe-preview'].get_toplevel(), 570, 610)
            return True

        def check(controls, commit, widgets):
            preview = controls['wardrobe-preview']
            target = (950, 710) if len(sizes) == 1 else (570, 610)
            if self.resize_pending(preview.get_toplevel(), *target):
                return False
            if not sizes and preview.get_toplevel().get_size()[0] > 570:
                self.skipTest(f'window manager will not shrink to 570px: '
                              f'{preview.get_toplevel().get_size()}')
            if len(sizes) == 1:
                self.require_window_size(preview.get_toplevel(), 950, 710)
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
                self.resize_for_test(preview.get_toplevel(), 950, 710)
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
            self.resize_for_test(grid.get_toplevel(), 570, 640)
            return True

        def widen(controls, commit, widgets):
            grid = controls['wardrobe-part']
            window = grid.get_toplevel()
            if self.resize_pending(window, 570, 640):
                return False
            if window.get_size()[0] > 570:
                self.skipTest(f'window manager will not shrink to 570px: {window.get_size()}')
            if grid.get_allocated_width() >= 300:
                return False
            tiles = grid.get_children()
            self.assertEqual(len({t.get_allocation().x for t in tiles}), 1)
            adjustment = grid.get_ancestor(self.Gtk.ScrolledWindow).get_vadjustment()
            self.assertGreater(adjustment.get_upper(), adjustment.get_page_size())
            adjustment.set_value(adjustment.get_upper() - adjustment.get_page_size())
            self.assertGreater(adjustment.get_value(), 0)
            self.resize_for_test(grid.get_toplevel(), 950, 640)
            return True

        def verify(controls, commit, widgets):
            grid = controls['wardrobe-part']
            if self.resize_pending(grid.get_toplevel(), 950, 640):
                return False
            self.require_window_size(grid.get_toplevel(), 950, 640)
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

    def test_skin_picker_import_undo_and_custom_save(self):
        self.initial.update(skinTone=1, customSkinColor='#123abc')
        self.trial.write_text(json.dumps(self.initial))

        def edit(controls, commit, widgets):
            _, tan, custom = controls['wardrobe-skin'].get_children()
            picker = controls['wardrobe-custom-skin']
            self.assertTrue(custom.get_active())
            self.assertAlmostEqual(picker.get_rgba().blue, 188 / 255, places=4)
            tan.clicked()
            self.assertTrue(tan.get_active())
            self.assertAlmostEqual(picker.get_rgba().red, 1.0)
            return True

        def undo(controls, commit, widgets):
            if not controls['wardrobe-undo'].get_sensitive():
                return False
            controls['wardrobe-undo'].clicked()
            return True

        def choose(controls, commit, widgets):
            from gi.repository import Gdk
            custom = controls['wardrobe-skin'].get_children()[2]
            picker = controls['wardrobe-custom-skin']
            self.assertTrue(custom.get_active())
            picker.set_rgba(Gdk.RGBA(0.2, 0.4, 0.6, 1.0))
            picker.emit('color-set')
            self.assertTrue(custom.get_active())
            return True

        def close(controls, commit, widgets):
            commit.clicked()
            return True

        self.assertTrue(self.exercise([edit, undo, choose, close]))
        saved = json.loads(self.saved.read_text())
        self.assertEqual((saved['skinTone'], saved['customSkinColor']), (0, '#336699'))
        self.assertEqual(saved['colors']['skin'], '')

    def test_swatches_preserve_category_and_retry_failed_save(self):
        def edit(controls, commit, widgets):
            original, blue, custom = controls['wardrobe-color'].get_children()
            default, tan, _ = controls['wardrobe-skin'].get_children()
            self.assertTrue(custom.get_active() and custom.get_visible())
            self.assertTrue(tan.get_active())
            picker = controls['wardrobe-free-color']
            image = picker.get_image()
            blue.clicked()
            original.clicked()
            blue.clicked()
            self.assertIs(picker.get_image(), image)
            pixels = image.get_pixbuf()
            self.assertEqual(pixels.get_pixels()[:3], bytes.fromhex('3377cc'))
            default.clicked()
            self.assertIs(picker.get_image().get_pixbuf(), pixels)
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
