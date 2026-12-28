//! Recordings are independent of courses until publication. One page keeps the preview,
//! the in-progress recording and the report edits separate.

mod capture;
mod history;
mod speakers;
mod voices;

use std::{collections::HashMap, path::PathBuf, time::Duration};

use anyhow::Result;
use gpui_kit::{
    App, AppContext as _, Context, Entity, FocusHandle, Focusable as _, IntoElement, KeyDownEvent, ParentElement as _,
    PathPromptOptions, Render, SharedString, Styled as _, Subscription, Task, Window,
    assets::IconName,
    component::{
        Disableable as _, Sizable as _,
        button::Button,
        input::{Input, InputEvent, InputState},
        menu::{DropdownMenu as _, PopupMenuItem},
    },
    div,
    prelude::*,
    px, relative,
};

use marginalia_capture::{Active, Pending, Preview, Queue, Source};
use marginalia_client::{Client, Course, Recording, RecordingState, Recordings, Report, VoiceSample, Voiceprint};
use marginalia_core::time::format_time;

use crate::{
    clock, net,
    player::PlayerView,
    session::{Working, client, session},
    shell::{self, Crumb, Route},
    theme::tokens,
    ui::{self, Empty, Look as _},
};

pub(crate) fn queue_path(cx: &App) -> PathBuf {
    let session = session(cx).read(cx);
    let folder = marginalia_core::review::note_digest(&format!("recordings|{}|", session.folder()));
    session.paths.data.join(format!("recordings-{folder}"))
}

pub(super) fn queue(cx: &App) -> Queue {
    Queue::new(&queue_path(cx))
}

mod recovery;
pub(super) use recovery::Recovery;

pub fn button(course: Option<String>) -> Button {
    ui::outline("record", "錄製")
        .icon(IconName::Mic)
        .on_click(move |_, window, cx| shell::go(Route::Recording(course.clone()), window, cx))
}

#[derive(Default)]
struct Library {
    courses: Vec<Course>,
    recordings: Recordings,
    profiles: Vec<Voiceprint>,
    pending: Vec<Pending>,
}

impl Library {
    async fn load(client: Client, queue: Queue) -> Result<Self> {
        let (courses, recordings, profiles) =
            tokio::try_join!(client.courses(), client.recordings(), client.voiceprints())?;
        Ok(Self { courses, recordings, profiles, pending: queue.pending()? })
    }

    fn course(&self, id: &str) -> String {
        self.courses.iter().find(|c| c.id == id).map_or_else(|| id.to_string(), |c| c.title.clone())
    }
}

/// What the page is opened for.
pub enum Showing {
    /// To record into this course, or into a new one.
    Recorder(Option<String>),
    Result(String),
    Voiceprints,
}

enum View {
    Record,
    /// The recording with this id is being read.
    Opening(String),
    /// Why it could not be read, and the recording when only its result is missing.
    Unread(String, String, Option<Box<Recording>>),
    /// Being worked on, or it ended without a result.
    Progress(Box<Recording>),
    Result(Box<Recording>, Report),
    Voices,
}

impl View {
    /// The recording the page is about.
    fn recording(&self) -> Option<&str> {
        match self {
            Self::Opening(id) | Self::Unread(id, ..) => Some(id),
            Self::Progress(record) | Self::Result(record, _) => Some(&record.id),
            Self::Record | Self::Voices => None,
        }
    }
}

enum Change {
    Refresh(String),
    /// What is recorded is safe: show what becomes of it.
    Kept(String),
    /// The recording itself changed: read it again.
    Reopen(String, String),
    Report(Box<Recording>, Report, &'static str),
    Samples(String, Vec<VoiceSample>),
    Saved(PathBuf),
}

enum Form {
    Move { title: Entity<InputState>, course: String, course_name: Entity<InputState>, _changes: [Subscription; 2] },
    Speaker(speakers::Edit),
}

/// A person in the voice library as they are being edited.
struct Profile {
    name: Entity<InputState>,
    into: Option<String>,
    _changes: Subscription,
}

pub struct RecordingPage {
    focus: FocusHandle,
    queue: Queue,
    library: Library,
    /// The library was read at least once, or why it was not the last time.
    loaded: bool,
    failed: Option<String>,
    view: View,
    profiles: HashMap<String, Profile>,
    /// The names the inputs started from.
    profile_names: HashMap<String, String>,
    form: Option<Form>,
    title: Entity<InputState>,
    course: Option<String>,
    video: bool,
    sources: Vec<Source>,
    selected: Option<usize>,
    listing: Option<Task<()>>,
    preview: Option<Preview>,
    picture: Option<capture::Picture>,
    active: Option<Active>,
    working: Option<Working>,
    quit_after_save: bool,
    status: capture::CaptureStatus,
    filter: Option<String>,
    /// Lines of the transcript on the page.
    shown: usize,
    samples: Option<(String, Vec<VoiceSample>)>,
    player: Option<(Entity<PlayerView>, Subscription)>,
    loading: Option<Task<()>>,
    looking: Option<Task<()>>,
    request: Option<Task<()>>,
    timer: Option<Task<()>>,
    _jobs: Subscription,
}

/// For the name of the next recording.
fn name_field(window: &mut Window, cx: &mut App) -> Entity<InputState> {
    let name = limited("", 120, window, cx);
    name.update(cx, |name, cx| name.set_placeholder("留空會用錄製日期與時間", window, cx));
    name
}

fn limited(value: &str, most: usize, window: &mut Window, cx: &mut App) -> Entity<InputState> {
    let state = |window: &mut Window, cx: &mut Context<InputState>| {
        InputState::new(window, cx)
            .default_value(value.to_owned())
            .validate(move |text, _| text.chars().count() <= most)
    };
    cx.new(|cx| state(window, cx))
}

fn row() -> gpui_kit::Div {
    div().flex().flex_wrap().items_center().gap_2()
}
fn heading(text: impl Into<SharedString>) -> gpui_kit::Div {
    div().font_px(17.).strong().child(text.into())
}
fn hint(text: impl Into<SharedString>, cx: &App) -> gpui_kit::Div {
    div().font_px(13.).quiet(cx).child(text.into())
}
fn date(iso: &str) -> String {
    clock::date_time(iso).unwrap_or_else(|| iso.into())
}

fn choices(
    id: impl Into<gpui_kit::ElementId>,
    placeholder: &str,
    options: Vec<(String, String)>,
    selected: Option<&str>,
    cx: &Context<RecordingPage>,
    pick: impl Fn(&mut RecordingPage, String, &mut Window, &mut Context<RecordingPage>) + 'static,
) -> gpui_kit::AnyElement {
    let current = options.iter().position(|(key, _)| Some(key.as_str()) == selected);
    let label = current.map_or_else(|| placeholder.to_string(), |i| options[i].1.clone());
    let page = cx.entity().downgrade();
    let pick = std::rc::Rc::new(pick);
    ui::outline(id, short(&label))
        .icon(IconName::ChevronDown)
        .dropdown_menu(move |menu, _, _| {
            options.iter().enumerate().fold(menu, |menu, (i, (key, text))| {
                let (page, key, pick) = (page.clone(), key.clone(), pick.clone());
                menu.item(PopupMenuItem::new(short(text)).checked(current == Some(i)).on_click(move |_, window, cx| {
                    let _ = page.update(cx, |page, cx| {
                        if !page.busy() {
                            pick(page, key.clone(), window, cx);
                            cx.notify();
                        }
                    });
                }))
            })
        })
        .into_any_element()
}

fn short(title: &str) -> String {
    if title.chars().count() <= 32 {
        title.to_string()
    } else {
        format!("{}…", title.chars().take(31).collect::<String>())
    }
}

pub(super) fn message(error: &anyhow::Error) -> String {
    error
        .downcast_ref::<marginalia_client::Error>()
        .map_or_else(|| "請檢查磁碟空間、檔案和 FFmpeg。本機分段仍可從錄製紀錄復原。".into(), ToString::to_string)
}

impl RecordingPage {
    pub fn new(showing: Showing, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let queue = queue(cx);
        let (view, course) = match showing {
            Showing::Recorder(course) => (View::Record, course),
            Showing::Result(id) => (View::Opening(id), None),
            Showing::Voiceprints => (View::Voices, None),
        };
        // How far the work on a recording is.
        let jobs = cx.observe(&session(cx), |_, _, cx| cx.notify());
        let mut page = Self {
            focus: cx.focus_handle(),
            queue,
            library: Library::default(),
            loaded: false,
            failed: None,
            view,
            profiles: HashMap::new(),
            profile_names: HashMap::new(),
            form: None,
            title: name_field(window, cx),
            course,
            video: false,
            sources: Vec::new(),
            selected: None,
            listing: None,
            preview: None,
            picture: None,
            active: None,
            working: None,
            quit_after_save: false,
            status: capture::CaptureStatus::Recording,
            filter: None,
            shown: speakers::LINES,
            samples: None,
            player: None,
            loading: None,
            looking: None,
            request: None,
            timer: None,
            _jobs: jobs,
        };
        cx.on_release(|page, cx| page.drop_preview_picture(cx)).detach();
        page.reload(window, cx);
        page.look(window, cx);
        page.timer = Some(cx.spawn_in(window, async move |this, cx| {
            let mut n = 0u8;
            loop {
                cx.background_executor().timer(Duration::from_millis(125)).await;
                n = (n + 1) % 24;
                if this
                    .update_in(cx, |page, window, cx| {
                        if page.active.is_some() || page.preview.is_some() || page.picture.is_some() {
                            page.poll(window, cx);
                        }
                        if n == 0
                            && !page.busy()
                            && page.loading.is_none()
                            && matches!(page.view, View::Record)
                            && page
                                .library
                                .recordings
                                .items
                                .iter()
                                .any(|r| matches!(r.state, RecordingState::Processing | RecordingState::Recording))
                        {
                            page.reload(window, cx);
                        }
                        if n == 0
                            && page.looking.is_none()
                            && matches!(&page.view, View::Progress(r) if r.state == RecordingState::Processing)
                        {
                            page.look(window, cx);
                        }
                    })
                    .is_err()
                {
                    break;
                }
            }
        }));
        page
    }

    pub fn busy(&self) -> bool {
        self.working.is_some()
    }
    pub fn recording(&self) -> bool {
        self.active.is_some()
    }

    fn reload(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(client) = client(cx) else { return };
        self.loading =
            Some(net::load(window, cx, Library::load(client, self.queue.clone()), |page, res, window, cx| {
                page.loading = None;
                match res {
                    Ok(lib) => {
                        if page.course.as_ref().is_some_and(|id| !lib.courses.iter().any(|c| c.id == *id)) {
                            page.course = None;
                        }
                        page.library = lib;
                        page.loaded = true;
                        page.failed = None;
                        page.keep_profiles(window, cx);
                    }
                    Err(e) => page.failed = Some(message(&e)),
                }
            }));
    }

    /// Reads the recording the page is about, and what was made of it.
    fn look(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(client), Some(id)) = (client(cx), self.view.recording().map(str::to_owned)) else { return };
        let of = id.clone();
        let work = async move {
            let record = client.recording(&id).await.map_err(|error| (error, None))?;
            let report = match record.state {
                RecordingState::Ready => match client.report(&id).await {
                    Ok(report) => Some(report),
                    Err(error) => return Err((error, Some(Box::new(record)))),
                },
                _ => None,
            };
            Ok((record, report))
        };
        self.looking = Some(net::load(window, cx, work, move |page, found, _, cx| {
            page.looking = None;
            page.view = match found {
                Ok((record, Some(report))) => {
                    page.take_captions(&report, cx);
                    View::Result(Box::new(record), report)
                }
                Ok((record, None)) => View::Progress(Box::new(record)),
                Err((error, record)) => View::Unread(of, error.to_string(), record),
            };
        }));
    }

    fn take_captions(&self, report: &Report, cx: &mut Context<Self>) {
        if let Some((player, _)) = &self.player {
            player.update(cx, |view, cx| view.set_captions(speakers::captions(report), cx));
        }
    }

    pub fn crumbs(&self) -> Vec<Crumb> {
        let here = |label: &'static str| Crumb { label: label.into(), to: None };
        let recordings = Crumb { label: "錄製".into(), to: Some(Route::Recording(None)) };
        match self.view {
            View::Record => vec![here("錄製")],
            View::Voices => vec![recordings, here("聲紋庫")],
            _ => vec![recordings, here("錄製結果")],
        }
    }

    pub fn actions(&self) -> Vec<gpui_kit::AnyElement> {
        if matches!(self.view, View::Voices) {
            return Vec::new();
        }
        let button = ui::outline("voices", "聲紋庫").small().icon(IconName::CircleUser);
        vec![button.on_click(|_, window, cx| shell::go(Route::Voiceprints, window, cx)).into_any_element()]
    }

    fn end_work(&mut self, cx: &mut Context<Self>) {
        if let Some(work) = self.working.take() {
            work.finish(cx);
        }
    }

    /// Serialize changes that return a whole new report. Never replay an enrollment.
    fn submit(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        work: impl Future<Output = Result<Change>> + Send + 'static,
    ) {
        if self.busy() {
            return;
        }
        self.working = Some(Working::start("錄製紀錄的變更", cx));
        self.request = Some(net::load(window, cx, work, |page, result, window, cx| {
            page.end_work(cx);
            if page.form.is_some() && !matches!(&result, Err(_) | Ok(Change::Saved(_))) {
                page.close_form(window, cx);
            }
            match result {
                Ok(Change::Refresh(text)) => {
                    page.samples = None;
                    page.reload(window, cx);
                    ui::notify_done(text, window, cx);
                }
                Ok(Change::Kept(id)) => {
                    page.reload(window, cx);
                    shell::go_on(&cx.entity(), Route::Result(id), window, cx);
                }
                Ok(Change::Reopen(id, text)) => {
                    if !matches!(&page.view, View::Result(..)) {
                        page.view = View::Opening(id);
                    }
                    page.look(window, cx);
                    page.reload(window, cx);
                    if !text.is_empty() {
                        ui::notify_done(text, window, cx);
                    }
                }
                Ok(Change::Report(record, report, text)) => {
                    page.take_captions(&report, cx);
                    page.view = View::Result(record, report);
                    page.reload(window, cx);
                    if !text.is_empty() {
                        ui::notify_done(text, window, cx);
                    }
                }
                Ok(Change::Samples(id, samples)) => page.samples = Some((id, samples)),
                Ok(Change::Saved(path)) => ui::notify_done(format!("已儲存至 {}", path.display()), window, cx),
                Err(error) => {
                    ui::notify_error("操作沒有完成", message(&error), window, cx);
                    // Consent does not carry over to another try.
                    if let Some(Form::Speaker(edit)) = &mut page.form {
                        edit.enroll = false;
                    }
                    page.samples = None;
                    page.reload(window, cx);
                }
            }
        }));
        cx.notify();
    }

    fn cancel(&self, cx: &Context<Self>) -> Button {
        ui::ghost("cancel-edit", "取消").disabled(self.busy()).on_click(cx.listener(|page, _, window, cx| {
            page.close_form(window, cx);
        }))
    }

    fn close_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.form = None;
        self.focus.focus(window, cx);
        cx.notify();
    }

    /// Redraws the form as this field changes; Enter saves it.
    fn form_field(&self, input: &Entity<InputState>, window: &mut Window, cx: &mut Context<Self>) -> Subscription {
        cx.subscribe_in(input, window, |page, _, event, window, cx| match event {
            InputEvent::Change => cx.notify(),
            InputEvent::PressEnter { .. } => page.save_form(window, cx),
            _ => {}
        })
    }

    fn save_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match (&self.form, &self.view) {
            (Some(Form::Speaker(_)), _) => self.save_speaker(window, cx),
            (Some(Form::Move { .. }), View::Result(record, _)) => {
                let record = record.clone();
                self.apply_move(&record, window, cx);
            }
            _ => {}
        }
    }
}

impl RecordingPage {
    /// The heading of a recording, with what can be done to it.
    fn title_row(&self, record: &Recording, cx: &Context<Self>) -> gpui_kit::Div {
        let (edit, course) = (record.clone(), Route::Course(record.course.clone()));
        row()
            .child(div().flex_1().min_w(px(200.)).font_px(24.).strong().child(record.title.clone()))
            .when(matches!(self.view, View::Result(..)) && self.form.is_none(), |bar| {
                bar.child(
                    ui::outline("move", "改名或移動")
                        .icon(IconName::Pencil)
                        .disabled(self.busy() || !self.loaded)
                        .on_click(cx.listener(move |page, _, window, cx| page.ask_to_move(&edit, window, cx))),
                )
            })
            .child(
                ui::primary("go-to-course", "前往課程")
                    .on_click(move |_, window, cx| shell::go(course.clone(), window, cx)),
            )
    }

    fn progress(&self, record: &Recording, cx: &Context<Self>) -> gpui_kit::Div {
        let shared = session(cx);
        let job = record.job.as_ref().and_then(|id| shared.read(cx).jobs.get(id));
        match record.state {
            RecordingState::Failed => {
                let why = job.and_then(|job| job.error.clone());
                let (id, url) = (record.id.clone(), record.media_url.clone());
                let again = ui::primary("process-again", "重新處理").disabled(self.busy()).on_click(cx.listener({
                    let id = id.clone();
                    move |page, _, window, cx| {
                        let Some(client) = client(cx) else { return };
                        let id = id.clone();
                        page.submit(window, cx, async move {
                            client.process_again(&id).await?;
                            Ok(Change::Reopen(id, String::new()))
                        });
                    }
                }));
                let download =
                    url.map(|url| {
                        ui::outline("download-failed", "下載原始錄製").disabled(self.busy()).on_click(cx.listener(
                            move |page, _, window, cx| page.save_file(id.clone(), Some(url.clone()), window, cx),
                        ))
                    });
                Empty::failed("這次錄製沒有處理完", why.unwrap_or_else(|| "處理中斷，錄製檔已保留。".into()))
                    .action(row().justify_center().child(again).children(download))
                    .render(cx)
            }
            RecordingState::Recording => {
                div().flex().flex_col().items_start().gap_4().child("這次錄製還沒有結束，或中途中斷了。").child(
                    ui::primary("to-recordings", "前往錄製紀錄復原")
                        .on_click(|_, window, cx| shell::go(Route::Recording(None), window, cx)),
                )
            }
            _ => div()
                .flex()
                .flex_col()
                .gap_3()
                .child(
                    job.map(|job| job.message.clone())
                        .filter(|text| !text.is_empty())
                        .map_or_else(|| SharedString::from("正在準備錄製檔"), SharedString::from),
                )
                .child(crate::jobs::bar("處理進度", job.map_or(0., |job| job.progress), cx))
                .child("可以先離開，處理完會在錄製紀錄裡。"),
        }
    }
}

impl Render for RecordingPage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let title = |text: &'static str| div().font_px(24.).strong().child(text);
        let (scroller, body) = match &self.view {
            View::Record => (
                "recordings",
                div()
                    .flex()
                    .flex_col()
                    .gap_6()
                    .child(title(if self.recording() { "錄製中" } else { "新增錄製" }))
                    .child(self.setup(cx))
                    .when(!self.recording(), |view| view.child(self.history(cx))),
            ),
            View::Voices => ("profiles", div().child(title("聲紋庫")).child(self.voices(cx))),
            View::Opening(_) => ("report", div().child(ui::loading("讀取中", cx))),
            View::Unread(id, why, record) => {
                let (page, id) = (cx.entity(), id.clone());
                let again = ui::retry("retry-result", move |window, cx| {
                    page.update(cx, |page, cx| {
                        page.view = View::Opening(id.clone());
                        page.look(window, cx);
                        cx.notify();
                    })
                });
                let failed = Empty::failed("讀不到這次錄製", why.clone()).action(again).render(cx);
                ("report", div().children(record.as_ref().map(|record| self.title_row(record, cx))).child(failed))
            }
            View::Progress(record) => {
                let page = div().flex().flex_col().gap_6();
                ("report", page.child(self.title_row(record, cx)).child(self.progress(record, cx)))
            }
            View::Result(record, report) => {
                let page = div().flex().flex_col().gap_4();
                let page = page.child(self.title_row(record, cx)).children(self.move_form(record, cx));
                ("report", page.child(self.report(record, report, cx)))
            }
        };
        div()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|page, key: &KeyDownEvent, window, cx| {
                if key.keystroke.key == "escape" && page.form.is_some() && !page.busy() {
                    page.close_form(window, cx);
                }
            }))
            .relative()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .font_px(14.)
            .child(
                div()
                    .id(scroller)
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(div().w_full().max_w(px(1000.)).mx_auto().px_6().py_8().child(body)),
            )
            .children(self.player.as_ref().map(|(player, _)| player.clone()))
    }
}
