"""Records what libX11 sends for Big5 text, as big5/<name>.ctext: `python3 capture.py`, under any X server.

ibus-x11 encodes with the same call. The result depends on the locale of the program: `fallback` is C, as in ibus-x11,
which never sets one. The others need `locale -a` to list them (or LOCPATH, see localedef).
"""
import ctypes
import os
import subprocess
import sys
from pathlib import Path

LOCALES = {"fallback": "C", "en_US": "en_US.UTF-8", "zh_TW": "zh_TW.UTF-8", "zh_HK": "zh_HK.UTF-8",
           "zh_CN": "zh_CN.UTF-8", "zh_CN.gbk": "zh_CN.GBK", "ja_JP": "ja_JP.UTF-8", "ko_KR": "ko_KR.UTF-8"}
FOLDER = Path(__file__).parent / "big5"


def big5(first: int, last: int) -> str:
    codes = (code for code in range(first, last + 1) if 0x40 <= code & 0xFF <= 0x7E or 0xA1 <= code & 0xFF <= 0xFE)
    return b"".join(code.to_bytes(2, "big") for code in codes).decode("big5")


class TextProperty(ctypes.Structure):
    _fields_ = [("value", ctypes.POINTER(ctypes.c_ubyte)), ("encoding", ctypes.c_ulong), ("format", ctypes.c_int),
                ("length", ctypes.c_ulong)]


def encode(text: str) -> bytes:
    x11 = ctypes.CDLL("libX11.so.6")
    x11.XOpenDisplay.restype = ctypes.c_void_p
    display = ctypes.c_void_p(x11.XOpenDisplay(None))
    assert display, "no X server"
    result = TextProperty()
    compound_text = 1  # XCompoundTextStyle
    status = x11.Xutf8TextListToTextProperty(display, (ctypes.c_char_p * 1)(text.encode()), 1, compound_text,
                                             ctypes.byref(result))
    assert status == 0, status
    return bytes(result.value[: result.length])


if len(sys.argv) == 1:
    for name, locale in LOCALES.items():
        env = {**os.environ, "LC_ALL": "C", "PYTHONUTF8": "1"}
        subprocess.run([sys.executable, __file__, name, locale], env=env, check=True)
else:
    _, name, locale = sys.argv
    libc = ctypes.CDLL(None)
    libc.setlocale.restype = ctypes.c_char_p
    assert libc.setlocale(6, locale.encode()), f"{locale} is not installed"  # 6: LC_ALL
    FOLDER.mkdir(exist_ok=True)
    text = big5(0xA440, 0xC67E) + big5(0xC940, 0xF9D5)
    (FOLDER / f"{name}.ctext").write_bytes(encode(text))
    (FOLDER / "han.txt").write_text(text, "utf-8")
    if name == "zh_TW":
        symbols = big5(0xA140, 0xA3BF) + big5(0xC6A1, 0xC7FC)
        (FOLDER / "symbols.ctext").write_bytes(encode(symbols))
        (FOLDER / "symbols.txt").write_text(symbols, "utf-8")
