//! The downloaded versions, each in a folder of its own, and one small file that says which is in use.
//!
//! ```text
//! <root>/state.json                  replaced in one step; decides everything
//! <root>/lock
//! <root>/0.2.0-3f9c…/id              the folder is the one in the list
//! <root>/0.2.0-3f9c…/app             the app folder (`Marginalia.app` on macOS)
//! <root>/0.2.0-3f9c…/files.json      what `app` consists of
//! <root>/0.2.0-3f9c…/in-use          locked by every process that needs this version
//! <root>/0.2.0-3f9c…/starting        there from a start until the app is up: how many in a row did not get there
//! ```
//!
//! The app the user installed is not in here and is never changed: it starts the version in use when that is newer
//! ([`Versions::to_start`]), and is what is left when nothing here can be used.
//!
//! No version is ever deleted by itself. The user can remove one ([`Versions::remove`]) that is in the list, not needed
//! and not running, and only if it holds nothing but the files it came with.

use std::{
    fs::{self, File, TryLockError},
    io::{self, Write as _},
    path::{Path, PathBuf},
    sync::Arc,
    thread,
    time::{Duration, Instant},
};

use semver::Version;
use serde::{Deserialize, Serialize};

use crate::{
    Error,
    data::{overlap, resolve},
    files::{self, Files, Made},
    install::Layout,
    private,
};

const STATE: &str = "state.json";
const ID: &str = "id";
const FILES: &str = "files.json";
const IN_USE: &str = "in-use";
const STARTING: &str = "starting";
/// Followed by the random `id` a new version answers with.
pub(crate) const READY: &str = "ready-";
const APP: &str = if cfg!(target_os = "macos") { "Marginalia.app" } else { "app" };

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Stage {
    Preparing,
    /// Verified and complete.
    Ready,
    /// It did not start, and is never tried again.
    Failed,
    Removing,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Entry {
    /// The folder's name in the root.
    name: String,
    id: String,
    version: Version,
    stage: Stage,
    /// It has been the version in use, so it did work once.
    #[serde(default)]
    worked: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct State {
    schema: u32,
    /// The version in use; `None`: the one the user installed.
    current: Option<String>,
    /// The one before it, kept to go back to.
    previous: Option<String>,
    versions: Vec<Entry>,
}

impl Default for State {
    fn default() -> Self {
        Self { schema: 1, current: None, previous: None, versions: Vec::new() }
    }
}

impl State {
    fn read(root: &Path) -> io::Result<Self> {
        let bytes = match fs::read(root.join(STATE)) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Self::default()),
            bytes => bytes?,
        };
        let state: Self = serde_json::from_slice(&bytes)?;
        let plain = |name: &str| {
            !name.starts_with('.') && name.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '+'))
        };
        let listed = |name: &Option<String>| name.as_ref().is_none_or(|name| state.find(name).is_some());
        let sound = state.schema == 1
            && state.versions.iter().all(|entry| !entry.name.is_empty() && plain(&entry.name))
            && listed(&state.current)
            && listed(&state.previous);
        if sound { Ok(state) } else { Err(io::Error::other("the list of versions makes no sense")) }
    }

    fn find(&self, name: &str) -> Option<&Entry> {
        self.versions.iter().find(|entry| entry.name == name)
    }
}

/// Why a version stays.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Need {
    Current,
    /// The one to go back to.
    Previous,
    Running,
}

/// A downloaded version, for the user to look at.
#[derive(Clone, Debug)]
pub struct Kept {
    pub name: String,
    pub version: Version,
    pub folder: PathBuf,
    pub size: u64,
    /// `None`: the user may remove it.
    pub need: Option<Need>,
}

/// Where downloaded versions are kept, and the folders that must never be touched.
#[derive(Clone, Debug)]
pub struct Versions {
    root: PathBuf,
    protected: Vec<PathBuf>,
}

impl Versions {
    /// `protected`: the user's data and courses.
    pub fn new(root: PathBuf, protected: Vec<PathBuf>) -> Self {
        Self { root, protected }
    }

    /// The usual place, apart from the installed app and from the user's data.
    pub fn usual_root() -> Option<PathBuf> {
        if cfg!(windows) {
            // Short: the packages inside have long paths.
            return std::env::var_os("LOCALAPPDATA").map(|local| PathBuf::from(local).join("MarginaliaApp"));
        }
        let home = std::env::home_dir()?;
        let place = if cfg!(target_os = "macos") {
            "Library/Application Support/Marginalia Versions"
        } else {
            ".local/opt/marginalia-versions"
        };
        Some(home.join(place))
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub(crate) fn protected(&self) -> &[PathBuf] {
        &self.protected
    }

    /// The app folder to start instead of `own`, the version asking. Only reads.
    pub fn to_start(&self, own: &Version) -> Option<PathBuf> {
        self.to_start_named(own).map(|(_, _, app)| app)
    }

    pub(crate) fn to_start_named(&self, own: &Version) -> Option<(String, Version, PathBuf)> {
        if !private::is_private(&self.root).unwrap_or(false) {
            return None;
        }
        let state = State::read(&self.root).inspect_err(|error| log::error!("versions: {error}")).ok()?;
        let names = [&state.current, &state.previous].into_iter().flatten();
        let mut usable =
            names.filter_map(|name| state.find(name)).filter(|entry| entry.version > *own && self.usable(entry));
        usable.next().map(|entry| (entry.name.clone(), entry.version.clone(), self.app(&entry.name)))
    }

    fn usable(&self, entry: &Entry) -> bool {
        let layout = Layout::of(&self.app(&entry.name));
        entry.stage == Stage::Ready && self.is_ours(entry) && layout.app.is_file() && layout.updater.is_file()
    }

    /// The version in use, when it can be used. Nothing older should be downloaded.
    pub fn newest(&self) -> Option<Version> {
        let state = State::read(&self.root).ok()?;
        let current = state.find(state.current.as_deref()?)?;
        self.usable(current).then(|| current.version.clone())
    }

    pub(crate) fn app(&self, name: &str) -> PathBuf {
        self.root.join(name).join(APP)
    }

    /// The entry `app` belongs to; `None` for the app the user installed.
    pub(crate) fn name_of(&self, app: &Path) -> Option<String> {
        let (root, app) = (self.root.canonicalize().ok()?, app.canonicalize().ok()?);
        app.strip_prefix(root).ok()?.iter().next()?.to_str().map(str::to_owned)
    }

    fn is_ours(&self, entry: &Entry) -> bool {
        let folder = self.root.join(&entry.name);
        folder.symlink_metadata().is_ok_and(|meta| meta.is_dir())
            && fs::read_to_string(folder.join(ID)).is_ok_and(|id| id == entry.id)
    }

    /// Checks the root, making it if needed, and keeps every other process from changing the versions meanwhile.
    pub(crate) fn enter(&self, patience: Duration) -> Result<Space, Error> {
        if let Some(parent) = self.root.parent() {
            fs::create_dir_all(parent)?;
        }
        self.check_apart()?;
        match private::create(&self.root) {
            Err(error) if error.kind() != io::ErrorKind::AlreadyExists => return Err(error.into()),
            _ => {}
        }
        if !private::is_private(&self.root)? {
            return Err(Error::Shared(self.root.clone()));
        }
        let lock = File::options().create(true).truncate(false).write(true).open(self.root.join("lock"))?;
        let deadline = Instant::now() + patience;
        loop {
            match lock.try_lock() {
                Ok(()) => break,
                Err(TryLockError::Error(error)) => return Err(error.into()),
                Err(TryLockError::WouldBlock) if Instant::now() >= deadline => return Err(Error::Busy),
                Err(TryLockError::WouldBlock) => thread::sleep(Duration::from_millis(50)),
            }
        }
        Ok(Space { state: State::read(&self.root)?, versions: self.clone(), _lock: lock })
    }

    fn check_apart(&self) -> Result<(), Error> {
        let root = resolve(&self.root);
        for path in &self.protected {
            let path = resolve(path);
            if overlap(&path, &root) {
                return Err(Error::Overlap(path));
            }
        }
        Ok(())
    }

    /// Lists a version whose app folder `fill` makes. For tests, which have no signed archive.
    #[doc(hidden)]
    pub fn add_for_test(&self, version: &Version, fill: impl FnOnce(&Path)) -> Result<String, Error> {
        let mut space = self.enter(Duration::from_secs(5))?;
        let name = space.prepare(version)?;
        fill(&self.app(&name));
        space.finish(&name)?;
        Ok(name)
    }

    /// Every downloaded version, the newest first. Only reads, and may take a while.
    pub fn list(&self) -> Result<Vec<Kept>, Error> {
        if !self.root.is_dir() {
            return Ok(Vec::new());
        }
        let state = State::read(&self.root)?;
        let mut kept = Vec::new();
        for entry in &state.versions {
            let need = if state.current.as_ref() == Some(&entry.name) {
                Some(Need::Current)
            } else if state.previous.as_ref() == Some(&entry.name) {
                Some(Need::Previous)
            } else if self.is_ours(entry) && matches!(self.alone(&entry.name), Err(Error::Running)) {
                Some(Need::Running)
            } else {
                None
            };
            let folder = self.root.join(&entry.name);
            let size = files::size(&folder)?;
            kept.push(Kept { name: entry.name.clone(), version: entry.version.clone(), folder, size, need });
        }
        kept.sort_by(|a, b| b.version.cmp(&a.version).then_with(|| a.name.cmp(&b.name)));
        Ok(kept)
    }

    /// Removes a version because the user asked for it. All of it stays when anything in it is not what it came with.
    pub fn remove(&self, name: &str) -> Result<(), Error> {
        self.enter(Duration::from_secs(5))?.remove(name)
    }

    /// Keeps `app`, a version's app folder, from being removed until the result is dropped. `None` for the app the
    /// user installed, which nothing here removes.
    pub fn hold(&self, app: &Path) -> Option<Hold> {
        let name = self.name_of(app)?;
        self.hold_name(&name).inspect_err(|error| log::warn!("could not hold {name}: {error}")).ok()
    }

    pub(crate) fn hold_name(&self, name: &str) -> Result<Hold, Error> {
        let file = self.in_use(name)?;
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            match file.try_lock_shared() {
                Ok(()) => return Ok(Hold(Arc::new(file))),
                Err(TryLockError::Error(error)) => return Err(error.into()),
                Err(TryLockError::WouldBlock) if Instant::now() >= deadline => return Err(Error::Busy),
                // Someone is looking whether it runs.
                Err(TryLockError::WouldBlock) => thread::sleep(Duration::from_millis(20)),
            }
        }
    }

    fn in_use(&self, name: &str) -> io::Result<File> {
        File::options().create(true).truncate(false).write(true).open(self.root.join(name).join(IN_USE))
    }

    /// The lock that nobody has who [holds](Self::hold) the version.
    fn alone(&self, name: &str) -> Result<File, Error> {
        let file = self.in_use(name)?;
        let deadline = Instant::now() + Duration::from_millis(200);
        loop {
            match file.try_lock() {
                Ok(()) => return Ok(file),
                Err(TryLockError::Error(error)) => return Err(error.into()),
                Err(TryLockError::WouldBlock) if Instant::now() >= deadline => return Err(Error::Running),
                // A program that is just being started has every open file for a moment, also one closed here since.
                Err(TryLockError::WouldBlock) => thread::sleep(Duration::from_millis(10)),
            }
        }
    }

    pub(crate) fn runs(&self, name: &str) -> bool {
        matches!(self.alone(name), Err(Error::Running))
    }

    /// How many starts in a row have not come up.
    pub(crate) fn unfinished_starts(&self, name: &str) -> u32 {
        match fs::read_to_string(self.root.join(name).join(STARTING)) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => 0,
            count => count.ok().and_then(|count| count.parse().ok()).unwrap_or(1),
        }
    }

    pub(crate) fn note_start(&self, name: &str) -> io::Result<()> {
        let count = self.unfinished_starts(name).saturating_add(1);
        fs::write(self.root.join(name).join(STARTING), count.to_string())
    }

    /// Notes that `app` came up, so that it is started again next time.
    pub fn came_up(&self, app: &Path) {
        if let Some(name) = self.name_of(app)
            && let Err(error) = fs::remove_file(self.root.join(&name).join(STARTING))
            && error.kind() != io::ErrorKind::NotFound
        {
            log::warn!("could not note that {name} works: {error}");
        }
    }
}

/// See [`Versions::hold`].
#[derive(Clone, Debug)]
pub struct Hold(#[allow(dead_code)] Arc<File>);

/// The versions, while no other process can change them.
pub(crate) struct Space {
    pub versions: Versions,
    state: State,
    _lock: File,
}

impl Space {
    /// All of a change or none of it: the file is replaced in one step.
    fn save(&self) -> io::Result<()> {
        let mut file = tempfile::NamedTempFile::new_in(&self.versions.root)?;
        file.write_all(&serde_json::to_vec_pretty(&self.state)?)?;
        file.as_file().sync_all()?;
        file.persist(self.versions.root.join(STATE))?;
        #[cfg(unix)]
        File::open(&self.versions.root)?.sync_all()?;
        Ok(())
    }

    /// Lists and makes a new folder, and returns its name.
    pub fn prepare(&mut self, version: &Version) -> io::Result<String> {
        let id = new_id();
        let name = format!("{version}-{}", &id[..8]);
        let entry = Entry {
            name: name.clone(),
            id: id.clone(),
            version: version.clone(),
            stage: Stage::Preparing,
            worked: false,
        };
        self.state.versions.push(entry);
        // Listed first: a folder nobody knows of could never be removed.
        self.save()?;
        let folder = self.versions.root.join(&name);
        private::create(&folder)?;
        fs::write(folder.join(ID), id)?;
        Ok(name)
    }

    fn mark(&mut self, name: &str, stage: Stage) {
        self.state.versions.iter_mut().filter(|entry| entry.name == name).for_each(|entry| entry.stage = stage);
    }

    /// The version is complete: from here on, what is in it now is what belongs to it.
    pub fn finish(&mut self, name: &str) -> io::Result<()> {
        let files = serde_json::to_vec(&Files::of(&self.versions.app(name))?)?;
        fs::write(self.versions.root.join(name).join(FILES), files)?;
        self.mark(name, Stage::Ready);
        self.save()
    }

    /// The app folder of a complete version.
    pub fn ready(&self, name: &str) -> Option<PathBuf> {
        let entry = self.state.find(name).filter(|entry| entry.stage == Stage::Ready)?;
        self.versions.is_ours(entry).then(|| self.versions.app(name))
    }

    /// Refuses `version` when the one in use is as new, whichever version asks.
    pub fn check_newer(&self, version: &Version) -> Result<(), Error> {
        let current = self.state.current.as_ref().and_then(|name| self.state.find(name));
        match current.filter(|entry| self.versions.usable(entry) && entry.version >= *version) {
            Some(entry) => Err(Error::Older(entry.version.clone())),
            None => Ok(()),
        }
    }

    pub fn check_newer_name(&self, name: &str) -> Result<(), Error> {
        self.state.find(name).map_or(Ok(()), |entry| self.check_newer(&entry.version))
    }

    /// Makes `name` the version in use, and the one that was the way back.
    pub fn switch(&mut self, name: &str) -> io::Result<()> {
        let old = self.state.clone();
        self.state.previous = [&old.current, &old.previous]
            .into_iter()
            .flatten()
            .find(|before| *before != name && old.find(before).is_some_and(|entry| self.versions.usable(entry)))
            .cloned();
        self.state.current = Some(name.to_owned());
        self.state.versions.iter_mut().filter(|entry| entry.name == name).for_each(|entry| entry.worked = true);
        self.save().inspect_err(|_| self.state = old)
    }

    /// `name` does not start: never try it again, and use the best of those that did work.
    pub fn give_up(&mut self, name: &str) -> io::Result<()> {
        let old = self.state.clone();
        self.mark(name, Stage::Failed);
        if self.state.current.as_deref() == Some(name) || self.state.previous.as_deref() == Some(name) {
            let wanted = [self.state.current.clone(), self.state.previous.clone()];
            let good = self.state.versions.iter().filter(|entry| entry.worked && self.versions.usable(entry));
            let mut good: Vec<_> = good.map(|entry| (entry.version.clone(), entry.name.clone())).collect();
            good.sort_by_key(|(version, name)| {
                let place = wanted.iter().position(|wanted| wanted.as_ref() == Some(name)).unwrap_or(wanted.len());
                (place, std::cmp::Reverse(version.clone()))
            });
            let mut good = good.into_iter().map(|(_, name)| name);
            (self.state.current, self.state.previous) = (good.next(), good.next());
        }
        self.save().inspect_err(|_| self.state = old)
    }

    /// Takes back a download that failed: only what it `made` itself.
    pub fn take_back(&mut self, name: &str, made: Made) {
        made.undo();
        let folder = self.versions.root.join(name);
        let empty = fs::read_dir(&folder).is_ok_and(|entries| entries.flatten().all(|entry| entry.file_name() == ID));
        // Otherwise it stays in the list, for the user to look at.
        if empty && fs::remove_file(folder.join(ID)).and_then(|()| fs::remove_dir(&folder)).is_ok() {
            self.forget(name);
        }
    }

    fn forget(&mut self, name: &str) {
        self.state.versions.retain(|entry| entry.name != name);
        if let Err(error) = self.save() {
            log::warn!("versions: {error}");
        }
    }

    fn remove(&mut self, name: &str) -> Result<(), Error> {
        let Some(entry) = self.state.find(name).cloned() else {
            return Ok(());
        };
        if [&self.state.current, &self.state.previous].contains(&&Some(entry.name.clone())) {
            return Err(Error::Running);
        }
        let folder = self.versions.root.join(name);
        // An empty one was cut short before it had an `id`, or after it lost it.
        let gone = fs::remove_dir(&folder).is_ok()
            || matches!(folder.symlink_metadata(), Err(error) if error.kind() == io::ErrorKind::NotFound);
        if !gone {
            if !self.versions.is_ours(&entry) {
                return Err(Error::Unfamiliar(folder));
            }
            let alone = self.versions.alone(name)?;
            let files = match fs::read(folder.join(FILES)) {
                Err(error) if error.kind() == io::ErrorKind::NotFound => Files::default(),
                list => serde_json::from_slice(&list?).map_err(io::Error::from)?,
            };
            let own = own_files(&folder)?;
            let app = self.versions.app(name);
            if let Some(stranger) = files.stranger(&app)? {
                return Err(Error::Unfamiliar(stranger));
            }
            // From here on it is incomplete, also when this is cut short.
            self.mark(name, Stage::Removing);
            self.save()?;
            files.remove(&app)?;
            if app.is_dir() {
                fs::remove_dir(&app)?;
            }
            drop(alone);
            // The `id` goes last, so that an interrupted removal can be told from a stranger's folder.
            for file in own.iter().map(String::as_str).chain([FILES, ID]) {
                match fs::remove_file(folder.join(file)) {
                    Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error.into()),
                    _ => {}
                }
            }
            fs::remove_dir(&folder)?;
        }
        self.forget(name);
        Ok(())
    }
}

/// The files beside `app` that may go before the last two. Fails when there is anything else.
fn own_files(folder: &Path) -> Result<Vec<String>, Error> {
    let mut own = Vec::new();
    for entry in fs::read_dir(folder)? {
        let entry = entry?;
        let name = entry.file_name().into_string().unwrap_or_default();
        if [APP, FILES, ID].contains(&name.as_str()) {
            continue;
        }
        // An updater that was cut short leaves the last one.
        let ready = name.strip_prefix(READY).is_some_and(|id| {
            id.len() == 32 && fs::read_to_string(entry.path()).is_ok_and(|text| text.is_empty() || text == id)
        });
        if !entry.file_type()?.is_file() || !(ready || [IN_USE, STARTING].contains(&name.as_str())) {
            return Err(Error::Unfamiliar(entry.path()));
        }
        own.push(name);
    }
    Ok(own)
}

#[cfg(target_os = "linux")]
impl Space {
    /// The user removes the app: every version goes, also the one in use, on the terms of [`Versions::remove`].
    /// Returns what stays.
    pub fn remove_all(mut self) -> Result<Vec<PathBuf>, Error> {
        // First: from here on none of them is started.
        (self.state.current, self.state.previous) = (None, None);
        self.save()?;
        let names: Vec<_> = self.state.versions.iter().map(|entry| entry.name.clone()).collect();
        let mut left = Vec::new();
        for name in names {
            match self.remove(&name) {
                Ok(()) => {}
                Err(Error::Unfamiliar(path)) => left.push(path),
                Err(error) => {
                    log::warn!("{name}: {error}");
                    left.push(self.versions.root.join(name));
                }
            }
        }
        if self.state.versions.is_empty() {
            for file in [STATE, "updater.log", "lock"] {
                match fs::remove_file(self.versions.root.join(file)) {
                    Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error.into()),
                    _ => {}
                }
            }
            if fs::remove_dir(&self.versions.root).is_err() {
                left.push(self.versions.root.clone());
            }
        }
        Ok(left)
    }
}

/// 128 random bits, hex.
pub(crate) fn new_id() -> String {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).expect("the system has a random source");
    files::hex(&bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Place {
        dir: tempfile::TempDir,
        versions: Versions,
    }

    impl Place {
        fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            let protected = vec![dir.path().join("data"), dir.path().join("courses")];
            Self { versions: Versions::new(dir.path().join("versions"), protected), dir }
        }

        /// Patient, as programs that other tests start have the lock for a moment too.
        fn enter(&self) -> Space {
            self.versions.enter(Duration::from_secs(5)).unwrap()
        }

        /// A complete version made of empty programs.
        fn add(&self, version: &str) -> String {
            let mut space = self.enter();
            let name = space.prepare(&version.parse().unwrap()).unwrap();
            let layout = Layout::of(&self.versions.app(&name));
            fs::create_dir_all(layout.app.parent().unwrap()).unwrap();
            for program in [layout.app, layout.updater] {
                fs::write(program, "").unwrap();
            }
            space.finish(&name).unwrap();
            name
        }

        fn has(&self, name: &str) -> bool {
            self.versions.root.join(name).exists()
        }

        fn starts(&self, own: &str) -> Option<String> {
            self.versions.name_of(&self.versions.to_start(&own.parse().unwrap())?)
        }
    }

    #[test]
    fn one_step_changes_the_version_in_use() {
        let place = Place::new();
        assert_eq!(place.starts("0.1.0"), None, "nothing is there, not even the folder");
        let second = place.add("0.2.0");
        assert_eq!(place.starts("0.1.0"), None, "complete, but not in use");
        place.enter().switch(&second).unwrap();
        assert_eq!(place.starts("0.1.0"), Some(second.clone()));
        assert_eq!(place.starts("0.3.0"), None, "the user installed a newer one by hand");

        let third = place.add("0.3.0");
        place.enter().switch(&third).unwrap();
        assert_eq!(place.starts("0.1.0"), Some(third.clone()));
        // The one in use is damaged: the one before it still works.
        fs::remove_file(Layout::of(&place.versions.app(&third)).app).unwrap();
        assert_eq!(place.starts("0.1.0"), Some(second));
    }

    #[test]
    fn the_user_removes_what_is_not_needed_and_nothing_else_does() {
        let place = Place::new();
        let names = ["0.2.0", "0.3.0", "0.4.0", "0.5.0"].map(|version| place.add(version));
        for name in &names[..3] {
            place.enter().switch(name).unwrap();
        }
        let need = |place: &Place| -> Vec<_> {
            place.versions.list().unwrap().into_iter().map(|kept| (kept.version.minor, kept.need)).collect()
        };
        let (current, previous) = (Some(Need::Current), Some(Need::Previous));
        assert_eq!(need(&place), [(5, None), (4, current), (3, previous), (2, None)]);

        let running = place.versions.hold(&place.versions.app(&names[0])).unwrap();
        assert_eq!(need(&place)[3], (2, Some(Need::Running)));
        for name in &names[..3] {
            assert!(matches!(place.versions.remove(name), Err(Error::Running)), "{name}");
        }
        drop(running);
        assert!(names.iter().all(|name| place.has(name)));
        place.versions.note_start(&names[0]).unwrap();
        fs::write(place.versions.root.join(&names[0]).join(format!("{READY}{}", "a".repeat(32))), "").unwrap();
        for name in [&names[0], &names[3]] {
            place.versions.remove(name).unwrap();
            assert!(!place.has(name));
        }
        assert_eq!(need(&place), [(4, current), (3, previous)]);
        assert!(place.versions.hold(place.dir.path()).is_none(), "not one of these");
    }

    #[test]
    fn a_version_with_anything_else_in_it_stays() {
        let place = Place::new();
        for stranger in ["app/courses/demo/note.md", "note.md", "ready-mine", "starting/note.md", "app/changed"] {
            let mut space = place.enter();
            let name = space.prepare(&"0.2.0".parse().unwrap()).unwrap();
            let app = place.versions.app(&name);
            fs::create_dir_all(&app).unwrap();
            fs::write(app.join("changed"), "before").unwrap();
            space.finish(&name).unwrap();
            drop(space);
            let folder = place.versions.root.join(&name);
            let stranger = match stranger.strip_prefix("app/") {
                Some(inside) => app.join(inside),
                None => folder.join(stranger),
            };
            fs::create_dir_all(stranger.parent().unwrap()).unwrap();
            fs::write(&stranger, "使用者的筆記").unwrap();
            let before = Files::of(&folder).unwrap();
            assert!(matches!(place.versions.remove(&name), Err(Error::Unfamiliar(_))), "{}", stranger.display());
            fs::remove_file(folder.join(IN_USE)).unwrap_or_default();
            let mut after = before.clone();
            after.0.remove(Path::new(IN_USE));
            assert_eq!(Files::of(&folder).unwrap(), after, "nothing of it is touched");
        }
    }

    #[test]
    fn only_listed_folders_of_ours_are_removed() {
        let place = Place::new();
        let swapped = place.add("0.4.0");
        let folder = place.versions.root.join(&swapped);
        fs::create_dir(place.versions.root.join("0.9.0-unlisted")).unwrap();
        // Someone put another folder where a listed one was.
        fs::remove_dir_all(&folder).unwrap();
        fs::create_dir(&folder).unwrap();
        fs::write(folder.join("notes.md"), "keep").unwrap();
        assert!(matches!(place.versions.remove(&swapped), Err(Error::Unfamiliar(_))));
        place.versions.remove("0.9.0-unlisted").unwrap();
        for kept in ["0.9.0-unlisted", &format!("{swapped}/notes.md")] {
            assert!(place.has(kept), "{kept}");
        }
    }

    #[test]
    fn an_interrupted_removal_is_never_started_and_can_be_finished() {
        let place = Place::new();
        let name = place.add("0.2.0");
        let mut space = place.enter();
        space.mark(&name, Stage::Removing);
        space.save().unwrap();
        fs::remove_file(Layout::of(&place.versions.app(&name)).app).unwrap();
        drop(space);
        assert_eq!(place.starts("0.1.0"), None);
        place.versions.remove(&name).unwrap();
        assert!(!place.has(&name));
    }

    #[test]
    fn a_broken_version_gives_way_to_the_best_that_worked() {
        let place = Place::new();
        let names = ["0.2.0", "0.3.0", "0.4.0"].map(|version| place.add(version));
        for name in &names {
            place.enter().switch(name).unwrap();
        }
        place.add("0.5.0");
        for (broken, next) in [(2, Some(1)), (1, Some(0)), (0, None)] {
            place.enter().give_up(&names[broken]).unwrap();
            assert_eq!(place.starts("0.1.0"), next.map(|next: usize| names[next].clone()), "never one not tried");
        }
        assert!(names.iter().all(|name| place.has(name)));
    }

    #[test]
    fn nothing_happens_when_courses_are_in_the_way() {
        for (root, courses) in [("versions", "versions/x/courses"), ("courses/versions", "courses")] {
            let dir = tempfile::tempdir().unwrap();
            let note = dir.path().join(courses).join("demo/notes/001.md");
            fs::create_dir_all(note.parent().unwrap()).unwrap();
            fs::write(&note, "使用者的筆記").unwrap();
            let versions = Versions::new(dir.path().join(root), vec![dir.path().join(courses)]);
            assert!(matches!(versions.enter(Duration::ZERO), Err(Error::Overlap(_))), "{root}");
            #[cfg(unix)]
            {
                let link = dir.path().join("link");
                std::os::unix::fs::symlink(dir.path().join(courses), &link).unwrap();
                let versions = Versions::new(dir.path().join(root), vec![link]);
                assert!(matches!(versions.enter(Duration::ZERO), Err(Error::Overlap(_))), "{root} behind a link");
            }
            assert_eq!(fs::read_to_string(&note).unwrap(), "使用者的筆記");
        }
    }

    #[test]
    fn a_list_that_makes_no_sense_changes_nothing() {
        let place = Place::new();
        let name = place.add("0.2.0");
        for text in ["{", r#"{"schema":1,"current":"gone","previous":null,"versions":[]}"#] {
            fs::write(place.versions.root.join(STATE), text).unwrap();
            assert_eq!(place.starts("0.1.0"), None);
            assert!(place.versions.enter(Duration::ZERO).is_err());
            assert!(place.has(&name));
        }
        let outside = r#"{"schema":1,"current":null,"previous":null,
            "versions":[{"name":"../data","id":"","version":"0.2.0","stage":"ready"}]}"#;
        fs::write(place.versions.root.join(STATE), outside).unwrap();
        assert!(place.versions.enter(Duration::ZERO).is_err());
        drop(place.dir);
    }

    #[test]
    fn two_processes_take_turns() {
        let place = Place::new();
        let space = place.enter();
        assert!(matches!(place.versions.enter(Duration::from_millis(60)), Err(Error::Busy)));
        drop(space);
        place.enter();
    }
}
