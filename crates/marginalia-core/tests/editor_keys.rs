//! The keys of the note editor against what the web editor does (apps/web/tests/editor-keys.test.mjs keeps the answers
//! in step with it). `█` is the cursor and `░` the other end of a selection.

use marginalia_core::{
    edit::{Edit, wrap},
    keys::{self, Towards},
};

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

fn press(key: &str, marked: &str) -> String {
    let Place { doc, anchor, head } = read(marked);
    let selection = anchor.min(head)..anchor.max(head);
    let plain = |doc: &str, selection: std::ops::Range<usize>| {
        // What the text field does by itself.
        let start = if selection.is_empty() {
            doc[..selection.start].char_indices().next_back().map_or(0, |(at, _)| at)
        } else {
            selection.start
        };
        Edit { range: start..selection.end, text: String::new(), select: start..start }
    };
    let edit = match key {
        "Enter" => Some(keys::enter(&doc, selection.clone())),
        "Shift-Enter" => Some(keys::new_line(&doc, selection.clone())),
        "Mod-Enter" => Some(keys::line_below(&doc, selection.clone())),
        "Backspace" => {
            let markup = selection.is_empty().then(|| keys::delete_back(&doc, head)).flatten();
            Some(markup.unwrap_or_else(|| plain(&doc, selection.clone())))
        }
        "Tab" | "Mod-]" => Some(keys::indent(&doc, selection.clone())),
        "Shift-Tab" | "Mod-[" => keys::outdent(&doc, selection.clone()),
        "Alt-ArrowUp" => keys::move_lines(&doc, selection.clone(), Towards::Up),
        "Alt-ArrowDown" => keys::move_lines(&doc, selection.clone(), Towards::Down),
        "Shift-Alt-ArrowUp" => Some(keys::copy_lines(&doc, selection.clone(), Towards::Up)),
        "Shift-Alt-ArrowDown" => Some(keys::copy_lines(&doc, selection.clone(), Towards::Down)),
        "Shift-Mod-k" => Some(keys::delete_lines(&doc, selection.clone(), head)),
        "Alt-l" => {
            let select = keys::whole_lines(&doc, &selection);
            Some(Edit { range: 0..0, text: String::new(), select })
        }
        "Mod-/" => Some(keys::comment_lines(&doc, selection.clone())),
        "Alt-A" => Some(keys::comment_selection(&doc, selection.clone())),
        "Mod-b" => Some(wrap(&doc, selection.clone(), "**", "粗體")),
        "Mod-Shift-h" => Some(wrap(&doc, selection.clone(), "==", "重點")),
        _ => panic!("no such key: {key}"),
    };
    let mut out = doc;
    let select = edit.map_or(selection, |edit| {
        out.replace_range(edit.range, &edit.text);
        edit.select
    });
    let (first, last) = if head < anchor && key != "Alt-l" { ('█', "░") } else { ('░', "█") };
    out.insert_str(select.end, if select.is_empty() { "█" } else { last });
    if !select.is_empty() {
        out.insert(select.start, first);
    }
    out
}

#[test]
fn keys_do_what_they_do_on_the_web() {
    let path = std::env::var("EDITOR_KEYS").unwrap_or_else(|_| "tests/editor_keys.json".into());
    let cases: Vec<[String; 3]> = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    let mut wrong = Vec::new();
    for [key, before, after] in &cases {
        let got = std::panic::catch_unwind(|| press(key, before)).unwrap_or_else(|_| "panicked".into());
        if got != *after {
            wrong.push(format!("{key} {before:?}\n   web {after:?}\n   got {got:?}"));
        }
    }
    assert!(wrong.is_empty(), "{} of {} differ:\n{}", wrong.len(), cases.len(), wrong.join("\n"));
}
