//! The cram handout: a table of contents beside every section in reading order, each editable like a note
//! (apps/web/src/components/exam/Handout.tsx).

use gpui_kit::{
    App, AppContext as _, Context, Entity, EventEmitter, IntoElement, ListAlignment, ListOffset, ListState,
    ParentElement as _, Render, Styled as _, Subscription, Task, Window,
    assets::IconName,
    component::{Disableable as _, Icon, Sizable as _},
    div, list,
    prelude::*,
    px,
};
use marginalia_client::{Client, CourseDetail, ExamDetail, Outcome, SavedText, Section, SectionInfo};
use marginalia_core::{images::ImageSource, strings::Strings};

use super::GoSetup;
use crate::{
    drafting::{self, Editing},
    drafts::Text,
    editor::{NoteEditor, SlidePick},
    markdown::{Kind, Markdown},
    net,
    session::{Owner, client, configure, session, settings, strings},
    shell::Route,
    theme::tokens,
    ui::{self, Empty, Look as _},
};

/// Narrower pages leave the contents out: the sections need the room.
const CONTENTS: f32 = 960.;

struct Shown {
    section: Section,
    view: Entity<Markdown>,
}

pub struct Handout {
    course_id: String,
    exam_id: String,
    /// Decks whose slides can be inserted.
    decks: Vec<String>,
    slides: Vec<SlidePick>,
    sections: Option<Result<Vec<Shown>, String>>,
    editing: Editing<Self>,
    /// 「完成」 was pressed: close the editor once everything is saved.
    closing: bool,
    /// The section being read.
    place: Option<u32>,
    /// The exam, for its drafts.
    owner: Option<Owner>,
    list: ListState,
    loading: Option<Task<()>>,
    loading_slides: Option<Task<()>>,
    _subscription: Subscription,
}

impl Handout {
    pub fn new(
        course_id: String,
        owner: Option<Owner>,
        course: CourseDetail,
        detail: ExamDetail,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let scope = detail.exam.scope.decks;
        let mut handout = Self {
            course_id,
            owner,
            exam_id: detail.exam.id,
            decks: if scope.is_empty() { course.decks.iter().map(|deck| deck.id.clone()).collect() } else { scope },
            slides: Vec::new(),
            sections: None,
            editing: Editing::new(cx),
            closing: false,
            place: None,
            list: ListState::new(0, ListAlignment::Top, px(600.)),
            loading: None,
            loading_slides: None,
            _subscription: cx.observe(&session(cx), |_, _, cx| cx.notify()),
        };
        // Comes back to the section that was being read.
        let place = handout.owner.as_ref().map(|exam| exam.key("handout/", ""));
        handout.place = place.as_ref().and_then(|key| settings(cx).places.get(key).copied());
        let view = cx.entity().downgrade();
        handout.list.set_scroll_handler(move |event, _, cx| {
            let (row, key) = (event.visible_range.start, place.clone());
            let _ = view.update(cx, |handout, cx| {
                let Some(section) = handout.sections().get(row).map(|shown| shown.section.section) else { return };
                if let Some(key) = key.filter(|_| handout.place.replace(section) != Some(section)) {
                    configure(cx, |settings| {
                        settings.places.insert(key, section);
                    });
                }
                cx.notify();
            });
        });
        handout.load(window, cx);
        handout
    }

    /// Reads the sections again, unless one is being edited: what is on screen then is what the text belongs to.
    pub fn refresh(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.editing.editor().is_none() {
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
        self.loading = Some(net::load(window, cx, request, |handout: &mut Self, sections, window, cx| {
            // Editing may have started while this was under way.
            if handout.editing.editor().is_some() {
                return;
            }
            if sections.is_err() && !handout.sections().is_empty() {
                // What is on screen stays usable when only a refresh failed.
                return;
            }
            handout.show_sections(sections.map_err(|error| error.to_string()), cx);
            let at = handout.sections().iter().position(|shown| Some(shown.section.section) == handout.place);
            handout.list.scroll_to(ListOffset { item_ix: at.unwrap_or(0), offset_in_item: px(0.) });
            handout.reopen_draft(window, cx);
        }));
    }

    fn show_sections(&mut self, sections: Result<Vec<Section>, String>, cx: &mut Context<Self>) {
        let images = self.images();
        self.sections =
            Some(sections.map(|sections| sections.into_iter().map(|section| show(section, &images, cx)).collect()));
        self.list.reset(self.rows());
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

    #[cfg(test)]
    pub fn open_editor(&self) -> Option<Entity<NoteEditor>> {
        self.editing.editor().cloned()
    }

    pub fn unsaved(&self, cx: &App) -> bool {
        self.editing.unsaved(cx)
    }

    /// What is saved as `section`; nothing when it is new.
    fn saved_text(&self, section: u32) -> Text {
        let saved = self.sections().iter().find(|shown| shown.section.section == section);
        saved.map_or_else(Text::default, |shown| Text {
            markdown: shown.section.markdown.clone(),
            version: shown.section.version.clone(),
        })
    }

    /// `text` is what a new section starts with.
    fn open(&mut self, section: u32, text: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        let saved = self.saved_text(section);
        if self.unsaved(cx) {
            let s = strings(cx);
            let handout = cx.entity();
            return ui::confirm_or(s.unsaved_title, "", s.discard, s.keep_editing, window, cx, move |window, cx| {
                handout.update(cx, |handout, cx| {
                    drafting::start(handout, section, &saved, text.clone(), window, cx);
                });
            });
        }
        drafting::start(self, section, &saved, text, window, cx);
    }

    /// Reopens text that was never saved.
    pub fn reopen_draft(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.editing.editor().is_some() || !matches!(self.sections, Some(Ok(_))) {
            return;
        }
        let Some(owner) = &self.owner else { return };
        let kept = drafting::kept_under(&owner.key("section/", "/"), cx);
        let mut kept: Vec<_> =
            kept.into_iter().filter_map(|(name, version)| Some((name.parse::<u32>().ok()?, version))).collect();
        kept.sort_by_key(|(number, _)| *number);
        // One more than there are: a section that was being added. Past that, it is from a longer handout.
        let next = self.next_section();
        for (number, version) in kept {
            let gone = number > next || number == next && version.is_some();
            let saved = self.saved_text(number);
            if !drafting::restore(self, number, &saved, window, cx) {
                continue;
            }
            if gone {
                self.move_to_end(window, cx);
            }
            return self.reveal();
        }
    }

    /// The section being edited is gone: its text goes on as a new last one, unless that has unsaved text of its own.
    fn move_to_end(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let moved = drafting::move_to(self, self.next_section());
        if moved {
            self.list.remeasure();
            self.reveal();
            ui::notify_done(strings(cx).section_moved, window, cx);
        }
        moved
    }

    /// Scrolls to the section being edited.
    fn reveal(&self) {
        let at = self.sections().iter().position(|shown| Some(&shown.section.section) == self.editing.place());
        self.list.scroll_to_reveal_item(at.unwrap_or(self.sections().len()));
    }

    pub fn discard(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        drafting::discard(self, window, cx);
    }

    fn next_section(&self) -> u32 {
        self.sections().last().map_or(1, |shown| shown.section.section + 1)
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
            if let Some(editor) = handout.editing.editor() {
                let labels = handout.labels(cx);
                editor.update(cx, |editor, cx| editor.set_slides(handout.slides.clone(), labels, window, cx));
            }
        }));
    }

    fn cancel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.unsaved(cx) {
            return self.discard(window, cx);
        }
        let s = strings(cx);
        let handout = cx.entity();
        ui::confirm_or(s.unsaved_title, "", s.discard, s.keep_editing, window, cx, move |window, cx| {
            handout.update(cx, |handout, cx| handout.discard(window, cx));
        });
    }

    pub fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Task<bool> {
        drafting::save(self, window, cx)
    }

    fn finish(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.closing = true;
        self.save(window, cx).detach();
    }

    fn saved(&mut self, number: u32, title: String, markdown: String, version: Option<String>, cx: &mut Context<Self>) {
        let images = self.images();
        let Some(Ok(sections)) = &mut self.sections else {
            return;
        };
        if let Some(shown) = sections.iter_mut().find(|shown| shown.section.section == number) {
            shown.section.markdown = markdown.clone();
            shown.section.version = version;
            shown.view.update(cx, |view, cx| view.set_text(markdown, cx));
        } else {
            let at = sections.partition_point(|shown| shown.section.section < number);
            sections.insert(at, show(Section { section: number, title, markdown, version }, &images, cx));
            self.list.splice(at..at, 1);
        }
        self.list.remeasure();
    }

    fn add(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let next = self.next_section();
        let text = format!("## {}\n\n", strings(cx).new_section);
        self.open(next, Some(text), window, cx);
        self.list.scroll_to_reveal_item(self.sections().len());
    }

    fn row(&mut self, index: usize, cx: &mut Context<Self>) -> gpui_kit::AnyElement {
        let (t, s) = (*tokens(cx), strings(cx));
        let column = div().w_full().max_w(px(860.)).px_6();
        let Some(shown) = self.sections().get(index) else {
            let adding = self
                .editing
                .place()
                .is_some_and(|place| self.sections().iter().all(|shown| shown.section.section != *place));
            let empty = self.sections().is_empty();
            return column
                .pt_5()
                .pb(px(64.))
                .when(empty && !adding, |row| {
                    let setup =
                        ui::primary("go-setup", s.go_setup).on_click(cx.listener(|_, _, _, cx| cx.emit(GoSetup)));
                    let empty = Empty::new(IconName::BookOpen, s.no_handout).action(setup);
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
        let editing = self.editing.place() == Some(&number);
        let (view, title) = (shown.view.clone(), shown.section.title.clone());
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
                                            handout.open(number, None, window, cx);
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
        let editing = &self.editing;
        let Some(editor) = editing.editor().cloned() else {
            return div();
        };
        div().card(cx).overflow_hidden().child(div().flex().flex_col().h(px(560.)).child(editor)).child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .border_t_1()
                .border_color(t.hairline)
                .px_3()
                .py_2()
                .child(div().flex_1().font_px(12.).quiet(cx).children(match () {
                    () if editing.saving() => Some(s.saving),
                    () if editing.uploading(cx) => Some(s.uploading),
                    () => editing.unsaved(cx).then_some(s.unsaved),
                }))
                .child(
                    ui::ghost("cancel-section", s.cancel)
                        .small()
                        .on_click(cx.listener(|handout, _, window, cx| handout.cancel(window, cx))),
                )
                .child(
                    ui::primary("done-section", s.done)
                        .small()
                        .icon(Icon::new(IconName::Check))
                        .disabled(editing.saving())
                        .on_click(cx.listener(|handout, _, window, cx| handout.finish(window, cx))),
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

impl EventEmitter<GoSetup> for Handout {}

impl drafting::Page for Handout {
    type Place = u32;
    type Meta = SectionInfo;
    /// The handout as it is now, when the section is no longer in it.
    type News = Option<Vec<Section>>;

    fn editing(&self) -> &Editing<Self> {
        &self.editing
    }

    fn editing_mut(&mut self) -> &mut Editing<Self> {
        &mut self.editing
    }

    fn strings(cx: &App) -> &'static Strings {
        strings(cx)
    }

    fn draft_key(&self, section: &u32) -> Option<String> {
        Some(self.owner.as_ref()?.key("section/", &format!("/{section}")))
    }

    fn make_editor(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) -> Entity<NoteEditor> {
        let (images, slides, labels) = (self.images(), self.slides.clone(), self.labels(cx));
        cx.new(|cx| {
            let mut editor = NoteEditor::new(text, Markdown::new(Kind::Note, text.to_owned()), images, window, cx);
            editor.set_slides(slides, labels, window, cx);
            editor
        })
    }

    fn write(
        &self,
        client: Client,
        section: &u32,
        markdown: String,
        version: Option<String>,
    ) -> impl Future<Output = (marginalia_client::Result<Outcome<SectionInfo>>, Self::News)> + Send + 'static {
        let (course, exam, section) = (self.course_id.clone(), self.exam_id.clone(), *section);
        async move {
            let result = client.save_section(&course, &exam, section, &markdown, version.as_deref()).await;
            let gone = match &result {
                Ok(Outcome::Conflict(None)) => version.is_some(),
                Err(error) => error.status() == Some(404),
                _ => false,
            };
            let now = if gone { client.handout(&course, &exam).await.ok() } else { None };
            (result, now)
        }
    }

    fn show_saved(
        &mut self,
        section: &u32,
        saved: Option<SavedText<SectionInfo>>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(SavedText { markdown, meta, version }) = saved {
            return self.saved(*section, meta.title, markdown, version, cx);
        }
        if let Some(Ok(sections)) = &mut self.sections
            && let Some(at) = sections.iter().position(|shown| shown.section.section == *section)
        {
            sections.remove(at);
            self.list.splice(at..at + 1, 0);
        }
    }

    fn switched(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.closing = false;
        self.list.remeasure();
        if self.editing.editor().is_some() {
            self.load_slides(window, cx);
        }
    }

    fn all_saved(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.closing {
            self.discard(window, cx);
        }
    }

    fn place_gone(&mut self, now: Self::News, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(now) = now.filter(|now| now.iter().all(|section| Some(&section.section) != self.editing.place()))
        else {
            return false;
        };
        self.show_sections(Ok(now), cx);
        self.move_to_end(window, cx)
    }

    fn route(&self, _: &u32) -> Route {
        let (course, exam) = (self.course_id.clone(), self.exam_id.clone());
        Route::Exam { course, exam, tab: Some(super::Tab::Handout) }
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
                let again = ui::outline("retry-handout", s.try_again)
                    .icon(IconName::RotateCw)
                    .on_click(cx.listener(|handout, _, window, cx| handout.load(window, cx)));
                return page.child(Empty::failed(s.handout_failed, error.clone()).action(again).render(cx));
            }
            Some(Ok(_)) => {}
        }
        let empty = self.sections().is_empty();
        let contents = window.viewport_size().width >= px(CONTENTS) && !empty;
        let rows = cx.processor(|handout: &mut Self, index: usize, _: &mut Window, cx: &mut Context<Self>| {
            handout.row(index, cx)
        });
        page.when(contents, |page| page.child(self.contents(cx))).when(empty, |page| page.justify_center()).child(
            list(self.list.clone(), rows).flex_1().min_w_0().when(empty, |list| list.max_w(px(860.))).h_full().pt_2(),
        )
    }
}
