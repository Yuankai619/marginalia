//! Typed client for the backend's HTTP API. The shapes and paths are those of docs/architecture.md.

mod api;
mod sse;
mod types;

pub use api::*;
pub use sse::FrameParser;
pub use types::*;
