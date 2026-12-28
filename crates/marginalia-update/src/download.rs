#[cfg(any(unix, test))]
use std::fs;
use std::{
    ffi::OsString,
    fs::File,
    io::{ErrorKind, Read as _, Seek as _, Write as _},
    path::{Component, Path, PathBuf},
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};

use flate2::read::GzDecoder;
use sha2::{Digest as _, Sha256};
use tar::EntryType;

use crate::{
    Error, Hold, Release, Source, Versions,
    files::{Files, Kind, NewFile},
    install::Layout,
    private, target,
};

const MAX_UNPACKED: u64 = 6 * 1024 * 1024 * 1024;

/// A verified new version in a folder of its own, ready to be switched to.
#[derive(Clone, Debug)]
pub struct Staged {
    pub version: semver::Version,
    /// Its name in [`Versions`].
    pub name: String,
    /// It waits for the user: nobody may remove it meanwhile.
    _hold: Hold,
}

impl Source {
    /// Downloads, verifies and unpacks `release` into a new folder of `versions`. `progress` gets 0..1. The version in
    /// use stays as it is; what a failed one has written goes again.
    pub async fn download(
        &self,
        release: &Release,
        versions: &Versions,
        progress: impl FnMut(f32),
    ) -> Result<Staged, Error> {
        let mut space = versions.enter(Duration::from_secs(5))?;
        // Whoever asks may be older than what is in use.
        space.check_newer(&release.version)?;
        let name = space.prepare(&release.version)?;
        let hold = versions.hold_name(&name)?;
        let archive = match self.fetch(release, &versions.root().join(&name), progress).await {
            Ok(archive) => archive,
            Err(error) => {
                drop(hold);
                space.take_back(&name, &Files::default());
                return Err(error);
            }
        };
        let version = release.version.clone();
        // Unpacking and the trial run take seconds: keep them off the async threads. The thread also keeps the
        // versions locked until it is done, whoever stops waiting for it.
        let (sender, done) = oneshot();
        thread::spawn(move || {
            let app = space.versions.app(&name);
            let mut files = Files::default();
            let result = unpack(archive, &app, &mut files)
                // Before anything runs: only what is from the archive belongs to the version.
                .and_then(|()| Ok(space.versions.write_list(&name, &files)?))
                .and_then(|()| trial_run(&app, &version))
                .and_then(|()| Ok(space.finish(&name)?));
            sender(match result {
                Ok(()) => Ok(Staged { version, name, _hold: hold }),
                Err(error) => {
                    drop(hold);
                    space.take_back(&name, &files);
                    Err(error)
                }
            });
        });
        done.await
    }

    /// The verified archive, at its start. It has no name in the folder (on Windows: one nobody else can open), so
    /// what is unpacked is what was checked.
    async fn fetch(&self, release: &Release, folder: &Path, mut progress: impl FnMut(f32)) -> Result<File, Error> {
        let asset = release.asset().ok_or_else(|| Error::Manifest(format!("nothing for {}", target())))?;
        let mut response = self.http.get(self.asset(release, &asset.name)).send().await?;
        if response.status().as_u16() != 200 {
            return Err(Error::Status(response.status().as_u16()));
        }
        let mut file = tempfile::tempfile_in(folder)?;
        let mut hash = Sha256::new();
        let mut received = 0u64;
        loop {
            let chunk = match response.chunk().await {
                Ok(Some(chunk)) => chunk,
                Ok(None) => break,
                Err(error) => {
                    log::warn!("download stopped: {error}");
                    return Err(Error::Interrupted { received, expected: asset.size });
                }
            };
            received += chunk.len() as u64;
            if received > asset.size {
                return Err(Error::Damaged("larger than announced".into()));
            }
            hash.update(&chunk);
            file.write_all(&chunk)?;
            progress(received as f32 / asset.size as f32);
        }
        if received < asset.size {
            return Err(Error::Interrupted { received, expected: asset.size });
        }
        let digest: String = hash.finalize().iter().map(|byte| format!("{byte:02x}")).collect();
        if !digest.eq_ignore_ascii_case(&asset.sha256) {
            return Err(Error::Damaged("the checksum differs".into()));
        }
        file.rewind()?;
        Ok(file)
    }
}

/// A one-value channel from a thread to a future.
fn oneshot<T: Send + 'static>() -> (impl FnOnce(T) + Send, impl Future<Output = T>) {
    use std::{
        sync::{Arc, Mutex},
        task::{Poll, Waker},
    };
    let shared: Arc<Mutex<(Option<T>, Option<Waker>)>> = Arc::new(Mutex::new((None, None)));
    let sender = shared.clone();
    let send = move |value| {
        let waker = {
            let mut state = sender.lock().expect("no panic while held");
            state.0 = Some(value);
            state.1.take()
        };
        if let Some(waker) = waker {
            waker.wake();
        }
    };
    let receive = std::future::poll_fn(move |cx| {
        let mut state = shared.lock().expect("no panic while held");
        match state.0.take() {
            Some(value) => Poll::Ready(value),
            None => {
                state.1 = Some(cx.waker().clone());
                Poll::Pending
            }
        }
    });
    (send, receive)
}

/// Unpacks a `.tar.gz` holding exactly one folder, whose contents become `app`. The checksum already ties the archive
/// to the signed manifest; the checks here keep a packaging mistake from reaching anything outside `app`. `files` is
/// what has been made, also after a failure.
fn unpack(archive: File, app: &Path, files: &mut Files) -> Result<(), Error> {
    let damaged = |error: std::io::Error| Error::Damaged(error.to_string());
    private::create(app)?;
    let mut tar = tar::Archive::new(GzDecoder::new(archive).take(MAX_UNPACKED));
    let mut bundle: Option<OsString> = None;
    let mut links = Vec::new();
    for entry in tar.entries().map_err(damaged)? {
        let mut entry = entry.map_err(damaged)?;
        let path = entry.path().map_err(damaged)?.into_owned();
        let unexpected = || Error::Damaged(format!("unexpected entry {}", path.display()));
        let mut parts = path.components().filter(|part| *part != Component::CurDir);
        let Some(Component::Normal(top)) = parts.next() else {
            return Err(unexpected());
        };
        if *bundle.get_or_insert_with(|| top.to_owned()) != *top {
            return Err(Error::Damaged("the archive must hold one folder".into()));
        }
        let inside: PathBuf = parts.collect();
        if !inside.components().all(|part| matches!(part, Component::Normal(_))) {
            return Err(unexpected());
        }
        let target = app.join(&inside);
        match entry.header().entry_type() {
            EntryType::Directory => folder(app, &inside, files)?,
            EntryType::Regular if !inside.as_os_str().is_empty() => {
                folder(app, inside.parent().expect("it is inside the app"), files)?;
                let mut file = NewFile::create(&target)?;
                let copied = std::io::copy(&mut entry, &mut file);
                files.0.insert(inside, file.kind());
                copied.map_err(damaged)?;
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt as _;
                    let programs = entry.header().mode().map_err(damaged)? & 0o100 != 0;
                    file.file.set_permissions(fs::Permissions::from_mode(if programs { 0o755 } else { 0o644 }))?;
                }
            }
            // Made last, so that nothing is ever written through one.
            EntryType::Symlink if cfg!(unix) && !inside.as_os_str().is_empty() => {
                links.push((inside, entry.link_name().map_err(damaged)?.ok_or_else(unexpected)?.into_owned()));
            }
            _ => return Err(unexpected()),
        }
    }
    if bundle.is_none() {
        return Err(Error::Damaged("the archive is empty".into()));
    }
    link(&links, app, files)
}

/// Makes the folder `inside` the app, and those above it, where they are missing.
fn folder(app: &Path, inside: &Path, files: &mut Files) -> std::io::Result<()> {
    if app.join(inside).is_dir() {
        return Ok(());
    }
    folder(app, inside.parent().expect("the app folder is there"), files)?;
    std::fs::create_dir(app.join(inside))?;
    files.0.insert(inside.to_owned(), Kind::Folder);
    Ok(())
}

/// Makes the symbolic links, all of which have to lead to something inside `app`.
fn link(links: &[(PathBuf, PathBuf)], app: &Path, files: &mut Files) -> Result<(), Error> {
    #[cfg(not(unix))]
    let _ = files; // there are none
    #[cfg(unix)]
    for (path, to) in links {
        std::os::unix::fs::symlink(to, app.join(path))?;
        files.0.insert(path.clone(), Kind::Link(to.clone()));
    }
    let root = app.canonicalize()?;
    for (path, to) in links {
        if to.is_absolute() || !app.join(path).canonicalize().is_ok_and(|real| real.starts_with(&root)) {
            return Err(Error::Damaged(format!("the link {} leads outside the app", path.display())));
        }
    }
    Ok(())
}

/// Runs `<app> --version`: catches a wrong architecture or a missing library before anything is replaced.
fn trial_run(app: &Path, version: &semver::Version) -> Result<(), Error> {
    let layout = Layout::of(app);
    for needed in [&layout.app, &layout.updater] {
        if !needed.is_file() {
            return Err(Error::Damaged(format!("{} is missing", needed.display())));
        }
    }
    let unusable = |error: std::io::Error| Error::Unusable(error.to_string());
    let deadline = Instant::now() + Duration::from_secs(30);
    let mut child = loop {
        let mut command = Command::new(&layout.app);
        command.arg("--version").stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
        match command.spawn() {
            Ok(child) => break child,
            // A process started elsewhere in the app while the file was unpacked still holds it for a moment.
            Err(error) if error.kind() == ErrorKind::ExecutableFileBusy && Instant::now() < deadline => {
                thread::sleep(Duration::from_millis(20));
            }
            Err(error) => return Err(unusable(error)),
        }
    };
    let status = loop {
        if let Some(status) = child.try_wait().map_err(unusable)? {
            break status;
        }
        if Instant::now() > deadline {
            let _ = child.kill();
            let _ = child.wait();
            return Err(Error::Unusable("it does not answer".into()));
        }
        thread::sleep(Duration::from_millis(20));
    };
    let mut output = String::new();
    if let Some(stdout) = child.stdout.take() {
        stdout.take(1024).read_to_string(&mut output).map_err(unusable)?;
    }
    if !status.success() {
        return Err(Error::Unusable(status.to_string()));
    }
    if output.trim() != version.to_string() {
        return Err(Error::Unusable(format!("it says it is version {:?}", output.trim())));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn archive(fill: impl FnOnce(&mut tar::Builder<File>)) -> File {
        let mut tar = tar::Builder::new(tempfile::tempfile().unwrap());
        fill(&mut tar);
        let mut plain = tar.into_inner().unwrap();
        plain.rewind().unwrap();
        let mut packed = flate2::write::GzEncoder::new(tempfile::tempfile().unwrap(), Default::default());
        std::io::copy(&mut plain, &mut packed).unwrap();
        let mut packed = packed.finish().unwrap();
        packed.rewind().unwrap();
        packed
    }

    fn file(tar: &mut tar::Builder<File>, path: &str, mode: u32) {
        let mut header = tar::Header::new_gnu();
        header.set_size(4);
        header.set_mode(mode);
        tar.append_data(&mut header, path, &b"text"[..]).unwrap();
    }

    #[cfg(unix)]
    fn symlink(tar: &mut tar::Builder<File>, path: &str, to: &str) {
        let mut header = tar::Header::new_gnu();
        header.set_entry_type(EntryType::Symlink);
        header.set_size(0);
        tar.append_link(&mut header, path, to).unwrap();
    }

    #[test]
    fn one_folder_becomes_the_app() {
        let dir = tempfile::tempdir().unwrap();
        let app = dir.path().join("app");
        let packed = archive(|tar| {
            file(tar, "Marginalia/bin/run", 0o4777);
            file(tar, "Marginalia/data", 0o666);
            #[cfg(unix)]
            symlink(tar, "Marginalia/bin/again", "../data");
        });
        let mut files = Files::default();
        unpack(packed, &app, &mut files).unwrap();
        assert_eq!(files, Files::of(&app).unwrap());
        assert_eq!(fs::read(app.join("bin/run")).unwrap(), b"text");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let mode = |path: &str| app.join(path).metadata().unwrap().permissions().mode() & 0o7777;
            assert_eq!((mode("bin/run"), mode("data")), (0o755, 0o644), "others cannot write, whatever it says");
            assert_eq!(fs::read(app.join("bin/again")).unwrap(), b"text");
        }
        let two = archive(|tar| ["a/x", "b/x"].iter().for_each(|path| file(tar, path, 0o644)));
        assert!(matches!(unpack(two, &dir.path().join("two"), &mut Files::default()), Err(Error::Damaged(_))));
    }

    #[cfg(unix)]
    #[test]
    fn a_link_cannot_lead_outside() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("private"), "secret").unwrap();
        let absolute = dir.path().join("private").display().to_string();
        for (n, to) in [absolute.as_str(), "../private", "../../private", "missing"].into_iter().enumerate() {
            let packed = archive(|tar| symlink(tar, "Marginalia/link", to));
            let result = unpack(packed, &dir.path().join(format!("app{n}")), &mut Files::default());
            assert!(matches!(result, Err(Error::Damaged(_))), "{to}: {result:?}");
        }
        // Nothing is written through a link either.
        let packed = archive(|tar| {
            symlink(tar, "Marginalia/out", "..");
            file(tar, "Marginalia/out/planted", 0o644);
        });
        assert!(unpack(packed, &dir.path().join("through"), &mut Files::default()).is_err());
        assert!(!dir.path().join("planted").exists());
    }
}
