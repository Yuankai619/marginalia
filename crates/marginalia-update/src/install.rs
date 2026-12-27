//! Exchanging the installed app with a staged one, from a separate process (`marginalia-updater`).

use std::{
    fs, io,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    thread,
    time::{Duration, Instant},
};

use crate::{Error, Staged, download::staging};

/// Tells the new version where to report that it is up.
pub const READY_VARIABLE: &str = "MARGINALIA_UPDATE_READY";
/// Set for the old version when it is started again after a failed update.
pub const FAILED_VARIABLE: &str = "MARGINALIA_UPDATE_FAILED";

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

/// Starts the updater, which waits for this process to end. The caller quits next.
pub fn hand_over(staged: &Staged, install: &Path) -> Result<(), Error> {
    // Run a copy: the folder it comes from is about to be renamed, which Windows refuses while it runs from there.
    let staging = staging(install)?;
    let runner = staging.join(format!("updater{}", std::env::consts::EXE_SUFFIX));
    fs::copy(Layout::of(install).updater, &runner)?;
    Command::new(&runner)
        .args(["--pid", &std::process::id().to_string()])
        .arg("--install")
        .arg(install)
        .arg("--staged")
        .arg(&staged.app)
        .current_dir(&staging)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(fs::File::create(staging.join("updater.log"))?)
        .spawn()?;
    Ok(())
}

/// Reports to the updater that this version works. Called once the main window is up.
pub fn report_ready() {
    if let Some(file) = std::env::var_os(READY_VARIABLE)
        && let Err(error) = fs::write(&file, "ok")
    {
        log::warn!("could not report to the updater: {error}");
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Outcome {
    Updated,
    /// The new version did not come up; the old one is back in place and running.
    RolledBack,
}

/// The updater's work: wait for `pid`, exchange, start, and undo the exchange unless the new version reports back.
pub fn run(pid: u32, install: &Path, staged: &Path) -> io::Result<Outcome> {
    if !wait_for_exit(pid, QUIT_TIMEOUT) {
        return Err(io::Error::other("the app is still running; nothing was changed"));
    }
    replace(install, staged, READY_TIMEOUT)
}

fn replace(install: &Path, staged: &Path, patience: Duration) -> io::Result<Outcome> {
    let ready = staged.with_file_name("ready");
    let _ = fs::remove_file(&ready);
    if let Err(error) = exchange(install, staged) {
        start(install, FAILED_VARIABLE, "1".as_ref())?;
        return Err(error);
    }
    let started = start(install, READY_VARIABLE, ready.as_os_str());
    let up = match started {
        Ok(mut child) => {
            let up = wait_until_ready(&mut child, &ready, patience);
            if !up {
                let _ = child.kill();
                let _ = child.wait();
            }
            up
        }
        Err(error) => {
            log::error!("the new version did not start: {error}");
            false
        }
    };
    if up {
        // `staged` now holds the old version. The new one removes the rest at its next start (clean_up).
        let _ = fs::remove_dir_all(staged);
        return Ok(Outcome::Updated);
    }
    exchange(install, staged)?;
    start(install, FAILED_VARIABLE, "1".as_ref())?;
    Ok(Outcome::RolledBack)
}

fn start(install: &Path, variable: &str, value: &std::ffi::OsStr) -> io::Result<Child> {
    let mut command = Command::new(Layout::of(install).app);
    command.env_remove(READY_VARIABLE).env_remove(FAILED_VARIABLE).env(variable, value);
    command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    if let Some(home) = std::env::home_dir() {
        command.current_dir(home);
    }
    command.spawn()
}

fn wait_until_ready(child: &mut Child, ready: &Path, patience: Duration) -> bool {
    let deadline = Instant::now() + patience;
    while Instant::now() < deadline {
        if ready.exists() {
            return true;
        }
        if !matches!(child.try_wait(), Ok(None)) {
            return ready.exists();
        }
        thread::sleep(Duration::from_millis(50));
    }
    false
}

/// Swaps two folders. Linux and macOS do it in one step, so no moment exists without an installed app.
fn exchange(install: &Path, staged: &Path) -> io::Result<()> {
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    {
        use rustix::fs::{CWD, RenameFlags, renameat_with};
        match renameat_with(CWD, install, CWD, staged, RenameFlags::EXCHANGE) {
            Ok(()) => return Ok(()),
            // Not every file system can; fall through to two renames.
            Err(rustix::io::Errno::INVAL | rustix::io::Errno::NOTSUP | rustix::io::Errno::NOSYS) => {}
            Err(error) => return Err(error.into()),
        }
    }
    exchange_by_renaming(install, staged)
}

fn exchange_by_renaming(install: &Path, staged: &Path) -> io::Result<()> {
    let aside = staged.with_file_name("previous");
    retry(|| fs::rename(install, &aside))?;
    if let Err(error) = retry(|| fs::rename(staged, install)) {
        retry(|| fs::rename(&aside, install))?;
        return Err(error);
    }
    retry(|| fs::rename(&aside, staged))
}

/// Windows keeps files locked for a moment after a process ends (and virus scanners hold new ones).
fn retry(mut action: impl FnMut() -> io::Result<()>) -> io::Result<()> {
    let mut left = if cfg!(windows) { 40 } else { 1 };
    loop {
        match action() {
            Ok(()) => return Ok(()),
            Err(error) if left <= 1 => return Err(error),
            Err(_) => {
                left -= 1;
                thread::sleep(Duration::from_millis(250));
            }
        }
    }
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

#[cfg(all(test, unix))]
mod tests {
    use std::os::unix::fs::PermissionsExt as _;

    use super::*;

    /// An app folder whose program is a script; it logs its name and what the updater told it.
    fn app(root: &Path, name: &str, script: &str) {
        let program = Layout::of(root).app;
        fs::create_dir_all(program.parent().unwrap()).unwrap();
        fs::write(root.join("name"), name).unwrap();
        fs::write(&program, format!("#!/bin/sh\n{script}\n")).unwrap();
        fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
    }

    fn name(root: &Path) -> String {
        fs::read_to_string(root.join("name")).unwrap()
    }

    fn wait_for(path: &Path) -> String {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            match fs::read_to_string(path) {
                Ok(text) if !text.is_empty() => return text,
                _ if Instant::now() > deadline => panic!("{} never appeared", path.display()),
                _ => thread::sleep(Duration::from_millis(10)),
            }
        }
    }

    #[test]
    fn a_working_version_replaces_the_old_one() {
        let dir = tempfile::tempdir().unwrap();
        let (install, staged) = (dir.path().join("app"), dir.path().join("staging/app"));
        app(&install, "old", "exit 1");
        app(&staged, "new", "echo ok > \"$MARGINALIA_UPDATE_READY\"; sleep 2");
        assert_eq!(replace(&install, &staged, Duration::from_secs(10)).unwrap(), Outcome::Updated);
        assert_eq!(name(&install), "new");
        assert!(!staged.exists(), "the old version is gone");
    }

    #[test]
    fn a_version_that_dies_or_hangs_is_rolled_back() {
        for script in ["exit 3", "exec sleep 30"] {
            let dir = tempfile::tempdir().unwrap();
            let (install, staged) = (dir.path().join("app"), dir.path().join("staging/app"));
            let seen = dir.path().join("seen");
            app(&install, "old", &format!("echo \"failed=$MARGINALIA_UPDATE_FAILED\" > '{}'", seen.display()));
            app(&staged, "new", script);
            assert_eq!(replace(&install, &staged, Duration::from_secs(1)).unwrap(), Outcome::RolledBack);
            assert_eq!(name(&install), "old");
            assert_eq!(wait_for(&seen).trim(), "failed=1", "the old version runs again and knows why");
        }
    }

    #[test]
    fn renaming_undoes_itself_when_the_new_folder_is_missing() {
        let dir = tempfile::tempdir().unwrap();
        let (install, staged) = (dir.path().join("app"), dir.path().join("staging/app"));
        app(&install, "old", "");
        fs::create_dir(dir.path().join("staging")).unwrap();
        assert!(exchange_by_renaming(&install, &staged).is_err());
        assert_eq!(name(&install), "old");
        app(&staged, "new", "");
        exchange_by_renaming(&install, &staged).unwrap();
        assert_eq!((name(&install).as_str(), name(&staged).as_str()), ("new", "old"));
    }

    #[test]
    fn nothing_changes_while_the_app_still_runs() {
        assert!(!wait_for_exit(std::process::id(), Duration::from_millis(120)));
    }
}
