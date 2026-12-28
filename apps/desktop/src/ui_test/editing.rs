//! Unsaved text through everything that can happen to it. The rules by themselves are tested in `drafts.rs`.

use super::*;
use crate::{drafts::Draft, editor::NoteEditor, pages::exam::Tab};

/// Types at the cursor, whatever has the focus.
fn type_more(driver: &mut Driver, editor: &Entity<NoteEditor>, text: &str) {
    driver.act(|window, cx| {
        let state = editor.read(cx).state();
        TestInput::new(ElementInputHandler::new(window.bounds(), state), window).commit_text(text, cx);
    });
}

fn upload(driver: &mut Driver, editor: &Entity<NoteEditor>, name: &str) -> tokio::sync::oneshot::Sender<String> {
    let (done, request) = tokio::sync::oneshot::channel();
    driver.act(|window, cx| {
        editor.update(cx, |editor, cx| editor.start_upload(name.to_owned(), request, window, cx));
    });
    done
}

fn text(driver: &mut Driver, editor: &Entity<NoteEditor>) -> String {
    driver.act(|_, cx| editor.read(cx).text(cx))
}

/// Lets everything that is going to happen happen.
fn settle(driver: &mut Driver) {
    for _ in 0..30 {
        driver.cx.run_until_parked();
        driver.cx.executor().advance_clock(Duration::from_millis(50));
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// The unsaved text on disk.
fn kept(dir: &Path) -> Vec<String> {
    let files = fs::read_dir(dir.join("data/drafts")).into_iter().flatten();
    files
        .map(|file| serde_json::from_slice::<Draft>(&fs::read(file.unwrap().path()).unwrap()).unwrap().markdown)
        .collect()
}

fn page(shell: &Entity<Shell>, cx: &App) -> Option<Route> {
    Some(shell.read(cx).reader()?.read(cx).route())
}

fn note(dir: &Path) -> String {
    fs::read_to_string(dir.join("courses/demo/notes/ch1/001.md")).unwrap()
}

/// The backend waits for this before it writes a note, and so does the answer.
#[cfg(unix)]
fn hold(folder: &Path) -> fs::File {
    let folder = fs::File::open(folder).unwrap();
    folder.lock().unwrap();
    folder
}

#[cfg(unix)]
#[gpui_kit::test]
fn what_is_typed_while_saving_and_leaving_stays(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (mut driver, shell) = open(dir.path(), cx);
    let editor = type_into_note(&mut driver, &shell, "one ");
    let held = hold(&dir.path().join("courses/demo/notes/ch1"));
    driver.act(|window, cx| go(reader_page(2), window, cx));
    driver.click("save-and-go");
    settle(&mut driver);
    type_more(&mut driver, &editor, "two ");
    assert_eq!(note(dir.path()), NOTE, "still being saved");
    drop(held);
    driver.until("the first part", |_, _| note(dir.path()).contains("one ").then_some(()));
    settle(&mut driver);
    assert_eq!(driver.act(|_, cx| page(&shell, cx)), Some(reader_page(1)));
    assert!(driver.act(|_, cx| shell.read(cx).reader().unwrap().read(cx).editor()) == Some(editor.clone()));
    assert!(text(&mut driver, &editor).contains("one two "));
    assert!(kept(dir.path())[0].contains("one two "));

    // Everything is saved the second time, and then it does leave.
    driver.act(|window, cx| go(reader_page(2), window, cx));
    driver.click("save-and-go");
    driver.until("the next page", |_, cx| (page(&shell, cx) == Some(reader_page(2))).then_some(()));
    assert!(note(dir.path()).contains("one two "));
    assert_eq!(kept(dir.path()), [""; 0]);
    driver.close();
}

#[gpui_kit::test]
fn leaving_waits_for_an_image_on_its_way(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (mut driver, shell) = open(dir.path(), cx);
    let editor = type_into_note(&mut driver, &shell, "one ");
    driver.act(|window, cx| window.press("secondary-s", cx));
    driver.until("the text to be saved", |_, _| note(dir.path()).contains("one ").then_some(()));
    settle(&mut driver);

    // Nothing is typed, but an image is still to come.
    let done = upload(&mut driver, &editor, "a.png");
    driver.act(|window, cx| go(reader_page(2), window, cx));
    driver.click("save-and-go");
    settle(&mut driver);
    assert_eq!(driver.act(|_, cx| page(&shell, cx)), Some(reader_page(1)));
    assert!(!text(&mut driver, &editor).contains("a.png"), "a placeholder is not text");
    done.send("assets/a.png".into()).unwrap();
    driver.until("the next page", |_, cx| (page(&shell, cx) == Some(reader_page(2))).then_some(()));
    assert!(note(dir.path()).contains("one ![a](assets/a.png)"));
    driver.close();
}

#[gpui_kit::test]
fn an_image_that_never_arrives_keeps_the_page(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (mut driver, shell) = open(dir.path(), cx);
    let editor = type_into_note(&mut driver, &shell, "one ");
    let done = upload(&mut driver, &editor, "a.png");
    type_more(&mut driver, &editor, "two ");
    assert!(kept(dir.path())[0].contains("one two "), "kept while the image is on its way");
    driver.act(|window, cx| go(reader_page(2), window, cx));
    driver.click("save-and-go");
    drop(done);
    driver.until("the reason", |window, cx| (!window.notifications(cx).is_empty()).then_some(()));
    settle(&mut driver);
    assert_eq!(driver.act(|_, cx| page(&shell, cx)), Some(reader_page(1)));
    assert_eq!(note(dir.path()), NOTE);
    // Without it, once the user knows.
    driver.act(|window, cx| go(reader_page(2), window, cx));
    driver.click("save-and-go");
    driver.until("the next page", |_, cx| (page(&shell, cx) == Some(reader_page(2))).then_some(()));
    assert!(note(dir.path()).contains("one two "));
    driver.close();
}

/// Saves on top of a note that somebody else changed.
fn conflict(driver: &mut Driver, dir: &Path) {
    fs::write(dir.join("courses/demo/notes/ch1/001.md"), NOTE.replace("先到先做", "theirs")).unwrap();
    driver.act(|window, cx| window.press("secondary-s", cx));
    driver.until("the question", |window, _| window.try_find("use-both"));
}

#[gpui_kit::test]
fn an_answer_to_a_conflict_is_about_the_newest_text(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (mut driver, shell) = open(dir.path(), cx);
    let editor = type_into_note(&mut driver, &shell, "one ");
    conflict(&mut driver, dir.path());
    // Both arrive while the question is open.
    type_more(&mut driver, &editor, "two ");
    let done = upload(&mut driver, &editor, "a.png");
    done.send("assets/a.png".into()).unwrap();
    driver.until("the image", |_, cx| editor.read(cx).text(cx).contains("a.png").then_some(()));
    let mine = text(&mut driver, &editor);
    driver.click("use-both");
    driver.until("both", |_, cx| editor.read(cx).text(cx).contains("theirs").then_some(()));
    let both = text(&mut driver, &editor);
    assert!(both.contains("one two ![a](assets/a.png)"), "{both}");
    assert!(kept(dir.path())[0].contains("theirs"));
    driver.act(|window, cx| {
        let state = editor.read(cx).state();
        gpui_kit::Focusable::focus_handle(state.read(cx), cx).focus(window, cx);
        window.press("secondary-z", cx);
    });
    driver.until("mine again", |_, cx| (editor.read(cx).text(cx) == mine).then_some(()));
    driver.close();
}

/// One save finds the conflict while another waits behind it.
#[cfg(unix)]
#[gpui_kit::test]
fn one_conflict_is_one_question(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (mut driver, shell) = open(dir.path(), cx);
    let editor = type_into_note(&mut driver, &shell, "one ");
    fs::write(dir.path().join("courses/demo/notes/ch1/001.md"), NOTE.replace("先到先做", "theirs")).unwrap();
    let held = hold(&dir.path().join("courses/demo/notes/ch1"));
    driver.act(|window, cx| window.press("secondary-s", cx));
    driver.act(|window, cx| go(reader_page(2), window, cx));
    driver.click("save-and-go");
    settle(&mut driver);
    drop(held);
    driver.until("the question", |window, _| window.try_find("use-both"));
    settle(&mut driver);
    driver.click("use-both");
    driver.until("both", |_, cx| editor.read(cx).text(cx).contains("theirs").then_some(()));
    settle(&mut driver);
    assert!(!driver.act(|window, cx| window.has_active_dialog(cx)), "it was answered");
    assert_eq!(driver.act(|_, cx| page(&shell, cx)), Some(reader_page(1)));
    assert!(!note(dir.path()).contains("one "), "nothing is saved until the user says so");
    driver.close();
}

#[gpui_kit::test]
fn text_given_up_comes_back_from_another_page(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (mut driver, shell) = open(dir.path(), cx);
    let editor = type_into_note(&mut driver, &shell, "one ");
    conflict(&mut driver, dir.path());
    type_more(&mut driver, &editor, "two ");
    driver.click("use-theirs");
    driver.until("the editor to close", |_, cx| shell.read(cx).reader()?.read(cx).editor().is_none().then_some(()));
    driver.act(|window, cx| go(reader_page(2), window, cx));
    driver.until("the next page", |_, cx| (page(&shell, cx) == Some(reader_page(2))).then_some(()));
    driver.click_news("undo");
    let editor = driver.until("the editor", |_, cx| {
        (page(&shell, cx) == Some(reader_page(1))).then(|| shell.read(cx).reader()?.read(cx).editor())?
    });
    assert!(text(&mut driver, &editor).contains("one two "));
    driver.act(|window, cx| {
        let page = shell.read(cx).reader().unwrap();
        page.update(cx, |page, cx| page.save(window, cx)).detach();
    });
    driver.until("mine to be saved", |_, _| note(dir.path()).contains("one two ").then_some(()));
    driver.close();
}

#[gpui_kit::test]
fn a_handout_section_follows_the_same_rules(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let file = make_handout(dir.path());
    let saved = || fs::read_to_string(file(2)).unwrap();
    let (mut driver, shell) = open(dir.path(), cx);
    driver.act(|window, cx| go(handout(), window, cx));
    driver.click(("edit", 2usize));
    let editor = driver.until("the editor", |_, cx| shell.read(cx).exam()?.read(cx).section_editor(cx));
    type_more(&mut driver, &editor, "one ");

    // 「完成」waits for the image.
    let done = upload(&mut driver, &editor, "a.png");
    driver.click("done-section");
    settle(&mut driver);
    assert!(!saved().contains("one "));
    done.send("assets/a.png".into()).unwrap();
    driver.until("the section", |window, _| window.try_find(("edit", 2usize)));
    assert!(saved().contains("one ![a](assets/a.png)"));

    // Somebody else's version, and more text while the question is open.
    driver.click(("edit", 2usize));
    let editor = driver.until("the editor", |_, cx| shell.read(cx).exam()?.read(cx).section_editor(cx));
    type_more(&mut driver, &editor, "three ");
    fs::write(file(2), "---\nsection: 2\ntitle: 第 2 節\nstatus: edited\n---\n\ntheirs\n").unwrap();
    driver.click("done-section");
    driver.until("the question", |window, _| window.try_find("use-both"));
    type_more(&mut driver, &editor, "four ");
    driver.click("use-both");
    driver.until("both", |_, cx| editor.read(cx).text(cx).contains("theirs").then_some(()));
    assert!(text(&mut driver, &editor).contains("three four "));
    settle(&mut driver);

    // Another tab is another page.
    let quiz = Route::Exam { course: "demo".into(), exam: "midterm".into(), tab: Some(Tab::Quiz) };
    driver.act(|window, cx| go(quiz, window, cx));
    driver.click("save-and-go");
    driver.until("the other tab", |_, cx| shell.read(cx).exam()?.read(cx).quiz.clone());
    assert!(saved().contains("three four ") && saved().contains("theirs"));
    assert_eq!(kept(dir.path()), [""; 0]);
    driver.close();
}
