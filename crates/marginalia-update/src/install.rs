//! Switching to a downloaded version, from a separate process (`marginalia-updater`), and only for good once it works.

use std::{
    ffi::OsString,
    fs, io,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    thread,
    time::{Duration, Instant},
};

use semver::Version;

use crate::{
    Error, Staged, Versions,
    versions::{self, Start},
};

/// Tells the new version where to report that it is up, and [`READY_ID_VARIABLE`] what to write there.
pub const READY_VARIABLE: &str = "MARGINALIA_UPDATE_READY";
pub const READY_ID_VARIABLE: &str = "MARGINALIA_UPDATE_READY_ID";
/// Set for the old version when it is started again after a failed update.
pub const FAILED_VARIABLE: &str = "MARGINALIA_UPDATE_FAILED";

/// Set to the number of the version that no longer starts, for the one started in its place.
pub const GAVE_UP_VARIABLE: &str = "MARGINALIA_GAVE_UP_VERSION";

/// Set for a downloaded version to the app folder the user installed.
pub const INSTALLED_VARIABLE: &str = "MARGINALIA_INSTALLED_APP";

/// Set for a version whose start has been noted.
const NOTED_VARIABLE: &str = "MARGINALIA_START_NOTED";

const QUIT_TIMEOUT: Duration = Duration::from_secs(60);
const READY_TIMEOUT: Duration = Duration::from_secs(150);

/// Where the programs are inside an app folder (`Marginalia.app` on macOS).
pub struct Layout {
    pub app: PathBuf,
    pub updater: PathBuf,
}

impl Layout {
    pub fn of(root: &Path) -> Self {
        let bin = if cfg!(target_os = "macos") { root.join("Contents/MacOS") } else { root.to_owned() };
        let name = |name: &str| bin.join(format!("{name}{}", std::env::consts::EXE_SUFFIX));
        Self { app: name("marginalia"), updater: name("marginalia-updater") }
    }

    /// The app folder `program` belongs to, or `None` when it is not a packaged app (a development build).
    pub fn root_of(program: &Path) -> Option<PathBuf> {
        let program = program.canonicalize().ok()?;
        let up = if cfg!(target_os = "macos") { 3 } else { 1 };
        let root = program.ancestors().nth(up)?.to_owned();
        let layout = Self::of(&root);
        let backend = if cfg!(target_os = "macos") { "Contents/Resources/backend" } else { "backend" };
        (layout.updater.is_file() && root.join(backend).is_dir()).then_some(root)
    }
}

/// Starts the updater, which waits for this process to end. The caller quits next. `running` is the app folder of this
/// process; it is started again when the new version does not work.
pub fn hand_over(staged: &Staged, versions: &Versions, running: &Path) -> Result<(), Error> {
    let log = fs::File::create(versions.root().join("updater.log"))?;
    let mut command = Command::new(Layout::of(running).updater);
    command.args(["--pid", &std::process::id().to_string(), "--name", &staged.name]);
    command.arg("--root").arg(versions.root()).arg("--old").arg(running);
    // Handed on to the version that is started next.
    command.env(INSTALLED_VARIABLE, installed(versions, running).unwrap_or_default());
    for path in versions.protected() {
        command.arg("--keep-out").arg(path);
    }
    command.current_dir(versions.root()).stdin(Stdio::null()).stdout(Stdio::null()).stderr(log).spawn()?;
    Ok(())
}

/// The app folder the user installed: `running` itself, or what a downloaded version has been told.
pub fn installed(versions: &Versions, running: &Path) -> Option<PathBuf> {
    if versions.name_of(running).is_none() {
        return Some(running.to_owned());
    }
    std::env::var_os(INSTALLED_VARIABLE).filter(|path| !path.is_empty()).map(PathBuf::from)
}

/// Reports to the updater that this version works. Called once the main window is up.
pub fn report_ready() {
    if let (Some(file), Some(id)) = (std::env::var_os(READY_VARIABLE), std::env::var_os(READY_ID_VARIABLE))
        && let Err(error) = fs::write(&file, id.as_encoded_bytes())
    {
        log::warn!("could not report to the updater: {error}");
    }
}

/// This process ends because the app is open already. Its own start did not fail, but nothing is known about the start
/// of the other one.
pub fn open_already(versions: &Versions, running: &Path) {
    if std::env::var_os(NOTED_VARIABLE).is_some() {
        versions.came_up(running);
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Outcome {
    Updated,
    /// The new version did not come up; the old one, still the one in use, is running again.
    RolledBack,
}

/// What the updater was started for.
pub struct Handover {
    pub versions: Versions,
    /// The new version's name in `versions`.
    pub name: String,
    /// The app folder that handed over.
    pub old: PathBuf,
    pub pid: u32,
    pub patience: Duration,
}

impl Handover {
    /// The updater's command line; `None` when it is not one.
    pub fn parse(args: impl Iterator<Item = OsString>) -> Option<Self> {
        let mut args = args;
        let (mut pid, mut name, mut root, mut old, mut keep_out) = (None, None, None, None, Vec::new());
        let mut patience = READY_TIMEOUT;
        while let Some(option) = args.next() {
            let value = args.next()?;
            match option.to_str()? {
                "--pid" => pid = Some(value.to_str()?.parse().ok()?),
                "--name" => name = Some(value.into_string().ok()?),
                "--root" => root = Some(PathBuf::from(value)),
                "--old" => old = Some(PathBuf::from(value)),
                "--keep-out" => keep_out.push(PathBuf::from(value)),
                "--patience" => patience = Duration::from_secs(value.to_str()?.parse().ok()?),
                _ => return None,
            }
        }
        Some(Self { versions: Versions::new(root?, keep_out), name: name?, old: old?, pid: pid?, patience })
    }

    /// Waits for the app to end, starts the new version, and makes it the one in use when it reports back. Until then
    /// the old one is: whatever ends this process early, the next start is the old version.
    pub fn run(&self) -> Result<Outcome, Error> {
        let _hold = self.versions.hold_name(&self.name).inspect_err(|error| log::warn!("{error}"));
        if !wait_for_exit(self.pid, QUIT_TIMEOUT) {
            return Err(io::Error::other("the app is still running; nothing was changed").into());
        }
        match self.try_new() {
            Ok(true) => Ok(Outcome::Updated),
            result => {
                start(&self.old, &[(FAILED_VARIABLE, "1".into())])?;
                result.map(|_| Outcome::RolledBack)
            }
        }
    }

    fn try_new(&self) -> Result<bool, Error> {
        let mut space = self.versions.enter(Duration::from_secs(10))?;
        // What is in use may have changed since the download.
        space.check_newer_name(&self.name)?;
        let app = space.ready(&self.name).ok_or(Error::Damaged("the downloaded version is not there".into()))?;
        let id = versions::new_id();
        let ready = self.versions.root().join(&self.name).join(format!("{}{id}", versions::READY));
        let mut child = start(&app, &[(READY_VARIABLE, ready.clone().into()), (READY_ID_VARIABLE, (&id).into())])?;
        let up = wait_until_ready(&mut child, &ready, &id, self.patience);
        let _ = fs::remove_file(&ready);
        let result = if up { space.switch(&self.name).map(|()| true) } else { Ok(false) };
        if !matches!(result, Ok(true)) {
            let _ = child.kill();
            let _ = child.wait();
            // It stays for the user to remove, and is never started again.
            if let Err(error) = space.give_up(&self.name) {
                log::warn!("versions: {error}");
            }
        }
        Ok(result?)
    }
}

fn start(app: &Path, variables: &[(&str, OsString)]) -> io::Result<Child> {
    let mut command = Command::new(Layout::of(app).app);
    for variable in [READY_VARIABLE, READY_ID_VARIABLE, FAILED_VARIABLE, GAVE_UP_VARIABLE] {
        command.env_remove(variable);
    }
    command.envs(variables.iter().cloned());
    command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    if let Some(home) = std::env::home_dir() {
        command.current_dir(home);
    }
    command.spawn()
}

fn wait_until_ready(child: &mut Child, ready: &Path, id: &str, patience: Duration) -> bool {
    let reported = || fs::read_to_string(ready).is_ok_and(|text| text == id);
    let deadline = Instant::now() + patience;
    while Instant::now() < deadline {
        // One that reported and then ended does not work either.
        if !matches!(child.try_wait(), Ok(None)) {
            return false;
        }
        if reported() {
            return true;
        }
        thread::sleep(Duration::from_millis(50));
    }
    false
}

/// Why the version in use was not started.
#[derive(Clone, Debug)]
pub enum Instead {
    /// It no longer starts, and is not tried again.
    GaveUp(Version),
    /// Its start could not be noted, so nobody would find out if it failed: the disk is full or read-only.
    NotNoted(Version, String),
}

/// Starts the downloaded version in use when that is newer than this one, and ends this process once it is up. Returns
/// when there is none that starts: then this version goes on, and tells the user why.
///
/// A start is noted before and taken back by the app once it is up ([`Versions::came_up`]). One that fails again right
/// after the last is given up for good, so that broken versions are never tried in turns: every one of them can only be
/// given up once, and the installed one is what is left.
pub fn start_newest(versions: &Versions, own: &Version, running: &Path) -> Option<Instead> {
    // Started from there already, or by the updater, which decides itself what runs.
    let decided = [READY_VARIABLE, FAILED_VARIABLE].iter().any(|name| std::env::var_os(name).is_some());
    if decided || versions.name_of(running).is_some() {
        return None;
    }
    let mut given_up: Option<Version> = None;
    while let Some((name, version, app)) = versions.to_start_named(own) {
        let mut command = Command::new(Layout::of(&app).app);
        command.args(std::env::args_os().skip(1)).env(INSTALLED_VARIABLE, running);
        command.env_remove(GAVE_UP_VARIABLE).env_remove(NOTED_VARIABLE);
        if let Some(version) = &given_up {
            command.env(GAVE_UP_VARIABLE, version.to_string());
        }
        let start = match versions.begin(&name) {
            Ok(start) => start,
            Err(error) => {
                log::error!("could not note the start of {name}: {error}");
                return Some(Instead::NotNoted(version, error.to_string()));
            }
        };
        if let Start::Noted { .. } = start {
            command.env(NOTED_VARIABLE, "1");
        }
        let started = match &start {
            Start::Broken => None,
            _ => command.spawn().inspect_err(|error| log::error!("could not start {name}: {error}")).ok(),
        };
        if let Some(child) = started {
            // One that is open already says so itself.
            if matches!(start, Start::Running) || comes_up(child, versions, &name) {
                std::process::exit(0);
            }
            // Once can be chance: the user opens it again.
            if matches!(start, Start::Noted { first: true, .. }) && given_up.is_none() {
                std::process::exit(1);
            }
        }
        log::error!("{name} does not start any more");
        drop(start);
        let gave_up = versions.enter(Duration::from_secs(5)).and_then(|mut space| Ok(space.give_up(&name)?));
        given_up.get_or_insert(version);
        if let Err(error) = gave_up {
            log::error!("versions: {error}");
            break;
        }
    }
    given_up.map(Instead::GaveUp)
}

/// Whether the app takes its start back before it ends. One that is merely slow is left alone.
fn comes_up(mut child: Child, versions: &Versions, name: &str) -> bool {
    let deadline = Instant::now() + READY_TIMEOUT;
    while Instant::now() < deadline {
        let ended = !matches!(child.try_wait(), Ok(None));
        // Looked at after the process: it may do both between two looks.
        if versions.is_up(name) {
            return true;
        }
        if ended {
            return false;
        }
        thread::sleep(Duration::from_millis(50));
    }
    true
}

fn wait_for_exit(pid: u32, patience: Duration) -> bool {
    let deadline = Instant::now() + patience;
    while running(pid) {
        if Instant::now() > deadline {
            return false;
        }
        thread::sleep(Duration::from_millis(50));
    }
    true
}

#[cfg(unix)]
fn running(pid: u32) -> bool {
    // The app is this process's parent: once it has ended, this process has another parent.
    rustix::process::getppid().is_some_and(|parent| parent.as_raw_nonzero().get() as u32 == pid)
        || rustix::process::Pid::from_raw(pid as i32)
            .is_some_and(|pid| rustix::process::test_kill_process(pid).is_ok() && !zombie(pid))
}

#[cfg(target_os = "linux")]
fn zombie(pid: rustix::process::Pid) -> bool {
    fs::read_to_string(format!("/proc/{}/stat", pid.as_raw_nonzero()))
        .is_ok_and(|stat| stat.rsplit(')').next().is_some_and(|rest| rest.trim_start().starts_with('Z')))
}

#[cfg(all(unix, not(target_os = "linux")))]
fn zombie(_: rustix::process::Pid) -> bool {
    false
}

#[cfg(windows)]
fn running(pid: u32) -> bool {
    use windows_sys::Win32::{
        Foundation::{CloseHandle, WAIT_TIMEOUT},
        System::Threading::{OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject},
    };
    // SAFETY: plain Win32 calls; the handle is checked before use and closed once.
    unsafe {
        let handle = OpenProcess(PROCESS_SYNCHRONIZE, 0, pid);
        if handle.is_null() {
            return false;
        }
        let state = WaitForSingleObject(handle, 0);
        CloseHandle(handle);
        state == WAIT_TIMEOUT
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_changes_while_the_app_still_runs() {
        assert!(!wait_for_exit(std::process::id(), Duration::from_millis(120)));
    }
}
