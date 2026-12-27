#!/usr/bin/env python3
"""Install a per-user YouZiPet application menu entry from a release build."""
import argparse
import os
from pathlib import Path
import shlex
import shutil
import sys

from pet_tray import desktop_exec

HERE = Path(__file__).resolve().parent


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('checkout', type=Path)
    parser.add_argument('--wgpu', required=True, type=Path, help='local wgpu-native 29.0.1.1 shared library')
    parser.add_argument('--binary', type=Path, default=HERE / 'target/release/youzipet-linux')
    args = parser.parse_args()
    checkout, library, binary = (p.expanduser().resolve() for p in (args.checkout, args.wgpu, args.binary))
    if not (checkout / 'data/character_catalog.json').is_file() or not (checkout / 'assets/parts').is_dir():
        parser.error('checkout must contain data/character_catalog.json and assets/parts/')
    if not library.is_file() or not binary.is_file() or not os.access(binary, os.X_OK):
        parser.error('provide a readable wgpu library and build the release binary first')
    try:
        import PIL  # noqa: F401 - verify the interpreter saved in the launcher
    except ImportError:
        parser.error('install Pillow for this Python interpreter')
    data = Path(os.environ.get('XDG_DATA_HOME') or Path.home() / '.local/share')
    if not data.is_absolute():
        parser.error('XDG_DATA_HOME must be an absolute path')
    app = data / 'nes-youzipet'
    entry = data / 'applications' / 'nes-youzipet.desktop'
    exec_line = desktop_exec(app / 'start')
    app.mkdir(parents=True, exist_ok=True)
    entry.parent.mkdir(parents=True, exist_ok=True)
    preview = HERE / 'preview_youzipet.py'
    if not preview.is_file():
        preview = HERE.parent / 'nes-render-wgpu/tools/preview_youzipet.py'
    for source, name in [(binary, 'youzipet-linux'), (library, 'libwgpu_native.so'),
                         (HERE / 'launch.py', 'launch.py'),
                         (HERE / 'pet_tray.py', 'pet_tray.py'),
                         *((HERE / name, name) for name in ('language.py', 'en.json', 'ja.json')),
                         *((HERE / name, name) for name in ('wardrobe.py', 'audio_studio.py',
                                                           'meme_studio.py', 'parts_studio.py', 'island_combo.py')),
                         *((HERE / 'icons/lucide' / icon, f'icons/lucide/{icon}')
                           for icon in ('LICENSE', 'shuffle.svg', 'eraser.svg', 'undo-2.svg',
                                        'file-input.svg', 'file-output.svg', 'image-down.svg')),
                         (preview, 'preview_youzipet.py')]:
        target = app / name
        target.parent.mkdir(parents=True, exist_ok=True)
        if source.resolve() != target.resolve():
            temp = target.with_suffix(target.suffix + '.new')
            shutil.copy2(source, temp)
            temp.replace(target)
    command = ['env', f'YOUZIPET_INSTALLED_START={app / "start"}',
               f'YOUZIPET_BIN={app / "youzipet-linux"}',
               f'NES_RENDER_WGPU_LIB={app / "libwgpu_native.so"}', sys.executable,
               str(app / 'launch.py'), str(checkout)]
    start = app / 'start'
    start.write_text('#!/bin/sh\nexec ' + shlex.join(command) + ' "$@"\n', encoding='utf-8')
    start.chmod(0o755)
    entry.write_text('[Desktop Entry]\nType=Application\nName=YouZiPet Linux\n'
                     'Comment=Animated transparent desktop pet\nIcon=applications-games\n'
                     f'Exec={exec_line}\nTerminal=false\nCategories=Game;\n', encoding='utf-8')
    wardrobe_entry = entry.with_name('nes-youzipet-wardrobe.desktop')
    wardrobe_entry.write_text('[Desktop Entry]\nType=Application\nName=YouZiPet Wardrobe\n'
                              'Name[zh_CN]=YouZiPet 换装\n'
                              'Comment=Preview and save outfits for YouZiPet Linux\n'
                              'Icon=applications-games\n'
                              f'Exec={exec_line} --wardrobe\nTerminal=false\nCategories=Game;\n',
                              encoding='utf-8')
    print(entry)
    print(wardrobe_entry)


if __name__ == '__main__':
    main()
