# zed-xim-ctext, repaired

GPUI talks to X11 input methods through `zed-xim`, which decodes their text with `zed-xim-ctext`. The published
0.3.0 returns an error for JIS X 0212, and `zed-xim` turns that into a panic: with ibus the app died on 嗎, 妳 or 丟
([Riey/xim-rs](https://github.com/Riey/xim-rs), MIT, see `LICENSE`). `[patch.crates-io]` in the workspace puts this copy
in its place.

`src/lib.rs` is `xim-ctext/src/lib.rs` of Riey/xim-rs at `6ac6470` (after 0.5.1, not released), which decodes
JIS X 0212 and keeps the state of GL and GR apart. Changed here:

- Extended segments (`ESC % /`) in Big5, Big5-HKSCS and GBK. They came out as stray text such as `%/2`.
  The length of a segment decides where it ends, so it can contain ESC.
- An unknown character set, unknown escape sequence or invalid UTF-8 becomes U+FFFD. Nothing returns an error.

`diff` against that commit shows exactly these changes; three of its tests expect U+FFFD now.

## The Big5 table

`src/big5_symbols.txt` is the output of `python3 src/big5_symbols.py`: the symbols of Big5 according to the `big5` codec
in the standard library of Python 3.14.4 (PSF License Version 2, see `LICENSE-PYTHON.txt`), which is also what the texts
in `tests/big5/` come from. The Han characters, and the
other sets, come from `encoding_rs`.

`tests/big5/` holds what libX11 1.8.13 sends for all of Big5 in eight locales, recorded by `tests/capture.py`. The one
that matters most is `fallback`: ibus-x11 (1.5.34) never calls `setlocale`, so whatever the user's locale is, Xlib
encodes as in C. Of the 5401 frequent characters it sends 373 in JIS X 0212 (嗎) and 75 in extended segments (產, 啟, 絕).

## Going back to upstream

`zed-xim` 0.3.0 only accepts `zed-xim-ctext` `=0.3.0`, so this needs a GPUI that depends on a repaired release.

1. Update GPUI and see which version its `zed-xim` asks for: `cargo tree -i zed-xim-ctext`.
2. Test that version: `cargo new --lib` somewhere else, copy `tests/` and `src/big5_symbols.txt` to the same places in it,
   `cargo add zed-xim-ctext@=<version> --rename xim_ctext`, `cargo test`.
3. If they pass, delete this folder, its entry in `members` and the `[patch.crates-io]` section.
4. `cargo metadata --format-version 1 > /dev/null` updates `Cargo.lock`. (`cargo update -p` fails: the package is no
   longer in the lock file.)
5. `cargo tree --locked -i zed-xim-ctext` has to show the new version without a path.
