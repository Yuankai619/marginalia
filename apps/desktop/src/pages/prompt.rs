//! A dialog asking for a line of text (and perhaps a second one), then doing something with it that may fail.

use std::rc::Rc;

use gpui_kit::{
    AppContext as _, Context, Entity, Focusable as _, IntoElement, ParentElement as _, Render, SharedString,
    Styled as _, Subscription, Task, Window,
    component::{
        Disableable as _, WindowExt as _,
        input::{Input, InputEvent, InputState},
    },
    div,
    prelude::*,
    px,
};

use crate::{
    net,
    ui::{self, Look as _},
};

impl Wording {
    /// For a new name of something.
    pub fn rename(title: &'static str, label: &'static str) -> Self {
        Self {
            title: title.into(),
            description: "".into(),
            label: label.into(),
            placeholder: "".into(),
            action: "儲存".into(),
            sending: "儲存中…".into(),
            cancel: "取消".into(),
        }
    }
}

pub struct Wording {
    pub title: SharedString,
    pub description: SharedString,
    pub label: SharedString,
    pub placeholder: SharedString,
    pub action: SharedString,
    /// On the same button while it works.
    pub sending: SharedString,
    pub cancel: SharedString,
}

type Submit<T> =
    Rc<dyn Fn(String, String, &mut Window, &mut gpui_kit::App) -> Option<net::Request<marginalia_client::Result<T>>>>;
type Done<T> = Rc<dyn Fn(T, &mut Window, &mut gpui_kit::App)>;

struct Prompt<T: 'static> {
    wording: Wording,
    input: Entity<InputState>,
    /// May stay empty.
    second: Option<(SharedString, Entity<InputState>)>,
    submit: Submit<T>,
    done: Done<T>,
    sending: Option<Task<()>>,
    /// Stays next to the field.
    error: Option<SharedString>,
    _events: Subscription,
}

/// `submit` returns the request, or `None` to refuse the text; `done` runs after the dialog closed.
pub fn open<T: Send + 'static>(
    wording: Wording,
    initial: &str,
    submit: impl Fn(String, &mut Window, &mut gpui_kit::App) -> Option<net::Request<marginalia_client::Result<T>>> + 'static,
    done: impl Fn(T, &mut Window, &mut gpui_kit::App) + 'static,
    window: &mut Window,
    cx: &mut gpui_kit::App,
) {
    open_with(wording, initial, None, move |text, _, window, cx| submit(text, window, cx), done, window, cx);
}

/// With a second, optional line: its label and what it starts with.
pub fn open_with<T: Send + 'static>(
    wording: Wording,
    initial: &str,
    second: Option<(SharedString, String)>,
    submit: impl Fn(String, String, &mut Window, &mut gpui_kit::App) -> Option<net::Request<marginalia_client::Result<T>>>
    + 'static,
    done: impl Fn(T, &mut Window, &mut gpui_kit::App) + 'static,
    window: &mut Window,
    cx: &mut gpui_kit::App,
) {
    let title = wording.title.clone();
    let input =
        cx.new(|cx| limited(window, cx).placeholder(wording.placeholder.clone()).default_value(initial.to_owned()));
    let second = second.map(|(label, value)| (label, cx.new(|cx| limited(window, cx).default_value(value))));
    let prompt = cx.new(|cx| Prompt {
        second,
        _events: cx.subscribe_in(&input, window, |prompt: &mut Prompt<T>, _, event, window, cx| match event {
            InputEvent::PressEnter { .. } => prompt.send(window, cx),
            InputEvent::Change => cx.notify(),
            _ => {}
        }),
        input: input.clone(),
        wording,
        submit: Rc::new(submit),
        done: Rc::new(done),
        sending: None,
        error: None,
    });
    let first = std::cell::Cell::new(true);
    window.open_dialog(cx, move |dialog, window, cx| {
        if first.replace(false) {
            input.focus_handle(cx).focus(window, cx);
        }
        ui::asking(dialog).title(title.clone()).w(px(420.)).child(prompt.clone())
    });
}

/// The backend takes titles of up to 200 characters.
fn limited(window: &mut Window, cx: &mut Context<InputState>) -> InputState {
    InputState::new(window, cx).validate(|text, _| text.chars().count() <= 200)
}

impl<T: Send + 'static> Prompt<T> {
    fn send(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.input.read(cx).value().trim().to_owned();
        if text.is_empty() || self.sending.is_some() {
            return;
        }
        let second =
            self.second.as_ref().map(|(_, input)| input.read(cx).value().trim().to_owned()).unwrap_or_default();
        let Some(request) = (self.submit)(text, second, window, cx) else {
            return;
        };
        self.error = None;
        self.sending = Some(net::load(window, cx, request, |prompt: &mut Self, result, window, cx| {
            prompt.sending = None;
            match result {
                Ok(value) => {
                    window.close_dialog(cx);
                    let done = prompt.done.clone();
                    window.defer(cx, move |window, cx| done(value, window, cx));
                }
                Err(error) => prompt.error = Some(error.to_string().into()),
            }
        }));
        cx.notify();
    }
}

fn field(label: &SharedString, input: &Entity<InputState>) -> gpui_kit::Div {
    div()
        .flex()
        .flex_col()
        .gap_1p5()
        .child(div().font_px(12.5).medium().child(label.clone()))
        .child(Input::new(input).aria_label(label.clone()))
}

impl<T: Send + 'static> Render for Prompt<T> {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let sending = self.sending.is_some();
        let empty = self.input.read(cx).value().trim().is_empty();
        div()
            .flex()
            .flex_col()
            .gap_3()
            .when(!self.wording.description.is_empty(), |form| {
                form.child(div().font_px(12.5).quiet(cx).child(self.wording.description.clone()))
            })
            .child(field(&self.wording.label, &self.input).children(self.error.clone().map(|why| ui::problem(why, cx))))
            .children(self.second.as_ref().map(|(label, input)| field(label, input)))
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap_2()
                    .child(
                        ui::ghost("cancel", self.wording.cancel.clone())
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(
                        ui::primary(
                            "submit",
                            if sending { &self.wording.sending } else { &self.wording.action }.clone(),
                        )
                        .disabled(empty || sending)
                        .on_click(cx.listener(|prompt, _, window, cx| prompt.send(window, cx))),
                    ),
            )
    }
}
