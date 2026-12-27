import json
from pathlib import Path
import subprocess
import sys
from tempfile import TemporaryDirectory
import unittest
from PIL import Image, ImageDraw

import launch
import wardrobe
import parts_studio as studio
from preview_youzipet import sprite_path


class PartsStudioTests(unittest.TestCase):
    def setUp(self):
        temp = TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        self.directory = self.root / 'xdg/nes-youzipet'
        self.source = self.root / 'part.png'
        self.sprite = dict(id='sample', itemId='hair', src='sample.png', x=650, y=680,
                           w=120, h=90, order=7, bone='head')
        self.item = dict(id='hair', category='front', label='Hair', sprites=['sample'])
        self.catalog = dict(items=[self.item], sprites=[self.sprite], groups=[
            dict(key='front', name='Hair', ids=['hair'])], skinIds=[],
            palettes=[dict(name='Original', color='')], presets=[dict(name='Test',
                selected=dict(front='hair'), colors={})])
        (self.root / 'data').mkdir()
        (self.root / 'data/character_catalog.json').write_text(json.dumps(self.catalog))
        (self.root / 'assets/parts').mkdir(parents=True)
        Image.new('RGBA', (120, 90), 'red').save(self.root / 'assets/parts/sample.png')
        self.draw()

    def draw(self, box=(650, 680, 769, 769)):
        canvas = Image.new('RGBA', studio.CANVAS)
        ImageDraw.Draw(canvas).rectangle(box, fill='blue')
        canvas.save(self.source)

    def register(self, mode='pattern', name='帽子', count=1):
        return studio.register(self.root, self.directory, self.item, {'sample': self.sprite},
                               [self.source] * count, name, mode)

    def test_reload_and_prepare_without_owning_pet_lock(self):
        key = self.register()
        self.assertEqual(studio.load_custom_parts(self.catalog, self.directory), [key])
        self.assertFalse(studio.load_custom_parts(self.catalog, self.directory))
        layer = self.catalog['sprites'][-1]
        self.assertEqual((layer['x'], layer['y'], layer['w'], layer['h']), (646, 676, 128, 98))
        self.assertEqual((layer['bone'], layer['order']), ('head', 7))
        self.assertEqual(self.catalog['items'][-1]['label'], '帽子')
        self.assertIsInstance(layer['src'], Path)
        self.assertNotEqual(sprite_path(self.root, {'src': str(layer['src'])}), layer['src'])
        appearance = dict(name='Test', selected=dict(front=key), colors={})
        preview = wardrobe.render_preview(self.root, self.catalog, appearance)
        self.assertGreater(preview.getchannel('B').getextrema()[1], 200)
        saved = self.directory / 'appearance.json'
        saved.write_text(json.dumps(appearance))
        out = self.root / 'bundle'
        import os
        result = subprocess.run([sys.executable, launch.__file__, str(self.root), '--prepare-only',
                                 '--output-dir', str(out), '--appearance', str(saved)],
                                env=dict(os.environ, XDG_CONFIG_HOME=str(self.root / 'xdg')),
                                capture_output=True, text=True, timeout=15)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(json.loads((out / 'saved.json').read_text())['selected']['front'], key)
        self.assertTrue(any(p.suffix == '.rgba' and p.read_bytes().count(bytes([0, 0, 255, 255])) > 5
                            for p in out.iterdir()))

    def test_multiple_sheets_and_remove(self):
        self.item['sprites'] *= 2
        with self.assertRaises(ValueError):
            self.register()
        key = self.register('free', count=2)
        self.assertEqual(studio.load_custom_parts(self.catalog, self.directory), [key])
        self.assertEqual(len(self.catalog['items'][-1]['sprites']), 2)
        self.assertEqual(self.catalog['sprites'][-1]['w'], 1525)
        studio.remove(self.directory, key)
        self.assertFalse(studio.records(self.directory))
        self.assertFalse(any((self.directory / 'custom-parts').iterdir()))

    def test_bad_mask_name_and_size_do_not_register(self):
        with self.assertRaises(ValueError):
            self.register(name='🌷' * 9)
        for box in [(649, 675, 769, 769), (650, 680, 680, 710)]:
            self.draw(box)
            with self.assertRaises(ValueError):
                self.register()
        Image.new('RGBA', (1525, 2048), 'red').save(self.source)
        with self.assertRaises(ValueError):
            self.register('free')
        Image.new('RGBA', (20, 20)).save(self.source)
        with self.assertRaises(ValueError):
            self.register('free')
        self.assertFalse(studio.records(self.directory))

    def test_bad_registry_does_not_break_startup_or_get_overwritten(self):
        self.directory.mkdir(parents=True)
        path = self.directory / studio.REGISTRY
        path.write_text('[null]')
        self.assertFalse(studio.load_custom_parts(self.catalog, self.directory))
        with self.assertRaises(ValueError):
            self.register('free')
        self.assertEqual(path.read_text(), '[null]')
