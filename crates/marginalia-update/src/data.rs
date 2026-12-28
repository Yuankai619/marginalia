//! Keeping the user's data apart from the programs.

use std::path::{Path, PathBuf};

use crate::Versions;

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

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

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
}
