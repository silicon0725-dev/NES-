"""Display-backed selector compatibility and actual popup sizing tests."""
import os
import unittest


@unittest.skipUnless(os.getenv('YOUZIPET_TEST_GTK') == '1', 'requires GTK display')
class IslandComboTest(unittest.TestCase):
    def setUp(self):
        import gi
        gi.require_version('Gtk', '3.0')
        from gi.repository import Gtk, GLib
        from island_combo import IslandCombo
        self.Gtk, self.GLib = Gtk, GLib
        self.window = Gtk.Window()
        self.combo = IslandCombo(Gtk)
        self.window.add(self.combo)
        self.addCleanup(self.window.destroy)

    def settle(self):
        loop = self.GLib.MainLoop()
        self.GLib.timeout_add(180, lambda: (loop.quit(), False)[1])
        loop.run()

    def test_model_ids_and_changes_match_comboboxtext(self):
        reference = self.Gtk.ComboBoxText()
        self.addCleanup(reference.destroy)
        for combo in (reference, self.combo):
            combo.append_text('Same')
            combo.append('stable', 'Same')
            combo.append_text('Third')
        self.assertEqual([list(r) for r in reference.get_model()],
                         [list(r) for r in self.combo.get_model()])
        observed, expected = [], []
        self.combo.connect('changed', lambda c: observed.append((c.get_active(), c.get_active_id())))
        reference.connect('changed', lambda c: expected.append((c.get_active(), c.get_active_id())))
        for combo in (reference, self.combo):
            combo.set_active(0)
            combo.set_active(0)
            self.assertTrue(combo.set_active_id('stable'))
            self.assertFalse(combo.set_active_id('missing'))
        self.assertEqual(observed, expected)
        for combo in (reference, self.combo):
            combo.remove_all()
            self.assertEqual(combo.get_active(), -1)
            self.assertIsNone(combo.get_active_id())
            self.assertEqual(len(combo.get_model()), 0)

    def test_short_popup_shrinks_and_long_popup_scrolls(self):
        settings = self.Gtk.Settings.get_default()
        animations = settings.get_property('gtk-enable-animations')
        self.addCleanup(settings.set_property, 'gtk-enable-animations', animations)
        settings.set_property('gtk-enable-animations', False)
        self.combo.append_text('Single choice')
        self.combo.set_active(0)
        self.window.show_all()
        self.combo.popover.popup()
        self.settle()
        self.assertTrue(self.combo.listbox.get_mapped())
        short = self.combo.popover.get_allocated_height()
        self.assertGreater(short, 25)
        self.assertGreaterEqual(self.combo.popover.get_allocated_width(), 190)
        self.assertLess(short, 120)
        self.combo.popover.popdown()
        for index in range(100):
            self.combo.append(str(index), 'Choice ' + str(index))
        self.combo.popover.popup()
        self.settle()
        self.assertTrue(self.combo.listbox.get_mapped())
        self.assertGreater(self.combo.popover.get_allocated_height(), short)
        self.assertLessEqual(self.combo.popover.get_allocated_height(), self.combo.max_height)
        adjustment = self.combo.scroll.get_vadjustment()
        self.assertGreater(adjustment.get_upper(), adjustment.get_page_size())
        self.combo.listbox.emit('row-activated', self.combo.listbox.get_row_at_index(80))
        self.assertEqual(self.combo.get_active_id(), '79')
        self.assertFalse(self.combo.popover.get_visible())

    def test_programmatic_selection_keeps_external_focus(self):
        box = self.Gtk.Box()
        self.window.remove(self.combo)
        box.add(self.combo)
        entry = self.Gtk.Entry()
        box.add(entry)
        self.window.add(box)
        self.window.show_all()
        self.settle()
        entry.grab_focus()
        self.combo.append('id', 'Caption')
        self.combo.set_active(0)
        self.assertIs(self.window.get_focus(), entry)


if __name__ == '__main__':
    unittest.main()
