//! `install.sh` as a user runs it, with the real updater, a made-up app and a home folder of its own.
#![cfg(target_os = "linux")]

use std::{
    fs,
    os::unix::fs::{PermissionsExt as _, symlink},
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
    time::{Duration, Instant},
};

use marginalia_update::Versions;

const NOTE: &str = "使用者的筆記";

struct Home(tempfile::TempDir);

impl Home {
    fn new() -> Self {
        let home = Self(tempfile::tempdir().unwrap());
        home.write(".local/share/marginalia/courses/demo/notes/001.md", NOTE);
        home
    }

    fn path(&self, path: &str) -> PathBuf {
        self.0.path().join(path)
    }

    fn write(&self, path: &str, text: &str) {
        fs::create_dir_all(self.path(path).parent().unwrap()).unwrap();
        fs::write(self.path(path), text).unwrap();
    }

    fn read(&self, path: &str) -> String {
        fs::read_to_string(self.path(path)).unwrap_or_else(|error| panic!("{path}: {error}"))
    }

    /// Unpacks `version` in the download folder.
    fn unpack(&self, version: &str) -> String {
        let folder = format!("Downloads/{version}/marginalia");
        let release = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/desktop/release");
        self.write(&format!("{folder}/marginalia"), version);
        self.write(&format!("{folder}/backend/python/lib/{version}.py"), version);
        self.write(&format!("{folder}/marginalia.png"), version);
        for name in ["install.sh", "marginalia.desktop"] {
            fs::copy(release.join(name), self.path(&folder).join(name)).unwrap();
        }
        let updater = self.path(&folder).join("marginalia-updater");
        fs::copy(env!("CARGO_BIN_EXE_marginalia-updater"), &updater).unwrap();
        symlink("lib", self.path(&folder).join("backend/python/lib64")).unwrap();
        assert!(run(Command::new(updater).arg("--record").arg(self.path(&folder))).status.success());
        folder
    }

    fn sh(&self, folder: &str, args: &[&str]) -> Output {
        run(Command::new("sh")
            .arg(self.path(folder).join("install.sh"))
            .args(args)
            .env("HOME", self.0.path())
            .env_remove("XDG_DATA_HOME"))
    }

    fn install(&self, version: &str) -> Output {
        self.sh(&self.unpack(version), &[])
    }

    fn versions(&self) -> Versions {
        Versions::new(self.path(".local/opt/marginalia-versions"), Vec::new())
    }

    fn names(&self, folder: &str) -> Vec<String> {
        let entries = fs::read_dir(self.path(folder)).into_iter().flatten();
        let mut names: Vec<_> = entries.map(|entry| entry.unwrap().file_name().into_string().unwrap()).collect();
        names.sort();
        names
    }

    fn check_data(&self) {
        assert_eq!(self.read(".local/share/marginalia/courses/demo/notes/001.md"), NOTE);
    }
}

/// Again while another test's start still has the copied program open for writing.
fn run(command: &mut Command) -> Output {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let busy = |text: &[u8]| String::from_utf8_lossy(text).contains("Text file busy");
        match command.output() {
            Ok(output) if !busy(&output.stderr) || Instant::now() > deadline => return output,
            Err(error) if error.kind() != std::io::ErrorKind::ExecutableFileBusy => panic!("{error}"),
            _ => std::thread::sleep(Duration::from_millis(20)),
        }
    }
}

fn ok(output: Output) -> String {
    let text = String::from_utf8_lossy(&output.stdout).into_owned();
    assert!(output.status.success(), "{text}{}", String::from_utf8_lossy(&output.stderr));
    text
}

fn refused(output: Output) -> String {
    assert!(!output.status.success());
    String::from_utf8_lossy(&output.stderr).into_owned()
}

const APP: &str = ".local/opt/marginalia";
const ENTRY: &str = ".local/share/applications/marginalia.desktop";
const ICON: &str = ".local/share/icons/hicolor/512x512/apps/marginalia.png";

#[test]
fn installed_replaced_and_removed_without_a_trace() {
    let home = Home::new();
    ok(home.install("one"));
    assert!(home.read(ENTRY).contains(&format!("Exec=\"{}\"", home.path(APP).join("marginalia").display())));
    assert_eq!(home.read(ICON), "one");
    let mode = fs::metadata(home.path(APP).join("marginalia-updater")).unwrap().permissions().mode();
    assert_eq!(mode & 0o111, 0o111);

    ok(home.install("two"));
    assert_eq!((home.read(&format!("{APP}/marginalia")), home.read(ICON)), ("two".into(), "two".into()));
    assert_eq!(home.names(&format!("{APP}/backend/python/lib")), ["two.py"]);
    assert_eq!(home.names(".local/opt"), ["marginalia"]);
    ok(home.sh(APP, &[]));

    ok(home.sh(APP, &["--remove"]));
    assert_eq!(home.names(".local/opt"), [""; 0]);
    assert!(!home.path(ENTRY).exists() && !home.path(ICON).exists());
    home.check_data();
    ok(home.sh("Downloads/two/marginalia", &["--remove"]));
}

#[test]
fn removing_leaves_everything_that_was_not_installed() {
    let home = Home::new();
    ok(home.install("one"));
    let versions = home.versions();
    let add = |version: &str| {
        let fill = |app: &Path| {
            fs::create_dir_all(app).unwrap();
            fs::write(app.join("marginalia"), version).unwrap();
            fs::write(app.join("marginalia-updater"), "").unwrap();
        };
        versions.add_for_test(&version.parse().unwrap(), fill).unwrap()
    };
    let (plain, used) = (add("0.2.0"), add("0.3.0"));
    let root = ".local/opt/marginalia-versions";
    let kept = [
        // Looks like a version, and has an `id`.
        format!("{root}/2026-資料/id"),
        format!("{root}/2026-資料/note.md"),
        format!("{root}/0.9.0-mine/id"),
        format!("{root}/{used}/app/note.md"),
        format!("{APP}/note.md"),
        format!("{APP}/backend/python/lib/note.md"),
        format!("{APP}/backend/python/mine/a/note.md"),
        format!("{APP}/reader/note.md"),
        ".local/opt/marginalia-old/note.md".into(),
    ];
    for path in &kept {
        home.write(path, NOTE);
    }
    home.write(&format!("{APP}/marginalia.png"), "changed by the user");
    home.write(ENTRY, "changed by the user");

    let said = ok(home.sh(APP, &["--remove"]));
    for path in &kept {
        assert_eq!(home.read(path), NOTE, "{path}");
    }
    for path in [&format!("{APP}/backend/python/mine"), &format!("{APP}/marginalia.png"), ENTRY] {
        assert!(said.contains(&format!(": {}\n", home.path(path).display())), "{path} in {said}");
    }
    assert_eq!(home.read(&format!("{APP}/marginalia.png")), "changed by the user");
    assert_eq!(home.read(ENTRY), "changed by the user");
    for gone in [format!("{APP}/marginalia"), format!("{APP}/files.json"), format!("{root}/{plain}"), ICON.into()] {
        assert!(!home.path(&gone).exists(), "{gone}");
    }
    home.check_data();
}

#[test]
fn installing_over_something_else_changes_nothing() {
    let home = Home::new();
    ok(home.install("one"));
    home.write(&format!("{APP}/backend/note.md"), NOTE);
    let said = refused(home.install("two"));
    assert!(said.contains("backend/note.md"), "{said}");
    assert_eq!(home.read(&format!("{APP}/marginalia")), "one");
    assert_eq!(home.read(&format!("{APP}/backend/note.md")), NOTE);
    assert_eq!(home.names(".local/opt"), ["marginalia"], "nothing half done stays behind");

    // A folder of the same name that nobody installed.
    let home = Home::new();
    home.write(&format!("{APP}/marginalia"), NOTE);
    refused(home.install("one"));
    ok(home.sh("Downloads/one/marginalia", &["--remove"]));
    assert_eq!(home.read(&format!("{APP}/marginalia")), NOTE);

    // One that is somewhere else.
    let home = Home::new();
    home.write("elsewhere/note.md", NOTE);
    fs::create_dir_all(home.path(".local/opt")).unwrap();
    symlink(home.path("elsewhere"), home.path(APP)).unwrap();
    refused(home.install("one"));
    refused(home.sh("Downloads/one/marginalia", &["--remove"]));
    assert_eq!(home.names("elsewhere"), ["note.md"]);
    home.check_data();
}

#[test]
fn a_folder_that_became_a_link_is_not_emptied() {
    let home = Home::new();
    ok(home.install("one"));
    let lib = home.path(APP).join("backend/python");
    fs::rename(&lib, home.path("moved")).unwrap();
    symlink(home.path("moved"), &lib).unwrap();
    ok(home.sh(APP, &["--remove"]));
    assert_eq!(home.read("moved/lib/one.py"), "one");
    assert!(lib.is_symlink());
}

#[test]
fn an_incomplete_download_is_not_installed() {
    let home = Home::new();
    ok(home.install("one"));
    let folder = home.unpack("two");
    fs::remove_file(home.path(&folder).join("backend/python/lib/two.py")).unwrap();
    refused(home.sh(&folder, &[]));
    let folder = home.unpack("three");
    home.write(&format!("{folder}/marginalia"), "cut");
    refused(home.sh(&folder, &[]));
    assert_eq!(home.read(&format!("{APP}/marginalia")), "one");
    assert_eq!(home.names(".local/opt"), ["marginalia"]);
}

#[test]
fn nothing_happens_while_the_app_is_open() {
    let home = Home::new();
    let folder = home.unpack("one");
    fs::copy("/bin/sh", home.path(&folder).join("marginalia")).unwrap();
    ok(run(Command::new(home.path(&folder).join("marginalia-updater")).arg("--record").arg(home.path(&folder))));
    ok(home.sh(&folder, &[]));
    // It waits for a line that never comes.
    let mut open = Command::new(home.path(APP).join("marginalia"));
    let mut open = open.args(["-c", "read line"]).stdin(Stdio::piped()).spawn().unwrap();
    assert!(refused(home.install("two")).contains("open"));
    assert!(refused(home.sh(APP, &["--remove"])).contains("open"));
    open.kill().unwrap();
    open.wait().unwrap();
    ok(home.sh(APP, &["--remove"]));
    assert_eq!(home.names(".local/opt"), [""; 0]);
}
