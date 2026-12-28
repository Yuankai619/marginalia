//! Where things belong: two courses folders side by side, answers to mock exams, downloaded versions, and moving out of
//! the programs' folder.

use std::time::Duration;

use super::*;
use crate::{
    images,
    pages::{
        exam::{Tab, quiz::QuizView},
        settings::{move_courses, use_courses},
    },
    session::{self, configure, session, settings},
    settings::Draft,
    updates::updates,
};

const QUESTIONS: &str = r#"{"version": 1, "generatedAt": "2026-11-04T00:00:00Z", "hash": "HASH", "questions": [
    {"id": "q1", "type": "choice", "origin": "new", "prompt": "先到先服務可搶占嗎？", "points": 2, "answer": ["A"],
     "options": [{"id": "A", "text": "不可"}, {"id": "B", "text": "可"}], "multiple": false}]}"#;

/// A courses folder with one course, whose pictures are `width` wide.
fn make_folder(courses: &Path, note: &str, width: u32) {
    make_course(courses);
    let course = courses.join("demo");
    // The same course, as after copying the folder.
    fs::write(course.join("course.json"), r#"{"title": "合成課程", "uid": "aaaa"}"#).unwrap();
    fs::write(course.join("notes/ch1/001.md"), NOTE.replace("先到先做", note)).unwrap();
    for kind in ["slides", "thumbs"] {
        let folder = course.join("generated/decks/ch1").join(kind);
        fs::create_dir_all(&folder).unwrap();
        for page in ["001.webp", "002.webp"] {
            image::RgbaImage::new(width, 9).save(folder.join(page)).unwrap();
        }
    }
    let exam = course.join("exams/midterm");
    fs::create_dir_all(&exam).unwrap();
    let info = r#"{"title": "期中考", "uid": "bbbb", "scope": {"decks": ["ch1"]}, "options": {"minutes": 35}}"#;
    fs::write(exam.join("exam.json"), info).unwrap();
    fs::write(exam.join("quiz.json"), QUESTIONS.replace("HASH", "one")).unwrap();
}

fn exam(tab: Tab) -> Route {
    Route::Exam { course: "demo".into(), exam: "midterm".into(), tab: Some(tab) }
}

fn open_quiz(driver: &mut Driver, shell: &Entity<Shell>) -> Entity<QuizView> {
    driver.act(|window, cx| go(exam(Tab::Quiz), window, cx));
    driver.until("the questions", |window, _| window.try_find("option-q1-0"));
    driver.act(|_, cx| shell.read(cx).exam().unwrap().read(cx).quiz.clone()).unwrap()
}

fn answers(driver: &mut Driver, quiz: &Entity<QuizView>) -> Vec<String> {
    driver
        .act(|_, cx| quiz.read(cx).paper().0.answers.get("q1").map(|answer| answer.list().to_vec()))
        .unwrap_or_default()
}

/// Uses another courses folder, and waits for its backend.
fn switch(driver: &mut Driver, courses: &Path) {
    let name = session::name_of(courses);
    driver.act(|window, cx| use_courses(Some(courses.to_owned()), window, cx));
    driver.until("the other folder", |_, cx| {
        crate::session::client(cx)?;
        (session(cx).read(cx).folder() == name).then_some(())
    });
}

#[gpui_kit::test]
fn two_folders_with_the_same_course_share_nothing(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (one, two) = (dir.path().join("courses"), dir.path().join("other"));
    make_folder(&one, "甲的筆記", 16);
    make_folder(&two, "乙的筆記", 32);
    let (mut driver, shell) = open(dir.path(), cx);
    let width = |driver: &mut Driver| {
        let url = "/files/demo/generated/decks/ch1/slides/001.webp";
        driver.until("the picture", |_, cx| images::width(url, cx))
    };
    let open_note = |driver: &mut Driver| {
        driver.act(|window, cx| go(reader_page(1), window, cx));
        driver.until("the reader", |_, cx| shell.read(cx).reader()?.read(cx).course.is_some().then_some(()));
    };

    let quiz = open_quiz(&mut driver, &shell);
    driver.click("option-q1-0");
    assert_eq!(answers(&mut driver, &quiz), ["A"]);
    type_into_note(&mut driver, &shell, "of one ");
    assert_eq!(width(&mut driver), 16);

    switch(&mut driver, &two);
    open_note(&mut driver);
    assert_eq!(width(&mut driver), 32);
    driver.until("the note", |window, _| window.try_find("edit"));
    assert!(driver.act(|_, cx| shell.read(cx).reader().unwrap().read(cx).editor()).is_none(), "no text of the other");
    let editor = type_into_note(&mut driver, &shell, "of two ");
    let text = driver.act(|_, cx| editor.read(cx).text(cx));
    assert!(text.contains("乙的筆記") && !text.contains("of one"), "{text}");
    driver.act(|window, cx| window.press("secondary-s", cx));
    let saved = |courses: &Path| fs::read_to_string(courses.join("demo/notes/ch1/001.md")).unwrap();
    driver.until("the note", |_, _| saved(&two).contains("of two ").then_some(()));
    driver.until("the page to know", |_, cx| (!shell.read(cx).reader()?.read(cx).unsaved(cx)).then_some(()));
    let quiz = open_quiz(&mut driver, &shell);
    assert_eq!(answers(&mut driver, &quiz), [""; 0]);
    driver.click("option-q1-1");
    assert_eq!(answers(&mut driver, &quiz), ["B"]);

    switch(&mut driver, &one);
    let quiz = open_quiz(&mut driver, &shell);
    assert_eq!(answers(&mut driver, &quiz), ["A"]);
    driver.act(|window, cx| go(reader_page(1), window, cx));
    let editor = driver.until("the text of before", |_, cx| shell.read(cx).reader()?.read(cx).editor());
    let text = driver.act(|_, cx| editor.read(cx).text(cx));
    assert!(text.contains("甲的筆記") && text.contains("of one "), "{text}");
    assert_eq!(width(&mut driver), 16);
    assert!(!saved(&one).contains("of"));
    driver.close();
}

#[gpui_kit::test]
fn answers_from_before_folders_were_told_apart_are_offered(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    make_folder(&dir.path().join("courses"), "筆記", 16);
    let (mut driver, shell) = open(dir.path(), cx);
    let keep = |driver: &mut Driver| {
        let answers = serde_json::from_str(r#"{"q1": ["B"]}"#).unwrap();
        let draft = Draft { quiz: "one".into(), answers, ..Draft::default() };
        driver.act(|_, cx| configure(cx, |settings| drop(settings.drafts.insert("demo/midterm".into(), draft))));
    };
    keep(&mut driver);
    let quiz = open_quiz(&mut driver, &shell);
    assert_eq!(answers(&mut driver, &quiz), [""; 0], "not without asking");
    driver.click("use-answers");
    assert_eq!(answers(&mut driver, &quiz), ["B"]);
    let names: Vec<_> = driver.act(|_, cx| settings(cx).drafts.keys().cloned().collect());
    assert!(names.len() == 1 && names[0].ends_with("|exam/bbbb"), "{names:?}");
    driver.close();
}

#[gpui_kit::test]
fn handing_in_empties_the_paper_and_only_then(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    make_folder(&dir.path().join("courses"), "筆記", 16);
    let (mut driver, shell) = open(dir.path(), cx);
    let quiz = open_quiz(&mut driver, &shell);
    driver.click("option-q1-0");
    driver.click("timer");
    assert!(driver.act(|_, cx| quiz.read(cx).paper().0.timer));

    // Refused: the questions were written again meanwhile.
    let file = dir.path().join("courses/demo/exams/midterm/quiz.json");
    fs::write(&file, QUESTIONS.replace("HASH", "two")).unwrap();
    driver.click("submit-quiz");
    driver.until("the refusal", |_, cx| (!quiz.read(cx).submitting()).then_some(()));
    assert_eq!(answers(&mut driver, &quiz), ["A"]);
    assert_eq!(driver.act(|_, cx| settings(cx).drafts.len()), 1);

    fs::write(&file, QUESTIONS.replace("HASH", "one")).unwrap();
    driver.act(|window, cx| go(Route::Courses, window, cx));
    let quiz = open_quiz(&mut driver, &shell);
    assert_eq!(answers(&mut driver, &quiz), ["A"]);
    driver.click("submit-quiz");
    driver.until("the end of it", |_, cx| settings(cx).drafts.is_empty().then_some(()));
    driver.act(|window, cx| go(Route::Courses, window, cx));
    let quiz = open_quiz(&mut driver, &shell);
    assert_eq!(answers(&mut driver, &quiz), [""; 0]);
    assert!(!driver.act(|_, cx| quiz.read(cx).paper().0.timer));
    driver.close();
}

#[gpui_kit::test]
fn the_time_set_a_moment_ago_counts(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    make_folder(&dir.path().join("courses"), "筆記", 16);
    let (mut driver, shell) = open(dir.path(), cx);
    let quiz = open_quiz(&mut driver, &shell);
    assert_eq!(driver.act(|_, cx| quiz.read(cx).paper().1), 35 * 60);
    driver.act(|window, cx| go(exam(Tab::Setup), window, cx));
    let input = driver
        .until("the settings", |_, cx| Some(shell.read(cx).exam()?.read(cx).setup.clone()?.read(cx).minutes.clone()));
    driver.act(|window, cx| {
        gpui_kit::Focusable::focus_handle(input.read(cx), cx).focus(window, cx);
        window.press("secondary-a", cx);
        window.input("7", cx);
    });
    let file = dir.path().join("courses/demo/exams/midterm/exam.json");
    driver.until("the setting", |_, _| {
        let saved: serde_json::Value = serde_json::from_slice(&fs::read(&file).ok()?).ok()?;
        (saved["options"]["minutes"] == 7).then_some(())
    });
    // With the tab, as leaving the page would ask until the answer is there.
    driver.click(("tab", 2usize));
    driver.until("the questions", |window, _| window.try_find("option-q1-0"));
    let quiz = driver.act(|_, cx| shell.read(cx).exam().unwrap().read(cx).quiz.clone()).unwrap();
    driver.until("the new limit", |_, cx| (quiz.read(cx).paper().1 == 7 * 60).then_some(()));
    driver.close();
}

#[gpui_kit::test]
fn a_long_deck_loads_only_the_pictures_in_sight(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let courses = dir.path().join("courses");
    make_folder(&courses, "筆記", 16);
    let slides: Vec<_> = (1..=400).map(|n| serde_json::json!({"index": n, "title": format!("第 {n} 頁")})).collect();
    let deck = courses.join("demo/generated/decks/ch1");
    fs::write(deck.join("slides.json"), serde_json::to_vec(&slides).unwrap()).unwrap();
    let manifest = courses.join("demo/generated/manifest.json");
    let text = fs::read_to_string(&manifest).unwrap().replace(r#""slideCount": 2"#, r#""slideCount": 400"#);
    fs::write(&manifest, text).unwrap();
    let (mut driver, _) = open(dir.path(), cx);
    driver.act(|window, cx| go(reader_page(200), window, cx));
    driver.until("the strip", |window, _| window.try_find(("thumb", 200u64)));
    for _ in 0..20 {
        driver.cx.run_until_parked();
        driver.act(|window, cx| window.render_frame(cx));
        std::thread::sleep(Duration::from_millis(10));
    }
    let asked = driver.act(|_, cx| images::count("thumbs", cx));
    // 1280 px show 12 of them; the strip starts at the first page before it scrolls to this one.
    assert!((8..=48).contains(&asked), "{asked}");

    // A plain mouse wheel scrolls it.
    let wheel = gpui_kit::ScrollDelta::Pixels(gpui_kit::point(px(0.), px(-3000.)));
    driver.act(|window, cx| window.scroll(("thumb", 200u64), wheel, cx));
    driver.until("pages further on", |window, _| window.try_find(("thumb", 225u64)));
    assert!(!is_there(&mut driver, ("thumb", 200u64)));
    driver.close();
}

fn is_there(driver: &mut Driver, id: impl Into<ElementId>) -> bool {
    let id = id.into();
    driver.act(|window, cx| {
        window.render_frame(cx);
        window.try_find(id).is_some()
    })
}

#[gpui_kit::test]
fn the_user_removes_old_versions(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (mut driver, _) = open(dir.path(), cx);
    let versions = driver.act(|_, cx| {
        let session = session(cx).read(cx);
        session.paths.versions(session.courses()).unwrap()
    });
    let add = |version: &str| {
        versions
            .add_for_test(&version.parse().unwrap(), |app| {
                fs::create_dir_all(app).unwrap();
                fs::write(app.join("program"), version).unwrap();
            })
            .unwrap()
    };
    let (old, older) = (add("0.3.0"), add("0.2.0"));
    let folder = |name: &str| versions.root().join(name);
    let app = fs::read_dir(folder(&old)).unwrap().map(|entry| entry.unwrap().path()).find(|path| path.is_dir());
    let mine = app.unwrap().join("筆記.md");
    fs::write(&mine, "使用者的筆記").unwrap();

    driver.act(|window, cx| go(Route::Settings, window, cx));
    // The newest is first.
    driver.click(("remove-version", 0usize));
    driver.confirm();
    driver.until("the reason", |window, _| window.try_find(("open-version", 0usize)));
    let file = driver.act(|_, cx| updates(cx).read(cx).refused.clone()).unwrap().2.unwrap();
    assert_eq!(file.file_name(), mine.file_name());
    assert_eq!(fs::read_to_string(&mine).unwrap(), "使用者的筆記");

    driver.click(("remove-version", 1usize));
    driver.confirm();
    driver.until("one row less", |window, _| window.try_find(("remove-version", 1usize)).is_none().then_some(()));
    assert!(!folder(&older).exists() && folder(&old).exists());

    // One that runs is not offered.
    let app = mine.parent().unwrap();
    let hold = versions.hold(app).unwrap();
    driver.act(|_, cx| updates(cx).update(cx, |updates, cx| updates.look_at_versions(cx)));
    driver.until("no button", |window, _| window.try_find(("remove-version", 0usize)).is_none().then_some(()));
    drop(hold);
    driver.close();
}

#[gpui_kit::test]
fn courses_move_out_of_the_programs_folder(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (inside, outside) = (dir.path().join("versions/mine"), dir.path().join("文件"));
    make_folder(&dir.path().join("courses"), "外面的筆記", 16);
    make_folder(&inside, "使用者的筆記", 16);
    fs::create_dir_all(&outside).unwrap();
    let (mut driver, shell) = open(dir.path(), cx);

    driver.act(|window, cx| use_courses(Some(inside.clone()), window, cx));
    driver.until("the reason", |window, cx| (!window.notifications(cx).is_empty()).then_some(()));
    assert_eq!(driver.act(|_, cx| settings(cx).courses.clone()), Some(dir.path().join("courses")));

    // Chosen before that was refused.
    driver.act(|_, cx| {
        configure(cx, |settings| settings.courses = Some(inside.clone()));
        session(cx).update(cx, |session, cx| session.connect(cx));
    });
    driver.until("the backend", |_, cx| crate::session::client(cx));
    // On its way out it still covers the buttons below it.
    driver.until("the reason to go", |window, cx| window.notifications(cx).is_empty().then_some(()));
    let quiz = open_quiz(&mut driver, &shell);
    driver.click("option-q1-1");
    assert_eq!(answers(&mut driver, &quiz), ["B"]);
    type_into_note(&mut driver, &shell, "unsaved ");
    driver.close();

    let (mut driver, shell) = open_with(dir.path(), Some(inside.clone()), cx);
    driver.click_news("move-courses-out");
    driver.until("the way out", |window, _| window.try_find("move-courses"));
    let before = fs::read_to_string(inside.join("demo/notes/ch1/001.md")).unwrap();
    driver.act(|window, cx| move_courses(outside.clone(), window, cx));
    let name = session::name_of(&outside);
    driver.until("the new folder", |_, cx| {
        crate::session::client(cx)?;
        (session(cx).read(cx).folder() == name).then_some(())
    });
    for courses in [&inside, &outside] {
        assert_eq!(fs::read_to_string(courses.join("demo/notes/ch1/001.md")).unwrap(), before);
    }
    driver.act(|window, cx| window.close_all_dialogs(cx));
    assert!(!is_there(&mut driver, "move-courses"));
    let quiz = open_quiz(&mut driver, &shell);
    assert_eq!(answers(&mut driver, &quiz), ["B"], "answers go along");
    driver.act(|window, cx| go(reader_page(1), window, cx));
    let editor = driver.until("the text", |_, cx| shell.read(cx).reader()?.read(cx).editor());
    assert!(driver.act(|_, cx| editor.read(cx).text(cx)).contains("unsaved "), "so does unsaved text");
    driver.close();
}

#[gpui_kit::test]
fn going_back_to_an_older_version_is_said(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (mut driver, _) = open(dir.path(), cx);
    assert!(driver.act(|window, cx| window.notifications(cx).is_empty()));
    driver.act(|_, cx| updates(cx).update(cx, |updates, _| updates.gave_up = Some("9.9.9".parse().unwrap())));
    let window = driver.cx.add_window(|window, cx| {
        let shell = cx.new(|cx| Shell::new(window, cx));
        Root::new(shell, window, cx)
    });
    driver.window = window;
    driver.until("the news", |window, cx| (!window.notifications(cx).is_empty()).then_some(()));
    driver.close();
}
