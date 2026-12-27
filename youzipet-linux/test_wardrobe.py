"""Headless regression tests for wardrobe selection rules."""
from concurrent.futures import Future, ThreadPoolExecutor
from contextlib import redirect_stdout
from copy import deepcopy
import io
import json
import math
import os
from pathlib import Path
from tempfile import TemporaryDirectory
from threading import Event
import sys
import unittest
from unittest.mock import patch

from PIL import Image

import launch as app_launcher  # Adds the shared preview module to the import path.
import wardrobe
from wardrobe import (appearance_key, breath_pose, prepare_preview_rig, randomize_appearance,
                      clear_appearance, export_appearance, export_transparent_png,
                      PNG_EXPORT_SIZE, load_wardrobe_presets, save_wardrobe_presets,
                      render_preview_rig_frame, render_thumbnail, save_on_close, wardrobe_groups)


class WardrobeTest(unittest.TestCase):
    def test_deep_settings_fall_back_without_rewriting(self):
        # The C JSON decoder's recursion threshold varies by Python version.
        raw = '[[[]]]'
        with TemporaryDirectory() as home:
            appearance = Path(home) / 'appearance.json'
            path = wardrobe.sleeve_link_path(appearance)
            path.write_text(raw, encoding='utf-8')
            with patch('wardrobe.json.loads', side_effect=RecursionError):
                self.assertTrue(wardrobe.load_sleeve_link(appearance))
            self.assertEqual(path.read_text(encoding='utf-8'), raw)

    def test_gradient_exchange_separates_positions_and_declined_effects(self):
        exchange = wardrobe._DyeExchange()
        source = Image.new('RGBA', (2, 2), (162, 162, 162, 255))
        sprites = [dict(itemId='a', x=0, y=y, w=2, h=2) for y in (0, 8)]
        catalog = {'sprites': sprites, 'palettes': [{'color': ''}, {'color': '#ff0000'}]}
        look = {'selected': {'front': 'a'}, 'hairGradient': {'enabled': True, 'from': 0, 'to': 1}}
        loads = []

        def render(sprite, size):
            return wardrobe.render_sprite_rgba(
                sprite, {'id': 'a', 'category': 'front'}, look, catalog, None, None,
                'same.png', size, lambda path: loads.append(path) or source, share_dye=exchange)

        top, bottom = [render(sprite, (2, 2)) for sprite in sprites]
        self.assertNotEqual(top.tobytes(), bottom.tobytes())
        for sprite in reversed(sprites):
            self.assertEqual(render(sprite, (1, 1)).size, (1, 1))
        self.assertEqual(len(loads), 2)
        look['selected'].clear()
        self.assertEqual(render(sprites[0], (2, 2)).tobytes(), source.tobytes())
        self.assertFalse(exchange.entries)

    def test_dye_exchange_pairs_native_work_and_isolates_revisions(self):
        exchange = wardrobe._DyeExchange(limit=16)
        image = Image.new('RGBA', (2, 2), 'blue')
        started, release = Event(), Event()

        def paint():
            started.set()
            self.assertTrue(release.wait(3))
            return image

        with ThreadPoolExecutor(2) as pool:
            first = pool.submit(exchange, 'v1', 'blue', paint)
            try:
                self.assertTrue(started.wait(3))
                second = pool.submit(exchange, 'v1', 'blue', lambda: self.fail('duplicate dye'))
            finally:
                release.set()
            self.assertIs(first.result(), image)
            self.assertIs(second.result(), image)
        self.assertFalse(exchange.entries)
        exchange('v1', 'blue', lambda: image)
        other = Image.new('RGBA', (2, 2), 'red')
        self.assertIs(exchange('v2', 'blue', lambda: other), other)
        self.assertEqual(len(exchange.entries), 1)
        self.assertIs(exchange('v2', 'blue', lambda: self.fail('missed dye')), other)
        self.assertEqual(exchange.remaining, 16)
        with self.assertRaises(ValueError):
            exchange('v1', 'bad', lambda: int('bad'))
        self.assertFalse(exchange.entries)

    def test_favorite_actions_merge_latest_disk_state_and_protect_corrupt_files(self):
        with TemporaryDirectory() as folder:
            path = Path(folder) / 'config' / 'wardrobe-favorites.json'
            update = wardrobe.update_favorite_color
            self.assertEqual(update(path, '#ABCDEF'), ['#abcdef'])
            # Another editor added one color and removed the original.
            path.write_text(' ["#334455", "#112233"] ')
            self.assertEqual(update(path, '#abcdef', remove=True), ['#334455', '#112233'])
            self.assertEqual(update(path, '#112233'), ['#112233', '#334455'])
            self.assertEqual(update(path, '#334455', remove=True), ['#112233'])
            with patch('wardrobe._replace_save', side_effect=OSError('full')):
                with self.assertRaises(OSError):
                    update(path, '#123456')
            self.assertEqual(wardrobe.load_favorite_colors(path), ['#112233'])
            for broken in ('[', '{}', 'null'):
                path.write_text(broken)
                self.assertEqual(wardrobe.load_favorite_colors(path), [])
                with self.assertRaises(OSError):
                    update(path, '#224466')
                self.assertEqual(path.read_text(), broken)

    def test_explicit_original_skin_does_not_reuse_legacy_dye_or_lose_undo(self):
        legacy = dict(selected={}, colors={'skin': '#cc5522'})
        for original in (dict(legacy, skinTone=0), dict(legacy, customSkinColor='')):
            self.assertNotEqual(appearance_key(legacy, []), appearance_key(original, []))
            history = []
            wardrobe.push_undo_snapshot(history, legacy, original, [])
            self.assertEqual(history, [legacy])
        linked = dict(selected={'tail': ['fox']}, colors={'tail': '#ff0000'})
        items = {'fox': dict(id='fox', category='tail', skinLinked=True)}
        def key(look):
            return appearance_key(look, [], items=items)
        self.assertNotEqual(key(linked), key(dict(linked, skinTone=0)))
        plain = dict(linked, colors={})
        self.assertEqual(key(plain), key(dict(plain, skinTone=0)))
        unlinked = dict(linked, skinLinks={'fox': False})
        self.assertEqual(key(unlinked), key(dict(unlinked, skinTone=0)))

    def test_skin_reference_reused_across_preview_and_bundle_until_source_changes(self):
        with TemporaryDirectory() as directory:
            root = Path(directory)
            path = root / 'assets/parts/body.png'
            path.parent.mkdir(parents=True)
            Image.new('RGBA', (212, 156), (100, 100, 100, 255)).save(path)
            catalog = dict(skinIds=['body'], palettes=[], items=[
                dict(id='body', category='skin', sprites=['s'], skin=True)], sprites=[
                dict(id='s', itemId='body', src='body.png', x=0, y=0, w=212, h=156, order=1)])
            outfit = dict(selected={}, colors={}, customSkinColor='#123456')
            with patch.object(wardrobe, 'dominant_opaque_color', wraps=wardrobe.dominant_opaque_color) as scan:
                prepare_preview_rig(root, catalog, outfit, (300, 400))
                outfit['customSkinColor'] = '#405060'
                revisions = {}
                wardrobe._write_tracked_bundle(root, catalog, outfit, root, Event(), revisions)
                self.assertEqual((root / '0.rgba').read_bytes()[:4], bytes((64, 80, 96, 255)))
                scan.assert_called_once()
                stamp = path.stat().st_mtime_ns + 2_000_000_000
                Image.new('RGBA', (212, 156), (40, 60, 80, 240)).save(path)
                os.utime(path, ns=(stamp, stamp))
                self.assertFalse(wardrobe._sources_current(revisions))
                for _ in range(2):
                    wardrobe._write_tracked_bundle(root, catalog, outfit, root, Event(), {})
                    self.assertEqual((root / '0.rgba').read_bytes()[:4], bytes((84, 110, 136, 240)))
                self.assertEqual(scan.call_count, 2)

    def test_skin_tone_native_shading_and_linked_outlines(self):
        with TemporaryDirectory() as directory:
            root = Path(directory)
            parts = root / 'assets/parts'
            parts.mkdir(parents=True)
            source = Image.new('RGBA', (212, 156), (200, 180, 160, 255))
            source.putpixel((1, 0), (69, 69, 69, 128))
            source.putpixel((2, 0), (70, 60, 50, 240))
            source.save(parts / 'skin.png')
            item = dict(id='part', category='ears', sprites=['s'], skinLinked=True)
            sprite = dict(id='s', itemId='part', src='skin.png', x=0, y=0, w=212, h=156, order=1)
            catalog = dict(skinIds=[], items=[item], sprites=[sprite], palettes=[],
                           skinPalettes=[dict(color=''), dict(color='#806040')])
            outfit = dict(selected={'ears': 'part'}, colors={}, skinTone=1)

            def render():
                rig = prepare_preview_rig(root, catalog, outfit, (1525, 2048), native_canvas=True)
                image = rig['layers'][0][0]
                wardrobe.write_outfit_bundle(root, catalog, outfit, root)
                self.assertEqual((root / '0.rgba').read_bytes(), image.tobytes())
                return image

            linked = render()
            self.assertEqual(linked.getpixel((0, 0)), (128, 96, 64, 255))
            self.assertEqual(linked.getpixel((1, 0)), (69, 69, 69, 128))
            self.assertEqual(linked.getpixel((2, 0)), (63, 36, 9, 240))
            outfit['skinLinks'] = {'part': False}
            self.assertEqual(render().tobytes(), source.tobytes())
            del outfit['skinTone']
            outfit['colors']['ears'] = '#ff0000'
            self.assertNotEqual(render().tobytes(), source.tobytes())
            outfit['skinLinks']['part'] = True
            self.assertEqual(render().tobytes(), source.tobytes())
            outfit['skinLinks']['part'] = False
            item['category'] = 'humanEars'
            outfit['selected'] = {'humanEars': 'part'}
            outfit['customSkinColor'] = '#ffddcc'
            self.assertEqual(render().getpixel((0, 0)), (255, 221, 204, 255))
            item['skin'] = True
            outfit['selected'] = {}
            catalog['skinIds'] = ['part']
            self.assertEqual(render().getpixel((1, 0)), (190, 166, 158, 128))

    def test_android_skin_fields_survive_export_and_distinguish_disabled_links(self):
        with TemporaryDirectory() as directory:
            path = Path(directory) / 'appearance.json'
            base = dict(selected={}, colors={})
            export_appearance(path, base)
            self.assertEqual(json.loads(path.read_text()), base)
            catalog = dict(items=[dict(id='ear', category='ears')])
            path.write_text(json.dumps(dict(base, skinTone=6, customSkinColor='#AB00CD',
                                            skinLinks={'ear': False, 'missing': True})))
            loaded = wardrobe.load_appearance(path, catalog=catalog)
            export_appearance(path, loaded)
            expected = dict(base, skinTone=5, customSkinColor='#ab00cd', skinLinks={'ear': False})
            self.assertEqual(json.loads(path.read_text()), expected)
            for change in [dict(skinTone=1), dict(customSkinColor=''), dict(skinLinks={}),
                           dict(skinLinks={'ear': True})]:
                self.assertNotEqual(appearance_key(loaded, []), appearance_key({**loaded, **change}, []))
            invalid = dict(base, skinTone=True, customSkinColor='abcd00', skinLinks={'ear': 1})
            self.assertEqual(appearance_key(invalid, []), appearance_key(base, []))

    def test_linked_sleeve_color_and_separate_preference(self):
        colors = {'top': '#112233', 'sleeves': '#445566'}
        original = {'sleeves': '#445566'}
        wardrobe.sync_sleeve_color(original, True)
        self.assertEqual(original, {'top': 0, 'sleeves': 0})
        wardrobe.sync_sleeve_color(colors, True)
        self.assertEqual(colors['sleeves'], '#112233')
        wardrobe.linked_colors(colors, 'sleeves', '#abcdef', True)
        self.assertEqual((colors['top'], colors['sleeves']), ('#abcdef', '#abcdef'))
        wardrobe.linked_colors(colors, 'top', '#123456', False)
        self.assertEqual((colors['top'], colors['sleeves']), ('#123456', '#abcdef'))
        with TemporaryDirectory() as directory:
            appearance = Path(directory) / 'appearance.json'
            self.assertTrue(wardrobe.load_sleeve_link(appearance))
            wardrobe.save_sleeve_link(appearance, False)
            self.assertFalse(wardrobe.load_sleeve_link(appearance))

    def test_clear_appearance_uses_available_baselines_in_partial_catalog(self):
        catalog = {'groups': [
            {'key': 'front', 'ids': ['missing', 'base', 'hair']},
            {'key': 'back', 'ids': ['missing']},
            {'key': 'eyes', 'ids': ['alt', 'l51']},
            {'key': 'mouth', 'ids': ['alt', 'smile']},
        ], 'items': [
            {'id': 'base', 'category': 'front', 'skin': True},
            {'id': 'hair', 'category': 'front'},
            {'id': 'alt', 'category': 'eyes'}, {'id': 'l51', 'category': 'eyes'},
            {'id': 'smile', 'category': 'mouth'},
        ]}
        selected = clear_appearance(catalog, {})['selected']
        self.assertEqual(selected, {'front': 'hair', 'back': '', 'eyes': 'l51', 'mouth': 'smile'})

    def test_clear_appearance_resets_supported_fields_and_round_trips(self):
        catalog = {'groups': [
            {'key': 'front', 'ids': ['front-default', 'front-alt']},
            {'key': 'back', 'ids': ['back-default']},
            {'key': 'eyes', 'ids': ['l51']}, {'key': 'mouth', 'ids': ['l58']},
            {'key': 'top', 'ids': ['top-a']}, {'key': 'headwear', 'ids': ['hat-a']},
        ]}
        appearance = {
            'name': 'Loaded',
            'selected': {'front': 'front-alt', 'back': 'back-alt', 'eyes': 'eyes-alt',
                         'mouth': 'mouth-alt', 'top': 'top-a', 'headwear': 'hat-a'},
            'colors': {'front': '#123456', 'back': 3, 'eyes': 5, 'mouth': 6,
                       'top': 7, 'headwear': 8},
            'itemColors': {'hat-a': '#abcdef'},
            'headwearOffsets': {'hat-a': {'x': 4}}, 'skinLinks': {'hat-a': 'skin'},
            'fangEnabled': True, 'sideHairFollowsFront': True,
            'hairGradient': {'enabled': True, 'from': 2, 'to': 8},
            'heterochromia': {'enabled': True}, 'pupilHeterochromia': {'enabled': True},
        }
        cleared = clear_appearance(catalog, appearance)
        self.assertTrue(cleared['allowEmptyWear'])
        self.assertEqual(cleared['selected'], {'front': 'front-default', 'back': 'back-default',
                                               'eyes': 'l51', 'mouth': 'l58', 'top': '',
                                               'headwear': ''})
        self.assertEqual(cleared['colors'], {key: 0 for key in appearance['colors']})
        self.assertEqual(cleared['itemColors'], {})
        self.assertEqual(cleared['headwearOffsets'], {})
        self.assertEqual(cleared['skinLinks'], {})
        self.assertFalse(cleared['fangEnabled'])
        self.assertFalse(cleared['sideHairFollowsFront'])
        self.assertEqual(cleared['hairGradient'], {'enabled': False})
        self.assertEqual(cleared['heterochromia'], {'enabled': False})
        self.assertEqual(cleared['pupilHeterochromia'], {'enabled': True})
        self.assertEqual(appearance['selected']['headwear'], 'hat-a')
        with TemporaryDirectory() as directory:
            path = Path(directory) / 'appearance.json'
            export_appearance(path, cleared)
            restored = wardrobe.load_appearance(path)
            self.assertEqual(restored['selected'], cleared['selected'])
            self.assertEqual(restored['colors'], cleared['colors'])

    def test_headwear_migration_prioritizes_available_parts_over_stale_ids(self):
        catalog = dict(items=[dict(id=k, category='headwear') for k in 'abcde'] +
                       [dict(id='shirt', category='top')])
        with TemporaryDirectory() as directory:
            path = Path(directory) / 'old.json'
            slot = dict(selected=dict(top='shirt', headwear=['missing', 'shirt', *'abcde'],
                                      ears=['unavailable']), colors={})
            path.write_text(json.dumps(slot))
            loaded = wardrobe.load_appearance(path, catalog=catalog)
            self.assertEqual(loaded['selected'], dict(top='shirt', headwear=list('abcde'),
                                                      ears=['unavailable']))
            self.assertEqual(json.loads(path.read_text()), slot)

    def test_mixed_headwear_migrates_before_limits_and_preserves_dyes(self):
        catalog = dict(items=[dict(id=k, category='headwear') for k in 'abcdef'] +
                       [dict(id='clip', category='hairAcc'), dict(id='ear', category='ears')])
        slot = dict(name='old', selected=dict(ears=['ear', 'b'], headwear=list('abcdef') + ['clip'],
                    hairAcc=['ear', 'missing']), colors=dict(ears=4, headwear=7, hairAcc=3),
                    itemColors={'b': 0})
        with TemporaryDirectory() as directory:
            path = Path(directory) / 'old.json'
            path.write_text(json.dumps(slot))
            loaded = wardrobe.load_appearance(path, catalog=catalog)
            self.assertEqual(loaded['selected'], dict(ears=['ear'], headwear=list('bacde'),
                             hairAcc=['clip', 'missing']))
            self.assertEqual(loaded['itemColors'], {'b': 0, 'clip': 7})
            self.assertEqual(json.loads(path.read_text()), slot)
            save_wardrobe_presets(path, [slot])
            preset, = load_wardrobe_presets(path, [slot], catalog=catalog)
            self.assertEqual(preset['selected'], loaded['selected'])
            self.assertEqual(preset['itemColors'], loaded['itemColors'])
            save_wardrobe_presets(path, [preset])
            self.assertEqual(load_wardrobe_presets(path, [slot], catalog=catalog), [preset])

    def test_slot_conflicts_distinguish_nested_boolean_from_number(self):
        old = dict(name='A', selected={}, colors={}, hairGradient={'enabled': 1})
        enabled = dict(old, hairGradient={'enabled': True})
        with TemporaryDirectory() as folder:
            path = Path(folder) / 'presets.json'
            save_wardrobe_presets(path, [enabled])
            original = path.read_bytes()
            for previous, target in [(old, dict(old, name='renamed')), (dict(old, name='B'), old)]:
                with self.assertRaisesRegex(ValueError, '其他窗口'):
                    wardrobe.update_preset_slot(path, [old], None, 0, previous, target)
                self.assertEqual(path.read_bytes(), original)
            # The same JSON object in a different key order is still idempotent.
            reordered = dict(reversed(list(enabled.items())))
            result = wardrobe.update_preset_slot(path, [old], None, 0, old, reordered)
            self.assertIs(result[0]['hairGradient']['enabled'], True)

    def test_preset_windows_merge_distinct_slots_and_reject_conflicts(self):
        defaults = [dict(name=name, selected={}, colors={}) for name in ('A', 'B')]
        with TemporaryDirectory() as folder:
            path = Path(folder) / 'presets.json'
            def change(i, name, previous=None):
                return wardrobe.update_preset_slot(path, defaults, None, i,
                                                   previous or defaults[i], dict(defaults[i], name=name))
            first = change(0, 'first')
            latest = change(1, 'second')
            self.assertEqual([s['name'] for s in latest], ['first', 'second'])
            before = path.read_bytes()
            with self.assertRaisesRegex(ValueError, '其他窗口'):
                change(0, 'stale')
            self.assertEqual(path.read_bytes(), before)
            self.assertEqual(change(0, 'third', first[0])[1]['name'], 'second')
            for broken in ('[', '{}', '[]'):
                path.write_text(broken)
                self.assertEqual(load_wardrobe_presets(path, defaults), defaults)
                with self.assertRaises(ValueError):
                    change(0, 'overwrite')
                self.assertEqual(path.read_text(), broken)

    def test_mixed_dress_preset_matches_import_without_rewriting_slot(self):
        catalog = dict(items=[dict(id='gown', category='dress')])
        slot = dict(name='混搭', selected=dict(dress='gown', top='shirt', bottom='pants',
                                            topAcc=['pin']), colors=dict(top=2), custom=True)
        with TemporaryDirectory() as directory:
            path = Path(directory) / 'wardrobe-presets.json'
            save_wardrobe_presets(path, [slot])
            original = path.read_bytes()
            defaults = [dict(name='Default', selected={}, colors={})]
            loaded, = load_wardrobe_presets(path, defaults, catalog=catalog)
            self.assertEqual(loaded, dict(slot, selected=dict(slot['selected'], top='', bottom='')))
            self.assertEqual(path.read_bytes(), original)

    def test_legacy_preset_migrates_like_import_without_rewriting_source(self):
        slot = dict(name='旧搭配', selected=dict(eyes='p57_064', mouth='p52_069',
                    faceAcc=['mask', 'mask', 'band', 'extra']), colors={},
                    layerOrder=['mask', 'mask', 'band'], slotMetadata={'version': 1})
        with TemporaryDirectory() as directory:
            path = Path(directory) / 'wardrobe-presets.json'
            save_wardrobe_presets(path, [slot])
            original = path.read_bytes()
            defaults = [dict(name='Default', selected={}, colors={})]
            loaded, = load_wardrobe_presets(path, defaults)
            self.assertEqual(loaded['selected'], dict(eyes='l51', mouth='l58',
                             faceAcc=['mask', 'band', 'p57_064']))
            self.assertTrue(loaded['fangEnabled'])
            self.assertEqual(loaded['layerOrder'], ['mask', 'band'])
            self.assertEqual(loaded['slotMetadata'], slot['slotMetadata'])
            self.assertEqual(path.read_bytes(), original)
            save_wardrobe_presets(path, [loaded])
            self.assertEqual(load_wardrobe_presets(path, defaults), [loaded])

    def test_legacy_cherry_cream_restores_only_missing_pair_in_stock_slots(self):
        catalog = dict(items=[dict(id='p52_031', category='ears'), dict(id='p52_030', category='tail')])
        slots = [dict(name='樱桃奶油', selected=parts, colors={}) for parts in
                 [dict(ears='', tail=[]), dict(ears=['other']), dict(tail='other'), {}]]
        slots[-1]['name'] = '自定义'
        with TemporaryDirectory() as directory:
            path = Path(directory) / 'wardrobe-presets.json'
            save_wardrobe_presets(path, slots)
            before = path.read_bytes()
            restored = load_wardrobe_presets(path, slots, catalog=catalog)
            self.assertEqual(restored[0]['selected'], dict(ears=['p52_031'], tail=['p52_030']))
            self.assertEqual(restored[1:], slots[1:])
            self.assertEqual(path.read_bytes(), before)
            incomplete = dict(items=catalog['items'][:1])
            self.assertEqual(load_wardrobe_presets(path, slots, catalog=incomplete), slots)
            save_wardrobe_presets(path, restored)
            self.assertEqual(load_wardrobe_presets(path, slots, catalog=catalog), restored)

    def test_preset_name_respects_utf16_limit_without_splitting_emoji(self):
        self.assertEqual(wardrobe._preset_name('  ' + '花' * 14 + '🌸尾 '), '花' * 14 + '🌸')
        self.assertEqual(wardrobe._preset_name('花' * 15 + '🌸尾'), '花' * 15)
        self.assertEqual(wardrobe._preset_name('花' * 15 + ' 尾'), '花' * 15)
        self.assertEqual(wardrobe._preset_name('\ud800名字'), '名字')
        self.assertEqual(wardrobe._preset_name('\ufeff　 \ufeff'), '')
        self.assertEqual(wardrobe._preset_name(' \ufeff花🌸\ufeff　'), '花🌸')

    def test_preset_recovery_is_per_slot_and_keeps_original_indices(self):
        defaults = [dict(name=f'Default {n}', selected={'front': 'stock'}, colors={})
                    for n in range(4)]
        first = dict(name='My look', selected={'front': 'custom'}, colors={}, skinTone=2)
        last = dict(name='Last', selected={'eyes': 'l51'}, skinLinks={'ears': False})
        with TemporaryDirectory() as directory:
            path = Path(directory) / 'wardrobe-presets.json'
            save_wardrobe_presets(path, [first, None, dict(selected={}, colors=[]), last])
            original = path.read_bytes()
            recovered = load_wardrobe_presets(path, defaults)
            self.assertEqual(recovered, [first, defaults[1], defaults[2], dict(last, colors={})])
            self.assertEqual(path.read_bytes(), original)
            recovered[1]['selected']['front'] = 'edited'
            self.assertEqual(defaults[1]['selected']['front'], 'stock')
            save_wardrobe_presets(path, recovered)
            self.assertEqual(load_wardrobe_presets(path, defaults), recovered)
            save_wardrobe_presets(path, [first])
            self.assertEqual(load_wardrobe_presets(path, defaults), defaults)

    def test_initial_look_prefers_builtin_cherry_over_user_slot(self):
        first = dict(name='First')
        cherry = dict(name='樱桃奶油', selected={'front': 'original'})
        edited = dict(name='樱桃奶油', selected={'front': 'custom'})
        choose = wardrobe.initial_wardrobe_look
        look = choose([first, cherry], [first, edited])
        self.assertEqual(look, cherry)
        look['selected'].clear()
        self.assertEqual(cherry['selected']['front'], 'original')
        self.assertEqual(choose([first], [first, edited]), edited)
        self.assertEqual(choose([first], [first]), first)

    def test_android_defaults_require_matching_stock_catalog_and_available_parts(self):
        import preview_youzipet as preview
        stock = [{'name': name} for name in ('晴蓝日常', '可可奶茶', '丁香小礼服', '莓糖学院')]
        items = {part: key for look in preview._ANDROID_LOOKS
                 for key, value in look['selected'].items() for part in preview.selected_ids(key, value)}
        data = {'presets': stock, 'palettes': [{'color': c} for c in preview._STOCK_COLORS],
                'items': [{'id': part, 'category': key} for part, key in items.items()]}
        with TemporaryDirectory() as directory:
            root = Path(directory)
            (root / 'data').mkdir()
            (root / 'data/character_catalog.json').write_text(json.dumps(data))
            catalog = wardrobe.load_catalog(root)
            looks = wardrobe.wardrobe_defaults(catalog)
            self.assertEqual([look['name'] for look in looks], ['青莓来信', '丁香晚风', '暮色绒兔', '樱桃奶油'])
            first = looks[0]
            self.assertEqual([catalog['palettes'][index]['color'] for index in (
                first['colors']['back'], first['colors']['sideHair'],
                first['itemColors']['p57_080'], first['itemColors']['l04'])],
                ['#839583', '#8c9c8b', '#e1dce5', '#ede3f2'])
            first['selected'].clear()
            self.assertEqual(wardrobe.wardrobe_defaults(catalog)[0]['selected']['front'], 'p66_086')
            self.assertEqual(catalog['presets'], stock)
            catalog['items'].pop()
            self.assertEqual(wardrobe.wardrobe_defaults(catalog), stock)

    def test_legacy_android_slots_require_stock_catalog_position_and_content(self):
        stock = [dict(name=n) for n in ('晴蓝日常', '可可奶茶', '丁香小礼服', '莓糖学院')]
        catalog = dict(presets=stock, items=[])
        defaults = [dict(name=n, selected={}, colors={})
                    for n in ('青莓来信', '丁香晚风', '暮色绒兔', '樱桃奶油')]
        with TemporaryDirectory() as directory:
            path = Path(directory) / 'slots.json'
            for start in (0, 3):
                old = deepcopy(list(wardrobe._LEGACY_ANDROID_SLOTS[start:start + 3]))
                old[0].pop('hint')
                old.append(defaults[3])
                save_wardrobe_presets(path, old)
                before = path.read_bytes()
                self.assertEqual(load_wardrobe_presets(path, defaults, catalog=catalog), defaults)
                self.assertEqual(path.read_bytes(), before)
                self.assertEqual(load_wardrobe_presets(path, defaults)[2]['name'], '晴蓝日常')
                old[2]['colors']['front'] = 9
                old[0], old[1] = old[1], old[0]
                save_wardrobe_presets(path, old)
                restored = load_wardrobe_presets(path, defaults, catalog=catalog)
                self.assertEqual([slot['name'] for slot in restored],
                                 ['丁香晚风', '奶茶来信', '晴蓝日常', '樱桃奶油'])
                self.assertEqual(restored[2]['colors']['front'], 9)

    def test_legacy_linux_snapshot_updates_only_untouched_stock_slots(self):
        names = ['晴蓝日常', '可可奶茶', '丁香小礼服', '莓糖学院']
        stock = [dict(name=name, selected={'headwear': 'l18', 'hairAcc': ''}, colors={})
                 for name in names]
        catalog = {'presets': stock, 'items': [{'id': 'l18', 'category': 'hairAcc'}]}
        defaults = [dict(name=name, selected={}, colors={})
                    for name in ('青莓来信', '丁香晚风', '暮色绒兔', '樱桃奶油')]
        saved = deepcopy(stock)
        wardrobe.normalize_appearance_parts(saved[0], catalog=catalog)
        self.assertNotEqual(saved[0], stock[0])
        saved[1]['name'] = '我的奶茶'
        saved[3]['colors']['top'] = 7
        with TemporaryDirectory() as directory:
            path = Path(directory) / 'slots.json'
            save_wardrobe_presets(path, saved)
            before = path.read_bytes()
            restored = load_wardrobe_presets(path, defaults, catalog=catalog)
            self.assertEqual(restored[0], defaults[0])
            self.assertEqual(restored[1]['name'], '我的奶茶')
            self.assertEqual(restored[2], defaults[2])
            self.assertEqual(restored[3]['colors'], {'top': 7})
            self.assertEqual(path.read_bytes(), before)
            self.assertEqual(stock[0]['selected']['headwear'], 'l18')
            save_wardrobe_presets(path, restored)
            self.assertEqual(load_wardrobe_presets(path, defaults, catalog=catalog), restored)

    def test_unwritable_preset_does_not_block_saving_other_slots(self):
        defaults = [dict(name=f'Stock {i}', selected={}, colors={}) for i in range(4)]
        with TemporaryDirectory() as directory:
            path = Path(directory) / 'slots.json'
            slots = deepcopy(defaults)
            slots[0].update(name='保留🌸', selected={'front': 'custom'})
            slots[1]['colors']['front'] = float('nan')
            slots[2]['hint'] = '\ud800'
            slots[3]['name'] = '\ud800名字'
            path.write_text(json.dumps(slots), encoding='utf-8')
            original = path.read_bytes()
            restored = load_wardrobe_presets(path, defaults)
            self.assertEqual(path.read_bytes(), original)
            restored[3]['selected']['front'] = 'edited'
            save_wardrobe_presets(path, restored)
            self.assertEqual(load_wardrobe_presets(path, defaults), [
                slots[0], defaults[1], defaults[2],
                dict(name='名字', selected={'front': 'edited'}, colors={})])

    def test_user_preset_slots_round_trip_without_changing_defaults(self):
        defaults = [{'name': 'Preset', 'selected': {'front': 'hair'},
                     'colors': {'front': '#123456'}} for _ in range(4)]
        original_defaults = deepcopy(defaults)
        with TemporaryDirectory() as directory:
            path = Path(directory) / 'config' / 'wardrobe-presets.json'
            self.assertEqual(load_wardrobe_presets(path, defaults), defaults)
            slots = deepcopy(defaults)
            slots[2]['name'] = '新搭配'
            slots[2]['selected']['front'] = 'hair2'
            slots[2]['selected']['headwear'] = ['hat', 'bow']
            slots[2]['itemColors'] = {'hat': 2, 'bow': 4}
            save_wardrobe_presets(path, slots)
            self.assertEqual(load_wardrobe_presets(path, defaults), slots)
            self.assertEqual(defaults, original_defaults)
            path.write_text('{broken')
            self.assertEqual(load_wardrobe_presets(path, defaults), defaults)

    def test_outfit_json_export_is_android_import_compatible(self):
        with TemporaryDirectory() as directory:
            source = {'selected': {'dress': 'd1', 'top': ''},
                      'colors': {'dress': '#abcdef', 'skin': '#123456'}}
            target = Path(directory) / 'shared-outfit.json'
            wardrobe.export_appearance(target, source)
            self.assertEqual(json.loads(target.read_text()), source)
            imported = wardrobe.load_appearance(target)
            self.assertEqual(imported['selected'], source['selected'])
            self.assertEqual(imported['colors'], source['colors'])

    def test_android_png_export_uses_full_transparent_canvas(self):
        with TemporaryDirectory() as directory:
            root = Path(directory)
            parts = root / 'assets/parts'
            parts.mkdir(parents=True)
            sprite_image = Image.new('RGBA', (24, 30))
            sprite_image.putpixel((4, 5), (210, 80, 120, 128))
            sprite_image.save(parts / 'sample.png')
            catalog = {
                'skinIds': [], 'palettes': [],
                'items': [{'id': 'hair', 'category': 'front', 'sprites': ['sprite']}],
                'sprites': [{'id': 'sprite', 'itemId': 'hair', 'src': 'sample.png',
                             'x': 762, 'y': 680, 'w': 24, 'h': 30, 'order': 1}],
            }
            target = root / 'new-folder' / '棉糖搭配.png'
            export_transparent_png(target, root, catalog,
                                   {'selected': {'front': 'hair'}, 'colors': {}}, 0.0)
            with Image.open(target) as exported:
                self.assertEqual(exported.size, PNG_EXPORT_SIZE)
                self.assertEqual(exported.mode, 'RGBA')
                self.assertEqual(exported.getpixel((0, 0))[3], 0)
                self.assertEqual(exported.getpixel((2142, 2876))[3], 0)
                alpha = exported.getchannel('A')
                self.assertGreater(alpha.getbbox()[2], 0)
                self.assertGreater(alpha.getbbox()[3], 0)

    def test_undo_history_keeps_24_distinct_deep_copied_states(self):
        history = []
        palettes = [{'name': 'Original', 'color': ''}]
        same = {'name': 'Renamed', 'selected': {'top': 'a'}, 'colors': {}}
        first = {'name': 'First', 'selected': {'top': 'a'}, 'colors': {}}
        self.assertFalse(wardrobe.push_undo_snapshot(history, first, same, palettes))
        for index in range(wardrobe.UNDO_HISTORY_LIMIT + 2):
            previous = {'name': str(index), 'selected': {'top': str(index)}, 'colors': {}}
            current = {'name': str(index + 1), 'selected': {'top': str(index + 1)}, 'colors': {}}
            self.assertTrue(wardrobe.push_undo_snapshot(history, previous, current, palettes))
        self.assertEqual(len(history), 24)
        self.assertEqual(history[0]['selected']['top'], '2')
        original_snapshot = {'name': 'Snapshot', 'selected': {'top': 'original'},
                             'colors': {}}
        next_state = {'name': 'Next', 'selected': {'top': 'next'}, 'colors': {}}
        copied_history = []
        wardrobe.push_undo_snapshot(copied_history, original_snapshot, next_state, palettes)
        original_snapshot['selected']['top'] = 'mutated'
        self.assertEqual(copied_history[0]['selected']['top'], 'original')

    def test_android_stack_selection_preserves_order_and_limits(self):
        selected = {'headwear': ''}
        wardrobe.select_part(selected, 'headwear', 'hat')
        wardrobe.select_part(selected, 'headwear', 'bow')
        self.assertEqual(selected['headwear'], ['hat', 'bow'])
        wardrobe.select_part(selected, 'headwear', 'hat')
        self.assertEqual(selected['headwear'], ['bow'])
        wardrobe.select_part(selected, 'headwear', 'hat')
        wardrobe.select_part(selected, 'headwear', 'flower')
        wardrobe.select_part(selected, 'headwear', 'pin')
        wardrobe.select_part(selected, 'headwear', 'star')
        self.assertEqual(selected['headwear'], ['bow', 'hat', 'flower', 'pin', 'star'])
        wardrobe.select_part(selected, 'headwear', 'moon')
        self.assertEqual(selected['headwear'], ['bow', 'hat', 'flower', 'pin', 'star'])

    def test_dress_and_separates_follow_android_selection(self):
        parts = dict(top='l41', bottom='pants', topAcc='pin', sleeves='cuffs')
        wardrobe.select_part(parts, 'dress', 'dress-a')
        self.assertEqual(parts, dict(top='', bottom='', topAcc='', sleeves='cuffs', dress='dress-a'))
        wardrobe.select_part(parts, 'top', '')
        self.assertEqual(parts['dress'], 'dress-a')
        wardrobe.select_part(parts, 'bottom', 'pants')
        self.assertEqual((parts['dress'], parts['top']), ('', 'l43'))
        wardrobe.select_part(parts, 'top', 'l42')
        wardrobe.select_part(parts, 'bottom', 'skirt')
        self.assertEqual(parts['top'], 'l42')
        wardrobe.select_part(parts, 'dress', 'dress-b')
        wardrobe.select_part(parts, 'top', 'l41')
        self.assertEqual((parts['dress'], parts['top']), ('', 'l41'))

    def test_concurrent_decode_shares_failure_and_allows_retry(self):
        waiting = Event()

        class SharedDecode(Future):
            def result(self, timeout=None):
                waiting.set()
                return super().result(timeout=3)

        def fail_once(*args):
            self.assertTrue(waiting.wait(3), 'second reader did not join the first')
            raise OSError('temporary decode failure')

        with TemporaryDirectory() as tmp:
            path = Path(tmp) / 'sprite.png'
            Image.new('RGBA', (16, 16), 'blue').save(path)
            with patch.object(wardrobe, 'Future', SharedDecode), \
                    patch.object(Image, 'open', side_effect=fail_once) as read, \
                    ThreadPoolExecutor(max_workers=2) as pool:
                jobs = [pool.submit(wardrobe.load_source_rgba, path) for _ in range(2)]
                for job in jobs:
                    with self.assertRaisesRegex(OSError, 'temporary decode failure'):
                        job.result(timeout=5)
                read.assert_called_once()
            self.assertEqual(wardrobe.load_source_rgba(path).getpixel((0, 0)), (0, 0, 255, 255))

    def test_source_cache_reuses_large_sprites_and_evicts_by_bytes(self):
        with TemporaryDirectory() as tmp, \
                patch.object(wardrobe, '_source_images', wardrobe.OrderedDict()), \
                patch.object(wardrobe, '_source_images_bytes', 0), \
                patch.object(wardrobe, 'SOURCE_CACHE_LIMIT', 3 * 1024 * 1024):
            a, b = (Path(tmp) / name for name in ('a.png', 'b.png'))
            for path in (a, b):
                Image.new('RGBA', (1024, 512), 'red').save(path)
            first = wardrobe.load_source_rgba(a)
            self.assertIs(wardrobe.load_source_rgba(a), first)
            wardrobe.load_source_rgba(b)
            self.assertEqual(wardrobe._source_images_bytes, 2 * 1024 * 1024)
            self.assertIsNot(wardrobe.load_source_rgba(a), first)
            Image.new('RGBA', (8, 8), 'green').save(a)
            self.assertEqual(wardrobe.load_source_rgba(a).size, (8, 8))

    def test_preserved_timestamp_replacement_invalidates_preview_and_bundle(self):
        with TemporaryDirectory() as tmp:
            root = Path(tmp)
            path = root / 'assets/parts/hair.png'
            path.parent.mkdir(parents=True)
            catalog = dict(skinIds=[], palettes=[], items=[
                dict(id='hair', category='front', sprites=['s'])], sprites=[
                dict(id='s', itemId='hair', src=path.name, x=0, y=0, w=64, h=32, order=1)])
            look = dict(selected={'front': 'hair'}, colors={})

            def check_pixels(color):
                rig = prepare_preview_rig(root, catalog, look, (300, 400))
                revisions = {}
                wardrobe._write_tracked_bundle(root, catalog, look, root, Event(), revisions)
                self.assertEqual(revisions, rig['revisions'])
                self.assertTrue(wardrobe._sources_current(revisions))
                self.assertEqual(rig['layers'][0][0].getpixel((2, 2)), color)
                self.assertEqual((root / '0.rgba').read_bytes()[:4], bytes(color))
                self.assertEqual(wardrobe._source_dominant(revisions[path]), color[:3])
                return revisions

            red, blue = (255, 0, 0, 255), (0, 0, 255, 255)
            Image.new('RGBA', (64, 32), red).save(path, compress_level=0)
            revisions = check_pixels(red)
            original = path.stat()
            replacement = path.with_name('replacement.png')
            Image.new('RGBA', (64, 32), blue).save(replacement, compress_level=0)
            os.utime(replacement, ns=(original.st_atime_ns, original.st_mtime_ns))
            replacement.replace(path)
            self.assertEqual(path.stat().st_size, original.st_size)
            self.assertEqual(path.stat().st_mtime_ns, original.st_mtime_ns)
            self.assertFalse(wardrobe._sources_current(revisions))
            check_pixels(blue)

    def test_bundle_reuses_only_untinted_matching_sprite_revisions_and_sizes(self):
        with TemporaryDirectory() as tmp:
            root = Path(tmp)
            src = root / 'assets/parts/sample.png'
            src.parent.mkdir(parents=True)
            Image.new('RGBA', (64, 32), 'white').save(src)
            catalog = {'skinIds': [], 'palettes': [],
                       'items': [{'id': 'a', 'category': 'front', 'sprites': ['s']}],
                       'sprites': [{'id': 's', 'itemId': 'a', 'src': src.name,
                                    'x': 0, 'y': 0, 'w': 64, 'h': 32}]}

            def render(tint, cached=True):
                appearance = {'selected': {'front': 'a'}, 'colors': {'front': tint}}
                loader = wardrobe.load_scaled_sprite if cached else None
                wardrobe.write_outfit_bundle(root, catalog, appearance, root, load_scaled=loader)
                return (root / '0.rgba').read_bytes()

            with patch.object(wardrobe, 'resize_rgba', wraps=wardrobe.resize_rgba) as resize:
                red = render('#ff0000')
                blue = render('#0000ff')
                self.assertNotEqual(red, blue)
                self.assertEqual(blue, render('#0000ff', cached=False))
                self.assertEqual(red, render('#ff0000'))
                self.assertEqual(resize.call_count, 1)
                catalog['sprites'][0]['w'] = 32
                square = render('')
                self.assertEqual(len(square), 156 * 156 * 4)
                self.assertEqual(resize.call_count, 2)
                Image.new('RGBA', (16, 16), 'green').save(src)
                updated = render('')
                self.assertNotEqual(square, updated)
                self.assertEqual(updated, render('', cached=False))
                self.assertEqual(resize.call_count, 3)

    def test_dual_cache_uses_rendered_numeric_indices(self):
        palette = [{'color': ''}] + [{'color': f'#{i:06x}'} for i in range(1, 9)]
        for field in ('heterochromia', 'pupilHeterochromia'):
            def key(left):
                return appearance_key({'selected': {}, 'colors': {},
                                       field: {'enabled': True, 'left': left}}, palette)

            self.assertEqual(key('2.0'), key(2))
            self.assertEqual(key('0x2'), key(2))
            self.assertEqual(key('0_2'), key(7))
            self.assertEqual(key('２'), key(7))
            self.assertNotEqual(key('2.0'), key(7))
            self.assertEqual(key('2.5'), key(7))
            self.assertEqual(key(10 ** 400), key(7))

    def test_gradient_cache_distinguishes_missing_and_explicit_original(self):
        palette = [{'color': ''}] + [{'color': f'#{i:06x}'} for i in range(1, 29)]

        def key(**settings):
            return appearance_key({'selected': {'front': 'hair'}, 'colors': {},
                                   'hairGradient': {'enabled': True, **settings}}, palette)

        self.assertEqual(key(), key(to=28))
        self.assertNotEqual(key(), key(to=0))
        for value in (None, '', '  ', False):
            self.assertEqual(key(to=value), key(to=0))
        for value in ('0x10', '0b10000', '0o20', '000016'):
            self.assertEqual(key(to=value), key(to=16))
        self.assertEqual(key(to='1_6'), key())

    def test_invalid_gradient_direction_uses_vertical_cache_key(self):
        palette = [{'color': ''}, {'color': '#3377cc'}]

        def key(direction):
            return appearance_key({'selected': {'front': 'hair'}, 'colors': {},
                                   'hairGradient': {'enabled': True, 'to': 1,
                                                    'direction': direction}}, palette)

        self.assertEqual(key([]), key('vertical'))
        self.assertEqual(key({}), key('vertical'))
        self.assertNotEqual(key('horizontal'), key('vertical'))

    def test_fang_toggle_preserves_custom_mouth_slot_but_changes_drawn_sheet(self):
        ids = ['body', 'l56', 'p52_069']
        catalog = dict(skinIds=['body'], palettes=[],
                       groups=[dict(key='mouth', ids=ids[1:])],
                       items=[dict(id=k, category='skin' if k == 'body' else 'mouth', sprites=[k])
                              for k in ids],
                       sprites=[dict(id=k, itemId=k, order=z) for z, k in enumerate(ids)])
        look = dict(selected={'mouth': 'l56'}, colors={}, layerOrder=['l56', 'body'])
        for enabled in (True, False):
            look['fangEnabled'] = enabled
            look['layerOrder'] = wardrobe.ordered_layer_ids(catalog, look)
            self.assertEqual(look['layerOrder'], ['l56', 'body'])
            drawn = [s['id'] for s, *_ in wardrobe.outfit_layers(catalog, look)]
            self.assertEqual(drawn, ['body', 'p52_069' if enabled else 'l56'])

    def test_closed_eyes_keep_selected_details_in_editor_order_only(self):
        parts = [('l51', 'eyes'), ('l54', 'eyes'), ('white', 'eyeWhite'),
                 ('left', 'pupil'), ('right', 'pupil'), ('shine', 'eyeHighlight')]
        catalog = {'skinIds': [], 'palettes': [{'color': ''}],
                   'items': [dict(id=k, category=c, sprites=[k]) for k, c in parts],
                   'sprites': [dict(id=k, itemId=k, order=i) for i, (k, _) in enumerate(parts)]}
        look = {'selected': {'eyes': 'l54', 'pupil': ['left', 'right'],
                             'eyeWhite': 'white', 'eyeHighlight': ['shine']},
                'colors': {}, 'layerOrder': ['white', 'l51', 'right', 'shine', 'left']}
        look['layerOrder'] = wardrobe.ordered_layer_ids(catalog, look)
        self.assertEqual(look['layerOrder'], ['l54', 'white', 'right', 'shine', 'left'])
        self.assertEqual([row[0]['id'] for row in wardrobe.outfit_layers(catalog, look)], ['l54'])
        look['selected']['eyes'] = 'l51'
        self.assertEqual(wardrobe.ordered_layer_ids(catalog, look),
                         ['l51', 'white', 'right', 'shine', 'left'])

    def test_layer_owners_scan_only_once_for_legacy_sprites(self):
        scans = []

        class Items(list):
            def __iter__(self):
                scans.append(True)
                return super().__iter__()

        catalog = {'items': Items([dict(id='hat', sprites=['a', 'b'])])}
        layers = [({'id': 'a', 'itemId': 'bow'}, None, False, 2),
                  ({'id': 'c', 'itemId': 'hair'}, None, False, 2)]
        with patch.object(wardrobe, 'editor_layers', return_value=layers):
            self.assertEqual(wardrobe.ordered_layer_ids(catalog, {}), ['bow', 'hair'])
            self.assertEqual(len(scans), 0)
            layers.extend([({'id': 'a'}, None, False, 1), ({'id': 'b'}, None, False, 3)])
            self.assertEqual(wardrobe.ordered_layer_ids(catalog, {}), ['hat', 'bow', 'hair'])
            self.assertEqual(len(scans), 1)

    def test_layer_order_invalidates_preview_and_undo(self):
        before = {'selected': {}, 'colors': {}, 'layerOrder': ['hat', 'hair']}
        after = dict(before, layerOrder=['hair', 'hat'])
        history = []
        wardrobe.push_undo_snapshot(history, before, after, [])
        self.assertEqual(history, [before])
        self.assertEqual(appearance_key(after, []),
                         appearance_key(dict(after, layerOrder=['hair', 'hat', 'hair']), []))

    def test_category_palette_numeric_values_and_legacy_hex_are_distinct(self):
        palette = [{'color': ''}, {'color': '#abcdef'}]
        def key(value):
            return appearance_key(dict(selected={}, colors={'front': value}), palette)

        for value in (1.0, '1.0', ' 1e0 ', '0x1', '0b1', '0o1'):
            self.assertEqual(key(value), key('#abcdef'), value)
        for invalid in (123456, 1.25, '1.2', '1_0', 'Infinity', 'NaN', '1e999', -1):
            self.assertEqual(key(invalid), key(''), invalid)
        self.assertEqual(key('123456'), key('#123456'))
        self.assertNotEqual(key('123456'), key(''))
        self.assertEqual(key('abcdef'), key('#abcdef'))

    def test_item_dye_cache_matches_android_numeric_integer_semantics(self):
        palette = [{'color': ''}, {'color': '#ff0000'}]
        base = dict(selected=dict(headwear='hat'), colors={})
        def key(value):
            return appearance_key(dict(base, itemColors={'hat': value}), palette)

        self.assertEqual(key(1.0), key(1))
        self.assertEqual(key(-0.0), key(0))
        self.assertNotEqual(key(0), appearance_key(base, palette))
        for invalid in (True, False, '1', 1.1, -1, 2.0, float('inf'), float('nan')):
            self.assertEqual(key(invalid), appearance_key(base, palette))

    def test_outfit_key_compares_rendered_colors_and_empty_slots(self):
        palette = [{'color': ''}, {'color': '#3377cc'}]
        before = {'selected': {'front': 'hair'}, 'colors': {'front': 1, 'back': '0'}}
        restored = {'selected': {'front': 'hair', 'back': ''},
                    'colors': {'front': '3377CC', 'skin': ''}}
        original = deepcopy(before)
        key = appearance_key(before, palette)
        self.assertEqual(key, appearance_key(restored, palette))
        self.assertEqual(before, original)
        restored['colors']['skin'] = '#ffccaa'
        self.assertNotEqual(key, appearance_key(restored, palette))
        restored['colors']['skin'] = ''
        restored['selected']['back'] = 'ponytail'
        self.assertNotEqual(key, appearance_key(restored, palette))
        restored['selected']['back'] = ''
        restored['itemColors'] = {'hat-a': 1}
        self.assertNotEqual(key, appearance_key(restored, palette))
        self.assertEqual(appearance_key(restored, palette), appearance_key(
            {**restored, 'itemColors': {'hat-a': 1, 'invalid': 9}}, palette))

    def test_quit_with_pending_outfit_marker_does_not_restart(self):
        with TemporaryDirectory() as directory:
            config = Path(directory)
            marker = config / 'nes-youzipet' / 'reload-after-wardrobe'
            launches = []
            binary = sys.executable

            def start_pet(**kwargs):
                launches.append(kwargs['binary'])
                kwargs['run'](['pet'])

            def runner(_command, *, pass_fds):
                self.assertEqual(pass_fds, (123,))
                self.assertEqual(Path(os.environ['YOUZIPET_RELOAD_MARKER']), marker)
                marker.write_text('reload', encoding='ascii')

            with (patch.dict(os.environ, {'XDG_CONFIG_HOME': str(config),
                                          'YOUZIPET_BIN': binary}, clear=True),
                  patch.object(sys, 'argv', ['launch.py', str(config)]),
                  patch.object(app_launcher, 'instance_lock', return_value=123),
                  patch('launch.os.close'),
                  patch('preview_youzipet.main', side_effect=start_pet),
                  patch('pet_tray.run_with_optional_tray', side_effect=runner)):
                app_launcher.main()

            self.assertEqual(launches, [Path(binary).resolve()])
            self.assertFalse(marker.exists())

    def test_wardrobe_launch_paths_keep_art_and_launcher_separate(self):
        with TemporaryDirectory() as directory:
            checkout = Path(directory) / 'art checkout'
            observed = {}

            def open_wardrobe(root, _appearance_path):
                observed['root'] = root
                observed['checkout_env'] = os.environ.get('YOUZIPET_CHECKOUT')
                observed['launcher_env'] = os.environ.get('YOUZIPET_LAUNCHER')

            with patch.dict(os.environ, {}, clear=True), \
                    patch.object(sys, 'argv', [str(app_launcher.HERE / 'launch.py'),
                                               str(checkout), '--wardrobe']), \
                    patch('wardrobe.open_wardrobe', side_effect=open_wardrobe), \
                    patch.object(app_launcher, 'instance_lock', return_value=123), \
                    patch('launch.os.close'):
                app_launcher.main()

            self.assertEqual(observed['root'], checkout.resolve())
            self.assertEqual(observed['checkout_env'], str(checkout.resolve()))
            self.assertEqual(observed['launcher_env'], str((app_launcher.HERE / 'launch.py').resolve()))

    def test_launcher_prepares_default_and_trial_bundles(self):
        with TemporaryDirectory() as directory:
            base = Path(directory)
            checkout = base / 'art checkout'
            (checkout / 'data').mkdir(parents=True)
            parts = checkout / 'assets/parts'
            parts.mkdir(parents=True)
            Image.new('RGBA', (4, 4), 'white').save(parts / 'sample.png')
            catalog = {
                'presets': [{'name': name, 'selected': {'front': 'hair'}, 'colors': colors}
                            for name, colors in [('Default', {}), ('丁香小礼服', {'front': '#ff0000'})]],
                'skinIds': [], 'palettes': [],
                'items': [{'id': 'hair', 'category': 'front', 'sprites': ['sample']}],
                'sprites': [{'id': 'sample', 'src': 'sample.png', 'x': 0, 'y': 0, 'w': 4, 'h': 4}],
            }
            (checkout / 'data/character_catalog.json').write_text(json.dumps(catalog))
            argv = ['launch.py', str(checkout)]
            env = {'XDG_RUNTIME_DIR': directory, 'XDG_CONFIG_HOME': str(base / 'config'),
                   'YOUZIPET_BIN': str(base / 'missing')}
            with patch.dict(os.environ, env, clear=True), redirect_stdout(io.StringIO()) as output:
                with patch.object(sys, 'argv', [*argv, '--list-presets']):
                    app_launcher.main()
                self.assertEqual(output.getvalue().splitlines(), ['Default', '丁香小礼服'])
                self.assertFalse((base / 'nes-youzipet').exists())
                os.environ['YOUZIPET_BIN'] = sys.executable
                for options in ([], ['--preset', '丁香小礼服', '--static']):
                    def inspect_bundle(command, *, pass_fds):
                        self.assertEqual(len(pass_fds), 1)
                        bundle = Path(command[1])
                        self.assertTrue((bundle / 'layers.txt').is_file())
                        self.assertEqual(command[2:], ['--static'] if options else [])
                        pixel = (bundle / '0.rgba').read_bytes()[:4]
                        self.assertEqual(pixel == b'\xff' * 4, not options)
                        self.assertEqual((bundle / 'trial-appearance.json').exists(), bool(options))

                    with (patch.object(sys, 'argv', [*argv, *options]),
                          patch('pet_tray.run_with_optional_tray', side_effect=inspect_bundle) as run):
                        app_launcher.main()
                        run.assert_called_once()
                        self.assertFalse(Path(run.call_args.args[0][1]).exists())
                self.assertFalse(app_launcher.saved_appearance_path().exists())

    def test_standalone_wardrobe_requests_reload_after_close(self):
        with TemporaryDirectory() as directory:
            config = Path(directory) / 'config'
            checkout = Path(directory) / 'art'
            marker = config / 'nes-youzipet' / 'reload-after-wardrobe'
            with patch.dict(os.environ, {'XDG_CONFIG_HOME': str(config)}, clear=True), \
                    patch.object(sys, 'argv', [str(app_launcher.HERE / 'launch.py'),
                                                str(checkout), '--wardrobe']), \
                    patch.object(app_launcher, 'instance_lock', return_value=None), \
                    patch('wardrobe.open_wardrobe', return_value=True):
                app_launcher.main()
            self.assertEqual(marker.read_text(encoding='ascii'), 'reload\n')
            self.assertEqual(list(marker.parent.iterdir()), [marker])

    def test_warm_wardrobe_only_requests_reload_when_it_saves_a_change(self):
        with TemporaryDirectory() as directory:
            config = Path(directory)
            marker = config / 'nes-youzipet' / 'reload-after-wardrobe'
            for changed in (False, True):
                with (patch.dict(os.environ, {'XDG_CONFIG_HOME': str(config)}, clear=True),
                      patch.object(sys, 'argv', ['launch.py', str(config), '--wardrobe-warm']),
                      patch.object(app_launcher, 'instance_lock') as lock,
                      patch('wardrobe.open_wardrobe', return_value=changed) as wardrobe):
                    app_launcher.main()
                    lock.assert_not_called()
                    self.assertIs(wardrobe.call_args.kwargs['show_pipe'], sys.stdin)
                self.assertEqual(marker.exists(), changed)

    def test_wardrobe_without_running_pet_does_not_leave_reload_marker(self):
        with TemporaryDirectory() as directory:
            config = Path(directory) / 'config'
            checkout = Path(directory) / 'art'
            marker = config / 'nes-youzipet' / 'reload-after-wardrobe'
            with patch.dict(os.environ, {'XDG_CONFIG_HOME': str(config)}, clear=True), \
                    patch.object(sys, 'argv', [str(app_launcher.HERE / 'launch.py'),
                                                str(checkout), '--wardrobe']), \
                    patch.object(app_launcher, 'instance_lock', return_value=123), \
                    patch('launch.os.close'), \
                    patch('wardrobe.open_wardrobe', return_value=True):
                app_launcher.main()
            self.assertFalse(marker.exists())

    def test_ear_motion_rebounds_and_follows_flipped_accessory(self):
        from wardrobe import _ear_droop, _ear_preview_angle
        self.assertEqual([_ear_droop(t, 16) for t in (-1, 0, .15, .30, .40, .43, 1.66)],
                         [0, 0, 8, 16, 16, 16, 0])
        self.assertLess(_ear_droop(.65, 16), 0)
        self.assertLess(_ear_preview_angle(0, .9), -3)
        self.assertLess(abs(_ear_preview_angle(1, .9)), .36)
        with TemporaryDirectory() as directory:
            root = Path(directory)
            parts = root / 'assets/parts'
            parts.mkdir(parents=True)
            Image.new('RGBA', (200, 100), 'red').save(parts / 'ears.png')
            catalog = dict(skinIds=[], canvas=[1525, 2048], palettes=[dict(color='')],
                           items=[dict(id='a', category='ears', sprites=['a'])],
                           sprites=[dict(id='a', itemId='a', src='ears.png', x=662, y=500,
                                         w=200, h=100, order=1, baseLum=100, bone='head')])
            look = dict(selected=dict(ears=['a']), colors={}, headwearOffsets={
                'a': dict(flip=True, rotation=90, x=10, y=-20)})
            rig = prepare_preview_rig(root, catalog, look, (1525, 2048), native_canvas=True)
            self.assertEqual(rig['ears'], {0: (0, (734, 596), -1), 1: (1, (734, 464), -1)})
            wardrobe.write_outfit_bundle(root, catalog, look, root, animate_ears=True)
            rows = (root / 'ears.txt').read_text().splitlines()
            self.assertEqual(len(rows), 2)
            for index, row in enumerate(rows):
                layer, side, x, y, sign = row.split()
                self.assertEqual((int(layer), int(side), int(sign)), (index, index, -1))
                self.assertAlmostEqual(float(x), 38 + (734 - 662) * 1.06)
                self.assertAlmostEqual(float(y), 62 + (rig['ears'][index][1][1] - 500) * 1.06)
            wardrobe.write_outfit_bundle(root, catalog, look, root)
            self.assertEqual((root / 'ears.txt').read_text(), '')
            first = render_preview_rig_frame(rig, 0)
            frame = render_preview_rig_frame(rig, 1.15)
            self.assertIs(frame, render_preview_rig_frame(rig, 1.15))
            restored = wardrobe._restore_preview(wardrobe._preview_geometry(rig),
                                                 first, rig['revisions'])
            self.assertIsNot(restored['cancel'], rig['cancel'])
            self.assertIsNot(restored['transformed'], rig['transformed'])
            self.assertEqual(render_preview_rig_frame(restored, 1.15).tobytes(), frame.tobytes())
            self.assertGreater(rig['transformed'][0][0][-1], 150)
            # 1.15s snaps to frame 13 (1.108s), before the delayed ear peaks.
            self.assertEqual(rig['transformed'][1][0][-1], -120)
            self.assertNotEqual(frame.tobytes(), render_preview_rig_frame(rig, 0).tobytes())

    def test_preview_rig_bakes_android_heterochromia_before_scaling(self):
        with TemporaryDirectory() as directory:
            root = Path(directory)
            parts = root / 'assets/parts'
            parts.mkdir(parents=True)
            eye = Image.new('RGBA', (5, 1))
            eye.putdata([(100, 100, 100, 255), (100, 100, 100, 127),
                         (100, 100, 100, 255), (225, 225, 225, 255),
                         (0, 0, 0, 0)])
            eye.save(parts / 'eye.png')
            catalog = {
                'skinIds': [], 'canvas': [1525, 2048],
                'palettes': [{'color': ''}] + [
                    {'color': '#%02x%02x%02x' % (i * 9, i * 7, i * 5)}
                    for i in range(1, 10)],
                'items': [{'id': 'l51', 'category': 'eyes', 'normalEyes': True,
                           'sprites': ['eye']}],
                'sprites': [{'id': 'eye', 'itemId': 'l51', 'src': 'eye.png',
                             'x': 760, 'y': 500, 'w': 5, 'h': 1, 'order': 1,
                             'baseLum': 100, 'bone': 'head'}],
            }
            appearance = {'selected': {'eyes': 'l51'}, 'colors': {'eyes': 8},
                          'heterochromia': {'enabled': True, 'left': 7, 'right': 5}}
            rig = prepare_preview_rig(root, catalog, appearance, size=(1525, 2048),
                                      native_canvas=True)
            image = rig['layers'][0][0]
            self.assertNotEqual(image.getpixel((0, 0))[:3], image.getpixel((4, 0))[:3])
            self.assertEqual(image.getpixel((1, 0))[3], 127)
            self.assertNotEqual(image.getpixel((3, 0))[:3], (225, 225, 225))
            self.assertEqual(image.getpixel((4, 0)), (0, 0, 0, 0))

    def test_paired_tail_clips_at_canvas_center_without_mutating_cached_pixels(self):
        image = Image.new('RGBA', (8, 2), 'red')
        item = dict(id='l10', category='ponytail')
        for left, right, expected in [(True, False, (0, 0, 2, 2)), (False, True, (2, 0, 8, 2)),
                                      (False, False, None), (0, None, (0, 0, 8, 2))]:
            outfit = {'ponytailSides': {'l10': dict(left=left, right=right)}}
            clipped = wardrobe.clip_tail(image, dict(x=761), item, outfit, dict(canvas=[1525, 2048]), 2)
            self.assertEqual(clipped.getbbox(), expected)
            self.assertEqual(image.getbbox(), (0, 0, 8, 2))

    def test_native_category_shading_matches_export_and_preserves_teeth(self):
        with TemporaryDirectory() as directory:
            root = Path(directory)
            parts = root / 'assets/parts'
            parts.mkdir(parents=True)
            source = Image.new('RGBA', (212, 156), (100, 100, 100, 127))
            source.putpixel((1, 0), (231, 240, 255, 255))
            source.save(parts / 'face.png')
            subdued = ('eyes', 'brows', 'mouth', 'glasses')
            full_strength = ('pupil', 'eyeWhite', 'eyeHighlight', 'faceAcc', 'top', 'bottom',
                             'dress', 'sleeves', 'topAcc', 'legAcc', 'gloves', 'shoes',
                             'headwear', 'hairAcc', 'ears', 'humanEars', 'tail', 'wings', 'hairHighlight')
            fixed_base = ('streak', 'front', 'back', 'ponytail', 'tuft', 'sideHair')
            for category in subdued + full_strength + fixed_base:
                key = 'p52_069' if category == 'mouth' else 'sample'
                item = dict(id=key, category=category, sprites=['face'])
                sprite = dict(id='face', itemId=key, src='face.png', x=0, y=0,
                              w=212, h=156, baseLum=100, order=1)
                catalog = dict(skinIds=[], palettes=[dict(color=''), dict(color='#ff0000')],
                               items=[item], sprites=[sprite])
                if category in ('pupil', 'eyeWhite'):
                    catalog['items'].append(dict(id='l51', category='eyes', sprites=[]))
                outfit = dict(selected={'eyes': 'l51', category: key}, colors={category: 1})
                rig = prepare_preview_rig(root, catalog, outfit, (1525, 2048), native_canvas=True)
                image = rig['layers'][0][0]
                red = 177 if category in subdued else 243
                # Hair and streak use 162 instead of the sprite's 100.
                expected = (194, 0, 0, 127) if category in fixed_base else (red, 8, 8, 127)
                self.assertEqual(image.getpixel((0, 0)), expected, category)
                if category == 'mouth':
                    self.assertEqual(image.getpixel((1, 0)), source.getpixel((1, 0)))
                wardrobe.write_outfit_bundle(root, catalog, outfit, root)
                self.assertEqual((root / '0.rgba').read_bytes()[:8], image.tobytes()[:8])

    def test_rounded_eye_preview_matches_bundle_without_transparent_color_bleed(self):
        with TemporaryDirectory() as directory:
            root = Path(directory)
            parts = root / 'assets/parts'
            parts.mkdir(parents=True)
            eye = Image.new('RGBA', (212, 156), (255, 0, 0, 0))
            eye.paste((0, 255, 0, 255), (40, 30, 172, 126))
            eye.save(parts / 'eye.png')
            item = dict(id='u141_closed', category='eyes', sprites=['eye'], roundEdges=True)
            sprite = dict(id='eye', itemId=item['id'], src='eye.png', x=0, y=0,
                          w=212, h=156, order=1, bone='head')
            catalog = dict(skinIds=[], items=[item], sprites=[sprite], palettes=[], canvas=[1525, 2048])
            outfit = dict(selected={'eyes': item['id']}, colors={})
            def preview():
                rig = prepare_preview_rig(root, catalog, outfit, (1525, 2048), native_canvas=True)
                return rig['layers'][0][0]
            rounded = preview()
            edge = rounded.getpixel((39, 78))
            self.assertEqual(edge[:3], (0, 255, 0))
            self.assertTrue(0 < edge[3] < 128)
            self.assertEqual(rounded.getpixel((106, 78)), (0, 255, 0, 255))
            wardrobe.write_outfit_bundle(root, catalog, outfit, root)
            # This sprite lies entirely left of the canvas midline (x=0..212).
            rows = [line.split() for line in (root / 'layers.txt').read_text().splitlines()]
            self.assertEqual([(row[3], row[7]) for row in rows], [('212', '1'), ('212', '13')])
            for i in range(len(rows)):
                exported = Image.frombytes('RGBA', rounded.size, (root / f'{i}.rgba').read_bytes())
                # Preview composites onto a transparent bone, clearing hidden RGB at alpha zero.
                visible = Image.alpha_composite(Image.new('RGBA', rounded.size), exported)
                self.assertEqual(visible.tobytes(), rounded.tobytes())
            item['fixedColor'] = True
            self.assertEqual(preview().getchannel('A').tobytes(), eye.getchannel('A').tobytes())

    def test_flip_uses_item_center_before_translation(self):
        item = {'id': 'hat', 'category': 'headwear', 'sprites': ['a', 'b']}
        sprites = [{'id': 'a', 'x': 10, 'w': 2, 'y': 0, 'h': 1},
                   {'id': 'b', 'x': 17, 'w': 3, 'y': 0, 'h': 1}]
        base = {'selected': {'headwear': 'hat'}, 'colors': {}}
        moved = dict(base, headwearOffsets={'hat': {'flip': True, 'x': 5}})
        image = Image.new('RGBA', (2, 1))
        image.putpixel((0, 0), (12, 34, 56, 78))
        for sprite, expected in zip(sprites, (23, 15)):
            result, dx, dy = wardrobe.transform_accessory(
                image, sprite, item, moved, {'sprites': sprites})
            self.assertEqual((sprite['x'] + dx, dy), (expected, 0))
            self.assertEqual(result.getpixel((1, 0)), (12, 34, 56, 78))
        self.assertEqual(image.getpixel((1, 0)), (0, 0, 0, 0))
        moved['headwearOffsets']['hat']['x'] = 0
        self.assertNotEqual(appearance_key(base, []), appearance_key(moved, []))

    def test_rotation_after_flip_preserves_scaled_layer_center(self):
        item = {'id': 'hat', 'category': 'headwear', 'sprites': ['a', 'b']}
        sprites = [{'id': key, 'x': x, 'y': 0, 'w': 2, 'h': 1}
                   for key, x in [('a', 0), ('b', 8)]]
        image = Image.new('RGBA', (4, 2))
        image.putpixel((0, 0), (12, 34, 56, 78))
        appearance = {'headwearOffsets': {'hat': {'flip': True, 'rotation': 90, 'x': 2}}}
        result, dx, dy = wardrobe.transform_accessory(
            image, sprites[0], item, appearance, {'sprites': sprites}, 2, 2)
        self.assertEqual(result.size, (2, 4))
        self.assertEqual(result.getpixel((1, 3)), (12, 34, 56, 78))
        self.assertAlmostEqual(dx + result.width / 4, 7)
        self.assertAlmostEqual(dy + result.height / 4, 4.5)

    def test_linked_side_hair_samples_only_opaque_front_pixels(self):
        with TemporaryDirectory() as directory:
            root = Path(directory)
            parts = root / 'assets/parts'
            parts.mkdir(parents=True)
            front = Image.new('RGBA', (3, 1), (255, 0, 0, 240))
            front.putpixel((1, 0), (20, 40, 60, 255))
            front.save(parts / 'front.png')
            Image.new('RGBA', (1, 1), (162, 162, 162, 123)).save(parts / 'sideHair.png')
            keys = ('front', 'sideHair')
            catalog = {'skinIds': [], 'palettes': [{'color': ''}],
                       'items': [dict(id=k, category=k, sprites=[k]) for k in keys],
                       'sprites': [dict(id=k, itemId=k, src=k + '.png', x=i * 4, y=0,
                                        w=1, h=1, order=i, bone=k, baseLum=100) for i, k in enumerate(keys)]}
            outfit = {'selected': {'front': 'front', 'sideHair': ['sideHair']},
                      'colors': {'sideHair': '#ff0000'}, 'sideHairFollowsFront': True}
            path = root / 'outfit.json'
            export_appearance(path, outfit)
            loaded = wardrobe.load_appearance(path)
            self.assertTrue(loaded['sideHairFollowsFront'])
            rig = prepare_preview_rig(root, catalog, loaded, (1525, 2048), native_canvas=True)
            self.assertEqual(rig['layers'][1][0].getpixel((0, 0)), (20, 40, 60, 123))
            revisions = {}
            cancel = Event()
            cancel.set()
            self.assertIsNone(wardrobe._write_tracked_bundle(root, catalog, loaded, root, cancel, revisions))
            self.assertFalse(revisions)
            cancel.clear()
            with patch.object(wardrobe, 'dominant_opaque_color',
                              wraps=wardrobe.dominant_opaque_color) as scan:
                prepare_preview_rig(root, catalog, loaded, (300, 400))
                wardrobe._write_tracked_bundle(root, catalog, loaded, root, cancel, revisions)
                self.assertEqual(set(revisions), {parts / 'front.png', parts / 'sideHair.png'})
                self.assertTrue(wardrobe._sources_current(revisions))
                side = parts / 'sideHair.png'
                stamp = side.stat().st_mtime_ns + 2_000_000_000
                os.utime(side, ns=(stamp, stamp))
                self.assertFalse(wardrobe._sources_current(revisions))
                scan.assert_not_called()
                front.putpixel((1, 0), (90, 60, 30, 255))
                path = parts / 'front.png'
                front.save(path)
                stamp = path.stat().st_mtime_ns + 2_000_000_000
                os.utime(path, ns=(stamp, stamp))
                updated = prepare_preview_rig(root, catalog, loaded, (1525, 2048), native_canvas=True)
                scan.assert_called_once()
                self.assertEqual(updated['layers'][1][0].getpixel((0, 0)), (90, 60, 30, 123))
            self.assertNotEqual(appearance_key(outfit, []),
                                appearance_key(dict(outfit, sideHairFollowsFront=False), []))
            loaded['colors']['front'] = '#00ff00'
            layers = wardrobe.outfit_layers(catalog, loaded)
            self.assertEqual(layers[0][1], layers[1][1])
            catalog['palettes'].append({'color': '#0000ff'})
            for gradient, expected in [(False, (13, 248, 13, 123)), (True, (13, 13, 248, 123))]:
                loaded['hairGradient'] = {'enabled': gradient, 'from': 1, 'to': 1}
                rig = prepare_preview_rig(root, catalog, loaded, (1525, 2048), native_canvas=True)
                self.assertEqual(rig['layers'][1][0].getpixel((0, 0)), expected)

    def test_preview_rig_bakes_android_item_colors(self):
        with TemporaryDirectory() as directory:
            root = Path(directory)
            parts = root / 'assets/parts'
            parts.mkdir(parents=True)
            source = (80, 90, 100, 127)
            Image.new('RGBA', (2, 2), source).save(parts / 'hat.png')
            catalog = {
                'skinIds': [], 'canvas': [1525, 2048],
                'palettes': [{'color': ''}, {'color': '#ff0000'}],
                'items': [{'id': 'hat', 'category': 'headwear', 'sprites': ['hat-sprite']}],
                'sprites': [{'id': 'hat-sprite', 'itemId': 'hat', 'src': 'hat.png',
                             'x': 0, 'y': 0, 'w': 2, 'h': 2, 'order': 1,
                             'baseLum': 100, 'bone': 'root'}],
            }
            appearance = {'selected': {'headwear': 'hat'}, 'colors': {},
                          'itemColors': {'hat': 1}}
            rig = prepare_preview_rig(root, catalog, appearance, size=(1525, 2048),
                                      native_canvas=True)
            pixel = rig['layers'][0][0].getpixel((0, 0))
            self.assertNotEqual(pixel[:3], source[:3])
            self.assertEqual(pixel[3], source[3])
            palette = catalog['palettes']
            moved = dict(appearance, headwearOffsets={'hat': {'x': 10, 'y': -20}})
            self.assertNotEqual(appearance_key(appearance, palette), appearance_key(moved, palette))
            shifted = prepare_preview_rig(root, catalog, moved, size=(1525, 2048), native_canvas=True)
            self.assertEqual(shifted['layers'][0][1:3], (10, -20))
            self.assertEqual(shifted['pivots'], rig['pivots'])
            invalid = dict(appearance, headwearOffsets={'hat': {'x': 'NaN', 'y': 10 ** 400}})
            self.assertEqual(appearance_key(appearance, palette), appearance_key(invalid, palette))

    def test_paused_warmer_resumes_and_can_be_canceled_while_paused(self):
        rig = {'cancel': Event(), 'frames': {}}
        first, second = Event(), Event()
        keys = []

        def render(rig, seconds):
            keys.append(wardrobe._preview_frame_key(seconds))
            rig['warm_allowed'].clear()
            (first if len(keys) == 1 else second).set()

        with patch.object(wardrobe, 'render_preview_rig_frame', render):
            worker = wardrobe.warm_preview_rig(rig, 0.0)
            self.assertTrue(first.wait(2))
            self.assertFalse(second.wait(0.05))
            wardrobe._cancel_preview_rig(rig)
            worker.join(2)
            self.assertFalse(worker.is_alive())
            self.assertEqual(keys, [0])

            rig = {'cancel': Event(), 'frames': {}}
            first.clear()
            second.clear()
            keys.clear()
            worker = wardrobe.warm_preview_rig(rig, 0.0)
            try:
                self.assertTrue(first.wait(2))
                self.assertFalse(second.wait(0.05))
                rig['warm_allowed'].set()
                self.assertTrue(second.wait(2))
            finally:
                wardrobe._cancel_preview_rig(rig)
                worker.join(2)
            self.assertFalse(worker.is_alive())
            self.assertEqual(keys, [0, 1])

    def test_preview_rig_animates_head_hair_and_root_without_mutating_layers(self):
        with TemporaryDirectory() as directory:
            root = Path(directory)
            (root / 'assets/parts').mkdir(parents=True)
            sprites = [
                {'id': 'body-sprite', 'src': 'assets/parts/body.png', 'order': 1,
                 'x': 700, 'y': 1100, 'w': 120, 'h': 200, 'bone': 'root'},
                {'id': 'head-sprite', 'src': 'assets/parts/head.png', 'order': 2,
                 'x': 700, 'y': 850, 'w': 120, 'h': 120, 'bone': 'head'},
                {'id': 'hair-sprite', 'src': 'assets/parts/hair.png', 'order': 3,
                 'x': 680, 'y': 750, 'w': 160, 'h': 100, 'bone': 'hair'},
            ]
            items = [
                {'id': 'body', 'sprites': ['body-sprite'], 'category': 'body'},
                {'id': 'face', 'sprites': ['head-sprite'], 'category': 'eyes'},
                {'id': 'hair', 'sprites': ['hair-sprite'], 'category': 'hair'},
            ]
            colors = [(220, 70, 70, 255), (70, 220, 70, 255), (70, 70, 220, 255)]
            for sprite, color in zip(sprites, colors):
                Image.new('RGBA', (sprite['w'], sprite['h']), color).save(
                    root / 'assets/parts' / Path(sprite['src']).name)
            catalog = {'skinIds': [], 'items': items, 'sprites': sprites, 'palettes': []}
            appearance = {'selected': {'body': 'body', 'eyes': 'face', 'hair': 'hair'},
                          'colors': {}}
            rig = prepare_preview_rig(root, catalog, appearance, (160, 200))
            cached_before = [layer[0].tobytes() for layer in rig['layers']]
            resting = render_preview_rig_frame(rig, 0.0)
            resting_again = render_preview_rig_frame(rig, 0.0)
            breathing = render_preview_rig_frame(rig, 60.0 / 88.0)
            self.assertIs(resting, resting_again)
            self.assertEqual(len(rig['frames']), 2)
            self.assertEqual(resting.size, (160, 200))
            self.assertEqual(breathing.size, (160, 200))
            self.assertNotEqual(resting.tobytes(), breathing.tobytes())
            self.assertEqual([layer[0].tobytes() for layer in rig['layers']], cached_before)
            scale_y, head_degrees, hair_degrees = breath_pose(60.0 / 88.0)
            self.assertAlmostEqual(scale_y, 1.012, places=6)
            self.assertAlmostEqual(head_degrees, 1.5, places=6)
            self.assertAlmostEqual(hair_degrees, math.sin(math.pi / 2 - 0.5) * 0.5, places=6)
            self.assertEqual(rig['pivots']['root'], (80, 188))
            self.assertAlmostEqual(rig['pivots']['head'][1], 188 - (1684 - 985) * 160 / 1430)
            without_hair = deepcopy(appearance)
            without_hair['selected'].pop('hair')
            cropped = prepare_preview_rig(root, catalog, without_hair, (160, 200))
            self.assertEqual(cropped['pivots'], rig['pivots'])
            self.assertEqual(cropped['layers'][0][1:], rig['layers'][0][1:])
            self.assertEqual(cropped['layers'][0][0].size, rig['layers'][0][0].size)
            self.assertEqual([layer[3] for layer in rig['layers']], ['root', 'head', 'hair'])

    def test_close_saves_current_appearance(self):
        with TemporaryDirectory() as directory:
            target = Path(directory) / 'appearance.json'
            appearance = {'name': 'test', 'selected': {'dress': 'd1'},
                          'colors': {'dress': '#abcdef'}}
            self.assertTrue(save_on_close(target, appearance))
            self.assertEqual(json.loads(target.read_text(encoding='utf-8')),
                             {'selected': appearance['selected'], 'colors': appearance['colors']})
            self.assertFalse(save_on_close(target, None))

    def test_random_outfits_keep_required_parts_and_respect_dress_exclusion(self):
        import random
        required = ('front', 'back', 'eyes', 'mouth', 'top')
        keys = (*required, 'dress', 'bottom', 'topAcc')
        catalog = {
            'groups': [{'key': key, 'ids': [key + '-id'], 'optional': key not in required}
                       for key in keys],
            'items': [{'id': key + '-id'} for key in keys if key != 'back'],
            'palettes': [{'color': ''}],
        }
        before = {'selected': {'back': 'old-hair'}, 'colors': {}}
        rng = random.Random(87)
        outcomes = set()
        for _ in range(64):
            selected = randomize_appearance(catalog, before, rng)['selected']
            self.assertEqual(selected['back'], 'old-hair')
            for key in ('front', 'eyes', 'mouth'):
                self.assertEqual(selected[key], key + '-id')
            outcomes.add(bool(selected['dress']))
            if selected['dress']:
                self.assertFalse(any(selected[k] for k in ('top', 'bottom', 'topAcc')))
            else:
                self.assertEqual(selected['top'], 'top-id')
        self.assertEqual(outcomes, {True, False})

    def test_random_selection_follows_original_order_and_excludes_base_skin(self):
        catalog = {
            'groups': [
                {'key': 'dress', 'ids': ['dress-a']},
                {'key': 'skinTone', 'ids': ['base']},
                {'key': 'front', 'ids': ['unknown', 'base', 'dress-a', 'hair-a']},
                {'key': 'back', 'ids': []},
            ],
            'items': [{'id': 'base', 'skin': True}, {'id': 'hair-a'}, {'id': 'dress-a', 'category': 'dress'}],
            'palettes': [{'color': ''}, {'color': '#ff8844'}],
        }
        before = {'selected': {'back': 'existing', 'legacy': 'keep'},
                  'colors': {'skin': '#123456', 'back': '#abcdef'}}
        snapshot = deepcopy(before)
        self.assertEqual([group['key'] for group in wardrobe_groups(catalog)],
                         ['front', 'back', 'dress'])
        test = self

        class Choices:
            pools = iter([(['hair-a', ''], 'hair-a'), (catalog['palettes'], catalog['palettes'][1]),
                          (['dress-a', ''], '')])
            rolls = iter([0, 9])

            def choice(self, pool):
                expected, result = next(self.pools)
                test.assertEqual(pool, expected)
                return result

            def randrange(self, limit):
                test.assertEqual(limit, 10)
                return next(self.rolls)

        after = randomize_appearance(catalog, before, Choices())
        self.assertEqual(before, snapshot)
        self.assertEqual(after['selected'], {'front': 'hair-a', 'dress': '', 'back': 'existing', 'legacy': 'keep'})
        self.assertEqual(after['colors'], {'front': '#ff8844', 'dress': '', 'skin': '#123456', 'back': '#abcdef'})

    def test_rounded_thumbnail_softens_native_pieces_only_when_complete(self):
        with TemporaryDirectory() as directory:
            root = Path(directory)
            parts = root / 'assets' / 'parts'
            parts.mkdir(parents=True)
            Image.new('RGBA', (16, 16), 'red').save(parts / 'eye.png')
            sprites = {'eye': dict(src='eye.png', x=0, y=0, w=128, h=128)}
            item = dict(sprites=['eye'], roundEdges=True)
            rounded = render_thumbnail(root, sprites, item)
            raw = render_thumbnail(root, sprites, dict(item, roundEdges=False))
            self.assertEqual(raw.getpixel((36, 11))[3], 255)
            self.assertLess(rounded.getpixel((40, 15))[3], 240)  # Native edge scaled 8x.
            self.assertEqual(rounded.getpixel((100, 75)), (255, 0, 0, 255))
            item['sprites'].append('missing')
            self.assertEqual(render_thumbnail(root, sprites, item).tobytes(), raw.tobytes())

    def test_thumbnail_composes_all_available_pieces(self):
        with TemporaryDirectory() as directory:
            root = Path(directory)
            parts = root / 'assets' / 'parts'
            parts.mkdir(parents=True)
            sprites = {}
            for i, color in enumerate(('red', 'blue')):
                filename = color + '.png'
                Image.new('RGBA', (4, 4), color).save(parts / filename)
                sprites[color] = dict(src=filename, x=i * 12, y=0, w=4, h=4)
            thumbnail = render_thumbnail(root, sprites, {'sprites': ['red', 'missing', 'blue']})
            self.assertEqual(thumbnail.size, (200, 150))
            self.assertEqual(thumbnail.getpixel((30, 75)), (255, 0, 0, 255))
            self.assertEqual(thumbnail.getpixel((170, 75)), (0, 0, 255, 255))
            self.assertEqual(thumbnail.getpixel((100, 75))[3], 0)
            self.assertIsNone(render_thumbnail(root, sprites, {'sprites': ['missing']}))
