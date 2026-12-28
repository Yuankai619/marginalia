//! Recordings are independent of courses until publication. One page keeps the preview,
//! the in-progress recording and the report edits separate.

mod capture;
mod history;
mod speakers;
mod voices;

use std::{path::PathBuf, time::Duration};

use anyhow::Result;
use gpui_kit::{
    App, AppContext as _, Context, Entity, FocusHandle, IntoElement, ParentElement as _, PathPromptOptions, Render,
    SharedString, Styled as _, Subscription, Task, Window,
    assets::IconName,
    component::{
        Disableable as _, Sizable as _,
        button::Button,
        input::{Input, InputState},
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
    shell::{self, Route},
    theme::tokens,
    ui::{self, Look as _},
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

enum View {
    Record,
    Result(Box<Recording>, Report),
    Voices,
}

enum Change {
    Refresh(&'static str),
    Report(Box<Recording>, Report, &'static str),
    Samples(String, Vec<VoiceSample>),
    Saved(PathBuf),
}

enum Form {
    Move { id: String, title: Entity<InputState>, course: String },
    Speaker(speakers::Edit),
    Name { id: String, name: Entity<InputState> },
    Merge { id: String, into: Option<String> },
}

pub struct RecordingPage {
    focus: FocusHandle,
    queue: Queue,
    library: Library,
    view: View,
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
    page: usize,
    samples: Option<(String, Vec<VoiceSample>)>,
    player: Option<(Entity<PlayerView>, Subscription)>,
    loading: Option<Task<()>>,
    request: Option<Task<()>>,
    timer: Option<Task<()>>,
}

fn field(value: &str, hint: &'static str, window: &mut Window, cx: &mut App) -> Entity<InputState> {
    cx.new(|cx| InputState::new(window, cx).placeholder(hint).default_value(value.to_owned()))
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
    id: &'static str,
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
    pub fn new(course: Option<String>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let queue = queue(cx);
        let mut page = Self {
            focus: cx.focus_handle(),
            queue,
            library: Library::default(),
            view: View::Record,
            form: None,
            title: field("", "留白使用開始時間", window, cx),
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
            page: 0,
            samples: None,
            player: None,
            loading: None,
            request: None,
            timer: None,
        };
        cx.on_release(|page, cx| page.drop_preview_picture(cx)).detach();
        page.reload(window, cx);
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
                    }
                    Err(e) => ui::notify_error("無法讀取錄製紀錄", message(&e), window, cx),
                }
            }));
    }

    fn show(&mut self, view: View, window: &mut Window, cx: &mut Context<Self>) {
        self.focus.focus(window, cx);
        self.preview = None;
        self.form = None;
        self.player = None;
        self.samples = None;
        self.filter = None;
        self.page = 0;
        self.view = view;
        cx.notify();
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
            if page.form.is_some() {
                page.focus.focus(window, cx);
            }
            match result {
                Ok(Change::Refresh(text)) => {
                    page.form = None;
                    page.samples = None;
                    page.reload(window, cx);
                    ui::notify_done(text, window, cx);
                }
                Ok(Change::Report(record, report, text)) => {
                    if matches!(&page.view, View::Result(r, _) if r.id == record.id) {
                        if let Some((player, _)) = &page.player {
                            player.update(cx, |view, cx| view.set_captions(speakers::captions(&report), cx));
                        }
                        page.view = View::Result(record, report);
                        page.form = None;
                    } else {
                        page.show(View::Result(record, report), window, cx);
                    }
                    page.reload(window, cx);
                    if !text.is_empty() {
                        ui::notify_done(text, window, cx);
                    }
                }
                Ok(Change::Samples(id, samples)) => {
                    page.form = None;
                    page.samples = Some((id, samples));
                }
                Ok(Change::Saved(path)) => ui::notify_done(format!("已儲存至 {}", path.display()), window, cx),
                Err(error) => {
                    ui::notify_error("操作沒有完成", message(&error), window, cx);
                    page.form = None;
                    page.reload(window, cx);
                    if error.downcast_ref::<marginalia_client::Error>().and_then(|e| e.status()) == Some(409)
                        && let View::Result(record, _) = &page.view
                    {
                        let record = record.clone();
                        page.show(View::Record, window, cx);
                        page.open_report(*record, window, cx);
                    }
                }
            }
        }));
        cx.notify();
    }

    fn cancel(&self, cx: &Context<Self>) -> Button {
        ui::ghost("cancel-edit", "取消").disabled(self.busy()).on_click(cx.listener(|page, _, window, cx| {
            page.form = None;
            page.focus.focus(window, cx);
            cx.notify();
        }))
    }
}

impl Render for RecordingPage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let home = matches!(self.view, View::Record);
        let library = matches!(self.view, View::Voices);
        let title = match &self.view {
            View::Record => "錄製".to_string(),
            View::Result(record, _) => record.title.clone(),
            View::Voices => "聲紋庫".to_string(),
        };
        let top = row()
            .child(div().flex_1().min_w_0().truncate().font_px(26.).strong().child(title))
            .when(!home, |bar| {
                bar.child(ui::outline("history", "回到錄製紀錄").disabled(self.busy()).on_click(cx.listener(
                    |page, _, window, cx| {
                        page.show(View::Record, window, cx);
                        page.reload(window, cx);
                    },
                )))
            })
            .when(!library && !self.recording(), |bar| {
                bar.child(ui::outline("voices", "聲紋庫").disabled(self.busy()).on_click(cx.listener(
                    |page, _, window, cx| {
                        page.show(View::Voices, window, cx);
                        page.reload(window, cx);
                    },
                )))
            });
        let body = match &self.view {
            View::Record => div()
                .flex()
                .flex_col()
                .gap_6()
                .child(self.setup(cx))
                .when(!self.recording(), |view| view.child(self.history(cx))),
            View::Result(record, report) => self.report(record, report, cx),
            View::Voices => self.voices(cx),
        };
        let scroller = if home {
            "recordings"
        } else if library {
            "profiles"
        } else {
            "report"
        };
        div()
            .track_focus(&self.focus)
            .relative()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .font_px(14.)
            .child(
                div().id(scroller).flex_1().min_h_0().overflow_y_scroll().child(
                    div()
                        .w_full()
                        .max_w(px(1000.))
                        .mx_auto()
                        .px_6()
                        .py_8()
                        .flex()
                        .flex_col()
                        .gap_5()
                        .child(top)
                        .child(body),
                ),
            )
            .children(self.player.as_ref().map(|(player, _)| player.clone()))
    }
}
