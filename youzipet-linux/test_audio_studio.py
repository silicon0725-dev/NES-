"""Run with python3 -m unittest -v test_audio_studio."""

from array import array
from pathlib import Path
import shutil
import subprocess
import tempfile
import unittest
from unittest.mock import Mock, patch
import wave

import audio_studio as studio


class StudioTests(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.folder = Path(folder.name)
        self.path = self.folder / '本地 声音.wav'

    def test_effects_round_trip(self):
        sounds = set()
        for i in range(3):
            clip = studio.effect(i)
            self.assertTrue(0 < clip.seconds < 1)
            self.assertGreater(max(clip.samples), 0)
            self.assertEqual(clip.samples[0], 0)
            sounds.add(clip.samples.tobytes())
            studio.save_wav(self.path, clip)
            self.assertEqual(studio.load_wav(self.path), clip)
        self.assertEqual(len(sounds), 3)

    def test_unsigned_stereo(self):
        with wave.open(str(self.path), 'wb') as wav:
            wav.setparams((2, 1, 44100, 0, 'NONE', ''))
            wav.writeframes(bytes([0, 128, 255, 129]))
        clip = studio.load_wav(self.path)
        self.assertEqual(clip.channels, 2)
        self.assertEqual(list(clip.samples), [-32768, 0, 32512, 256])
        studio.save_wav(self.path, clip)
        self.assertEqual(studio.load_wav(self.path), clip)

    def test_invalid_truncated_and_oversize(self):
        self.path.write_bytes(b'not a wave file')
        with self.assertRaises((wave.Error, EOFError)):
            studio.load_wav(self.path)
        studio.save_wav(self.path, studio.effect(0))
        self.path.write_bytes(self.path.read_bytes()[:-2])
        with self.assertRaises(ValueError):
            studio.load_wav(self.path)
        for channels, frames in [(3, 4), (1, 0), (1, 120001)]:
            studio.save_wav(self.path, studio.Clip(8000, channels, array('h', [0]) * frames * channels))
            with self.assertRaises(ValueError):
                studio.load_wav(self.path)

    def test_gain_clamps_and_non_destructive_presets(self):
        data = [-20000, 0, 5000, 20000]
        clip = studio.Clip(16000, 1, array('h', data))
        loud = studio.render(clip, 200, 'natural')
        self.assertEqual(list(loud.samples), [-32768, 0, 10000, 32767])
        self.assertFalse(any(studio.render(clip, 0, 'tiny').samples))
        variants = [studio.render(clip, 100, key) for key in studio.VOICES]
        self.assertEqual(len({v.rate for v in variants}), 4)
        self.assertEqual(len({v.samples.tobytes() for v in variants}), 4)
        self.assertEqual(list(clip.samples), data)
        long_clip = studio.Clip(16000, 1, clip.samples * 16384)
        self.assertEqual(studio.render(long_clip, 200, 'natural').samples, loud.samples * 16384)

    def test_sequence_timing_pitch_rest_and_loops(self):
        steps = ['A4', '', 'A4', 'C5', '', '', '', '']
        clip = studio.sequence(steps, 120, 3)
        self.assertEqual(clip.seconds, 6)
        self.assertEqual(clip.samples[:48000] * 3, clip.samples)
        self.assertTrue(any(clip.samples[:6000]))
        self.assertFalse(any(clip.samples[6000:12000]))
        self.assertNotEqual(clip.samples[:6000], clip.samples[18000:24000])
        self.assertEqual(studio.sequence(steps, 60, 1).seconds, 4)
        with self.assertRaises(ValueError):
            studio.sequence(steps, 0, 2)

    def test_corrupt_settings(self):
        for text in ['[' * 10000 + ']' * 10000, '{', 'null', '{"volume": 201, "voice": "tiny"}',
                     '{"volume": 1, "voice": "missing"}']:
            self.path.write_text(text)
            self.assertEqual(studio.settings(self.path), (100, 'natural'))

    @patch('audio_studio.subprocess.Popen')
    def test_player_replacement_completion_and_failure(self, spawn):
        glib, done = Mock(), Mock()
        player = studio.Player(glib, done)
        player.play(studio.effect(1))
        first = player.file
        self.assertTrue(first.exists())
        player.play(studio.effect(2))
        self.assertFalse(first.exists())
        glib.source_remove.assert_called_once_with(glib.timeout_add.return_value)
        spawn.return_value.poll.return_value = 1
        self.assertFalse(player.poll())
        done.assert_called_once_with(1)
        spawn.side_effect = FileNotFoundError
        with self.assertRaises(FileNotFoundError):
            player.play(studio.effect(0))
        self.assertFalse(Path(spawn.call_args.args[0][-1]).exists())

    @unittest.skipUnless(shutil.which('gst-play-1.0'), 'GStreamer player not installed')
    def test_gstreamer_decodes_export_silently(self):
        studio.save_wav(self.path, studio.render(studio.effect(1), 80, 'tiny'))
        subprocess.run(['gst-play-1.0', '--quiet', '--no-interactive', '--audiosink=fakesink',
                        str(self.path)], check=True, timeout=10)

    def test_gtk_import_preview_export_and_destroy(self):
        try:
            import gi
            gi.require_version('Gtk', '3.0')
            from gi.repository import Gtk
        except (ImportError, ValueError):
            self.skipTest('GTK3 not installed')
        if not Gtk.init_check()[0]:
            self.skipTest('No display')
        original = studio.effect(2)
        studio.save_wav(self.path, original)
        out = self.folder / 'edited.wav'
        panel = studio.build_panel(Gtk, self.folder, {}, {}, self.folder, str)
        self.addCleanup(panel.destroy)
        panel.show_all()
        controls = [w for row in panel.get_children() for w in row.get_children()]
        buttons = {w.get_label(): w for w in controls if isinstance(w, Gtk.Button)}
        with patch.object(Gtk, 'FileChooserDialog') as chooser, \
                patch('audio_studio.subprocess.Popen') as spawn:
            dialog = chooser.return_value
            dialog.run.return_value = Gtk.ResponseType.OK
            dialog.get_filename.return_value = str(self.path)
            buttons['导入 WAV'].clicked()
            next(w for w in controls if isinstance(w, Gtk.Scale)).set_value(60)
            next(w for w in controls if isinstance(w, Gtk.ComboBoxText) and w.get_active_id()).set_active_id('soft')
            buttons['试听一下'].clicked()
            tmp = Path(spawn.call_args.args[0][-1])
            dialog.get_filename.return_value = str(out)
            buttons['导出 WAV'].clicked()
            self.assertEqual(tmp.read_bytes(), out.read_bytes())
            self.assertEqual(studio.load_wav(out), studio.render(original, 60, 'soft'))
            self.assertEqual(studio.load_wav(self.path), original)
            editor = next(w for w in panel.get_children() if isinstance(w, Gtk.Grid))
            self.assertFalse(editor.get_visible())
            source = panel.get_children()[0].get_children()[1]
            source.set_active(3)
            self.assertTrue(editor.get_visible())
            editor.get_child_at(0, 1).set_active(0)
            editor.get_child_at(1, 4).set_value(150)
            editor.get_child_at(3, 4).set_value(2)
            buttons['试听一下'].clicked()
            self.assertFalse(tmp.exists())
            tmp = Path(spawn.call_args.args[0][-1])
            buttons['导出 WAV'].clicked()
            self.assertEqual(tmp.read_bytes(), out.read_bytes())
            edited = studio.load_wav(out)
            self.assertEqual(len(edited.samples), 76800)
            self.assertFalse(any(edited.samples[:4800]))
            self.assertTrue(any(edited.samples))
            spawn.return_value.reset_mock()
            panel.destroy()
            spawn.return_value.terminate.assert_called_once()
            self.assertFalse(tmp.exists())
            self.assertEqual(studio.settings(self.folder / 'audio-studio.json'), (60, 'soft'))


if __name__ == '__main__':
    unittest.main()
