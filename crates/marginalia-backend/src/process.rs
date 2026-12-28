//! Runs `marginalia desktop` (server/marginalia/desktop.py) as a child and speaks its handshake.

use std::{
    ffi::OsString,
    fs::File,
    io::{BufRead as _, BufReader, Read as _, Seek as _, SeekFrom, Write as _},
    path::{Path, PathBuf},
    process::{Child, ChildStdin, Command, ExitStatus, Stdio},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

use serde::Deserialize;

/// Importing numpy, ctranslate2 and the agent SDK from a cold disk takes a while.
const START_TIMEOUT: Duration = Duration::from_secs(90);
/// The backend's own limit is 5 s (desktop.py GRACE).
const STOP_TIMEOUT: Duration = Duration::from_secs(8);
const LOG_TAIL: u64 = 4000;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("the backend is not installed: {0} is missing")]
    Missing(PathBuf),
    #[error("could not start the backend: {0}")]
    Io(#[from] std::io::Error),
    #[error("the backend ended while starting ({status}):\n{log}")]
    Ended { status: ExitStatus, log: String },
    #[error("the backend did not answer in time:\n{log}")]
    Timeout { log: String },
}

/// The interpreter and code the backend runs from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Runtime {
    python: PathBuf,
    /// Set as PYTHONPATH; `None` when the interpreter's own environment has the package.
    packages: Option<PathBuf>,
}

impl Runtime {
    /// The runtime the release workflow packs beside the app (`backend/python`, `backend/packages`).
    pub fn bundled(backend: &Path) -> Self {
        let python = if cfg!(windows) { "python/python.exe" } else { "python/bin/python3" };
        Self { python: backend.join(python), packages: Some(backend.join("packages")) }
    }

    /// A repository checkout whose `server/` has been set up with `uv sync`.
    pub fn checkout(server: &Path) -> Self {
        let python = if cfg!(windows) { ".venv/Scripts/python.exe" } else { ".venv/bin/python" };
        Self { python: server.join(python), packages: None }
    }

    pub fn exists(&self) -> bool {
        self.python.is_file()
    }

    /// `python -m marginalia`, for arguments to be added: only the given packages, never the user's site folder or
    /// PYTHON* settings.
    pub fn command(&self, courses: &Path, path: &OsString) -> Command {
        // The export refuses to read through links, and the courses folder may be behind one. Windows would answer
        // with a `\\?\` path, which not every program takes.
        let resolved = if cfg!(unix) { courses.canonicalize().ok() } else { None };
        let courses = resolved.as_deref().unwrap_or(courses);
        let mut command = Command::new(&self.python);
        // -P: `python -m` would put the working directory first on the import path.
        command.args(["-P", "-s", "-u", "-m", "marginalia"]);
        for (name, _) in std::env::vars_os() {
            if name.to_string_lossy().starts_with("PYTHON") {
                command.env_remove(name);
            }
        }
        for name in SERVER_SETTINGS {
            command.env_remove(name);
        }
        if let Some(packages) = &self.packages {
            command.env("PYTHONPATH", packages);
        }
        command
            .env("PATH", path)
            .env("PYTHONUTF8", "1")
            // The bundle may be read-only and is replaced as a whole by updates.
            .env("PYTHONDONTWRITEBYTECODE", "1")
            .env("MARGINALIA_COURSES", courses)
            // Never the courses: programs look for code and settings where they are started.
            .current_dir(self.python.parent().unwrap_or(Path::new("/")));
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt as _;
            command.creation_flags(windows_sys::Win32::System::Threading::CREATE_NO_WINDOW);
        }
        command
    }
}

/// Settings of the private server (docs/architecture.md, Private server). Left over in the user's environment, they would
/// ask for a login the app cannot give, or refuse uploads and downloads.
const SERVER_SETTINGS: [&str; 10] = [
    "MARGINALIA_ALLOWED_ORIGINS",
    "MARGINALIA_AUTH_PASSWORD_FILE",
    "MARGINALIA_CLAUDE_LOGIN_COMMAND",
    "MARGINALIA_GPU",
    "MARGINALIA_MIN_FREE_GB",
    "MARGINALIA_MODEL_DOWNLOADS",
    "MARGINALIA_ROOT",
    "MARGINALIA_STATIC_DIST",
    "MARGINALIA_WEB_DIST",
    "MARGINALIA_WHISPER_REVISION",
];

/// What to start and where it keeps things.
#[derive(Clone, Debug)]
pub struct Launch {
    pub runtime: Runtime,
    pub courses: PathBuf,
    pub path: OsString,
    pub log: PathBuf,
    /// The built web reader that exports start from.
    pub reader: PathBuf,
}

/// A running backend. Dropping it stops the process.
pub struct Backend {
    child: Child,
    stdin: Option<ChildStdin>,
    log: PathBuf,
    #[cfg(windows)]
    _job: windows::Job,
    pub port: u16,
    pub token: String,
    pub ffmpeg: Option<PathBuf>,
}

#[derive(Deserialize)]
struct Ready {
    port: u16,
    ffmpeg: Option<PathBuf>,
}

impl Backend {
    /// Starts the backend and waits until it accepts requests. Blocks; call it off the UI thread.
    pub fn start(launch: &Launch) -> Result<Self, Error> {
        if !launch.runtime.exists() {
            return Err(Error::Missing(launch.runtime.python.clone()));
        }
        std::fs::create_dir_all(&launch.courses)?;
        if let Some(parent) = launch.log.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let token = new_token();
        let mut command = launch.runtime.command(&launch.courses, &launch.path);
        command.env("MARGINALIA_STATIC_DIST", &launch.reader);
        command.arg("desktop").stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(File::create(&launch.log)?);
        let mut child = command.spawn()?;
        #[cfg(windows)]
        let job = windows::Job::holding(&child)?;
        let mut stdin = child.stdin.take().expect("stdin is piped");
        let stdout = child.stdout.take().expect("stdout is piped");
        let mut backend = Self {
            child,
            stdin: None,
            log: launch.log.clone(),
            #[cfg(windows)]
            _job: job,
            port: 0,
            token,
            ffmpeg: None,
        };
        // A child that died already closes the pipe; the wait below reports why.
        let _ = writeln!(stdin, "{}", serde_json::json!({ "token": backend.token }));
        backend.stdin = Some(stdin);

        let (sender, ready) = mpsc::channel();
        thread::spawn(move || {
            let mut lines = BufReader::new(stdout).lines();
            let first = lines.by_ref().map_while(Result::ok).find_map(|line| serde_json::from_str::<Ready>(&line).ok());
            if let Some(first) = first {
                let _ = sender.send(first);
            }
            // Keep reading so that a stray print can never fill the pipe and block the backend.
            lines.map_while(Result::ok).for_each(|line| log::info!("backend: {line}"));
        });
        match ready.recv_timeout(START_TIMEOUT) {
            Ok(ready) => {
                backend.port = ready.port;
                backend.ffmpeg = ready.ffmpeg;
                Ok(backend)
            }
            Err(mpsc::RecvTimeoutError::Timeout) => Err(Error::Timeout { log: backend.log_tail() }),
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                let status = backend.child.wait()?;
                Err(Error::Ended { status, log: backend.log_tail() })
            }
        }
    }

    /// The exit status once the process has ended by itself.
    pub fn ended(&mut self) -> Option<ExitStatus> {
        self.child.try_wait().ok().flatten()
    }

    pub fn log_tail(&self) -> String {
        tail(&self.log).unwrap_or_default()
    }

    /// Asks the backend to finish by closing its stdin, then ends whatever is left of it. Blocks for at most 8 s.
    pub fn stop(&mut self) {
        self.stdin = None;
        let deadline = Instant::now() + STOP_TIMEOUT;
        while Instant::now() < deadline {
            if !matches!(self.child.try_wait(), Ok(None)) {
                return;
            }
            thread::sleep(Duration::from_millis(25));
        }
        log::warn!("the backend did not stop in time; ending it");
        self.kill();
    }

    fn kill(&mut self) {
        // desktop.py leads its own process group, so this reaches the tools it started and nothing else.
        #[cfg(unix)]
        if let Some(group) = rustix::process::Pid::from_raw(self.child.id() as i32) {
            let _ = rustix::process::kill_process_group(group, rustix::process::Signal::KILL);
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Drop for Backend {
    fn drop(&mut self) {
        if matches!(self.child.try_wait(), Ok(None)) {
            self.stop();
        }
    }
}

/// 256 random bits, hex.
fn new_token() -> String {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).expect("the system has a random source");
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn tail(path: &Path) -> std::io::Result<String> {
    let mut file = File::open(path)?;
    let length = file.metadata()?.len();
    file.seek(SeekFrom::Start(length.saturating_sub(LOG_TAIL)))?;
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)?;
    Ok(String::from_utf8_lossy(&bytes).trim().to_owned())
}

#[cfg(windows)]
mod windows {
    //! A job object ends the backend and everything it started when the app's handle closes, however the app ends.

    use std::{io, mem::size_of, os::windows::io::AsRawHandle as _, process::Child, ptr::null};

    use windows_sys::Win32::{
        Foundation::{CloseHandle, HANDLE},
        System::JobObjects::{
            AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
            JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation, SetInformationJobObject,
        },
    };

    pub struct Job(HANDLE);

    // SAFETY: a job handle may be used and closed from any thread.
    unsafe impl Send for Job {}
    // SAFETY: as above; the type has no methods that use the handle through a shared reference.
    unsafe impl Sync for Job {}

    impl Job {
        pub fn holding(child: &Child) -> io::Result<Self> {
            // SAFETY: plain Win32 calls with valid pointers and sizes; the handle is owned by `Job` at once.
            unsafe {
                let job = Self(CreateJobObjectW(null(), null()));
                if job.0.is_null() {
                    return Err(io::Error::last_os_error());
                }
                let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
                limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
                let size = size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32;
                let info = (&raw const limits).cast();
                if SetInformationJobObject(job.0, JobObjectExtendedLimitInformation, info, size) == 0
                    || AssignProcessToJobObject(job.0, child.as_raw_handle()) == 0
                {
                    return Err(io::Error::last_os_error());
                }
                Ok(job)
            }
        }
    }

    impl Drop for Job {
        fn drop(&mut self) {
            // SAFETY: the handle is valid and closed once.
            unsafe { CloseHandle(self.0) };
        }
    }
}
