//! Unsaved text. Every editor (page notes, handout sections) goes through this file and [`crate::drafting`], which is
//! how it talks to the user. The rules are those of apps/web/src/lib/drafts.ts, without its part about browser tabs:
//! one app runs at a time, and nobody else reads its drafts.
//!
//! - Whose it is. A draft belongs to one thing in one courses folder, named by ids that are never used again: a course
//!   that takes over a deleted one's name is another thing, and so is a copy of the same course in another folder.
//! - What is kept. Every change on screen goes through [`Drafts::put`], which stores it at the same time, so the two
//!   never differ. An image gets into the text only once it is uploaded; until then the text is what it was before.
//! - Replacing. Saving names the version the text was written on; when something else is saved by then, both are shown
//!   and the user picks. What is typed meanwhile is never dropped: every answer goes on from the text as it is then.
//!   Text that was given up can be brought back only while nothing newer has been typed in its place.
//! - When its place is gone (a handout that got shorter) the text moves to a new one ([`Drafts::move_to`]).

use std::{
    io::Write as _,
    path::{Path, PathBuf},
};

use marginalia_core::review::note_digest;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Draft {
    /// What the text belongs to: `<folder>|note/<course>/<deck>/<slide>` or `<folder>|section/<exam>/<number>`, by
    /// `uid`.
    pub key: String,
    pub markdown: String,
    /// The version of the saved text this was written on; `None`: there was nothing yet.
    pub version: Option<String>,
}

// ---- storage: one file per text ---------------------------------------------------------------------------------------

fn file(folder: &Path, key: &str) -> PathBuf {
    folder.join(format!("{}.json", note_digest(key)))
}

pub fn read(folder: &Path, key: &str) -> Option<Draft> {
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

/// Whether the text is safe on disk.
fn keep(folder: &Path, draft: &Draft) -> bool {
    write(folder, draft).inspect_err(|error| log::error!("could not keep unsaved text: {error}")).is_ok()
}

fn forget(folder: &Path, key: Option<&str>) {
    if let Some(key) = key {
        let _ = std::fs::remove_file(file(folder, key));
    }
}

/// Every draft whose key starts with `prefix`.
pub fn under(folder: &Path, prefix: &str) -> Vec<Draft> {
    let files = std::fs::read_dir(folder).into_iter().flatten().flatten();
    let drafts = files.filter_map(|file| serde_json::from_slice::<Draft>(&std::fs::read(file.path()).ok()?).ok());
    drafts.filter(|draft| draft.key.starts_with(prefix)).collect()
}

// ---- one editor -------------------------------------------------------------------------------------------------------

/// Text as it is saved now.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Text {
    pub markdown: String,
    pub version: Option<String>,
}

struct Open {
    /// Another one for each edit: opening the same thing again is not the same edit.
    id: u64,
    /// `None`: nobody can say whose text it is, so it cannot be stored.
    key: Option<String>,
    markdown: String,
    base: String,
    version: Option<String>,
    saving: bool,
}

/// Text from before is back in the editor.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Restored {
    Same,
    /// The saved text is another one by now, so saving will ask.
    Changed,
}

#[derive(Debug, PartialEq)]
pub enum Claim {
    Yes,
    /// Another save of this edit is under way.
    Busy,
    /// This edit has ended, or its last save was refused: the user decides how it goes on.
    Gone,
}

/// A save on its way.
#[derive(Clone, Debug, PartialEq)]
pub struct Save {
    id: u64,
    key: Option<String>,
    pub markdown: String,
    pub version: Option<String>,
}

/// Text the user gave up, for a while.
#[derive(Clone, Debug)]
pub struct GivenUp {
    key: Option<String>,
    markdown: String,
    version: Option<String>,
}

#[derive(Debug, PartialEq)]
pub enum Back {
    /// In the editor, which shows this now.
    Open(String),
    /// Stored; the page of that text opens it.
    Kept,
    /// Something was typed there since, and that is not replaced.
    Newer,
}

/// The editing side of one page: at most one open text.
pub struct Drafts {
    folder: PathBuf,
    open: Option<Open>,
    /// What someone else saved meanwhile (the inner `None`: it was deleted).
    conflict: Option<Option<Text>>,
    unkept: bool,
    opened: u64,
    refusals: u64,
}

impl Drafts {
    /// `folder` is where the drafts are kept.
    pub fn new(folder: PathBuf) -> Self {
        Self { folder, open: None, conflict: None, unkept: false, opened: 0, refusals: 0 }
    }

    /// Names the edit under way.
    pub fn id(&self) -> Option<u64> {
        self.open.as_ref().map(|open| open.id)
    }

    pub fn markdown(&self) -> Option<&str> {
        self.open.as_ref().map(|open| open.markdown.as_str())
    }

    pub fn dirty(&self) -> bool {
        self.open.as_ref().is_some_and(|open| open.markdown != open.base)
    }

    pub fn saving(&self) -> bool {
        self.open.as_ref().is_some_and(|open| open.saving)
    }

    /// The text on screen could not be stored, and would be lost with the app.
    pub fn unkept(&self) -> bool {
        self.unkept
    }

    fn stored(&self, key: Option<&str>) -> Option<Draft> {
        read(&self.folder, key?)
    }

    /// The only way text gets on the screen or into storage.
    fn put(&mut self, open: Open) {
        self.unkept = if open.markdown == open.base {
            forget(&self.folder, open.key.as_deref());
            false
        } else {
            let (key, markdown, version) = (open.key.clone(), open.markdown.clone(), open.version.clone());
            !key.is_some_and(|key| keep(&self.folder, &Draft { key, markdown, version }))
        };
        self.open = Some(open);
    }

    fn put_new(&mut self, key: Option<String>, markdown: String, base: String, version: Option<String>) {
        self.opened += 1;
        self.conflict = None;
        self.put(Open { id: self.opened, key, markdown, base, version, saving: false });
    }

    /// Starts editing. Text still open for something else is given up; the page asks before that. Text kept for this
    /// one from before comes back rather than being replaced. `text`: what a new one starts with, instead of `saved`.
    pub fn start(&mut self, key: Option<String>, saved: &Text, text: Option<String>) -> Option<Restored> {
        self.discard();
        if let Some(restored) = self.restore(key.clone(), saved) {
            return Some(restored);
        }
        let text = text.unwrap_or_else(|| saved.markdown.clone());
        self.put_new(key, text.clone(), text, saved.version.clone());
        None
    }

    /// Reopens text that was never saved. Never in place of what is open.
    pub fn restore(&mut self, key: Option<String>, saved: &Text) -> Option<Restored> {
        if self.open.is_some() {
            return None;
        }
        let draft = read(&self.folder, key.as_deref()?)?;
        if draft.markdown == saved.markdown {
            forget(&self.folder, key.as_deref());
            return None;
        }
        let restored = if draft.version == saved.version { Restored::Same } else { Restored::Changed };
        // Still the version it was written on: if the text changed since, saving asks which one to keep.
        self.put_new(key, draft.markdown, saved.markdown.clone(), draft.version);
        Some(restored)
    }

    /// What the editor shows now. `true`: that is something new.
    pub fn change(&mut self, markdown: String) -> bool {
        match self.open.take() {
            Some(open) if open.markdown != markdown => {
                self.put(Open { markdown, ..open });
                true
            }
            open => {
                self.open = open;
                false
            }
        }
    }

    /// Goes on with the open text as something new, because what it was written on no longer exists. `false`: nothing
    /// was typed, or the new place has unsaved text of its own.
    pub fn move_to(&mut self, key: Option<String>) -> bool {
        let stays = self.open.as_ref().is_some_and(|open| open.key == key);
        if !self.dirty() || !stays && self.stored(key.as_deref()).is_some() {
            return false;
        }
        let Some(open) = self.open.take() else { return false };
        let old = open.key.clone();
        self.conflict = None;
        self.put(Open { key, base: String::new(), version: None, ..open });
        if !stays && !self.unkept {
            forget(&self.folder, old.as_deref());
        }
        true
    }

    // ---- saving: claim, begin, then one of saved, refused and release ----

    /// How many saves were refused; one that waits for its turn must not go on after another.
    pub fn refusals(&self) -> u64 {
        self.refusals
    }

    /// One save at a time.
    pub fn claim(&mut self, id: u64) -> Claim {
        match self.open.as_mut().filter(|open| open.id == id) {
            None => Claim::Gone,
            Some(open) if open.saving => Claim::Busy,
            Some(open) => {
                open.saving = true;
                Claim::Yes
            }
        }
    }

    /// What to send, or `None` when that is what is saved already.
    pub fn begin(&mut self, id: u64) -> Option<Save> {
        self.conflict = None;
        let open = self.open.as_ref().filter(|open| open.id == id && open.markdown != open.base)?;
        Some(Save { id, key: open.key.clone(), markdown: open.markdown.clone(), version: open.version.clone() })
    }

    pub fn release(&mut self, id: u64) {
        if let Some(open) = self.open.as_mut().filter(|open| open.id == id) {
            open.saving = false;
        }
    }

    pub fn saved(&mut self, save: &Save, version: Option<String>) {
        self.release(save.id);
        if self.id() == Some(save.id) {
            // Whatever was typed while the request was on its way is written on top of what was just saved.
            if let Some(open) = self.open.take() {
                self.put(Open { base: save.markdown.clone(), version, ..open });
            }
        } else if self.open.as_ref().is_none_or(|open| open.key != save.key)
            && self.stored(save.key.as_deref()).is_some_and(|draft| draft.markdown == save.markdown)
        {
            forget(&self.folder, save.key.as_deref());
        }
    }

    /// Something else is saved by now. `false`: this edit has ended, and there is nothing to ask.
    pub fn refused(&mut self, save: &Save, current: Option<Text>) -> bool {
        self.release(save.id);
        let open = self.id() == Some(save.id);
        if open {
            self.conflict = Some(current);
            self.refusals += 1;
        }
        open
    }

    // ---- ending ----

    /// Stops editing and forgets the text.
    pub fn discard(&mut self) {
        if let Some(open) = &self.open {
            forget(&self.folder, open.key.as_deref());
            self.leave();
        }
    }

    /// Stops editing; stored text waits for the next visit.
    pub fn leave(&mut self) {
        (self.open, self.conflict, self.unkept) = (None, None, false);
    }

    // ---- a conflict; closing the question keeps editing, and it comes back with the next save ----

    /// Goes on with one's own text, alone or followed by the other under `heading`, on top of what is saved now.
    /// Returns what the editor has to show.
    pub fn keep_mine(&mut self, heading: Option<&str>) -> Option<String> {
        let theirs = self.conflict.take()?.unwrap_or_default();
        let open = self.open.take()?;
        let markdown = match heading {
            Some(heading) => both(&open.markdown, &theirs.markdown, heading),
            None => open.markdown.clone(),
        };
        self.put(Open { markdown: markdown.clone(), base: theirs.markdown, version: theirs.version, ..open });
        Some(markdown)
    }

    /// Goes on with what is saved. Returns the text given up, for [`Self::bring_back`].
    pub fn take_theirs(&mut self) -> Option<GivenUp> {
        let theirs = self.conflict.take()?.unwrap_or_default();
        let open = self.open.as_ref()?;
        let given = GivenUp { key: open.key.clone(), markdown: open.markdown.clone(), version: theirs.version };
        self.discard();
        Some(given)
    }

    pub fn bring_back(&mut self, given: &GivenUp) -> Back {
        if self.open.as_ref().is_some_and(|open| open.key == given.key) {
            if self.dirty() {
                return Back::Newer;
            }
            if let Some(open) = self.open.take() {
                self.put(Open { markdown: given.markdown.clone(), version: given.version.clone(), ..open });
            }
            return Back::Open(given.markdown.clone());
        }
        if self.stored(given.key.as_deref()).is_some() {
            return Back::Newer;
        }
        if let Some(key) = given.key.clone() {
            let (markdown, version) = (given.markdown.clone(), given.version.clone());
            keep(&self.folder, &Draft { key, markdown, version });
        }
        Back::Kept
    }
}

/// Both texts one after the other, for when the user wants to combine them by hand.
fn both(mine: &str, theirs: &str, heading: &str) -> String {
    format!("{}\n\n---\n\n## {heading}\n\n{theirs}", mine.trim_end())
}

/// The scenarios of apps/web/tests/drafts.test.mjs, under the same names. Those about several tabs have no counterpart:
/// `instance::claim` lets one app run at a time. What needs an editor (images, typing) is in `ui_test`.
#[cfg(test)]
mod tests {
    use super::*;

    /// A saved text on a server that refuses to replace a version it was not told about.
    struct Server {
        now: Option<Text>,
        saves: usize,
    }

    impl Server {
        fn new() -> Self {
            Self { now: Some(Text { markdown: "舊".into(), version: Some("v1".into()) }), saves: 0 }
        }

        fn text(&self) -> Text {
            self.now.clone().unwrap_or_default()
        }

        fn set(&mut self, markdown: &str) {
            self.saves += 1;
            self.now = Some(Text { markdown: markdown.into(), version: Some(format!("v{}", self.saves + 1)) });
        }

        fn answer(&mut self, drafts: &mut Drafts, save: &Save) -> &'static str {
            if save.version != self.text().version {
                drafts.refused(save, self.now.clone());
                return "conflict";
            }
            self.set(&save.markdown);
            drafts.saved(save, self.text().version);
            "saved"
        }

        fn save(&mut self, drafts: &mut Drafts) -> &'static str {
            let Some(id) = drafts.id() else { return "closed" };
            if drafts.claim(id) != Claim::Yes {
                return "closed";
            }
            let Some(save) = drafts.begin(id) else {
                drafts.release(id);
                return "same";
            };
            self.answer(drafts, &save)
        }
    }

    fn open(dir: &tempfile::TempDir) -> Drafts {
        Drafts::new(dir.path().join("drafts"))
    }

    impl Drafts {
        fn kept(&self, key: &str) -> Option<Draft> {
            read(&self.folder, key)
        }

        fn store(&self, key: &str, markdown: &str, version: Option<&str>) {
            write(
                &self.folder,
                &Draft { key: key.into(), markdown: markdown.into(), version: version.map(Into::into) },
            )
            .unwrap();
        }
    }

    #[test]
    fn text_is_kept_on_every_change_until_it_is_saved_typed_back_or_discarded() {
        let (dir, mut note) = (tempfile::tempdir().unwrap(), Server::new());
        let mut drafts = open(&dir);
        assert_eq!(drafts.start(Some("a".into()), &note.text(), None), None);
        assert_eq!(drafts.kept("a"), None);
        assert!(drafts.change("新".into()));
        let kept = drafts.kept("a").unwrap();
        assert_eq!((kept.markdown.as_str(), kept.version.as_deref()), ("新", Some("v1")));
        drafts.change("舊".into());
        assert_eq!(drafts.kept("a"), None);
        drafts.change("新".into());
        assert_eq!(note.save(&mut drafts), "saved");
        assert_eq!(note.text().markdown, "新");
        assert_eq!(drafts.kept("a"), None);
        assert_eq!(note.save(&mut drafts), "same");
        assert_eq!(note.saves, 1);
        drafts.change("更新".into());
        drafts.discard();
        assert_eq!(drafts.kept("a"), None);
        assert!(!drafts.change("編輯器關閉時又回報一次".into()));
        assert_eq!((drafts.id(), drafts.kept("a")), (None, None));
    }

    #[test]
    fn damaged_and_unchanged_entries_are_not_drafts() {
        let (dir, note) = (tempfile::tempdir().unwrap(), Server::new());
        let mut drafts = open(&dir);
        drafts.store("b", "舊", Some("v1"));
        assert_eq!(drafts.restore(Some("b".into()), &note.text()), None);
        assert_eq!(drafts.kept("b"), None, "it says nothing new");
        drafts.store("b", "新", Some("v1"));
        std::fs::write(file(&drafts.folder, "b"), "{").unwrap();
        assert_eq!(drafts.restore(Some("b".into()), &note.text()), None);
        assert!(under(&drafts.folder, "").is_empty());
    }

    #[test]
    fn a_restart_finds_the_draft_on_the_version_it_was_written_on() {
        let (dir, mut note) = (tempfile::tempdir().unwrap(), Server::new());
        let mut before = open(&dir);
        before.start(Some("reload".into()), &note.text(), None);
        before.change("打到一半".into());
        drop(before);
        let mut after = open(&dir);
        assert_eq!(after.restore(Some("reload".into()), &note.text()), Some(Restored::Same));
        assert_eq!(after.markdown(), Some("打到一半"));
        after.leave();
        note.set("別人改的");
        assert_eq!(after.restore(Some("reload".into()), &note.text()), Some(Restored::Changed));
        assert_eq!(note.save(&mut after), "conflict");
        assert_eq!(after.conflict, Some(note.now.clone()));
        assert_eq!(note.text().markdown, "別人改的");
    }

    #[test]
    fn text_whose_place_is_gone_moves_to_a_new_one() {
        let (dir, mut note) = (tempfile::tempdir().unwrap(), Server::new());
        let mut drafts = open(&dir);
        let numbers = |drafts: &Drafts| -> Vec<String> {
            under(&drafts.folder, "book/uid/").into_iter().map(|draft| draft.key).collect()
        };
        drafts.store("book/uid/4", "第四節", Some("v1"));
        drafts.store("book/uid-2/9", "別本", None);
        assert_eq!(numbers(&drafts), ["book/uid/4"]);
        note.now = None;
        drafts.restore(Some("book/uid/4".into()), &Text::default());
        assert!(drafts.move_to(Some("book/uid/3".into())));
        assert_eq!(numbers(&drafts), ["book/uid/3"]);
        assert_eq!(note.save(&mut drafts), "saved");
        assert_eq!(note.text().markdown, "第四節");
        assert!(numbers(&drafts).is_empty());
        // The same number can be free again: then only what it was written on is forgotten.
        note.now = None;
        let old = Text { markdown: "舊的".into(), version: Some("v7".into()) };
        drafts.start(Some("book/uid/3".into()), &old, None);
        drafts.change("改過的".into());
        assert!(drafts.move_to(Some("book/uid/3".into())));
        assert_eq!(drafts.kept("book/uid/3").unwrap().version, None);
        assert_eq!(note.save(&mut drafts), "saved");
        // Never over other unsaved text.
        drafts.start(Some("book/uid/5".into()), &Text::default(), None);
        drafts.change("第五節".into());
        drafts.store("book/uid/3", "先來的", None);
        assert!(!drafts.move_to(Some("book/uid/3".into())));
        assert_eq!(drafts.kept("book/uid/3").unwrap().markdown, "先來的");
        assert_eq!(drafts.kept("book/uid/5").unwrap().markdown, "第五節");
    }

    #[test]
    fn a_draft_never_replaces_what_is_being_typed() {
        let (dir, note) = (tempfile::tempdir().unwrap(), Server::new());
        let mut drafts = open(&dir);
        drafts.start(Some("typing".into()), &note.text(), None);
        drafts.change("正在打".into());
        drafts.store("other", "別的", Some("v1"));
        assert_eq!(drafts.restore(Some("other".into()), &note.text()), None);
        assert_eq!(drafts.markdown(), Some("正在打"));
    }

    #[test]
    fn another_course_under_the_same_name_has_its_own_drafts() {
        let (dir, note) = (tempfile::tempdir().unwrap(), Server::new());
        let mut drafts = open(&dir);
        drafts.store("/one|note/uid-1/l1/3", "x", None);
        for other in ["/one|note/uid-2/l1/3", "/two|note/uid-1/l1/3"] {
            assert_eq!(drafts.restore(Some(other.into()), &note.text()), None);
        }
    }

    #[test]
    fn what_is_typed_while_saving_stays_on_top_of_what_was_saved() {
        let (dir, mut note) = (tempfile::tempdir().unwrap(), Server::new());
        let mut drafts = open(&dir);
        drafts.start(Some("during".into()), &note.text(), None);
        drafts.change("一".into());
        let id = drafts.id().unwrap();
        assert_eq!(drafts.claim(id), Claim::Yes);
        let save = drafts.begin(id).unwrap();
        assert_eq!(drafts.claim(id), Claim::Busy, "one at a time");
        drafts.change("一二".into());
        assert_eq!(note.answer(&mut drafts, &save), "saved");
        assert!(drafts.dirty() && !drafts.saving());
        assert_eq!(drafts.kept("during").unwrap().version.as_deref(), Some("v2"));
        assert_eq!(note.save(&mut drafts), "saved");
        assert_eq!(note.text().markdown, "一二");
        assert!(!drafts.dirty());
    }

    #[test]
    fn leaving_while_it_is_being_saved_cleans_up_after_the_save_and_keeps_the_text_if_it_fails() {
        let (dir, mut note) = (tempfile::tempdir().unwrap(), Server::new());
        let mut drafts = open(&dir);
        for fails in [false, true] {
            drafts.start(Some("bye".into()), &note.text(), None);
            drafts.change(format!("離開{fails}"));
            let id = drafts.id().unwrap();
            drafts.claim(id);
            let save = drafts.begin(id).unwrap();
            drafts.leave();
            if fails {
                drafts.release(id);
                assert_eq!(drafts.kept("bye").unwrap().markdown, "離開true");
            } else {
                assert_eq!(note.answer(&mut drafts, &save), "saved");
                assert_eq!(drafts.kept("bye"), None);
            }
            assert!(!drafts.saving());
        }
    }

    #[test]
    fn a_save_says_nothing_about_a_later_edit_of_the_same_text() {
        let (dir, mut note) = (tempfile::tempdir().unwrap(), Server::new());
        let mut drafts = open(&dir);
        drafts.start(Some("again".into()), &note.text(), None);
        drafts.change("一".into());
        let id = drafts.id().unwrap();
        drafts.claim(id);
        let save = drafts.begin(id).unwrap();
        drafts.discard();
        drafts.start(Some("again".into()), &note.text(), None);
        drafts.change("二".into());
        assert_eq!(drafts.claim(id), Claim::Gone);
        assert_eq!(note.answer(&mut drafts, &save), "saved");
        assert_eq!((drafts.markdown(), drafts.dirty()), (Some("二"), true));
        assert_eq!(drafts.kept("again").unwrap().version.as_deref(), Some("v1"));
        assert_eq!(note.save(&mut drafts), "conflict");
        assert!(!drafts.refused(&save, None), "nobody is asked about an edit that has ended");
    }

    /// An editor whose save was just refused.
    fn refused(dir: &tempfile::TempDir, theirs: Option<&str>) -> (Drafts, Server) {
        let (mut drafts, mut note) = (open(dir), Server::new());
        drafts.start(Some("refused".into()), &note.text(), None);
        drafts.change("我的".into());
        match theirs {
            Some(theirs) => note.set(theirs),
            None => note.now = None,
        }
        assert_eq!(note.save(&mut drafts), "conflict");
        (drafts, note)
    }

    #[test]
    fn keeping_mine_both_or_deciding_later() {
        let dir = tempfile::tempdir().unwrap();
        let (mut mine, mut note) = refused(&dir, Some("他們的"));
        assert_eq!(mine.markdown(), Some("我的"));
        assert_eq!(note.save(&mut mine), "conflict");
        assert_eq!(mine.keep_mine(None).as_deref(), Some("我的"));
        assert_eq!(note.save(&mut mine), "saved");
        assert_eq!(note.text().markdown, "我的");

        let dir = tempfile::tempdir().unwrap();
        let (mut both, mut note) = refused(&dir, Some("他們的"));
        // An upload that ends while the question is open changes the text once more.
        both.change("我的 ![圖](assets/a.png)".into());
        let text = "我的 ![圖](assets/a.png)\n\n---\n\n## 另一版\n\n他們的";
        assert_eq!(both.keep_mine(Some("另一版")).as_deref(), Some(text));
        assert_eq!(both.markdown(), Some(text));
        assert_eq!(both.kept("refused").unwrap().version.as_deref(), Some("v2"));
        assert_eq!(note.save(&mut both), "saved");

        let dir = tempfile::tempdir().unwrap();
        let (mut deleted, mut note) = refused(&dir, None);
        assert_eq!(deleted.conflict, Some(None));
        deleted.keep_mine(None);
        assert_eq!(note.save(&mut deleted), "saved");
        assert_eq!(deleted.keep_mine(None), None, "there is nothing to decide any more");
    }

    #[test]
    fn given_up_text_comes_back_while_nothing_newer_is_there() {
        let dir = tempfile::tempdir().unwrap();
        let (mut drafts, mut note) = refused(&dir, Some("他們的"));
        let given = drafts.take_theirs().unwrap();
        assert_eq!((drafts.id(), drafts.kept("refused")), (None, None));
        // Opened again without typing: nothing is lost by bringing it back.
        drafts.start(Some("refused".into()), &note.text(), None);
        assert_eq!(drafts.bring_back(&given), Back::Open("我的".into()));
        assert_eq!(drafts.markdown(), Some("我的"));
        drafts.discard();
        // Closed: stored, and the page opens it.
        assert_eq!(drafts.bring_back(&given), Back::Kept);
        assert_eq!(drafts.restore(Some("refused".into()), &note.text()), Some(Restored::Same));
        assert_eq!(note.save(&mut drafts), "saved");
        assert_eq!(note.text().markdown, "我的");
    }

    #[test]
    fn given_up_text_never_replaces_something_newer() {
        let dir = tempfile::tempdir().unwrap();
        let (mut drafts, note) = refused(&dir, Some("他們的"));
        let given = drafts.take_theirs().unwrap();
        drafts.start(Some("refused".into()), &note.text(), None);
        drafts.change("更新的".into());
        assert_eq!(drafts.bring_back(&given), Back::Newer);
        assert_eq!(drafts.markdown(), Some("更新的"));
        // The same after moving to another page with the newer text left behind.
        drafts.leave();
        assert_eq!(drafts.bring_back(&given), Back::Newer);
        assert_eq!(drafts.kept("refused").unwrap().markdown, "更新的");
    }

    #[test]
    fn starting_to_edit_brings_back_what_is_still_kept() {
        let (dir, note) = (tempfile::tempdir().unwrap(), Server::new());
        let mut drafts = open(&dir);
        drafts.store("again", "留著的", Some("v1"));
        assert_eq!(drafts.start(Some("again".into()), &note.text(), None), Some(Restored::Same));
        assert_eq!(drafts.markdown(), Some("留著的"));
    }

    #[test]
    fn without_a_name_nothing_is_stored_and_that_is_said() {
        let (dir, mut note) = (tempfile::tempdir().unwrap(), Server::new());
        let mut drafts = open(&dir);
        assert_eq!(drafts.start(None, &note.text(), None), None);
        drafts.change("新".into());
        assert!(drafts.unkept() && under(&drafts.folder, "").is_empty());
        assert_eq!(note.save(&mut drafts), "saved");
        assert!(!drafts.unkept());
    }

    #[test]
    fn says_so_when_the_text_cannot_be_stored() {
        let (dir, note) = (tempfile::tempdir().unwrap(), Server::new());
        let mut drafts = open(&dir);
        drafts.start(Some("full".into()), &note.text(), None);
        std::fs::write(&drafts.folder, "in the way").unwrap();
        drafts.change("大".into());
        assert!(drafts.unkept());
        std::fs::remove_file(&drafts.folder).unwrap();
        drafts.change("大大".into());
        assert!(!drafts.unkept());
    }
}
