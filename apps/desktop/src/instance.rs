//! One app per data folder: a second backend would treat the first one's running jobs as crashed.

use std::{
    fs::{File, TryLockError},
    path::Path,
};

/// Holds the lock until dropped; the system releases it however the app ends.
pub fn claim(data: &Path) -> std::io::Result<File> {
    std::fs::create_dir_all(data)?;
    let file = File::options().create(true).truncate(false).write(true).open(data.join("desktop.lock"))?;
    match file.try_lock() {
        Ok(()) => Ok(file),
        Err(TryLockError::WouldBlock) => {
            Err(std::io::Error::other(format!("already running with the data in {}", data.display())))
        }
        Err(TryLockError::Error(error)) => Err(error),
    }
}
