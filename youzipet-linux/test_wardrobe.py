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
                      render_preview_rig_frame, render_thumbnail, save_on_close,
                      wardrobe_groups)


class WardrobeTest(unittest.TestCase):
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

    def test_random_selection_follows_original_order_and_excludes_base_skin(self):
        catalog = {
            'groups': [
                {'key': 'dress', 'ids': ['dress-a']},
                {'key': 'skinTone', 'ids': ['base']},
                {'key': 'front', 'ids': ['unknown', 'base', 'hair-a']},
                {'key': 'back', 'ids': []},
            ],
            'items': [{'id': 'base', 'skin': True}, {'id': 'hair-a'}, {'id': 'dress-a'}],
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
