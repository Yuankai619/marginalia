//! An editor on a page: its unsaved text ([`crate::drafts`] has the rules), saving it, and what the user is asked and
//! told. Page notes and handout sections only say what is theirs ([`Page`]).

use std::time::Duration;

use gpui_kit::{App, Context, Entity, SharedString, Subscription, Task, Window, component::WindowExt as _};
use marginalia_client::{Client, Outcome, SavedText};
use marginalia_core::strings::Strings;

use crate::{
    clock,
    conflict::{self, Choice},
    drafts::{self, Back, Claim, Drafts, GivenUp, Restored, Text},
    editor::{self, NoteEditor},
    net,
    session::{client, session},
    shell::{self, Route},
    ui,
};

/// A page with an editor.
pub trait Page: Sized + 'static {
    /// What on the page is edited: a slide, a section.
    type Place: Clone + PartialEq + 'static;
    type Meta: Clone + Default + Send + 'static;
    /// What [`Self::write`] found out besides the answer, for [`Self::place_gone`].
    type News: Send + 'static;

    fn editing(&self) -> &Editing<Self>;
    fn editing_mut(&mut self) -> &mut Editing<Self>;
    fn strings(cx: &App) -> &'static Strings;
    /// Names the text of `place` among the drafts of its courses folder.
    fn draft_name(&self, place: &Self::Place) -> String;
    fn make_editor(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) -> Entity<NoteEditor>;
    /// Saves on top of `version`.
    fn write(
        &self,
        client: Client,
        place: &Self::Place,
        markdown: String,
        version: Option<String>,
    ) -> impl Future<Output = (marginalia_client::Result<Outcome<Self::Meta>>, Self::News)> + Send + 'static;
    /// Shows what is saved at `place` now, where that is on screen; `None`: it was deleted.
    fn show_saved(
        &mut self,
        place: &Self::Place,
        saved: Option<SavedText<Self::Meta>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    );
    /// The editor is there, or gone.
    fn switched(&mut self, window: &mut Window, cx: &mut Context<Self>);
    /// Everything typed is saved.
    fn all_saved(&mut self, _: &mut Window, _: &mut Context<Self>) {}
    /// After a refused save: whether the text went on somewhere else, because its place no longer exists.
    fn place_gone(&mut self, _: Self::News, _: &mut Window, _: &mut Context<Self>) -> bool {
        false
    }
    /// Where the text of `place` is edited.
    fn route(&self, place: &Self::Place) -> Route;
}

struct Open<P: Page> {
    editor: Entity<NoteEditor>,
    place: P::Place,
    saved_at: Option<String>,
    /// The user was told that the text on screen is not on disk.
    told: bool,
    _subscription: Subscription,
}

pub struct Editing<P: Page> {
    drafts: Drafts,
    open: Option<Open<P>>,
    /// What is saved now, while the user is asked.
    theirs: Option<Option<SavedText<P::Meta>>>,
    /// Text just given up is on offer, until something newer is typed.
    offer: Option<u64>,
    offers: u64,
}

/// Marks the notification that offers given-up text.
struct Offer;

impl<P: Page> Editing<P> {
    pub fn new(cx: &App) -> Self {
        let folder = session(cx).read(cx).paths.drafts();
        Self { drafts: Drafts::new(folder), open: None, theirs: None, offer: None, offers: 0 }
    }

    pub fn editor(&self) -> Option<&Entity<NoteEditor>> {
        self.open.as_ref().map(|open| &open.editor)
    }

    pub fn place(&self) -> Option<&P::Place> {
        self.open.as_ref().map(|open| &open.place)
    }

    pub fn saving(&self) -> bool {
        self.drafts.saving()
    }

    pub fn uploading(&self, cx: &App) -> bool {
        self.editor().is_some_and(|editor| editor.read(cx).uploading())
    }

    pub fn dirty(&self) -> bool {
        self.drafts.dirty()
    }

    pub fn saved_at(&self) -> Option<&str> {
        self.open.as_ref()?.saved_at.as_deref()
    }

    /// Whether going away now would lose something: text, an image on its way, or the answer to a save.
    pub fn unsaved(&self, cx: &App) -> bool {
        self.open.is_some() && (self.dirty() || self.saving() || self.uploading(cx))
    }
}

/// Where the drafts of one course are: names are unique within a courses folder only, as folders can be copied.
pub fn key(name: &str, cx: &App) -> String {
    format!("{}|{name}", session(cx).read(cx).folder_id())
}

/// Every draft of a page whose name starts with `prefix`: the rest of the name.
pub fn names_under(prefix: &str, cx: &App) -> Vec<(String, Option<String>)> {
    let folder = session(cx).read(cx).paths.drafts();
    // From before drafts knew their folder.
    drafts::rename(&folder, prefix, &key(prefix, cx));
    let prefix = key(prefix, cx);
    let drafts = drafts::under(&folder, &prefix);
    drafts.into_iter().map(|draft| (draft.key[prefix.len()..].to_owned(), draft.version)).collect()
}

fn text_of<M>(saved: &SavedText<M>) -> Text {
    Text { markdown: saved.markdown.clone(), version: saved.version.clone() }
}

/// Opens the editor on `place`. `text`: what a new one starts with. Text still open is given up; ask before.
pub fn start<P: Page>(
    page: &mut P,
    place: P::Place,
    saved: &Text,
    text: Option<String>,
    window: &mut Window,
    cx: &mut Context<P>,
) {
    let key = key(&page.draft_name(&place), cx);
    let restored = page.editing_mut().drafts.start(key, saved, text);
    open(page, place, window, cx);
    tell::<P>(restored, window, cx);
}

/// Reopens text of `place` that was never saved. `false`: there is none, or something else is being edited.
pub fn restore<P: Page>(
    page: &mut P,
    place: P::Place,
    saved: &Text,
    window: &mut Window,
    cx: &mut Context<P>,
) -> bool {
    let name = page.draft_name(&place);
    let folder = session(cx).read(cx).paths.drafts();
    let key = key(&name, cx);
    // From before drafts knew their folder.
    if drafts::read(&folder, &name).is_some() {
        drafts::rename(&folder, &name, &key);
    }
    let restored = page.editing_mut().drafts.restore(key, saved);
    if restored.is_some() {
        open(page, place, window, cx);
        tell::<P>(restored, window, cx);
    }
    restored.is_some()
}

fn tell<P: Page>(restored: Option<Restored>, window: &mut Window, cx: &mut Context<P>) {
    let s = P::strings(cx);
    match restored {
        Some(Restored::Same) => ui::notify_done(s.draft_restored, window, cx),
        Some(Restored::Changed) => ui::notify_done(s.draft_changed, window, cx),
        None => {}
    }
}

fn open<P: Page>(page: &mut P, place: P::Place, window: &mut Window, cx: &mut Context<P>) {
    let text = page.editing().drafts.markdown().unwrap_or_default().to_owned();
    let editor = page.make_editor(&text, window, cx);
    let _subscription = cx.subscribe_in(&editor, window, |page, editor, event, window, cx| match event {
        editor::Event::Changed => changed(page, editor, window, cx),
        editor::Event::Save => save(page, window, cx).detach(),
    });
    let editing = page.editing_mut();
    editing.theirs = None;
    editing.open = Some(Open { editor, place, saved_at: None, told: false, _subscription });
    page.switched(window, cx);
    cx.notify();
}

fn changed<P: Page>(page: &mut P, editor: &Entity<NoteEditor>, window: &mut Window, cx: &mut Context<P>) {
    cx.notify();
    if page.editing().editor() != Some(editor) {
        return;
    }
    let text = editor.read(cx).text(cx);
    let editing = page.editing_mut();
    if !editing.drafts.change(text) {
        return;
    }
    if let Some(offer) = editing.offer.take() {
        window.remove_notification1::<Offer>(offer, cx);
    }
    let unkept = editing.drafts.unkept();
    if let Some(open) = &mut editing.open {
        let told = std::mem::replace(&mut open.told, unkept);
        if unkept && !told {
            ui::notify_error(P::strings(cx).draft_unkept, "", window, cx);
        }
    }
}

/// The open text goes on at `place`, because its own no longer exists. See [`Drafts::move_to`].
pub fn move_to<P: Page>(page: &mut P, place: P::Place, cx: &mut Context<P>) -> bool {
    let key = key(&page.draft_name(&place), cx);
    let editing = page.editing_mut();
    let moved = editing.drafts.move_to(key);
    if moved && let Some(open) = &mut editing.open {
        open.place = place;
    }
    moved
}

/// Stops editing and forgets the text: everything is saved, or the user gave the rest up. A save still waiting for an
/// image finds the edit gone.
pub fn discard<P: Page>(page: &mut P, window: &mut Window, cx: &mut Context<P>) {
    let editing = page.editing_mut();
    editing.drafts.discard();
    editing.theirs = None;
    if editing.open.take().is_some() {
        page.switched(window, cx);
        cx.notify();
    }
}

/// Resolves to whether everything typed by then is saved; what is typed while the request is on its way is not, and
/// neither is an image that never arrived. Then the editor stays as it is.
pub fn save<P: Page>(page: &mut P, window: &mut Window, cx: &mut Context<P>) -> Task<bool> {
    let failed = P::strings(cx).save_failed;
    let editing = page.editing_mut();
    let (Some(id), Some(open)) = (editing.drafts.id(), &editing.open) else {
        return Task::ready(true);
    };
    let (editor, place) = (open.editor.clone(), open.place.clone());
    let Some(client) = client(cx) else {
        ui::notify_error(failed, "本機後端沒有在執行", window, cx);
        return Task::ready(false);
    };
    // Now rather than in the task: the page shows it, and no second one begins.
    let mut claim = editing.drafts.claim(id);
    let failures = editor.read(cx).failed_uploads();
    cx.notify();
    let page = cx.entity();
    // Holds the page, so that a save goes through even while the user leaves it.
    cx.spawn_in(window, async move |_, cx| {
        // Behind the one under way, for what was typed since.
        while claim == Claim::Busy {
            cx.background_executor().timer(Duration::from_millis(50)).await;
            claim = page.update(cx, |page, _| page.editing_mut().drafts.claim(id));
        }
        // An image is in the text only when its upload has finished.
        while claim == Claim::Yes && editor.read_with(cx, |editor, _| editor.uploading()) {
            cx.background_executor().timer(Duration::from_millis(50)).await;
        }
        let request = page.update_in(cx, |page, window, cx| {
            let editing = page.editing_mut();
            // Given up while an image was uploading.
            if editing.drafts.id() != Some(id) {
                return Err(false);
            }
            if editor.read(cx).failed_uploads() != failures {
                editing.drafts.release(id);
                let s = P::strings(cx);
                ui::notify_error(s.image_missing, s.image_missing_hint, window, cx);
                cx.notify();
                return Err(false);
            }
            changed(page, &editor, window, cx);
            let editing = page.editing_mut();
            // Saving marks the note as edited, and generation never overwrites it again: only save real changes.
            let Some(save) = editing.drafts.begin(id) else {
                editing.drafts.release(id);
                return Err(finished(page, window, cx));
            };
            let request = page.write(client, &place, save.markdown.clone(), save.version.clone());
            Ok((save, net::send(request)))
        });
        let (save, request) = match request {
            Ok(Ok(sending)) => sending,
            Ok(Err(done)) => return done,
            Err(_) => return false,
        };
        let (result, news) = request.await;
        page.update_in(cx, |page, window, cx| {
            cx.notify();
            match result {
                Ok(Outcome::Saved { meta, version }) => {
                    let editing = page.editing_mut();
                    editing.drafts.saved(&save, version.clone());
                    if editing.drafts.id() == Some(id)
                        && let Some(open) = &mut editing.open
                    {
                        open.saved_at = Some(clock::time_now());
                    }
                    page.show_saved(&place, Some(SavedText { markdown: save.markdown, meta, version }), window, cx);
                    finished(page, window, cx)
                }
                Ok(Outcome::Conflict(theirs)) => {
                    if page.editing_mut().drafts.refused(&save, theirs.as_ref().map(text_of))
                        && !page.place_gone(news, window, cx)
                    {
                        ask_which(page, theirs, window, cx);
                    }
                    false
                }
                Err(error) => {
                    let editing = page.editing_mut();
                    editing.drafts.release(id);
                    if editing.drafts.id() != Some(id) || !page.place_gone(news, window, cx) {
                        ui::notify_error(failed, error, window, cx);
                    }
                    false
                }
            }
        })
        .unwrap_or(false)
    })
}

fn finished<P: Page>(page: &mut P, window: &mut Window, cx: &mut Context<P>) -> bool {
    let saved = !page.editing().unsaved(cx);
    if saved {
        page.all_saved(window, cx);
    }
    saved
}

/// Someone else saved another text since this edit began.
fn ask_which<P: Page>(
    page: &mut P,
    theirs: Option<SavedText<P::Meta>>,
    window: &mut Window,
    cx: &mut Context<P>,
) {
    let editing = page.editing_mut();
    let (id, mine) = (editing.drafts.id(), editing.drafts.markdown().unwrap_or_default().to_owned());
    let shown = theirs.as_ref().map(|theirs| theirs.markdown.clone());
    editing.theirs = Some(theirs);
    let page = cx.entity();
    conflict::ask(P::strings(cx), mine, shown, window, cx, move |choice, window, cx| {
        page.update(cx, |page, cx| {
            if page.editing().drafts.id() == id {
                settle(page, choice, window, cx);
            }
        });
    });
}

fn settle<P: Page>(page: &mut P, choice: Choice, window: &mut Window, cx: &mut Context<P>) {
    let editing = page.editing_mut();
    let (Some(theirs), Some(open)) = (editing.theirs.take(), &editing.open) else {
        return;
    };
    let (editor, place) = (open.editor.clone(), open.place.clone());
    // The question showed the text as it was; the answer is about the text as it is.
    changed(page, &editor, window, cx);
    page.show_saved(&place, theirs, window, cx);
    let s = P::strings(cx);
    match choice {
        Choice::Mine => {
            page.editing_mut().drafts.keep_mine(None);
            save(page, window, cx).detach();
        }
        Choice::Both => {
            if let Some(text) = page.editing_mut().drafts.keep_mine(Some(s.other_version)) {
                editor.update(cx, |editor, cx| editor.set_text(&text, window, cx));
            }
        }
        Choice::Theirs => {
            let Some(given) = page.editing_mut().drafts.take_theirs() else { return };
            discard(page, window, cx);
            offer_back(page, place, given, window, cx);
        }
    }
    cx.notify();
}

fn offer_back<P: Page>(page: &mut P, place: P::Place, given: GivenUp, window: &mut Window, cx: &mut Context<P>) {
    let s = P::strings(cx);
    let editing = page.editing_mut();
    editing.offers += 1;
    let offer = editing.offers;
    editing.offer = Some(offer);
    let page = cx.entity();
    let note = conflict::undo_note(SharedString::from(s.replaced), s.take_back, move |window, cx| {
        let route = page.update(cx, |page, cx| {
            page.editing_mut().offer = None;
            match page.editing_mut().drafts.bring_back(&given) {
                Back::Open(text) => {
                    if let Some(editor) = page.editing().editor().cloned() {
                        editor.update(cx, |editor, cx| editor.set_text(&text, window, cx));
                    }
                }
                Back::Kept => return Some(page.route(&place)),
                Back::Newer => ui::notify_error(P::strings(cx).newer_draft, "", window, cx),
            }
            None
        });
        // To the page this text is from, wherever the user is by then.
        if let Some(route) = route {
            shell::go_to_draft(route, window, cx);
        }
    });
    // Until it is closed, as nothing else brings the text back.
    window.push_notification(note.id1::<Offer>(offer).autohide(false), cx);
}
