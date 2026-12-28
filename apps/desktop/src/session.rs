//! What every page shares: the backend process and its client, running jobs, and the settings.

use std::{
    collections::{BTreeMap, HashSet},
    sync::{Arc, Weak},
    time::Duration,
};

use gpui_kit::{App, AppContext as _, Context, Entity, EntityId, EventEmitter, Global, Task};
use marginalia_backend::{Backend, Launch, tools};
use marginalia_client::{Attempt, Client, Job};
use marginalia_core::strings::{EN, Strings, ZH};

use crate::{
    net,
    paths::Paths,
    settings::{Draft, Settings},
};

pub enum State {
    Starting,
    Ready(Client),
    /// The backend did not start or ended by itself.
    Down {
        reason: String,
        log: String,
    },
}

#[allow(clippy::large_enum_variant)] // sent a few times a second at most
pub enum Event {
    /// A backend is up, for the first time or again.
    Connected,
    Job(Job),
    /// The backend has taken the answers `sent` of the exam that `key` names, handed in on the page `from`.
    HandedIn {
        key: Option<String>,
        from: EntityId,
        sent: Draft,
        attempt: Attempt,
    },
}

/// Names a course or an exam in everything that is kept of it outside of its folder. A page makes it from what it has
/// loaded and uses it for as long as that is on screen, whatever happens to the backend meanwhile.
#[derive(Clone, Debug)]
pub struct Owner {
    folder: String,
    uid: String,
}

impl Owner {
    /// `folder`: the courses folder at the time of the request. `uid` is never used again by another course or exam;
    /// for one that has none, nothing can be kept.
    pub fn new(folder: String, uid: Option<String>) -> Option<Self> {
        Some(Self { folder, uid: uid? })
    }

    pub fn key(&self, kind: &str, rest: &str) -> String {
        format!("{}|{kind}{}{rest}", self.folder, self.uid)
    }
}

pub struct Session {
    pub paths: Arc<Paths>,
    pub settings: Settings,
    pub state: State,
    folder: String,
    /// The newest state of every job the backend knows, also of those that ended before it started. Only what happens
    /// from now on is an event.
    pub jobs: BTreeMap<String, Job>,
    /// Work outside the backend's job list that must not be cut off: agent replies, an export. Named for the user.
    working: Vec<(Weak<()>, &'static str)>,
    pub ffmpeg: Option<std::path::PathBuf>,
    /// The PATH the backend was started with.
    pub path: std::ffi::OsString,
    backend: Option<Backend>,
    running: Option<Task<()>>,
    saving: Option<Task<()>>,
}

impl EventEmitter<Event> for Session {}

struct Shared(Entity<Session>);
impl Global for Shared {}

pub fn init(paths: Paths, settings: Settings, cx: &mut App) -> Entity<Session> {
    let session = cx.new(|_| Session {
        paths: Arc::new(paths),
        settings,
        state: State::Starting,
        folder: String::new(),
        jobs: BTreeMap::new(),
        working: Vec::new(),
        ffmpeg: None,
        path: Default::default(),
        backend: None,
        running: None,
        saving: None,
    });
    cx.set_global(Shared(session.clone()));
    session
}

pub fn session(cx: &App) -> Entity<Session> {
    cx.global::<Shared>().0.clone()
}

pub fn client(cx: &App) -> Option<Client> {
    match &session(cx).read(cx).state {
        State::Ready(client) => Some(client.clone()),
        _ => None,
    }
}

pub fn settings(cx: &App) -> &Settings {
    &cx.global::<Shared>().0.read(cx).settings
}

pub fn configure(cx: &mut App, change: impl FnOnce(&mut Settings)) {
    session(cx).update(cx, |session, cx| {
        change(&mut session.settings);
        session.save_soon(cx);
        cx.notify();
    });
}

/// The exam pages' strings in the chosen language.
pub fn strings(cx: &App) -> &'static Strings {
    if settings(cx).english_exams { &EN } else { &ZH }
}

/// Keeps the app from quitting or updating without asking while it lives.
pub struct Working {
    session: Entity<Session>,
    _alive: Arc<()>,
}

impl Working {
    pub fn start(name: &'static str, cx: &mut App) -> Self {
        let (session, alive) = (session(cx), Arc::new(()));
        session.update(cx, |session, cx| {
            session.working.push((Arc::downgrade(&alive), name));
            cx.notify();
        });
        Self { session, _alive: alive }
    }

    /// Dropping it ends the work too; this also tells whoever shows it.
    pub fn finish(self, cx: &mut App) {
        let session = self.session.clone();
        drop(self);
        session.update(cx, |session, cx| {
            session.working.retain(|(alive, _)| alive.strong_count() > 0);
            cx.notify();
        });
    }
}

/// A courses folder without links in its path.
pub fn name_of(folder: &std::path::Path) -> String {
    folder.canonicalize().unwrap_or_else(|_| folder.to_owned()).to_string_lossy().into_owned()
}

impl Session {
    /// Starts the backend, or starts it again.
    pub fn connect(&mut self, cx: &mut Context<Self>) {
        self.state = State::Starting;
        self.jobs.clear();
        // It may be another folder now.
        self.folder = name_of(&self.courses());
        cx.notify();
        self.path = tools::search_path();
        let launch = Launch {
            runtime: self.paths.runtime(),
            courses: self.courses(),
            path: self.path.clone(),
            log: self.paths.log("backend.log"),
            reader: self.paths.reader(),
        };
        let old = self.backend.take();
        self.running = Some(cx.spawn(async move |this, cx| {
            let started = cx
                .background_spawn(async move {
                    // One backend at a time: a second one would mark the first one's jobs as failed.
                    drop(old);
                    Backend::start(&launch)
                })
                .await;
            let known: HashSet<String>;
            let client = match started {
                Ok(backend) => {
                    let client = Client::new(backend.port, backend.token.clone());
                    let asked = client.clone();
                    let old = net::send(async move { asked.jobs().await }).await.unwrap_or_default();
                    known = old.iter().map(|job| job.id.clone()).collect();
                    let ready = this.update(cx, |this, cx| {
                        this.jobs = old.into_iter().map(|job| (job.id.clone(), job)).collect();
                        this.ffmpeg = backend.ffmpeg.clone();
                        this.backend = Some(backend);
                        // The backend makes a new one, which only then has a real path.
                        this.folder = name_of(&this.courses());
                        this.state = State::Ready(client.clone());
                        cx.emit(Event::Connected);
                        cx.notify();
                    });
                    if ready.is_err() {
                        return;
                    }
                    client
                }
                Err(error) => {
                    log::error!("{error}");
                    let _ = this.update(cx, |this, cx| {
                        let log = match &error {
                            marginalia_backend::Error::Ended { log, .. }
                            | marginalia_backend::Error::Timeout { log } => log.clone(),
                            other => other.to_string(),
                        };
                        this.state = State::Down { reason: "本機後端沒有啟動成功".into(), log };
                        cx.notify();
                    });
                    return;
                }
            };
            Self::follow(this, client, known, cx).await;
        }));
    }

    /// Listens for job updates and notices when the backend ends. `known`: the jobs from before it started.
    async fn follow(
        this: gpui_kit::WeakEntity<Self>,
        client: Client,
        known: HashSet<String>,
        cx: &mut gpui_kit::AsyncApp,
    ) {
        let (sender, receiver) = std::sync::mpsc::channel::<Job>();
        // The stream starts with nothing, and a job may begin before it is open: catch up once it is.
        let (first, jobs) = (client.clone(), sender.clone());
        let _begun = net::send(async move {
            tokio::time::sleep(Duration::from_millis(500)).await;
            for job in first.jobs().await.unwrap_or_default().into_iter().filter(|job| !known.contains(&job.id)) {
                let _ = jobs.send(job);
            }
        });
        let _events = net::send(async move {
            loop {
                let jobs = sender.clone();
                if let Err(error) = client.job_events(move |job| drop(jobs.send(job))).await {
                    log::debug!("job events: {error}");
                }
                tokio::time::sleep(Duration::from_secs(1)).await;
                // The same after an interruption.
                for job in client.jobs().await.unwrap_or_default() {
                    let _ = sender.send(job);
                }
            }
        });
        loop {
            cx.background_executor().timer(Duration::from_millis(200)).await;
            let alive = this.update(cx, |this, cx| {
                for job in receiver.try_iter() {
                    // A list may arrive after the news it does not have yet; no job begins again once it is finished.
                    let stale = |known: &Job| known == &job || (known.state.finished() && !job.state.finished());
                    if this.jobs.get(&job.id).is_some_and(stale) {
                        continue;
                    }
                    this.jobs.insert(job.id.clone(), job.clone());
                    cx.emit(Event::Job(job));
                    cx.notify();
                }
                let Some(backend) = &mut this.backend else {
                    return false;
                };
                let Some(status) = backend.ended() else {
                    return true;
                };
                log::error!("the backend ended: {status}");
                this.state = State::Down { reason: "本機後端意外停止了".into(), log: backend.log_tail() };
                this.backend = None;
                this.jobs.clear();
                cx.notify();
                false
            });
            if !matches!(alive, Ok(true)) {
                return;
            }
        }
    }

    pub fn courses(&self) -> std::path::PathBuf {
        std::env::var_os("MARGINALIA_COURSES")
            .map(Into::into)
            .or_else(|| self.settings.courses.clone())
            .unwrap_or_else(|| self.paths.default_courses())
    }

    /// Names the courses folder of the backend in everything kept for a course outside of it.
    pub fn folder(&self) -> &str {
        &self.folder
    }

    pub fn busy_except_recording(&self) -> bool {
        self.jobs.values().any(|job| !job.state.finished() && job.kind != "recording")
            || self.working.iter().any(|(alive, _)| alive.strong_count() > 0)
    }

    /// What quitting now would cut off, in the user's words.
    pub fn busy(&self) -> Option<String> {
        let mut names: Vec<&str> = Vec::new();
        if self.jobs.values().any(|job| !job.state.finished() && job.kind == "recording") {
            names.push("整理錄製與逐字稿");
        }
        if self.jobs.values().any(|job| !job.state.finished() && job.kind != "recording") {
            names.push("產生筆記或考試的工作");
        }
        for (_, name) in self.working.iter().filter(|(alive, _)| alive.strong_count() > 0) {
            if !names.contains(name) {
                names.push(name);
            }
        }
        (!names.is_empty()).then(|| names.join("、"))
    }

    fn save_soon(&mut self, cx: &mut Context<Self>) {
        self.saving = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(400)).await;
            let _ = this.update(cx, |this, _| this.save_now());
        }));
    }

    pub fn save_now(&mut self) {
        self.saving = None;
        if let Err(error) = self.settings.save(&self.paths.settings()) {
            log::error!("could not save settings: {error}");
        }
    }

    /// Saves the settings and stops the backend. Blocks until it is gone (8 s at most).
    pub fn shut_down(&mut self) {
        self.save_now();
        self.running = None;
        if let Some(mut backend) = self.backend.take() {
            backend.stop();
        }
    }
}
