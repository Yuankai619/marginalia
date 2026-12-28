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
use marginalia_client::{CourseDetail, ExamDetail, Outcome, SavedText, Section, SectionInfo};
use marginalia_core::images::ImageSource;

use crate::{
    conflict::{self, Choice},
    drafts::{self, Draft},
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

struct Editing {
    section: u32,
    /// The saved text this is written on, and its version.
    base: String,
    version: Option<String>,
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
    draft: Option<Editing>,
    /// Names the exam for its drafts; never used again by another one.
    uid: String,
    /// The text on screen could not be kept on disk, and the user was told.
    unkept: bool,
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
            uid: detail.exam.uid.unwrap_or_else(|| detail.exam.id.clone()),
            exam_id: detail.exam.id,
            decks: if scope.is_empty() { course.decks.iter().map(|deck| deck.id.clone()).collect() } else { scope },
            slides: Vec::new(),
            sections: None,
            draft: None,
            unkept: false,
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
        self.loading = Some(net::load(window, cx, request, |handout: &mut Self, sections, window, cx| {
            // Editing may have started while this was under way.
            if handout.draft.is_some() {
                return;
            }
            handout.show_sections(sections.map_err(|error| error.to_string()), cx);
            handout.restore_draft(window, cx);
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

    pub fn unsaved(&self, cx: &App) -> bool {
        self.draft.as_ref().is_some_and(|draft| {
            let editor = draft.editor.read(cx);
            draft.saving || editor.uploading() || editor.text(cx) != draft.base
        })
    }

    fn open(&mut self, section: u32, text: String, window: &mut Window, cx: &mut Context<Self>) {
        if self.unsaved(cx) {
            let s = strings(cx);
            let handout = cx.entity();
            return ui::confirm_or(s.edit, s.unsaved_leave, s.edit, s.cancel, window, cx, move |window, cx| {
                handout.update(cx, |handout, cx| {
                    handout.discard(cx);
                    handout.open_now(section, text.clone(), window, cx);
                });
            });
        }
        self.open_now(section, text, window, cx);
    }

    fn draft_key(&self, section: u32) -> String {
        format!("{}{section}", self.draft_keys())
    }

    fn draft_keys(&self) -> String {
        format!("section/{}/", self.uid)
    }

    fn keep_draft(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(draft) = &self.draft else { return };
        let (markdown, key) = (draft.editor.read(cx).text(cx), self.draft_key(draft.section));
        if markdown == draft.base {
            return drafts::forget(&key, cx);
        }
        let kept = drafts::keep(&Draft { key, markdown, version: draft.version.clone() }, cx);
        if !kept && !self.unkept {
            ui::notify_error(strings(cx).draft_unkept, "", window, cx);
        }
        self.unkept = !kept;
    }

    /// Reopens text that was never saved because the app ended.
    fn restore_draft(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.draft.is_some() || !matches!(self.sections, Some(Ok(_))) {
            return;
        }
        // One more than there are: a section that was being added. Past that, it is from a longer handout.
        let (next, keys) = (self.next_section(), self.draft_keys());
        let mut kept: Vec<_> = drafts::under(&keys, cx)
            .into_iter()
            .filter_map(|draft| Some((draft.key.strip_prefix(&keys)?.parse::<u32>().ok()?, draft)))
            .collect();
        kept.sort_by_key(|(number, _)| *number);
        for (number, kept) in kept {
            if number > next || number == next && kept.version.is_some() {
                return self.append_draft(kept, window, cx);
            }
            let saved = self.sections().iter().find(|shown| shown.section.section == number);
            let (base, version) = saved
                .map_or_else(Default::default, |shown| (shown.section.markdown.clone(), shown.section.version.clone()));
            if kept.markdown == base {
                drafts::forget(&kept.key, cx);
                continue;
            }
            let s = strings(cx);
            let changed = kept.version != version;
            self.edit(number, kept.markdown, base, kept.version, window, cx);
            let at = self.sections().iter().position(|shown| shown.section.section == number);
            self.list.scroll_to_reveal_item(at.unwrap_or(self.sections().len()));
            return ui::notify_done(if changed { s.draft_changed } else { s.draft_restored }, window, cx);
        }
    }

    /// The section `kept` was written on is gone: goes on with it as a new last one.
    fn append_draft(&mut self, kept: Draft, window: &mut Window, cx: &mut Context<Self>) {
        let next = self.next_section();
        self.edit(next, kept.markdown, String::new(), None, window, cx);
        self.keep_moved(&kept.key, window, cx);
    }

    /// Keeps the text on screen under its new number and gives up the old one.
    fn keep_moved(&mut self, old: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.keep_draft(window, cx);
        if !self.unkept && self.draft.as_ref().is_some_and(|draft| self.draft_key(draft.section) != old) {
            drafts::forget(old, cx);
        }
        self.list.scroll_to_reveal_item(self.sections().len());
        ui::notify_done(strings(cx).section_moved, window, cx);
    }

    /// After a save was refused: when the handout got shorter and the open section is gone, its text becomes a new last
    /// one. `false`: it is still there, or the new place has unsaved text of its own.
    fn move_to_end(&mut self, now: Vec<Section>, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(number) = self.draft.as_ref().map(|draft| draft.section) else {
            return false;
        };
        if now.iter().any(|section| section.section == number) {
            return false;
        }
        self.show_sections(Ok(now), cx);
        let (next, old) = (self.next_section(), self.draft_key(number));
        if next != number && drafts::get(&self.draft_key(next), cx).is_some() {
            return false;
        }
        if let Some(draft) = &mut self.draft {
            (draft.section, draft.base, draft.version) = (next, String::new(), None);
        }
        self.keep_moved(&old, window, cx);
        true
    }

    /// The user gave the text up. A save still waiting for an image finds the edit gone.
    pub fn discard(&mut self, cx: &mut Context<Self>) {
        if let Some(draft) = &self.draft {
            drafts::forget(&self.draft_key(draft.section), cx);
            self.close(cx);
        }
    }

    fn next_section(&self) -> u32 {
        self.sections().last().map_or(1, |shown| shown.section.section + 1)
    }

    /// `text` is the saved one, or what a new section starts with.
    fn open_now(&mut self, section: u32, text: String, window: &mut Window, cx: &mut Context<Self>) {
        let saved = self.sections().iter().find(|shown| shown.section.section == section);
        let version = saved.and_then(|shown| shown.section.version.clone());
        self.edit(section, text.clone(), text, version, window, cx);
    }

    fn edit(
        &mut self,
        section: u32,
        text: String,
        base: String,
        version: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (images, slides, labels) = (self.images(), self.slides.clone(), self.labels(cx));
        let editor = cx.new(|cx| {
            let mut editor = NoteEditor::new(&text, Markdown::new(Kind::Note, text.clone()), images, window, cx);
            editor.set_slides(slides, labels, window, cx);
            editor
        });
        let subscription = cx.subscribe_in(&editor, window, |handout, _, event, window, cx| match event {
            editor::Event::Changed => {
                handout.keep_draft(window, cx);
                cx.notify();
            }
            editor::Event::Save => handout.save(false, window, cx).detach(),
        });
        self.draft = Some(Editing { section, base, version, editor, saving: false, _subscription: subscription });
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
            handout.update(cx, |handout, cx| {
                handout.discard(cx);
            });
        });
    }

    fn close(&mut self, cx: &mut Context<Self>) {
        self.draft = None;
        self.list.remeasure();
        cx.notify();
    }

    /// Whether the edit `editor` belongs to is still under way: opening the same section again starts another one.
    fn is_open(&self, editor: &Entity<NoteEditor>) -> bool {
        self.draft.as_ref().is_some_and(|draft| draft.editor == *editor)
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
            // A pasted image is in the text only when its upload has finished.
            while editor.read_with(cx, |editor, _| editor.uploading()) {
                cx.background_executor().timer(Duration::from_millis(80)).await;
            }
            let text = editor.read_with(cx, |editor, cx| editor.text(cx));
            let markdown = text.clone();
            let open = handout.read_with(cx, |handout, _| {
                handout.draft.as_ref().filter(|_| handout.is_open(&editor)).map(|draft| draft.version.clone())
            });
            // Given up while an image was uploading.
            let Some(version) = open else {
                return false;
            };
            let request = net::send(async move {
                let result = client.save_section(&course, &exam, section, &markdown, version.as_deref()).await;
                let gone = match &result {
                    Ok(Outcome::Conflict(None)) => version.is_some(),
                    Err(error) => error.status() == Some(404),
                    _ => false,
                };
                let now = if gone { client.handout(&course, &exam).await.ok() } else { None };
                (result, now)
            });
            let (result, now) = request.await;
            handout
                .update_in(cx, |handout, window, cx| {
                    if !handout.is_open(&editor) {
                        // Given up meanwhile; another section may be open by now, or this one again.
                        return match result {
                            Ok(Outcome::Saved { meta, version }) => {
                                handout.saved(section, meta.title, text, version, cx);
                                true
                            }
                            Ok(Outcome::Conflict(_)) => false,
                            Err(error) => {
                                ui::notify_error(failed, error, window, cx);
                                false
                            }
                        };
                    }
                    if let Some(draft) = &mut handout.draft {
                        draft.saving = false;
                        cx.notify();
                    }
                    if now.is_some_and(|now| handout.move_to_end(now, window, cx)) {
                        return false;
                    }
                    let Some(draft) = &mut handout.draft else {
                        return false;
                    };
                    match result {
                        Ok(Outcome::Conflict(current)) => {
                            handout.ask_which(text, current, close, window, cx);
                            false
                        }
                        Ok(Outcome::Saved { meta, version }) => {
                            (draft.base, draft.version) = (text.clone(), version.clone());
                            handout.keep_draft(window, cx);
                            handout.saved(section, meta.title, text, version, cx);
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

    /// Someone else saved another text since this edit began.
    fn ask_which(
        &mut self,
        mine: String,
        current: Option<SavedText<SectionInfo>>,
        close: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let handout = cx.entity();
        let Some(editor) = self.draft.as_ref().map(|draft| draft.editor.clone()) else {
            return;
        };
        let theirs = current.as_ref().map(|current| current.markdown.clone());
        conflict::ask(strings(cx), mine.clone(), theirs, window, cx, move |choice, window, cx| {
            handout.update(cx, |handout, cx| {
                if handout.is_open(&editor) {
                    handout.settle(choice, &mine, current.clone(), close, window, cx);
                }
            });
        });
    }

    fn settle(
        &mut self,
        choice: Choice,
        mine: &str,
        current: Option<SavedText<SectionInfo>>,
        close: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let s = strings(cx);
        let Some(draft) = &mut self.draft else { return };
        let (section, editor) = (draft.section, draft.editor.clone());
        let base = current.as_ref().map(|current| current.markdown.clone()).unwrap_or_default();
        (draft.base, draft.version) = (base.clone(), current.as_ref().and_then(|current| current.version.clone()));
        match current {
            Some(SavedText { markdown, meta, version }) => self.saved(section, meta.title, markdown, version, cx),
            None => {
                if let Some(Ok(sections)) = &mut self.sections
                    && let Some(at) = sections.iter().position(|shown| shown.section.section == section)
                {
                    sections.remove(at);
                    self.list.splice(at..at + 1, 0);
                }
            }
        }
        match choice {
            Choice::Mine => {
                self.keep_draft(window, cx);
                self.save(close, window, cx).detach();
            }
            Choice::Both => {
                editor.update(cx, |editor, cx| editor.set_text(conflict::both(mine, &base, s), window, cx));
                self.keep_draft(window, cx);
            }
            Choice::Theirs => {
                self.discard(cx);
                let (handout, mine) = (cx.entity(), mine.to_owned());
                conflict::offer_undo(s.replaced, s.take_back, true, window, cx, move |window, cx| {
                    handout.update(cx, |handout, cx| {
                        if handout.draft.is_some() {
                            return ui::notify_error(strings(cx).save_failed, strings(cx).unsaved_leave, window, cx);
                        }
                        handout.open_now(section, base.clone(), window, cx);
                        if let Some(draft) = &handout.draft {
                            let mine = mine.clone();
                            draft.editor.clone().update(cx, |editor, cx| editor.set_text(mine, window, cx));
                        }
                        handout.keep_draft(window, cx);
                    });
                });
            }
        }
        cx.notify();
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
                .child(div().flex_1().font_px(12.).quiet(cx).children(if draft.saving {
                    Some(s.saving)
                } else {
                    draft.editor.read(cx).uploading().then_some(s.uploading)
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
