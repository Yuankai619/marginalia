//! The window: top bar, the current page, and everything that belongs to no single page (backend status, quitting).

use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Decorations, Entity, FocusHandle, Global, IntoElement,
    ParentElement as _, Render, SharedString, Styled as _, Subscription, Task, WeakEntity, Window,
    assets::IconName,
    component::{Sizable as _, TitleBar, WindowExt as _, notification::Notification},
    div,
    prelude::*,
    px,
};

use marginalia_update::install::Instead;

use crate::{
    GoBack, Quit, ToggleTheme, images, net,
    pages::{
        course::CoursePage,
        courses::CoursesPage,
        exam::{ExamPage, Tab},
        reader::ReaderPage,
        recording::{RecordingPage, Showing},
        recordings,
        settings::SettingsPage,
    },
    session::{self, State, session},
    settings::Appearance,
    theme::{self, tokens},
    ui::{self, Empty, Look as _},
    updates::{self, updates},
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Route {
    Courses,
    Settings,
    Course(String),
    Recording(Option<String>),
    /// What became of a recording, by its id.
    Result(String),
    Voiceprints,
    Reader {
        course: String,
        deck: String,
        slide: u32,
    },
    /// Without a tab: the handout, or the setup while there is none.
    Exam {
        course: String,
        exam: String,
        tab: Option<Tab>,
    },
}

impl Route {
    /// `<course>`, `<course>/<deck>/<slide>` or `<course>/exam/<exam>[/<tab>]`; for opening the app at a page while working on it.
    fn parse(open: &str) -> Self {
        match open.split('/').collect::<Vec<_>>()[..] {
            ["recording"] => Self::Recording(None),
            ["recording", id] => Self::Result(id.into()),
            ["voiceprints"] => Self::Voiceprints,
            ["settings"] => Self::Settings,
            [course, "exam", exam, ref tab @ ..] => Self::Exam {
                course: course.into(),
                exam: exam.into(),
                tab: tab.first().and_then(|tab| Tab::parse(tab)),
            },
            [course, deck, slide] => {
                Self::Reader { course: course.into(), deck: deck.into(), slide: slide.parse().unwrap_or(1) }
            }
            [course, ..] => Self::Course(course.into()),
            [] => Self::Courses,
        }
    }

    /// Where the back button goes when there is no history, as after a restart.
    fn parent(&self) -> Option<Self> {
        match self {
            Self::Courses => None,
            Self::Recording(course) => Some(course.clone().map_or(Self::Courses, Self::Course)),
            Self::Result(_) | Self::Voiceprints => Some(Self::Recording(None)),
            Self::Course(_) | Self::Settings => Some(Self::Courses),
            Self::Reader { course, .. } | Self::Exam { course, .. } => Some(Self::Course(course.clone())),
        }
    }
}

#[derive(Clone)]
enum Page {
    Courses(Entity<CoursesPage>),
    Settings(Entity<SettingsPage>),
    Course(Entity<CoursePage>),
    Recording(Entity<RecordingPage>),
    Reader(Entity<ReaderPage>),
    Exam(Entity<ExamPage>),
}

pub struct Crumb {
    pub label: SharedString,
    pub to: Option<Route>,
}

impl Page {
    fn open(route: &Route, window: &mut Window, cx: &mut App) -> Self {
        match route {
            Route::Courses => Self::Courses(cx.new(|cx| CoursesPage::new(window, cx))),
            Route::Recording(course) => {
                Self::Recording(cx.new(|cx| RecordingPage::new(Showing::Recorder(course.clone()), window, cx)))
            }
            Route::Result(id) => {
                Self::Recording(cx.new(|cx| RecordingPage::new(Showing::Result(id.clone()), window, cx)))
            }
            Route::Voiceprints => Self::Recording(cx.new(|cx| RecordingPage::new(Showing::Voiceprints, window, cx))),
            Route::Settings => Self::Settings(cx.new(|cx| SettingsPage::new(window, cx))),
            Route::Course(course) => Self::Course(cx.new(|cx| CoursePage::new(course.clone(), window, cx))),
            Route::Reader { course, deck, slide } => {
                Self::Reader(cx.new(|cx| ReaderPage::new(course.clone(), deck.clone(), *slide, window, cx)))
            }
            Route::Exam { course, exam, tab } => {
                Self::Exam(cx.new(|cx| ExamPage::new(course.clone(), exam.clone(), *tab, window, cx)))
            }
        }
    }

    fn view(&self) -> AnyElement {
        match self {
            Self::Courses(page) => page.clone().into_any_element(),
            Self::Recording(page) => page.clone().into_any_element(),
            Self::Settings(page) => page.clone().into_any_element(),
            Self::Course(page) => page.clone().into_any_element(),
            Self::Reader(page) => page.clone().into_any_element(),
            Self::Exam(page) => page.clone().into_any_element(),
        }
    }

    fn crumbs(&self, cx: &App) -> Vec<Crumb> {
        match self {
            Self::Courses(_) => Vec::new(),
            Self::Recording(page) => page.read(cx).crumbs(),
            Self::Settings(_) => vec![Crumb { label: "設定".into(), to: None }],
            Self::Course(page) => vec![Crumb { label: page.read(cx).title(), to: None }],
            Self::Reader(page) => page.read(cx).crumbs(),
            Self::Exam(page) => page.read(cx).crumbs(cx),
        }
    }

    fn actions(&self, cx: &App) -> Vec<AnyElement> {
        match self {
            Self::Recording(page) => page.read(cx).actions(),
            Self::Reader(page) => page.read(cx).actions(cx),
            Self::Exam(page) => page.read(cx).actions(cx),
            _ => Vec::new(),
        }
    }

    /// Edits that leaving would lose.
    fn unsaved(&self, cx: &App) -> bool {
        match self {
            Self::Reader(page) => page.read(cx).unsaved(cx),
            Self::Exam(page) => page.read(cx).unsaved(cx),
            _ => false,
        }
    }

    fn unsaved_text(&self, cx: &App) -> &'static str {
        match self {
            Self::Reader(page) => page.read(cx).unsaved_text(cx),
            Self::Exam(page) => page.read(cx).unsaved_text(cx),
            _ => "",
        }
    }

    /// Resolves to whether nothing is left unsaved.
    fn save(&self, window: &mut Window, cx: &mut App) -> Task<bool> {
        match self {
            Self::Reader(page) => page.update(cx, |page, cx| page.save(window, cx)),
            Self::Exam(page) => page.update(cx, |page, cx| page.save(window, cx)),
            _ => Task::ready(true),
        }
    }

    /// The user gave the unsaved text up.
    fn discard(&self, window: &mut Window, cx: &mut App) {
        match self {
            Self::Reader(page) => page.update(cx, |page, cx| page.discard(window, cx)),
            Self::Exam(page) => page.update(cx, |page, cx| page.discard(window, cx)),
            _ => {}
        }
    }

    /// Opens the editor with text that is stored for this page.
    fn reopen_draft(&self, window: &mut Window, cx: &mut App) {
        match self {
            Self::Reader(page) => page.update(cx, |page, cx| page.reopen_draft(window, cx)),
            Self::Exam(page) => page.update(cx, |page, cx| page.reopen_draft(window, cx)),
            _ => {}
        }
    }

    /// Where the page is by now: the reader turns slides by itself.
    fn route(&self, cx: &App) -> Option<Route> {
        match self {
            Self::Reader(page) => Some(page.read(cx).route()),
            Self::Exam(page) => Some(page.read(cx).route()),
            _ => None,
        }
    }
}

struct Current(WeakEntity<Shell>);
impl Global for Current {}

/// Shows another page, asking first when the current one has unsaved edits.
pub fn go(route: Route, window: &mut Window, cx: &mut App) {
    let Some(shell) = cx.try_global::<Current>().and_then(|current| current.0.upgrade()) else {
        return;
    };
    // Pages call this from their own handlers, and the check below reads the page.
    window.defer(cx, move |window, cx| shell.update(cx, |shell, cx| shell.ask_to_go(Some(route), window, cx)));
}

/// Goes on to `route` when `page` is what the user looks at; a recording also ends while they read slides.
pub fn go_on(page: &Entity<RecordingPage>, route: Route, window: &mut Window, cx: &mut App) {
    let page = page.clone();
    let Some(shell) = cx.try_global::<Current>().and_then(|current| current.0.upgrade()) else {
        return;
    };
    window.defer(cx, move |window, cx| {
        shell.update(cx, |shell, cx| {
            if matches!(&shell.page, Some(Page::Recording(shown)) if *shown == page) {
                shell.ask_to_go(Some(route), window, cx);
            }
        })
    });
}

/// Shows the page at `route` with the text stored for it in its editor.
pub fn go_to_draft(route: Route, window: &mut Window, cx: &mut App) {
    let Some(shell) = cx.try_global::<Current>().and_then(|current| current.0.upgrade()) else {
        return;
    };
    window.defer(cx, move |window, cx| {
        shell.update(cx, |shell, cx| match &shell.page {
            Some(page) if shell.place(cx) == route => page.clone().reopen_draft(window, cx),
            _ => shell.ask_to_go(Some(route), window, cx),
        })
    });
}

/// The user agreed to interrupt this transcription. Still guard edits and other jobs.
pub fn quit_after_capture(window: &mut Window, cx: &mut App) {
    let shell = cx.global::<Current>().0.clone();
    window.defer(cx, move |window, cx| {
        let _ = shell.update(cx, |shell, cx| {
            if shell.unsaved(cx) || session(cx).read(cx).busy_except_recording() {
                shell.ask_to_quit(window, cx);
            } else {
                shell.leaving = true;
                cx.quit();
            }
        });
    });
}

pub fn restart_to_update(window: &mut Window, cx: &mut App) {
    let Some(shell) = cx.try_global::<Current>().and_then(|current| current.0.upgrade()) else {
        return;
    };
    window.defer(cx, move |window, cx| shell.update(cx, |shell, cx| shell.restart_to_update(window, cx)));
}

pub struct Shell {
    route: Route,
    page: Option<Page>,
    // Remains alive while the user reads slides during capture.
    recorder: Option<Entity<RecordingPage>>,
    history: Vec<Route>,
    /// The courses folder the pages are about.
    folder: Option<String>,
    leaving: bool,
    /// Asking the backend whether an update may end it.
    updating: Option<Task<()>>,
    focus: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

impl Shell {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        cx.set_global(Current(cx.entity().downgrade()));
        let shared = session(cx);
        let first = if session::settings(cx).welcomed { Route::Courses } else { Route::Settings };
        let route = std::env::var("MARGINALIA_OPEN").ok().map_or(first, |open| Route::parse(&open));
        let news = updates(cx);
        let subscriptions = vec![
            cx.observe_in(&shared, window, |_, _, _, cx| cx.notify()),
            cx.subscribe_in(&shared, window, |shell: &mut Self, _, event, window, cx| {
                if let session::Event::Connected = event {
                    images::reconnect(cx);
                    let folder = session(cx).read(cx).folder().to_owned();
                    let other = shell.folder.replace(folder.clone()).is_some_and(|before| before != folder);
                    if other {
                        // Pages, offers to undo and requests of the other folder mean nothing in this one.
                        shell.history.clear();
                        window.clear_notifications(cx);
                    }
                    // Requests of the old page went to a backend that is gone. Keep a page with unsaved text, unless it
                    // would be saved in the other folder: there it is offered again.
                    let recording = matches!(&shell.page, Some(Page::Recording(view)) if view.read(cx).busy());
                    if other || (!shell.unsaved(cx) && !recording) {
                        shell.page = None;
                    }
                    if shell.page.is_none() {
                        shell.page = Some(Page::open(&shell.route, window, cx));
                    }
                    cx.notify();
                }
            }),
            cx.observe(&news, |_, _, cx| cx.notify()),
            cx.subscribe_in(&news, window, |shell: &mut Self, _, _: &updates::Downloaded, window, cx| {
                // Asked for with one click: go on by itself, but never into work or unsaved text.
                if session(cx).read(cx).busy().is_none() && !shell.unsaved(cx) {
                    shell.restart_to_update(window, cx);
                }
            }),
            cx.observe_window_appearance(window, |_, window, cx| {
                if session::settings(cx).appearance.is_none() {
                    theme::apply(None, Some(window), cx);
                }
            }),
            cx.observe_window_bounds(window, |_, window, cx| {
                let bounds = window.window_bounds().get_bounds();
                let saved = [bounds.origin.x, bounds.origin.y, bounds.size.width, bounds.size.height].map(f32::from);
                session::configure(cx, |settings| settings.window = Some(saved));
            }),
        ];
        let weak = cx.entity().downgrade();
        window.on_window_should_close(cx, move |window, cx| {
            let Some(shell) = weak.upgrade() else {
                return true;
            };
            shell.update(cx, |shell, cx| {
                shell.ask_to_quit(window, cx);
                false
            })
        });
        if updates(cx).read(cx).rolled_back {
            // The notification layer exists once the window has been drawn.
            window.defer(cx, |window, cx| {
                ui::notify_error(
                    "更新沒有成功",
                    "新版本無法啟動，已經回到原本的版本。課程資料沒有受影響。",
                    window,
                    cx,
                );
            });
        }
        if let Some(instead) = updates(cx).read(cx).instead.clone() {
            window.defer(cx, move |window, cx| {
                let own = updates::version();
                let (title, text) = match instead {
                    Instead::GaveUp(broken) => (
                        "換回前一個版本",
                        format!(
                            "{broken} 版無法啟動，已經改開 {own} 版，之後不會再開啟 {broken} 版。課程資料沒有受影響。"
                        ),
                    ),
                    Instead::NotNoted(wanted, why) => (
                        "這次開的是安裝的版本",
                        format!(
                            "沒有辦法寫入 {wanted} 版的啟動紀錄，所以改開 {own} 版。請確認磁碟還有空間，而且可以寫入（{why}）。"
                        ),
                    ),
                };
                // Until it is closed: nothing else says so.
                window.push_notification(Notification::error(text).title(title).autohide(false), cx);
            });
        }
        if updates::courses_in_the_way(cx).is_some() {
            window.defer(cx, |window, cx| {
                let note = Notification::warning(
                    "課程可以照常使用，但是不能更新。請自己把資料夾移到別的地方，再到設定重新選擇。",
                )
                .title("課程資料夾放在程式的資料夾裡")
                .autohide(false)
                .action(|_, _, cx| {
                    ui::outline("courses-in-the-way", "打開設定").small().on_click(cx.listener(
                        |note, _, window, cx| {
                            note.dismiss(window, cx);
                            go(Route::Settings, window, cx);
                        },
                    ))
                });
                window.push_notification(note, cx);
            });
        }
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        Self {
            route,
            page: None,
            recorder: None,
            history: Vec::new(),
            folder: None,
            leaving: false,
            updating: None,
            focus,
            _subscriptions: subscriptions,
        }
    }

    #[cfg(test)]
    pub fn reader(&self) -> Option<Entity<ReaderPage>> {
        match &self.page {
            Some(Page::Reader(page)) => Some(page.clone()),
            _ => None,
        }
    }

    #[cfg(test)]
    pub fn exam(&self) -> Option<Entity<ExamPage>> {
        match &self.page {
            Some(Page::Exam(page)) => Some(page.clone()),
            _ => None,
        }
    }

    fn unsaved(&self, cx: &App) -> bool {
        self.page.as_ref().is_some_and(|page| page.unsaved(cx))
    }

    /// What is on screen, also after the page turned slides by itself.
    fn place(&self, cx: &App) -> Route {
        self.page.as_ref().and_then(|page| page.route(cx)).unwrap_or_else(|| self.route.clone())
    }

    /// `None` goes back.
    fn ask_to_go(&mut self, to: Option<Route>, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(Page::Recording(page)) = &self.page {
            if page.read(cx).busy() && !page.read(cx).recording() {
                return ui::notify_done("正在儲存，請稍候", window, cx);
            }
            if page.read(cx).recording() {
                self.recorder = Some(page.clone());
            }
        }
        let target = to.clone().or_else(|| self.history.last().cloned()).or_else(|| self.route.parent());
        let Some(target) = target.filter(|target| *target != self.place(cx)) else {
            return;
        };
        if !self.unsaved(cx) {
            return self.show(target, to.is_none(), window, cx);
        }
        let shell = cx.entity();
        let back = to.is_none();
        self.ask_unsaved(window, cx, move |window, cx| {
            shell.update(cx, |shell, cx| shell.show(target.clone(), back, window, cx));
        });
    }

    fn ask_unsaved(&self, window: &mut Window, cx: &mut Context<Self>, then: impl Fn(&mut Window, &mut App) + 'static) {
        let Some(page) = &self.page else { return };
        let (save, drop, left) = (page.clone(), page.clone(), page.clone());
        let text = ui::Unsaved {
            save: Box::new(move |window, cx| save.save(window, cx)),
            drop: Box::new(move |window, cx| drop.discard(window, cx)),
            left: Box::new(move |cx| left.unsaved(cx)),
        };
        ui::ask_unsaved(page.unsaved_text(cx), text, then, window, cx);
    }

    fn show(&mut self, route: Route, back: bool, window: &mut Window, cx: &mut Context<Self>) {
        let left = self.place(cx);
        if back {
            self.history.pop();
        } else {
            self.history.push(left);
        }
        self.route = route;
        // Before the page opens: it may take the focus itself.
        self.focus.focus(window, cx);
        self.page = if matches!(self.route, Route::Recording(_))
            && let Some(view) = self.recorder.take().filter(|view| view.read(cx).busy())
        {
            Some(Page::Recording(view))
        } else {
            matches!(session(cx).read(cx).state, State::Ready(_)).then(|| Page::open(&self.route, window, cx))
        };
        cx.notify();
    }

    fn ask_to_quit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.leaving {
            return;
        }
        // The recorder goes on behind the other pages, one of which may show the result of an earlier recording.
        let shown = match &self.page {
            Some(Page::Recording(view)) => Some(view),
            _ => None,
        };
        let views = [shown, self.recorder.as_ref()];
        if views.iter().flatten().any(|view| view.read(cx).busy() && !view.read(cx).recording()) {
            return ui::notify_done("正在儲存，請稍候", window, cx);
        }
        if let Some(view) = views.into_iter().flatten().find(|view| view.read(cx).recording()) {
            let view = view.clone();
            window.close_all_dialogs(cx);
            ui::confirm(
                "要停止錄製並結束嗎？",
                "會先儲存分段。下次開啟後，若轉錄中斷，請從錄製紀錄重試。",
                "儲存後結束",
                window,
                cx,
                move |_, cx| view.update(cx, |view, cx| view.stop(true, cx)),
            );
            return;
        }
        if self.unsaved(cx) {
            window.close_all_dialogs(cx);
            let shell = cx.entity();
            return self.ask_unsaved(window, cx, move |window, cx| {
                shell.update(cx, |shell, cx| shell.quit_unless_busy(window, cx));
            });
        }
        self.quit_unless_busy(window, cx);
    }

    fn quit_unless_busy(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(work) = session(cx).read(cx).busy() else {
            self.leaving = true;
            return cx.quit();
        };
        window.close_all_dialogs(cx);
        ui::confirm(
            "要結束 Marginalia 嗎？",
            format!("{work}還在進行，結束後會中斷。"),
            "結束",
            window,
            cx,
            |_, cx| cx.quit(),
        );
    }

    pub(crate) fn restart_to_update(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(work) = session(cx).read(cx).busy() {
            return ui::notify_error("還不能更新", format!("{work}還在進行，完成後再更新。"), window, cx);
        }
        if self.unsaved(cx) {
            let shell = cx.entity();
            return self.ask_unsaved(window, cx, move |window, cx| {
                shell.update(cx, |shell, cx| shell.update_and_quit(window, cx));
            });
        }
        self.update_and_quit(window, cx);
    }

    fn update_and_quit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.updating.is_some() {
            return;
        }
        // A save just before may have taken a while.
        if session(cx).read(cx).busy().is_some() {
            return self.restart_to_update(window, cx);
        }
        // The backend has the last word: from its yes on, nothing new begins that the update would cut off.
        let client = session::client(cx);
        let asked = client.clone().map(|client| net::send(async move { client.pause().await }));
        self.updating = Some(cx.spawn_in(window, async move |shell, window| {
            if let Some(asked) = asked
                && let Err(error) = asked.await
            {
                let _ = shell.update_in(window, |shell, window, cx| {
                    shell.updating = None;
                    if error.status() == Some(409) {
                        recordings::ask(error.to_string(), window, cx);
                    } else {
                        ui::notify_error("還不能更新", error.to_string(), window, cx);
                    }
                });
                return;
            }
            let leaving = shell.update_in(window, |shell, _, cx| {
                // Something may have been typed or begun while it answered.
                let free = session(cx).read(cx).busy().is_none() && !shell.unsaved(cx);
                shell.leaving = free && updates(cx).update(cx, |updates, cx| updates.hand_over(cx));
                if shell.leaving {
                    cx.quit();
                }
                shell.leaving
            });
            if !matches!(leaving, Ok(true))
                && let Some(client) = client
                && let Err(error) = net::send(async move { client.resume().await }).await
            {
                log::error!("the backend stays paused: {error}");
            }
            let _ = shell.update(window, |shell, _| shell.updating = None);
        }));
    }

    #[cfg(test)]
    pub fn updating(&self) -> bool {
        self.updating.is_some()
    }

    /// Only there when there is something to do about it.
    fn update_button(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let news = updates(cx);
        let news = news.read(cx);
        let (_, can_install) = news.able();
        let button = |label: String, hint: &'static str| ui::outline("update", label).small().tooltip(hint);
        let button = match &news.state {
            updates::State::Available(release) => {
                let button = button(format!("更新到 {}", release.version), "下載並更新，完成後會重新啟動");
                button.on_click(move |_, window, cx| {
                    if can_install {
                        updates(cx).update(cx, |updates, cx| updates.download(cx));
                    } else {
                        go(Route::Settings, window, cx);
                    }
                })
            }
            updates::State::Downloading(_, share) => {
                let label = if *share < 1. {
                    format!("下載更新 {}%", (share * 100.).floor())
                } else {
                    "檢查更新檔".into()
                };
                button(label, "下載時可以繼續使用").on_click(|_, window, cx| go(Route::Settings, window, cx))
            }
            updates::State::Ready(_) => button("重新啟動並更新".into(), "新版本已經下載好")
                .on_click(cx.listener(|shell, _, window, cx| shell.restart_to_update(window, cx))),
            updates::State::Failed(_, Some(_)) => {
                button("更新沒有完成".into(), "看看原因").on_click(|_, window, cx| go(Route::Settings, window, cx))
            }
            _ => return None,
        };
        Some(button.into_any_element())
    }

    fn toggle_theme(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let next = if tokens(cx).dark { Appearance::Light } else { Appearance::Dark };
        session::configure(cx, |settings| settings.appearance = Some(next));
        theme::apply(Some(next), Some(window), cx);
    }

    fn header(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let t = *tokens(cx);
        let crumbs = self.page.as_ref().map(|page| page.crumbs(cx)).unwrap_or_default();
        let actions = self.page.as_ref().map(|page| page.actions(cx)).unwrap_or_default();
        let can_go_back = self.route != Route::Courses;
        let trail = crumbs.into_iter().enumerate().map(|(n, crumb)| {
            let label = crumb.label.clone();
            div()
                .flex()
                .min_w_0()
                .items_center()
                .child(ui::icon(IconName::ChevronRight).text_color(t.muted_foreground))
                .child(match crumb.to {
                    Some(route) => ui::pressable(("crumb", n), label.clone(), cx, move |_, window, cx| {
                        go(route.clone(), window, cx)
                    })
                    .border_1()
                    .border_color(gpui_kit::transparent_black())
                    .min_w_0()
                    .rounded(px(5.))
                    .px_1p5()
                    .py_0p5()
                    .quiet(cx)
                    .hover(|style| style.bg(t.muted).text_color(t.foreground))
                    .child(div().truncate().child(label))
                    .into_any_element(),
                    None => div().min_w_0().truncate().px_1p5().medium().child(label).into_any_element(),
                })
        });
        div()
            .flex()
            .flex_shrink_0()
            .items_center()
            .gap_1()
            .h(px(48.))
            .px_3()
            .border_b_1()
            .border_color(t.hairline)
            .font_px(13.)
            .when(can_go_back, |header| {
                header.child(ui::tool("back", IconName::ArrowLeft, "上一頁").on_click(cx.listener(
                    |shell, _, window, cx| {
                        shell.ask_to_go(None, window, cx);
                    },
                )))
            })
            .child(
                ui::pressable("home", "回到課程列表", cx, |_, window, cx| go(Route::Courses, window, cx))
                    .flex()
                    .flex_shrink_0()
                    .items_center()
                    .gap_2()
                    .border_1()
                    .border_color(gpui_kit::transparent_black())
                    .rounded(px(6.))
                    .px_1p5()
                    .py_1()
                    .hover(|style| style.bg(t.muted))
                    .child(logo(cx))
                    .child(div().font_px(14.).strong().child("Marginalia")),
            )
            .children(trail)
            .child(div().flex_1())
            .when_some(
                self.recorder
                    .as_ref()
                    .and_then(|page| page.read(cx).recording_label())
                    .filter(|_| !matches!(self.route, Route::Recording(_))),
                |header, label| {
                    header.child(
                        ui::outline("return-recording", label)
                            .small()
                            .on_click(|_, window, cx| go(Route::Recording(None), window, cx)),
                    )
                },
            )
            .children(self.update_button(cx))
            .children(actions)
            .when(self.route != Route::Settings, |header| {
                header.child(
                    ui::tool("settings", IconName::Settings, "設定")
                        .on_click(|_, window, cx| go(Route::Settings, window, cx)),
                )
            })
            .child(
                ui::tool(
                    "theme",
                    if t.dark { IconName::Sun } else { IconName::Moon },
                    if t.dark { "切換成淺色" } else { "切換成深色" },
                )
                .on_click(cx.listener(|shell, _, window, cx| shell.toggle_theme(window, cx))),
            )
    }

    fn body(&self, cx: &mut Context<Self>) -> AnyElement {
        let shared = session(cx);
        match (&shared.read(cx).state, &self.page) {
            (_, Some(Page::Recording(page))) if page.read(cx).busy() => page.clone().into_any_element(),
            (State::Ready(_), Some(page)) => page.view(),
            (State::Ready(_) | State::Starting, _) => ui::loading("正在啟動本機後端", cx),
            (State::Down { reason, log }, page) => {
                let log = log.clone();
                let unsaved = page.is_some() && self.unsaved(cx);
                let description = if unsaved {
                    "重新啟動後可以繼續編輯，還沒儲存的內容會留著。"
                } else {
                    "課程資料沒有受影響，重新啟動就好。"
                };
                Empty::failed(reason.clone(), description)
                    .action(
                        div().flex().gap_2().justify_center().children([
                            ui::primary("restart", "重新啟動")
                                .on_click(|_, _, cx| session(cx).update(cx, |s, cx| s.connect(cx))),
                            ui::outline("copy-log", "複製錯誤紀錄").on_click(move |_, window, cx| {
                                cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(log.clone()));
                                ui::notify_done("已複製", window, cx);
                            }),
                        ]),
                    )
                    .render(cx)
                    .into_any_element()
            }
        }
    }
}

fn logo(cx: &App) -> impl IntoElement + use<> {
    let t = tokens(cx);
    let line = |width: f32| div().h(px(1.4)).w(px(width)).rounded_full().bg(t.brand_foreground);
    div()
        .flex()
        .gap(px(2.))
        .h(px(15.))
        .child(
            div()
                .flex()
                .flex_col()
                .justify_center()
                .gap(px(1.6))
                .pl(px(3.))
                .w(px(11.))
                .rounded(px(2.))
                .bg(t.brand)
                .children([line(5.), line(5.), line(3.)]),
        )
        .child(div().w(px(4.)).rounded(px(1.5)).bg(t.brand.opacity(0.4)))
}

impl Render for Shell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = *tokens(cx);
        // Some Wayland desktops leave the frame to the app.
        let own_frame = matches!(window.window_decorations(), Decorations::Client { .. });
        div()
            .id("shell")
            .track_focus(&self.focus)
            .size_full()
            .flex()
            .flex_col()
            .bg(t.background)
            .text_color(t.foreground)
            .on_action(cx.listener(|shell, _: &Quit, window, cx| shell.ask_to_quit(window, cx)))
            .on_action(cx.listener(|shell, _: &GoBack, window, cx| shell.ask_to_go(None, window, cx)))
            .on_action(cx.listener(|shell, _: &ToggleTheme, window, cx| shell.toggle_theme(window, cx)))
            .when(own_frame, |shell| {
                let title = TitleBar::new().on_close_window({
                    let shell = cx.entity();
                    move |_, window, cx| shell.update(cx, |shell, cx| shell.ask_to_quit(window, cx))
                });
                shell.child(title.child("Marginalia"))
            })
            .child(self.header(cx))
            .child(div().flex().flex_col().flex_1().min_h_0().child(self.body(cx)))
    }
}
