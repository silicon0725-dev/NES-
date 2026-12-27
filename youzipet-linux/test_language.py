import ast
import json
import os
from pathlib import Path
from string import Formatter
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import patch

import language


class LanguageTest(unittest.TestCase):
    def test_dictionary_keys_and_placeholders(self):
        root = Path(__file__).parent
        trees = [ast.parse((root / name).read_text(encoding='utf-8'))
                 for name in ('wardrobe.py', 'audio_studio.py', 'meme_studio.py', 'parts_studio.py')]
        required = {node.args[0].value for tree in trees for node in ast.walk(tree)
                    if isinstance(node, ast.Call) and isinstance(node.func, ast.Name)
                    and node.func.id == 'tr' and isinstance(node.args[0], ast.Constant)}
        tray = ast.parse((root / 'pet_tray.py').read_text(encoding='utf-8'))
        label_args = {'tray_label': 0, 'submenu': 0, 'add_toggle': 1}
        for call in ast.walk(tray):
            if isinstance(call, ast.Call) and isinstance(call.func, ast.Name) and call.func.id in label_args:
                label = call.args[label_args[call.func.id]]
                if isinstance(label, ast.Constant):
                    required.add('tray:' + label.value)
        keys = None
        for code in ('en', 'ja'):
            messages = json.loads((root / f'{code}.json').read_text(encoding='utf-8'))
            self.assertFalse(required - messages.keys())
            if keys is not None:
                self.assertEqual(keys, messages.keys())
            keys = messages.keys()
            for source, text in messages.items():
                def fields(template):
                    return sorted((name, spec) for _, name, spec, _ in Formatter().parse(template)
                                  if name is not None)
                self.assertTrue(text.strip())
                self.assertEqual(fields(source), fields(text), source)
            self.assertEqual(language.translator(code)('untranslated'), 'untranslated')

    def test_tray_uses_saved_language_and_window_context(self):
        from pet_tray import tray_label
        with TemporaryDirectory() as config, patch.dict(os.environ, XDG_CONFIG_HOME=config):
            os.environ.pop('YOUZIPET_LANG', None)
            language.save_language('en')
            self.assertEqual(tray_label('置顶'), 'Always on top')
            with patch.dict(os.environ, YOUZIPET_LANG='zh'):
                self.assertEqual(tray_label('置顶'), '置顶')
            with patch.dict(os.environ, YOUZIPET_LANG='invalid'):
                self.assertEqual(tray_label('退出'), 'Quit')

    def test_pet_text_matches_dictionaries(self):
        import generate_locale
        self.assertEqual(generate_locale.generate(),
                         generate_locale.OUTPUT.read_text(encoding='utf-8'),
                         'Run python3 generate_locale.py after editing pet: translations')

    def test_pending_selection_and_invalid_settings(self):
        with TemporaryDirectory() as config, patch.dict(os.environ, XDG_CONFIG_HOME=config):
            os.environ.pop('YOUZIPET_LANG', None)
            self.assertEqual(language.current_language(), 'zh')
            language.save_language('ja')
            with patch.dict(os.environ, YOUZIPET_LANG='en'):
                self.assertEqual(language.current_language(), 'en')
                self.assertEqual(language.saved_language(), 'ja')
            with self.assertRaises(ValueError):
                language.save_language('unknown')
            self.assertEqual(language.current_language(), 'ja')
            language.language_path().write_bytes(b'\xff')
            self.assertEqual(language.current_language(), 'zh')
