//! The text was saved somewhere else since this edit began: shows both versions and lets the user choose
//! (apps/web/src/components/notes/ConflictDialog.tsx). Closing it keeps editing; the next save asks again.

use std::rc::Rc;

use gpui_kit::{
    App, ParentElement as _, SharedString, Styled as _, Window,
    component::{WindowExt as _, button::Button, notification::Notification},
    div,
    prelude::*,
    px,
};
use marginalia_core::{diff::common_lines, strings::Strings};

use crate::{
    theme::tokens,
    ui::{self, Look as _},
};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Choice {
    Mine,
    Theirs,
    Both,
}

fn version(id: &'static str, title: &'static str, text: &str, common: &[bool], cx: &App) -> gpui_kit::Div {
    use gpui_kit::component::ActiveTheme as _;
    let t = *tokens(cx);
    let lines = text.split('\n').zip(common).map(|(line, common)| {
        let line = if line.is_empty() { " ".to_owned() } else { line.to_owned() };
        div().px_3().when(!common, |row| row.bg(t.mark)).child(line)
    });
    div().flex_1().min_w_0().child(div().mb_1p5().font_px(13.).medium().child(title)).child(
        div()
            .id(id)
            .h(px(340.))
            .overflow_y_scroll()
            .rounded(px(7.))
            .border_1()
            .border_color(t.border)
            .py_2()
            .font_family(cx.theme().mono_font_family.clone())
            .font_px(12.)
            .children(lines),
    )
}

/// `theirs`: what is saved now, `None` when it was deleted.
pub fn ask(
    s: &'static Strings,
    mine: String,
    theirs: Option<String>,
    window: &mut Window,
    cx: &mut App,
    choose: impl Fn(Choice, &mut Window, &mut App) + 'static,
) {
    let choose = Rc::new(choose);
    let (left, right) = common_lines(&mine, theirs.as_deref().unwrap_or_default());
    window.open_dialog(cx, move |dialog, _, cx| {
        let button = |button: Button, choice: Choice| {
            let choose = choose.clone();
            button.on_click(move |_, window, cx| {
                window.close_dialog(cx);
                let choose = choose.clone();
                window.defer(cx, move |window, cx| choose(choice, window, cx));
            })
        };
        let deleted = theirs.is_none();
        ui::asking(dialog).title(s.conflict_title).w(px(if deleted { 520. } else { 820. })).child(
            div()
                .flex()
                .flex_col()
                .gap_3()
                .child(div().font_px(13.).child(if deleted { s.conflict_deleted } else { s.conflict_hint }))
                .child(
                    div().flex().gap_3().child(version("conflict-mine", s.conflict_mine, &mine, &left, cx)).children(
                        theirs.as_ref().map(|theirs| version("conflict-theirs", s.conflict_theirs, theirs, &right, cx)),
                    ),
                )
                .child(
                    div()
                        .flex()
                        .justify_end()
                        .gap_2()
                        .when(!deleted, |row| row.child(button(ui::outline("use-both", s.use_both), Choice::Both)))
                        .child(button(
                            ui::outline("use-theirs", if deleted { s.drop_mine } else { s.use_theirs }),
                            Choice::Theirs,
                        ))
                        .child(button(ui::primary("use-mine", s.use_mine), Choice::Mine)),
                ),
        )
    });
}

/// Says that something happened that `undo` takes back. `stays`: until it is closed, as nothing else brings it back.
pub fn offer_undo(
    text: impl Into<SharedString>,
    label: &'static str,
    stays: bool,
    window: &mut Window,
    cx: &mut App,
    undo: impl Fn(&mut Window, &mut App) + 'static,
) {
    let note = undo_note(text, label, undo);
    window.push_notification(note.autohide(!stays), cx);
}

/// The same, to be taken back with `remove_notification`.
pub fn undo_note(
    text: impl Into<SharedString>,
    label: &'static str,
    undo: impl Fn(&mut Window, &mut App) + 'static,
) -> Notification {
    let undo = Rc::new(undo);
    Notification::info(text).action(move |_, _, cx| {
        let undo = undo.clone();
        ui::outline("undo", label).on_click(cx.listener(move |note, _, window, cx| {
            note.dismiss(window, cx);
            let undo = undo.clone();
            window.defer(cx, move |window, cx| undo(window, cx));
        }))
    })
}
