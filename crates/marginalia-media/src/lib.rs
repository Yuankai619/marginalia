//! Plays a local recording. ffmpeg (which the backend needs anyway) decodes it to plain frames and samples, so every
//! format the backend can transcribe also plays, with the same code on each system.
//!
//! [`Player`] has no callbacks: the view calls [`Player::poll`] while it is on screen and draws the frame it gets.

mod output;
mod player;
mod source;

pub use output::Output;
pub use player::{Frame, Player};
pub use source::Source;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("could not run ffmpeg: {0}")]
    Io(#[from] std::io::Error),
    #[error("ffmpeg cannot play this file: {0}")]
    Unplayable(String),
}
