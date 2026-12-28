//! Every character of Big5, as libX11 (and so ibus-x11) sends it in each locale. `capture.py` made the files.

use std::fs;
use std::path::Path;

use xim_ctext::compound_text_to_utf8;

fn check(name: &str, text: &str) {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/big5");
    let expected = fs::read_to_string(folder.join(text)).unwrap();
    let decoded = compound_text_to_utf8(&fs::read(folder.join(name)).unwrap()).unwrap();
    let wrong: String = expected
        .chars()
        .zip(decoded.chars())
        .filter(|(expected, decoded)| expected != decoded)
        .map(|(expected, _)| expected)
        .collect();
    assert_eq!(wrong, "", "{name}");
    assert_eq!(decoded.chars().count(), expected.chars().count(), "{name}");
}

#[test]
fn frequent_and_less_frequent_characters() {
    // 5401 frequent and 7652 less frequent ones.
    for name in [
        "fallback",
        "en_US",
        "zh_TW",
        "zh_HK",
        "zh_CN",
        "zh_CN.gbk",
        "ja_JP",
        "ko_KR",
    ] {
        check(&format!("{name}.ctext"), "han.txt");
    }
}

#[test]
fn symbols() {
    check("symbols.ctext", "../../src/big5_symbols.txt");
}
