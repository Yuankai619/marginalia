//! The real updater between made-up versions, on every system: this program, copied to where the app is expected, plays
//! the app and does what the file `plays` beside it says.

use std::{
    fs,
    path::{Path, PathBuf},
    process::{Child, Command, ExitCode, Stdio},
    sync::atomic::{AtomicUsize, Ordering},
    thread,
    time::{Duration, Instant},
};

use marginalia_update::{
    Versions,
    install::{
        FAILED_VARIABLE, GAVE_UP_VARIABLE, Instead, Layout, READY_ID_VARIABLE, READY_VARIABLE, open_already,
        report_ready, start_newest,
    },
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
        match start_newest(&versions(&place), &version.parse().unwrap(), &place.join("installed")) {
            Some(Instead::GaveUp(given_up)) => fs::write(place.join("gave-up"), given_up.to_string()).unwrap(),
            Some(Instead::NotNoted(wanted, why)) => {
                fs::write(place.join("not-noted"), format!("{wanted} {why}")).unwrap();
            }
            None => {}
        }
    }
    if let Some(given_up) = std::env::var_os(GAVE_UP_VARIABLE) {
        fs::write(place.join("gave-up"), given_up.as_encoded_bytes()).unwrap();
    }
    // What a real app does: hold its version while it runs, and say so once it is up.
    // Both without links and in one spelling: Windows starts `\\?\C:\…` as `C:\…`.
    let real = program.canonicalize().unwrap();
    let downloaded = place.join("versions").canonicalize().is_ok_and(|versions| real.starts_with(versions));
    let app = downloaded.then(|| root_of(&real));
    // One that takes long before it does anything.
    if act == "slow" && std::env::var_os(READY_VARIABLE).is_none() {
        thread::sleep(Duration::from_secs(2));
    }
    // One app at a time, as the real one: a second click only says that it is open already. This one never gets further.
    if act == "one at a time" && std::env::var_os(READY_VARIABLE).is_none() {
        let lock = fs::File::create(place.join("data/lock")).unwrap();
        if lock.try_lock().is_err() {
            open_already(&versions(&place), app.as_ref().unwrap());
        }
        thread::sleep(Duration::from_secs(1));
        std::process::exit(3);
    }
    let hold = app.as_ref().map(|app| versions(&place).hold(app).expect("it is one of the versions"));
    let failed = if std::env::var_os(FAILED_VARIABLE).is_some() { " again" } else { "" };
    fs::write(place.join("started").join(format!("{version}{failed}")), std::process::id().to_string()).unwrap();
    match act {
        "works" | "slow" | "one at a time" => {
            report_ready();
            versions(&place).came_up(app.as_ref().unwrap());
            thread::sleep(Duration::from_secs(1));
        }
        "wrong" => {
            fs::write(std::env::var_os(READY_VARIABLE).unwrap(), "ok").unwrap();
            thread::sleep(Duration::from_secs(30));
        }
        "hangs" => thread::sleep(Duration::from_secs(30)),
        "dies" => std::process::exit(3),
        // Fine right after the update, never again.
        "works once" if std::env::var_os(READY_VARIABLE).is_some() => {
            report_ready();
            thread::sleep(Duration::from_secs(3));
        }
        "works once" => std::process::exit(3),
        _ => {}
    }
    drop(hold);
}

fn root_of(program: &Path) -> PathBuf {
    program.ancestors().find(|folder| Layout::of(folder).app == program).unwrap().to_owned()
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

    /// Every file of the user's, wherever it is.
    fn keep(&self, path: impl AsRef<Path>) -> PathBuf {
        let path = self.path().join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, format!("使用者的筆記 {}", path.display())).unwrap();
        path
    }

    /// Opens the app until `expected` comes up, as a user would who sees nothing happen.
    fn open_until(&self, expected: &str, tries: usize) {
        // The one the updater started has to end first: opening an app that runs says nothing about its starts.
        thread::sleep(Duration::from_millis(3500));
        for _ in 0..tries {
            self.forget_starts();
            Command::new(Layout::of(&self.installed).app).status().unwrap();
            thread::sleep(Duration::from_millis(300));
            if self.path().join("started").join(expected).exists() {
                return;
            }
        }
        panic!("{expected} did not come up after {tries} tries");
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

    // From one downloaded version to the next.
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
        assert!(place.has(&name), "{act}: only the user removes a version");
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
    assert!(place.has(&used));
    place.open("0.2.0");
    end(new);
}

/// Whatever the user put wherever, no number of updates changes it.
fn many_updates_leave_everything_of_the_user() {
    let place = Place::new();
    let mut old = place.installed.clone();
    let mut kept = vec![place.keep("installed/notes.md"), place.keep("data/x.json")];
    let mut names = Vec::new();
    for version in ["0.2.0", "0.3.0", "0.4.0", "0.5.0", "0.6.0"] {
        let name = place.add(version, "works");
        assert!(place.update(&name, &old).wait().unwrap().success());
        old = place.app_of(&name);
        kept.push(place.keep(format!("versions/{version}.md")));
        // Courses once kept inside a version, and moved elsewhere since: what was there is still the user's.
        kept.push(place.keep(old.join("courses/demo/notes/001.md")));
        kept.push(place.keep(format!("versions/{name}/mine.txt")));
        names.push(name);
        place.open(version);
        for path in &kept {
            let text = fs::read_to_string(path).unwrap_or_else(|_| panic!("{} is gone", path.display()));
            assert_eq!(text, format!("使用者的筆記 {}", path.display()));
        }
    }
    assert!(names.iter().all(|name| place.has(name)), "an update deletes no version");
    // Nor does the user, by accident, together with what is theirs.
    for name in &names {
        assert!(versions(&place.path()).remove(name).is_err());
    }
    assert!(kept.iter().all(|path| path.exists()));
}

/// The installed 0.1.0 started by itself, offered a version older than the one in use.
fn an_older_version_never_replaces_a_newer_one() {
    let place = Place::new();
    let mut old = place.installed.clone();
    for version in ["0.2.0", "0.4.0"] {
        let name = place.add(version, "works");
        assert!(place.update(&name, &old).wait().unwrap().success());
        old = place.app_of(&name);
    }
    let state = || fs::read_to_string(place.path().join("versions/state.json")).unwrap();
    let decided = |state: String| {
        let state: serde_json::Value = serde_json::from_str(&state).unwrap();
        (state["current"].clone(), state["previous"].clone())
    };
    let before = decided(state());
    let older = place.add("0.3.0", "works");
    assert!(!place.update(&older, &place.installed).wait().unwrap().success());
    assert_eq!(decided(state()), before);
    place.open("0.4.0");

    // A newer one from the same old start keeps the way back to 0.4.0.
    let newer = place.add("0.5.0", "works once");
    assert!(place.update(&newer, &place.installed).wait().unwrap().success());
    place.open_until("0.4.0", 3);
}

/// It came up right after the update, and never again.
fn a_version_that_stops_starting_gives_way_to_the_one_before() {
    let place = Place::new();
    let second = place.add("0.2.0", "works");
    assert!(place.update(&second, &place.installed).wait().unwrap().success());
    let third = place.add("0.3.0", "works once");
    assert!(place.update(&third, &place.app_of(&second)).wait().unwrap().success());
    place.open_until("0.2.0", 3);
    assert_eq!(fs::read_to_string(place.path().join("gave-up")).unwrap(), "0.3.0", "the user is told");
    // For good: the broken one is not tried again.
    for _ in 0..3 {
        place.open("0.2.0");
        assert!(!place.path().join("started/0.3.0").exists());
    }
}

/// Opened a second time while it runs, an app only says so and ends. That is no failed start.
fn opening_a_running_app_again_does_not_count() {
    let place = Place::new();
    let name = place.add("0.2.0", "works once");
    assert!(place.update(&name, &place.installed).wait().unwrap().success());
    for _ in 0..3 {
        Command::new(Layout::of(&place.installed).app).status().unwrap();
    }
    assert!(!place.path().join("gave-up").exists());
}

fn two_broken_versions_end_at_the_installed_one() {
    let place = Place::new();
    let mut old = place.installed.clone();
    for version in ["0.2.0", "0.3.0"] {
        let name = place.add(version, "works once");
        assert!(place.update(&name, &old).wait().unwrap().success());
        old = place.app_of(&name);
    }
    place.open_until("0.1.0", 3);
    for _ in 0..3 {
        place.open("0.1.0");
        assert_eq!(fs::read_dir(place.path().join("started")).unwrap().count(), 1, "neither is tried again");
    }
}

/// 0.3.0 no longer starts, and that cannot be noted: each time the installed version opens at once, and says why.
fn a_start_that_cannot_be_noted_is_not_made() {
    for problem in ["read-only", "full"] {
        if problem == "full" && !cfg!(target_os = "linux") {
            continue;
        }
        let place = Place::new();
        let second = place.add("0.2.0", "works");
        assert!(place.update(&second, &place.installed).wait().unwrap().success());
        let third = place.add("0.3.0", "works once");
        assert!(place.update(&third, &place.app_of(&second)).wait().unwrap().success());
        thread::sleep(Duration::from_millis(3500));
        let folder = place.path().join("versions").join(&third);
        let undo = break_notes(&folder, problem);
        for _ in 0..3 {
            place.open("0.1.0");
            assert!(!place.path().join("started/0.3.0").exists(), "{problem}");
            let told = fs::read_to_string(place.path().join("not-noted")).unwrap();
            assert!(told.starts_with("0.3.0 "), "{told}");
        }
        undo();
        place.open_until("0.2.0", 3);
    }
}

/// Makes it impossible to note a start in `folder`; the result takes that back.
fn break_notes(folder: &Path, problem: &str) -> Box<dyn FnOnce()> {
    let note = folder.join("starting");
    #[cfg(unix)]
    if problem == "full" {
        // Opens like any file, and has no space for a single byte.
        std::os::unix::fs::symlink("/dev/full", &note).unwrap();
        return Box::new(move || fs::remove_file(note).unwrap());
    }
    // Windows has no folders that cannot be written to, only files.
    let locked = if cfg!(unix) { folder.to_owned() } else { note };
    if !locked.exists() {
        fs::write(&locked, "").unwrap();
    }
    let before = fs::metadata(&locked).unwrap().permissions();
    let mut read_only = before.clone();
    read_only.set_readonly(true);
    fs::set_permissions(&locked, read_only).unwrap();
    assert_eq!(problem, "read-only");
    Box::new(move || fs::set_permissions(locked, before).unwrap())
}

/// Several clicks before the app shows anything are no failed starts.
fn opening_a_slow_app_many_times_does_not_count() {
    let place = Place::new();
    let second = place.add("0.2.0", "works");
    assert!(place.update(&second, &place.installed).wait().unwrap().success());
    let third = place.add("0.3.0", "slow");
    assert!(place.update(&third, &place.app_of(&second)).wait().unwrap().success());
    thread::sleep(Duration::from_millis(1500));
    let clicks: Vec<_> = (0..4)
        .map(|_| {
            thread::sleep(Duration::from_millis(200));
            Command::new(Layout::of(&place.installed).app).spawn().unwrap()
        })
        .collect();
    for mut click in clicks {
        assert!(click.wait().unwrap().success());
    }
    thread::sleep(Duration::from_millis(3500));
    assert!(!place.path().join("gave-up").exists());
    place.open("0.3.0");
}

/// The second click finds the first one still starting, which says nothing about whether that one comes up.
fn a_double_click_does_not_hide_a_broken_version() {
    let place = Place::new();
    let second = place.add("0.2.0", "works");
    assert!(place.update(&second, &place.installed).wait().unwrap().success());
    let third = place.add("0.3.0", "one at a time");
    assert!(place.update(&third, &place.app_of(&second)).wait().unwrap().success());
    thread::sleep(Duration::from_millis(1500));
    for _ in 0..2 {
        let first = Command::new(Layout::of(&place.installed).app).spawn().unwrap();
        thread::sleep(Duration::from_millis(400));
        let again = Command::new(Layout::of(&place.installed).app).spawn().unwrap();
        for mut click in [first, again] {
            click.wait().unwrap();
        }
        thread::sleep(Duration::from_millis(1200));
    }
    place.open("0.2.0");
}

/// The version in use has lost its program: the one before is what is used, and what an update has to be newer than.
fn what_starts_is_what_updates_compare_with() {
    let place = Place::new();
    let early = place.add("0.2.0", "works");
    let mut old = place.installed.clone();
    for version in ["0.3.0", "0.4.0"] {
        let name = place.add(version, "works");
        assert!(place.update(&name, &old).wait().unwrap().success());
        old = place.app_of(&name);
    }
    thread::sleep(Duration::from_millis(1500));
    fs::remove_file(Layout::of(&old).app).unwrap();
    place.open("0.3.0");
    assert_eq!(versions(&place.path()).newest(), Some("0.3.0".parse().unwrap()));
    assert!(!place.update(&early, &place.installed).wait().unwrap().success());
    place.open("0.3.0");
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
    // Started just before its test ended.
    if program.file_name().is_some_and(|name| name.to_string_lossy().starts_with("marginalia")) {
        return ExitCode::SUCCESS;
    }
    // SAFETY: nothing else runs yet.
    unsafe {
        for name in [READY_VARIABLE, READY_ID_VARIABLE, FAILED_VARIABLE, GAVE_UP_VARIABLE] {
            std::env::remove_var(name);
        }
    }
    let scenarios = [
        ("a_working_version_is_used_from_then_on", a_working_version_is_used_from_then_on as fn()),
        ("a_version_that_does_not_come_up_changes_nothing", a_version_that_does_not_come_up_changes_nothing),
        ("a_folder_called_ready_is_just_a_folder", a_folder_called_ready_is_just_a_folder),
        ("many_updates_leave_everything_of_the_user", many_updates_leave_everything_of_the_user),
        ("an_older_version_never_replaces_a_newer_one", an_older_version_never_replaces_a_newer_one),
        (
            "a_version_that_stops_starting_gives_way_to_the_one_before",
            a_version_that_stops_starting_gives_way_to_the_one_before,
        ),
        ("opening_a_running_app_again_does_not_count", opening_a_running_app_again_does_not_count),
        ("two_broken_versions_end_at_the_installed_one", two_broken_versions_end_at_the_installed_one),
        ("a_start_that_cannot_be_noted_is_not_made", a_start_that_cannot_be_noted_is_not_made),
        ("opening_a_slow_app_many_times_does_not_count", opening_a_slow_app_many_times_does_not_count),
        ("a_double_click_does_not_hide_a_broken_version", a_double_click_does_not_hide_a_broken_version),
        ("what_starts_is_what_updates_compare_with", what_starts_is_what_updates_compare_with),
        ("an_updater_that_is_killed_leaves_the_old_version", an_updater_that_is_killed_leaves_the_old_version),
    ];
    let only = std::env::args().nth(1).unwrap_or_default();
    let wanted: Vec<_> = scenarios.into_iter().filter(|(name, _)| name.contains(&only)).collect();
    // A few at a time: they mostly wait, and each has a folder of its own.
    let (next, failed) = (AtomicUsize::new(0), AtomicUsize::new(0));
    thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| {
                while let Some((name, test)) = wanted.get(next.fetch_add(1, Ordering::Relaxed)) {
                    let passed = std::panic::catch_unwind(test).is_ok();
                    println!("test {name} ... {}", if passed { "ok" } else { "FAILED" });
                    failed.fetch_add(usize::from(!passed), Ordering::Relaxed);
                }
            });
        }
    });
    if failed.into_inner() == 0 { ExitCode::SUCCESS } else { ExitCode::FAILURE }
}
