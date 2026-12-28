//! Typed client for the backend's HTTP API. The shapes and paths are those of docs/architecture.md.

mod api;
mod sse;
mod types;

pub use api::{Client, Error, Result, UploadFile, encode_segment};
pub use sse::FrameParser;
pub use types::*;
