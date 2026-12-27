"""Built-in UI languages. Original catalog and save data stay untranslated."""
from functools import lru_cache
import json
import os
from pathlib import Path
from tempfile import NamedTemporaryFile

LANGUAGES = {'zh': '简体中文', 'ja': '日本語', 'en': 'English'}


def language_path():
    home = Path(os.environ.get('XDG_CONFIG_HOME') or Path.home() / '.config')
    if not home.is_absolute():
        home = Path.home() / '.config'
    return home / 'nes-youzipet' / 'language'


def saved_language(default='zh'):
    try:
        code = language_path().read_bytes().decode('ascii').strip()
    except (OSError, UnicodeError):
        return default
    return code if code in LANGUAGES else default


def current_language():
    code = os.environ.get('YOUZIPET_LANG')
    return code if code in LANGUAGES else saved_language()


def save_language(code):
    if code not in LANGUAGES:
        raise ValueError(code)
    path = language_path()
    path.parent.mkdir(parents=True, exist_ok=True)
    with NamedTemporaryFile(dir=path.parent, delete=False) as out:
        temp = Path(out.name)
        try:
            out.write(code.encode('ascii'))
            out.close()
            temp.replace(path)
        finally:
            temp.unlink(missing_ok=True)


@lru_cache(maxsize=6)
def translator(code, *, context=''):
    # A layer's “置顶” moves it to the front; a window's means always on top.
    prefix = f'{context}:' if context else ''
    messages = {}
    if code in ('ja', 'en'):
        try:
            data = json.loads(Path(__file__).with_name(f'{code}.json').read_text(encoding='utf-8'))
            if isinstance(data, dict):
                messages = data
        except (OSError, ValueError):
            pass

    def translate(source, **values):
        text = messages.get(prefix + source, source)
        if not isinstance(text, str) or not text:
            text = source
        if not values:
            return text
        try:
            return text.format(**values)
        except (KeyError, ValueError, IndexError):
            return source.format(**values)
    return translate
