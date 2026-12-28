//! Use the real local API but never start a model.

use super::*;
use crate::session::{self, configure};
use gpui_kit::{Bounds, Pixels, PlatformInput};

#[gpui_kit::test]
fn the_slide_fits_as_soon_as_its_pane_appears_or_changes_size(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (mut driver, _) = open(dir.path(), cx);
    driver.act(|window, cx| {
        configure(cx, |settings| settings.show_slides = false);
        go(Route::Course("demo".into()), window, cx);
    });
    driver.click("deck-ch1");
    driver.until("the note", |window, _| window.try_find("edit"));

    // Let GPUI draw only the frames the app requests. Driver::until would force a redraw.
    driver.act(|_, cx| {
        configure(cx, |settings| {
            settings.show_slides = true;
            settings.show_notes = false;
        })
    });
    let width = driver.act(|window, _| window.find("slide").bounds().size.width);
    assert!(width > px(1000.), "slide alone: {width:?}");
    driver.act(|_, cx| configure(cx, |settings| settings.show_notes = true));
    let narrower = driver.act(|window, _| window.find("slide").bounds().size.width);
    assert!(narrower > px(600.) && narrower < width, "next to notes: {narrower:?}");
    driver.close();
}

#[gpui_kit::test]
fn the_editor_switches_layout_when_its_width_crosses_the_split_threshold(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (mut driver, _) = open(dir.path(), cx);
    driver.act(|window, cx| go(reader_page(1), window, cx));
    driver.click("edit");
    driver.until("the split editor", |window, _| window.try_find_by_label("並排"));
    driver.act(|_, cx| configure(cx, |settings| settings.edit_width = 480.));
    assert!(driver.act(|window, _| window.try_find_by_label("並排").is_none()));
    driver.act(|_, cx| configure(cx, |settings| settings.edit_width = 760.));
    assert!(driver.act(|window, _| window.try_find_by_label("並排").is_some()));
    driver.close();
}

#[gpui_kit::test]
fn the_picker_updates_the_page_actions_and_respects_an_unsaved_edit(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (mut driver, shell) = open(dir.path(), cx);
    driver.act(|window, cx| go(reader_page(1), window, cx));
    driver.until("the generated note", |window, _| window.try_find("page-actions"));
    driver.click("筆記檢查");
    driver.until("check one page", |window, _| window.try_find("check-page"));
    driver.click("筆記");
    driver.click("pages");
    driver.until("the page picker", |window, _| window.try_find(("pick", 2_u32)));
    driver.act(|window, cx| {
        window.press("right", cx);
        window.render_frame(cx);
        assert!(window.try_find("page-actions").is_some());
        window.press("end", cx);
        window.press("enter", cx);
    });
    driver.until("the page without notes", |window, _| window.try_find("generate-page"));
    assert!(driver.act(|window, _| window.try_find("page-actions").is_none()));
    driver.click("write");
    let editor = driver.until("the editor", |_, cx| shell.read(cx).reader()?.read(cx).editor());
    driver.act(|window, cx| window.input("水蒸氣", cx));
    driver.click("pages");
    driver.click(("pick", 1_u32));
    driver.click("keep-editing");
    assert!(driver.act(|_, cx| editor.read(cx).text(cx)).contains("水蒸氣"));
    driver.close();
}

#[gpui_kit::test]
fn a_wide_window_opens_the_assistant_unless_it_was_closed(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (mut driver, _) = open(dir.path(), cx);
    driver.cx.simulate_window_resize(driver.window.into(), size(px(1680.), px(1000.)));
    driver.act(|window, cx| go(reader_page(1), window, cx));
    // The assistant also opens when signed out, without the history button.
    driver.until("assistant", |window, _| window.try_find("close"));
    driver.click("pane-agent");
    driver.act(|window, cx| {
        window.render_frame(cx);
        assert_eq!(crate::session::settings(cx).show_agent, Some(false));
        assert!(window.try_find("close").is_none());
    });
    driver.close();
}

#[gpui_kit::test]
fn a_bad_pdf_offers_conversion_again_without_starting_the_note_pipeline(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let courses = dir.path().join("courses");
    make_course(&courses);
    fs::write(courses.join("demo/generated/decks/ch1/slides.json"), "[]").unwrap();
    let (mut driver, _) = open(dir.path(), cx);
    driver.act(|window, cx| go(reader_page(1), window, cx));
    driver.click("convert");
    let id = driver.until("retry for a malformed PDF", |window, cx| {
        let id = crate::session::session(cx).read(cx).jobs.keys().next()?.clone();
        window.try_find(gpui_kit::SharedString::from(format!("retry-job-{id}"))).map(|_| id)
    });
    driver.act(|_, cx| {
        let jobs = &crate::session::session(cx).read(cx).jobs;
        assert_eq!(jobs.len(), 1);
        let job = jobs.values().next().unwrap();
        assert_eq!(job.kind, "render");
        assert_eq!(job.params["decks"], serde_json::json!(["ch1"]));
    });
    driver.click(gpui_kit::SharedString::from(format!("close-job-{id}")));
    driver.until("convert after dismissing the error", |window, _| window.try_find("convert"));
    driver.close();
}

#[gpui_kit::test]
fn the_splitter_and_tabs_handle_arrows_before_page_navigation(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (mut driver, _) = open(dir.path(), cx);
    driver.act(|window, cx| go(reader_page(1), window, cx));
    driver.until("the first page", |window, _| window.try_find("page-actions"));
    let width = |driver: &mut Driver| driver.act(|_, cx| crate::session::settings(cx).note_width);
    let initial = width(&mut driver);
    driver.click("調整筆記欄寬度");
    driver.act(|window, cx| window.press("right", cx));
    assert_eq!(width(&mut driver), initial - 12.);
    driver.act(|window, cx| {
        window.render_frame(cx);
        window.press("shift-left", cx);
    });
    assert_eq!(width(&mut driver), initial + 36.);
    driver.act(|window, cx| window.press("home", cx));
    assert_eq!(width(&mut driver), initial);
    driver.click("筆記");
    driver.act(|window, cx| window.press("left", cx));
    driver.until("the first page's check tab", |window, _| window.try_find("check-page"));
    driver.click("next");
    driver.click("筆記");
    driver.until("actions for the empty page", |window, _| window.try_find("generate-page"));
    driver.close();
}

#[gpui_kit::test]
fn an_image_can_be_dropped_directly_after_typing(cx: &mut TestAppContext) {
    use gpui_kit::{ExternalPaths, FileDropEvent};

    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("square.svg");
    fs::write(
        &file,
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10"><rect width="10" height="10"/></svg>"#,
    )
    .unwrap();
    let (mut driver, shell) = open(dir.path(), cx);
    let editor = type_into_note(&mut driver, &shell, "text");
    let position = driver.act(|window, cx| {
        window.press("end", cx);
        window.render_frame(cx);
        let position = window.try_find("source").unwrap().bounds().center();
        let paths = ExternalPaths([file].into_iter().collect());
        window.dispatch_event(PlatformInput::FileDrop(FileDropEvent::Entered { position, paths }), cx);
        position
    });
    driver.act(|window, cx| {
        window.render_frame(cx);
        window.dispatch_event(PlatformInput::FileDrop(FileDropEvent::Submit { position }), cx);
        assert!(editor.read(cx).uploading());
    });
    driver.until("the inserted image", |_, cx| {
        editor.read(cx).text(cx).contains("![square](assets/square-").then_some(())
    });
    driver.close();
}

#[gpui_kit::test]
fn a_narrow_player_leaves_the_assistant_room(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (mut driver, _) = open(dir.path(), cx);
    driver.cx.simulate_window_resize(driver.window.into(), size(px(800.), px(700.)));
    driver.act(|window, cx| go(reader_page(1), window, cx));
    driver.click(("range", 0usize));
    driver.click("pane-agent");
    driver.until("the player", |window, _| window.try_find("close-player"));
    driver.act(|window, _| {
        assert!(window.try_find("close-player").unwrap().bounds().right() <= px(400.));
        assert!(window.try_find("move-player").is_none());
    });
    driver.click("smaller");
    driver.until("room to move the small player", |window, _| window.try_find("move-player"));
    driver.close();
}

fn finish_render(driver: &mut Driver) {
    use marginalia_client::{Job, JobState};

    driver.act(|_, cx| {
        let job = Job { course: "demo".into(), kind: "render".into(), state: JobState::Done, ..Default::default() };
        session::session(cx).update(cx, |_, cx| cx.emit(session::Event::Job(job)));
    });
}

/// Removing the note lets us tell when the job's reload has finished.
fn refresh_without_note(driver: &mut Driver, dir: &Path) {
    fs::remove_file(dir.join("courses/demo/notes/ch1/001.md")).unwrap();
    finish_render(driver);
    driver.until("the refreshed page", |window, _| window.try_find("generate-page"));
}

fn begin_slide_drag(window: &mut Window, cx: &mut App) -> (Bounds<Pixels>, PlatformInput) {
    use gpui_kit::{MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, point};

    let position = window.find("slide").bounds().center();
    window.dispatch_event(PlatformInput::MouseDown(MouseDownEvent { position, ..Default::default() }), cx);
    let position = position + point(px(70.), px(40.));
    let preview = MouseMoveEvent { position, pressed_button: Some(MouseButton::Left), ..Default::default() };
    window.dispatch_event(PlatformInput::MouseMove(preview), cx);
    window.render_frame(cx);
    let position = position + point(px(20.), px(15.));
    let release = PlatformInput::MouseUp(MouseUpEvent { position, ..Default::default() });
    (window.find("slide-region").bounds(), release)
}

#[gpui_kit::test]
fn a_slide_drag_survives_a_job_but_not_a_page_turn(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (mut driver, _) = open(dir.path(), cx);
    driver.act(|window, cx| go(reader_page(2), window, cx));
    driver.until("the second page", |window, _| window.try_find("generate-page"));

    // There is no earlier selection for the assistant to clear.
    let (_, release) = driver.act(begin_slide_drag);
    driver.act(|window, cx| {
        window.press("left", cx);
        window.dispatch_event(release, cx);
    });
    driver.until("the first page", |window, _| window.try_find("page-actions"));
    driver.act(|window, cx| {
        assert!(window.try_find("slide-region").is_none());
        assert_eq!(session::settings(cx).show_agent, Some(false));
        let slide = window.find("slide").bounds();
        window.drag(slide.center(), slide.origin, cx);
    });

    // Start a new selection over the old one, then let the job finish before releasing.
    driver.until("the assistant", |window, _| window.try_find("close"));
    let (preview, release) = driver.act(begin_slide_drag);
    refresh_without_note(&mut driver, dir.path());
    driver.act(|window, cx| {
        assert_eq!(window.find("slide-region").bounds(), preview);
        window.dispatch_event(release, cx);
        window.render_frame(cx);
        let selected = window.find("slide-region").bounds();
        assert_eq!(selected.origin, preview.origin);
        assert!(selected.size.width > preview.size.width);
    });
    driver.close();
}

#[gpui_kit::test]
fn a_slide_drag_ends_when_a_reload_leaves_no_slide(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (mut driver, _) = open(dir.path(), cx);
    let file = dir.path().join("courses/demo/generated/decks/ch1/slides.json");
    let slides = fs::read(&file).unwrap();
    driver.act(|window, cx| go(reader_page(1), window, cx));
    driver.until("the first page", |window, _| window.try_find("page-actions"));

    // A malformed slide fails the request. An empty deck offers conversion instead.
    for (contents, action) in [("[null]", "retry-deck"), ("[]", "convert")] {
        let (_, release) = driver.act(begin_slide_drag);
        fs::write(&file, contents).unwrap();
        finish_render(&mut driver);
        driver.until(action, |window, _| window.try_find(action));
        driver.act(|window, cx| {
            assert!(window.try_find("slide").is_none());
            window.dispatch_event(release, cx);
        });

        fs::write(&file, &slides).unwrap();
        if action == "retry-deck" {
            driver.click(action);
        } else {
            finish_render(&mut driver);
        }
        driver.until("the slide again", |window, _| window.try_find("slide"));
        assert!(driver.act(|window, _| window.try_find("slide-region").is_none()), "{action}");
        // A later mouse-up outside the slide must not send the old drag to the assistant.
        driver.click("筆記");
        driver.act(|window, cx| {
            assert!(window.try_find("slide-region").is_none());
            assert_eq!(session::settings(cx).show_agent, Some(false));
        });
    }
    driver.close();
}

#[gpui_kit::test]
fn the_slide_outline_matches_the_region_in_the_composer(cx: &mut TestAppContext) {
    use crate::accounts::accounts;
    use marginalia_client::{Account, Model};

    let dir = tempfile::tempdir().unwrap();
    let (mut driver, _) = open(dir.path(), cx);
    driver.act(|window, cx| go(reader_page(1), window, cx));
    driver.until("the generated note", |window, _| window.try_find("page-actions"));
    driver.until("the account check", |_, cx| accounts(cx).read(cx).list.as_ref().map(|_| ()));
    // Show the composer with a made-up account the server will reject.
    driver.act(|_, cx| {
        accounts(cx).update(cx, |list, cx| {
            list.list = Some(Ok(vec![Account {
                id: "reader-test-only".into(),
                logged_in: true,
                models: vec![Model { id: "fake".into(), label: "Demo".into() }],
                ..Default::default()
            }]));
            cx.notify();
        })
    });
    let select = |driver: &mut Driver| {
        driver.act(|window, cx| {
            let start = window.find("slide").bounds().center();
            window.drag(start, start + gpui_kit::point(px(60.), px(40.)), cx);
        });
        driver.until("a selected region", |window, _| window.try_find(("chip-region", 1usize)));
        driver.act(|window, _| window.find("slide-region").bounds())
    };
    let assert_cleared = |driver: &mut Driver| {
        driver.act(|window, cx| {
            window.render_frame(cx);
            assert!(window.try_find(("chip-region", 1usize)).is_none());
            assert!(window.try_find("slide-region").is_none());
        });
    };

    let outline = select(&mut driver);
    driver.act(|window, cx| {
        window.click("slide", cx);
        window.render_frame(cx);
        assert!(window.try_find(("chip-region", 1usize)).is_some());
        assert_eq!(window.find("slide-region").bounds(), outline);

        let start = window.find("slide").bounds().center();
        window.drag(start, start + gpui_kit::point(px(60.), px(1.)), cx);
        window.render_frame(cx);
        assert_eq!(window.find("slide-region").bounds(), outline);
    });
    driver.click(("chip-region", 1usize));
    assert_cleared(&mut driver);

    // A finished job reloads the current page without turning it.
    let outline = select(&mut driver);
    refresh_without_note(&mut driver, dir.path());
    driver.act(|window, _| {
        assert!(window.try_find(("chip-region", 1usize)).is_some());
        assert_eq!(window.find("slide-region").bounds(), outline);
    });
    driver.click("next");
    assert_cleared(&mut driver);

    select(&mut driver);
    driver.act(|window, cx| window.input("這是什麼", cx));
    driver.click("send");
    assert_cleared(&mut driver);
    driver.close();
}
