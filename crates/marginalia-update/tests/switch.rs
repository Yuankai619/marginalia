//! The real updater between made-up versions, on every system: this program, copied to where the app is expected, plays
//! the app and does what the file `plays` beside it says.

use std::{
    fs,
    path::{Path, PathBuf},
    process::{Child, Command, ExitCode, Stdio},
    thread,
    time::{Duration, Instant},
};

use marginalia_update::{
    Versions,
    install::{FAILED_VARIABLE, Layout, READY_ID_VARIABLE, READY_VARIABLE, report_ready, start_newest},
};

/// What the made-up app does. Every start is noted in `<place>/started`.
fn play(program: &Path) {
    let name = |file: &str| program.with_file_name(file);
    let script = fs::read_to_string(name("plays")).unwrap();
    let (version, act, place) = {
        let mut lines = script.lines();
        (lines.next().unwrap(), lines.next().unwrap(), PathBuf::from(lines.next().unwrap()))
    };
    if act == "installed" {
        let app = Layout::of(&place.join("installed"));
        assert_eq!(app.app, program.canonicalize().unwrap());
        start_newest(&versions(&place), &version.parse().unwrap(), &place.join("installed"));
    }
    let failed = if std::env::var_os(FAILED_VARIABLE).is_some() { " again" } else { "" };
    fs::write(place.join("started").join(format!("{version}{failed}")), std::process::id().to_string()).unwrap();
    match act {
        "works" => {
            report_ready();
            thread::sleep(Duration::from_secs(3));
        }
        "wrong" => {
            fs::write(std::env::var_os(READY_VARIABLE).unwrap(), "ok").unwrap();
            thread::sleep(Duration::from_secs(30));
        }
        "hangs" => thread::sleep(Duration::from_secs(30)),
        "dies" => std::process::exit(3),
        _ => {}
    }
}

fn versions(place: &Path) -> Versions {
    Versions::new(place.join("versions"), vec![place.join("courses"), place.join("data")])
}

/// Copies this program to where the app and the updater of `folder` belong.
fn app(folder: &Path, version: &str, act: &str, place: &Path) {
    let layout = Layout::of(folder);
    fs::create_dir_all(layout.app.parent().unwrap()).unwrap();
    fs::copy(std::env::current_exe().unwrap(), &layout.app).unwrap();
    fs::copy(env!("CARGO_BIN_EXE_marginalia-updater"), &layout.updater).unwrap();
    fs::write(layout.app.with_file_name("plays"), format!("{version}\n{act}\n{}", place.display())).unwrap();
}

struct Place {
    dir: tempfile::TempDir,
    installed: PathBuf,
}

impl Place {
    /// Version 0.1.0 as the user installed it, with a course beside it.
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().canonicalize().unwrap();
        for folder in ["started", "data", "courses/demo"] {
            fs::create_dir_all(path.join(folder)).unwrap();
        }
        fs::write(path.join("courses/demo/note.md"), "使用者的筆記").unwrap();
        app(&path.join("installed"), "0.1.0", "installed", &path);
        Self { installed: path.join("installed"), dir }
    }

    fn path(&self) -> PathBuf {
        self.dir.path().canonicalize().unwrap()
    }

    /// Adds a complete version to the list, as a finished download does.
    fn add(&self, version: &str, act: &str) -> String {
        let fill = |folder: &Path| app(folder, version, act, &self.path());
        versions(&self.path()).add_for_test(&version.parse().unwrap(), fill).unwrap()
    }

    /// Runs the updater for a process that has ended already.
    fn update(&self, name: &str, old: &Path) -> Child {
        let mut gone = Command::new(env!("CARGO_BIN_EXE_marginalia-updater")).stderr(Stdio::null()).spawn().unwrap();
        gone.wait().unwrap();
        Command::new(env!("CARGO_BIN_EXE_marginalia-updater"))
            .args(["--pid", &gone.id().to_string(), "--name", name, "--patience", "3"])
            .arg("--root")
            .arg(self.path().join("versions"))
            .arg("--old")
            .arg(old)
            .arg("--keep-out")
            .arg(self.path().join("courses"))
            .spawn()
            .unwrap()
    }

    fn started(&self, what: &str) -> u32 {
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            match fs::read_to_string(self.path().join("started").join(what)).unwrap_or_default().parse() {
                Ok(process) => return process,
                _ if Instant::now() > deadline => panic!("{what} never started"),
                _ => thread::sleep(Duration::from_millis(20)),
            }
        }
    }

    fn forget_starts(&self) {
        for entry in fs::read_dir(self.path().join("started")).unwrap() {
            fs::remove_file(entry.unwrap().path()).unwrap();
        }
    }

    /// Opens the app as the user does and says which version comes up.
    fn open(&self, expected: &str) {
        self.forget_starts();
        assert!(Command::new(Layout::of(&self.installed).app).status().unwrap().success());
        self.started(expected);
        assert_eq!(fs::read_to_string(self.path().join("courses/demo/note.md")).unwrap(), "使用者的筆記");
    }

    fn has(&self, name: &str) -> bool {
        self.path().join("versions").join(name).exists()
    }

    fn app_of(&self, name: &str) -> PathBuf {
        versions(&self.path())
            .to_start(&"0.0.1".parse().unwrap())
            .filter(|app| app.iter().any(|part| part == name))
            .unwrap()
    }
}

fn a_working_version_is_used_from_then_on() {
    let place = Place::new();
    place.open("0.1.0");
    let second = place.add("0.2.0", "works");
    assert!(place.update(&second, &place.installed).wait().unwrap().success());
    place.open("0.2.0");

    // From one downloaded version to the next: the one before stays, whether or not it still runs.
    let old = place.app_of(&second);
    let third = place.add("0.3.0", "works");
    assert!(place.update(&third, &old).wait().unwrap().success());
    place.open("0.3.0");
    let fourth = place.add("0.4.0", "works");
    assert!(place.update(&fourth, &place.app_of(&third)).wait().unwrap().success());
    assert!(place.has(&third) && place.has(&fourth), "there is a version to go back to");
}

fn a_version_that_does_not_come_up_changes_nothing() {
    for act in ["dies", "hangs", "wrong"] {
        let place = Place::new();
        let name = place.add("0.2.0", act);
        assert!(!place.update(&name, &place.installed).wait().unwrap().success(), "{act}");
        place.started("0.1.0 again");
        assert!(!place.has(&name), "{act}");
        place.open("0.1.0");
    }
}

/// The names that once confused the updater: what the user called the folder has no meaning any more.
fn a_folder_called_ready_is_just_a_folder() {
    let mut place = Place::new();
    let ready = place.path().join("ready");
    fs::remove_dir_all(&place.installed).unwrap();
    app(&ready, "0.1.0", "quits", &place.path());
    place.installed = ready;
    let name = place.add("0.2.0", "dies");
    assert!(!place.update(&name, &place.installed).wait().unwrap().success());
    place.started("0.1.0 again");
}

/// Cut short after the new version started and before it reported.
fn an_updater_that_is_killed_leaves_the_old_version() {
    let place = Place::new();
    let used = place.add("0.2.0", "works");
    assert!(place.update(&used, &place.installed).wait().unwrap().success());
    let old = place.app_of(&used);
    let name = place.add("0.3.0", "hangs");
    let mut updater = place.update(&name, &old);
    let new = place.started("0.3.0");
    updater.kill().unwrap();
    updater.wait().unwrap();
    versions(&place.path()).clean(&place.installed).unwrap();
    assert!(place.has(&used), "the only working download is not taken for a leftover");
    place.open("0.2.0");
    end(new);
}

fn end(process: u32) {
    let process = process.to_string();
    let ended = if cfg!(windows) {
        Command::new("taskkill").args(["/F", "/PID", &process]).status()
    } else {
        Command::new("kill").arg(&process).status()
    };
    assert!(ended.unwrap().success());
}

fn main() -> ExitCode {
    let program = std::env::current_exe().unwrap();
    if program.with_file_name("plays").is_file() {
        play(&program);
        return ExitCode::SUCCESS;
    }
    // SAFETY: nothing else runs yet.
    unsafe {
        for name in [READY_VARIABLE, READY_ID_VARIABLE, FAILED_VARIABLE] {
            std::env::remove_var(name);
        }
    }
    for (name, test) in [
        ("a_working_version_is_used_from_then_on", a_working_version_is_used_from_then_on as fn()),
        ("a_version_that_does_not_come_up_changes_nothing", a_version_that_does_not_come_up_changes_nothing),
        ("a_folder_called_ready_is_just_a_folder", a_folder_called_ready_is_just_a_folder),
        ("an_updater_that_is_killed_leaves_the_old_version", an_updater_that_is_killed_leaves_the_old_version),
    ] {
        println!("test {name}");
        test();
    }
    ExitCode::SUCCESS
}
