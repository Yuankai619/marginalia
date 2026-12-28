//! Uses the app as a person would, in a window that is not shown, over this checkout's real backend
//! (`cd server && uv sync`) and a made-up course.

use std::{
    fs,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use gpui_kit::{
    App, AppContext as _, ElementId, ElementInputHandler, Entity, TestAppContext, Window, WindowHandle,
    component::{Root, WindowExt as _},
    px, size,
    test::{TestInput, TestQueryExt as _, TestWindowExt as _},
};

use crate::{
    paths::Paths,
    settings::Settings,
    shell::{Route, Shell, go},
};

mod data;
mod editing;
mod keys;
mod reader;
mod recording;

const NOTE: &str = "---\nstatus: generated\nupdatedAt: 2026-11-04T00:00:00Z\n---\n先到先做。\n";

fn make_course(courses: &Path) {
    let make = |path: &str, text: &str| {
        let path = courses.join("demo").join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    };
    make("materials/ch1.pdf", "%PDF");
    make("course.json", r#"{"title": "合成課程"}"#);
    make(
        "generated/manifest.json",
        r#"{"decks": [{"id": "ch1", "title": "排程", "source": "materials/ch1.pdf", "slideCount": 2}], "videos": [{"id": "v1", "title": "第一週", "date": "2026-11-04", "duration": 20, "source": "materials/v1.mp4"}]}"#,
    );
    make("generated/decks/ch1/slides.json", r#"[{"index": 1, "title": "先到先服務"}, {"index": 2, "title": "輪轉"}]"#);
    make("notes/ch1/001.md", NOTE);
    make(
        "generated/alignment.json",
        r#"{"segments": [{"video": "v1", "deck": "ch1", "slide": 1, "start": 0, "end": 10}]}"#,
    );
}

struct Driver<'a> {
    cx: &'a mut TestAppContext,
    window: WindowHandle<Root>,
    /// The backend's log, shown when a wait fails.
    log: PathBuf,
}

impl Driver<'_> {
    fn act<R>(&mut self, act: impl FnOnce(&mut Window, &mut App) -> R) -> R {
        self.cx.update_window(self.window.into(), |_, window, cx| act(window, cx)).unwrap()
    }

    fn close(&mut self) {
        self.act(|_, cx| crate::session::session(cx).update(cx, |session, _| session.shut_down()));
    }

    /// Clicks `id` once it is there.
    fn click(&mut self, id: impl Into<ElementId>) {
        let id = id.into();
        self.until(&format!("{id:?}"), |window, _| window.try_find(id.clone()));
        self.act(|window, cx| window.click(id, cx));
    }

    /// The same in a notification, which slides in from above.
    fn click_news(&mut self, id: &'static str) {
        self.until(id, |window, _| window.try_find(id).filter(|button| button.bounds().top() > px(16.)));
        self.act(|window, cx| window.click(id, cx));
    }

    /// Says yes to the question that is about to be asked.
    fn confirm(&mut self) {
        self.until("the question", |window, _| window.try_find_by_label("取消"));
        // 「取消」has the focus first.
        self.act(|window, cx| {
            window.press("tab", cx);
            window.press("enter", cx);
        });
    }

    /// The backend is another process, so this waits in real time.
    fn until<R>(&mut self, what: &str, mut found: impl FnMut(&mut Window, &mut App) -> Option<R>) -> R {
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            self.cx.run_until_parked();
            let result = self.act(|window, cx| {
                window.render_frame(cx);
                found(window, cx)
            });
            if let Some(result) = result {
                return result;
            }
            if Instant::now() >= deadline {
                panic!("waited too long for {what}\n{}", fs::read_to_string(&self.log).unwrap_or_default());
            }
            // Animations and timers go by the test's own clock.
            let step = Duration::from_millis(20);
            std::thread::sleep(step);
            self.cx.executor().advance_clock(step);
        }
    }
}

/// The app over the made-up course in `dir`, connected to its backend.
fn open<'a>(dir: &Path, cx: &'a mut TestAppContext) -> (Driver<'a>, Entity<Shell>) {
    let courses = dir.join("courses");
    if !courses.exists() {
        make_course(&courses);
    }
    open_with(dir, None, cx)
}

/// The same over other `courses`.
fn open_with<'a>(dir: &Path, courses: Option<PathBuf>, cx: &'a mut TestAppContext) -> (Driver<'a>, Entity<Shell>) {
    cx.executor().allow_parking();
    let paths = Paths { data: dir.join("data"), install: None, versions: Some(dir.join("versions")) };
    let courses = courses.or_else(|| Some(dir.join("courses")));
    let settings = Settings { welcomed: true, check_updates: false, courses, ..Settings::load(&paths.settings()) };
    let log = paths.log("backend.log");
    cx.update(|cx| crate::start(paths, settings, None, cx));
    let mut made = None;
    let window = cx.add_window(|window, cx| {
        let shell = cx.new(|cx| Shell::new(window, cx));
        made = Some(shell.clone());
        Root::new(shell, window, cx)
    });
    // Tall enough to need no scrolling.
    cx.simulate_window_resize(window.into(), size(px(1280.), px(2000.)));
    let mut driver = Driver { cx, window, log };
    driver.until("the backend", |_, cx| crate::session::client(cx));
    (driver, made.unwrap())
}

#[gpui_kit::test]
fn a_note_is_edited_with_an_input_method_and_saved(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (mut driver, shell) = open(dir.path(), cx);
    let courses = dir.path().join("courses");
    driver.act(|window, cx| go(Route::Reader { course: "demo".into(), deck: "ch1".into(), slide: 1 }, window, cx));
    driver.until("the note", |window, _| window.try_find("edit"));
    driver.act(|window, cx| window.click("edit", cx));
    let editor = driver.until("the editor", |_, cx| shell.read(cx).reader()?.read(cx).editor());

    driver.act(|window, cx| {
        let state = editor.read(cx).state();
        let bounds = window.bounds();
        let mut input = TestInput::new(ElementInputHandler::new(bounds, state), window);
        input.compose_text(None, "ㄋㄧ", Some(2..2), cx);
        assert!(input.marked_text_range(cx).is_some(), "still composing");
        input.compose_text(None, "你好", Some(2..2), cx);
        input.commit_text("你好", cx);
        assert_eq!(input.marked_text_range(cx), None);
    });
    assert!(driver.act(|_, cx| editor.read(cx).text(cx)).contains("你好"));
    assert!(driver.act(|_, cx| shell.read(cx).reader().unwrap().read(cx).unsaved(cx)));

    let file = courses.join("demo/notes/ch1/001.md");
    assert_eq!(fs::read_to_string(&file).unwrap(), NOTE, "nothing is written before saving");
    driver.act(|window, cx| window.press("secondary-s", cx));
    driver.until("the note to be saved", |_, _| fs::read_to_string(&file).unwrap().contains("你好").then_some(()));
    assert!(fs::read_to_string(&file).unwrap().contains("status: edited"));
    driver.until("the page to know", |_, cx| (!shell.read(cx).reader()?.read(cx).unsaved(cx)).then_some(()));

    driver.close();
}

#[gpui_kit::test]
fn a_wrong_slide_of_a_recording_is_corrected(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (mut driver, _) = open(dir.path(), cx);
    driver.act(|window, cx| go(Route::Course("demo".into()), window, cx));
    driver.until("the course", |window, _| window.try_find("alignment"));
    driver.act(|window, cx| window.click("alignment", cx));
    driver.until("the segment", |window, _| window.try_find("segment-v1-0"));
    driver.act(|window, cx| window.click("segment-v1-0", cx));
    driver.until("the dialog", |window, _| window.try_find("submit"));
    let mut enter = |page: &str| {
        driver.act(|window, cx| {
            window.press("secondary-a", cx);
            window.input(page, cx);
            window.press("enter", cx);
        });
        driver.cx.run_until_parked();
        driver.act(|window, cx| {
            window.render_frame(cx);
            window.has_active_dialog(cx)
        })
    };
    assert!(enter("9"), "a page that does not exist is said in the dialog");
    enter("2");
    let file = dir.path().join("courses/demo/generated/alignment.json");
    driver.until("the correction", |_, _| {
        let saved: serde_json::Value = serde_json::from_slice(&fs::read(&file).ok()?).ok()?;
        saved["segments"]
            .as_array()?
            .iter()
            .find(|segment| segment["manual"] == true && segment["slide"] == 2)
            .map(drop)
    });
    driver.close();
}

fn reader_page(slide: u32) -> Route {
    Route::Reader { course: "demo".into(), deck: "ch1".into(), slide }
}

/// Opens the first page's note and puts `text` in the editor, without saving.
fn type_into_note(driver: &mut Driver, shell: &Entity<Shell>, text: &str) -> Entity<crate::editor::NoteEditor> {
    driver.act(|window, cx| go(reader_page(1), window, cx));
    driver.until("the note", |window, _| window.try_find("edit"));
    driver.act(|window, cx| window.click("edit", cx));
    let editor = driver.until("the editor", |_, cx| shell.read(cx).reader()?.read(cx).editor());
    driver.act(|window, cx| window.input(text, cx));
    driver.until("the text", |_, cx| editor.read(cx).text(cx).contains(text).then_some(()));
    editor
}

#[gpui_kit::test]
fn a_note_saved_elsewhere_is_not_overwritten(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (mut driver, shell) = open(dir.path(), cx);
    let editor = type_into_note(&mut driver, &shell, "mine ");
    let file = dir.path().join("courses/demo/notes/ch1/001.md");
    fs::write(&file, NOTE.replace("先到先做", "theirs")).unwrap();

    driver.act(|window, cx| window.press("secondary-s", cx));
    driver.until("the question", |window, _| window.try_find("use-both"));
    assert!(!fs::read_to_string(&file).unwrap().contains("mine"), "nothing is written before an answer");
    driver.act(|window, cx| window.click("use-both", cx));
    driver.until("both texts", |_, cx| {
        let text = editor.read(cx).text(cx);
        (text.contains("mine") && text.contains("theirs")).then_some(())
    });
    driver.act(|window, cx| {
        let page = shell.read(cx).reader().unwrap();
        page.update(cx, |page, cx| page.save(window, cx)).detach();
    });
    driver.until("both to be saved", |_, _| {
        let text = fs::read_to_string(&file).unwrap();
        (text.contains("mine") && text.contains("theirs")).then_some(())
    });
    driver.close();
}

#[gpui_kit::test]
fn text_not_saved_is_there_after_a_crash(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let drafts = || fs::read_dir(dir.path().join("data/drafts")).map_or(0, |files| files.count());
    let (mut driver, shell) = open(dir.path(), cx);
    type_into_note(&mut driver, &shell, "not saved ");
    assert_eq!(drafts(), 1);
    // Gone without a question, as when the power fails.
    driver.close();

    let (mut driver, shell) = open(dir.path(), cx);
    driver.act(|window, cx| go(reader_page(1), window, cx));
    let editor = driver.until("the editor", |_, cx| shell.read(cx).reader()?.read(cx).editor());
    assert!(driver.act(|_, cx| editor.read(cx).text(cx)).contains("not saved"));
    assert!(driver.act(|_, cx| shell.read(cx).reader().unwrap().read(cx).unsaved(cx)));
    driver.act(|window, cx| {
        let page = shell.read(cx).reader().unwrap();
        page.update(cx, |page, cx| page.save(window, cx)).detach();
    });
    driver.until("the draft to go", |_, _| (drafts() == 0).then_some(()));
    let file = dir.path().join("courses/demo/notes/ch1/001.md");
    assert!(fs::read_to_string(file).unwrap().contains("not saved"));
    driver.close();
}

#[gpui_kit::test]
fn an_image_is_one_step_whatever_is_typed_while_it_uploads(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (mut driver, shell) = open(dir.path(), cx);
    let editor = type_into_note(&mut driver, &shell, "one ");
    let mut upload = |name: &str| {
        let (done, request) = tokio::sync::oneshot::channel::<String>();
        driver.act(|window, cx| {
            editor.update(cx, |editor, cx| editor.start_upload(name.to_owned(), request, window, cx));
        });
        done
    };
    let (first, second) = (upload("a.png"), upload("b.png"));
    let failing = upload("c.png");
    driver.act(|window, cx| window.input("two ", cx));
    driver.until("the text", |_, cx| editor.read(cx).text(cx).contains("one two ").then_some(()));

    second.send("assets/b.png".into()).unwrap();
    driver.until("an image", |_, cx| editor.read(cx).text(cx).contains("one ![b](assets/b.png)two ").then_some(()));
    first.send("assets/a.png".into()).unwrap();
    let both = "one ![a](assets/a.png)![b](assets/b.png)two ";
    driver.until("both in order", |_, cx| editor.read(cx).text(cx).contains(both).then_some(()));
    drop(failing);
    driver.until("the end of the uploads", |_, cx| (!editor.read(cx).uploading()).then_some(()));
    assert!(driver.act(|_, cx| editor.read(cx).text(cx)).contains(both), "a failed upload leaves the text alone");

    for expected in ["one ![b](assets/b.png)two ", "one two "] {
        driver.act(|window, cx| window.press("secondary-z", cx));
        driver.until("one image less", |_, cx| editor.read(cx).text(cx).contains(expected).then_some(()));
    }
    driver.act(|window, cx| window.press("secondary-shift-z", cx));
    driver.until("it again", |_, cx| editor.read(cx).text(cx).contains("one ![b](assets/b.png)two ").then_some(()));
    driver.close();
}

/// Three sections in the handout of an exam of the made-up course.
fn make_handout(dir: &Path) -> impl Fn(u32) -> PathBuf {
    let exam = dir.join("courses/demo/exams/midterm");
    make_course(&dir.join("courses"));
    fs::create_dir_all(exam.join("handout")).unwrap();
    fs::write(exam.join("exam.json"), r#"{"title": "期中考", "scope": {"decks": ["ch1"]}}"#).unwrap();
    let file = move |section: u32| exam.join(format!("handout/{section:03}.md"));
    for section in 1..=3 {
        let text =
            format!("---\nsection: {section}\ntitle: 第 {section} 節\nstatus: generated\n---\n\n內容 {section}\n");
        fs::write(file(section), text).unwrap();
    }
    file
}

fn handout() -> Route {
    Route::Exam { course: "demo".into(), exam: "midterm".into(), tab: Some(crate::pages::exam::Tab::Handout) }
}

#[gpui_kit::test]
fn a_save_that_was_given_up_leaves_the_next_page_alone(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (mut driver, shell) = open(dir.path(), cx);
    fs::write(dir.path().join("courses/demo/notes/ch1/002.md"), NOTE).unwrap();
    let editor = type_into_note(&mut driver, &shell, "first ");
    let (done, request) = tokio::sync::oneshot::channel::<String>();
    driver.act(|window, cx| {
        editor.update(cx, |editor, cx| editor.start_upload("a.png".into(), request, window, cx));
        window.press("secondary-s", cx);
    });
    // The save waits for the image; the user does not.
    driver.act(|window, cx| go(reader_page(2), window, cx));
    driver.until("the question", |window, cx| {
        if window.try_find("drop").is_some() {
            window.click("drop", cx);
        }
        (!window.has_active_dialog(cx)).then_some(())
    });
    driver.until("the second page", |window, cx| {
        (shell.read(cx).reader()?.read(cx).route() == reader_page(2)).then_some(())?;
        window.try_find("edit")
    });
    driver.act(|window, cx| window.click("edit", cx));
    driver.until("its editor", |_, cx| shell.read(cx).reader()?.read(cx).editor().filter(|now| *now != editor));
    driver.act(|window, cx| window.input("second ", cx));
    done.send("assets/a.png".into()).unwrap();
    driver.until("the end of the upload", |_, cx| (!editor.read(cx).uploading()).then_some(()));
    for _ in 0..20 {
        driver.cx.executor().advance_clock(Duration::from_millis(50));
        driver.cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(10));
    }

    driver.act(|window, cx| window.press("secondary-s", cx));
    let note = |page: u32| fs::read_to_string(dir.path().join(format!("courses/demo/notes/ch1/{page:03}.md")));
    driver.until("the second note", |_, _| note(2).ok()?.contains("second").then_some(()));
    assert_eq!(note(1).unwrap(), NOTE);
    assert!(!note(2).unwrap().contains("first"));
    driver.close();
}

#[gpui_kit::test]
fn text_of_a_section_that_is_gone_becomes_the_last_one(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let file = make_handout(dir.path());
    let saved = |section: u32, text: &str| fs::read_to_string(file(section)).is_ok_and(|saved| saved.contains(text));

    let (mut driver, _) = open(dir.path(), cx);
    driver.act(|window, cx| go(handout(), window, cx));
    driver.until("the handout", |window, _| window.try_find(("edit", 3usize)));
    driver.act(|window, cx| window.click(("edit", 3usize), cx));
    driver.until("the editor", |window, _| window.try_find("done-section"));
    driver.act(|window, cx| window.input("mine ", cx));

    // Written again meanwhile, and shorter.
    fs::remove_file(file(3)).unwrap();
    fs::remove_file(file(2)).unwrap();
    driver.act(|window, cx| window.press("secondary-s", cx));
    driver.until("the end of it", |window, _| window.try_find(("edit", 2usize)).is_none().then_some(()));
    assert!(!file(2).exists() && !file(3).exists(), "nothing is written before the user has seen it");
    driver.close();

    // Also after the app ended: the text is kept under its new number.
    let (mut driver, shell) = open(dir.path(), cx);
    driver.act(|window, cx| go(handout(), window, cx));
    driver.until("the editor", |window, _| window.try_find("done-section"));
    driver.act(|window, cx| window.press("secondary-s", cx));
    driver.until("the new last section", |_, _| saved(2, "mine").then_some(()));
    // 「完成」 can be pressed again once the page knows too.
    driver.until("the page to know", |_, cx| (!shell.read(cx).exam()?.read(cx).unsaved(cx)).then_some(()));
    driver.act(|window, cx| window.click("done-section", cx));

    // And when it got shorter while the app was closed.
    driver.until("the section", |window, _| window.try_find(("edit", 2usize)));
    driver.act(|window, cx| window.click(("edit", 2usize), cx));
    driver.until("the editor", |window, _| window.try_find("done-section"));
    driver.act(|window, cx| window.input("again ", cx));
    driver.close();
    fs::remove_file(file(2)).unwrap();
    fs::remove_file(file(1)).unwrap();
    let (mut driver, _) = open(dir.path(), cx);
    driver.act(|window, cx| go(handout(), window, cx));
    driver.until("the editor", |window, _| window.try_find("done-section"));
    driver.act(|window, cx| window.press("secondary-s", cx));
    driver.until("the only section", |_, _| (saved(1, "mine") && saved(1, "again")).then_some(()));
    let drafts = || fs::read_dir(dir.path().join("data/drafts")).unwrap().count();
    driver.until("the draft to go", |_, _| (drafts() == 0).then_some(()));
    driver.close();
}

#[gpui_kit::test]
fn deleted_slides_come_back(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (mut driver, _) = open(dir.path(), cx);
    driver.act(|window, cx| go(Route::Course("demo".into()), window, cx));
    driver.until("the course", |window, _| window.try_find("deck-ch1"));
    driver.act(|window, cx| window.click("deck-menu-ch1", cx));
    driver.act(|window, cx| {
        window.press("up", cx);
        window.press("enter", cx);
    });
    driver.confirm();
    driver.until("the slides to go", |window, _| window.try_find("deck-ch1").is_none().then_some(()));
    driver.click_news("undo");
    driver.until("the slides", |window, _| window.try_find("deck-ch1"));
    assert!(dir.path().join("courses/demo/notes/ch1/001.md").is_file());
    driver.close();
}

/// The backend may know of work the window does not show; its answer decides.
#[gpui_kit::test]
fn an_update_waits_for_what_the_backend_is_doing(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (mut driver, shell) = open(dir.path(), cx);
    let client = driver.act(|_, cx| crate::session::client(cx)).unwrap();
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let paused = |client: &marginalia_client::Client| {
        runtime.block_on(client.scan("demo")).is_err_and(|error| error.status() == Some(409))
    };

    // Nothing to hand over to: the backend is asked, and then left to go on.
    driver.act(|window, cx| shell.update(cx, |shell, cx| shell.restart_to_update(window, cx)));
    driver.until("the answer", |_, cx| (!shell.read(cx).updating()).then_some(()));
    assert!(driver.act(|window, cx| window.notifications(cx).is_empty()));
    assert!(!paused(&client));

    // Another device records.
    let recording = dir.path().join("courses/.recordings").join("a".repeat(32));
    fs::create_dir_all(&recording).unwrap();
    let session = serde_json::json!({
        "id": "a".repeat(32), "title": "錄製", "course": "demo", "kind": "audio", "format": "webm", "createdAt": "",
        "nextChunk": 1, "bytes": 1, "job": null, "video": null, "mediaUrl": null, "state": "recording",
    });
    fs::write(recording.join("session.json"), session.to_string()).unwrap();
    driver.act(|window, cx| shell.update(cx, |shell, cx| shell.restart_to_update(window, cx)));
    driver.until("the reason", |window, _| window.try_find("update-later"));
    assert!(driver.act(|window, _| window.try_find(("discard-recording", 0usize))).is_none(), "it still goes on");
    driver.click("update-later");
    // Nothing arrives any more, so the user may decide.
    let long_ago = std::time::SystemTime::now() - Duration::from_secs(24 * 60 * 60);
    fs::File::options().write(true).open(recording.join("session.json")).unwrap().set_modified(long_ago).unwrap();
    driver.act(|window, cx| shell.update(cx, |shell, cx| shell.restart_to_update(window, cx)));
    driver.until("the recording", |window, _| window.try_find(("discard-recording", 0usize)));
    assert!(!paused(&client));
    driver.act(|window, cx| window.click(("discard-recording", 0usize), cx));
    driver.confirm();
    driver.until("nothing to be left", |window, _| window.try_find("update-now"));
    assert!(!recording.exists());
    assert!(driver.act(|window, cx| window.notifications(cx).is_empty()));
    driver.close();
}
