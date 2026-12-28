//! Keeping the user's data apart from the programs, and moving it out when it is not.

use std::{
    fs::{self, File},
    io::{self, ErrorKind},
    path::{Path, PathBuf},
};

use crate::{
    Versions,
    files::{Files, Kind, Made},
};

#[derive(Debug, thiserror::Error)]
pub enum CopyError {
    /// The user has to choose another place.
    #[error("the new folder and {0} are inside one another")]
    Overlap(PathBuf),
    #[error("the copy is not the same as the original")]
    Differs,
    #[error("cannot copy: {0}")]
    Io(#[from] io::Error),
}

impl Versions {
    /// The folder of programs that keeps `folder` from holding the user's data; `None` when it is fine. `installed` is
    /// the app the user installed. Its folder and those of the versions come and go with the programs.
    pub fn in_the_way(&self, folder: &Path, installed: Option<&Path>) -> Option<PathBuf> {
        let folder = resolve(folder);
        let root = resolve(self.root());
        if overlap(&folder, &root) {
            return Some(root);
        }
        installed.map(resolve).filter(|installed| folder.starts_with(installed))
    }
}

pub(crate) fn overlap(one: &Path, other: &Path) -> bool {
    one.starts_with(other) || other.starts_with(one)
}

/// `path` without links, also when its last parts do not exist yet.
pub(crate) fn resolve(path: &Path) -> PathBuf {
    let path = std::path::absolute(path).unwrap_or_else(|_| path.to_owned());
    for existing in path.ancestors() {
        if let Ok(real) = existing.canonicalize() {
            return path.strip_prefix(existing).map_or(real.clone(), |rest| real.join(rest));
        }
    }
    path
}

/// Copies everything in `from` into a new folder in `chosen`, or into `chosen` itself when that is empty, and compares
/// the two. Returns the copy's folder. `from` is only read; a copy that fails is taken back. Nothing may write to
/// `from` meanwhile.
pub fn copy_data(from: &Path, chosen: &Path) -> Result<PathBuf, CopyError> {
    let (real_from, real_chosen) = (resolve(from), resolve(chosen));
    if overlap(&real_from, &real_chosen) {
        return Err(CopyError::Overlap(real_from));
    }
    let mut made = Made::default();
    let copied = copy(&real_from, chosen, &mut made);
    if copied.is_err() {
        made.undo();
    }
    copied
}

fn copy(from: &Path, chosen: &Path, made: &mut Made) -> Result<PathBuf, CopyError> {
    let to = if fs::read_dir(chosen)?.next().is_none() { chosen.to_owned() } else { new_folder(chosen, made)? };
    let files = Files::of(from)?;
    copy_files(&files, from, &to, true, made)?;
    // Reads both again: what is on the disk is compared, and a change to the original meanwhile is noticed.
    if Files::of(from)? != files || Files::of(&to)? != files {
        return Err(CopyError::Differs);
    }
    Ok(to)
}

/// Copies what is listed from one folder to another, which exists. Without `sync` the caller makes sure that it is on
/// the disk: thousands of small files take long one by one.
pub(crate) fn copy_files(files: &Files, from: &Path, to: &Path, sync: bool, made: &mut Made) -> io::Result<()> {
    for (path, kind) in &files.0 {
        let (source, target) = (from.join(path), to.join(path));
        match kind {
            Kind::Folder => {
                fs::create_dir(&target)?;
                made.add(&target);
            }
            Kind::File { .. } => {
                let mut new = File::create_new(&target)?;
                made.add(&target);
                let mut old = File::open(&source)?;
                io::copy(&mut old, &mut new)?;
                let meta = old.metadata()?;
                new.set_modified(meta.modified()?)?;
                new.set_permissions(meta.permissions())?;
                if sync {
                    new.sync_all()?;
                }
            }
            Kind::Link(place) => {
                #[cfg(unix)]
                std::os::unix::fs::symlink(place, &target)?;
                #[cfg(not(unix))]
                return Err(io::Error::other(format!("{} is a link to {}", source.display(), place.display())));
                #[cfg(unix)]
                made.add(&target);
            }
        }
    }
    // Last, so that a folder nobody may write to can still be filled.
    #[cfg(unix)]
    for (path, _) in files.0.iter().filter(|(_, kind)| **kind == Kind::Folder) {
        fs::set_permissions(to.join(path), fs::metadata(from.join(path))?.permissions())?;
    }
    Ok(())
}

fn new_folder(chosen: &Path, made: &mut Made) -> io::Result<PathBuf> {
    for n in 1.. {
        let name = if n == 1 { "Marginalia 課程".to_owned() } else { format!("Marginalia 課程 {n}") };
        let folder = chosen.join(name);
        match fs::create_dir(&folder) {
            Err(error) if error.kind() == ErrorKind::AlreadyExists && n < 1000 => {}
            Err(error) => return Err(error),
            Ok(()) => {
                made.add(&folder);
                return Ok(folder);
            }
        }
    }
    unreachable!("the loop returns")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn note(folder: &Path) -> PathBuf {
        let note = folder.join("demo/notes/001.md");
        fs::create_dir_all(note.parent().unwrap()).unwrap();
        fs::write(&note, "使用者的筆記").unwrap();
        fs::write(folder.join("demo/empty"), "").unwrap();
        fs::create_dir_all(folder.join(".recordings/x")).unwrap();
        note
    }

    #[test]
    fn data_never_goes_where_programs_are() {
        let dir = tempfile::tempdir().unwrap();
        let at = |path: &str| dir.path().join(path);
        fs::create_dir_all(at("installed")).unwrap();
        fs::create_dir_all(at("versions/0.2.0-x/app")).unwrap();
        let versions = Versions::new(at("versions"), vec![]);
        let refused = |path: &str| versions.in_the_way(&at(path), Some(&at("installed"))).is_some();
        for path in ["versions", "versions/0.2.0-x/app/courses", "versions/new", "installed", "installed/courses", "."]
        {
            assert!(refused(path), "{path}");
        }
        for path in ["courses", "versions-of-mine", "installed too"] {
            assert!(!refused(path), "{path}");
        }
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(at("versions/0.2.0-x"), at("link")).unwrap();
            assert!(refused("link/courses"));
        }
    }

    #[test]
    fn moving_out_copies_and_leaves_the_original() {
        let dir = tempfile::tempdir().unwrap();
        let from = dir.path().join("versions/0.2.0-x/app/courses");
        let original = note(&from);
        let before = Files::of(&from).unwrap();
        let chosen = dir.path().join("Documents");
        fs::create_dir(&chosen).unwrap();
        assert_eq!(copy_data(&from, &chosen).unwrap(), chosen, "it was empty");
        assert_eq!(Files::of(&chosen).unwrap(), before);
        assert_eq!(
            original.metadata().unwrap().modified().unwrap(),
            chosen.join("demo/notes/001.md").metadata().unwrap().modified().unwrap()
        );

        fs::write(chosen.join("mine.txt"), "keep").unwrap();
        let second = copy_data(&from, &chosen).unwrap();
        assert_eq!(second, chosen.join("Marginalia 課程"));
        assert_ne!(copy_data(&from, &chosen).unwrap(), second);
        assert_eq!(fs::read_to_string(chosen.join("mine.txt")).unwrap(), "keep");
        assert_eq!(Files::of(&from).unwrap(), before);
        assert!(matches!(copy_data(&from, &from.join("demo")), Err(CopyError::Overlap(_))));
    }

    #[cfg(unix)]
    #[test]
    fn a_copy_that_fails_is_taken_back() {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = tempfile::tempdir().unwrap();
        let from = dir.path().join("courses");
        note(&from);
        // Neither a file nor a folder: it cannot be copied.
        let _socket = std::os::unix::net::UnixListener::bind(from.join("socket")).unwrap();
        let chosen = dir.path().join("Documents");
        fs::create_dir(&chosen).unwrap();
        fs::write(chosen.join("mine.txt"), "keep").unwrap();
        assert!(copy_data(&from, &chosen).is_err());
        assert_eq!(fs::read_dir(&chosen).unwrap().count(), 1);

        fs::remove_file(from.join("socket")).unwrap();
        fs::set_permissions(&chosen, fs::Permissions::from_mode(0o500)).unwrap();
        let refused = copy_data(&from, &chosen);
        fs::set_permissions(&chosen, fs::Permissions::from_mode(0o700)).unwrap();
        assert!(refused.is_err() || rustix::process::geteuid().is_root());
        assert_eq!(fs::read_to_string(from.join("demo/notes/001.md")).unwrap(), "使用者的筆記");
    }
}
