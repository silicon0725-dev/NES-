"""Regression tests for read-only Godot outfit imports (no GPU needed)."""
from contextlib import redirect_stderr, redirect_stdout
import io
import json
import os
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

from preview_youzipet import (expression_layers, load_appearance, main, manifest_role,
                              outfit_layers, tint_rgba)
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
