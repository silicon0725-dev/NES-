"""Compact GTK selectors with natural height and bounded scrolling."""


def IslandCombo(Gtk, *, hexpand=False, max_height=None, width=190):
    from gi.repository import Gdk, GObject

    class Selector(Gtk.Box):
        __gsignals__ = {'changed': (GObject.SignalFlags.RUN_FIRST, None, ())}

        def __init__(self):
            super().__init__(orientation=Gtk.Orientation.HORIZONTAL, hexpand=hexpand)
            # Match ComboBoxText's text/id model, including anonymous text rows.
            self.rows = Gtk.ListStore(str, str)
            self.active = -1
            self.height_limit = max(1, int(max_height or 320))
            self.max_height = self.height_limit
            self.button = Gtk.MenuButton()
            self.button.set_size_request(-1, 36)
            self.button.set_hexpand(hexpand)
            self.button.get_style_context().add_class('island-drop')
            self.button.set_name('island-drop-button')
            self.current = Gtk.Label(xalign=0, ellipsize=3, max_width_chars=30)
            self.current.set_hexpand(True)
            content = Gtk.Box(spacing=9, margin_start=7, margin_end=4)
            content.pack_start(self.current, True, True, 0)
            arrow = Gtk.Label(label='⌄')
            arrow.get_style_context().add_class('island-arrow')
            content.pack_end(arrow, False, False, 0)
            self.button.add(content)
            self.popover = Gtk.Popover.new(self.button)
            self.popover.set_position(Gtk.PositionType.BOTTOM)
            self.popover.get_style_context().add_class('island-popup')
            self.scroll = Gtk.ScrolledWindow()
            self.scroll.set_policy(Gtk.PolicyType.NEVER, Gtk.PolicyType.AUTOMATIC)
            self.scroll.set_min_content_width(width)
            self.scroll.set_propagate_natural_height(True)
            self.listbox = Gtk.ListBox()
            self.listbox.set_selection_mode(Gtk.SelectionMode.SINGLE)
            self.listbox.set_activate_on_single_click(True)
            self.listbox.set_name('island-choice-list')
            self.listbox.connect('row-activated', self._activate_row)
            self.scroll.add(self.listbox)
            self.popover.add(self.scroll)
            self.scroll.show_all()
            self.popover.connect('show', self._opening)
            self.button.set_popover(self.popover)
            self.pack_start(self.button, True, True, 0)
            self.get_style_context().add_class('island-combo')
            self._resize_popup()

        def _resize_popup(self):
            display = Gdk.Display.get_default()
            window = self.button.get_window()
            monitor = (display.get_monitor_at_window(window) if window else
                       display.get_primary_monitor()) if display else None
            area = monitor.get_workarea() if monitor else None
            available = area.height if area else 720
            self.max_height = min(self.height_limit, max(33, int(available * 0.45)))
            self.scroll.set_max_content_height(max(1, self.max_height - 32))
            popup_width = min(width, max(1, (area.width if area else 1024) - 48))
            self.scroll.set_min_content_width(popup_width)
            self.scroll.set_size_request(popup_width, -1)

        def _opening(self, _):
            self._resize_popup()
            row = self.listbox.get_row_at_index(self.active) if self.active >= 0 else None
            if row is not None:
                row.grab_focus()

        def append(self, key, text):
            text = str(text)
            self.rows.append((text, None if key is None else str(key)))
            row = Gtk.ListBoxRow()
            content = Gtk.Box(spacing=10, margin_start=8, margin_end=9,
                              margin_top=4, margin_bottom=4)
            caption = Gtk.Label(label=text, xalign=0, ellipsize=3, max_width_chars=34)
            caption.set_hexpand(True)
            marker = Gtk.Label(label='✓')
            marker.get_style_context().add_class('island-check')
            content.pack_start(caption, True, True, 0)
            content.pack_end(marker, False, False, 0)
            row.add(content)
            self.listbox.add(row)
            row.show_all()

        def append_text(self, text):
            self.append(None, text)

        def _activate_row(self, _, row):
            self.set_active(row.get_index())
            self.popover.popdown()

        def _sync(self):
            text = self.get_active_text()
            self.current.set_text(text or '')
            self.button.set_tooltip_text(text)
            self.listbox.select_row(self.listbox.get_row_at_index(self.active)
                                    if self.active >= 0 else None)

        def remove_all(self):
            changed = self.active != -1
            for row in self.listbox.get_children():
                row.destroy()
            self.rows.clear()
            self.active = -1
            self._sync()
            if changed:
                self.emit('changed')

        def set_active(self, index):
            index = int(index)
            if index < -1 or index >= len(self.rows):
                index = -1
            changed = index != self.active
            self.active = index
            self._sync()
            if changed:
                self.emit('changed')

        def get_active(self):
            return self.active

        def set_active_id(self, key):
            if key is None:
                self.set_active(-1)
                return True
            for index, row in enumerate(self.rows):
                if row[1] == key:
                    self.set_active(index)
                    return True
            return False

        def get_active_id(self):
            return self.rows[self.active][1] if 0 <= self.active < len(self.rows) else None

        def get_active_text(self):
            return self.rows[self.active][0] if 0 <= self.active < len(self.rows) else None

        def get_model(self):
            return self.rows

        def set_max_content_height(self, value):
            self.height_limit = max(1, int(value))
            self._resize_popup()

        def set_tooltip_text(self, text):
            Gtk.Box.set_tooltip_text(self, text)
            self.button.set_tooltip_text(text)

    return Selector()
