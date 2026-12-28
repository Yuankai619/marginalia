//! Where the app keeps things. Course data and settings live in the user's data folder, never beside the program,
//! so replacing or removing the app cannot touch them.

use std::path::{Path, PathBuf};

use marginalia_backend::Runtime;
use marginalia_update::{
    Versions,
    install::{self, Layout},
};

#[derive(Clone, Debug)]
pub struct Paths {
    pub data: PathBuf,
    /// The installed app folder; `None` for a development build, which never updates itself.
    pub install: Option<PathBuf>,
    /// Where downloaded versions are, apart from both.
    pub versions: Option<PathBuf>,
}

impl Paths {
    pub fn find() -> Self {
        let data = std::env::var_os("MARGINALIA_DESKTOP_DATA").map_or_else(default_data, PathBuf::from);
        let install = std::env::current_exe().ok().and_then(|program| Layout::root_of(&program));
        Self { data, install, versions: Versions::usual_root() }
    }

    pub fn settings(&self) -> PathBuf {
        self.data.join("desktop.json")
    }

    pub fn default_courses(&self) -> PathBuf {
        self.data.join("courses")
    }

    pub fn log(&self, name: &str) -> PathBuf {
        self.data.join("logs").join(name)
    }

    /// The downloaded versions; `courses` is where the user's courses are.
    pub fn versions(&self, courses: PathBuf) -> Option<Versions> {
        Some(Versions::new(self.versions.clone()?, vec![self.data.clone(), courses]))
    }

    /// The folder of programs that `folder` is in, or that is in `folder`: no place for courses. Those come and go with
    /// the programs.
    pub fn in_the_way(&self, folder: &Path) -> Option<PathBuf> {
        let versions = Versions::new(self.versions.clone()?, Vec::new());
        let installed = self.install.as_deref().and_then(|running| install::installed(&versions, running));
        let ways = [self.install.as_deref(), installed.as_deref()];
        ways.into_iter().find_map(|installed| versions.in_the_way(folder, installed))
    }

    /// Text typed but not saved yet.
    pub fn drafts(&self) -> PathBuf {
        self.data.join("drafts")
    }

    /// The backend packed with the app, or this checkout's.
    pub fn runtime(&self) -> Runtime {
        match &self.install {
            Some(install) => Runtime::bundled(&resources(install).join("backend")),
            None => Runtime::checkout(&checkout("MARGINALIA_SERVER_DIR", "server")),
        }
    }

    /// The built web reader an export starts from.
    pub fn reader(&self) -> PathBuf {
        match &self.install {
            Some(install) => resources(install).join("reader"),
            None => checkout("MARGINALIA_READER_DIR", "apps/web/dist-reader"),
        }
    }
}

fn resources(install: &Path) -> PathBuf {
    if cfg!(target_os = "macos") { install.join("Contents/Resources") } else { install.to_owned() }
}

fn checkout(variable: &str, below: &str) -> PathBuf {
    std::env::var_os(variable).map_or_else(
        || {
            // The build machine's path is only meant for the build machine. Never the working directory: code would run
            // from wherever the app was opened.
            let program = std::env::current_exe().unwrap_or_default();
            let beside = program.parent().unwrap_or(Path::new("/"));
            let root = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."));
            if cfg!(debug_assertions) { root } else { beside }.join(below)
        },
        PathBuf::from,
    )
}

fn default_data() -> PathBuf {
    let home = std::env::home_dir().unwrap_or_default();
    let variable = |name: &str| std::env::var_os(name).map(PathBuf::from).filter(|dir| dir.is_absolute());
    if cfg!(target_os = "macos") {
        home.join("Library/Application Support/Marginalia")
    } else if cfg!(windows) {
        variable("LOCALAPPDATA").unwrap_or(home).join("Marginalia")
    } else {
        variable("XDG_DATA_HOME").unwrap_or_else(|| home.join(".local/share")).join("marginalia")
    }
}
