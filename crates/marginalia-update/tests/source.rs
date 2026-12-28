//! The whole check → download → verify path against a release source on this computer.
#![cfg(unix)]

use std::{
    collections::HashMap,
    fs,
    io::{Read as _, Write as _},
    net::TcpListener,
    os::unix::fs::PermissionsExt as _,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    thread,
};

use flate2::{Compression, write::GzEncoder};
use marginalia_update::{Error, Source, Versions, install::Layout, target};
use minisign::{KeyAlgorithm, KeyPair};
use semver::Version;
use sha2::{Digest as _, Sha256};

/// One HTTP response: the announced length and the bytes really sent.
#[derive(Clone)]
struct Reply {
    length: usize,
    body: Vec<u8>,
}

struct Releases {
    base: String,
    files: Arc<Mutex<HashMap<String, Reply>>>,
    keys: KeyPair,
}

impl Releases {
    fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}/releases", listener.local_addr().unwrap());
        let files: Arc<Mutex<HashMap<String, Reply>>> = Arc::default();
        let served = files.clone();
        thread::spawn(move || {
            for mut stream in listener.incoming().flatten() {
                let mut request = Vec::new();
                let mut buffer = [0; 1024];
                while !request.windows(4).any(|end| end == b"\r\n\r\n") {
                    match stream.read(&mut buffer) {
                        Ok(n) if n > 0 => request.extend_from_slice(&buffer[..n]),
                        _ => break,
                    }
                }
                let request = String::from_utf8_lossy(&request).into_owned();
                let path = request.split(' ').nth(1).unwrap_or_default().trim_start_matches("/releases").to_owned();
                let reply = served.lock().unwrap().get(&path).cloned();
                let (status, reply) = match reply {
                    Some(reply) => ("200 OK", reply),
                    None => ("404 Not Found", Reply { length: 0, body: Vec::new() }),
                };
                let head =
                    format!("HTTP/1.1 {status}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n", reply.length);
                let _ = stream.write_all(head.as_bytes()).and_then(|()| stream.write_all(&reply.body));
            }
        });
        Self { base, files, keys: KeyPair::generate_unencrypted_keypair(KeyAlgorithm::Ed25519).unwrap() }
    }

    fn put(&self, path: &str, body: Vec<u8>) {
        self.files.lock().unwrap().insert(path.into(), Reply { length: body.len(), body });
    }

    fn sign(&self, data: &[u8]) -> Vec<u8> {
        minisign::sign(None, &self.keys.sk, data, None, None).unwrap().into_string().into_bytes()
    }

    /// Publishes `archive` as version `version`, correctly signed.
    fn publish(&self, version: &str, archive: &[u8]) {
        let digest: String = Sha256::digest(archive).iter().map(|byte| format!("{byte:02x}")).collect();
        let manifest = format!(
            r#"{{"schema":1,"version":"{version}","notes":"修正","assets":{{"{}":{{"name":"app.tar.gz","size":{},"sha256":"{digest}"}}}}}}"#,
            target(),
            archive.len()
        );
        self.put("/latest/download/marginalia-update.json.minisig", self.sign(manifest.as_bytes()));
        self.put("/latest/download/marginalia-update.json", manifest.into_bytes());
        self.put(&format!("/download/v{version}/app.tar.gz"), archive.to_vec());
    }

    fn source(&self) -> Source {
        Source::new(&self.base, self.keys.pk.to_base64())
    }
}

/// A packed app whose program prints `version`.
fn archive(version: &str) -> Vec<u8> {
    archive_that(version, "")
}

/// The same, whose program first does `more`, in its own folder.
fn archive_that(version: &str, more: &str) -> Vec<u8> {
    let mut tar = tar::Builder::new(GzEncoder::new(Vec::new(), Compression::fast()));
    let script = format!("#!/bin/sh\ncd \"$(dirname \"$0\")\"\n{more}\necho {version}\n");
    let layout = Layout::of(Path::new("Marginalia"));
    for program in [layout.app, layout.updater] {
        let mut header = tar::Header::new_gnu();
        header.set_size(script.len() as u64);
        header.set_mode(0o755);
        tar.append_data(&mut header, program, script.as_bytes()).unwrap();
    }
    tar.into_inner().unwrap().finish().unwrap()
}

/// An installed app, the user's notes beside it, and an empty place for new versions.
struct Installed {
    dir: tempfile::TempDir,
    root: PathBuf,
}

impl Installed {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("marginalia");
        fs::create_dir(&root).unwrap();
        fs::write(root.join("marginalia"), "the installed version").unwrap();
        fs::create_dir(dir.path().join("courses")).unwrap();
        fs::write(dir.path().join("courses/notes.md"), "使用者的筆記").unwrap();
        Self { dir, root }
    }

    fn versions(&self) -> Versions {
        Versions::new(self.dir.path().join("versions"), vec![self.dir.path().join("courses")])
    }

    /// Nothing changed and nothing is left behind.
    fn assert_untouched(&self) {
        assert_eq!(fs::read_to_string(self.root.join("marginalia")).unwrap(), "the installed version");
        assert_eq!(fs::read_to_string(self.dir.path().join("courses/notes.md")).unwrap(), "使用者的筆記");
        assert_eq!(names(&self.dir.path().join("versions")), ["lock", "state.json"]);
        assert_eq!(self.versions().to_start(&CURRENT), None);
    }
}

fn names(folder: &Path) -> Vec<String> {
    let entries = fs::read_dir(folder).unwrap();
    let mut names: Vec<_> = entries.map(|entry| entry.unwrap().file_name().into_string().unwrap()).collect();
    names.sort();
    names
}

const CURRENT: Version = Version::new(0, 1, 0);

#[tokio::test(flavor = "multi_thread")]
async fn a_signed_release_is_downloaded_and_staged() {
    // The usual umask on many Linux systems, where a user's group has nobody else in it. macOS puts everyone in one.
    if rustix::process::getegid().as_raw() == rustix::process::geteuid().as_raw() {
        rustix::process::umask(rustix::fs::Mode::from_raw_mode(0o002));
    }
    let releases = Releases::start();
    releases.publish("0.2.0", &archive("0.2.0"));
    let release = releases.source().check(&CURRENT).await.unwrap().expect("0.2.0 is newer");
    assert_eq!((release.version.to_string().as_str(), release.notes.as_str()), ("0.2.0", "修正"));

    let installed = Installed::new();
    let versions = installed.versions();
    let mut seen = 0.0;
    let download = releases.source();
    let watch = |fraction| {
        seen = fraction;
        // While it downloads, nobody else can enter the folder, and the archive has no name in it.
        let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
        let new = names(versions.root()).into_iter().find(|name| name.starts_with("0.2.0-")).unwrap();
        assert_eq!((mode(versions.root()), mode(&versions.root().join(&new))), (0o700, 0o700));
        assert_eq!(names(&versions.root().join(new)), ["id", "in-use"]);
    };
    let staged = download.download(&release, &versions, watch).await.unwrap();
    assert_eq!(seen, 1.0);
    assert!(versions.root().join(&staged.name).join("id").is_file());
    assert_eq!(versions.to_start(&CURRENT), None, "downloaded is not in use");

    // Waiting for the user, it cannot be removed by another app on the same versions; given up, by the user only.
    assert!(matches!(versions.remove(&staged.name), Err(Error::Running)));
    let name = staged.name.clone();
    drop(staged);
    assert_eq!(versions.list().unwrap()[0].need, None);
    versions.remove(&name).unwrap();
    installed.assert_untouched();
}

#[tokio::test(flavor = "multi_thread")]
async fn no_release_or_an_older_one_is_no_update() {
    let releases = Releases::start();
    assert!(releases.source().check(&CURRENT).await.unwrap().is_none());
    for version in ["0.1.0", "0.0.9", "0.2.0-beta.1"] {
        releases.publish(version, &archive(version));
        assert!(releases.source().check(&CURRENT).await.unwrap().is_none(), "{version}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_wrong_signature_is_refused() {
    let releases = Releases::start();
    releases.publish("0.2.0", &archive("0.2.0"));
    let stranger = KeyPair::generate_unencrypted_keypair(KeyAlgorithm::Ed25519).unwrap();
    let source = Source::new(&releases.base, stranger.pk.to_base64());
    assert!(matches!(source.check(&CURRENT).await, Err(Error::Signature(_))));

    // The signature is genuine, but for another manifest.
    let manifest = br#"{"schema":1,"version":"9.0.0","assets":{}}"#.to_vec();
    releases.put("/latest/download/marginalia-update.json", manifest);
    assert!(matches!(releases.source().check(&CURRENT).await, Err(Error::Signature(_))));

    releases.files.lock().unwrap().remove("/latest/download/marginalia-update.json.minisig");
    assert!(matches!(releases.source().check(&CURRENT).await, Err(Error::Signature(_))));
}

#[tokio::test(flavor = "multi_thread")]
async fn damaged_and_interrupted_downloads_leave_the_app_alone() {
    let releases = Releases::start();
    let good = archive("0.2.0");
    releases.publish("0.2.0", &good);
    let release = releases.source().check(&CURRENT).await.unwrap().unwrap();
    let installed = Installed::new();
    let path = "/download/v0.2.0/app.tar.gz";

    let mut damaged = good.clone();
    damaged[good.len() / 2] ^= 1;
    releases.put(path, damaged);
    let result = releases.source().download(&release, &installed.versions(), |_| {}).await;
    assert!(matches!(result, Err(Error::Damaged(_))), "{result:?}");
    installed.assert_untouched();

    let half = good[..good.len() / 2].to_vec();
    releases.files.lock().unwrap().insert(path.into(), Reply { length: good.len(), body: half });
    let result = releases.source().download(&release, &installed.versions(), |_| {}).await;
    assert!(matches!(result, Err(Error::Interrupted { .. })), "{result:?}");
    installed.assert_untouched();

    releases.files.lock().unwrap().remove(path);
    let result = releases.source().download(&release, &installed.versions(), |_| {}).await;
    assert!(matches!(result, Err(Error::Status(404))), "{result:?}");
    installed.assert_untouched();

    // The same release works once the source is healthy again.
    releases.put(path, good);
    assert!(releases.source().download(&release, &installed.versions(), |_| {}).await.is_ok());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_program_that_does_not_run_or_is_mislabelled_is_refused() {
    let releases = Releases::start();
    releases.publish("0.2.0", &archive("0.1.5"));
    let release = releases.source().check(&CURRENT).await.unwrap().unwrap();
    let installed = Installed::new();
    let result = releases.source().download(&release, &installed.versions(), |_| {}).await;
    assert!(matches!(result, Err(Error::Unusable(_))), "{result:?}");
    installed.assert_untouched();
}

#[tokio::test(flavor = "multi_thread")]
async fn courses_where_new_versions_go_stop_the_update() {
    let releases = Releases::start();
    releases.publish("0.2.0", &archive("0.2.0"));
    let release = releases.source().check(&CURRENT).await.unwrap().unwrap();
    let installed = Installed::new();
    let courses = installed.dir.path().join("courses");
    let versions = Versions::new(courses.join("versions"), vec![courses.clone()]);
    let result = releases.source().download(&release, &versions, |_| {}).await;
    assert!(matches!(result, Err(Error::Overlap(_))), "{result:?}");
    assert_eq!(names(&courses), ["notes.md"]);
}

/// While the new program is tried out, a note is written beside it and one of its files is replaced.
const MEANWHILE: &str = "mkdir courses; echo mine > courses/new.md; echo mine > marginalia-updater";

fn app_of(versions: &Versions, name: &str) -> PathBuf {
    let app = if cfg!(target_os = "macos") { "Marginalia.app" } else { "app" };
    versions.root().join(name).join(app)
}

/// What a version holds that was not in the archive never counts as part of it.
fn assert_mine_stays(versions: &Versions, name: &str) {
    let layout = Layout::of(&app_of(versions, name));
    let mine = [layout.app.with_file_name("courses").join("new.md"), layout.updater.clone()];
    let is_mine = |path: &PathBuf| fs::read_to_string(path).is_ok_and(|text| text == "mine\n");
    assert!(mine.iter().all(is_mine));
    assert!(!layout.app.exists(), "what is unchanged goes");
    assert!(matches!(versions.remove(name), Err(Error::Unfamiliar(_))));
    assert!(mine.iter().all(is_mine));
    // Once the user has taken them out, the rest can go.
    fs::remove_dir_all(mine[0].parent().unwrap()).unwrap();
    fs::remove_file(&mine[1]).unwrap();
    versions.remove(name).unwrap();
    assert!(!versions.root().join(name).exists());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_note_written_during_the_trial_is_not_part_of_the_version() {
    let releases = Releases::start();
    let installed = Installed::new();
    let versions = installed.versions();
    let seen = installed.dir.path().join("seen");
    let list = format!("{MEANWHILE}; cat '{}'/*/files.json > '{}'", versions.root().display(), seen.display());
    releases.publish("0.2.0", &archive_that("0.2.0", &list));
    let release = releases.source().check(&CURRENT).await.unwrap().unwrap();
    let staged = releases.source().download(&release, &versions, |_| {}).await.unwrap();
    let name = staged.name.clone();
    drop(staged);
    let listed = fs::read_to_string(versions.root().join(&name).join("files.json")).unwrap();
    assert!(!listed.contains("new.md"));
    assert_eq!(fs::read_to_string(seen).unwrap(), listed, "complete before anything runs");
    assert!(matches!(versions.remove(&name), Err(Error::Unfamiliar(_))));
    assert_mine_stays(&versions, &name);
}

#[tokio::test(flavor = "multi_thread")]
async fn taking_back_a_failed_download_leaves_what_is_not_from_it() {
    let releases = Releases::start();
    releases.publish("0.2.0", &archive_that("0.1.5", MEANWHILE));
    let release = releases.source().check(&CURRENT).await.unwrap().unwrap();
    let installed = Installed::new();
    let versions = installed.versions();
    let result = releases.source().download(&release, &versions, |_| {}).await;
    assert!(matches!(result, Err(Error::Unusable(_))), "{result:?}");
    let kept = versions.list().unwrap();
    assert_eq!((kept.len(), kept[0].need), (1, None), "the user finds it in the list");
    assert_mine_stays(&versions, &kept[0].name);
}
