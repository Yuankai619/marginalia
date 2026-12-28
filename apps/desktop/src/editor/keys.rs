//! The keys of the note editor that a text field does not have by itself. What they do is in `marginalia_core::keys`.

use std::time::{Duration, Instant};

use gpui_kit::{
    Focusable as _,
    base::input::{AddCursorAbove, AddCursorBelow},
    component::{
        WindowExt as _,
        input::{Escape, Indent, Outdent},
        notification::Notification,
    },
};
use marginalia_core::keys::{self, Towards};

use super::*;

gpui_kit::actions!(
    note_editor,
    [
        Continue,
        NewLine,
        LineBelow,
        DeleteBack,
        In,
        Out,
        InAlways,
        OutAlways,
        MoveLinesUp,
        MoveLinesDown,
        CopyLinesUp,
        CopyLinesDown,
        DeleteLines,
        SelectLines,
        CommentLines,
        CommentSelection,
        ToggleTab,
    ]
);

/// The text itself. What it does not take goes on to the field's own binding of the key.
const TEXT: &str = "NoteEditor > Input";
/// How long Tab leaves the editor after Escape.
const LEAVING: Duration = Duration::from_secs(2);
const TAB_HINT: &str = "Tab 會縮排。要離開編輯器，先按 Esc 再按 Tab。";

pub fn bind(cx: &mut App) {
    let mac = cfg!(target_os = "macos");
    let text = Some(TEXT);
    cx.bind_keys([
        KeyBinding::new("enter", Continue, text),
        KeyBinding::new("shift-enter", NewLine, text),
        KeyBinding::new(main_key!("enter"), LineBelow, text),
        KeyBinding::new("backspace", DeleteBack, text),
        KeyBinding::new("tab", In, text),
        KeyBinding::new("shift-tab", Out, text),
        KeyBinding::new(main_key!("]"), InAlways, text),
        KeyBinding::new(main_key!("["), OutAlways, text),
        KeyBinding::new("alt-up", MoveLinesUp, text),
        KeyBinding::new("alt-down", MoveLinesDown, text),
        KeyBinding::new("shift-alt-up", CopyLinesUp, text),
        KeyBinding::new("shift-alt-down", CopyLinesDown, text),
        KeyBinding::new(main_key!("alt-up"), AddCursorAbove, text),
        KeyBinding::new(main_key!("alt-down"), AddCursorBelow, text),
        KeyBinding::new(main_key!("shift-k"), DeleteLines, text),
        KeyBinding::new(if mac { "ctrl-l" } else { "alt-l" }, SelectLines, text),
        KeyBinding::new(main_key!("/"), CommentLines, text),
        KeyBinding::new(if mac { "ctrl-shift-a" } else { "alt-shift-a" }, CommentSelection, text),
        KeyBinding::new(if mac { "shift-alt-m" } else { "ctrl-m" }, ToggleTab, text),
    ]);
    #[cfg(target_os = "macos")]
    {
        use gpui_kit::component::input::{Delete, MoveDown, MovePageDown, MoveUp};
        cx.bind_keys([
            KeyBinding::new("ctrl-p", MoveUp, text),
            KeyBinding::new("ctrl-n", MoveDown, text),
            KeyBinding::new("ctrl-d", Delete, text),
            KeyBinding::new("ctrl-v", MovePageDown, text),
        ]);
    }
}

/// When Tab goes to the next button instead of indenting.
#[derive(Default)]
pub(super) struct Leaving {
    until: Option<Instant>,
    always: bool,
}

/// What is selected, and which end the cursor is at.
struct Selected {
    range: Range<usize>,
    head: usize,
}

impl NoteEditor {
    /// The cursor is in the text and no input method is composing there.
    fn ready(&self, window: &Window, cx: &App) -> bool {
        self.state.focus_handle(cx).is_focused(window) && !self.state.read(cx).is_composing()
    }

    /// Whether a key is for the text with one cursor in it. Otherwise it goes on to whoever has the focus, but not
    /// while an input method is composing: then it was meant for that.
    fn takes_key(&self, window: &Window, cx: &mut Context<Self>) -> bool {
        let state = self.state.read(cx);
        if !self.state.focus_handle(cx).is_focused(window) {
            cx.propagate();
            return false;
        }
        if state.is_composing() {
            return false;
        }
        if state.selections().len() > 1 {
            cx.propagate();
            return false;
        }
        true
    }

    /// Does what `make` says, if anything.
    fn press(
        &mut self,
        make: impl FnOnce(&str, Selected) -> Option<Edit>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let text = self.text(cx);
        let state = self.state.read(cx);
        let range = state.selected_range();
        let reversed = state.is_selection_reversed();
        let head = if reversed { range.start } else { range.end };
        let Some(edit) = make(&text, Selected { range, head }) else {
            return false;
        };
        self.write(edit, reversed, window, cx);
        true
    }

    /// Tab and Shift+Tab leave the editor right after Escape.
    fn leaves(&self) -> bool {
        self.leaving.always || self.leaving.until.is_some_and(|until| Instant::now() < until)
    }

    fn shift(&mut self, further: bool, window: &mut Window, cx: &mut Context<Self>) {
        let state = self.state.read(cx);
        if state.selections().len() > 1 && self.ready(window, cx) {
            // The field can do this for every cursor.
            window.dispatch_action(if further { Box::new(Indent) } else { Box::new(Outdent) }, cx);
        } else if self.takes_key(window, cx) {
            self.press(
                |doc, at| {
                    if further { Some(keys::indent(doc, at.range)) } else { keys::outdent(doc, at.range) }
                },
                window,
                cx,
            );
        }
    }

    fn tab(&mut self, further: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.ready(window, cx) {
            if self.leaves() {
                self.leaving.until = None;
                return if further { window.focus_next(cx) } else { window.focus_prev(cx) };
            }
            if further && !session::settings(cx).tab_hint {
                session::configure(cx, |settings| settings.tab_hint = true);
                window.push_notification(Notification::info(TAB_HINT), cx);
            }
        }
        self.shift(further, window, cx);
    }

    /// Selected words become a link when an address is pasted over them.
    pub(super) fn paste_link(&mut self, item: &ClipboardItem, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(address) = item.text().filter(|_| self.state.read(cx).selections().len() == 1) else {
            return false;
        };
        self.press(|doc, at| keys::link(doc, at.range, &address), window, cx)
    }
}

/// Hears the keys for `editor` in `element`, which has the text in it.
pub(super) fn listen<E: InteractiveElement>(element: E, cx: &mut Context<NoteEditor>) -> E {
    macro_rules! edits {
        ($element:expr, $($action:ident => $make:expr),+ $(,)?) => {
            $element$(.on_action(cx.listener(|editor, _: &$action, window, cx| {
                if editor.takes_key(window, cx) {
                    editor.press($make, window, cx);
                }
            })))+
        };
    }
    let element = edits!(
        element,
        Continue => |doc, at| Some(keys::enter(doc, at.range)),
        NewLine => |doc, at| Some(keys::new_line(doc, at.range)),
        LineBelow => |doc, at| Some(keys::line_below(doc, at.range)),
        MoveLinesUp => |doc, at| keys::move_lines(doc, at.range, Towards::Up),
        MoveLinesDown => |doc, at| keys::move_lines(doc, at.range, Towards::Down),
        CopyLinesUp => |doc, at| Some(keys::copy_lines(doc, at.range, Towards::Up)),
        CopyLinesDown => |doc, at| Some(keys::copy_lines(doc, at.range, Towards::Down)),
        DeleteLines => |doc, at| Some(keys::delete_lines(doc, at.range, at.head)),
        CommentLines => |doc, at| Some(keys::comment_lines(doc, at.range)),
        CommentSelection => |doc, at| Some(keys::comment_selection(doc, at.range)),
    );
    element
        .on_action(cx.listener(|editor, _: &DeleteBack, window, cx| {
            // An input method that leaves Backspace to the field wants a character of its own text deleted.
            if editor.state.read(cx).is_composing() {
                cx.propagate();
            } else if editor.takes_key(window, cx) {
                let markup = |doc: &str, at: Selected| at.range.is_empty().then(|| keys::delete_back(doc, at.head))?;
                if !editor.press(markup, window, cx) {
                    cx.propagate();
                }
            }
        }))
        .on_action(cx.listener(|editor, _: &SelectLines, window, cx| {
            if editor.takes_key(window, cx) {
                let text = editor.text(cx);
                editor.state.update(cx, |state, cx| {
                    state.set_selected_range(keys::whole_lines(&text, &state.selected_range()), cx);
                });
            }
        }))
        .on_action(cx.listener(|editor, _: &In, window, cx| editor.tab(true, window, cx)))
        .on_action(cx.listener(|editor, _: &Out, window, cx| editor.tab(false, window, cx)))
        .on_action(cx.listener(|editor, _: &InAlways, window, cx| editor.shift(true, window, cx)))
        .on_action(cx.listener(|editor, _: &OutAlways, window, cx| editor.shift(false, window, cx)))
        .on_action(cx.listener(|editor, _: &ToggleTab, _, _| editor.leaving.always = !editor.leaving.always))
        .capture_action(cx.listener(|editor, _: &Escape, window, cx| {
            if editor.ready(window, cx) {
                editor.leaving.until = Some(Instant::now() + LEAVING);
            }
        }))
}
