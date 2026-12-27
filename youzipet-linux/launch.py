#!/usr/bin/env python3
"""Start the built Linux desktop pet with artwork from a local checkout."""
import errno
import fcntl
import os
from pathlib import Path
import stat
import sys

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent / 'nes-render-wgpu' / 'tools'))


def instance_lock():
    """Return a locked descriptor, or None if another launcher holds the lock."""
    runtime = Path(os.environ.get('XDG_RUNTIME_DIR') or f'/run/user/{os.getuid()}')
    if not runtime.is_absolute() or not runtime.is_dir():
        from pet_tray import preferences_path
        directory = preferences_path().parent
    else:
        directory = runtime / 'nes-youzipet'
    directory.mkdir(mode=0o700, parents=True, exist_ok=True)
    fd = os.open(directory / 'instance.lock', os.O_RDWR | os.O_CREAT | os.O_NOFOLLOW, 0o600)
    try:
        info = os.fstat(fd)
        if not stat.S_ISREG(info.st_mode) or info.st_uid != os.getuid():
            raise OSError('instance lock must be a regular file owned by the current user')
        fcntl.flock(fd, fcntl.LOCK_EX | fcntl.LOCK_NB)
    except OSError as exc:
        os.close(fd)
        if isinstance(exc, BlockingIOError) and exc.errno in (errno.EAGAIN, errno.EACCES):
            return None
        raise
    return fd


def saved_appearance_path():
    config = Path(os.environ.get('XDG_CONFIG_HOME') or Path.home() / '.config')
    if not config.is_absolute():
        config = Path.home() / '.config'
    return config / 'nes-youzipet' / 'appearance.json'


def main():
    from language import current_language

    os.environ['YOUZIPET_LANG'] = current_language()
    checkout = Path(sys.argv[1]).resolve()
    options = sys.argv[2:]
    os.environ['YOUZIPET_CHECKOUT'] = str(checkout)
    os.environ['YOUZIPET_LAUNCHER'] = str((HERE / 'launch.py').resolve())
    appearance_path = saved_appearance_path()
    if options[:1] in (['--wardrobe'], ['--wardrobe-warm']) and len(options) == 1:
        try:
            from wardrobe import open_wardrobe, request_pet_reload
            if options[0] == '--wardrobe-warm':
                if open_wardrobe(checkout, appearance_path, show_pipe=sys.stdin):
                    request_pet_reload(appearance_path)
                return
            if open_wardrobe(checkout, appearance_path):
                fd = instance_lock()
                if fd is None:
                    request_pet_reload(appearance_path)
                else:
                    os.close(fd)
        except ImportError as exc:
            sys.exit(f'Wardrobe requires Python GTK 3 and Pillow: {exc}')
        except (OSError, ValueError, RuntimeError, KeyError) as exc:
            sys.exit(f'Cannot open wardrobe: {exc}')
        return
    from preview_youzipet import main as launch

    asset_args = [str(checkout), *options]
    def extend_catalog(catalog):
        from parts_studio import load_custom_parts
        load_custom_parts(catalog, appearance_path.parent)

    if options in (['-h'], ['--help'], ['--list-presets']) or options[:1] == ['--prepare-only']:
        # The pet's reload worker must see the same registered sprites as startup.
        launch(appearance_path=appearance_path, argv=asset_args, extend_catalog=extend_catalog)
        return
    binary = Path(os.environ.get('YOUZIPET_BIN', HERE / 'target' / 'release' / 'youzipet-linux'))
    if not binary.is_file() or not os.access(binary, os.X_OK):
        sys.exit(f'Application binary missing: {binary}\nBuild with cargo build --release --manifest-path youzipet-linux/Cargo.toml')
    from pet_tray import run_with_optional_tray

    try:
        fd = instance_lock()
    except OSError as exc:
        sys.exit(f'Cannot acquire YouZiPet instance lock: {exc}')
    if fd is None:
        print('YouZiPet Linux is already running.', file=sys.stderr)
        return
    appearance_path.parent.mkdir(mode=0o700, parents=True, exist_ok=True)
    reload_marker = appearance_path.parent / 'reload-after-wardrobe'
    try:
        reload_marker.unlink()
    except FileNotFoundError:
        pass
    os.environ['YOUZIPET_RELOAD_MARKER'] = str(reload_marker)
    try:
        launch(
            binary=binary.resolve(),
            extend_catalog=extend_catalog,
            appearance_path=appearance_path,
            argv=asset_args,
            run=lambda command: run_with_optional_tray(command, pass_fds=(fd,)),
        )
    finally:
        os.environ.pop('YOUZIPET_RELOAD_MARKER', None)
        try:
            reload_marker.unlink()
        except FileNotFoundError:
            pass
        # Close, never unlink: other invocations must lock the same inode.
        os.close(fd)


if __name__ == '__main__':
    main()
