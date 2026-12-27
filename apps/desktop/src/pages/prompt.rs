//! A dialog asking for one line of text, then doing something with it that may fail.

use std::rc::Rc;

use gpui_kit::{
    AppContext as _, Context, Entity, Focusable as _, IntoElement, ParentElement as _, Render, SharedString,
    Styled as _, Subscription, Task, Window,
    component::{
        Disableable as _, WindowExt as _,
        input::{Input, InputEvent, InputState},
    },
    div, px,
};

use crate::{
    net,
    ui::{self, Look as _},
};

pub struct Wording {
    pub title: SharedString,
    pub description: SharedString,
    pub label: SharedString,
    pub placeholder: SharedString,
    pub action: SharedString,
    pub cancel: SharedString,
    pub failed: SharedString,
}

type Submit<T> =
    Rc<dyn Fn(String, &mut Window, &mut gpui_kit::App) -> Option<net::Request<marginalia_client::Result<T>>>>;
type Done<T> = Rc<dyn Fn(T, &mut Window, &mut gpui_kit::App)>;

struct Prompt<T: 'static> {
    wording: Wording,
    input: Entity<InputState>,
    submit: Submit<T>,
    done: Done<T>,
    sending: Option<Task<()>>,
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
    let title = wording.title.clone();
    let input = cx.new(|cx| {
        InputState::new(window, cx).placeholder(wording.placeholder.clone()).default_value(initial.to_owned())
    });
    let prompt = cx.new(|cx| Prompt {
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
    });
    let first = std::cell::Cell::new(true);
    window.open_dialog(cx, move |dialog, window, cx| {
        if first.replace(false) {
            input.focus_handle(cx).focus(window, cx);
        }
        dialog.title(title.clone()).w(px(420.)).child(prompt.clone())
    });
}

impl<T: Send + 'static> Prompt<T> {
    fn send(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.input.read(cx).value().trim().to_owned();
        if text.is_empty() || self.sending.is_some() {
            return;
        }
        let Some(request) = (self.submit)(text, window, cx) else {
            return;
        };
        self.sending = Some(net::load(window, cx, request, |prompt: &mut Self, result, window, cx| {
            prompt.sending = None;
            match result {
                Ok(value) => {
                    window.close_dialog(cx);
                    let done = prompt.done.clone();
                    window.defer(cx, move |window, cx| done(value, window, cx));
                }
                Err(error) => ui::notify_error(prompt.wording.failed.clone(), error, window, cx),
            }
        }));
        cx.notify();
    }
}

impl<T: Send + 'static> Render for Prompt<T> {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let empty = self.input.read(cx).value().trim().is_empty();
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(div().font_px(12.5).quiet(cx).child(self.wording.description.clone()))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1p5()
                    .child(div().font_px(12.5).medium().child(self.wording.label.clone()))
                    .child(Input::new(&self.input).aria_label(self.wording.label.clone())),
            )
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
                        ui::primary("submit", self.wording.action.clone())
                            .disabled(empty)
                            .loading(self.sending.is_some())
                            .on_click(cx.listener(|prompt, _, window, cx| prompt.send(window, cx))),
                    ),
            )
    }
}
