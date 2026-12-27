"""Optional desktop tray for the standalone YouZiPet launcher."""
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile


PREFERENCES = {'borderless': False, 'topmost': False, 'show_bubble': True,
               'power_saver': False, 'slow_animation': False,
               'no_blink': False, 'no_sway': False, 'mirror': False}
SAVED_ACTIONS = {
    'borderless': ('borderless', True), 'decorated': ('borderless', False),
    'topmost': ('topmost', True), 'normal-stack': ('topmost', False),
    'show-bubble': ('show_bubble', True), 'hide-bubble': ('show_bubble', False),
    'power-saver': ('power_saver', True), 'normal-power': ('power_saver', False),
    'slow-animation': ('slow_animation', True), 'normal-speed': ('slow_animation', False),
    'no-blink': ('no_blink', True), 'blink': ('no_blink', False),
    'no-sway': ('no_sway', True), 'sway': ('no_sway', False),
    'mirror': ('mirror', True), 'normal-facing': ('mirror', False),
}


def tray_label(label):
    from language import current_language, translator
    return translator(current_language(), context='tray')(label)


def config_home():
    base = Path(os.environ.get('XDG_CONFIG_HOME', ''))
    return base if base.is_absolute() else Path.home() / '.config'


def preferences_path():
    return config_home() / 'nes-youzipet' / 'preferences.json'


def desktop_exec(path):
    # Exec quoting is parsed after Desktop Entry string escapes are decoded.
    raw = str(path)
    if any(ord(c) < 32 for c in raw):
        raise ValueError('control characters are not supported in the installation path')
    token = ''.join('\\' + c if c in '\\"`$' else '%%' if c == '%' else c for c in raw)
    return '"' + token.replace('\\', '\\\\') + '"'


AUTOSTART_MARKER = 'X-NES-YouZiPet-Managed=true'


def read_autostart(path):
    if path.is_symlink():
        raise ValueError('refusing to manage a symbolic link as an autostart entry')
    try:
        lines = path.read_text(encoding='utf-8').splitlines()
    except FileNotFoundError:
        return False
    if AUTOSTART_MARKER not in lines:
        raise ValueError('an unmanaged YouZiPet autostart entry already exists')
    return 'Hidden=false' in lines


def set_autostart(path, launcher, enabled):
    read_autostart(path)  # Do not replace an entry managed outside this application.
    entry = ('[Desktop Entry]\nType=Application\nName=YouZiPet Linux\n'
             f'Exec={desktop_exec(launcher)}\nTerminal=false\n{AUTOSTART_MARKER}\n'
             f'Hidden={str(not enabled).lower()}\n')
    path.parent.mkdir(parents=True, exist_ok=True)
    temp = None
    try:
        with tempfile.NamedTemporaryFile(mode='w', encoding='utf-8',
                                         dir=path.parent, delete=False) as out:
            temp = Path(out.name)
            out.write(entry)
        temp.replace(path)
        temp = None
    finally:
        if temp is not None:
            temp.unlink(missing_ok=True)


def append_autostart_item(gtk, menu, launcher):
    path = config_home() / 'autostart' / 'nes-youzipet.desktop'
    item = gtk.CheckMenuItem(label=tray_label('登录时启动'))
    menu.append(item)
    try:
        item.set_active(read_autostart(path))
    except (OSError, ValueError) as exc:
        print(f'Cannot read YouZiPet autostart: {exc}', file=sys.stderr)
        item.set_sensitive(False)
        return

    restoring = False

    def toggle(widget):
        nonlocal restoring
        if restoring:
            return
        enabled = widget.get_active()
        try:
            set_autostart(path, launcher, enabled)
        except (OSError, ValueError) as exc:
            print(f'Cannot change YouZiPet autostart: {exc}', file=sys.stderr)
            restoring = True
            try:
                widget.set_active(not enabled)
            finally:
                restoring = False

    item.connect('toggled', toggle)


def load_preferences(path):
    try:
        data = json.loads(path.read_text(encoding='utf-8'))
    except FileNotFoundError:
        return PREFERENCES.copy()
    except (OSError, ValueError, RecursionError) as exc:
        print(f'Cannot read YouZiPet preferences: {exc}', file=sys.stderr)
        return PREFERENCES.copy()
    if not isinstance(data, dict):
        return PREFERENCES.copy()
    return {key: data[key] if type(data.get(key)) is bool else default
            for key, default in PREFERENCES.items()}


def save_action(path, action):
    if action not in SAVED_ACTIONS:
        return
    key, value = SAVED_ACTIONS[action]
    data = load_preferences(path)
    data[key] = value
    save_preferences(path, data)


def save_preferences(path, data):
    temp = None
    try:
        path.parent.mkdir(parents=True, exist_ok=True)
        with tempfile.NamedTemporaryFile(mode='w', encoding='utf-8',
                                         dir=path.parent, delete=False) as out:
            temp = Path(out.name)
            json.dump(data, out)
            out.write('\n')
        temp.replace(path)
        temp = None
    except OSError as exc:
        print(f'Cannot save YouZiPet preferences: {exc}', file=sys.stderr)
    finally:
        if temp is not None:
            temp.unlink(missing_ok=True)


def tray_bindings():
    if os.environ.get('YOUZIPET_NO_TRAY') == '1':
        return None
    try:
        import gi
        gi.require_version('Gtk', '3.0')
        gi.require_version('AyatanaAppIndicator3', '0.1')
        from gi.repository import AyatanaAppIndicator3, Gio, GLib, Gtk
        if not Gtk.init_check()[0]:
            return None
        bus = Gio.bus_get_sync(Gio.BusType.SESSION, None)
        reply = bus.call_sync('org.kde.StatusNotifierWatcher', '/StatusNotifierWatcher',
                              'org.freedesktop.DBus.Properties', 'Get',
                              GLib.Variant('(ss)', ('org.kde.StatusNotifierWatcher',
                                                     'IsStatusNotifierHostRegistered')),
                              None, Gio.DBusCallFlags.NO_AUTO_START, 1000, None)
        if reply.unpack() != (True,):
            return None
        return AyatanaAppIndicator3, GLib, Gtk
    except (ImportError, ValueError, RuntimeError) as exc:
        print(f'YouZiPet tray unavailable: {exc}', file=sys.stderr)
    except GLib.Error as exc:
        print(f'YouZiPet tray unavailable: {exc}', file=sys.stderr)
    return None


def run_with_optional_tray(command, *, pass_fds=()):
    bindings = tray_bindings()
    if bindings is None:
        subprocess.run(command, check=True, pass_fds=pass_fds)
        return
    indicator_api, glib, gtk = bindings
    indicator = indicator_api.Indicator.new('nes-youzipet', 'applications-games',
                                             indicator_api.IndicatorCategory.APPLICATION_STATUS)
    indicator.set_title('YouZiPet Linux')
    menu = gtk.Menu()
    path = preferences_path()
    saved = load_preferences(path)
    env = dict(os.environ, YOUZIPET_TRAY_PIPE='1',
               YOUZIPET_START_BORDERLESS=str(int(saved['borderless'])),
               YOUZIPET_START_TOPMOST=str(int(saved['topmost'])),
               YOUZIPET_HIDE_BUBBLE=str(int(not saved['show_bubble'])),
               YOUZIPET_POWER_SAVER=str(int(saved['power_saver'])),
               YOUZIPET_SLOW_ANIMATION=str(int(saved['slow_animation'])),
               YOUZIPET_NO_BLINK=str(int(saved['no_blink'])),
               YOUZIPET_NO_SWAY=str(int(saved['no_sway'])),
               YOUZIPET_MIRROR=str(int(saved['mirror'])))
    with subprocess.Popen(command, env=env, stdin=subprocess.PIPE, text=True,
                          pass_fds=pass_fds) as child:
        loop = glib.MainLoop()

        def send_commands(actions):
            if child.poll() is not None:
                return
            try:
                child.stdin.write(''.join(action + '\n' for action in actions))
                child.stdin.flush()
            except BrokenPipeError:
                return False  # The child already closed the window.
            return True

        def send(action):
            if send_commands([action]):
                save_action(path, action)

        def toggle(item, on, off):
            send(on if item.get_active() else off)

        # Initialize from saved preferences before connecting signals, so building
        # the menu never issues commands or writes settings.
        persistent_items = []
        def add_toggle(parent, label, active, on, off):
            item = gtk.CheckMenuItem(label=tray_label(label))
            item.set_active(active)
            handler = item.connect('toggled', toggle, on, off)
            if on in SAVED_ACTIONS:
                key, _ = SAVED_ACTIONS[on]
                default = PREFERENCES[key]
                persistent_items.append((item, handler, default, on if default else off))
            parent.append(item)

        def submenu(label):
            item = gtk.MenuItem(label=tray_label(label))
            group = gtk.Menu()
            item.set_submenu(group)
            menu.append(item)
            return group

        add_toggle(menu, '显示桌宠', True, 'show', 'hide')
        add_toggle(menu, '暂停动画', False, 'pause-animation', 'resume-animation')
        add_toggle(menu, '鼠标穿透', False, 'click-through', 'interactive')
        menu.append(gtk.SeparatorMenuItem())

        window = submenu('窗口与外观')
        add_toggle(window, '无边框', saved['borderless'], 'borderless', 'decorated')
        add_toggle(window, '置顶', saved['topmost'], 'topmost', 'normal-stack')
        add_toggle(window, '显示气泡', saved['show_bubble'], 'show-bubble', 'hide-bubble')
        add_toggle(window, '左右镜像', saved['mirror'], 'mirror', 'normal-facing')

        animation = submenu('动画与性能')
        add_toggle(animation, '关闭眨眼', saved['no_blink'], 'no-blink', 'blink')
        add_toggle(animation, '关闭角色摆动', saved['no_sway'], 'no-sway', 'sway')
        add_toggle(animation, '慢速动画', saved['slow_animation'], 'slow-animation', 'normal-speed')
        add_toggle(animation, '省电模式（约 15 帧/秒）', saved['power_saver'], 'power-saver', 'normal-power')

        settings = submenu('应用设置')
        installed_start = os.environ.get('YOUZIPET_INSTALLED_START')
        if installed_start:
            launcher = Path(installed_start)
            if launcher.is_absolute() and launcher.is_file() and os.access(launcher, os.X_OK):
                append_autostart_item(gtk, settings, launcher)

        def reset(_item):
            if not send_commands([action for _, _, _, action in persistent_items]):
                return
            save_preferences(path, PREFERENCES)
            for item, handler, default, _ in persistent_items:
                with item.handler_block(handler):
                    item.set_active(default)

        reset_item = gtk.MenuItem(label=tray_label('恢复默认设置'))
        reset_item.connect('activate', reset)
        settings.append(reset_item)
        menu.append(gtk.SeparatorMenuItem())
        quit_item = gtk.MenuItem(label=tray_label('退出'))
        quit_item.connect('activate', lambda _item: send('quit'))
        menu.append(quit_item)
        menu.show_all()
        indicator.set_menu(menu)
        indicator.set_status(indicator_api.IndicatorStatus.ACTIVE)

        def check_exit():
            if child.poll() is None:
                return True
            loop.quit()
            return False

        glib.timeout_add(120, check_exit)
        try:
            loop.run()
        finally:
            indicator.set_status(indicator_api.IndicatorStatus.PASSIVE)
            if child.poll() is None:
                child.terminate()
        if child.returncode is None:
            child.wait()
        if child.returncode:
            raise subprocess.CalledProcessError(child.returncode, command)
