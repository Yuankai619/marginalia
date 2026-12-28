//! The keys of the note editor against what the web editor does (apps/web/tests/editor-keys.test.mjs keeps the answers
//! in step with it). A fourth text is what the desktop does on purpose instead. `█` is the cursor and `░` the other end of a selection.

use std::ops::Range;

use marginalia_core::{
    edit::{Edit, wrap},
    keys::{self, Towards},
};
use notes::Notes;

mod notes;

struct Place {
    doc: String,
    anchor: usize,
    head: usize,
}

fn read(marked: &str) -> Place {
    let head = marked.replace('░', "").find('█').unwrap();
    let anchor = marked.replace('█', "").find('░').unwrap_or(head);
    Place { doc: marked.replace(['█', '░'], ""), anchor, head }
}

/// What `key` does to `doc`; `None` when it does nothing.
fn edit(key: &str, doc: &str, selection: Range<usize>, head: usize) -> Option<Edit> {
    let plain = |doc: &str, selection: Range<usize>| {
        // What the text field does by itself.
        let start = if selection.is_empty() {
            doc[..selection.start].char_indices().next_back().map_or(0, |(at, _)| at)
        } else {
            selection.start
        };
        Edit { range: start..selection.end, text: String::new(), select: start..start }
    };
    match key {
        "Enter" => Some(keys::enter(doc, selection.clone())),
        "Shift-Enter" => Some(keys::new_line(doc, selection.clone())),
        "Mod-Enter" => Some(keys::line_below(doc, selection.clone())),
        "Backspace" => {
            let markup = selection.is_empty().then(|| keys::delete_back(doc, head)).flatten();
            Some(markup.unwrap_or_else(|| plain(doc, selection.clone())))
        }
        "Tab" | "Mod-]" => Some(keys::indent(doc, selection.clone())),
        "Shift-Tab" | "Mod-[" => keys::outdent(doc, selection.clone()),
        "Alt-ArrowUp" => keys::move_lines(doc, selection.clone(), Towards::Up),
        "Alt-ArrowDown" => keys::move_lines(doc, selection.clone(), Towards::Down),
        "Shift-Alt-ArrowUp" => Some(keys::copy_lines(doc, selection.clone(), Towards::Up)),
        "Shift-Alt-ArrowDown" => Some(keys::copy_lines(doc, selection.clone(), Towards::Down)),
        "Shift-Mod-k" => Some(keys::delete_lines(doc, selection.clone(), head)),
        "Alt-l" => {
            let select = keys::whole_lines(doc, &selection);
            Some(Edit { range: 0..0, text: String::new(), select })
        }
        "Mod-/" => Some(keys::comment_lines(doc, selection.clone())),
        "Alt-A" => Some(keys::comment_selection(doc, selection.clone())),
        "Mod-b" => Some(wrap(doc, selection.clone(), "**", "粗體")),
        "Mod-Shift-h" => Some(wrap(doc, selection.clone(), "==", "重點")),
        _ => {
            let text = key.strip_prefix("Paste ").unwrap_or_else(|| panic!("no such key: {key}"));
            let end = selection.start + text.len();
            let plain = Edit { range: selection.clone(), text: text.into(), select: end..end };
            Some(keys::link(doc, selection, text).unwrap_or(plain))
        }
    }
}

fn press(key: &str, marked: &str) -> String {
    let Place { doc, anchor, head } = read(marked);
    let selection = anchor.min(head)..anchor.max(head);
    let edit = edit(key, &doc, selection.clone(), head);
    let mut out = doc;
    let select = edit.map_or(selection, |edit| {
        out.replace_range(edit.range, &edit.text);
        edit.select
    });
    let (first, last) = if head < anchor && !["Alt-l", "Mod-b", "Mod-Shift-h"].contains(&key) {
        ('█', "░")
    } else {
        ('░', "█")
    };
    out.insert_str(select.end, if select.is_empty() { "█" } else { last });
    if !select.is_empty() {
        out.insert(select.start, first);
    }
    out
}

#[test]
fn keys_do_what_they_do_on_the_web() {
    let path = std::env::var("EDITOR_KEYS").unwrap_or_else(|_| "tests/editor_keys.json".into());
    let cases: Vec<Vec<String>> = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    let mut wrong = Vec::new();
    for case in &cases {
        let [key, before, web, ours @ ..] = case.as_slice() else { panic!("{case:?}") };
        let after = ours.first().unwrap_or(web);
        let got = std::panic::catch_unwind(|| press(key, before)).unwrap_or_else(|_| "panicked".into());
        if got != *after {
            wrong.push(format!("{key} {before:?}\n   want {after:?}\n   got {got:?}"));
        }
    }
    assert!(wrong.is_empty(), "{} of {} differ:\n{}", wrong.len(), cases.len(), wrong.join("\n"));
}

/// Where the web editor deletes what someone wrote, or leaves half a marker.
#[test]
fn text_stays_where_the_web_editor_deletes_it() {
    for (key, before, after) in [
        ("Enter", "> 甲\n>\n>乙█", "> 甲\n>\n>乙\n> █"),
        ("Enter", "> 甲\n>\n>🍎█", "> 甲\n>\n>🍎\n> █"),
        ("Enter", "> 甲\n>\n>5█", "> 甲\n>\n>5\n> █"),
        ("Enter", "  >\n>乙丙█", "  >\n>乙丙\n>█"),
        ("Enter", "> 甲\n>\n>█", "> 甲\n\n█"),
        ("Enter", "  > 甲\n>\n   > █", "  > 甲\n\n   █"),
        ("Enter", "> 甲\n  >　█", "> 甲\n  >\n> █"),
        ("Backspace", "> 甲\n   > █乙", "> 甲\n   █乙"),
        ("Enter", "- e\u{301}👩‍👩‍👧█", "- e\u{301}👩‍👩‍👧\n- █"),
        ("Enter", "-　甲█", "-　甲\n█"),
        ("Alt-A", "<!--　░中文█　-->", "░中文█"),
        ("Alt-A", "<!--\u{a0}░中文█\u{a0}-->", "░中文█"),
        ("Alt-A", "░<!--　中文　-->█", "░中文█"),
        ("Mod-/", "<!--　\n甲█乙\n　-->", "\n甲█乙\n"),
    ] {
        assert_eq!(press(key, before), after, "{key} on {before:?}");
    }
}

const KEYS: [&str; 18] = [
    "Enter",
    "Shift-Enter",
    "Mod-Enter",
    "Backspace",
    "Tab",
    "Shift-Tab",
    "Alt-ArrowUp",
    "Alt-ArrowDown",
    "Shift-Alt-ArrowUp",
    "Shift-Alt-ArrowDown",
    "Shift-Mod-k",
    "Alt-l",
    "Mod-/",
    "Alt-A",
    "Mod-b",
    "Mod-Shift-h",
    "Paste https://example.org/a",
    "Paste 一般文字",
];

/// What someone wrote, without spaces and what a marker may be made of.
fn written(text: &str) -> Vec<char> {
    text.chars()
        .filter(|char| !char.is_whitespace() && !char.is_ascii_digit() && !"<>!-+*.)[]xX".contains(*char))
        .collect()
}

#[test]
fn no_key_loses_text_or_panics() {
    let mut notes = Notes(39);
    let mut links = 0;
    for _ in 0..20_000 {
        let doc = notes.next();
        let head = notes.place(&doc);
        let anchor = if notes.below(2) == 0 { head } else { notes.place(&doc) };
        let selection = anchor.min(head)..anchor.max(head);
        for key in KEYS {
            let what = || format!("{key} at {anchor}, {head} in {doc:?}");
            let Some(edit) = std::panic::catch_unwind(|| edit(key, &doc, selection.clone(), head))
                .unwrap_or_else(|_| panic!("{}", what()))
            else {
                continue;
            };
            let replaced = doc.get(edit.range.clone()).unwrap_or_else(|| panic!("{}", what()));
            let mut out = doc.clone();
            out.replace_range(edit.range.clone(), &edit.text);
            assert!(out.get(edit.select.clone()).is_some(), "the selection after {}", what());
            let (mut before, mut after) = (written(replaced), written(&edit.text));
            match key {
                "Shift-Mod-k" => continue,
                "Backspace" if selection.is_empty() => assert!(before.len() <= after.len() + 1, "{}", what()),
                "Enter" | "Shift-Enter" | "Backspace" | "Paste 一般文字" if !selection.is_empty() => continue,
                "Alt-ArrowUp" | "Alt-ArrowDown" => {
                    before.sort_unstable();
                    after.sort_unstable();
                    assert_eq!(before, after, "{}", what());
                }
                key if key.starts_with("Paste") => {
                    assert!(out.starts_with(&doc[..selection.start]), "{}", what());
                    assert!(out.ends_with(&doc[selection.end..]), "{}", what());
                    if edit.text != key["Paste ".len()..] {
                        assert_eq!(edit.text, format!("[{replaced}](https://example.org/a)"), "{}", what());
                        // One more link, and the others as they were.
                        let mut addresses = addresses(&doc);
                        addresses.push("https://example.org/a".into());
                        addresses.sort_unstable();
                        assert_eq!(self::addresses(&out), addresses, "{}", what());
                        links += 1;
                    }
                }
                key if key.starts_with("Shift-Alt") => assert!(before.is_empty(), "{}", what()),
                "Mod-b" | "Mod-Shift-h" => assert!(edit.text.contains(replaced), "{}", what()),
                _ => assert_eq!(before, after, "{}", what()),
            }
        }
    }
    assert!(links > 500, "{links} links");
}

/// Where the links and images of `doc` go, in order of the address.
fn addresses(doc: &str) -> Vec<String> {
    let mut found = Vec::new();
    let mut nodes = vec![markdown::to_mdast(doc, &markdown::ParseOptions::gfm()).unwrap()];
    while let Some(node) = nodes.pop() {
        match &node {
            markdown::mdast::Node::Link(link) => found.push(link.url.clone()),
            markdown::mdast::Node::Image(image) => found.push(image.url.clone()),
            _ => {}
        }
        nodes.extend(node.children().into_iter().flatten().cloned());
    }
    found.sort_unstable();
    found
}
