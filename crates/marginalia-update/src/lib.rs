//! Updates of the desktop app from GitHub Releases (docs/desktop.md, Updates).
//!
//! 1. [`Source::check`] downloads a small manifest and its minisign signature. Nothing in it is read before the
//!    signature matches the public key built into the app.
//! 2. [`Source::download`] fetches this platform's archive, checks size and SHA-256 against the manifest, unpacks
//!    the checked bytes into a new folder of [`Versions`] and runs the new program once.
//! 3. The app starts `marginalia-updater` ([`install`]) and quits. The updater starts the new version and, once that
//!    reports that it came up, makes it the one in use by replacing one small file. Otherwise the old one goes on.
//!
//! No installed file is ever changed, nothing outside the versions' own folder is written, and no version is deleted
//! unless the user asks for it, and then only the files that were in its archive.

mod data;
mod download;
mod files;
pub mod install;
mod manifest;
mod private;
#[cfg(target_os = "linux")]
pub mod setup;
mod versions;

pub use download::Staged;
pub use manifest::{Asset, Release};
pub use versions::{Hold, Kept, Need, Versions};

use std::time::Duration;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("this build has no update key")]
    NoKey,
    #[error("could not reach the release source: {0}")]
    Network(#[from] reqwest::Error),
    #[error("the release source answered {0}")]
    Status(u16),
    /// The connection ended early or stalled.
    #[error("the download was interrupted after {received} of {expected} bytes")]
    Interrupted { received: u64, expected: u64 },
    #[error("the signature does not match: {0}")]
    Signature(String),
    #[error("the release manifest is not usable: {0}")]
    Manifest(String),
    #[error("the download is damaged: {0}")]
    Damaged(String),
    #[error("the new version does not start on this computer: {0}")]
    Unusable(String),
    #[error("other people can change what is in {0}")]
    Shared(std::path::PathBuf),
    #[error("the folder for new versions and {0} are inside one another")]
    Overlap(std::path::PathBuf),
    #[error("version {0} is in use already")]
    Older(semver::Version),
    #[error("this version is still needed")]
    Running,
    /// Someone put it there, or changed it.
    #[error("{0} does not belong to the version")]
    Unfamiliar(std::path::PathBuf),
    #[error("another update is under way")]
    Busy,
    #[error("cannot write the new version: {0}")]
    Io(#[from] std::io::Error),
}

/// `linux-x86_64`, `macos-aarch64`, …: the keys of the manifest's `assets`.
pub fn target() -> String {
    format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH)
}

/// Where releases come from and the key they must be signed with.
#[derive(Clone, Debug)]
pub struct Source {
    http: reqwest::Client,
    base: String,
    key: String,
}

impl Source {
    /// `base` is the repository's releases page, e.g. `https://github.com/<owner>/<repo>/releases`;
    /// `key` the base64 line of a minisign public key.
    pub fn new(base: impl Into<String>, key: impl Into<String>) -> Self {
        let http = reqwest::Client::builder()
            .user_agent("marginalia-desktop")
            .connect_timeout(Duration::from_secs(15))
            // Per read, not per download: a slow line may take long, a dead one must not hang.
            .read_timeout(Duration::from_secs(30))
            .build()
            .expect("the HTTP client's options are fixed");
        Self { http, base: base.into().trim_end_matches('/').to_owned(), key: key.into() }
    }

    fn latest(&self, name: &str) -> String {
        format!("{}/latest/download/{name}", self.base)
    }

    fn asset(&self, release: &Release, name: &str) -> String {
        format!("{}/download/v{}/{name}", self.base, release.version)
    }
}
