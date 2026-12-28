//! Slides next to their notes, with the transcript, the note checks, the editor, the assistant and the lecture
//! player (apps/web/src/pages/Reader.tsx).

mod checks;
mod stage;
mod transcript;

use std::{
    collections::{BTreeSet, HashMap, HashSet},
    sync::Arc,
    time::Duration,
};

use gpui_kit::{
    AnyElement, App, AppContext as _, Bounds, Context, DragMoveEvent, Entity, FocusHandle, Hsla, IntoElement,
    ObjectFit, ParentElement as _, Pixels, Point, Render, ScrollHandle, SharedString, Styled as _, StyledImage as _,
    Subscription, Task, TestSupportExt as _, Window, anchored,
    assets::IconName,
    component::{
        Disableable as _, ElementExt as _, Icon, Selectable as _, Sizable as _, spinner::Spinner, tooltip::Tooltip,
    },
    deferred, div, point,
    prelude::*,
    px,
};
use marginalia_client::{
    Client, CourseDetail, DeckDetail, Line, Note, NoteMeta, NoteStatus, Outcome, Range, Region, SavedText, Selection,
    SelectionSource, Slide,
};
use marginalia_core::{
    images::{ImageSource, file_url},
    review::{Review, note_digest},
    strings::ZH,
    time::{VideoTime, format_time},
};

use self::{
    checks::Checks,
    stage::{BELOW, GAP, Stage},
    transcript::{Part, TranscriptList},
};
use crate::{
    agent::{self, AgentPanel},
    clock,
    conflict::{self, Choice},
    drafts::{self, Draft},
    editor::{self, NoteEditor},
    images::{self, course_image},
    markdown::{Kind, Markdown, Play, Selected},
    net,
    player::{self, PlayerView},
    session::{self, client, configure, session, settings},
    shell::{Crumb, Route},
    theme::tokens,
    ui::{self, Empty, Look as _},
};

gpui_kit::actions!(reader, [PreviousSlide, NextSlide]);

pub const CONTEXT: &str = "Reader";

const SLIDE_MIN: f32 = 360.;
const NOTE: (f32, f32, f32) = (340., 860., 480.);
const EDIT_WIDTH: f32 = 760.;
const AGENT: (f32, f32, f32) = (320., 560., 380.);
/// Narrower windows show the assistant over the page.
const DOCKED: f32 = 1100.;

fn status_text(status: NoteStatus) -> (&'static str, &'static str) {
    match status {
        NoteStatus::Generated => ("AI 初稿", "AI 寫好、還沒通過筆記檢查"),
        NoteStatus::Reviewed => ("已檢查", "通過三位 AI 檢查員的筆記檢查"),
        NoteStatus::Edited => ("你改過", "你手動編輯過，之後重新產生也不會被覆蓋"),
        NoteStatus::Skipped => ("略過", "老師沒有講這一頁"),
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Tab {
    Note,
    Transcript,
    Checks,
}

struct DragNotes;
struct DragAgent;

struct Editing {
    editor: Entity<NoteEditor>,
    /// The saved text this is written on, and its version.
    base: String,
    version: Option<String>,
    saving: bool,
    saved_at: Option<String>,
    _subscription: Subscription,
}

struct Ask {
    text: String,
    source: SelectionSource,
    at: Point<Pixels>,
}

/// What a page needs from the backend each time it opens.
type Loaded = (marginalia_client::Result<CourseDetail>, marginalia_client::Result<DeckDetail>);

pub struct ReaderPage {
    course_id: String,
    deck_id: String,
    slide: u32,
    course: Option<CourseDetail>,
    deck: Option<Result<DeckDetail, String>>,
    note: Option<Result<Note, String>>,
    note_view: Entity<Markdown>,
    review: Option<Review>,
    checks: Entity<Checks>,
    stage: Entity<Stage>,
    /// The page's part of the lecture; `None` while loading.
    transcript: Option<Vec<Part>>,
    strip: Entity<TranscriptList>,
    transcript_view: Entity<TranscriptList>,
    /// Finished transcripts by video: a lecture covers many slides.
    lectures: HashMap<String, Arc<Vec<Line>>>,
    playable: Arc<HashSet<String>>,
    tab: Tab,
    editing: Option<Editing>,
    /// The text on screen could not be kept on disk, and the user was told.
    unkept: bool,
    ask: Option<Ask>,
    agent: Option<Entity<AgentPanel>>,
    player: Option<Entity<PlayerView>>,
    watching: Option<Subscription>,
    stage_space: Bounds<Pixels>,
    film: ScrollHandle,
    focus: FocusHandle,
    loading_deck: Option<Task<()>>,
    loading_note: Option<Task<()>>,
    loading_transcript: Option<Task<()>>,
    _subscriptions: Vec<Subscription>,
}

impl ReaderPage {
    pub fn new(course_id: String, deck_id: String, slide: u32, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let note_view = cx.new(|_| Markdown::new(Kind::Note, ""));
        let stage = cx.new(|_| Stage::new());
        let strip = cx.new(|_| TranscriptList::new(true));
        let transcript_view = cx.new(|_| TranscriptList::new(false));
        let transcript_selected =
            |page: &mut Self, _: Entity<TranscriptList>, event: &Selected, cx: &mut Context<Self>| {
                page.selected(event, SelectionSource::Transcript, cx);
            };
        let subscriptions = vec![
            cx.subscribe(&note_view, |page: &mut Self, _, event: &Selected, cx| {
                page.selected(event, SelectionSource::Note, cx)
            }),
            cx.subscribe(&strip, transcript_selected),
            cx.subscribe(&transcript_view, transcript_selected),
            cx.subscribe_in(&stage, window, |page, _, region: &Region, window, cx| {
                let region = *region;
                page.open_agent(window, cx).update(cx, |agent, cx| agent.ask_region(region, window, cx));
            }),
            cx.subscribe_in(&session(cx), window, |page, _, event, window, cx| {
                if let session::Event::Job(job) = event
                    && job.course == page.course_id
                    && job.state.finished()
                {
                    images::forget(&file_url(&page.course_id, &["generated"]), cx);
                    page.lectures.clear();
                    page.load(window, cx);
                }
            }),
        ];
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        let mut page = Self {
            course_id,
            deck_id,
            slide,
            course: None,
            deck: None,
            note: None,
            note_view,
            review: None,
            checks: cx.new(|_| Checks::default()),
            stage,
            transcript: None,
            strip,
            transcript_view,
            lectures: HashMap::new(),
            playable: Arc::default(),
            tab: Tab::Note,
            editing: None,
            unkept: false,
            ask: None,
            agent: None,
            player: None,
            watching: None,
            stage_space: Bounds::default(),
            film: ScrollHandle::new(),
            focus,
            loading_deck: None,
            loading_note: None,
            loading_transcript: None,
            _subscriptions: subscriptions,
        };
        page.load(window, cx);
        if settings(cx).show_agent {
            page.open_agent(window, cx);
        }
        page
    }

    // ---- loading --------------------------------------------------------------------------------------------------

    fn load(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(client) = client(cx) else { return };
        let (course, deck) = (self.course_id.clone(), self.deck_id.clone());
        let work = async move { tokio::join!(client.course(&course), client.deck(&course, &deck)) };
        self.loading_deck = Some(net::load(window, cx, work, |page: &mut Self, (course, deck): Loaded, window, cx| {
            page.course = course.ok();
            page.deck = Some(deck.map_err(|error| error.to_string()));
            page.playable = Arc::new(
                page.course
                    .iter()
                    .flat_map(|course| &course.videos)
                    .filter(|video| playable(video))
                    .map(|video| video.id.clone())
                    .collect(),
            );
            let playable = page.playable.clone();
            page.note_view.update(cx, |view, cx| view.set_playable(playable.clone(), cx));
            if let Some(agent) = &page.agent {
                agent.update(cx, |agent, cx| agent.set_playable(playable, cx));
            }
            page.show_slide(window, cx);
        }));
    }

    fn slides(&self) -> &[Slide] {
        match &self.deck {
            Some(Ok(deck)) => &deck.slides,
            _ => &[],
        }
    }

    fn current(&self) -> Option<&Slide> {
        self.slides().iter().find(|slide| slide.index == self.slide).or_else(|| self.slides().first())
    }

    fn images(&self) -> ImageSource {
        ImageSource::Note { course: self.course_id.clone(), deck: self.deck_id.clone() }
    }

    fn aspect(&self) -> f32 {
        match &self.deck {
            Some(Ok(DeckDetail { deck, .. })) => match (deck.width, deck.height) {
                (Some(width), Some(height)) if width > 0. && height > 0. => (width / height) as f32,
                _ => 16. / 9.,
            },
            _ => 16. / 9.,
        }
    }

    /// Shows the current slide and fetches its note and transcript. Text being edited is left alone.
    fn show_slide(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(slide) = self.current().cloned() else {
            return;
        };
        self.slide = slide.index;
        let place = format!("{}/{}", self.course_id, self.deck_id);
        if session::settings(cx).places.get(&place) != Some(&slide.index) {
            configure(cx, |settings| {
                settings.places.insert(place, slide.index);
            });
        }
        self.ask = None;
        let label = format!("第 {} 頁：{}", slide.index, slide.title);
        self.stage.update(cx, |stage, cx| stage.show(slide.image.clone(), label, cx));
        if let Some(position) = self.slides().iter().position(|other| other.index == slide.index) {
            self.film.scroll_to_item(position);
        }
        if let Some(agent) = &self.agent {
            agent.update(cx, |agent, cx| agent.set_page(&self.deck_id, slide.index, &slide.title, cx));
        }
        if self.editing.is_none() {
            self.load_note(window, cx);
        }
        self.load_transcript(slide.ranges, window, cx);
        cx.notify();
    }

    fn load_note(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(client) = client(cx) else { return };
        let (course, deck, slide) = (self.course_id.clone(), self.deck_id.clone(), self.slide);
        let request = async move { client.note(&course, &deck, slide).await };
        self.loading_note = Some(net::load(window, cx, request, |page: &mut Self, note, window, cx| {
            page.note = Some(note.map_err(|error| error.to_string()));
            page.show_note(cx);
            page.restore_draft(window, cx);
        }));
    }

    fn show_note(&mut self, cx: &mut Context<Self>) {
        let images = self.images();
        self.review = None;
        if let Some(Ok(note)) = &self.note {
            self.review = Review::of(note.review.as_ref(), &note_digest(&note.markdown));
            let text = note.markdown.clone();
            self.note_view.update(cx, |view, cx| view.show(text, Some(images.clone()), cx));
        }
        let (review, playable) = (self.review.clone(), self.playable.clone());
        self.checks.update(cx, |checks, cx| checks.show(review, &images, &playable, cx));
        cx.notify();
    }

    fn load_transcript(&mut self, ranges: Vec<Range>, window: &mut Window, cx: &mut Context<Self>) {
        let videos: BTreeSet<String> = ranges.iter().map(|range| range.video.clone()).collect();
        let missing: Vec<String> = videos.into_iter().filter(|video| !self.lectures.contains_key(video)).collect();
        self.loading_transcript = None;
        if missing.is_empty() {
            let parts = said(&ranges, &self.lectures);
            return self.show_transcript(Some(parts), cx);
        }
        self.show_transcript(None, cx);
        let Some(client) = client(cx) else { return };
        let course = self.course_id.clone();
        let request = async move { fetch_lectures(client, course, missing).await };
        self.loading_transcript = Some(net::load(window, cx, request, move |page: &mut Self, fetched, _, cx| {
            let mut lectures = page.lectures.clone();
            for (video, lines, partial) in fetched {
                let lines = Arc::new(lines);
                // One still being written is fetched again next time.
                if !partial {
                    page.lectures.insert(video.clone(), lines.clone());
                }
                lectures.insert(video, lines);
            }
            page.show_transcript(Some(said(&ranges, &lectures)), cx);
        }));
    }

    fn show_transcript(&mut self, parts: Option<Vec<Part>>, cx: &mut Context<Self>) {
        self.transcript = parts.clone();
        for list in [&self.strip, &self.transcript_view] {
            let (parts, playable) = (parts.clone(), self.playable.clone());
            list.update(cx, |list, cx| list.show(parts, playable, cx));
        }
        self.show_captions(cx);
        cx.notify();
    }

    // ---- moving around --------------------------------------------------------------------------------------------

    pub fn crumbs(&self) -> Vec<Crumb> {
        let course = self.course.as_ref().map_or("課程".into(), |course| course.info.title.clone().into());
        let deck = match &self.deck {
            Some(Ok(deck)) => deck.deck.title.clone().into(),
            _ => "投影片".into(),
        };
        vec![Crumb { label: course, to: Some(Route::Course(self.course_id.clone())) }, Crumb { label: deck, to: None }]
    }

    pub fn route(&self) -> Route {
        Route::Reader { course: self.course_id.clone(), deck: self.deck_id.clone(), slide: self.slide }
    }

    fn turn_to(&mut self, slide: u32, window: &mut Window, cx: &mut Context<Self>) {
        if slide == self.slide || !self.slides().iter().any(|other| other.index == slide) {
            return;
        }
        if !self.unsaved(cx) {
            return self.turn_now(slide, window, cx);
        }
        let page = cx.entity();
        let save = page.clone();
        ui::ask_unsaved(
            self.unsaved_text(cx),
            move |window, cx| save.update(cx, |page, cx| page.save(window, cx)),
            std::rc::Rc::new(move |window, cx| {
                page.update(cx, |page, cx| {
                    page.discard(cx);
                    page.turn_now(slide, window, cx);
                })
            }),
            window,
            cx,
        );
    }

    fn turn_now(&mut self, slide: u32, window: &mut Window, cx: &mut Context<Self>) {
        self.slide = slide;
        self.editing = None;
        self.note = None;
        self.review = None;
        self.focus.focus(window, cx);
        self.show_slide(window, cx);
    }

    fn step(&mut self, by: isize, window: &mut Window, cx: &mut Context<Self>) {
        let slides = self.slides();
        let Some(now) = slides.iter().position(|slide| slide.index == self.slide) else {
            return;
        };
        if let Some(next) = now.checked_add_signed(by).and_then(|next| slides.get(next)) {
            self.turn_to(next.index, window, cx);
        }
    }

    fn play(&mut self, at: VideoTime, window: &mut Window, cx: &mut Context<Self>) {
        if !self.playable.contains(&at.video) {
            return;
        }
        if let Some(player) = &self.player
            && player.read(cx).video() == at.video
        {
            return player.update(cx, |player, cx| player.go(at.time, window, cx));
        }
        let Some(video) = self.course.iter().flat_map(|course| &course.videos).find(|video| video.id == at.video)
        else {
            return;
        };
        let session = session(cx);
        let file = session.read(cx).courses().join(&self.course_id).join(video.source.as_deref().unwrap_or_default());
        let (title, ffmpeg) = (video.title.clone(), session.read(cx).ffmpeg.clone());
        let player = cx.new(|cx| PlayerView::new(at, title, file, ffmpeg, window, cx));
        self.watching = Some(cx.subscribe_in(&player, window, |page, _, event, window, cx| match event {
            // Only the editor needs it: nothing else changes with the time.
            player::Event::At(at) => {
                if let Some(editing) = &page.editing {
                    editing.editor.update(cx, |editor, cx| editor.set_playback(Some(at.clone()), cx));
                }
            }
            player::Event::Close => {
                page.player = None;
                page.watching = None;
                if let Some(editing) = &page.editing {
                    editing.editor.update(cx, |editor, cx| editor.set_playback(None, cx));
                }
                page.focus.focus(window, cx);
                cx.notify();
            }
        }));
        self.player = Some(player);
        self.show_captions(cx);
        if let (Some(editing), Some(player)) = (&self.editing, &self.player) {
            let at = player.read(cx).at();
            editing.editor.update(cx, |editor, cx| editor.set_playback(Some(at), cx));
        }
        cx.notify();
    }

    /// The player shows what is said on this page.
    fn show_captions(&self, cx: &mut Context<Self>) {
        let Some(player) = &self.player else { return };
        player.update(cx, |player, cx| {
            let lines = self
                .transcript
                .iter()
                .flatten()
                .filter(|part| part.video == player.video())
                .map(|part| part.line.clone());
            player.set_captions(lines.collect(), cx);
        });
    }

    fn selected(&mut self, Selected(selection): &Selected, source: SelectionSource, cx: &mut Context<Self>) {
        self.ask = selection.as_ref().and_then(|(text, at)| {
            let text: String = text.trim().chars().take(2000).collect();
            (!text.is_empty()).then_some(Ask { text, source, at: *at })
        });
        cx.notify();
    }

    fn open_agent(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Entity<AgentPanel> {
        if !settings(cx).show_agent {
            configure(cx, |settings| settings.show_agent = true);
        }
        if let Some(agent) = &self.agent {
            return agent.clone();
        }
        let (course, images, playable) = (self.course_id.clone(), self.images(), self.playable.clone());
        let title = self.current().map(|slide| slide.title.clone()).unwrap_or_default();
        let agent = cx.new(|cx| {
            let mut agent = AgentPanel::new(course, images, playable, window, cx);
            agent.set_page(&self.deck_id, self.slide, &title, cx);
            agent
        });
        self._subscriptions.push(cx.subscribe(&agent, |_, _, agent::Close, cx| {
            configure(cx, |settings| settings.show_agent = false);
            cx.notify();
        }));
        self.agent = Some(agent.clone());
        cx.notify();
        agent
    }

    // ---- editing --------------------------------------------------------------------------------------------------

    fn saved_text(&self) -> &str {
        match &self.note {
            Some(Ok(note)) => &note.markdown,
            _ => "",
        }
    }

    #[cfg(test)]
    pub fn editor(&self) -> Option<Entity<NoteEditor>> {
        self.editing.as_ref().map(|editing| editing.editor.clone())
    }

    pub fn unsaved(&self, cx: &App) -> bool {
        self.editing.as_ref().is_some_and(|editing| editing.saving || editing.editor.read(cx).text(cx) != editing.base)
    }

    pub fn unsaved_text(&self, cx: &App) -> &'static str {
        if self.editing.as_ref().is_some_and(|editing| editing.editor.read(cx).uploading()) {
            "還有圖片在上傳。選「儲存並離開」會等上傳完成再儲存；「不儲存」會取消上傳。"
        } else {
            "離開這一頁前，要先儲存剛剛的修改嗎？"
        }
    }

    /// What the text of this page is called among the drafts.
    fn draft_key(&self) -> String {
        let course = self.course.as_ref().and_then(|course| course.info.uid.as_deref()).unwrap_or(&self.course_id);
        format!("note/{course}/{}/{}", self.deck_id, self.slide)
    }

    fn keep_draft(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editing) = &self.editing else { return };
        let (markdown, key) = (editing.editor.read(cx).text(cx), self.draft_key());
        if markdown == editing.base {
            return drafts::forget(&key, cx);
        }
        let kept = drafts::keep(&Draft { key, markdown, version: editing.version.clone() }, cx);
        if !kept && !self.unkept {
            ui::notify_error(ZH.draft_unkept, "", window, cx);
        }
        self.unkept = !kept;
    }

    /// Reopens text that was never saved because the app ended.
    fn restore_draft(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Ok(note)) = self.note.as_ref().filter(|_| self.editing.is_none()) else {
            return;
        };
        let Some(draft) = drafts::get(&self.draft_key(), cx) else {
            return;
        };
        if draft.markdown == note.markdown {
            return drafts::forget(&draft.key, cx);
        }
        let changed = draft.version != note.version;
        self.edit_text(draft.markdown, note.markdown.clone(), draft.version, window, cx);
        ui::notify_done(if changed { ZH.draft_changed } else { ZH.draft_restored }, window, cx);
    }

    /// The user gave the text up. A save still waiting for an image finds the edit gone.
    pub fn discard(&mut self, cx: &mut Context<Self>) {
        if self.editing.take().is_some() {
            drafts::forget(&self.draft_key(), cx);
            cx.notify();
        }
    }

    fn edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.saved_text().to_owned();
        let version = match &self.note {
            Some(Ok(note)) => note.version.clone(),
            _ => None,
        };
        self.edit_text(text.clone(), text, version, window, cx);
    }

    fn edit_text(
        &mut self,
        text: String,
        base: String,
        version: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (images, playable) = (self.images(), self.playable.clone());
        let at = self.player.as_ref().map(|player| player.read(cx).at());
        let editor = cx.new(|cx| {
            let preview = Markdown::new(Kind::Note, text.clone()).playable(playable);
            let mut editor = NoteEditor::new(&text, preview, images, window, cx);
            editor.set_playback(at, cx);
            editor
        });
        let subscription = cx.subscribe_in(&editor, window, |page, _, event, window, cx| match event {
            editor::Event::Changed => {
                page.keep_draft(window, cx);
                cx.notify();
            }
            editor::Event::Save => page.save(window, cx).detach(),
        });
        self.ask = None;
        self.tab = Tab::Note;
        self.editing =
            Some(Editing { editor, base, version, saving: false, saved_at: None, _subscription: subscription });
        cx.notify();
    }

    fn stop_editing(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.unsaved(cx) {
            self.editing = None;
            self.focus.focus(window, cx);
            return cx.notify();
        }
        let page = cx.entity();
        ui::confirm(
            "放棄這次的修改？",
            "筆記會回到上次儲存的樣子，這次的修改不會保留。",
            "放棄修改",
            window,
            cx,
            move |window, cx| {
                page.update(cx, |page, cx| {
                    page.discard(cx);
                    page.focus.focus(window, cx);
                    cx.notify();
                });
            },
        );
    }

    /// Whether the edit `editor` belongs to is still under way: opening the same page again starts another one.
    fn is_open(&self, editor: &Entity<NoteEditor>) -> bool {
        self.editing.as_ref().is_some_and(|editing| editing.editor == *editor)
    }

    /// Resolves to whether the text on screen is on disk.
    pub fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Task<bool> {
        let Some(client) = client(cx) else {
            ui::notify_error("儲存失敗", "本機後端沒有在執行", window, cx);
            return Task::ready(false);
        };
        let Some(editing) = self.editing.as_mut().filter(|editing| !editing.saving) else {
            return Task::ready(false);
        };
        editing.saving = true;
        cx.notify();
        let editor = editing.editor.clone();
        let (course, deck, slide) = (self.course_id.clone(), self.deck_id.clone(), self.slide);
        let page = cx.entity();
        // Holds the page, so that a save goes through even while the reader leaves.
        cx.spawn_in(window, async move |_, cx| {
            // A pasted image is in the text only when its upload has finished.
            while editor.read_with(cx, |editor, _| editor.uploading()) {
                cx.background_executor().timer(Duration::from_millis(80)).await;
            }
            let text = editor.read_with(cx, |editor, cx| editor.text(cx));
            let open = page.read_with(cx, |page, _| {
                let editing = page.editing.as_ref().filter(|_| page.is_open(&editor))?;
                Some((editing.base == text, editing.version.clone()))
            });
            // Given up while an image was uploading.
            let Some((unchanged, version)) = open else {
                return false;
            };
            let at = (deck.clone(), slide);
            let result = if unchanged {
                // Saving marks the note as edited, and generation never overwrites it again: only save real changes.
                Ok(None)
            } else {
                let body = text.clone();
                net::send(async move { client.save_note(&course, &deck, slide, &body, version.as_deref()).await })
                    .await
                    .map(Some)
                    .map_err(|error| ("儲存失敗", error.to_string()))
            };
            page.update_in(cx, |page, window, cx| {
                if !page.is_open(&editor) {
                    // Given up meanwhile. What was written shows where nothing else is being edited; a new edit of this
                    // page finds out when it is saved.
                    return match result {
                        Ok(Some(Outcome::Saved { meta, version })) => {
                            if page.editing.is_none() && at == (page.deck_id.clone(), page.slide) {
                                page.saved(text, meta, version, window, cx);
                            }
                            true
                        }
                        Err((title, why)) => {
                            ui::notify_error(title, why, window, cx);
                            false
                        }
                        _ => false,
                    };
                }
                if let Some(editing) = &mut page.editing {
                    editing.saving = false;
                }
                cx.notify();
                match result {
                    Ok(None) => true,
                    Ok(Some(Outcome::Saved { meta, version })) => {
                        page.saved(text, meta, version, window, cx);
                        true
                    }
                    Ok(Some(Outcome::Conflict(current))) => {
                        page.ask_which(text, current, window, cx);
                        false
                    }
                    Err((title, why)) => {
                        ui::notify_error(title, why, window, cx);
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
        current: Option<SavedText<NoteMeta>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (page, editor) = (cx.entity(), self.editing.as_ref().map(|editing| editing.editor.clone()));
        let theirs = current.as_ref().map(|current| current.markdown.clone());
        conflict::ask(&ZH, mine.clone(), theirs, window, cx, move |choice, window, cx| {
            page.update(cx, |page, cx| {
                if editor.as_ref().is_some_and(|editor| page.is_open(editor)) {
                    page.settle(choice, &mine, current.clone(), window, cx);
                }
            });
        });
    }

    fn settle(
        &mut self,
        choice: Choice,
        mine: &str,
        current: Option<SavedText<NoteMeta>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let review = match &self.note {
            Some(Ok(note)) => note.review.clone(),
            _ => None,
        };
        let now = current.map_or_else(Note::missing, |SavedText { markdown, meta, version }| Note {
            markdown,
            meta,
            review,
            version,
        });
        let Some(editing) = &mut self.editing else { return };
        (editing.base, editing.version) = (now.markdown.clone(), now.version.clone());
        let editor = editing.editor.clone();
        self.note = Some(Ok(now.clone()));
        self.mark_slide(now.meta.status);
        self.show_note(cx);
        match choice {
            Choice::Mine => {
                self.keep_draft(window, cx);
                self.save(window, cx).detach();
            }
            Choice::Both => {
                let text = conflict::both(mine, &now.markdown, &ZH);
                editor.update(cx, |editor, cx| editor.set_text(text, window, cx));
                self.keep_draft(window, cx);
            }
            Choice::Theirs => {
                self.discard(cx);
                self.focus.focus(window, cx);
                let (page, slide, mine) = (cx.entity(), self.slide, mine.to_owned());
                conflict::offer_undo(ZH.replaced, ZH.take_back, true, window, cx, move |window, cx| {
                    page.update(cx, |page, cx| {
                        if page.slide != slide || page.editing.is_some() {
                            return ui::notify_error("沒有換回", "請先回到那一頁，並結束正在進行的編輯。", window, cx);
                        }
                        page.edit(window, cx);
                        if let Some(editing) = &page.editing {
                            let mine = mine.clone();
                            editing.editor.clone().update(cx, |editor, cx| editor.set_text(mine, window, cx));
                        }
                        page.keep_draft(window, cx);
                    });
                });
            }
        }
        cx.notify();
    }

    fn saved(
        &mut self,
        text: String,
        meta: NoteMeta,
        version: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let review = match &self.note {
            Some(Ok(note)) => note.review.clone(),
            _ => None,
        };
        let status = meta.status;
        self.note = Some(Ok(Note { markdown: text.clone(), meta, review, version: version.clone() }));
        if let Some(editing) = &mut self.editing {
            editing.saved_at = Some(clock::time_now());
            (editing.base, editing.version) = (text, version);
        }
        // What was typed while this was under way is still unsaved, now on top of the new version.
        self.keep_draft(window, cx);
        self.mark_slide(status);
        self.show_note(cx);
    }

    fn mark_slide(&mut self, status: Option<NoteStatus>) {
        let index = self.slide;
        if let Some(Ok(deck)) = &mut self.deck
            && let Some(slide) = deck.slides.iter_mut().find(|slide| slide.index == index)
        {
            slide.note = Some(marginalia_client::SlideNote { status });
        }
    }

    // ---- drawing --------------------------------------------------------------------------------------------------

    pub fn actions(&self, cx: &App) -> Vec<AnyElement> {
        let t = *tokens(cx);
        let now = settings(cx);
        let toggles = [
            ("pane-slides", now.show_slides, "投影片", IconName::PanelLeft),
            ("pane-notes", now.show_notes, "筆記", IconName::FileText),
            ("pane-agent", now.show_agent, "AI 助教", IconName::Sparkles),
        ];
        let group =
            div().flex().gap(px(2.)).mr_1().rounded(px(7.)).border_1().border_color(t.hairline).p(px(2.)).children(
                toggles.into_iter().map(|(id, open, label, icon)| {
                    ui::ghost(id, label)
                        .xsmall()
                        .icon(Icon::new(icon))
                        .selected(open)
                        .tooltip(format!("{}{label}", if open { "收起" } else { "打開" }))
                        .on_click(move |_, _, cx| {
                            configure(cx, |settings| {
                                match id {
                                    "pane-slides" => settings.show_slides = !open,
                                    "pane-notes" => settings.show_notes = !open,
                                    _ => settings.show_agent = !open,
                                }
                                // One of the two always stays.
                                if !settings.show_slides && !settings.show_notes {
                                    *(if id == "pane-slides" {
                                        &mut settings.show_notes
                                    } else {
                                        &mut settings.show_slides
                                    }) = true;
                                }
                            });
                        })
                }),
            );
        vec![group.into_any_element()]
    }

    /// The widths the panes get in this window: note, its limit, agent, its limit.
    fn widths(&self, window: &Window, cx: &App) -> (f32, f32, f32, f32) {
        let settings = settings(cx);
        let view = f32::from(window.viewport_size().width);
        let agent_max = (view - SLIDE_MIN - NOTE.0).clamp(AGENT.0, AGENT.1);
        let docked = settings.show_agent && view >= DOCKED;
        let agent = if docked { settings.agent_width.clamp(AGENT.0, agent_max) } else { 0. };
        let note_max = (view - agent - SLIDE_MIN).clamp(NOTE.0, NOTE.1);
        let wanted = if self.editing.is_some() { settings.edit_width } else { settings.note_width };
        (wanted.clamp(NOTE.0, note_max), note_max, agent, agent_max)
    }

    fn set_note_width(&mut self, width: f32, limit: f32, cx: &mut Context<Self>) {
        let width = width.clamp(NOTE.0, limit);
        let editing = self.editing.is_some();
        configure(cx, |settings| *(if editing { &mut settings.edit_width } else { &mut settings.note_width }) = width);
        cx.notify();
    }

    fn slides_pane(&mut self, slide: &Slide, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let t = *tokens(cx);
        let count = self.slides().len();
        let position = self.slides().iter().position(|other| other.index == slide.index).unwrap_or(0);
        let space = self.stage_space.size;
        let (fitted, spare) = Stage::fit(space, self.aspect());
        let below = spare >= BELOW;
        let said = self.transcript.as_ref().map_or(0, Vec::len);
        let measured = cx.weak_entity();
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .h_full()
            .bg(t.canvas)
            .child(
                div()
                    .flex()
                    .flex_shrink_0()
                    .items_center()
                    .gap_2()
                    .h(px(44.))
                    .px_3()
                    .border_b_1()
                    .border_color(t.hairline)
                    .child(
                        div()
                            .flex()
                            .flex_1()
                            .min_w_0()
                            .gap_1p5()
                            .font_px(13.)
                            .child(div().flex_shrink_0().quiet(cx).child(format!("第 {} 頁", slide.index)))
                            .child(div().min_w_0().truncate().medium().child(slide.title.clone())),
                    )
                    .when(space.width >= px(520.), |bar| {
                        bar.child(div().flex_shrink_0().font_px(12.).quiet(cx).child("拖曳框選投影片可以問助教"))
                    })
                    .child(
                        div()
                            .flex()
                            .flex_shrink_0()
                            .items_center()
                            .child(
                                ui::tool("previous", IconName::ChevronLeft, "上一頁（←）")
                                    .disabled(position == 0)
                                    .on_click(cx.listener(|page, _, window, cx| page.step(-1, window, cx))),
                            )
                            .child(
                                div()
                                    .min_w(px(48.))
                                    .text_center()
                                    .font_px(12.5)
                                    .quiet(cx)
                                    .child(format!("{} / {count}", position + 1)),
                            )
                            .child(
                                ui::tool("next", IconName::ChevronRight, "下一頁（→）")
                                    .disabled(position + 1 >= count)
                                    .on_click(cx.listener(|page, _, window, cx| page.step(1, window, cx))),
                            ),
                    ),
            )
            .child(
                div().flex_1().min_h_0().p_5().child(
                    div()
                        .size_full()
                        .flex()
                        .flex_col()
                        .items_center()
                        .when(!below, |column| column.justify_center())
                        .gap(px(GAP))
                        .on_prepaint(move |bounds, _, cx| {
                            let _ = measured.update(cx, |page, cx| {
                                if page.stage_space.size != bounds.size {
                                    page.stage_space = bounds;
                                    cx.notify();
                                }
                            });
                        })
                        .child(div().flex_shrink_0().w(fitted.width).h(fitted.height).child(self.stage.clone()))
                        .when(below, |column| {
                            column.child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .flex_1()
                                    .min_h_0()
                                    .w(fitted.width)
                                    .rounded(px(8.))
                                    .border_1()
                                    .border_color(t.hairline)
                                    .bg(t.background)
                                    .child(
                                        div()
                                            .flex()
                                            .flex_shrink_0()
                                            .items_center()
                                            .gap_2()
                                            .h(px(36.))
                                            .px_3()
                                            .border_b_1()
                                            .border_color(t.hairline)
                                            .font_px(12.5)
                                            .child(ui::icon(IconName::Captions).text_color(t.muted_foreground))
                                            .child(div().medium().child("老師這頁說了什麼"))
                                            .when(said > 0, |bar| {
                                                bar.child(div().quiet(cx).child(format!("{said} 段")))
                                            }),
                                    )
                                    .child(
                                        div()
                                            .id(("strip", slide.index))
                                            .flex_1()
                                            .min_h_0()
                                            .overflow_y_scroll()
                                            .on_scroll(cx.listener(Self::scrolled))
                                            .px_3()
                                            .child(self.strip.clone()),
                                    ),
                            )
                        }),
                ),
            )
            .child(self.filmstrip(slide.index, cx))
    }

    fn scrolled(&mut self, _: &gpui_kit::ScrollEvent, _: &mut Window, cx: &mut Context<Self>) {
        if self.ask.take().is_some() {
            cx.notify();
        }
    }

    fn filmstrip(&self, current: u32, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let t = *tokens(cx);
        let thumbs = self.slides().iter().map(|slide| {
            let index = slide.index;
            let active = index == current;
            let name = SharedString::from(format!("{index}. {}", slide.title));
            ui::pressable(
                ("thumb", u64::from(index)),
                format!("第 {index} 頁：{}", slide.title),
                cx,
                cx.listener(move |page, _, window, cx| {
                    page.turn_to(index, window, cx);
                }),
            )
            .aria_selected(active)
            .tooltip(move |window, cx| Tooltip::new(name.clone()).build(window, cx))
            .flex_shrink_0()
            .w(px(104.))
            .rounded(px(6.))
            .border_1()
            .border_color(gpui_kit::transparent_black())
            .p_1()
            .map(|thumb| if active { thumb.bg(t.brand_soft) } else { thumb.hover(|style| style.bg(t.muted)) })
            .child(
                div()
                    .h(px(54.))
                    .rounded(px(3.))
                    .border_1()
                    .border_color(if active { t.brand } else { t.hairline })
                    .bg(t.card)
                    .children(
                        slide
                            .thumb
                            .clone()
                            .map(|url| course_image(url).size_full().rounded(px(2.)).object_fit(ObjectFit::Cover)),
                    ),
            )
            .child(
                div()
                    .mt_1()
                    .flex()
                    .gap_1()
                    .px_0p5()
                    .font_px(11.5)
                    .child(
                        div()
                            .flex_shrink_0()
                            .when(active, |number| number.strong().text_color(t.brand))
                            .when(!active, |number| number.quiet(cx))
                            .child(index.to_string()),
                    )
                    .child(div().min_w_0().truncate().quiet(cx).child(slide.title.clone())),
            )
        });
        div().flex_shrink_0().border_t_1().border_color(t.hairline).bg(t.background).child(
            div().id("film").track_scroll(&self.film).flex().gap_2().overflow_x_scroll().px_3().py_2().children(thumbs),
        )
    }

    fn ranges(&self, ranges: &[Range], cx: &Context<Self>) -> impl IntoElement + use<> {
        let t = *tokens(cx);
        let titles: HashMap<&str, &str> = self
            .course
            .iter()
            .flat_map(|course| &course.videos)
            .map(|video| (video.id.as_str(), video.title.as_str()))
            .collect();
        div().mt_2p5().flex().flex_wrap().gap_1p5().children(ranges.iter().enumerate().map(|(index, range)| {
            let can_play = self.playable.contains(&range.video);
            let at = VideoTime { video: range.video.clone(), time: range.start };
            let times = format!("{}–{}", format_time(range.start), format_time(range.end));
            let title = titles.get(range.video.as_str()).map_or(range.video.clone(), |title| (*title).to_owned());
            let hint =
                if can_play { "播放老師講這一頁的片段" } else { "錄影檔不在這裡，只顯示時間" };
            let chip = if can_play {
                ui::pressable(("range", index), format!("播放 {times} {title}"), cx, move |_, window, cx| {
                    window.dispatch_action(Box::new(Play(at.clone())), cx);
                })
                .hover(|style| style.text_color(t.foreground).border_color(t.foreground.opacity(0.3)))
            } else {
                div().id(("range", index)).test_support()
            };
            chip.flex()
                .items_center()
                .gap_1p5()
                .h(px(24.))
                .rounded(px(5.))
                .border_1()
                .border_color(t.hairline)
                .bg(t.card)
                .px_2()
                .font_px(12.)
                .quiet(cx)
                .tooltip(move |window, cx| Tooltip::new(hint).build(window, cx))
                .child(Icon::new(if can_play { IconName::Play } else { IconName::Film }).size(px(12.)))
                .child(times)
                .child(div().max_w(px(112.)).truncate().child(title))
        }))
    }

    fn edit_bar(&self, editing: &Editing, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let t = *tokens(cx);
        let dirty = editing.editor.read(cx).text(cx) != self.saved_text();
        let uploading = editing.editor.read(cx).uploading();
        let state = match (editing.saving, uploading) {
            (true, true) => Some("等圖片上傳完成再儲存…"),
            (true, false) => Some("儲存中…"),
            (false, true) => Some("圖片上傳中…"),
            _ => None,
        };
        let state =
            div().flex().flex_1().min_w_0().items_center().gap_1p5().font_px(12.5).quiet(cx).map(|line| match state {
                Some(state) => line.child(Spinner::new().xsmall()).child(state),
                None if dirty => line.child(div().size(px(6.)).rounded_full().bg(t.warning)).child("有尚未儲存的修改"),
                None => match &editing.saved_at {
                    Some(at) => {
                        line.child(ui::icon(IconName::Check).text_color(t.success)).child(format!("已儲存 {at}"))
                    }
                    None => line.child("編輯中"),
                },
            });
        let shortcut = if cfg!(target_os = "macos") { "儲存（⌘S）" } else { "儲存（Ctrl+S）" };
        div()
            .mt_3()
            .h(px(40.))
            .flex()
            .items_center()
            .gap_2()
            .child(state)
            .child(
                ui::ghost("done", if dirty { "放棄修改" } else { "完成" })
                    .small()
                    .disabled(editing.saving)
                    .on_click(cx.listener(|page, _, window, cx| page.stop_editing(window, cx))),
            )
            .child(
                ui::primary("save", "儲存")
                    .small()
                    .tooltip(shortcut)
                    .disabled(editing.saving || !dirty)
                    .on_click(cx.listener(|page, _, window, cx| page.save(window, cx).detach())),
            )
    }

    fn tabs(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let t = *tokens(cx);
        let said = self.transcript.as_ref().map_or(0, Vec::len);
        let check = self.review.as_ref().filter(|review| !review.stale).map(Review::summary);
        let tabs = [(Tab::Note, "筆記"), (Tab::Transcript, "逐字稿"), (Tab::Checks, "筆記檢查")];
        div().mt_3().mb(px(-1.)).flex().gap_4().id("tabs").role(gpui_kit::Role::TabList).children(tabs.into_iter().map(
            |(tab, label)| {
                let active = self.tab == tab;
                let badge = match tab {
                    Tab::Transcript if said > 0 => Some(div().quiet(cx).child(said.to_string()).into_any_element()),
                    Tab::Checks => check.as_ref().map(|(fine, _, count)| {
                        if !*fine {
                            ui::tag(count.to_string(), t.warning, cx).h(px(18.)).into_any_element()
                        } else {
                            ui::icon(IconName::CircleCheck).text_color(t.success).into_any_element()
                        }
                    }),
                    _ => None,
                };
                div()
                    .id(label)
                    .role(gpui_kit::Role::Tab)
                    .aria_selected(active)
                    .tab_index(0)
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .h(px(36.))
                    .border_b_2()
                    .font_px(13.)
                    .border_color(if active { t.foreground } else { gpui_kit::transparent_black() })
                    .map(|item| {
                        if active {
                            item.medium()
                        } else {
                            item.quiet(cx).hover(|style| style.text_color(t.foreground))
                        }
                    })
                    .focus_visible(|style| style.border_color(t.ring))
                    .on_click(cx.listener(move |page, _, _, cx| {
                        page.tab = tab;
                        page.ask = None;
                        cx.notify();
                    }))
                    .child(label)
                    .children(badge)
            },
        ))
    }

    fn note_body(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = *tokens(cx);
        match self.tab {
            Tab::Transcript => return self.transcript_view.clone().into_any_element(),
            Tab::Checks => return self.checks.clone().into_any_element(),
            Tab::Note => {}
        }
        let note = match &self.note {
            None => return ui::loading("讀取筆記", cx),
            Some(Err(error)) => {
                return Empty::failed("讀不到這頁筆記", error.clone()).render(cx).into_any_element();
            }
            Some(Ok(note)) => note,
        };
        if note.markdown.trim().is_empty() {
            return Empty::new(IconName::FileText, "這頁還沒有筆記")
                .description("可以回課程頁產生筆記，或自己動手寫。")
                .action(
                    ui::outline("write", "開始寫")
                        .icon(Icon::new(IconName::Pencil))
                        .on_click(cx.listener(|page, _, window, cx| page.edit(window, cx))),
                )
                .render(cx)
                .into_any_element();
        }
        let summary = self.review.as_ref().filter(|review| !review.stale).map(|review| {
            let (fine, title, _) = review.summary();
            let warning = !fine;
            let label = format!("筆記檢查：{title}");
            ui::pressable(
                "check-summary",
                label.clone(),
                cx,
                cx.listener(|page, _, _, cx| {
                    page.tab = Tab::Checks;
                    cx.notify();
                }),
            )
            .mb_4()
            .flex()
            .items_center()
            .gap_2()
            .rounded(px(7.))
            .border_1()
            .border_color(if warning { t.warning.opacity(0.45) } else { t.hairline })
            .px_3()
            .py_2()
            .font_px(12.5)
            .when(!warning, |row| row.quiet(cx))
            .hover(|style| style.bg(t.muted))
            .child(if warning {
                ui::icon(IconName::CircleAlert).text_color(t.warning)
            } else {
                ui::icon(IconName::CircleCheck).text_color(t.success)
            })
            .child(div().flex_1().min_w_0().child(label))
            .child(ui::icon(IconName::ChevronRight))
        });
        div().children(summary).child(self.note_view.clone()).into_any_element()
    }

    fn notes_pane(&mut self, slide: &Slide, width: Option<f32>, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let t = *tokens(cx);
        let status = match &self.note {
            Some(Ok(note)) if !note.markdown.trim().is_empty() || self.editing.is_some() => {
                Some(note.meta.status.unwrap_or_default())
            }
            _ => None,
        };
        let tone = |status| -> Hsla {
            match status {
                NoteStatus::Generated => t.warning,
                NoteStatus::Reviewed => t.success,
                NoteStatus::Edited => t.brand,
                NoteStatus::Skipped => t.muted_foreground,
            }
        };
        let can_edit = matches!(self.note, Some(Ok(_))) && self.editing.is_none();
        let header = div().flex_shrink_0().border_b_1().border_color(t.hairline).px_5().pt_4().child(
            div()
                .flex()
                .items_start()
                .gap_3()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(div().font_px(12.).quiet(cx).child(format!("第 {} 頁", slide.index)))
                        .child(div().mt_0p5().font_px(17.).strong().child(slide.title.clone())),
                )
                .children(status.map(|status| {
                    let (label, hint) = status_text(status);
                    div()
                        .id("status")
                        .mt_1()
                        .tooltip(move |window, cx| Tooltip::new(hint).build(window, cx))
                        .child(ui::tag(label, tone(status), cx))
                }))
                .when(can_edit, |row| {
                    row.child(
                        ui::outline("edit", "編輯")
                            .small()
                            .icon(Icon::new(IconName::Pencil))
                            .on_click(cx.listener(|page, _, window, cx| page.edit(window, cx))),
                    )
                }),
        );
        let header = match &self.editing {
            Some(editing) => header.child(self.edit_bar(editing, cx)),
            None => header
                .when(!slide.ranges.is_empty(), |header| header.child(self.ranges(&slide.ranges, cx)))
                .child(self.tabs(cx)),
        };
        let body = match &self.editing {
            Some(editing) => editing.editor.clone().into_any_element(),
            None => div()
                .id(SharedString::from(format!("note-{}-{}", slide.index, self.tab as u8)))
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .on_scroll(cx.listener(Self::scrolled))
                .child(div().mx_auto().w_full().max_w(px(720.)).px_5().pt_5().pb(px(64.)).child(self.note_body(cx)))
                .into_any_element(),
        };
        div()
            .flex()
            .flex_col()
            .h_full()
            .min_w_0()
            .bg(t.background)
            .map(|pane| match width {
                Some(width) => pane.flex_shrink_0().w(px(width)),
                None => pane.flex_1(),
            })
            .child(header)
            .child(body)
    }

    fn ask_button(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let ask = self.ask.as_ref()?;
        let t = *tokens(cx);
        let button = ui::pressable(
            "ask",
            "問助教",
            cx,
            cx.listener(|page, _, window, cx| {
                if let Some(ask) = page.ask.take() {
                    let selection = Selection { text: ask.text, source: ask.source };
                    page.open_agent(window, cx).update(cx, |agent, cx| agent.ask_about(selection, window, cx));
                }
            }),
        )
        .occlude()
        .flex()
        .items_center()
        .gap_1p5()
        .h(px(32.))
        .rounded(px(7.))
        .border_1()
        .border_color(t.foreground)
        .bg(t.foreground)
        .text_color(t.background)
        .px_2p5()
        .font_px(12.5)
        .medium()
        .shadow_lg()
        .child(ui::icon(IconName::MessageCircleQuestionMark))
        .child("問助教");
        Some(
            deferred(
                anchored().position(ask.at - point(px(40.), px(48.))).snap_to_window_with_margin(px(8.)).child(button),
            )
            .with_priority(1),
        )
    }
}

/// The backend serves only files inside the course folder.
pub fn playable(video: &marginalia_client::Video) -> bool {
    video.source.as_ref().is_some_and(|source| !source.starts_with('/') && !source.split('/').any(|part| part == ".."))
}

/// The lines spoken while this page was on screen.
fn said(ranges: &[Range], lectures: &HashMap<String, Arc<Vec<Line>>>) -> Vec<Part> {
    let mut videos: Vec<&String> = Vec::new();
    for range in ranges {
        if !videos.contains(&&range.video) {
            videos.push(&range.video);
        }
    }
    let on_page = |video: &str, line: &Line| {
        ranges.iter().any(|range| range.video == video && line.end >= range.start && line.start <= range.end)
    };
    videos
        .into_iter()
        .filter_map(|video| Some((video, lectures.get(video)?)))
        .flat_map(|(video, lines)| {
            lines
                .iter()
                .filter(move |line| on_page(video, line))
                .map(|line| Part { video: video.clone(), line: line.clone() })
        })
        .collect()
}

async fn fetch_lectures(client: Client, course: String, videos: Vec<String>) -> Vec<(String, Vec<Line>, bool)> {
    let mut lectures = Vec::new();
    for video in videos {
        // One without a transcript has nothing to show; it may get one later.
        let transcript = client.transcript(&course, &video).await;
        let (lines, partial) =
            transcript.map_or((Vec::new(), true), |transcript| (transcript.segments, transcript.partial));
        lectures.push((video, lines, partial));
    }
    lectures
}

impl Render for ReaderPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = *tokens(cx);
        let page = div().key_context(CONTEXT).track_focus(&self.focus).relative().flex().flex_1().min_h_0().size_full();
        let slide = match &self.deck {
            None => return page.child(ui::loading("讀取投影片", cx)),
            Some(Err(error)) => {
                return page.child(Empty::failed("無法開啟這份投影片", error.clone()).render(cx));
            }
            Some(Ok(_)) => match self.current() {
                Some(slide) => slide.clone(),
                None => {
                    let empty = Empty::new(IconName::FileText, "這份投影片還沒轉出來");
                    return page
                        .child(empty.description("回到課程頁按「產生筆記」，會先把投影片轉成圖片。").render(cx));
                }
            },
        };
        let (show_slides, show_notes, show_agent) = {
            let settings = settings(cx);
            (settings.show_slides, settings.show_notes, settings.show_agent)
        };
        if show_agent && self.agent.is_none() {
            self.open_agent(window, cx);
        }
        let (note, note_max, agent, agent_max) = self.widths(window, cx);
        let docked = agent > 0.;
        let this = cx.entity();
        let page = page
            .on_action(cx.listener(|page, _: &PreviousSlide, window, cx| {
                if page.editing.is_none() {
                    page.step(-1, window, cx);
                }
            }))
            .on_action(cx.listener(|page, _: &NextSlide, window, cx| {
                if page.editing.is_none() {
                    page.step(1, window, cx);
                }
            }))
            // The editor handles this itself while it has the focus.
            .on_action(cx.listener(|page, _: &editor::Save, window, cx| page.save(window, cx).detach()))
            .on_action(cx.listener(|page, Play(at): &Play, window, cx| page.play(at.clone(), window, cx)))
            .on_drag_move(cx.listener(move |page, event: &DragMoveEvent<DragNotes>, _, cx| {
                let width = f32::from(event.bounds.right() - event.event.position.x) - agent;
                page.set_note_width(width, note_max, cx);
            }))
            .on_drag_move(cx.listener(move |_, event: &DragMoveEvent<DragAgent>, _, cx| {
                let width = f32::from(event.bounds.right() - event.event.position.x).clamp(AGENT.0, agent_max);
                configure(cx, |settings| settings.agent_width = width);
                cx.notify();
            }));
        let page = page.when(show_slides, |page| page.child(self.slides_pane(&slide, cx)));
        let page = page.when(show_slides && show_notes, |page| {
            page.child(ui::resize_handle("調整筆記欄寬度", DragNotes, cx, move |by, _, cx| {
                this.update(cx, |page, cx| {
                    let usual = if page.editing.is_some() { EDIT_WIDTH } else { NOTE.2 };
                    page.set_note_width(by.map_or(usual, |by| note + by), note_max, cx);
                });
            }))
        });
        let page = page.when(show_notes, |page| page.child(self.notes_pane(&slide, show_slides.then_some(note), cx)));
        let page = match self.agent.clone().filter(|_| show_agent) {
            Some(panel) if docked => page
                .child(ui::resize_handle("調整助教欄寬度", DragAgent, cx, move |by, _, cx| {
                    configure(cx, |settings| {
                        settings.agent_width = by.map_or(AGENT.2, |by| agent + by).clamp(AGENT.0, agent_max);
                    });
                }))
                .child(div().flex_shrink_0().h_full().w(px(agent)).child(panel)),
            Some(panel) => page.child(
                div()
                    .occlude()
                    .absolute()
                    .top_0()
                    .right_0()
                    .bottom_0()
                    .w(px(400.))
                    .border_l_1()
                    .border_color(t.border)
                    .shadow_lg()
                    .child(panel),
            ),
            None => page,
        };
        page.children(self.player.clone()).children(self.ask_button(cx))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_gets_only_what_was_said_on_it() {
        let line = |start: f64, end: f64| Line { start, end, text: format!("{start}") };
        let lectures = HashMap::from([
            ("a".to_owned(), Arc::new(vec![line(0., 5.), line(5., 9.), line(20., 25.)])),
            ("b".to_owned(), Arc::new(vec![line(0., 100.)])),
        ]);
        let range = |video: &str, start: f64, end: f64| Range { video: video.into(), start, end };
        let starts = |ranges: &[Range]| {
            said(ranges, &lectures).iter().map(|part| (part.video.clone(), part.line.start)).collect::<Vec<_>>()
        };
        assert_eq!(starts(&[range("a", 6., 21.)]), [("a".to_owned(), 5.), ("a".to_owned(), 20.)]);
        // Two visits of the same page do not repeat lines.
        assert_eq!(starts(&[range("a", 0., 1.), range("a", 2., 3.)]), [("a".to_owned(), 0.)]);
        assert_eq!(starts(&[range("missing", 0., 1.)]), []);
    }

    #[test]
    fn only_videos_inside_the_course_play() {
        let video =
            |source: Option<&str>| marginalia_client::Video { source: source.map(Into::into), ..Default::default() };
        assert!(playable(&video(Some("materials/a.mp4"))));
        for source in [None, Some("/etc/passwd"), Some("../b.mp4"), Some("a/../../b.mp4")] {
            assert!(!playable(&video(source)));
        }
    }
}
