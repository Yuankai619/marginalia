//! The programs the backend calls. An app started from a desktop menu gets a much shorter PATH than a terminal,
//! so the usual install locations are searched as well, and the backend is started with the result.

use std::{
    ffi::OsString,
    path::{Path, PathBuf},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
    LibreOffice,
    Poppler,
    Ffmpeg,
    Claude,
    Codex,
}

impl Tool {
    /// Every group must be found; within a group any name will do.
    fn programs(self) -> &'static [&'static [&'static str]] {
        match self {
            Self::LibreOffice => &[&["soffice", "libreoffice"]],
            Self::Poppler => &[&["pdftoppm"], &["pdfinfo"], &["pdftotext"]],
            Self::Ffmpeg => &[&["ffmpeg"]],
            Self::Claude => &[&["claude"]],
            Self::Codex => &[&["codex"]],
        }
    }

    pub fn installed(self, path: &OsString) -> bool {
        self.programs().iter().all(|names| names.iter().any(|name| find(name, path).is_some()))
    }
}

/// The program's full path, as the backend's own lookup would resolve it.
pub fn find(name: &str, path: &OsString) -> Option<PathBuf> {
    let names: Vec<String> = if cfg!(windows) {
        ["exe", "cmd", "bat", "com"].iter().map(|extension| format!("{name}.{extension}")).collect()
    } else {
        vec![name.to_owned()]
    };
    std::env::split_paths(path)
        .filter(|dir| dir.is_absolute())
        .flat_map(|dir| names.iter().map(move |name| dir.join(name)).collect::<Vec<_>>())
        .find(|candidate| executable(candidate))
}

#[cfg(unix)]
fn executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt as _;
    path.metadata().is_ok_and(|meta| meta.is_file() && meta.permissions().mode() & 0o111 != 0)
}

#[cfg(not(unix))]
fn executable(path: &Path) -> bool {
    path.is_file()
}

/// This process's PATH plus the usual install locations that exist and are missing from it. Entries relative to the
/// working directory are left out: they would find programs among the course files.
pub fn search_path() -> OsString {
    let current = std::env::var_os("PATH").unwrap_or_default();
    extend(&current, std::env::home_dir().as_deref())
}

fn extend(current: &OsString, home: Option<&Path>) -> OsString {
    let mut dirs: Vec<PathBuf> = std::env::split_paths(current).filter(|dir| dir.is_absolute()).collect();
    for dir in usual_locations(home) {
        if dir.is_dir() && !dirs.contains(&dir) {
            dirs.push(dir);
        }
    }
    std::env::join_paths(dirs).unwrap_or_else(|_| current.clone())
}

fn usual_locations(home: Option<&Path>) -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = Vec::new();
    if cfg!(windows) {
        for (variable, below) in [
            ("ProgramFiles", r"LibreOffice\program"),
            ("LOCALAPPDATA", r"Microsoft\WinGet\Links"),
            ("LOCALAPPDATA", r"Programs\LibreOffice\program"),
            ("APPDATA", "npm"),
        ] {
            dirs.extend(std::env::var_os(variable).map(|root| PathBuf::from(root).join(below)));
        }
    } else {
        dirs.extend(["/opt/homebrew/bin", "/usr/local/bin", "/usr/bin", "/bin", "/snap/bin"].map(PathBuf::from));
        dirs.push("/Applications/LibreOffice.app/Contents/MacOS".into());
    }
    if let Some(home) = home {
        dirs.extend([".local/bin", ".claude/local", ".npm-global/bin", ".bun/bin", ".volta/bin"].map(|d| home.join(d)));
        dirs.push(home.join("Applications/LibreOffice.app/Contents/MacOS"));
        // nvm keeps one bin folder per Node version; the newest first.
        let mut versions: Vec<PathBuf> = std::fs::read_dir(home.join(".nvm/versions/node"))
            .map(|entries| entries.flatten().map(|entry| entry.path()).collect())
            .unwrap_or_default();
        versions.sort_by_key(|dir| std::cmp::Reverse(node_version(dir)));
        dirs.extend(versions.into_iter().map(|dir| dir.join("bin")));
    }
    dirs
}

fn node_version(dir: &Path) -> Vec<u32> {
    let name = dir.file_name().unwrap_or_default().to_string_lossy().into_owned();
    name.trim_start_matches('v').split('.').map(|part| part.parse().unwrap_or(0)).collect()
}

#[cfg(all(test, unix))]
mod tests {
    use std::os::unix::fs::PermissionsExt as _;

    use super::*;

    fn program(dir: &Path, name: &str, mode: u32) {
        std::fs::create_dir_all(dir).unwrap();
        std::fs::write(dir.join(name), "").unwrap();
        std::fs::set_permissions(dir.join(name), std::fs::Permissions::from_mode(mode)).unwrap();
    }

    #[test]
    fn a_menu_start_still_finds_tools_in_the_home_folder() {
        let home = tempfile::tempdir().unwrap();
        program(&home.path().join(".local/bin"), "claude", 0o755);
        program(&home.path().join(".nvm/versions/node/v9.0.0/bin"), "codex", 0o755);
        program(&home.path().join(".nvm/versions/node/v22.1.0/bin"), "codex", 0o755);
        let path = extend(&"/nonexistent".into(), Some(home.path()));
        assert_eq!(find("claude", &path), Some(home.path().join(".local/bin/claude")));
        let codex = find("codex", &path).unwrap();
        assert!(codex.ends_with("v22.1.0/bin/codex") || !codex.starts_with(home.path()), "{codex:?}");
    }

    #[test]
    fn entries_relative_to_the_working_directory_are_dropped() {
        let path = extend(&".:/usr/bin::materials".into(), None);
        assert!(std::env::split_paths(&path).all(|dir| dir.is_absolute()), "{path:?}");
    }

    #[test]
    fn poppler_needs_all_three_programs() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().as_os_str().to_owned();
        program(dir.path(), "pdftoppm", 0o755);
        program(dir.path(), "pdfinfo", 0o755);
        assert!(!Tool::Poppler.installed(&path));
        program(dir.path(), "pdftotext", 0o644);
        assert!(!Tool::Poppler.installed(&path), "not executable");
        program(dir.path(), "pdftotext", 0o755);
        assert!(Tool::Poppler.installed(&path));
    }

    #[test]
    fn either_name_of_libreoffice_will_do() {
        let dir = tempfile::tempdir().unwrap();
        program(dir.path(), "libreoffice", 0o755);
        assert!(Tool::LibreOffice.installed(&dir.path().as_os_str().to_owned()));
    }
}
