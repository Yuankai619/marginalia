//! Looks for new releases and installs them (docs/desktop.md, Updates). The work is in crates/marginalia-update; this
//! is when to look, what to tell the user, and never interrupting work.

use std::{path::PathBuf, time::Duration};

use gpui_kit::{App, AppContext as _, Context, Entity, EventEmitter, Global, Task};
use marginalia_update::{Error, Release, Source, Staged, Versions, install};

use crate::{
    net,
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
    source: Option<Source>,
    install: Option<PathBuf>,
    work: Option<Task<()>>,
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

/// The app the user installed starts the newest version downloaded since, and is what is left without one.
pub fn start_newest(paths: &crate::paths::Paths) {
    if let (Some(root), Some(install)) = (Versions::usual_root(), &paths.install) {
        install::start_newest(&Versions::new(root, vec![paths.data.clone()]), &version(), install);
    }
}

pub fn init(cx: &mut App) {
    let paths = session(cx).read(cx).paths.clone();
    let install = paths.install.clone();
    // Another address, for trying updates against a local server; the signature has to match all the same.
    let base = std::env::var("MARGINALIA_UPDATE_URL").unwrap_or_else(|_| RELEASES.to_owned());
    let source = KEY.filter(|key| !key.is_empty()).map(|key| Source::new(base, key));
    // Right after an update the updater does this itself.
    if let (Some(versions), Some(install)) = (versions(cx), install.clone())
        && std::env::var_os(install::READY_VARIABLE).is_none()
    {
        cx.background_spawn(async move {
            if let Err(error) = versions.clean(&install) {
                log::warn!("old versions stay: {error}");
            }
        })
        .detach();
    }
    let updates = cx.new(|cx| Updates {
        state: State::default(),
        rolled_back: std::env::var_os(install::FAILED_VARIABLE).is_some(),
        source,
        install,
        work: None,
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

/// Where new versions go; never where the user's data is.
fn versions(cx: &App) -> Option<Versions> {
    let session = session(cx).read(cx);
    Some(Versions::new(Versions::usual_root()?, vec![session.paths.data.clone(), session.courses()]))
}

pub fn version() -> semver::Version {
    semver::Version::parse(env!("CARGO_PKG_VERSION")).expect("cargo checks the version")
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
        let request = net::send(async move { source.check(&version()).await });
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
        let (Some(source), Some(install), Some(versions)) = (self.source.clone(), self.install.clone(), versions(cx))
        else {
            return;
        };
        self.state = State::Downloading(release.clone(), 0.);
        cx.notify();
        let (sender, mut progress) = tokio::sync::watch::channel(0f32);
        let wanted = release.clone();
        let request = net::send(async move {
            source
                .download(&wanted, &versions, &install, |share| {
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
                cx.notify();
            });
        }));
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

/// Tells the updater that this version works: the window is up and its backend answers.
pub fn report_when_ready(cx: &mut App) {
    let session = session(cx);
    cx.subscribe(&session, |_, event, _| {
        if let session::Event::Connected = event {
            install::report_ready();
        }
    })
    .detach();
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
        Error::Overlap(_) => "課程或設定的資料夾和放新版本的資料夾重疊，沒有安裝，請先換一個課程資料夾",
        Error::Busy => "另一個更新還在進行，請稍後再試",
        Error::Io(_) => "沒有辦法寫入新版本，請確認磁碟空間，或到下載頁手動安裝",
    }
    .to_owned()
}
