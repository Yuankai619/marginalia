"""Writes big5_symbols.txt: characters 0xa140..=0xa3bf and 0xc6a1..=0xc7fc of Python's own `big5` codec."""

from pathlib import Path

codes = [*range(0xA140, 0xA3C0), *range(0xC6A1, 0xC7FD)]
codes = [code for code in codes if 0x40 <= code & 0xFF <= 0x7E or 0xA1 <= code & 0xFF <= 0xFE]
text = b"".join(code.to_bytes(2, "big") for code in codes).decode("big5")
assert len(text) == len(codes) == 408 + 249
Path(__file__).with_suffix(".txt").write_text(text, "utf-8")
