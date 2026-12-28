//! What a folder of ours consists of, so that exactly that can be deleted, and nothing somebody else put there.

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

    /// Deletes what is listed and unchanged, wherever something else is, and returns what is left.
    pub fn remove(&self, root: &Path) -> io::Result<Vec<PathBuf>> {
        // What is in a folder that is a link by now is not ours.
        if root.is_symlink() {
            return Ok(vec![root.to_owned()]);
        }
        let real = |path: &Path| root.join(path).symlink_metadata().is_ok_and(|meta| meta.is_dir());
        let within = |path: &Path| path.ancestors().skip(1).all(|above| above.as_os_str().is_empty() || real(above));
        for (path, known) in self.0.iter().rev().filter(|(path, _)| within(path)) {
            let full = root.join(path);
            match known {
                Kind::Folder if real(path) => match fs::remove_dir(full) {
                    Err(error) if error.kind() != ErrorKind::DirectoryNotEmpty => return Err(error),
                    _ => {}
                },
                known if is(known, &full) => fs::remove_file(full)?,
                _ => {}
            }
        }
        self.others(root, |known, path| *known == Kind::Folder && is(known, path))
    }

    /// Everything below `root` that is not listed or has changed.
    #[cfg(target_os = "linux")]
    pub fn strangers(&self, root: &Path) -> io::Result<Vec<PathBuf>> {
        self.others(root, is)
    }

    /// Everything below `root` that is not `ours`; of a folder that is not, only itself.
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
pub(crate) fn is(known: &Kind, path: &Path) -> bool {
    path.symlink_metadata().is_ok_and(|meta| same(known, path, &meta))
}

/// A new file, and what has been written to it so far.
pub(crate) struct NewFile {
    pub file: File,
    size: u64,
    hash: Sha256,
}

impl NewFile {
    pub fn create(path: &Path) -> io::Result<Self> {
        Ok(Self { file: File::create_new(path)?, size: 0, hash: Sha256::new() })
    }

    pub fn kind(&self) -> Kind {
        Kind::File { size: self.size, sha256: hex(&self.hash.clone().finalize()) }
    }
}

impl io::Write for NewFile {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let written = self.file.write(bytes)?;
        self.hash.update(&bytes[..written]);
        self.size += written as u64;
        Ok(written)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.file.flush()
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
        assert_eq!(size(&root).unwrap(), 14);

        make("lib/a/note.md", "使用者的筆記");
        make("bin/run", "PROGRAM");
        let mut left = listed.remove(&root).unwrap();
        left.sort();
        assert_eq!(left, [root.join("bin/run"), root.join("lib/a/note.md")]);
        assert_eq!(fs::read_to_string(root.join("lib/a/note.md")).unwrap(), "使用者的筆記");
        assert_eq!(fs::read_to_string(root.join("bin/run")).unwrap(), "PROGRAM");
        assert!(!root.join("lib/a/b").exists());

        fs::remove_file(root.join("lib/a/note.md")).unwrap();
        make("bin/run", "program");
        assert_eq!(listed.remove(&root).unwrap(), [""; 0].map(PathBuf::from));
        assert_eq!(fs::read_dir(&root).unwrap().count(), 0);
        assert_eq!(listed.remove(&dir.path().join("nothing")).unwrap(), [""; 0].map(PathBuf::from));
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
        assert_eq!(listed.remove(&root).unwrap(), [root.join("courses")]);
        assert!(dir.path().join("courses/note.md").exists());

        let link = dir.path().join("link");
        std::os::unix::fs::symlink(dir.path().join("courses"), &link).unwrap();
        assert_eq!(Files::of(&dir.path().join("courses")).unwrap().remove(&link).unwrap(), [link]);
        assert!(dir.path().join("courses/note.md").exists());
    }
}
