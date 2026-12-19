"""Regression tests for read-only Godot outfit imports (no GPU needed)."""
from contextlib import redirect_stderr, redirect_stdout
import io
import json
import os
from pathlib import Path
import sys
import tempfile
import unittest
from unittest.mock import patch

from preview_youzipet import (appearance_payload, expression_layers, load_appearance,
                              main, manifest_role, outfit_layers, parse_appearance,
                              save_appearance, tint_rgba, _hair_gradient_rgba,
                              _heterochromia_rgba, _item_color_index, _item_color_rgba, write_outfit_bundle)
from PIL import Image


class AppearanceTest(unittest.TestCase):
    def setUp(self):
        self.scratch = tempfile.TemporaryDirectory()
        self.addCleanup(self.scratch.cleanup)
        self.path = Path(self.scratch.name) / '原版 存档.json'
        self.catalog = {
            'skinIds': ['body'],
            'items': [
                {'id': 'body', 'category': 'skin', 'skin': True, 'sprites': ['body']},
                {'id': 'hat', 'category': 'hat', 'sprites': ['hat']},
                {'id': 'dress', 'category': 'dress', 'sprites': ['dress']},
                {'id': 'sleeve', 'category': 'sleeves', 'sprites': ['sleeve']},
                {'id': 'l55', 'category': 'eyes', 'sprites': ['smile']},
                {'id': 'l56', 'category': 'mouth', 'sprites': ['open']},
                {'id': 'l53', 'category': 'eyes', 'sprites': ['wow_eyes']},
                {'id': 'l57', 'category': 'mouth', 'sprites': ['wow_mouth']},
                {'id': 'l54', 'category': 'eyes', 'sprites': ['closed_eyes']},
            ],
            'sprites': [{'id': key, 'order': z, 'itemId': item} for key, z, item in
                        [('body', 1, 'body'), ('hat', 2, 'hat'), ('dress', 3, 'dress'),
                         ('sleeve', 9, 'sleeve'), ('smile', 10, 'l55'), ('open', 11, 'l56'),
                         ('wow_eyes', 12, 'l53'), ('wow_mouth', 13, 'l57'),
                         ('closed_eyes', 14, 'l54')]],
            'palettes': [{'color': ''}, {'color': '#ff6600'}],
        }

    def test_android_stack_selection_json_round_trip_and_layer_order(self):
        data = {'selected': {'headwear': ['hat', 'bow']}, 'colors': {},
                'itemColors': {'hat': 1, 'bow': 2}}
        loaded = parse_appearance(json.dumps(data).encode(), 'stack.json')
        self.assertEqual(json.loads(appearance_payload(loaded)), data)
        self.catalog['items'].insert(
            1, {'id': 'bow', 'category': 'headwear', 'sprites': ['bow']})
        self.catalog['sprites'].insert(
            1, {'id': 'bow', 'order': 3, 'itemId': 'bow'})
        layers = outfit_layers(self.catalog, loaded)
        self.assertEqual([sprite['itemId'] for sprite, *_ in layers],
                         ['body', 'bow', 'hat'])

    def test_import_matches_godot_item_lookup_and_preserves_source(self):
        self.path.write_text(json.dumps({
            'selected': {'headwear': 'hat', 'dress': 'dress', 'sleeves': 'sleeve',
                         'obsolete': 'missing', 'shoes': '', 'skin': 'ignored'},
            'colors': {'skin': '#ff6600', 'hat': '1', 'dress': 'ff6600', 'sleeves': ''},
        }), encoding='utf-8-sig')
        before = self.path.read_bytes()
        layers = outfit_layers(self.catalog, load_appearance(self.path))
        self.assertEqual([s['id'] for s, *_ in layers], ['body', 'hat', 'dress', 'sleeve'])
        self.assertEqual([z for *_, z in layers], [2, 4, 6, 5])
        self.assertEqual(layers[1][1], layers[2][1])
        self.assertLess(layers[0][1][2], layers[1][1][2])
        self.assertIsNone(layers[3][1])
        self.assertEqual(tint_rgba(Image.new('RGBA', (1, 1), (255, 255, 255, 91)),
                                   layers[1][1]).getpixel((0, 0))[3], 91)
        self.assertEqual(self.path.read_bytes(), before)

    def test_android_optional_settings_round_trip_and_legacy_shape(self):
        settings = {
            'heterochromia': {'enabled': True, 'left': 7, 'right': 5},
            'pupilHeterochromia': {'enabled': True, 'left': 3, 'right': 8},
            'hairGradient': {'enabled': True, 'from': 0, 'to': 28, 'direction': 'tips'},
            'itemColors': {'hat': 1},
        }
        source = {'selected': {'front': 'hair'}, 'colors': {'front': 7},
                  **settings, 'thirdPartyOption': {'keptByAndroid': True}}
        loaded = parse_appearance(json.dumps(source).encode(), self.path.name)
        self.assertEqual({key: loaded[key] for key in settings}, settings)
        self.assertEqual(json.loads(appearance_payload(loaded)),
                         {key: value for key, value in source.items()
                          if key != 'thirdPartyOption'})
        save_appearance(self.path, loaded)
        self.assertEqual(json.loads(self.path.read_text(encoding='utf-8')),
                         {key: value for key, value in source.items()
                          if key != 'thirdPartyOption'})
        legacy = parse_appearance(b'{"selected":{"front":"hair"},"colors":{"front":7}}',
                                  'legacy.json')
        self.assertEqual(json.loads(appearance_payload(legacy)),
                         {'selected': {'front': 'hair'}, 'colors': {'front': 7}})

    def test_android_item_colors_are_baked_per_item_and_preserve_alpha(self):
        root = Path(self.scratch.name)
        parts = root / 'assets' / 'parts'
        parts.mkdir(parents=True)
        original = (80, 90, 100, 127)
        Image.new('RGBA', (2, 2), original).save(parts / 'hat.png')
        catalog = {
            'skinIds': [], 'canvas': [1525, 2048],
            'palettes': [{'color': ''}, {'color': '#ff0000'}],
            'items': [{'id': 'hat', 'category': 'headwear', 'sprites': ['hat-sprite']}],
            'sprites': [{'id': 'hat-sprite', 'itemId': 'hat', 'src': 'hat.png',
                         'x': 0, 'y': 0, 'w': 2, 'h': 2, 'order': 1, 'baseLum': 100}],
        }
        appearance = {'selected': {'headwear': 'hat'}, 'colors': {},
                      'itemColors': {'hat': 1}}
        colored = root / 'colored'
        colored.mkdir()
        write_outfit_bundle(root, catalog, appearance, colored)
        pixel = (colored / '0.rgba').read_bytes()[:4]
        self.assertNotEqual(pixel[:3], bytes(original[:3]))
        self.assertEqual(pixel[3], original[3])

        unchanged = root / 'unchanged'
        unchanged.mkdir()
        write_outfit_bundle(root, catalog, {**appearance, 'itemColors': {'hat': 0}}, unchanged)
        self.assertEqual((unchanged / '0.rgba').read_bytes()[:4], bytes(original))

    def test_item_colors_skip_fixed_items_and_heterochromic_pupils(self):
        palettes = [{'color': ''}, {'color': '#ff0000'}]
        fixed = {'id': 'hat', 'category': 'headwear', 'fixedColor': True}
        self.assertIsNone(_item_color_index(fixed, {'itemColors': {'hat': 1}}, palettes))
        pupil = {'id': 'pupil', 'category': 'pupil'}
        appearance = {'itemColors': {'pupil': 1},
                      'pupilHeterochromia': {'enabled': True, 'left': 1, 'right': 1}}
        self.assertIsNone(_item_color_index(pupil, appearance, palettes))
        self.assertIsNone(_item_color_index(
            fixed, {'itemColors': {'hat': 1}}, palettes))

    def test_android_heterochromia_uses_native_canvas_and_preserves_alpha(self):
        palettes = [{'color': ''}] + [
            {'color': '#%02x%02x%02x' % (index * 9, index * 7, index * 5)}
            for index in range(1, 10)]
        sprite = {'id': 'eye', 'itemId': 'l51', 'x': 760, 'w': 5,
                  'baseLum': 100.0}
        item = {'id': 'l51', 'category': 'eyes', 'normalEyes': True}
        source = Image.new('RGBA', (5, 1))
        source.putdata([(100, 100, 100, 255), (100, 100, 100, 127),
                        (100, 100, 100, 255), (255, 255, 255, 255),
                        (0, 0, 0, 0)])
        appearance = {'heterochromia': {'enabled': True, 'left': 7, 'right': 5}}
        result = _heterochromia_rgba(source, sprite, item, appearance, palettes, 1525)
        self.assertIsNotNone(result)
        self.assertNotEqual(result.getpixel((0, 0))[:3], result.getpixel((4, 0))[:3])
        self.assertEqual(result.getpixel((1, 0))[3], 127)
        self.assertEqual(result.getpixel((3, 0)), (255, 255, 255, 255))
        self.assertEqual(result.getpixel((4, 0)), (0, 0, 0, 0))

    def test_android_hair_gradient_uses_native_pixels_directions_and_alpha(self):
        source = Image.new('RGBA', (2, 4), (100, 100, 100, 255))
        source.putpixel((1, 0), (100, 100, 100, 127))
        sprite = {'id': 'hair-sprite', 'itemId': 'hair', 'x': 10, 'y': 20,
                  'w': 2, 'h': 4}
        item = {'id': 'hair', 'category': 'front'}
        catalog = {'sprites': [sprite]}
        palettes = [{'color': ''}, {'color': '#ff0000'}, {'color': '#0000ff'}]
        selected = {'selected': {'front': 'hair'},
                    'hairGradient': {'enabled': True, 'from': 1, 'to': 2,
                                     'direction': 'vertical'}}
        vertical = _hair_gradient_rgba(source, sprite, item, selected, palettes, catalog)
        self.assertNotEqual(vertical.getpixel((0, 0))[:3], vertical.getpixel((0, 1))[:3])
        self.assertEqual(vertical.getpixel((1, 0))[3], 127)
        horizontal = _hair_gradient_rgba(
            source, sprite, item,
            {**selected, 'hairGradient': {**selected['hairGradient'],
                                         'direction': 'horizontal'}}, palettes, catalog)
        self.assertNotEqual(horizontal.getpixel((0, 0))[:3], horizontal.getpixel((1, 0))[:3])
        tips = _hair_gradient_rgba(
            source, sprite, item,
            {**selected, 'hairGradient': {**selected['hairGradient'],
                                         'direction': 'tips'}}, palettes, catalog)
        self.assertEqual(tips.getpixel((0, 0))[3], 255)
        self.assertNotEqual(tips.getpixel((0, 0))[:3], tips.getpixel((0, 3))[:3])

    def test_bundle_bakes_native_dual_colors_before_eye_pair_split(self):
        root = Path(self.scratch.name)
        parts = root / 'assets' / 'parts'
        parts.mkdir(parents=True)
        source = Image.new('RGBA', (5, 1))
        source.putdata([(100, 100, 100, 255)] * 5)
        source.save(parts / 'eye.png')
        catalog = {
            'skinIds': [], 'canvas': [1525, 2048],
            'palettes': [{'color': ''}] + [
                {'color': '#%02x%02x%02x' % (index * 9, index * 7, index * 5)}
                for index in range(1, 10)],
            'items': [{'id': 'l51', 'category': 'eyes', 'normalEyes': True,
                       'sprites': ['eye']}],
            'sprites': [{'id': 'eye', 'itemId': 'l51', 'src': 'eye.png',
                         'x': 760, 'y': 0, 'w': 5, 'h': 1, 'order': 1,
                         'baseLum': 100, 'bone': 'head'}],
        }
        appearance = {'selected': {'eyes': 'l51'}, 'colors': {'eyes': 8},
                      'heterochromia': {'enabled': True, 'left': 7, 'right': 5}}
        result_dir = root / 'bundle'
        result_dir.mkdir()
        count, layers = write_outfit_bundle(root, catalog, appearance, result_dir)
        self.assertEqual((count, layers), (2, 1))
        records = (result_dir / 'layers.txt').read_text().splitlines()
        self.assertEqual(len(records), 2)
        self.assertTrue(all(record.split()[5] == '1' for record in records))
        left_pixels = (result_dir / '0.rgba').read_bytes()
        right_pixels = (result_dir / '1.rgba').read_bytes()
        self.assertNotEqual(left_pixels[-4:-1], right_pixels[-4:-1])
        self.assertEqual(left_pixels[3], 255)
        self.assertEqual(right_pixels[3], 255)

    def test_bundle_preserves_l53_and_fixed_color_source_pixels(self):
        root = Path(self.scratch.name)
        parts = root / 'assets' / 'parts'
        parts.mkdir(parents=True)
        original = (120, 90, 60, 255)
        Image.new('RGBA', (4, 4), original).save(parts / 'eye.png')
        catalog = {
            'skinIds': [], 'canvas': [1525, 2048],
            'palettes': [{'color': ''}, {'color': '#ff0000'}],
            'items': [{'id': 'l53', 'category': 'eyes', 'sprites': ['eye'],
                       'fixedColor': False}],
            'sprites': [{'id': 'eye', 'itemId': 'l53', 'src': 'eye.png',
                         'x': 760, 'y': 500, 'w': 4, 'h': 4, 'order': 1,
                         'baseLum': 100, 'bone': 'head'}],
        }
        appearance = {'selected': {'eyes': 'l53'}, 'colors': {'eyes': 1},
                      'heterochromia': {'enabled': True, 'left': 1, 'right': 1}}
        bundle = root / 'l53-bundle'
        bundle.mkdir()
        write_outfit_bundle(root, catalog, appearance, bundle)
        self.assertEqual(set((bundle / '0.rgba').read_bytes()[i:i + 4]
                             for i in range(0, len((bundle / '0.rgba').read_bytes()), 4)),
                         {bytes(original)})
        catalog['items'][0] = {'id': 'l51', 'category': 'eyes',
                               'normalEyes': True, 'fixedColor': True,
                               'sprites': ['eye']}
        catalog['sprites'][0]['itemId'] = 'l51'
        appearance['selected']['eyes'] = 'l51'
        fixed = root / 'fixed-bundle'
        fixed.mkdir()
        write_outfit_bundle(root, catalog, appearance, fixed)
        pixels = (fixed / '0.rgba').read_bytes()
        self.assertEqual(set(pixels[i:i + 4] for i in range(0, len(pixels), 4)),
                         {bytes(original)})

    def test_pupil_dual_tint_has_no_bright_pixel_exclusion(self):
        palettes = [{'color': ''}] + [{'color': '#ff0000'} for _ in range(8)]
        sprite = {'id': 'pupil-sprite', 'itemId': 'pupil-item', 'x': 0,
                  'w': 1, 'baseLum': 0.0}
        item = {'id': 'pupil-item', 'category': 'pupil'}
        source = Image.new('RGBA', (1, 1), (255, 255, 255, 91))
        result = _heterochromia_rgba(source, sprite, item,
                                     {'pupilHeterochromia': {'enabled': True,
                                                             'left': 1, 'right': 2}},
                                     palettes, 1525)
        self.assertNotEqual(result.getpixel((0, 0))[:3], (255, 255, 255))
        self.assertEqual(result.getpixel((0, 0))[3], 91)

    def test_android_heterochromia_excludes_surprise_and_non_normal_eyes(self):
        palettes = [{'color': ''}] + [{'color': '#ff0000'} for _ in range(8)]
        setting = {'heterochromia': {'enabled': True, 'left': 1, 'right': 2}}
        source = Image.new('RGBA', (1, 1), (120, 120, 120, 255))
        for item_id, normal in (('l53', True), ('p52_066', False), ('l55', False)):
            sprite = {'id': 'sprite', 'itemId': item_id, 'x': 0, 'w': 1,
                      'baseLum': 120}
            item = {'id': item_id, 'category': 'eyes', 'normalEyes': normal}
            self.assertIsNone(_heterochromia_rgba(source, sprite, item, setting,
                                                  palettes, 1525))

    def test_heterochromia_changes_linux_appearance_identity(self):
        sys.path.insert(0, str(Path(__file__).resolve().parents[2] / 'youzipet-linux'))
        from wardrobe import appearance_key
        palettes = [{'color': ''}] + [{'color': '#%06x' % (i * 0x111111)} for i in range(1, 9)]
        left = {'selected': {'eyes': 'l51'}, 'colors': {},
                'heterochromia': {'enabled': True, 'left': 7, 'right': 5}}
        right = {**left, 'heterochromia': {'enabled': True, 'left': 5, 'right': 7}}
        self.assertNotEqual(appearance_key(left, palettes), appearance_key(right, palettes))
        self.assertEqual(appearance_key(left, palettes), appearance_key(
            {**left, 'heterochromia': {'enabled': True, 'left': '7', 'right': 5}}, palettes))
        pupil_left = {**left, 'pupilHeterochromia':
                      {'enabled': True, 'left': 3, 'right': 8}}
        pupil_right = {**pupil_left, 'pupilHeterochromia':
                       {'enabled': True, 'left': 8, 'right': 3}}
        self.assertNotEqual(appearance_key(pupil_left, palettes),
                            appearance_key(pupil_right, palettes))
        gradient = {**left, 'hairGradient':
                    {'enabled': True, 'from': 1, 'to': 8, 'direction': 'vertical'}}
        horizontal = {**gradient, 'hairGradient':
                      {'enabled': True, 'from': '1', 'to': 8, 'direction': 'horizontal'}}
        self.assertNotEqual(appearance_key(gradient, palettes),
                            appearance_key(horizontal, palettes))
        self.assertEqual(appearance_key(gradient, palettes), appearance_key(
            {**gradient, 'hairGradient': {'enabled': True, 'from': 1,
                                          'to': '8', 'direction': 'vertical'}}, palettes))

    def test_expression_overrides_use_original_face_items(self):
        variants = expression_layers(self.catalog, {'selected': {}, 'colors': {}})
        self.assertEqual([(sprite['id'], role) for sprite, _, _, _, role in variants],
                         [('smile', 'smile_eyes'), ('open', 'open_mouth'),
                          ('wow_eyes', 'wow_eyes'), ('wow_mouth', 'wow_mouth'),
                          ('closed_eyes', 'closed_eyes')])
        self.assertTrue(variants[0][2])
        self.assertFalse(variants[1][2])

    def test_dynamic_clothing_roles_match_original_paint_groups(self):
        cases = [
            ('sleeves', 'sleeve', 'dynamic_sleeves'),
            ('top', 'top', 'dynamic_clothes'),
            ('dress', 'dress', 'dynamic_clothes'),
            ('topAcc', 'accessory', 'dynamic_accessory'),
            ('hands', 'l28', 'dynamic_hands'),
            ('hands', 'l29', 'dynamic_hands'),
            ('eyeHighlight', 'glint', 'eye_highlight'),
            ('hat', 'hat', ''),
        ]
        for category, item_id, expected in cases:
            with self.subTest(category=category, item_id=item_id):
                self.assertEqual(manifest_role(category, item_id), expected)

    def test_empty_selection_is_not_replaced_with_default_preset(self):
        self.path.write_text('{"selected":{}}', encoding='utf-8')
        layers = outfit_layers(self.catalog, load_appearance(self.path))
        self.assertEqual([s['id'] for s, *_ in layers], ['body'])

    def test_invalid_schema(self):
        for invalid in ('{', '[]', '{}', '{"selected":[]}',
                        '{"selected":{"hat":3}}', '{"selected":{},"colors":[]}'):
            with self.subTest(invalid=invalid):
                self.path.write_text(invalid, encoding='utf-8')
                with self.assertRaises(ValueError):
                    load_appearance(self.path)

    def test_startup_save_restore_override_and_corrupt_fallback(self):
        root = Path(self.scratch.name)
        (root / 'data').mkdir()
        parts = root / 'assets' / 'parts'
        parts.mkdir(parents=True)
        for sprite in self.catalog['sprites']:
            key = sprite['id']
            # The smile layer extends past the outfit but must not enlarge its hit box.
            sprite.update(x=-1 if key == 'smile' else 0, y=0, w=4, h=4, src=key + '.png')
            Image.new('RGBA', (4, 4), (200, 100, 90, 255)).save(parts / sprite['src'])
        self.catalog['items'].append({'id': 'l49', 'category': 'skin', 'sprites': ['face']})
        # The reference face need not be in the equipped outfit or affect its bounds.
        self.catalog['sprites'].append({'id': 'face', 'x': 1, 'y': 91, 'w': 4, 'h': 4})
        self.catalog['presets'] = [{'name': 'Default', 'selected': {}, 'colors': {}}]
        (root / 'data' / 'character_catalog.json').write_text(json.dumps(self.catalog))
        saved = root / 'config' / 'appearance.json'
        source = b'{"selected":{"headwear":"hat"},"colors":{"hat":"1"}}'
        self.path.write_bytes(source)

        def launch(*options):
            manifests = []
            errors = io.StringIO()
            def capture(argv):
                directory = Path(argv[1])
                manifests.append((directory / 'layers.txt').read_text())
                # Render framing includes the smile layer, so left=-1, scale=39,
                # origin=(46.5, 62). Interaction bounds only include equipped art.
                self.assertEqual(float((directory / 'rig-scale.txt').read_text()), 39.0)
                anchor = (directory / 'heart-anchor.txt').read_text().split()
                self.assertEqual(list(map(float, anchor)), [202.5, 101.0, 5070.0])
                bounds = (directory / 'interaction-bounds.txt').read_text().split()
                self.assertEqual(list(map(float, bounds)),
                                 [85.5, 62, 241.5, 218, -3385.5, 101, 3790.5, 7277])

            with patch('sys.argv', ['launch', str(root), *options]), redirect_stdout(io.StringIO()), redirect_stderr(errors):
                main(binary='not-run', appearance_path=saved, run=capture)
            return manifests[0], errors.getvalue()

        def trial(*options):
            snapshots = []

            def capture(_argv):
                path = os.environ.get('YOUZIPET_TRIAL_APPEARANCE')
                snapshots.append(json.loads(Path(path).read_bytes()) if path else None)

            previous = os.environ.get('YOUZIPET_TRIAL_APPEARANCE')
            with patch('sys.argv', ['launch', str(root), *options]), redirect_stdout(io.StringIO()):
                main(binary='not-run', appearance_path=saved, run=capture)
            self.assertEqual(os.environ.get('YOUZIPET_TRIAL_APPEARANCE'), previous)
            return snapshots[0]

        default, _ = launch()
        self.assertIsNone(trial())
        trial_snapshot = trial('--appearance', str(self.path))
        self.assertEqual(trial_snapshot['selected']['headwear'], 'hat')
        self.assertTrue(any(line.endswith(' 3') for line in default.splitlines()))
        self.assertTrue(any(line.endswith(' 4') for line in default.splitlines()))
        self.assertFalse(saved.exists())
        imported, _ = launch('--appearance', str(self.path), '--save-appearance')
        self.assertNotEqual(imported, default)
        self.assertEqual(self.path.read_bytes(), source)
        self.assertEqual(launch()[0], imported)
        saved_bytes = saved.read_bytes()
        self.assertEqual(launch('--preset', 'Default')[0], default)
        self.assertEqual(saved.read_bytes(), saved_bytes)
        self.path.write_text('{')
        with self.assertRaises(SystemExit):
            launch('--appearance', str(self.path), '--save-appearance')
        self.assertEqual(saved.read_bytes(), saved_bytes)
        saved.write_text('{')
        fallback, warning = launch()
        self.assertEqual(fallback, default)
        self.assertIn('using the default preset', warning)
        self.assertEqual(saved.read_text(), '{')

        bundle = root / 'prepared-bundle'
        with patch('sys.argv', ['launch', str(root), '--prepare-only', '--output-dir', str(bundle)]), redirect_stdout(io.StringIO()), redirect_stderr(io.StringIO()):
            main(binary='not-run', appearance_path=saved,
                 run=lambda _command: self.fail('prepare-only launched the renderer'))
        self.assertTrue((bundle / 'layers.txt').is_file())
        self.assertTrue((bundle / 'rig-scale.txt').is_file())
        self.assertTrue(list(bundle.glob('*.rgba')))
        self.assertFalse((bundle / 'saved.json').exists())

        # A save racing with preparation must not relabel the old pixels as the new outfit.
        from preview_youzipet import write_outfit_bundle
        self.path.write_bytes(source)
        replacement = b'{"selected":{},"colors":{}}'
        snapshot_bundle = root / 'snapshot-bundle'

        def save_during_preparation(*args):
            self.path.write_bytes(replacement)
            return write_outfit_bundle(*args)

        with patch('sys.argv', ['launch', str(root), '--prepare-only', '--output-dir',
                                str(snapshot_bundle), '--appearance', str(self.path)]), \
                patch('preview_youzipet.write_outfit_bundle', side_effect=save_during_preparation), \
                redirect_stdout(io.StringIO()):
            main(run=lambda _command: self.fail('prepare-only launched the renderer'))
        self.assertEqual((snapshot_bundle / 'saved.json').read_bytes(), source)
        self.assertEqual((snapshot_bundle / 'layers.txt').read_text(), imported)
        self.assertEqual(self.path.read_bytes(), replacement)
