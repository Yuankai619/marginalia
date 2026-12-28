//! Looks for new releases and installs them (docs/desktop.md, Updates). The work is in crates/marginalia-update; this
//! is when to look, what to tell the user, and never interrupting work.

use std::{path::PathBuf, time::Duration};

use gpui_kit::{App, AppContext as _, Context, Entity, EventEmitter, Global, Task};
use marginalia_update::{
    Error, Hold, Kept, Release, Source, Staged, Versions,
    install::{self, Instead},
};
use semver::Version;

use crate::{
    net,
    paths::Paths,
    session::{self, session, settings},
};

/// The public key releases are signed with, given to release builds. Without one nothing can be trusted, so nothing
/// is looked for.
const KEY: Option<&str> = option_env!("MARGINALIA_UPDATE_KEY");
const RELEASES: &str = "https://github.com/Yuankai619/marginalia/releases";
const FIRST: Duration = Duration::from_secs(10);
const EVERY: Duration = Duration::from_secs(6 * 60 * 60);

#[derive(Clone, Debug, Default)]
pub enum State {
    #[default]
    Unknown,
    Checking,
    Newest,
    Available(Release),
    /// How much of it, 0 to 1.
    Downloading(Release, f32),
    /// Verified and unpacked; the next step quits the app.
    Ready(Staged),
    Failed(String, Option<Release>),
}

/// The download finished: ask the shell to restart when nothing is in the way.
pub struct Downloaded;

pub struct Updates {
    pub state: State,
    /// The version before is running because the new one did not come up.
    pub rolled_back: bool,
    /// Why this version runs in place of a newer one.
    pub instead: Option<Instead>,
    /// The downloaded versions on this computer; `None` until someone has looked.
    pub kept: Option<Vec<Kept>>,
    /// The name of the one being removed.
    pub removing: Option<String>,
    /// Why one was not removed, by name, and the file that is in the way.
    pub refused: Option<(String, String, Option<PathBuf>)>,
    source: Option<Source>,
    install: Option<PathBuf>,
    work: Option<Task<()>>,
    listing: Option<Task<()>>,
    _watching: Task<()>,
}

impl EventEmitter<Downloaded> for Updates {}

struct Shared(Entity<Updates>);
impl Global for Shared {}

pub fn updates(cx: &App) -> Entity<Updates> {
    cx.global::<Shared>().0.clone()
}

pub fn releases_page() -> &'static str {
    RELEASES
}

/// The app the user installed starts the newest version downloaded since, and is what is left without one. Returns why
/// this one runs in place of a newer one.
pub fn start_newest(paths: &Paths) -> Option<Instead> {
    let given_up = std::env::var(install::GAVE_UP_VARIABLE).ok().and_then(|version| Version::parse(&version).ok());
    let given_up = given_up.map(Instead::GaveUp);
    let (Some(versions), Some(install)) = (paths.versions(paths.data.clone()), &paths.install) else {
        return given_up;
    };
    install::start_newest(&versions, &version(), install).or(given_up)
}

/// Keeps this version from being removed while it runs.
pub fn hold(paths: &Paths) -> Option<Hold> {
    paths.versions(paths.data.clone())?.hold(paths.install.as_deref()?)
}

/// This version starts, so it is started again next time.
pub fn came_up(paths: &Paths) {
    if let (Some(versions), Some(install)) = (paths.versions(paths.data.clone()), &paths.install) {
        versions.came_up(install);
    }
}

/// This process ends because the app is open already.
pub fn open_already(paths: &Paths) {
    if let (Some(versions), Some(install)) = (paths.versions(paths.data.clone()), &paths.install) {
        install::open_already(&versions, install);
    }
}

pub fn init(instead: Option<Instead>, cx: &mut App) {
    let install = session(cx).read(cx).paths.install.clone();
    // Another address, for trying updates against a local server; the signature has to match all the same.
    let base = std::env::var("MARGINALIA_UPDATE_URL").unwrap_or_else(|_| RELEASES.to_owned());
    let source = KEY.filter(|key| !key.is_empty()).map(|key| Source::new(base, key));
    let updates = cx.new(|cx| Updates {
        state: State::default(),
        rolled_back: std::env::var_os(install::FAILED_VARIABLE).is_some(),
        instead,
        kept: None,
        removing: None,
        refused: None,
        source,
        install,
        work: None,
        listing: None,
        _watching: cx.spawn(async move |updates, cx| {
            let mut wait = FIRST;
            loop {
                cx.background_executor().timer(wait).await;
                wait = EVERY;
                let looked = updates.update(cx, |updates: &mut Updates, cx| {
                    if settings(cx).check_updates {
                        updates.check(false, cx);
                    }
                });
                if looked.is_err() {
                    return;
                }
            }
        }),
    });
    cx.set_global(Shared(updates));
}

/// The programs' folder that the courses folder in use overlaps with. The courses work, but nothing is updated.
pub fn courses_in_the_way(cx: &App) -> Option<PathBuf> {
    let session = session(cx).read(cx);
    session.paths.in_the_way(&session.courses())
}

/// Where new versions go; never where the user's data is.
fn versions(cx: &App) -> Option<Versions> {
    let session = session(cx).read(cx);
    session.paths.versions(session.courses())
}

pub fn version() -> Version {
    Version::parse(env!("CARGO_PKG_VERSION")).expect("cargo checks the version")
}

impl Updates {
    /// Whether this build can look for updates, and replace itself.
    pub fn able(&self) -> (bool, bool) {
        (self.source.is_some(), self.source.is_some() && self.install.is_some())
    }

    /// `asked`: also say when there is nothing new, or when looking failed.
    pub fn check(&mut self, asked: bool, cx: &mut Context<Self>) {
        let Some(source) = self.source.clone() else {
            return;
        };
        if matches!(self.state, State::Checking | State::Downloading(..) | State::Ready(_)) {
            return;
        }
        let before = std::mem::replace(&mut self.state, State::Checking);
        cx.notify();
        let versions = versions(cx);
        let request = net::send(async move {
            // The installed app may run while a newer one is there already.
            let newest = versions.and_then(|versions| versions.newest()).unwrap_or_else(version);
            source.check(&newest.max(version())).await
        });
        self.work = Some(cx.spawn(async move |updates, cx| {
            let result = request.await;
            let _ = updates.update(cx, |updates, cx| {
                updates.state = match result {
                    Ok(Some(release)) => State::Available(release),
                    Ok(None) => State::Newest,
                    Err(error) => {
                        log::warn!("looking for updates: {error}");
                        // Being offline is normal: only answer someone who asked.
                        if asked { State::Failed(explain(&error), None) } else { before }
                    }
                };
                cx.notify();
            });
        }));
    }

    pub fn download(&mut self, cx: &mut Context<Self>) {
        let release = match &self.state {
            State::Available(release) | State::Failed(_, Some(release)) => release.clone(),
            _ => return,
        };
        let (Some(source), Some(_), Some(versions)) = (self.source.clone(), &self.install, versions(cx)) else {
            return;
        };
        if let Some(programs) = courses_in_the_way(cx) {
            self.state = State::Failed(explain(&Error::Overlap(programs)), Some(release));
            return cx.notify();
        }
        self.state = State::Downloading(release.clone(), 0.);
        cx.notify();
        let (sender, mut progress) = tokio::sync::watch::channel(0f32);
        let wanted = release.clone();
        let request = net::send(async move {
            source
                .download(&wanted, &versions, |share| {
                    let _ = sender.send(share);
                })
                .await
        });
        self.work = Some(cx.spawn(async move |updates, cx| {
            // The sender goes away with the download.
            while progress.changed().await.is_ok() {
                let share = *progress.borrow_and_update();
                let _ = updates.update(cx, |updates, cx| {
                    if let State::Downloading(_, shown) = &mut updates.state
                        && (share - *shown >= 0.01 || share >= 1.)
                    {
                        *shown = share;
                        cx.notify();
                    }
                });
            }
            let result = request.await;
            let _ = updates.update(cx, |updates, cx| {
                match result {
                    Ok(staged) => {
                        updates.state = State::Ready(staged);
                        cx.emit(Downloaded);
                    }
                    Err(error) => {
                        log::error!("update: {error}");
                        updates.state = State::Failed(explain(&error), Some(release));
                    }
                }
                // Also after a failure: what could not be taken back is on the list.
                updates.look_at_versions(cx);
                cx.notify();
            });
        }));
    }

    /// Lists the downloaded versions again.
    pub fn look_at_versions(&mut self, cx: &mut Context<Self>) {
        let Some(versions) = versions(cx) else { return };
        let looked = cx.background_spawn(async move { versions.list() });
        self.listing = Some(cx.spawn(async move |updates, cx| {
            let kept = looked.await.unwrap_or_else(|error| {
                log::error!("could not list the versions: {error}");
                Vec::new()
            });
            let _ = updates.update(cx, |updates, cx| {
                updates.kept = Some(kept);
                cx.notify();
            });
        }));
    }

    /// Removes the downloaded version `name`, except for what it did not come with.
    pub fn remove(&mut self, name: String, cx: &mut Context<Self>) {
        let Some(versions) = versions(cx).filter(|_| self.removing.is_none()) else {
            return;
        };
        self.removing = Some(name.clone());
        self.refused = None;
        cx.notify();
        let wanted = name.clone();
        let removed = cx.background_spawn(async move { versions.remove(&wanted) });
        cx.spawn(async move |updates, cx| {
            let result = removed.await;
            let _ = updates.update(cx, |updates, cx| {
                updates.removing = None;
                if let Err(error) = result {
                    log::warn!("{name} stays: {error}");
                    let (why, file) = why_kept(error);
                    updates.refused = Some((name, why, file));
                }
                updates.look_at_versions(cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// Starts the updater. The caller quits the app next; the new version is only used once it works.
    pub fn hand_over(&mut self, cx: &mut Context<Self>) -> bool {
        let (State::Ready(staged), Some(install), Some(versions)) = (&self.state, &self.install, versions(cx)) else {
            return false;
        };
        match install::hand_over(staged, &versions, install) {
            Ok(()) => true,
            Err(error) => {
                log::error!("update: {error}");
                self.state = State::Failed(explain(&error), None);
                cx.notify();
                false
            }
        }
    }
}

/// Tells the updater, and the next start, that this version works: the window is up and its backend answers.
pub fn report_when_ready(cx: &mut App) {
    let session = session(cx);
    cx.subscribe(&session, |session, event, cx| {
        if let session::Event::Connected = event {
            install::report_ready();
            came_up(&session.read(cx).paths);
        }
    })
    .detach();
    cx.on_app_quit(|cx| {
        let shared = session::session(cx);
        let session = shared.read(cx);
        // Closed before the backend answered, or kept from it by the courses folder: neither says that this version
        // is broken.
        let blameless = match session.state {
            session::State::Starting => true,
            session::State::Down { .. } => std::fs::read_dir(session.courses()).is_err(),
            session::State::Ready(_) => false,
        };
        if blameless {
            came_up(&session.paths);
        }
        async {}
    })
    .detach();
}

/// For the user: why a version stays, and the file in it to look at.
fn why_kept(error: Error) -> (String, Option<PathBuf>) {
    let (why, file) = match error {
        Error::Unfamiliar(file) => {
            ("裡面有不屬於這個版本的檔案，已經留著。請先把它搬到別的地方，再移除一次", Some(file))
        }
        Error::Running => ("這個版本還開著，關掉之後才能移除", None),
        Error::Busy => ("更新還在進行，請稍後再試", None),
        Error::Overlap(folder) => {
            ("課程或設定的資料夾和放新版本的資料夾重疊，請先把課程移到別的地方，再到「課程資料」重新選擇", Some(folder))
        }
        Error::Shared(_) => ("放新版本的資料夾可以被別人修改，為了安全沒有動它", None),
        _ => ("沒辦法刪除其中的檔案，請確認權限後再試一次", None),
    };
    (why.to_owned(), file)
}

fn explain(error: &Error) -> String {
    match error {
        Error::NoKey => "這個版本不能自動更新",
        Error::Network(_) | Error::Status(_) => "連不上下載來源，請確認網路後再試一次",
        Error::Interrupted { .. } => "下載中斷了，請再試一次",
        Error::Signature(_) | Error::Manifest(_) => "新版本的簽章不符，為了安全沒有安裝",
        Error::Damaged(_) => "下載的檔案有損壞，沒有安裝，請再試一次",
        Error::Unusable(_) => "新版本在這台電腦上無法執行，沒有安裝",
        Error::Shared(_) => "放新版本的資料夾可以被別人修改，為了安全沒有安裝，請到下載頁手動安裝",
        Error::Overlap(_) => {
            "課程或設定的資料夾和放新版本的資料夾重疊，沒有安裝。請先把課程移到別的地方，再到設定的「課程資料」重新選擇"
        }
        Error::Older(_) => "已經有一樣新或更新的版本，沒有安裝。重新開啟 Marginalia 就會用那個版本",
        Error::Running | Error::Unfamiliar(_) => "沒有辦法換成新版本，請重新開啟 Marginalia 再試一次",
        Error::Busy => "另一個更新還在進行，請稍後再試",
        Error::Io(_) => "沒有辦法寫入新版本，請確認磁碟空間，或到下載頁手動安裝",
    }
    .to_owned()
}
