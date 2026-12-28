//! The local Python backend as a child process, and the tools it needs on this computer.

mod process;
pub mod tools;

pub use process::{Backend, Error, Launch, Runtime};
