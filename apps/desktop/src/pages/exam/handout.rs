//! The cram handout: a table of contents beside every section in reading order, each editable like a note
//! (apps/web/src/components/exam/Handout.tsx).

use std::time::Duration;

use gpui_kit::{
    App, AppContext as _, Context, Entity, IntoElement, ListAlignment, ListOffset, ListState, ParentElement as _,
    Render, Styled as _, Subscription, Task, Window,
    assets::IconName,
    component::{Disableable as _, Icon, Sizable as _},
    div, list,
    prelude::*,
    px,
};
use marginalia_client::{CourseDetail, ExamDetail, Section};
use marginalia_core::images::{ImageSource, has_placeholder};

use crate::{
    editor::{self, NoteEditor, SlidePick},
    markdown::{Kind, Markdown},
    net,
    session::{client, session, strings},
    theme::tokens,
    ui::{self, Empty, Look as _},
};

/// Narrower pages leave the contents out: the sections need the room.
const CONTENTS: f32 = 960.;

struct Shown {
    section: Section,
    view: Entity<Markdown>,
}

struct Draft {
    section: u32,
    saved: String,
    editor: Entity<NoteEditor>,
    saving: bool,
    _subscription: Subscription,
}

pub struct Handout {
    course_id: String,
    exam_id: String,
    /// Decks whose slides can be inserted.
    decks: Vec<String>,
    slides: Vec<SlidePick>,
    sections: Option<Result<Vec<Shown>, String>>,
    draft: Option<Draft>,
    list: ListState,
    loading: Option<Task<()>>,
    loading_slides: Option<Task<()>>,
    _subscription: Subscription,
}

impl Handout {
    pub fn new(
        course_id: String,
        course: CourseDetail,
        detail: ExamDetail,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let scope = detail.exam.scope.decks;
        let mut handout = Self {
            course_id,
            exam_id: detail.exam.id,
            decks: if scope.is_empty() { course.decks.iter().map(|deck| deck.id.clone()).collect() } else { scope },
            slides: Vec::new(),
            sections: None,
            draft: None,
            list: ListState::new(0, ListAlignment::Top, px(600.)),
            loading: None,
            loading_slides: None,
            _subscription: cx.observe(&session(cx), |_, _, cx| cx.notify()),
        };
        handout.load(window, cx);
        handout
    }

    /// Reads the sections again, unless one is being edited: what is on screen then is what the text belongs to.
    pub fn refresh(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.draft.is_none() {
            self.load(window, cx);
        }
    }

    fn images(&self) -> ImageSource {
        ImageSource::Handout { course: self.course_id.clone(), exam: self.exam_id.clone() }
    }

    fn load(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(client) = client(cx) else { return };
        let (course, exam) = (self.course_id.clone(), self.exam_id.clone());
        let request = async move { client.handout(&course, &exam).await };
        self.loading = Some(net::load(window, cx, request, |handout: &mut Self, sections, _, cx| {
            // Editing may have started while this was under way.
            if handout.draft.is_some() {
                return;
            }
            let images = handout.images();
            handout.sections = Some(match sections {
                Ok(sections) => Ok(sections.into_iter().map(|section| show(section, &images, cx)).collect()),
                Err(error) => Err(error.to_string()),
            });
            handout.list.reset(handout.rows());
        }));
    }

    /// Every section, and the place to add one.
    fn rows(&self) -> usize {
        self.sections().len() + 1
    }

    fn sections(&self) -> &[Shown] {
        match &self.sections {
            Some(Ok(sections)) => sections,
            _ => &[],
        }
    }

    pub fn unsaved(&self, cx: &App) -> bool {
        self.draft.as_ref().is_some_and(|draft| {
            let editor = draft.editor.read(cx);
            draft.saving || editor.uploading() || editor.text(cx) != draft.saved
        })
    }

    fn open(&mut self, section: u32, text: String, window: &mut Window, cx: &mut Context<Self>) {
        if self.unsaved(cx) {
            let s = strings(cx);
            let handout = cx.entity();
            return ui::confirm_or(s.edit, s.unsaved_leave, s.edit, s.cancel, window, cx, move |window, cx| {
                handout.update(cx, |handout, cx| handout.open_now(section, text.clone(), window, cx));
            });
        }
        self.open_now(section, text, window, cx);
    }

    fn open_now(&mut self, section: u32, text: String, window: &mut Window, cx: &mut Context<Self>) {
        let (images, slides, labels) = (self.images(), self.slides.clone(), self.labels(cx));
        let editor = cx.new(|cx| {
            let mut editor = NoteEditor::new(&text, Markdown::new(Kind::Note, text.clone()), images, window, cx);
            editor.set_slides(slides, labels, window, cx);
            editor
        });
        let subscription = cx.subscribe_in(&editor, window, |handout, _, event, window, cx| match event {
            editor::Event::Changed => cx.notify(),
            editor::Event::Save => handout.save(false, window, cx).detach(),
        });
        self.draft = Some(Draft { section, saved: text, editor, saving: false, _subscription: subscription });
        self.list.remeasure();
        self.load_slides(window, cx);
        cx.notify();
    }

    fn labels(&self, cx: &App) -> (&'static str, &'static str) {
        let s = strings(cx);
        (s.insert_slide, s.filter_slides)
    }

    /// The slides for the editor's toolbar, the first time someone edits.
    fn load_slides(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.slides.is_empty() || self.loading_slides.is_some() {
            return;
        }
        let Some(client) = client(cx) else { return };
        let (course, decks) = (self.course_id.clone(), self.decks.clone());
        let request = async move {
            let mut slides = Vec::new();
            for deck in decks {
                // One that is not converted yet has nothing to insert.
                let Ok(detail) = client.deck(&course, &deck).await else {
                    continue;
                };
                slides.extend(detail.slides.into_iter().map(|slide| SlidePick {
                    deck: deck.clone(),
                    deck_title: detail.deck.title.clone(),
                    index: slide.index,
                    title: slide.title,
                    thumb: slide.thumb,
                }));
            }
            slides
        };
        self.loading_slides = Some(net::load(window, cx, request, |handout: &mut Self, slides, window, cx| {
            handout.loading_slides = None;
            handout.slides = slides;
            if let Some(draft) = &handout.draft {
                let labels = handout.labels(cx);
                draft.editor.update(cx, |editor, cx| editor.set_slides(handout.slides.clone(), labels, window, cx));
            }
        }));
    }

    fn cancel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.unsaved(cx) {
            return self.close(cx);
        }
        let s = strings(cx);
        let handout = cx.entity();
        ui::confirm_or(s.cancel, s.unsaved_leave, s.done, s.edit, window, cx, move |_, cx| {
            handout.update(cx, |handout, cx| handout.close(cx));
        });
    }

    fn close(&mut self, cx: &mut Context<Self>) {
        self.draft = None;
        self.list.remeasure();
        cx.notify();
    }

    /// Resolves to whether the text on screen is on disk.
    pub fn save(&mut self, close: bool, window: &mut Window, cx: &mut Context<Self>) -> Task<bool> {
        let failed = strings(cx).save_failed;
        let Some(client) = client(cx) else {
            ui::notify_error(failed, "本機後端沒有在執行", window, cx);
            return Task::ready(false);
        };
        let Some(draft) = self.draft.as_mut().filter(|draft| !draft.saving) else {
            return Task::ready(self.draft.is_none());
        };
        draft.saving = true;
        cx.notify();
        let (editor, section) = (draft.editor.clone(), draft.section);
        let (course, exam) = (self.course_id.clone(), self.exam_id.clone());
        let handout = cx.entity();
        // Holds the view, so that a save goes through even while the page is left.
        cx.spawn_in(window, async move |_, cx| {
            // A pasted image is a placeholder until its upload finishes; saving it would lose the image.
            while editor.read_with(cx, |editor, _| editor.uploading()) {
                cx.background_executor().timer(Duration::from_millis(80)).await;
            }
            let text = editor.read_with(cx, |editor, cx| editor.text(cx));
            let result = if has_placeholder(&text) {
                Err("刪掉「上傳中」那一行，或重新貼上圖片後再儲存。".to_owned())
            } else {
                let markdown = text.clone();
                let request = net::send(async move { client.save_section(&course, &exam, section, &markdown).await });
                request.await.map_err(|error| error.to_string())
            };
            handout
                .update_in(cx, |handout, window, cx| {
                    let Some(draft) = &mut handout.draft else {
                        return false;
                    };
                    draft.saving = false;
                    cx.notify();
                    match result {
                        Ok(title) => {
                            draft.saved = text.clone();
                            handout.saved(section, title, text, cx);
                            if close && !handout.unsaved(cx) {
                                handout.close(cx);
                            }
                            true
                        }
                        Err(error) => {
                            ui::notify_error(failed, error, window, cx);
                            false
                        }
                    }
                })
                .unwrap_or(false)
        })
    }

    fn saved(&mut self, number: u32, title: String, markdown: String, cx: &mut Context<Self>) {
        let images = self.images();
        let Some(Ok(sections)) = &mut self.sections else {
            return;
        };
        if let Some(shown) = sections.iter_mut().find(|shown| shown.section.section == number) {
            shown.section.markdown = markdown.clone();
            shown.view.update(cx, |view, cx| view.set_text(markdown, cx));
        } else {
            let at = sections.partition_point(|shown| shown.section.section < number);
            sections.insert(at, show(Section { section: number, title, markdown }, &images, cx));
            self.list.splice(at..at, 1);
        }
        self.list.remeasure();
    }

    fn add(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let next = self.sections().last().map_or(1, |shown| shown.section.section + 1);
        let text = format!("## {}\n\n", strings(cx).add_section);
        self.open(next, text, window, cx);
        self.list.scroll_to_reveal_item(self.sections().len());
    }

    fn row(&mut self, index: usize, cx: &mut Context<Self>) -> gpui_kit::AnyElement {
        let (t, s) = (*tokens(cx), strings(cx));
        let column = div().w_full().max_w(px(860.)).px_6();
        let Some(shown) = self.sections().get(index) else {
            let adding = self
                .draft
                .as_ref()
                .is_some_and(|draft| self.sections().iter().all(|shown| shown.section.section != draft.section));
            let empty = self.sections().is_empty();
            return column
                .pt_5()
                .pb(px(64.))
                .when(empty && !adding, |row| {
                    let empty = Empty::new(IconName::BookOpen, s.no_handout).description(s.no_handout_hint);
                    row.child(
                        div()
                            .mb_4()
                            .rounded(px(10.))
                            .border_1()
                            .border_dashed()
                            .border_color(t.border)
                            .child(empty.render(cx)),
                    )
                })
                .child(if adding {
                    self.editor(cx).into_any_element()
                } else {
                    let add = ui::outline("add-section", s.add_section)
                        .small()
                        .icon(IconName::Plus)
                        .on_click(cx.listener(|handout, _, window, cx| handout.add(window, cx)));
                    div().flex().child(add).into_any_element()
                })
                .into_any_element();
        };
        let number = shown.section.section;
        let editing = self.draft.as_ref().is_some_and(|draft| draft.section == number);
        let (view, title, markdown) = (shown.view.clone(), shown.section.title.clone(), shown.section.markdown.clone());
        column
            .child(
                div()
                    .border_b_1()
                    .border_color(t.hairline)
                    .pt_5()
                    .pb_8()
                    .child(
                        div()
                            .flex()
                            .items_start()
                            .gap_3()
                            .mb_3()
                            .child(
                                div()
                                    .flex()
                                    .flex_1()
                                    .min_w_0()
                                    .gap_2()
                                    .font_px(21.)
                                    .strong()
                                    .child(
                                        div()
                                            .flex_shrink_0()
                                            .text_color(t.muted_foreground)
                                            .child(format!("{number}.")),
                                    )
                                    .child(div().flex_1().min_w_0().child(title)),
                            )
                            .when(!editing, |row| {
                                row.child(
                                    ui::ghost(("edit", number as usize), s.edit)
                                        .small()
                                        .icon(Icon::new(IconName::PenLine))
                                        .on_click(cx.listener(move |handout, _, window, cx| {
                                            handout.open(number, markdown.clone(), window, cx);
                                        })),
                                )
                            }),
                    )
                    .child(if editing { self.editor(cx).into_any_element() } else { view.into_any_element() }),
            )
            .into_any_element()
    }

    fn editor(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let (t, s) = (*tokens(cx), strings(cx));
        let Some(draft) = &self.draft else {
            return div();
        };
        div().card(cx).overflow_hidden().child(div().flex().flex_col().h(px(560.)).child(draft.editor.clone())).child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .border_t_1()
                .border_color(t.hairline)
                .px_3()
                .py_2()
                .child(div().flex_1().font_px(12.).quiet(cx).when(draft.saving, |note| note.child(s.saving)))
                .child(
                    ui::ghost("cancel-section", s.cancel)
                        .small()
                        .on_click(cx.listener(|handout, _, window, cx| handout.cancel(window, cx))),
                )
                .child(
                    ui::primary("done-section", s.done)
                        .small()
                        .icon(Icon::new(IconName::Check))
                        .disabled(draft.saving)
                        .on_click(cx.listener(|handout, _, window, cx| handout.save(true, window, cx).detach())),
                ),
        )
    }

    fn contents(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let (t, s) = (*tokens(cx), strings(cx));
        let reading = self.list.logical_scroll_top().item_ix;
        let rows = self.sections().iter().enumerate().map(|(index, shown)| {
            let chosen = index == reading;
            ui::pressable(
                ("contents", index),
                shown.section.title.clone(),
                cx,
                cx.listener(move |handout, _, _, cx| {
                    handout.list.scroll_to(ListOffset { item_ix: index, offset_in_item: px(0.) });
                    cx.notify();
                }),
            )
            .aria_selected(chosen)
            .flex()
            .gap_1p5()
            .rounded(px(5.))
            .border_1()
            .border_color(gpui_kit::transparent_black())
            .px_2()
            .py_1()
            .font_px(13.)
            .hover(|style| style.bg(t.muted))
            .map(|row| if chosen { row.bg(t.muted).medium() } else { row.quiet(cx) })
            .child(div().flex_shrink_0().child(format!("{}.", shown.section.section)))
            .child(div().flex_1().min_w_0().child(shown.section.title.clone()))
        });
        div()
            .id("contents")
            .flex_shrink_0()
            .w(px(232.))
            .h_full()
            .overflow_y_scroll()
            .pl_4()
            .pt_6()
            .pb_6()
            .child(div().px_2().mb_2().font_px(12.).medium().quiet(cx).child(s.contents))
            .child(div().flex().flex_col().gap_0p5().children(rows))
    }
}

fn show(section: Section, images: &ImageSource, cx: &mut Context<Handout>) -> Shown {
    let view = cx.new(|_| Markdown::new(Kind::Note, section.markdown.clone()).images(images.clone()));
    Shown { section, view }
}

impl Render for Handout {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let s = strings(cx);
        let page = div().flex().size_full().min_h_0();
        match &self.sections {
            None => return page.child(ui::loading(s.loading, cx)),
            Some(Err(error)) => {
                return page.child(Empty::failed("讀不到這份講義", error.clone()).render(cx));
            }
            Some(Ok(_)) => {}
        }
        let contents = window.viewport_size().width >= px(CONTENTS) && !self.sections().is_empty();
        let rows = cx.processor(|handout: &mut Self, index: usize, _: &mut Window, cx: &mut Context<Self>| {
            handout.row(index, cx)
        });
        page.when(contents, |page| page.child(self.contents(cx)))
            .child(list(self.list.clone(), rows).flex_1().min_w_0().h_full().pt_2())
    }
}
