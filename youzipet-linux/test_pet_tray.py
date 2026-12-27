"""Exercise launcher and tray localization without GTK or a running pet."""
import os
import sys
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import MagicMock, patch

import language
import launch
import pet_tray


class TrayLanguageTests(unittest.TestCase):
    def test_deep_settings_fall_back_without_rewriting(self):
        # The C JSON decoder's recursion threshold varies by Python version.
        raw = '[[[]]]'
        with TemporaryDirectory() as home, patch.dict(os.environ, XDG_CONFIG_HOME=home):
            path = pet_tray.preferences_path()
            path.parent.mkdir()
            path.write_text(raw, encoding='utf-8')
            with patch('sys.stderr'), patch('pet_tray.json.loads', side_effect=RecursionError):
                saved = pet_tray.load_preferences(path)
            self.assertEqual(saved, pet_tray.PREFERENCES)
            self.assertIsNot(saved, pet_tray.PREFERENCES)
            self.assertEqual(path.read_text(encoding='utf-8'), raw)

    def test_translated_menus_and_child_environment(self):
        for code, show, login, quit_label in (
                ('zh', '显示桌宠', '登录时启动', '退出'),
                ('ja', 'デスクトップペットを表示', 'ログイン時に起動', '終了'),
                ('en', 'Show desktop pet', 'Start at login', 'Quit')):
            with self.subTest(code=code), TemporaryDirectory() as home, patch.dict(os.environ, {
                    'XDG_CONFIG_HOME': home, 'XDG_RUNTIME_DIR': home,
                    'YOUZIPET_BIN': sys.executable, 'YOUZIPET_INSTALLED_START': sys.executable}):
                os.environ.pop('YOUZIPET_LANG', None)
                language.save_language(code)
                gtk = MagicMock()
                preview = MagicMock()
                preview.main.side_effect = lambda **kwargs: kwargs['run'](['pet'])
                with (patch.dict(sys.modules, {'preview_youzipet': preview}),
                      patch.object(sys, 'argv', ['launch.py', home]),
                      patch.object(pet_tray, 'tray_bindings', return_value=(MagicMock(), MagicMock(), gtk)),
                      patch.object(pet_tray.subprocess, 'Popen') as popen):
                    popen.return_value.__enter__.return_value.returncode = 0
                    launch.main()
                self.assertEqual(popen.call_args.kwargs['env']['YOUZIPET_LANG'], code)
                labels = [call.kwargs['label'] for factory in (gtk.CheckMenuItem, gtk.MenuItem)
                          for call in factory.call_args_list]
                self.assertEqual(labels[0], show)
                self.assertIn(login, labels)
                self.assertEqual(labels[-1], quit_label)
                self.assertEqual(len(set(labels)), 17)
                self.assertIn({'zh': '置顶', 'ja': '常に手前に表示', 'en': 'Always on top'}[code], labels)
                self.assertEqual(language.translator(code)('置顶'),
                                 {'zh': '置顶', 'ja': '最前面', 'en': 'Front'}[code])
                if code != 'zh':
                    import json
                    from pathlib import Path
                    data = json.loads(Path(language.__file__).with_name(f'{code}.json').read_text('utf-8'))
                    self.assertCountEqual(labels, [v for k, v in data.items() if k.startswith('tray:')])
                self.assertEqual(gtk.CheckMenuItem.return_value.connect.call_args_list[0].args[2:],
                                 ('show', 'hide'))


if __name__ == '__main__':
    unittest.main()
