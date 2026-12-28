//! Where things belong: two courses folders side by side, answers to mock exams, downloaded versions, and courses in
//! the programs' folder.

use std::time::Duration;

use gpui_kit::Focusable as _;
use marginalia_update::install::Instead;

use super::*;
use marginalia_core::review::note_digest;

use crate::{
    images,
    pages::{
        exam::{Tab, quiz::QuizView},
        settings::use_courses,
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
fn names_from_before_are_neither_used_nor_deleted(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    make_folder(&dir.path().join("courses"), "筆記", 16);
    let old = r#"{"key": "note/aaaa/ch1/1", "markdown": "很久以前", "version": null}"#;
    fs::create_dir_all(dir.path().join("data/drafts")).unwrap();
    let file = dir.path().join("data/drafts").join(format!("{}.json", note_digest("note/aaaa/ch1/1")));
    fs::write(&file, old).unwrap();
    let (mut driver, shell) = open(dir.path(), cx);
    let answers = serde_json::from_str(r#"{"q1": ["B"]}"#).unwrap();
    let draft = Draft { quiz: "one".into(), answers, ..Draft::default() };
    driver.act(|_, cx| configure(cx, |settings| drop(settings.drafts.insert("demo/midterm".into(), draft.clone()))));

    let quiz = open_quiz(&mut driver, &shell);
    assert_eq!(super::data::answers(&mut driver, &quiz), [""; 0]);
    assert!(!is_there(&mut driver, "use-answers"));
    driver.click("option-q1-0");
    let kept = driver.act(|_, cx| settings(cx).drafts.clone());
    assert_eq!((kept.len(), kept.get("demo/midterm")), (2, Some(&draft)));
    let editor = type_into_note(&mut driver, &shell, "new ");
    assert!(!driver.act(|_, cx| editor.read(cx).text(cx)).contains("很久以前"));
    assert_eq!(fs::read_to_string(&file).unwrap(), old);
    driver.close();
}

/// As the button does after the backend ended.
fn restart(driver: &mut Driver) {
    driver.act(|_, cx| session(cx).update(cx, |session, cx| session.connect(cx)));
    driver.until("the backend", |_, cx| crate::session::client(cx));
}

fn press_save(driver: &mut Driver, file: &Path, text: &str) {
    driver.act(|window, cx| window.press("secondary-s", cx));
    driver.until(text, |_, _| fs::read_to_string(file).unwrap().contains(text).then_some(()));
}

/// A page with unsaved text stays when the backend starts again. Whatever is typed on it from then on is found by the
/// next start of the app.
#[gpui_kit::test]
fn everything_unsaved_is_found_after_a_restart_another_page_and_a_crash(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let courses = dir.path().join("courses");
    make_folder(&courses, "筆記", 16);
    let handout = courses.join("demo/exams/midterm/handout");
    fs::create_dir_all(&handout).unwrap();
    for section in 1..=2 {
        let text = format!("---\nsection: {section}\ntitle: 節\nstatus: generated\n---\n\n內容\n");
        fs::write(handout.join(format!("{section:03}.md")), text).unwrap();
    }
    let picture = "/files/demo/generated/decks/ch1/slides/002.webp";
    let (mut driver, shell) = open(dir.path(), cx);

    type_into_note(&mut driver, &shell, "first ");
    restart(&mut driver);
    press_save(&mut driver, &courses.join("demo/notes/ch1/001.md"), "first ");
    driver.until("the page to know", |_, cx| (!shell.read(cx).reader()?.read(cx).unsaved(cx)).then_some(()));
    driver.click(("thumb", 2u64));
    driver.until("the second page", |_, cx| {
        let page = shell.read(cx).reader()?;
        (page.read(cx).route() == reader_page(2) && page.read(cx).editor().is_none()).then_some(())
    });
    driver.click("edit");
    driver.until("the editor", |_, cx| shell.read(cx).reader()?.read(cx).editor());
    driver.act(|window, cx| window.input("second ", cx));
    driver.until("the picture", |_, cx| images::width(picture, cx));
    driver.close();

    let (mut driver, shell) = open(dir.path(), cx);
    let places = driver.act(|_, cx| settings(cx).places.clone());
    let place = format!("{}|aaaa/ch1", session::name_of(&courses));
    assert_eq!(places.into_iter().collect::<Vec<_>>(), [(place, 2)]);
    driver.act(|window, cx| go(reader_page(2), window, cx));
    let editor = driver.until("the second text", |_, cx| shell.read(cx).reader()?.read(cx).editor());
    assert!(driver.act(|_, cx| editor.read(cx).text(cx)).contains("second "));
    assert_eq!(driver.until("the picture", |_, cx| images::width(picture, cx)), 16);

    // The same with a handout.
    driver.act(|window, cx| {
        shell.read(cx).reader().unwrap().update(cx, |page, cx| page.discard(window, cx));
        go(exam(Tab::Handout), window, cx);
    });
    let edit = |driver: &mut Driver, section: usize, text: &str| {
        driver.click(("edit", section));
        driver.until("the section", |_, cx| shell.read(cx).exam()?.read(cx).section_editor(cx));
        driver.act(|window, cx| window.input(text, cx));
    };
    edit(&mut driver, 1, "third ");
    restart(&mut driver);
    driver.click("done-section");
    driver.until("the section", |window, _| window.try_find(("edit", 1usize)));
    edit(&mut driver, 2, "fourth ");
    driver.close();
    let (mut driver, shell) = open(dir.path(), cx);
    driver.act(|window, cx| go(exam(Tab::Handout), window, cx));
    let editor = driver.until("the fourth text", |_, cx| shell.read(cx).exam()?.read(cx).section_editor(cx));
    assert!(driver.act(|_, cx| editor.read(cx).text(cx)).contains("fourth "));
    driver.act(|window, cx| shell.read(cx).exam().unwrap().update(cx, |page, cx| page.discard(window, cx)));

    // And with answers.
    let quiz = open_quiz(&mut driver, &shell);
    driver.click("option-q1-0");
    restart(&mut driver);
    driver.act(|_, cx| quiz.update(cx, |_, cx| cx.notify()));
    driver.act(|window, cx| go(Route::Courses, window, cx));
    open_quiz(&mut driver, &shell);
    driver.click("option-q1-1");
    driver.close();
    let (mut driver, shell) = open(dir.path(), cx);
    let quiz = open_quiz(&mut driver, &shell);
    assert_eq!(answers(&mut driver, &quiz), ["B"]);
    driver.close();
}

/// Hands the paper in; the answer arrives once the result is used.
fn hand_in(driver: &mut Driver, quiz: &Entity<QuizView>) -> tokio::sync::oneshot::Sender<()> {
    let (arrive, wait) = tokio::sync::oneshot::channel();
    driver.act(|_, cx| quiz.update(cx, |quiz, _| quiz.answer_after = Some(wait)));
    driver.click("submit-quiz");
    assert!(driver.act(|_, cx| quiz.read(cx).submitting()));
    arrive
}

fn kept_answers(driver: &mut Driver) -> Vec<Vec<String>> {
    let drafts = driver.act(|_, cx| settings(cx).drafts.clone());
    drafts.values().map(|draft| draft.answers["q1"].list().to_vec()).collect()
}

#[gpui_kit::test]
fn answers_changed_while_they_are_handed_in_stay(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    make_folder(&dir.path().join("courses"), "筆記", 16);
    let handed_in = || {
        let files = fs::read_dir(dir.path().join("courses/demo/exams/midterm/attempts")).into_iter().flatten();
        files
            .map(|file| fs::read_to_string(file.unwrap().path()).unwrap())
            .filter(|text| text.contains("score"))
            .count()
    };
    let (mut driver, shell) = open(dir.path(), cx);
    let quiz = open_quiz(&mut driver, &shell);
    driver.click("option-q1-0");
    let arrive = hand_in(&mut driver, &quiz);
    driver.click("option-q1-1");
    arrive.send(()).unwrap();
    driver.until("the answer", |_, cx| (!quiz.read(cx).submitting()).then_some(()));
    assert_eq!(answers(&mut driver, &quiz), ["B"]);
    assert_eq!((kept_answers(&mut driver), handed_in()), (vec![vec!["B".to_owned()]], 1));

    // The same when the page was left and opened again meanwhile.
    let arrive = hand_in(&mut driver, &quiz);
    driver.act(|window, cx| go(Route::Courses, window, cx));
    let quiz = open_quiz(&mut driver, &shell);
    assert_eq!(answers(&mut driver, &quiz), ["B"]);
    driver.click("option-q1-0");
    arrive.send(()).unwrap();
    driver.until("the attempt", |_, cx| (quiz.read(cx).attempts() == 2).then_some(()));
    assert_eq!(answers(&mut driver, &quiz), ["A"]);
    assert_eq!(kept_answers(&mut driver), [["A"]]);

    // Unchanged there, they are done with.
    let arrive = hand_in(&mut driver, &quiz);
    driver.act(|window, cx| go(Route::Courses, window, cx));
    let quiz = open_quiz(&mut driver, &shell);
    assert_eq!(answers(&mut driver, &quiz), ["A"]);
    arrive.send(()).unwrap();
    driver.until("an empty paper", |_, cx| quiz.read(cx).paper().0.answers.is_empty().then_some(()));
    assert_eq!((kept_answers(&mut driver).len(), handed_in()), (0, 3));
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
fn the_question_about_recordings_says_how_it_stands(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    make_folder(&dir.path().join("courses"), "筆記", 16);
    let id = "a".repeat(32);
    let folder = dir.path().join("courses/.recordings").join(&id);
    fs::create_dir_all(&folder).unwrap();
    let record = serde_json::json!({
        "id": id, "title": "第一堂", "course": "demo", "kind": "audio", "format": "webm", "nextChunk": 0, "bytes": 0,
        "createdAt": "2026-11-04T09:00:00+08:00", "job": null, "video": null, "mediaUrl": null, "state": "recording",
    });
    let file = folder.join("session.json");
    fs::write(&file, record.to_string()).unwrap();
    let long_ago = std::time::SystemTime::now() - Duration::from_secs(24 * 60 * 60);
    fs::File::options().write(true).open(&file).unwrap().set_modified(long_ago).unwrap();
    let (mut driver, _) = open(dir.path(), cx);
    let title = |driver: &mut Driver, text: &'static str| {
        driver.until(text, |window, _| window.try_find_by_label(text));
    };
    driver.act(|window, cx| crate::pages::recordings::ask("還有錄製沒有結束".into(), window, cx));
    title(&mut driver, "還有錄製沒有結束");
    driver.click(("discard-recording", 0usize));
    driver.confirm();
    title(&mut driver, "沒有未結束的錄製了");
    // Something else is still under way.
    let work = driver.act(|_, cx| crate::session::Working::start("助教批改", cx));
    let ready = |driver: &mut Driver, ready: bool| {
        driver.until("the button", |window, _| {
            window.try_find("update-now").filter(|button| (button.disabled() != Some(true)) == ready).map(drop)
        });
    };
    ready(&mut driver, false);
    driver.act(|_, cx| work.finish(cx));
    ready(&mut driver, true);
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

    // Neither is one that was cut short, but its folder is.
    let cut = add("0.1.5");
    fs::remove_file(folder(&cut).join("files.json")).unwrap();
    driver.act(|_, cx| updates(cx).update(cx, |updates, cx| updates.look_at_versions(cx)));
    driver.until("the folder", |window, _| window.try_find(("open-version", 1usize)));
    assert!(!is_there(&mut driver, ("remove-version", 1usize)));
    assert!(folder(&cut).exists());

    // One that runs is not offered.
    let app = mine.parent().unwrap();
    let hold = versions.hold(app).unwrap();
    driver.act(|_, cx| updates(cx).update(cx, |updates, cx| updates.look_at_versions(cx)));
    driver.until("no button", |window, _| window.try_find(("remove-version", 0usize)).is_none().then_some(()));
    drop(hold);
    driver.close();
}

#[gpui_kit::test]
fn courses_in_the_programs_folder_only_keep_updates_away(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let inside = dir.path().join("versions/mine");
    make_folder(&dir.path().join("courses"), "外面的筆記", 16);
    make_folder(&inside, "使用者的筆記", 16);
    let (mut driver, _) = open(dir.path(), cx);

    driver.act(|window, cx| use_courses(Some(inside.clone()), window, cx));
    driver.until("the reason", |window, cx| (!window.notifications(cx).is_empty()).then_some(()));
    assert_eq!(driver.act(|_, cx| settings(cx).courses.clone()), Some(dir.path().join("courses")));

    driver.close();

    // Set some other way: the course works, and the reason is there.
    let (mut driver, shell) = open_with(dir.path(), Some(inside.clone()), cx);
    driver.click_news("courses-in-the-way");
    // On its way out it still covers the buttons below it.
    driver.until("the settings", |window, cx| window.notifications(cx).is_empty().then_some(()));
    driver.until("the settings", |window, _| window.try_find("choose-courses"));
    assert!(driver.act(|_, cx| crate::updates::courses_in_the_way(cx)).is_some());
    let versions = driver.act(|_, cx| {
        let session = session(cx).read(cx);
        session.paths.versions(session.courses()).unwrap()
    });
    let refused = versions.add_for_test(&"0.9.0".parse().unwrap(), |_| {});
    assert!(matches!(refused, Err(marginalia_update::Error::Overlap(_))), "{refused:?}");
    type_into_note(&mut driver, &shell, "still works ");
    driver.act(|window, cx| window.press("secondary-s", cx));
    let note = inside.join("demo/notes/ch1/001.md");
    driver.until("the note", |_, _| fs::read_to_string(&note).unwrap().contains("still works").then_some(()));
    driver.close();
}

#[gpui_kit::test]
fn going_back_to_an_older_version_is_said(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (mut driver, _) = open(dir.path(), cx);
    assert!(driver.act(|window, cx| window.notifications(cx).is_empty()));
    let newer: semver::Version = "9.9.9".parse().unwrap();
    for instead in [Instead::GaveUp(newer.clone()), Instead::NotNoted(newer, "disk full".into())] {
        driver.act(|_, cx| updates(cx).update(cx, |updates, _| updates.instead = Some(instead)));
        let window = driver.cx.add_window(|window, cx| {
            let shell = cx.new(|cx| Shell::new(window, cx));
            Root::new(shell, window, cx)
        });
        driver.window = window;
        driver.until("the news", |window, cx| (!window.notifications(cx).is_empty()).then_some(()));
    }
    driver.close();
}

/// Of every kind: a choice, two blanks, a text; then more choices, so that the list is longer than the window.
fn long_quiz(hash: &str) -> String {
    let choice = |n: usize| {
        serde_json::json!({"id": format!("q{n}"), "type": "choice", "origin": "new", "prompt": format!("第 {n} 題"), "points": 1,
            "answer": ["A"], "multiple": false, "options": [{"id": "A", "text": "對"}, {"id": "B", "text": "錯"}]})
    };
    let mut questions = vec![
        choice(1),
        serde_json::json!({"id": "q2", "type": "fill", "origin": "past", "prompt": "{{1}} 與 {{2}}", "points": 2,
            "blanks": [["甲"], ["乙"]]}),
        serde_json::json!({"id": "q3", "type": "short", "origin": "new", "prompt": "為什麼？", "points": 3}),
    ];
    questions.extend((4..=30).map(choice));
    serde_json::json!({"version": 1, "generatedAt": "2026-11-04T00:00:00Z", "hash": hash, "questions": questions})
        .to_string()
}

/// Opens the numbers and picks the question at `index`.
fn jump(driver: &mut Driver, index: usize) {
    driver.click("answered");
    driver.click(("go-to-question", index));
    driver.until("the numbers to go", |window, _| window.try_find(("go-to-question", index)).is_none().then_some(()));
}

#[gpui_kit::test]
fn a_question_left_out_is_found_by_its_number(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    make_folder(&dir.path().join("courses"), "筆記", 16);
    fs::write(dir.path().join("courses/demo/exams/midterm/quiz.json"), long_quiz("one")).unwrap();
    let (mut driver, shell) = open(dir.path(), cx);
    let quiz = open_quiz(&mut driver, &shell);
    driver.click("option-q1-0");
    assert!(!is_there(&mut driver, "option-q28-0"), "it is far below");

    driver.click("answered");
    driver.until("the numbers", |window, _| window.try_find_by_label("第 1 題，已作答"));
    assert!(driver.act(|window, _| window.try_find_by_label("第 28 題，未作答")).is_some());
    driver.act(|window, cx| window.press("escape", cx));

    // It comes to the top with the focus in it, so that the keyboard goes on from there.
    jump(&mut driver, 27);
    driver.until("the question", |window, _| window.try_find("option-q28-0"));
    driver.act(|window, cx| window.press("space", cx));
    jump(&mut driver, 1);
    driver.until("the blanks", |window, _| window.try_find("blank-q2-0"));
    driver.act(|window, cx| window.input("甲", cx));
    jump(&mut driver, 2);
    driver.act(|window, cx| window.input("因為", cx));
    let given = driver.act(|_, cx| quiz.read(cx).paper().0.answers.clone());
    assert_eq!(given["q28"].list(), ["A"]);
    assert_eq!(given["q2"].list(), ["甲", ""]);
    assert_eq!(given["q3"].text(), "因為");
    driver.close();
}

#[gpui_kit::test]
fn looking_at_an_attempt_keeps_the_paper(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    make_folder(&dir.path().join("courses"), "筆記", 16);
    let (mut driver, shell) = open(dir.path(), cx);
    let quiz = open_quiz(&mut driver, &shell);
    driver.click("option-q1-1");
    driver.click("submit-quiz");
    driver.click("retry");
    driver.click("option-q1-0");
    driver.click("history");
    driver.until("the attempts", |window, cx| {
        window.press("down", cx);
        window.press("enter", cx);
        window.try_find("retry")
    });
    driver.click("retry");
    driver.until("the paper", |window, _| window.try_find("submit-quiz"));
    assert_eq!(answers(&mut driver, &quiz), ["A"]);
    driver.close();
}

#[gpui_kit::test]
fn an_exam_keeps_the_decks_it_does_not_list(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let courses = dir.path().join("courses");
    make_folder(&courses, "筆記", 16);
    let file = courses.join("demo/exams/midterm/exam.json");
    let scope = || {
        let exam: serde_json::Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
        exam["scope"]["decks"].as_array().unwrap().iter().map(|id| id.as_str().unwrap().to_owned()).collect::<Vec<_>>()
    };
    fs::write(&file, r#"{"title": "期中考", "uid": "bbbb", "scope": {"decks": ["ch1", "gone"]}}"#).unwrap();
    let (mut driver, shell) = open(dir.path(), cx);
    let unsaved = |cx: &App| shell.read(cx).exam().unwrap().read(cx).unsaved(cx);
    driver.act(|window, cx| go(exam(Tab::Setup), window, cx));
    // Nothing picked is not the whole course: it is not saved, and neither is it given up unasked.
    driver.click("scope-ch1");
    driver.act(|_, _| ());
    driver.click(("type", 0usize));
    let start = std::time::Instant::now();
    driver.until("time to save", |_, _| (start.elapsed() > Duration::from_millis(800)).then_some(()));
    assert_eq!(scope(), ["ch1", "gone"]);
    assert!(!fs::read_to_string(&file).unwrap().contains("types"));
    assert!(driver.act(|_, cx| unsaved(cx)));
    driver.click("scope-ch1");
    driver.until("the types", |_, _| fs::read_to_string(&file).unwrap().contains("types").then_some(()));
    assert_eq!(scope(), ["ch1", "gone"]);
    driver.click(("remove-away", 0usize));
    driver.until("the whole course", |_, _| scope().is_empty().then_some(()));
    driver.close();
}

#[gpui_kit::test]
fn only_what_was_changed_in_an_exam_is_saved(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let courses = dir.path().join("courses");
    // About every deck that is listed now, which is not the same as the whole course.
    make_folder(&courses, "筆記", 16);
    let file = courses.join("demo/exams/midterm/exam.json");
    let saved = || serde_json::from_slice::<serde_json::Value>(&fs::read(&file).unwrap()).unwrap();
    let (mut driver, shell) = open(dir.path(), cx);
    let setup = |cx: &App| shell.read(cx).exam().unwrap().read(cx).setup.clone();
    driver.act(|window, cx| go(exam(Tab::Setup), window, cx));
    driver.until("the setup", |window, _| window.try_find("scope-ch1"));
    assert!(!driver.act(|_, cx| setup(cx).unwrap().read(cx).unsaved()), "looking changes nothing");

    // Another window picks other decks and another time.
    let other = r#"{"title": "期中考", "uid": "bbbb", "scope": {"decks": ["gone"]}, "options": {"minutes": 35}}"#;
    fs::write(&file, other).unwrap();
    driver.click(("type", 0usize));
    driver.until("the types", |_, _| saved()["options"].get("types").map(|_| ()));
    driver.until("no change left", |_, cx| (!setup(cx)?.read(cx).unsaved()).then_some(()));
    assert_eq!(saved()["scope"]["decks"], serde_json::json!(["gone"]));
    driver.close();
}

#[gpui_kit::test]
fn a_past_paper_that_was_added_is_no_draft_any_more(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    make_folder(&dir.path().join("courses"), "筆記", 16);
    let (mut driver, shell) = open(dir.path(), cx);
    driver.act(|window, cx| go(exam(Tab::Setup), window, cx));
    driver.until("the setup", |window, _| window.try_find("choose-papers"));
    driver.act(|window, cx| {
        let setup = shell.read(cx).exam().unwrap().read(cx).setup.clone().unwrap();
        let text = setup.read(cx).text.clone();
        text.read(cx).focus_handle(cx).focus(window, cx);
        window.input("第一題", cx);
    });
    assert_eq!(driver.act(|_, cx| settings(cx).pasted.len()), 1, "kept until it is added");
    driver.click("add-text");
    driver.until("the paper", |window, _| window.try_find(("paper", 0usize)));
    assert!(driver.act(|_, cx| settings(cx).pasted.is_empty()));
    driver.close();
}

#[gpui_kit::test]
fn an_upload_can_be_stopped(cx: &mut TestAppContext) {
    use crate::pages::import::Import;

    let dir = tempfile::tempdir().unwrap();
    let (mut driver, _) = open(dir.path(), cx);
    // Holds no data, but takes a while to send.
    let big = dir.path().join("第二週.mp4");
    fs::File::create(&big).unwrap().set_len(8 << 30).unwrap();
    driver.act(|window, cx| go(Route::Course("demo".into()), window, cx));
    driver.until("the course", |window, _| window.try_find("choose"));
    let import = driver.act(|_, cx| Import::of("demo", gpui_kit::WeakEntity::new_invalid(), cx));
    driver.act(|window, cx| import.update(cx, |import, cx| import.upload(vec![big], window, cx)));
    driver.click("cancel-upload");
    driver.until("another try", |window, _| window.try_find("choose"));
    driver.act(|_, cx| {
        assert!(!import.read(cx).busy());
        assert!(session(cx).read(cx).busy().is_none(), "nothing keeps the app from closing");
    });
    let kept = || {
        let files = fs::read_dir(dir.path().join("courses/demo/materials")).unwrap();
        files.map(|file| file.unwrap().file_name().into_string().unwrap()).collect::<Vec<_>>()
    };
    driver.until("nothing of it left", |_, _| (kept() == ["ch1.pdf"]).then_some(()));
    driver.close();
}
