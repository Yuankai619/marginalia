//! Installing the app for one user on Linux, and removing it again (`install.sh`).
//!
//! A packed app has a list of its files. Installing copies what is listed, replacing deletes what the old list has, and
//! removing deletes that too. Anything else in the folder, and any file that has changed, belongs to somebody else and
//! stays where it is.

use std::{
    collections::BTreeMap,
    ffi::OsString,
    fs, io,
    path::{Path, PathBuf},
    process::{Command, ExitCode},
    time::Duration,
};

use crate::{
    Versions,
    data::resolve,
    files::{Files, Kind, NewFile, is, kind},
    install::Layout,
    versions::new_id,
};

/// The files of the app folder, except for these two.
const LIST: &str = "files.json";
/// What installing made outside of the app folder.
const OUTSIDE: &str = "outside.json";

/// Where things go.
pub struct Place {
    pub app: PathBuf,
    pub entry: PathBuf,
    pub icon: PathBuf,
    pub versions: Versions,
}

impl Place {
    pub fn usual() -> Option<Self> {
        let home = std::env::home_dir()?;
        let data = std::env::var_os("XDG_DATA_HOME").map(PathBuf::from).filter(|path| path.is_absolute());
        let data = data.unwrap_or_else(|| home.join(".local/share"));
        Some(Self {
            app: home.join(".local/opt/marginalia"),
            entry: data.join("applications/marginalia.desktop"),
            icon: data.join("icons/hicolor/512x512/apps/marginalia.png"),
            versions: Versions::new(Versions::usual_root()?, vec![data.join("marginalia")]),
        })
    }

    /// Installs the packed app in `from`, in place of an older one. Returns what was in the way and stays as it was.
    pub fn install(&self, from: &Path) -> io::Result<Vec<PathBuf>> {
        self.check()?;
        let mut left = if resolve(from) == resolve(&self.app) { Vec::new() } else { self.replace(from)? };
        left.extend(self.shortcuts()?);
        Ok(left)
    }

    /// Removes the app and every version it downloaded. Returns what stays because it is not part of them.
    pub fn uninstall(&self) -> io::Result<Vec<PathBuf>> {
        self.check()?;
        let mut left = Vec::new();
        for (path, known) in read(&self.app.join(OUTSIDE))?.unwrap_or_default().0 {
            if is(&known, &path) {
                fs::remove_file(path)?;
            } else if path.symlink_metadata().is_ok() {
                left.push(path);
            }
        }
        if self.versions.root().is_dir() {
            let removed = self.versions.enter(Duration::from_secs(5)).and_then(|space| space.remove_all());
            left.extend(removed.map_err(|error| io::Error::other(format!("downloaded versions: {error}")))?);
        }
        if self.app.is_dir() {
            left.extend(clear(&self.app)?);
        }
        Ok(left)
    }

    fn check(&self) -> io::Result<()> {
        if self.app.is_symlink() {
            return Err(io::Error::other(format!("{} is a link; nothing was changed", self.app.display())));
        }
        if runs_from(&[&self.app, self.versions.root()]) {
            return Err(io::Error::other("Marginalia is open; quit it first"));
        }
        Ok(())
    }

    fn replace(&self, from: &Path) -> io::Result<Vec<PathBuf>> {
        let files = read(&from.join(LIST))?
            .ok_or_else(|| io::Error::other(format!("{} is not a packed app", from.display())))?;
        let there = self.app.is_dir();
        if there && let Some(stranger) = others(&self.app)?.first() {
            let problem = format!("{} is not part of Marginalia; move it elsewhere first", stranger.display());
            return Err(io::Error::other(problem));
        }
        let beside = |name: &str| self.app.with_file_name(format!("marginalia-{name}-{}", &new_id()[..8]));
        let (new, old) = (beside("new"), beside("old"));
        fs::create_dir_all(self.app.parent().ok_or(io::ErrorKind::NotFound)?)?;
        let mut copied = Files::default();
        let result = self.fill(&files, from, &new, &mut copied).and_then(|()| {
            if there {
                fs::rename(&self.app, &old)?;
            }
            fs::rename(&new, &self.app).inspect_err(|_| {
                if there && let Err(error) = fs::rename(&old, &self.app) {
                    eprintln!("the version before is in {}: {error}", old.display());
                }
            })
        });
        if let Err(error) = result {
            wipe(&new, &copied)?;
            return Err(error);
        }
        if there { clear(&old) } else { Ok(Vec::new()) }
    }

    /// A complete copy, before anything that is there changes. `copied` is what has been made, also after a failure.
    fn fill(&self, files: &Files, from: &Path, new: &Path, copied: &mut Files) -> io::Result<()> {
        fs::create_dir(new)?;
        for (path, kind) in &files.0 {
            let (source, target) = (from.join(path), new.join(path));
            match kind {
                Kind::Folder => fs::create_dir(target)?,
                Kind::Link(to) => std::os::unix::fs::symlink(to, target)?,
                Kind::File { .. } => {
                    let mut old = fs::File::open(source)?;
                    let mut file = NewFile::create(&target)?;
                    let done = io::copy(&mut old, &mut file);
                    copied.0.insert(path.clone(), file.kind());
                    done?;
                    file.file.set_permissions(old.metadata()?.permissions())?;
                    continue;
                }
            }
            copied.0.insert(path.clone(), kind.clone());
        }
        if copied != files {
            return Err(io::Error::other(format!("{} is damaged; download it again", from.display())));
        }
        write(&new.join(LIST), files)?;
        if let Some(outside) = read(&self.app.join(OUTSIDE))? {
            write(&new.join(OUTSIDE), &outside)?;
        }
        rustix::fs::syncfs(fs::File::open(new)?)?;
        Ok(())
    }

    /// The entry and the icon for the application menu. One that somebody changed or made stays.
    fn shortcuts(&self) -> io::Result<Vec<PathBuf>> {
        let program = Layout::of(&self.app).app;
        let entry = fs::read_to_string(self.app.join("marginalia.desktop"))?;
        let entry = entry.replace("@PROGRAM@", &format!("\"{}\"", program.display()));
        let mut ours = read(&self.app.join(OUTSIDE))?.unwrap_or_default();
        let mut left = Vec::new();
        for (path, bytes) in [(&self.icon, fs::read(self.app.join("marginalia.png"))?), (&self.entry, entry.into())] {
            if path.symlink_metadata().is_ok() && !ours.0.get(path).is_some_and(|known| is(known, path)) {
                ours.0.remove(path);
                left.push(path.clone());
                continue;
            }
            fs::create_dir_all(path.parent().ok_or(io::ErrorKind::NotFound)?)?;
            fs::write(path, bytes)?;
            ours.0.insert(path.clone(), kind(path, &path.symlink_metadata()?)?);
            // After each: one that is not in the list would never go.
            write(&self.app.join(OUTSIDE), &ours)?;
        }
        write(&self.app.join(OUTSIDE), &ours)?;
        if let Some(folder) = self.entry.parent() {
            let _ = Command::new("update-desktop-database").arg(folder).output();
        }
        Ok(left)
    }
}

/// Lists the files of a packed app.
pub fn record(app: &Path) -> io::Result<()> {
    let mut files = Files::of(app)?;
    files.0.remove(Path::new(LIST));
    write(&app.join(LIST), &files)
}

/// Deletes the app in `folder`, as far as it is ours, and returns what stays.
fn clear(folder: &Path) -> io::Result<Vec<PathBuf>> {
    match read(&folder.join(LIST))? {
        Some(files) => wipe(folder, &files),
        None => Ok(vec![folder.to_owned()]),
    }
}

/// Deletes `files` and the lists.
fn wipe(folder: &Path, files: &Files) -> io::Result<Vec<PathBuf>> {
    let mut left = files.remove(folder)?;
    left.retain(|path| *path != folder.join(LIST) && *path != folder.join(OUTSIDE));
    // Last, so that a removal that was cut short can be finished.
    for list in [OUTSIDE, LIST] {
        match fs::remove_file(folder.join(list)) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
            _ => {}
        }
    }
    if left.is_empty() {
        fs::remove_dir(folder)?;
    }
    Ok(left)
}

/// Everything in the app folder that is not ours; all of it when there is no list.
fn others(app: &Path) -> io::Result<Vec<PathBuf>> {
    let mut others = read(&app.join(LIST))?.unwrap_or_default().strangers(app)?;
    if app.join(LIST).is_file() {
        others.retain(|path| *path != app.join(LIST) && *path != app.join(OUTSIDE));
    }
    Ok(others)
}

fn read(list: &Path) -> io::Result<Option<Files>> {
    let bytes = match fs::read(list) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        bytes => bytes?,
    };
    let files: BTreeMap<PathBuf, Kind> = serde_json::from_slice(&bytes)?;
    // Never outside of the folder it is about; the list of what is outside has whole paths.
    let outside = list.ends_with(OUTSIDE);
    let plain = |path: &Path| path.components().all(|part| matches!(part, std::path::Component::Normal(_)));
    if !files.keys().all(|path| if outside { path.is_absolute() } else { plain(path) }) {
        return Err(io::Error::other(format!("{} makes no sense", list.display())));
    }
    Ok(Some(Files(files)))
}

fn write(list: &Path, files: &Files) -> io::Result<()> {
    fs::write(list, serde_json::to_vec_pretty(files)?)
}

/// Whether a program in one of `folders` runs, other than this one.
fn runs_from(folders: &[&Path]) -> bool {
    let folders: Vec<_> = folders.iter().map(|folder| resolve(folder)).collect();
    // By number, as `/proc/self` is this one too.
    let pid = |entry: &fs::DirEntry| entry.file_name().to_str().and_then(|name| name.parse::<u32>().ok());
    let processes = fs::read_dir("/proc").into_iter().flatten().flatten();
    let processes = processes.filter(|entry| pid(entry).is_some_and(|pid| pid != std::process::id()));
    let programs = processes.filter_map(|process| fs::read_link(process.path().join("exe")).ok());
    programs.into_iter().any(|program| folders.iter().any(|folder| program.starts_with(folder)))
}

/// The commands `install.sh` and `package.py` use; `None` when `args` is none of them.
pub fn run(args: impl Iterator<Item = OsString>) -> Option<ExitCode> {
    let args: Vec<_> = args.collect();
    let place = || Place::usual().ok_or_else(|| io::Error::other("there is no home folder"));
    let result = match args.iter().map(|arg| arg.to_str()).collect::<Vec<_>>()[..] {
        [Some("--record"), _] => record(Path::new(&args[1])).map(|()| Vec::new()),
        [Some("--install"), _] => place().and_then(|place| {
            let left = place.install(Path::new(&args[1]))?;
            println!("Installed in {}. Open Marginalia from the application menu.", place.app.display());
            Ok(left)
        }),
        [Some("--uninstall")] => place().and_then(|place| {
            let left = place.uninstall()?;
            println!("Removed. Your courses and settings are still there.");
            Ok(left)
        }),
        _ => return None,
    };
    Some(match result {
        Ok(left) => {
            for path in left {
                println!("Left alone, because it is not part of Marginalia: {}", path.display());
            }
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    })
}
