//! Rules both readers follow (docs/architecture.md): the note format, note images, review records, editor commands
//! and the exam pages' two languages. No UI and no I/O; each module names the web file it mirrors.

pub mod blocks;
pub mod diff;
pub mod edit;
pub mod images;
pub mod keys;
pub mod note;
pub mod review;
pub mod strings;
pub mod time;
