//! The note editor's keys through the real window. What each does to a text is tested in `marginalia-core`.

use super::*;
use crate::editor::NoteEditor;
use gpui_kit::Focusable as _;
use notes::Notes;

#[path = "../../../../crates/marginalia-core/tests/notes/mod.rs"]
mod notes;

/// Shows `marked` in the editor: `█` is the cursor and `░` the other end of the selection.
fn put(driver: &mut Driver, editor: &Entity<NoteEditor>, marked: &str) {
    let text = marked.replace(['█', '░'], "");
    let head = marked.replace('░', "").find('█').unwrap();
    let anchor = marked.replace('█', "").find('░').unwrap_or(head);
    driver.act(|window, cx| {
        let state = editor.read(cx).state();
        state.update(cx, |state, cx| {
            state.select_all(window, cx);
            state.replace(text, window, cx);
            state.set_selected_range_with_direction(anchor.min(head)..anchor.max(head), head < anchor, cx);
        });
    });
}

fn shown(driver: &mut Driver, editor: &Entity<NoteEditor>) -> String {
    driver.act(|_, cx| {
        let editor = editor.read(cx);
        let state = editor.state();
        let state = state.read(cx);
        let mut text = editor.text(cx);
        let range = state.selected_range();
        let (first, last) = if state.is_selection_reversed() { ('█', '░') } else { ('░', '█') };
        text.insert(range.end, last);
        if !range.is_empty() {
            text.insert(range.start, first);
        }
        text
    })
}

fn press(driver: &mut Driver, key: &str) {
    driver.act(|window, cx| {
        window.press(key, cx);
        window.render_frame(cx);
    });
}

#[gpui_kit::test]
fn keys_of_the_note_editor(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (mut driver, shell) = open(dir.path(), cx);
    let editor = type_into_note(&mut driver, &shell, "");
    let mac = cfg!(target_os = "macos");
    for (key, before, after) in [
        ("enter", "- 一█", "- 一\n- █"),
        ("enter", "1. 一█\n2. 二", "1. 一\n2. █\n3. 二"),
        ("enter", "- [x] 一█", "- [x] 一\n- [ ] █"),
        ("enter", "- 一\n- 二\n- █", "- 一\n- 二\n█"),
        ("enter", "沒有清單█", "沒有清單\n█"),
        ("shift-enter", "- 一█", "- 一\n█"),
        ("secondary-enter", "- █一", "- 一\n█"),
        ("backspace", "- 一\n- █", "- 一\n  █"),
        ("backspace", "字詞█", "字█"),
        ("tab", "- 一\n- 二█", "- 一\n  - 二█"),
        ("tab", "- ░一\n- 二█", "  - ░一\n  - 二█"),
        ("tab", "- █一\n- 二░", "  - █一\n  - 二░"),
        ("shift-tab", "  - ░一\n  - 二█", "- ░一\n- 二█"),
        ("secondary-]", "字█", "  字█"),
        ("secondary-[", "  字█", "字█"),
        ("alt-up", "一\n二█", "二█\n一"),
        ("alt-down", "一█\n二", "二\n一█"),
        ("shift-alt-up", "一█", "一█\n一"),
        ("shift-alt-down", "一█", "一\n一█"),
        ("secondary-shift-k", "一█\n二", "二█"),
        (if mac { "ctrl-l" } else { "alt-l" }, "一█\n二", "░一\n█二"),
        ("secondary-/", "字█", "<!-- 字█ -->"),
        (if mac { "ctrl-shift-a" } else { "alt-shift-a" }, "一░二█", "一<!-- ░二█ -->"),
        (if mac { "ctrl-shift-a" } else { "alt-shift-a" }, "<!--　░中文█　-->", "░中文█"),
        ("secondary-/", "<!--　\n甲█乙\n　-->", "\n甲█乙\n"),
        ("enter", "  >\n>乙丙█", "  >\n>乙丙\n>█"),
        ("enter", "> 甲\n>\n>🍎█", "> 甲\n>\n>🍎\n> █"),
        ("secondary-b", "一░二█", "一**░二█**"),
        ("secondary-shift-h", "一░二█", "一==░二█=="),
    ] {
        put(&mut driver, &editor, before);
        press(&mut driver, key);
        assert_eq!(shown(&mut driver, &editor), after, "{key} on {before:?}");
        // Undo takes back all of it at once, with the cursor.
        if !key.ends_with("-l") {
            press(&mut driver, "secondary-z");
            assert_eq!(shown(&mut driver, &editor), before, "undoing {key}");
            press(&mut driver, "secondary-shift-z");
            assert_eq!(shown(&mut driver, &editor), after, "redoing {key}");
        }
    }

    // Two cursors: a plain line break and whole lines, at both.
    put(&mut driver, &editor, "一二█\n三四");
    press(&mut driver, "secondary-alt-down");
    press(&mut driver, "tab");
    assert_eq!(driver.act(|_, cx| editor.read(cx).text(cx)), "  一二\n  三四");
    driver.close();
}

#[gpui_kit::test]
fn undo_takes_back_any_key_in_any_note(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (mut driver, shell) = open(dir.path(), cx);
    let editor = type_into_note(&mut driver, &shell, "");
    driver.act(|_, cx| cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string("https://example.org/a".into())));
    let mac = cfg!(target_os = "macos");
    let keys = [
        "enter",
        "shift-enter",
        "secondary-enter",
        "backspace",
        "tab",
        "shift-tab",
        "secondary-]",
        "secondary-[",
        "alt-up",
        "alt-down",
        "shift-alt-up",
        "shift-alt-down",
        "secondary-shift-k",
        if mac { "ctrl-l" } else { "alt-l" },
        "secondary-/",
        if mac { "ctrl-shift-a" } else { "alt-shift-a" },
        "secondary-b",
        "secondary-shift-h",
        "secondary-v",
    ];
    let mut notes = Notes(39);
    for _ in 0..50 {
        let mut marked = notes.next();
        let head = notes.place(&marked);
        let anchor = if notes.below(2) == 0 { head } else { notes.place(&marked) };
        marked.insert(anchor.max(head), if head < anchor { '░' } else { '█' });
        if anchor != head {
            marked.insert(anchor.min(head), if head < anchor { '█' } else { '░' });
        }
        for turn in 0..4 {
            let key = if turn == 0 { "secondary-v" } else { keys[notes.below(keys.len())] };
            put(&mut driver, &editor, &marked);
            let text = driver.act(|_, cx| editor.read(cx).text(cx));
            driver.act(|window, cx| window.press(key, cx));
            driver.cx.run_until_parked();
            if driver.act(|_, cx| editor.read(cx).text(cx)) != text {
                driver.act(|window, cx| window.press("secondary-z", cx));
                assert_eq!(shown(&mut driver, &editor), marked, "undoing {key}");
            }
        }
        driver.act(|window, cx| window.render_frame(cx));
    }
    driver.close();
}

#[gpui_kit::test]
fn keys_meant_for_an_input_method_change_nothing(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (mut driver, shell) = open(dir.path(), cx);
    let editor = type_into_note(&mut driver, &shell, "");
    put(&mut driver, &editor, "- █");
    let state = driver.act(|_, cx| editor.read(cx).state());
    driver.act(|window, cx| {
        let mut input = TestInput::new(ElementInputHandler::new(window.bounds(), state.clone()), window);
        input.compose_text(None, "ㄋㄧˇ", Some(3..3), cx);
    });
    for key in ["enter", "shift-enter", "secondary-enter", "tab", "shift-tab", "alt-up", "secondary-]"] {
        press(&mut driver, key);
        assert_eq!(driver.act(|_, cx| editor.read(cx).text(cx)), "- ㄋㄧˇ", "{key}");
        assert!(driver.act(|_, cx| state.read(cx).is_composing()), "{key}");
    }
    driver.act(|window, cx| {
        TestInput::new(ElementInputHandler::new(window.bounds(), state.clone()), window).commit_text("你", cx);
    });
    press(&mut driver, "enter");
    assert_eq!(shown(&mut driver, &editor), "- 你\n- █");
    driver.close();
}

#[gpui_kit::test]
fn escape_and_tab_leave_the_note_editor(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (mut driver, shell) = open(dir.path(), cx);
    let editor = type_into_note(&mut driver, &shell, "");
    let state = driver.act(|_, cx| editor.read(cx).state());
    let focused = |driver: &mut Driver| driver.act(|window, cx| state.focus_handle(cx).is_focused(window));
    put(&mut driver, &editor, "字█");
    press(&mut driver, "tab");
    assert_eq!(shown(&mut driver, &editor), "  字█");
    assert_eq!(driver.act(|window, cx| window.notifications(cx).len()), 1, "how to leave is said");
    assert!(driver.act(|_, cx| crate::session::settings(cx).tab_hint));
    press(&mut driver, "tab");
    assert_eq!(driver.act(|window, cx| window.notifications(cx).len()), 1, "once");
    press(&mut driver, "escape");
    press(&mut driver, "tab");
    assert_eq!(shown(&mut driver, &editor), "    字█");
    assert!(!focused(&mut driver));
    driver.close();
}

#[gpui_kit::test]
fn an_address_pasted_over_words_becomes_a_link(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (mut driver, shell) = open(dir.path(), cx);
    let editor = type_into_note(&mut driver, &shell, "");
    for (before, pasted, after) in [
        ("看░這裡█。", "https://example.com/a", "看[░這裡█](https://example.com/a)。"),
        ("看█。", "https://example.com/a", "看https://example.com/a█。"),
        ("看░這裡█。", "那裡", "看那裡█。"),
        ("`░code█`", "https://example.com", "`https://example.com█`"),
        ("░USB_C█", "https://example.com", "[░USB_C█](https://example.com)"),
        ("░一\n二█", "https://example.com", "https://example.com█"),
        ("前文░和 ![圖█](a.png)", "https://example.com", "前文https://example.com█](a.png)"),
        (
            "[░站█](https://a.b)\n\n1. ```\n- 二",
            "https://example.com",
            "[https://example.com█](https://a.b)\n\n1. ```\n- 二",
        ),
        ("    ░code█", "https://example.com", "    https://example.com█"),
        ("# ░ 甲乙█", "https://example.com", "#  [░甲乙█](https://example.com)"),
        ("░一\n\n二█", "https://example.com", "https://example.com█"),
    ] {
        put(&mut driver, &editor, before);
        driver.act(|_, cx| cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(pasted.into())));
        press(&mut driver, "secondary-v");
        driver.cx.run_until_parked();
        assert_eq!(shown(&mut driver, &editor), after);
        press(&mut driver, "secondary-z");
        assert_eq!(shown(&mut driver, &editor), before, "undoing it");
    }
    driver.close();
}
