//! What a folder holds, so that exactly that can be deleted or copied, and nothing somebody else put there.

use std::{
    collections::BTreeMap,
    fs::{self, File},
    io::{self, ErrorKind, Read as _},
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Kind {
    Folder,
    File {
        size: u64,
        sha256: String,
    },
    /// Where it points.
    Link(PathBuf),
}

/// By path below the folder; a folder comes before what is in it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub(crate) struct Files(pub BTreeMap<PathBuf, Kind>);

impl Files {
    /// Everything below `root`, which may be missing. Links are listed, never followed.
    pub fn of(root: &Path) -> io::Result<Self> {
        let mut files = Self::default();
        walk(root, Path::new(""), &mut |path, full, meta| {
            files.0.insert(path, kind(full, meta)?);
            Ok(())
        })?;
        Ok(files)
    }

    /// The first thing below `root` that is not in this list or differs from it. What is missing does not matter.
    pub fn stranger(&self, root: &Path) -> io::Result<Option<PathBuf>> {
        let mut stranger = None;
        walk(root, Path::new(""), &mut |path, full, meta| {
            if stranger.is_none() && !self.0.get(&path).is_some_and(|known| same(known, full, meta)) {
                stranger = Some(full.to_owned());
            }
            Ok(())
        })?;
        Ok(stranger)
    }

    /// Deletes what is listed, and never a folder that still has something else in it.
    pub fn remove(&self, root: &Path) -> io::Result<()> {
        for (path, kind) in self.0.iter().rev() {
            // A folder that is a link by now leads to somebody else's files.
            let parents = path.ancestors().skip(1).filter(|above| !above.as_os_str().is_empty());
            for above in parents.map(|above| root.join(above)) {
                if above.symlink_metadata().is_ok_and(|meta| !meta.is_dir()) {
                    return Err(io::Error::other(format!("{} is no folder any more", above.display())));
                }
            }
            let path = root.join(path);
            let meta = match path.symlink_metadata() {
                Err(error) if error.kind() == ErrorKind::NotFound => continue,
                meta => meta?,
            };
            match kind {
                Kind::Folder => fs::remove_dir(&path)?,
                // Once more, right before: someone may have used the folder meanwhile.
                _ if !same(kind, &path, &meta) => {
                    return Err(io::Error::other(format!("{} has changed", path.display())));
                }
                _ => fs::remove_file(&path)?,
            }
        }
        Ok(())
    }
}

#[cfg(target_os = "linux")]
impl Files {
    /// Deletes what is listed and unchanged, wherever something else is, and returns what is left.
    pub fn clear(&self, root: &Path) -> io::Result<Vec<PathBuf>> {
        let mut folders = Vec::new();
        for (path, _) in self.0.iter().filter(|(_, kind)| **kind == Kind::Folder) {
            // What is in a folder that is a link by now is not ours.
            let real = path.ancestors().filter(|path| !path.as_os_str().is_empty());
            if real.into_iter().all(|path| root.join(path).symlink_metadata().is_ok_and(|meta| meta.is_dir())) {
                folders.push(path.as_path());
            }
        }
        for (path, kind) in self.0.iter().filter(|(_, kind)| **kind != Kind::Folder) {
            let parent = path.parent().unwrap_or(Path::new(""));
            let full = root.join(path);
            if (parent.as_os_str().is_empty() || folders.contains(&parent)) && is(kind, &full) {
                fs::remove_file(full)?;
            }
        }
        for folder in folders.iter().rev() {
            match fs::remove_dir(root.join(folder)) {
                Err(error) if error.kind() != ErrorKind::DirectoryNotEmpty => return Err(error),
                _ => {}
            }
        }
        self.others(root, |known, path| *known == Kind::Folder && is(known, path))
    }

    /// Everything below `root` that is not listed or has changed; of a folder that is not listed, only itself.
    pub fn strangers(&self, root: &Path) -> io::Result<Vec<PathBuf>> {
        self.others(root, is)
    }

    fn others(&self, root: &Path, ours: impl Fn(&Kind, &Path) -> bool) -> io::Result<Vec<PathBuf>> {
        let mut others: Vec<PathBuf> = Vec::new();
        walk(root, Path::new(""), &mut |path, full, _| {
            let inside = others.last().is_some_and(|other| full.starts_with(other));
            if !inside && !self.0.get(&path).is_some_and(|known| ours(known, full)) {
                others.push(full.to_owned());
            }
            Ok(())
        })?;
        Ok(others)
    }
}

/// Whether what is at `path` is still `known`.
#[cfg(target_os = "linux")]
pub(crate) fn is(known: &Kind, path: &Path) -> bool {
    path.symlink_metadata().is_ok_and(|meta| same(known, path, &meta))
}

/// What an operation has made so far, to take exactly that back when it fails.
#[derive(Default)]
pub(crate) struct Made(Vec<PathBuf>);

impl Made {
    pub fn add(&mut self, path: impl Into<PathBuf>) {
        self.0.push(path.into());
    }

    /// Makes `path` and the missing folders above it, up to `root`, which exists.
    pub fn folder(&mut self, root: &Path, path: &Path) -> io::Result<()> {
        if path == root || path.is_dir() {
            return Ok(());
        }
        self.folder(root, path.parent().ok_or(ErrorKind::NotFound)?)?;
        fs::create_dir(path)?;
        self.add(path);
        Ok(())
    }

    pub fn undo(self) {
        for path in self.0.iter().rev() {
            let folder = path.symlink_metadata().is_ok_and(|meta| meta.is_dir());
            if let Err(error) = if folder { fs::remove_dir(path) } else { fs::remove_file(path) } {
                log::warn!("leaving {} behind: {error}", path.display());
            }
        }
    }
}

/// The bytes of the files below `root`.
pub(crate) fn size(root: &Path) -> io::Result<u64> {
    let mut size = 0;
    walk(root, Path::new(""), &mut |_, _, meta| {
        size += if meta.is_file() { meta.len() } else { 0 };
        Ok(())
    })?;
    Ok(size)
}

type Visit<'a> = dyn FnMut(PathBuf, &Path, &fs::Metadata) -> io::Result<()> + 'a;

fn walk(root: &Path, below: &Path, visit: &mut Visit) -> io::Result<()> {
    let entries = match fs::read_dir(root.join(below)) {
        Err(error) if error.kind() == ErrorKind::NotFound && below.as_os_str().is_empty() => return Ok(()),
        entries => entries?,
    };
    for entry in entries {
        let path = below.join(entry?.file_name());
        let full = root.join(&path);
        let meta = full.symlink_metadata()?;
        visit(path.clone(), &full, &meta)?;
        if meta.is_dir() {
            walk(root, &path, visit)?;
        }
    }
    Ok(())
}

pub(crate) fn kind(path: &Path, meta: &fs::Metadata) -> io::Result<Kind> {
    if meta.is_dir() {
        Ok(Kind::Folder)
    } else if meta.is_file() {
        Ok(Kind::File { size: meta.len(), sha256: digest(path)? })
    } else if meta.is_symlink() {
        Ok(Kind::Link(fs::read_link(path)?))
    } else {
        Err(io::Error::other(format!("{} is neither a file nor a folder", path.display())))
    }
}

fn same(known: &Kind, path: &Path, meta: &fs::Metadata) -> bool {
    // The size first: it is cheap.
    !matches!(known, Kind::File { size, .. } if *size != meta.len()) && kind(path, meta).is_ok_and(|now| now == *known)
}

fn digest(path: &Path) -> io::Result<String> {
    let mut file = File::open(path)?;
    let mut hash = Sha256::new();
    let mut buffer = vec![0; 1 << 20];
    loop {
        match file.read(&mut buffer)? {
            0 => return Ok(hex(&hash.finalize())),
            read => hash.update(&buffer[..read]),
        }
    }
}

pub(crate) fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_is_listed_and_unchanged_is_deleted() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("app");
        let make = |path: &str, text: &str| {
            let path = root.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        };
        make("bin/run", "program");
        make("lib/a/b", "library");
        let listed = Files::of(&root).unwrap();
        assert_eq!(listed.stranger(&root).unwrap(), None);
        assert_eq!(size(&root).unwrap(), 14);

        make("lib/a/note.md", "使用者的筆記");
        assert_eq!(listed.stranger(&root).unwrap(), Some(root.join("lib/a/note.md")));
        assert!(listed.remove(&root).is_err(), "even when nobody looked first");
        assert_eq!(fs::read_to_string(root.join("lib/a/note.md")).unwrap(), "使用者的筆記");
        fs::remove_file(root.join("lib/a/note.md")).unwrap();

        make("bin/run", "PROGRAM");
        assert_eq!(listed.stranger(&root).unwrap(), Some(root.join("bin/run")));
        assert!(listed.remove(&root).is_err());
        assert!(root.join("bin/run").exists());
        make("bin/run", "program");
        listed.remove(&root).unwrap();
        assert_eq!(fs::read_dir(&root).unwrap().count(), 0);
        listed.remove(&root).unwrap();
        assert_eq!(listed.stranger(&dir.path().join("nothing")).unwrap(), None);
    }

    #[cfg(unix)]
    #[test]
    fn links_are_not_followed() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir.path().join("courses")).unwrap();
        fs::write(dir.path().join("courses/note.md"), "使用者的筆記").unwrap();
        let root = dir.path().join("app");
        fs::create_dir_all(root.join("courses")).unwrap();
        fs::write(root.join("courses/note.md"), "使用者的筆記").unwrap();
        let listed = Files::of(&root).unwrap();
        fs::remove_dir_all(root.join("courses")).unwrap();
        std::os::unix::fs::symlink(dir.path().join("courses"), root.join("courses")).unwrap();
        assert_eq!(listed.stranger(&root).unwrap(), Some(root.join("courses")));
        assert!(listed.remove(&root).is_err());
        assert!(dir.path().join("courses/note.md").exists());
    }
}
