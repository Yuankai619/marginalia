//! Unsaved text, kept on disk while it is typed so that a crash or a power cut loses nothing. One file per text.
//!
//! The rules are those of apps/web/src/lib/drafts.ts, without its part about browser tabs: only one app runs at a
//! time. A draft names what it belongs to by ids that are never used again, so a new course with an old name does not
//! get it, and the version it was written on, so that saving still notices what others saved meanwhile.

use std::{
    io::Write as _,
    path::{Path, PathBuf},
};

use gpui_kit::App;
use marginalia_core::review::note_digest;
use serde::{Deserialize, Serialize};

use crate::session::session;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Draft {
    /// What the text belongs to: `note/<course>/<deck>/<slide>` or `section/<exam>/<number>`, by `uid`.
    pub key: String,
    pub markdown: String,
    /// The version of the saved text this was written on; `None`: there was nothing yet.
    pub version: Option<String>,
}

fn file(folder: &Path, key: &str) -> PathBuf {
    folder.join(format!("{}.json", note_digest(key)))
}

fn read(folder: &Path, key: &str) -> Option<Draft> {
    let draft: Draft = serde_json::from_slice(&std::fs::read(file(folder, key)).ok()?).ok()?;
    (draft.key == key).then_some(draft)
}

fn write(folder: &Path, draft: &Draft) -> std::io::Result<()> {
    std::fs::create_dir_all(folder)?;
    let mut temporary = tempfile::NamedTempFile::new_in(folder)?;
    temporary.write_all(&serde_json::to_vec(draft)?)?;
    temporary.persist(file(folder, &draft.key))?;
    Ok(())
}

fn folder(cx: &App) -> PathBuf {
    session(cx).read(cx).paths.drafts()
}

pub fn get(key: &str, cx: &App) -> Option<Draft> {
    read(&folder(cx), key)
}

/// Every draft whose key starts with `prefix`.
pub fn under(prefix: &str, cx: &App) -> Vec<Draft> {
    find(&folder(cx), prefix)
}

fn find(folder: &Path, prefix: &str) -> Vec<Draft> {
    let files = std::fs::read_dir(folder).into_iter().flatten().flatten();
    let drafts = files.filter_map(|file| serde_json::from_slice::<Draft>(&std::fs::read(file.path()).ok()?).ok());
    drafts.filter(|draft| draft.key.starts_with(prefix)).collect()
}

/// Whether the text is safe on disk.
pub fn keep(draft: &Draft, cx: &App) -> bool {
    write(&folder(cx), draft).inspect_err(|error| log::error!("could not keep unsaved text: {error}")).is_ok()
}

pub fn forget(key: &str, cx: &App) {
    let _ = std::fs::remove_file(file(&folder(cx), key));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_draft_is_found_by_what_it_belongs_to() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("drafts");
        let draft = Draft { key: "note/a/ch1/1".into(), markdown: "還沒存".into(), version: Some("v".into()) };
        assert_eq!(read(&folder, &draft.key), None);
        write(&folder, &draft).unwrap();
        let newer = Draft { markdown: "又多打了字".into(), ..draft.clone() };
        write(&folder, &newer).unwrap();
        assert_eq!(read(&folder, &draft.key), Some(newer));
        assert_eq!(read(&folder, "note/b/ch1/1"), None);
        assert_eq!((find(&folder, "note/a/").len(), find(&folder, "note/b/").len()), (1, 0));
        std::fs::write(file(&folder, &draft.key), "{").unwrap();
        assert_eq!(read(&folder, &draft.key), None);
    }
}
