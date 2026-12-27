//! The whole check → download → verify path against a release source on this computer.
#![cfg(unix)]

use std::{
    collections::HashMap,
    fs,
    io::{Read as _, Write as _},
    net::TcpListener,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    thread,
};

use flate2::{Compression, write::GzEncoder};
use marginalia_update::{Error, Source, install::Layout, target};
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
    let mut tar = tar::Builder::new(GzEncoder::new(Vec::new(), Compression::fast()));
    let script = format!("#!/bin/sh\necho {version}\n");
    let layout = Layout::of(Path::new("Marginalia"));
    for program in [layout.app, layout.updater] {
        let mut header = tar::Header::new_gnu();
        header.set_size(script.len() as u64);
        header.set_mode(0o755);
        tar.append_data(&mut header, program, script.as_bytes()).unwrap();
    }
    tar.into_inner().unwrap().finish().unwrap()
}

/// An installed app and the user data beside it, with a check that neither changed.
struct Installed {
    _dir: tempfile::TempDir,
    root: PathBuf,
}

impl Installed {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("marginalia");
        fs::create_dir(&root).unwrap();
        fs::write(root.join("marginalia"), "the installed version").unwrap();
        fs::write(dir.path().join("notes.md"), "使用者的筆記").unwrap();
        Self { _dir: dir, root }
    }

    fn assert_untouched(&self) {
        assert_eq!(fs::read_to_string(self.root.join("marginalia")).unwrap(), "the installed version");
        assert_eq!(fs::read_to_string(self.root.with_file_name("notes.md")).unwrap(), "使用者的筆記");
        let mut names: Vec<_> =
            fs::read_dir(self.root.parent().unwrap()).unwrap().map(|entry| entry.unwrap().file_name()).collect();
        names.sort();
        assert_eq!(names, ["marginalia", "notes.md"], "nothing is left behind");
    }
}

const CURRENT: Version = Version::new(0, 1, 0);

#[tokio::test(flavor = "multi_thread")]
async fn a_signed_release_is_downloaded_and_staged() {
    let releases = Releases::start();
    releases.publish("0.2.0", &archive("0.2.0"));
    let release = releases.source().check(&CURRENT).await.unwrap().expect("0.2.0 is newer");
    assert_eq!((release.version.to_string().as_str(), release.notes.as_str()), ("0.2.0", "修正"));

    let installed = Installed::new();
    let mut seen = 0.0;
    let staged = releases.source().download(&release, &installed.root, |fraction| seen = fraction).await.unwrap();
    assert_eq!(seen, 1.0);
    assert!(Layout::of(&staged.app).app.is_file());
    marginalia_update::clean_up(&installed.root);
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
    let result = releases.source().download(&release, &installed.root, |_| {}).await;
    assert!(matches!(result, Err(Error::Damaged(_))), "{result:?}");
    installed.assert_untouched();

    let half = good[..good.len() / 2].to_vec();
    releases.files.lock().unwrap().insert(path.into(), Reply { length: good.len(), body: half });
    let result = releases.source().download(&release, &installed.root, |_| {}).await;
    assert!(matches!(result, Err(Error::Interrupted { .. })), "{result:?}");
    installed.assert_untouched();

    releases.files.lock().unwrap().remove(path);
    let result = releases.source().download(&release, &installed.root, |_| {}).await;
    assert!(matches!(result, Err(Error::Status(404))), "{result:?}");
    installed.assert_untouched();

    // The same release works once the source is healthy again.
    releases.put(path, good);
    assert!(releases.source().download(&release, &installed.root, |_| {}).await.is_ok());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_program_that_does_not_run_or_is_mislabelled_is_refused() {
    let releases = Releases::start();
    releases.publish("0.2.0", &archive("0.1.5"));
    let release = releases.source().check(&CURRENT).await.unwrap().unwrap();
    let installed = Installed::new();
    let result = releases.source().download(&release, &installed.root, |_| {}).await;
    assert!(matches!(result, Err(Error::Unusable(_))), "{result:?}");
    installed.assert_untouched();
}
