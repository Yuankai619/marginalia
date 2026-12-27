use std::{
    fs::{self, File},
    io::{ErrorKind, Read as _, Write as _},
    path::{Component, Path, PathBuf},
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};

use flate2::read::GzDecoder;
use sha2::{Digest as _, Sha256};

use crate::{Error, Release, Source, install::Layout, target};

const MAX_UNPACKED: u64 = 6 * 1024 * 1024 * 1024;

/// A verified new version, unpacked beside the installed one and ready to be exchanged with it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Staged {
    pub version: semver::Version,
    /// The unpacked app folder; it has the installed folder's shape.
    pub app: PathBuf,
}

/// The working folder: beside the app, so the exchange is a rename on one file system.
pub fn staging(install: &Path) -> Result<PathBuf, Error> {
    let name = install.file_name().ok_or_else(|| Error::Manifest("the app folder has no name".into()))?;
    Ok(install.with_file_name(format!(".{}.update", name.to_string_lossy())))
}

/// Removes what an earlier update left behind. Never touches the installed app.
pub fn clean_up(install: &Path) {
    if let Ok(staging) = staging(install)
        && staging.symlink_metadata().is_ok_and(|meta| meta.is_dir())
        && let Err(error) = fs::remove_dir_all(&staging)
    {
        log::warn!("could not remove {}: {error}", staging.display());
    }
}

impl Source {
    /// Downloads, verifies and unpacks `release` for the app installed at `install`. `progress` gets 0..1.
    /// Any failure removes everything that was written.
    pub async fn download(
        &self,
        release: &Release,
        install: &Path,
        progress: impl FnMut(f32),
    ) -> Result<Staged, Error> {
        clean_up(install);
        let result = self.download_into(release, install, progress).await;
        if result.is_err() {
            clean_up(install);
        }
        result
    }

    async fn download_into(
        &self,
        release: &Release,
        install: &Path,
        mut progress: impl FnMut(f32),
    ) -> Result<Staged, Error> {
        let asset = release.asset().ok_or_else(|| Error::Manifest(format!("nothing for {}", target())))?;
        let staging = staging(install)?;
        fs::create_dir(&staging)?;
        let archive = staging.join("download");

        let mut response = self.http.get(self.asset(release, &asset.name)).send().await?;
        if response.status().as_u16() != 200 {
            return Err(Error::Status(response.status().as_u16()));
        }
        let mut file = File::create_new(&archive)?;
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
        file.sync_all()?;
        drop(file);
        let digest: String = hash.finalize().iter().map(|byte| format!("{byte:02x}")).collect();
        if !digest.eq_ignore_ascii_case(&asset.sha256) {
            return Err(Error::Damaged("the checksum differs".into()));
        }

        let name = install.file_name().unwrap_or_default().to_owned();
        let version = release.version.clone();
        // Unpacking and the trial run take seconds: keep them off the async threads.
        let (sender, done) = oneshot();
        thread::spawn(move || {
            let result = unpack(&archive, &staging.join("unpacked")).and_then(|app| {
                fs::remove_file(&archive)?;
                // Bundles are named after the app; keep whatever name the user gave the installed folder.
                let renamed = staging.join(&name);
                fs::rename(app, &renamed)?;
                trial_run(&renamed, &version)?;
                Ok(Staged { version, app: renamed })
            });
            sender(result);
        });
        done.await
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

/// Unpacks a `.tar.gz` holding exactly one folder and returns that folder. The checksum already ties the archive to
/// the signed manifest; the path checks keep a packaging mistake from writing elsewhere.
fn unpack(archive: &Path, into: &Path) -> Result<PathBuf, Error> {
    let damaged = |error: std::io::Error| Error::Damaged(error.to_string());
    fs::create_dir(into)?;
    let mut tar = tar::Archive::new(GzDecoder::new(File::open(archive)?).take(MAX_UNPACKED));
    tar.set_preserve_permissions(true);
    for entry in tar.entries().map_err(damaged)? {
        let mut entry = entry.map_err(damaged)?;
        let path = entry.path().map_err(damaged)?.into_owned();
        if !path.components().all(|part| matches!(part, Component::Normal(_) | Component::CurDir)) {
            return Err(Error::Damaged(format!("unexpected path {}", path.display())));
        }
        if !entry.unpack_in(into).map_err(damaged)? {
            return Err(Error::Damaged(format!("unexpected path {}", path.display())));
        }
    }
    let mut folders = fs::read_dir(into)?.collect::<Result<Vec<_>, _>>()?;
    match (folders.pop(), folders.is_empty()) {
        (Some(folder), true) if folder.file_type()?.is_dir() => Ok(folder.path()),
        _ => Err(Error::Damaged("the archive must hold one folder".into())),
    }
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
