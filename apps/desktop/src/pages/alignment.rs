//! Which slide was on screen when. Wrong matches make times in the notes jump to the wrong moment, so they can be
//! fixed here (apps/web/src/components/course/AlignmentView.tsx).

use gpui_kit::{
    AnyElement, AppContext as _, Context, Entity, Focusable as _, IntoElement, ParentElement as _, Render,
    SharedString, Styled as _, Subscription, Task, TestSupportExt as _, Window,
    assets::IconName,
    component::{
        Sizable as _, WindowExt as _,
        input::{Input, InputEvent, InputState},
        menu::{DropdownMenu as _, PopupMenuItem},
        tooltip::Tooltip,
    },
    div,
    prelude::*,
    px,
};
use marginalia_client::{Alignment, Deck, Segment, Video};
use marginalia_core::time::format_time;

use crate::{
    net,
    session::client,
    theme::tokens,
    ui::{self, Look as _},
};

pub struct AlignmentView {
    course: String,
    alignment: Alignment,
    decks: Vec<Deck>,
    videos: Vec<Video>,
    open: bool,
    /// The video whose parts are listed.
    listed: Option<String>,
}

fn span(segment: &Segment) -> String {
    format!("{}–{}", format_time(segment.start), format_time(segment.end))
}

fn describe(segment: &Segment, decks: &[Deck]) -> String {
    let Some(id) = &segment.deck else {
        return "沒有投影片".into();
    };
    let title = decks.iter().find(|deck| deck.id == *id).map_or("已刪除的投影片", |deck| deck.title.as_str());
    segment.slide.map_or_else(|| title.to_owned(), |slide| format!("{title} 第 {slide} 頁"))
}

impl AlignmentView {
    pub fn new(course: String) -> Self {
        Self {
            course,
            alignment: Alignment::default(),
            decks: Vec::new(),
            videos: Vec::new(),
            open: false,
            listed: None,
        }
    }

    pub fn show(&mut self, alignment: Alignment, decks: Vec<Deck>, videos: Vec<Video>, cx: &mut Context<Self>) {
        (self.alignment, self.decks, self.videos) = (alignment, decks, videos);
        cx.notify();
    }

    fn matched(&self) -> Vec<Video> {
        let matched = |video: &&Video| self.alignment.segments.iter().any(|segment| segment.video == video.id);
        self.videos.iter().filter(matched).cloned().collect()
    }

    fn correct(&self, segment: &Segment, window: &mut Window, cx: &mut Context<Self>) {
        let view = cx.entity();
        let slide = segment.slide.unwrap_or(1).to_string();
        let slide = cx.new(|cx| InputState::new(window, cx).default_value(slide));
        let deck = segment.deck.clone().filter(|id| self.decks.iter().any(|deck| deck.id == *id));
        let form = cx.new(|cx| Correct {
            _events: cx.subscribe_in(&slide, window, |form: &mut Correct, _, event, window, cx| match event {
                InputEvent::PressEnter { .. } => form.save(window, cx),
                InputEvent::Change => {
                    form.error = None;
                    cx.notify();
                }
                _ => {}
            }),
            view,
            segment: segment.clone(),
            deck,
            slide: slide.clone(),
            error: None,
            sending: None,
        });
        let first = std::cell::Cell::new(true);
        window.open_dialog(cx, move |dialog, window, cx| {
            if first.replace(false) {
                slide.focus_handle(cx).focus(window, cx);
            }
            ui::asking(dialog).title("這段時間畫面上是哪一頁？").w(px(420.)).child(form.clone())
        });
    }

    fn part(&self, segment: &Segment, cx: &mut Context<Self>) -> AnyElement {
        let t = *tokens(cx);
        let position = self.decks.iter().position(|deck| Some(&deck.id) == segment.deck.as_ref());
        let label = SharedString::from(format!("{} {}", span(segment), describe(segment, &self.decks)));
        let length = (segment.end - segment.start).max(1.);
        let target = segment.clone();
        let mut element = div()
            .id(SharedString::from(format!("segment-{}-{}", segment.video, segment.start)))
            .test_support()
            .cursor_pointer()
            .on_click(cx.listener(move |view, _, window, cx| view.correct(&target, window, cx)))
            .hover(|style| style.opacity(0.85))
            .when(segment.deck.is_some(), |part| part.bg(t.decks[position.unwrap_or(0) % t.decks.len()]));
        element.style().flex_grow = Some(length as f32);
        element.style().flex_basis = Some(px(0.).into());
        element
            .min_w(px(4.))
            .h_full()
            .flex()
            .items_center()
            .justify_center()
            .font_px(11.)
            .text_color(gpui_kit::white())
            .tooltip(move |window, cx| Tooltip::new(label.clone()).build(window, cx))
            .when(length > 120., |element| element.children(segment.slide.map(|slide| slide.to_string())))
            .into_any_element()
    }

    /// The same as the bar, for the keyboard and for reading.
    fn list(&self, parts: &[Segment], cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let t = *tokens(cx);
        let rows: Vec<_> = parts
            .iter()
            .enumerate()
            .map(|(n, segment)| {
                let target = segment.clone();
                let corrected = if segment.manual { "（已修正）" } else { "" };
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .px_3()
                    .py_1p5()
                    .font_px(13.)
                    .when(n > 0, |row| row.border_t_1().border_color(t.hairline))
                    .child(div().flex_shrink_0().quiet(cx).child(span(segment)))
                    .child(div().flex_1().min_w_0().child(format!("{}{corrected}", describe(segment, &self.decks))))
                    .child(
                        ui::ghost(("correct", n), "修正")
                            .xsmall()
                            .accessibility_label(format!("修正 {} 的投影片", span(segment)))
                            .on_click(cx.listener(move |view, _, window, cx| view.correct(&target, window, cx))),
                    )
            })
            .collect();
        div()
            .id("parts")
            .mt_2()
            .max_h(px(320.))
            .overflow_y_scroll()
            .rounded(px(8.))
            .border_1()
            .border_color(t.border)
            .children(rows)
    }

    fn video(&self, n: usize, video: &Video, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let t = *tokens(cx);
        let parts: Vec<Segment> =
            self.alignment.corrected().into_iter().filter(|segment| segment.video == video.id).cloned().collect();
        let listed = self.listed.as_ref() == Some(&video.id);
        let id = video.id.clone();
        div()
            .child(
                div()
                    .mb_1p5()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(div().flex_1().min_w_0().font_px(12.5).medium().child(video.title.clone()))
                    .child(
                        ui::ghost(("list-parts", n), if listed { "收起清單" } else { "列出每一段" })
                            .xsmall()
                            .aria_expanded(listed)
                            .on_click(cx.listener(move |view, _, _, cx| {
                                view.listed = (!listed).then(|| id.clone());
                                cx.notify();
                            })),
                    ),
            )
            .child(
                div()
                    .flex()
                    .gap(px(1.))
                    .h(px(32.))
                    .rounded(px(6.))
                    .overflow_hidden()
                    .bg(t.muted)
                    .children(parts.iter().map(|segment| self.part(segment, cx)).collect::<Vec<_>>()),
            )
            .when(listed, |video| video.child(self.list(&parts, cx)))
    }
}

impl Render for AlignmentView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = *tokens(cx);
        let videos = self.matched();
        if videos.is_empty() {
            return div();
        }
        let open = self.open;
        div()
            .card(cx)
            .child(
                ui::pressable(
                    "alignment",
                    "錄影和投影片的對應",
                    cx,
                    cx.listener(|view, _, _, cx| {
                        view.open = !view.open;
                        cx.notify();
                    }),
                )
                .aria_expanded(open)
                .border_1()
                .border_color(gpui_kit::transparent_black())
                .rounded(px(10.))
                .flex()
                .items_center()
                .gap_2()
                .px_4()
                .py_3()
                .child(
                    ui::icon(if open { IconName::ChevronDown } else { IconName::ChevronRight })
                        .text_color(t.muted_foreground),
                )
                .child(div().font_px(13.5).medium().child("錄影和投影片的對應"))
                .child(div().font_px(12.).quiet(cx).child("時間點跳錯地方時，在這裡修正")),
            )
            .when(open, |card| {
                let videos: Vec<_> = videos.iter().enumerate().map(|(n, video)| self.video(n, video, cx)).collect();
                card.child(div().flex().flex_col().gap_5().border_t_1().border_color(t.hairline).p_4().children(videos))
            })
    }
}

struct Correct {
    view: Entity<AlignmentView>,
    segment: Segment,
    deck: Option<String>,
    slide: Entity<InputState>,
    error: Option<SharedString>,
    sending: Option<Task<()>>,
    _events: Subscription,
}

impl Correct {
    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(client) = client(cx).filter(|_| self.sending.is_none()) else {
            return;
        };
        let pages = self.pages(cx);
        let slide = self.slide.read(cx).value().trim().parse::<u32>().ok().filter(|slide| (1..=pages).contains(slide));
        if self.deck.is_some() && slide.is_none() {
            self.error = Some(format!("請輸入 1 到 {pages} 的頁碼").into());
            return cx.notify();
        }
        let slide = slide.filter(|_| self.deck.is_some());
        let segment = Segment { deck: self.deck.clone(), slide, ..self.segment.clone() };
        let course = self.view.read(cx).course.clone();
        let work = async move { client.update_segment(&course, &segment).await };
        self.sending = Some(net::load(window, cx, work, |form: &mut Self, result, window, cx| {
            form.sending = None;
            match result {
                Ok(alignment) => {
                    form.view.update(cx, |view, cx| {
                        view.alignment = alignment;
                        cx.notify();
                    });
                    window.close_dialog(cx);
                    ui::notify_done("已更新對應的投影片", window, cx);
                }
                Err(error) => form.error = Some(error.to_string().into()),
            }
        }));
        cx.notify();
    }

    fn pages(&self, cx: &gpui_kit::App) -> u32 {
        let decks = &self.view.read(cx).decks;
        decks.iter().find(|deck| Some(&deck.id) == self.deck.as_ref()).and_then(|deck| deck.slide_count).unwrap_or(0)
    }
}

impl Render for Correct {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = *tokens(cx);
        let view = self.view.read(cx);
        let video = view.videos.iter().find(|video| video.id == self.segment.video);
        let what = format!("{} {}", video.map_or("", |video| video.title.as_str()), span(&self.segment));
        let mut choices = vec![(None, SharedString::from("沒有投影片"))];
        choices.extend(view.decks.iter().map(|deck| (Some(deck.id.clone()), deck.title.clone().into())));
        let chosen =
            choices.iter().find(|(id, _)| *id == self.deck).map(|(_, title)| title.clone()).unwrap_or_default();
        let (form, deck) = (cx.entity(), self.deck.clone());
        let label = |text: String| div().mb_1p5().font_px(12.5).medium().child(text);
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(div().font_px(12.5).quiet(cx).child(what))
            .child(div().child(label("投影片".into())).child(
                ui::outline("deck", chosen).dropdown_caret(true).accessibility_label("投影片").dropdown_menu(
                    move |menu, _, _| {
                        choices.iter().fold(menu.scrollable(true).max_h(px(320.)), |menu, (id, title)| {
                            let (form, id) = (form.clone(), id.clone());
                            menu.item(PopupMenuItem::new(title.clone()).checked(id == deck).on_click(
                                move |_, _, cx| {
                                    form.update(cx, |form, cx| {
                                        form.deck = id.clone();
                                        form.error = None;
                                        cx.notify();
                                    });
                                },
                            ))
                        })
                    },
                ),
            ))
            .when(self.deck.is_some(), |form| {
                form.child(
                    div()
                        .child(label(format!("頁碼（共 {} 頁）", self.pages(cx))))
                        .child(div().w(px(128.)).child(Input::new(&self.slide).aria_label("頁碼"))),
                )
            })
            .children(self.error.clone().map(|error| div().font_px(13.).text_color(t.danger).child(error)))
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap_2()
                    .child(ui::ghost("cancel", "取消").on_click(|_, window, cx| window.close_dialog(cx)))
                    .child(
                        ui::primary("submit", "儲存")
                            .loading(self.sending.is_some())
                            .on_click(cx.listener(|form, _, window, cx| form.save(window, cx))),
                    ),
            )
    }
}
