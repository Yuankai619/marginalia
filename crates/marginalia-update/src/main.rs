//! Started by the app right before it quits ([`Handover`]), and on Linux by `install.sh`.
#![cfg_attr(windows, windows_subsystem = "windows")]

use std::process::ExitCode;

use marginalia_update::install::{Handover, Outcome};

fn main() -> ExitCode {
    #[cfg(target_os = "linux")]
    if let Some(done) = marginalia_update::setup::run(std::env::args_os().skip(1)) {
        return done;
    }
    let Some(handover) = Handover::parse(std::env::args_os().skip(1)) else {
        eprintln!("marginalia-updater is started by Marginalia");
        return ExitCode::from(2);
    };
    match handover.run() {
        Ok(Outcome::Updated) => ExitCode::SUCCESS,
        Ok(Outcome::RolledBack) => {
            eprintln!("the new version did not come up; the previous one is running again");
            ExitCode::FAILURE
        }
        Err(error) => {
            eprintln!("update failed: {error}");
            ExitCode::FAILURE
        }
    }
}
