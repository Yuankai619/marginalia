//! The downloaded versions, each in a folder of its own, and one small file that says which is in use.
//!
//! ```text
//! <root>/state.json                  replaced in one step; decides everything
//! <root>/lock
//! <root>/0.2.0-3f9c…/id              the folder is the one in the list
//! <root>/0.2.0-3f9c…/app             the app folder (`Marginalia.app` on macOS)
//! ```
//!
//! The app the user installed is not in here and is never changed: it starts the version in use when that is newer
//! ([`Versions::to_start`]), and is what is left when nothing here can be used. Only folders in the list are ever
//! deleted, and only when their `id` agrees.

use std::{
    fs::{self, File, TryLockError},
    io::{self, Write as _},
    path::{Path, PathBuf},
    thread,
    time::{Duration, Instant},
};

use semver::Version;
use serde::{Deserialize, Serialize};

use crate::{Error, install::Layout, private};

const STATE: &str = "state.json";
const ID: &str = "id";
const APP: &str = if cfg!(target_os = "macos") { "Marginalia.app" } else { "app" };

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Stage {
    Preparing,
    /// Verified and complete.
    Ready,
    Removing,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Entry {
    /// The folder's name in the root.
    name: String,
    id: String,
    version: Version,
    stage: Stage,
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
        if !private::is_private(&self.root).unwrap_or(false) {
            return None;
        }
        let state = State::read(&self.root).inspect_err(|error| log::error!("versions: {error}")).ok()?;
        let names = [&state.current, &state.previous].into_iter().flatten();
        let mut usable = names.filter_map(|name| state.find(name)).filter(|entry| {
            entry.stage == Stage::Ready && entry.version > *own && self.is_ours(entry) && {
                let layout = Layout::of(&self.app(&entry.name));
                layout.app.is_file() && layout.updater.is_file()
            }
        });
        usable.next().map(|entry| self.app(&entry.name))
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
            if path.starts_with(&root) || root.starts_with(&path) {
                return Err(Error::Overlap(path));
            }
        }
        Ok(())
    }

    /// Lists a version whose app folder `fill` makes. For tests, which have no signed archive.
    #[doc(hidden)]
    pub fn add_for_test(&self, version: &Version, fill: impl FnOnce(&Path)) -> Result<String, Error> {
        let mut space = self.enter(Duration::ZERO)?;
        let name = space.prepare(version)?;
        fill(&self.app(&name));
        space.finish(&name)?;
        Ok(name)
    }

    /// Removes versions no longer needed. `running` is the app folder this process belongs to.
    pub fn clean(&self, running: &Path) -> Result<(), Error> {
        if !self.root.is_dir() {
            return Ok(());
        }
        self.enter(Duration::ZERO)?.clean(self.name_of(running).as_deref());
        Ok(())
    }
}

/// `path` without links, also when its last parts do not exist yet.
fn resolve(path: &Path) -> PathBuf {
    let path = std::path::absolute(path).unwrap_or_else(|_| path.to_owned());
    for existing in path.ancestors() {
        if let Ok(real) = existing.canonicalize() {
            return path.strip_prefix(existing).map_or(real.clone(), |rest| real.join(rest));
        }
    }
    path
}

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
        let entry = Entry { name: name.clone(), id: id.clone(), version: version.clone(), stage: Stage::Preparing };
        self.state.versions.push(entry);
        // Listed first: a folder nobody knows of would stay for ever.
        self.save()?;
        let folder = self.versions.root.join(&name);
        private::create(&folder)?;
        fs::write(folder.join(ID), id)?;
        Ok(name)
    }

    fn mark(&mut self, name: &str, stage: Stage) {
        self.state.versions.iter_mut().filter(|entry| entry.name == name).for_each(|entry| entry.stage = stage);
    }

    pub fn finish(&mut self, name: &str) -> io::Result<()> {
        self.mark(name, Stage::Ready);
        self.save()
    }

    /// The app folder of a complete version.
    pub fn ready(&self, name: &str) -> Option<PathBuf> {
        let entry = self.state.find(name).filter(|entry| entry.stage == Stage::Ready)?;
        self.versions.is_ours(entry).then(|| self.versions.app(name))
    }

    /// Makes `name` the version in use. `before` is what ran until now, if it is one of these.
    pub fn switch(&mut self, name: &str, before: Option<String>) -> io::Result<()> {
        let old = self.state.clone();
        self.state.previous = before.filter(|before| before != name && self.state.find(before).is_some());
        self.state.current = Some(name.to_owned());
        self.save().inspect_err(|_| self.state = old)
    }

    /// Removes everything in the list but the version in use, the one before it and the one that is running.
    pub fn clean(&mut self, running: Option<&str>) {
        let kept = [self.state.current.as_deref(), self.state.previous.as_deref(), running];
        let names = self.state.versions.iter().map(|entry| entry.name.clone());
        let unused: Vec<String> = names.filter(|name| !kept.contains(&Some(name.as_str()))).collect();
        for name in unused {
            self.discard(&name);
        }
    }

    /// Removes one listed folder. Whatever is not certainly ours stays.
    pub fn discard(&mut self, name: &str) {
        let Some(entry) = self.state.find(name).cloned() else {
            return;
        };
        if [&self.state.current, &self.state.previous].contains(&&Some(entry.name.clone())) {
            return;
        }
        let folder = self.versions.root.join(name);
        // An empty one was cut short before it had an `id`, or after it lost it.
        let gone = fs::remove_dir(&folder).is_ok()
            || matches!(folder.symlink_metadata(), Err(error) if error.kind() == io::ErrorKind::NotFound);
        if !gone {
            if let Err(error) = self.versions.check_apart() {
                return log::warn!("leaving {} alone: {error}", folder.display());
            }
            if !self.versions.is_ours(&entry) {
                return log::warn!("leaving {} alone: it is not the folder in the list", folder.display());
            }
            // From here on it is incomplete, also when this is cut short.
            self.mark(name, Stage::Removing);
            if let Err(error) = self.save().and_then(|()| remove(&folder)) {
                return log::warn!("could not remove {}: {error}", folder.display());
            }
        }
        self.state.versions.retain(|entry| entry.name != name);
        if let Err(error) = self.save() {
            log::warn!("versions: {error}");
        }
    }
}

/// The `id` goes last, so that an interrupted removal can be told from a stranger's folder and finished later.
fn remove(folder: &Path) -> io::Result<()> {
    for entry in fs::read_dir(folder)? {
        let entry = entry?;
        if entry.file_name() == ID {
            continue;
        }
        if entry.file_type()?.is_dir() { fs::remove_dir_all(entry.path())? } else { fs::remove_file(entry.path())? }
    }
    fs::remove_file(folder.join(ID))?;
    fs::remove_dir(folder)
}

/// 128 random bits, hex.
pub(crate) fn new_id() -> String {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).expect("the system has a random source");
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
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

        fn enter(&self) -> Space {
            self.versions.enter(Duration::ZERO).unwrap()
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
        place.enter().switch(&second, None).unwrap();
        assert_eq!(place.starts("0.1.0"), Some(second.clone()));
        assert_eq!(place.starts("0.3.0"), None, "the user installed a newer one by hand");

        let third = place.add("0.3.0");
        place.enter().switch(&third, Some(second.clone())).unwrap();
        assert_eq!(place.starts("0.1.0"), Some(third.clone()));
        // The one in use is damaged: the one before it still works.
        fs::remove_file(Layout::of(&place.versions.app(&third)).app).unwrap();
        assert_eq!(place.starts("0.1.0"), Some(second));
    }

    #[test]
    fn a_way_back_is_always_kept() {
        let place = Place::new();
        let names: Vec<_> = ["0.2.0", "0.3.0", "0.4.0"].map(|version| place.add(version)).into();
        place.enter().switch(&names[0], None).unwrap();
        place.enter().switch(&names[1], Some(names[0].clone())).unwrap();
        place.enter().switch(&names[2], Some(names[1].clone())).unwrap();
        place.enter().clean(Some(&names[2]));
        assert_eq!(names.iter().map(|name| place.has(name)).collect::<Vec<_>>(), [false, true, true]);
    }

    #[test]
    fn only_listed_folders_of_ours_are_removed() {
        let place = Place::new();
        let (used, stale, swapped) = (place.add("0.2.0"), place.add("0.3.0"), place.add("0.4.0"));
        place.enter().switch(&used, None).unwrap();
        fs::write(place.versions.root.join("unrelated.txt"), "keep").unwrap();
        fs::create_dir(place.versions.root.join("0.9.0-unlisted")).unwrap();
        // Someone put another folder where a listed one was.
        fs::remove_dir_all(place.versions.root.join(&swapped)).unwrap();
        fs::create_dir(place.versions.root.join(&swapped)).unwrap();
        fs::write(place.versions.root.join(&swapped).join("notes.md"), "keep").unwrap();
        place.enter().clean(None);
        assert!(!place.has(&stale));
        for kept in [&used, "unrelated.txt", "0.9.0-unlisted", &format!("{swapped}/notes.md")] {
            assert!(place.has(kept), "{kept}");
        }
    }

    #[test]
    fn an_interrupted_removal_is_finished_and_never_started() {
        let place = Place::new();
        let name = place.add("0.2.0");
        let mut space = place.enter();
        space.mark(&name, Stage::Removing);
        space.save().unwrap();
        fs::remove_dir_all(place.versions.app(&name)).unwrap();
        drop(space);
        assert_eq!(place.starts("0.1.0"), None);
        place.enter().clean(None);
        assert!(!place.has(&name));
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
