//! Uses the app as a person would, in a window that is not shown, over this checkout's real backend
//! (`cd server && uv sync`) and a made-up course.

use std::{
    fs,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use gpui_kit::{
    App, AppContext as _, ElementInputHandler, Entity, TestAppContext, Window, WindowHandle,
    component::Root,
    px, size,
    test::{TestInput, TestWindowExt as _},
};

use crate::{
    paths::Paths,
    settings::Settings,
    shell::{Route, Shell, go},
};

const NOTE: &str = "---\nstatus: generated\nupdatedAt: 2026-11-04T00:00:00Z\n---\n先到先做。\n";

fn make_course(courses: &Path) {
    let make = |path: &str, text: &str| {
        let path = courses.join("demo").join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    };
    make("course.json", r#"{"title": "合成課程"}"#);
    make(
        "generated/manifest.json",
        r#"{"decks": [{"id": "ch1", "title": "排程", "source": "materials/ch1.pdf", "slideCount": 2}], "videos": [{"id": "v1", "title": "第一週", "duration": 20, "source": "materials/v1.mp4"}]}"#,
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
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

/// The app over the made-up course in `dir`, connected to its backend.
fn open<'a>(dir: &Path, cx: &'a mut TestAppContext) -> (Driver<'a>, Entity<Shell>) {
    let courses = dir.join("courses");
    make_course(&courses);
    cx.executor().allow_parking();
    let settings = Settings { welcomed: true, check_updates: false, courses: Some(courses), ..Settings::default() };
    let paths = Paths { data: dir.join("data"), install: None };
    let log = paths.log("backend.log");
    cx.update(|cx| crate::start(paths, settings, cx));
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
    driver.act(|window, cx| {
        window.press("secondary-a", cx);
        window.input("2", cx);
        window.press("enter", cx);
    });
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
