//! Small pieces every page uses, in the sizes of the web reader's components.

use gpui_kit::{
    AnyElement, App, ClickEvent, ElementId, FontWeight, IntoElement, ParentElement as _, SharedString, Stateful,
    Styled as _, TestSupportExt as _, Window,
    assets::IconName,
    component::{
        Icon, Sizable as _, WindowExt as _,
        button::{Button, ButtonVariants as _},
        dialog::Dialog,
        menu::{DropdownMenu as _, PopupMenuItem},
        notification::Notification,
        spinner::Spinner,
    },
    div,
    prelude::*,
    px,
};

use crate::theme::tokens;

/// Text sizes as in the web app's classes.
pub trait Look: gpui_kit::Styled + Sized {
    fn font_px(self, size: f32) -> Self {
        self.text_size(px(size))
    }

    fn quiet(self, cx: &App) -> Self {
        self.text_color(tokens(cx).muted_foreground)
    }

    fn strong(self) -> Self {
        self.font_weight(FontWeight::SEMIBOLD)
    }

    fn medium(self) -> Self {
        self.font_weight(FontWeight::MEDIUM)
    }

    /// A bordered surface.
    fn card(self, cx: &App) -> Self {
        let t = tokens(cx);
        self.rounded(px(10.)).border_1().border_color(t.border).bg(t.card)
    }
}

impl<T: gpui_kit::Styled> Look for T {}

pub fn icon(name: IconName) -> Icon {
    Icon::new(name).size(px(14.)).flex_shrink_0()
}

/// The main action of a page or dialog.
pub fn primary(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Button {
    Button::new(id).primary().label(label)
}

pub fn outline(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Button {
    Button::new(id).outline().label(label)
}

pub fn ghost(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Button {
    Button::new(id).ghost().label(label)
}

/// A square button showing only an icon; `label` is its tooltip and its name for screen readers.
pub fn tool(id: impl Into<ElementId>, name: IconName, label: impl Into<SharedString>) -> Button {
    let label = label.into();
    Button::new(id).ghost().small().icon(Icon::new(name)).tooltip(label.clone()).accessibility_label(label)
}

/// What a「更多動作」button offers.
#[derive(Clone)]
pub struct Action {
    label: &'static str,
    icon: IconName,
    danger: bool,
    disabled: bool,
    run: std::rc::Rc<Act>,
}

impl Action {
    pub fn new(label: &'static str, icon: IconName, run: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        Self { label, icon, danger: false, disabled: false, run: std::rc::Rc::new(run) }
    }

    pub fn danger(mut self) -> Self {
        self.danger = true;
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}

/// `label` says what the actions are for.
pub fn more(id: ElementId, label: SharedString, actions: Vec<Action>) -> impl IntoElement + use<> {
    tool(id, IconName::Ellipsis, label).dropdown_menu(move |menu, _, _| {
        actions.iter().fold(menu, |menu, action| {
            let run = action.run.clone();
            let item = PopupMenuItem::new(action.label)
                .icon(Icon::new(action.icon))
                .disabled(action.disabled)
                // The menu gives the focus back when it closes; a dialog has to open after that.
                .on_click(move |_, window, cx| {
                    let run = run.clone();
                    window.defer(cx, move |window, cx| run(window, cx));
                });
            menu.item(if action.danger { item.danger() } else { item })
        })
    })
}

pub fn loading(label: &str, cx: &App) -> AnyElement {
    div()
        .flex()
        .flex_1()
        .flex_col()
        .items_center()
        .justify_center()
        .gap_3()
        .py(px(64.))
        .child(Spinner::new().small())
        .child(div().font_px(12.5).quiet(cx).child(format!("{label}…")))
        .into_any_element()
}

/// For what could not be read.
pub fn retry(id: impl Into<ElementId>, run: impl Fn(&mut Window, &mut App) + 'static) -> Button {
    outline(id, "再試一次").icon(Icon::new(IconName::RotateCw)).on_click(move |_, window, cx| run(window, cx))
}

/// Why something did not work, next to what it is about.
pub fn problem(text: impl Into<SharedString>, cx: &App) -> gpui_kit::Div {
    div().font_px(13.).text_color(tokens(cx).danger).child(text.into())
}

/// Nothing here, or something went wrong: an icon, what it is, and what to do about it.
pub struct Empty {
    icon: IconName,
    title: SharedString,
    description: Option<SharedString>,
    action: Option<AnyElement>,
    failed: bool,
}

impl Empty {
    pub fn new(icon: IconName, title: impl Into<SharedString>) -> Self {
        Self { icon, title: title.into(), description: None, action: None, failed: false }
    }

    pub fn failed(title: impl Into<SharedString>, why: impl Into<SharedString>) -> Self {
        Self { failed: true, ..Self::new(IconName::CircleAlert, title) }.description(why)
    }

    pub fn description(mut self, text: impl Into<SharedString>) -> Self {
        self.description = Some(text.into());
        self
    }

    pub fn action(mut self, action: impl IntoElement) -> Self {
        self.action = Some(action.into_any_element());
        self
    }

    pub fn render(self, cx: &App) -> gpui_kit::Div {
        let t = tokens(cx);
        let color = if self.failed { t.danger } else { t.muted_foreground };
        div()
            .flex()
            .flex_col()
            .flex_1()
            .items_center()
            .justify_center()
            .gap_2()
            .px_6()
            .py(px(48.))
            .text_center()
            .child(Icon::new(self.icon).size(px(24.)).text_color(color))
            .child(div().font_px(14.).medium().child(self.title))
            .children(self.description.map(|text| div().max_w(px(400.)).font_px(12.5).quiet(cx).child(text)))
            .children(self.action.map(|action| div().mt_2().child(action)))
    }
}

/// A plain `Stateful<Div>`, except in tests, which find it by its id.
pub type Surface = gpui_kit::base::ObservedElement<Stateful<gpui_kit::Div>>;

/// A clickable surface that is also reachable and pressable with the keyboard.
pub fn pressable(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    cx: &App,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Surface {
    let ring = tokens(cx).ring;
    div()
        .id(id)
        .test_support()
        .role(gpui_kit::Role::Button)
        .aria_label(label.into())
        .tab_index(0)
        .cursor_pointer()
        .focus_visible(move |style| style.border_color(ring))
        .on_click(on_click)
}

/// A row that needs the user's attention, on a tinted ground.
pub fn notice(cx: &App) -> gpui_kit::Div {
    let t = tokens(cx);
    div()
        .flex()
        .items_center()
        .gap_3()
        .mb_4()
        .rounded(px(10.))
        .border_1()
        .border_color(t.warning.opacity(0.5))
        .bg(crate::theme::mix(t.warning, t.background, 0.1))
        .p_4()
        .font_px(13.5)
}

/// A small label on a tinted ground.
pub fn tag(text: impl Into<SharedString>, color: gpui_kit::Hsla, cx: &App) -> gpui_kit::Div {
    div()
        .flex()
        .flex_shrink_0()
        .items_center()
        .h(px(20.))
        .px(px(7.))
        .rounded(px(5.))
        .font_px(11.5)
        .medium()
        .text_color(color)
        .bg(crate::theme::mix(color, tokens(cx).background, 0.1))
        .child(text.into())
}

pub fn notify_error(title: impl Into<SharedString>, why: impl std::fmt::Display, window: &mut Window, cx: &mut App) {
    window.push_notification(Notification::error(why.to_string()).title(title), cx);
}

pub fn notify_done(text: impl Into<SharedString>, window: &mut Window, cx: &mut App) {
    window.push_notification(Notification::success(text), cx);
}

/// Asks before something that cannot be undone or cut short.
pub fn confirm(
    title: impl Into<SharedString>,
    description: impl Into<SharedString>,
    action: &'static str,
    window: &mut Window,
    cx: &mut App,
    then: impl Fn(&mut Window, &mut App) + 'static,
) {
    confirm_or(title, description, action, "取消", window, cx, then);
}

pub fn confirm_or(
    title: impl Into<SharedString>,
    description: impl Into<SharedString>,
    action: &'static str,
    cancel: &'static str,
    window: &mut Window,
    cx: &mut App,
    then: impl Fn(&mut Window, &mut App) + 'static,
) {
    let (title, description) = (title.into(), description.into());
    let then = std::rc::Rc::new(then);
    window.open_alert_dialog(cx, move |dialog, _, _| {
        let then = then.clone();
        dialog
            .confirm()
            .title(title.clone())
            .description(description.clone())
            .ok_text(action)
            .cancel_text(cancel)
            .on_ok(move |_, window, cx| {
                let then = then.clone();
                // After the dialog is gone, so that `then` may open another one.
                window.defer(cx, move |window, cx| then(window, cx));
                true
            })
    });
}

/// One of a few choices, side by side.
pub fn segmented<T: Copy + PartialEq + 'static>(
    id: &'static str,
    options: &[(T, &'static str, Option<IconName>)],
    value: T,
    cx: &App,
    on_change: impl Fn(T, &mut Window, &mut App) + 'static,
) -> gpui_kit::Div {
    let t = *tokens(cx);
    let on_change = std::rc::Rc::new(on_change);
    div().flex().flex_shrink_0().gap(px(2.)).rounded(px(6.)).bg(t.muted).p(px(2.)).children(
        options.iter().enumerate().map(|(index, (option, label, name))| {
            let (option, on_change) = (*option, on_change.clone());
            let chosen = option == value;
            pressable((id, index), *label, cx, move |_, window, cx| on_change(option, window, cx))
                .aria_selected(chosen)
                .flex()
                .items_center()
                .justify_center()
                .gap_1()
                .h(px(24.))
                .px(px(8.))
                .rounded(px(4.))
                .border_1()
                .border_color(gpui_kit::transparent_black())
                .font_px(12.)
                .quiet(cx)
                .hover(|style| style.text_color(t.foreground))
                .when(chosen, |button| button.bg(t.background).text_color(t.foreground).medium().border_color(t.border))
                .children(name.map(|name| Icon::new(name).size(px(12.))))
                .child(*label)
        }),
    )
}

/// Drawn under the pointer while something is dragged that needs no picture of its own.
pub struct Nothing;

impl gpui_kit::Render for Nothing {
    fn render(&mut self, _: &mut Window, _: &mut gpui_kit::Context<Self>) -> impl IntoElement {
        div()
    }
}

/// All there is to see when the app is opened a second time.
pub struct AlreadyRunning;

impl gpui_kit::Render for AlreadyRunning {
    fn render(&mut self, _: &mut Window, cx: &mut gpui_kit::Context<Self>) -> impl IntoElement {
        let t = tokens(cx);
        div()
            .size_full()
            .flex()
            .flex_col()
            .justify_between()
            .p_5()
            .bg(t.background)
            .text_color(t.foreground)
            .child(
                div()
                    .child(div().font_px(16.).strong().child("Marginalia 已經開著了"))
                    .child(div().mt_1p5().font_px(13.).child("同一份課程資料一次只能開一個視窗，請切換到原本的視窗。")),
            )
            .child(div().flex().justify_end().child(primary("close", "關閉").on_click(|_, _, cx| cx.quit())))
    }
}

/// The line between two panes. Drag it, or focus it and use the arrow keys; double-click for the usual width.
/// `drag` is the marker the page listens for with `on_drag_move`.
pub fn resize_handle<D: 'static>(
    label: &'static str,
    drag: D,
    cx: &App,
    step: impl Fn(Option<f32>, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    use gpui_kit::AppContext as _;
    let t = *tokens(cx);
    let step = std::rc::Rc::new(step);
    let reset = step.clone();
    div().relative().flex_shrink_0().w(px(1.)).h_full().bg(t.border).child(
        div()
            .id(label)
            .test_support()
            .role(gpui_kit::Role::Splitter)
            .aria_label(label)
            .tab_index(0)
            .occlude()
            .absolute()
            .top_0()
            .bottom_0()
            .left(px(-4.))
            .w(px(9.))
            .cursor_col_resize()
            .hover(|style| style.bg(t.brand_soft))
            .focus_visible(|style| style.bg(t.brand_soft))
            .on_drag(drag, |_, _, _, cx| cx.new(|_| Nothing))
            .on_key_down(move |event, window, cx| {
                let by = if event.keystroke.modifiers.shift { 48. } else { 12. };
                let by = match event.keystroke.key.as_str() {
                    "left" => Some(by),
                    "right" => Some(-by),
                    "home" => None,
                    _ => return,
                };
                cx.stop_propagation();
                step(by, window, cx);
            })
            .on_click(move |event, window, cx| {
                if event.click_count() == 2 {
                    reset(None, window, cx);
                }
            }),
    )
}

/// For every dialog that asks something. By default Enter closes a dialog, also when an input or a request of the form
/// in it has just taken that Enter: the answer would be dropped with the form.
pub fn asking(dialog: Dialog) -> Dialog {
    dialog.on_ok(|_, _, _| false)
}

type Act<T = ()> = dyn Fn(&mut Window, &mut App) -> T;

/// What a page does about its unsaved text.
pub struct Unsaved {
    /// Resolves to whether everything is saved.
    pub save: Box<Act<gpui_kit::Task<bool>>>,
    /// Gives it up.
    pub drop: Box<Act>,
    /// Whether there is some (left).
    pub left: Box<dyn Fn(&App) -> bool>,
}

/// Text would be lost by going on: keep editing, drop it, or save it first. After saving it only goes on when nothing
/// newer has been typed meanwhile; otherwise the editor stays, with that text.
pub fn ask_unsaved(
    description: &'static str,
    text: Unsaved,
    then: impl Fn(&mut Window, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    let (text, then): (_, std::rc::Rc<Act>) = (std::rc::Rc::new(text), std::rc::Rc::new(then));
    window.open_dialog(cx, move |dialog, _, _| {
        let (save, then, drop, dropped) = (text.clone(), then.clone(), text.clone(), then.clone());
        asking(dialog).title("還沒儲存").w(px(440.)).child(div().font_px(13.).child(description)).footer(
            div().flex().w_full().justify_end().gap_2().children([
                ghost("keep-editing", "繼續編輯").on_click(|_, window, cx| window.close_dialog(cx)).into_any_element(),
                outline("drop", "不儲存")
                    .on_click(move |_, window, cx| {
                        window.close_dialog(cx);
                        let (text, then) = (drop.clone(), dropped.clone());
                        window.defer(cx, move |window, cx| {
                            (text.drop)(window, cx);
                            then(window, cx);
                        });
                    })
                    .into_any_element(),
                primary("save-and-go", "儲存並離開")
                    .on_click(move |_, window, cx| {
                        window.close_dialog(cx);
                        let (saved, text, then) = ((save.save)(window, cx), save.clone(), then.clone());
                        window
                            .spawn(cx, async move |cx| {
                                let saved = saved.await;
                                let _ = cx.update(|window, cx| {
                                    if saved && !(text.left)(cx) {
                                        then(window, cx);
                                    }
                                });
                            })
                            .detach();
                    })
                    .into_any_element(),
            ]),
        )
    });
}

/// A command to run elsewhere, with a button that copies it.
pub fn copyable(id: impl Into<ElementId>, text: &'static str, cx: &App) -> gpui_kit::Div {
    use gpui_kit::component::ActiveTheme as _;
    let t = tokens(cx);
    div()
        .flex()
        .items_center()
        .gap_2()
        .rounded(px(5.))
        .bg(t.muted)
        .pl_2()
        .pr_1()
        .py_1()
        .child(div().flex_1().min_w_0().font_family(cx.theme().mono_font_family.clone()).font_px(12.).child(text))
        .child(tool(id, IconName::Copy, "複製").xsmall().on_click(move |_, window, cx| {
            cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(text.into()));
            notify_done("已複製", window, cx);
        }))
}
