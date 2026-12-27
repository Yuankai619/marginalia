//! `marginalia-updater --pid <app> --install <folder> --staged <folder>`: started by the app right before it quits.
#![cfg_attr(windows, windows_subsystem = "windows")]

use std::{path::PathBuf, process::ExitCode};

use marginalia_update::install::{Outcome, run};

fn main() -> ExitCode {
    let mut args = std::env::args_os().skip(1);
    let (mut pid, mut install, mut staged) = (None, None, None);
    while let (Some(name), Some(value)) = (args.next(), args.next()) {
        match name.to_str() {
            Some("--pid") => pid = value.to_str().and_then(|value| value.parse().ok()),
            Some("--install") => install = Some(PathBuf::from(value)),
            Some("--staged") => staged = Some(PathBuf::from(value)),
            _ => {}
        }
    }
    let (Some(pid), Some(install), Some(staged)) = (pid, install, staged) else {
        eprintln!("usage: marginalia-updater --pid <pid> --install <folder> --staged <folder>");
        return ExitCode::from(2);
    };
    match run(pid, &install, &staged) {
        Ok(Outcome::Updated) => ExitCode::SUCCESS,
        Ok(Outcome::RolledBack) => {
            eprintln!("the new version did not come up; the previous one is back");
            ExitCode::FAILURE
        }
        Err(error) => {
            eprintln!("update failed: {error}");
            ExitCode::FAILURE
        }
    }
}
