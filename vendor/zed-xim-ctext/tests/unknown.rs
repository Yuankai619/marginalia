//! `zed-xim` calls `.expect()` on the result, so nothing an input method sends may fail.

use xim_ctext::compound_text_to_utf8;

fn decode(bytes: &[u8]) -> String {
    compound_text_to_utf8(bytes).unwrap()
}

#[test]
fn characters_of_unknown_sets_become_replacements() {
    // CNS 11643 planes 1 and 2, in GL and in GR. libX11 has them but prefers other sets.
    assert_eq!(
        decode(b"a\x1b$(G\x44\x21\x44\x22\x1b(Bb"),
        "a\u{fffd}\u{fffd}b"
    );
    assert_eq!(decode(b"a\x1b$)H\xc4\xa1b"), "a\u{fffd}b");
    // The set stays designated after a UTF-8 segment.
    assert_eq!(
        decode(b"\x1b$(G\x44\x21\x1b%G\xe5\x97\x8e\x1b%@\x44\x22"),
        "\u{fffd}嗎\u{fffd}"
    );
    assert_eq!(decode(b"\x1b(zab\x1b(Bc"), "\u{fffd}\u{fffd}c");
    assert_eq!(decode(b"\x1b-z\xe1b"), "\u{fffd}b");
    assert_eq!(
        decode(b"a\x1b%/2\x80\x89cns-0\x02\xa1\xa2\xa3b"),
        "a\u{fffd}\u{fffd}b"
    );
    assert_eq!(decode(b"a\x1b%/2\x80\x88cns-0\x02\xa1\xa2b"), "a\u{fffd}b");
}

#[test]
fn extended_segments_end_where_they_say() {
    let text = b"\x1b%/2\x80\x89big5-0\x02\xb6\xdc OK \x1b%/2\x80\x8ebig5hkscs-0\x02\xa9\x70!\x1b%/2\x80\x88gbk-0\x02\x81\x47";
    assert_eq!(decode(text), "嗎 OK 妳!丟");
}

#[test]
fn extended_segments_can_contain_escape() {
    // ESC $ ( B inside the segment is text and designates nothing.
    let text = b"A\x1b%/2\x80\x8fiso10646-1\x02\x1b$(BOK";
    assert_eq!(decode(text), "A\u{fffd}\u{fffd}OK");
    // What was designated before the segment still is after it.
    let text = b"\x1b$(B\x46\x7c\x1b%/1\x80\x84x-0\x02\x1b%/1\x80\x85x-0\x02\x1b\x4b\x5c";
    assert_eq!(decode(text), "日\u{fffd}本");
    // A sequence cut short by the next one.
    assert_eq!(decode(b"\x1b$\x1b$(B\x46\x7c"), "\u{fffd}日");
}

#[test]
fn malformed_text_does_not_fail() {
    for bytes in [
        &b"\x1b"[..],
        b"\x1b$",
        b"\x1b$(",
        b"\x1b%/",
        b"\x1b%/2",
        b"\x1b%/2\x80",
        b"\x1b%/2\x80\x89big5-0",
        b"\x1b%/9\x80\x80",
        b"\x1b%G\xe5\x97",
    ] {
        assert_eq!(decode(bytes).chars().next(), Some('\u{fffd}'), "{bytes:x?}");
    }
    // Longer than the text, and cut inside a character.
    assert_eq!(
        decode(b"\x1b%/2\xff\xffbig5-0\x02\xb6\xdc\xa9"),
        "嗎\u{fffd}"
    );
    // Noise, weighted towards escape sequences.
    let common = b"\x1b\x1b$()%/-012ABCDGH@\x02\x80\x89";
    let mut seed = 1u32;
    for _ in 0..50_000 {
        let bytes: Vec<u8> = (0..24)
            .map(|_| {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let random = seed >> 16;
                if random & 0x300 == 0 {
                    random as u8
                } else {
                    common[random as usize % common.len()]
                }
            })
            .collect();
        decode(&bytes);
    }
}
