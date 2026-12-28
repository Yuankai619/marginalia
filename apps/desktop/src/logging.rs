//! A plain log file for bug reports. Requests and the session token are never logged.

use std::{fs::File, io::Write as _, path::Path, sync::Mutex};

use log::{LevelFilter, Log, Metadata, Record};

struct Logger {
    file: Option<Mutex<File>>,
    verbose: bool,
}

impl Log for Logger {
    fn enabled(&self, metadata: &Metadata<'_>) -> bool {
        let ours = metadata.target().starts_with("marginalia");
        metadata.level() <= log::Level::Warn || (ours && metadata.level() <= log::Level::Info) || (ours && self.verbose)
    }

    fn log(&self, record: &Record<'_>) {
        if !self.enabled(record.metadata()) {
            return;
        }
        let line = format!("{} {} {}\n", record.level(), record.target(), record.args());
        if cfg!(debug_assertions) || self.file.is_none() {
            eprint!("{line}");
        }
        if let Some(file) = &self.file
            && let Ok(mut file) = file.lock()
        {
            let _ = file.write_all(line.as_bytes());
        }
    }

    fn flush(&self) {}
}

/// Starts a new log; the last run's is kept beside it as `<name>.old`.
pub fn init(path: &Path) {
    let file = path.parent().and_then(|folder| {
        std::fs::create_dir_all(folder).ok()?;
        let _ = std::fs::rename(path, path.with_extension("log.old"));
        File::create(path).ok()
    });
    let verbose = std::env::var_os("MARGINALIA_LOG").is_some();
    let logger = Logger { file: file.map(Mutex::new), verbose };
    if log::set_boxed_logger(Box::new(logger)).is_ok() {
        log::set_max_level(if verbose { LevelFilter::Debug } else { LevelFilter::Info });
    }
}
