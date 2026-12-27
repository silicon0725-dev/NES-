"""Headless emote regressions: no external artwork, display or GTK required."""
from copy import deepcopy
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest

from PIL import Image, ImageDraw, ImageSequence

import launch  # Add the shared wardrobe tools to sys.path, as in the desktop app.
import meme_studio as studio


class MemeStudioTest(unittest.TestCase):
    def setUp(self):
        self.actor = Image.new('RGBA', (80, 110))
        draw = ImageDraw.Draw(self.actor)
        draw.ellipse((2, 0, 78, 78), fill='orange')
        draw.rectangle((15, 59, 57, 109), fill='purple')
        categories = {'eyes': ('l51', 'l53', 'l54', 'l55'),
                      'mouth': ('l56', 'l57', 'l58', 'p57_060'),
                      'faceAcc': ('p66_070', 'p66_104')}
        self.catalog = {'items': [{'category': cat, 'id': key}
                                  for cat, ids in categories.items() for key in ids]}
        self.look = {'selected': {'eyes': 'p52_066', 'mouth': 'l58',
                                  'eyeHighlight': ['glow'], 'faceAcc': ['blush']}}

    def test_expression_is_temporary_and_preserves_equipped_details(self):
        original = deepcopy(self.look)
        for face, accessory in [('生气', 'p66_104'), ('委屈', 'p66_070')]:
            selection = studio.expression(self.catalog, self.look, face)['selected']
            self.assertEqual(selection['eyes'], 'p52_066')
            self.assertEqual(selection['mouth'], 'l57')
            self.assertEqual(selection['faceAcc'], ['blush', accessory])
        wow = studio.expression(self.catalog, self.look, '惊讶')['selected']
        self.assertEqual((wow['eyes'], wow['mouth'], wow['eyeHighlight']),
                         ('l53', 'p57_060', []))
        self.assertEqual(studio.expression({'items': []}, self.look, '委屈'), original)
        self.assertEqual(self.look, original)

    def test_each_pose_has_a_distinct_frame(self):
        frames = {studio.frame(self.actor, motion, .25).tobytes() for motion in studio.MOTIONS}
        self.assertEqual(len(frames), len(studio.MOTIONS))
        green = studio.frame(self.actor, '静静站好', 0, background=(0, 255, 0))
        self.assertEqual(green.getpixel((0, 0)), (0, 255, 0, 255))

    def test_png_is_the_selected_pose_with_caption_and_real_alpha(self):
        with TemporaryDirectory() as tmp:
            path = Path(tmp) / 'pose.PNG'
            studio.export(path, self.actor, '元气蹦跳', .25, 'Hi', None, 1)
            with Image.open(path) as image:
                self.assertEqual(image.size, (768, 768))
                self.assertEqual(image.getpixel((0, 0))[3], 0)
                self.assertIsNotNone(image.crop((0, 660, 768, 768)).getbbox())
                self.assertEqual(image.tobytes(), studio.frame(
                    self.actor, '元气蹦跳', .25, 'Hi', size=768).tobytes())

    def test_gif_transparency_loop_and_speed(self):
        with TemporaryDirectory() as tmp:
            path = Path(tmp) / 'loop.gif'
            studio.export(path, self.actor, '轻摇节拍', 0, '', None, 2)
            with Image.open(path) as image:
                self.assertEqual(image.info['loop'], 0)
                self.assertEqual(image.size, (320, 320))
                self.assertGreater(image.n_frames, 1)
                duration = 0
                for frame in ImageSequence.Iterator(image):
                    duration += frame.info['duration']
                    rgba = frame.convert('RGBA')
                    self.assertEqual(rgba.getpixel((0, 0))[3], 0)
                    self.assertEqual(rgba.getpixel((160, 160))[3], 255)
                self.assertEqual(duration, 1500)


if __name__ == '__main__':
    unittest.main()
