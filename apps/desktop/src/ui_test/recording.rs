use super::*;
use serde_json::{Value, json};

/// Build only the public-facing result. There is no usable media in this fixture, so
/// the name can only persist if reopening the editor did not send an enrollment.
#[gpui_kit::test]
fn cancelling_an_edit_forgets_voiceprint_consent(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (mut driver, _) = open(dir.path(), cx);
    let recording = dir.path().join("courses/.recordings").join("b".repeat(32));
    fs::create_dir_all(&recording).unwrap();
    let session = json!({
        "id": "b".repeat(32), "title": "合成錄製", "course": "demo", "kind": "audio", "format": "mp4",
        "createdAt": "2026-01-01T00:00:00+08:00", "nextChunk": 1, "bytes": 1, "job": null, "video": null,
        "mediaUrl": null, "state": "ready",
    });
    fs::write(recording.join("session.json"), session.to_string()).unwrap();
    let result = json!({
        "speakers": [{"id": "s1", "name": "說話者 1", "role": "", "roleInferred": false,
                       "match": "unknown", "voiceprint": null}],
        "ranges": {"s1": []}, "segments": [],
    });
    let path = recording.join("result.json");
    fs::write(&path, result.to_string()).unwrap();
    driver.act(|window, cx| go(Route::Recording(None), window, cx));
    driver.until("the recording", |window, _| window.try_find(("report", 0usize)));
    driver.act(|window, cx| window.click(("report", 0usize), cx));
    driver.until("the speaker", |window, _| window.try_find(("edit-speaker", 0usize)));
    driver.act(|window, cx| window.click(("edit-speaker", 0usize), cx));
    driver.until("the checkbox", |window, _| window.try_find("enroll"));
    driver.act(|window, cx| window.click("enroll", cx));
    driver.act(|window, cx| window.click("cancel-edit", cx));
    driver.until("cancelled", |window, _| window.try_find("enroll").is_none().then_some(()));
    check_shortcut(&mut driver);
    driver.act(|window, cx| window.click(("edit-speaker", 0usize), cx));
    driver.until("the name", |window, _| window.try_find("speaker-name"));
    driver.act(|window, cx| {
        window.click("speaker-name", cx);
        window.press("secondary-a", cx);
        window.input("Ada", cx);
    });
    driver.act(|window, cx| window.click("save-speaker", cx));
    driver.until("the correction without enrollment", |_, _| {
        let data: Value = serde_json::from_slice(&fs::read(&path).ok()?).ok()?;
        let speaker = &data["speakers"][0];
        (speaker["name"] == "Ada" && speaker["voiceprint"].is_null()).then_some(())
    });
    driver.until("the editor closed", |window, _| window.try_find("save-speaker").is_none().then_some(()));
    check_shortcut(&mut driver);
    driver.close();
}

/// A recording of the made-up course that was worked on.
fn finished(courses: &Path, letter: &str, title: &str) -> String {
    let id = letter.repeat(32);
    let video = format!("rec-{id}");
    let source = format!("materials/{video}.m4a");
    let folder = courses.join(".recordings").join(&id);
    fs::create_dir_all(&folder).unwrap();
    let session = json!({
        "id": id, "title": title, "course": "demo", "kind": "audio", "format": "mp4",
        "createdAt": "2026-01-01T00:00:00+08:00", "nextChunk": 1, "bytes": 1, "job": null, "video": video,
        "mediaUrl": null, "state": "ready",
    });
    fs::write(folder.join("session.json"), session.to_string()).unwrap();
    let result = json!({
        "speakers": [], "ranges": {},
        "segments": [{"start": 0.0, "end": 1.0, "text": "合成的一句話", "speaker": null, "uncertain": "overlap"}],
    });
    fs::write(folder.join("result.json"), result.to_string()).unwrap();
    // Its file and transcript in the course.
    let made = courses.join("demo/generated/videos").join(&video);
    fs::create_dir_all(&made).unwrap();
    let file = courses.join("demo").join(&source);
    fs::write(&file, "video").unwrap();
    let time = fs::metadata(&file).unwrap().modified().unwrap().duration_since(std::time::UNIX_EPOCH).unwrap();
    let transcript = json!({
        "segments": [{"start": 0, "end": 1, "text": "一句話"}],
        "sourceFingerprint": {"source": source, "size": 5, "mtimeNs": time.as_nanos() as u64},
    });
    fs::write(made.join("transcript.json"), transcript.to_string()).unwrap();
    let list = courses.join("demo/generated/manifest.json");
    let mut manifest: Value = serde_json::from_slice(&fs::read(&list).unwrap()).unwrap();
    let entry = json!({"id": video, "title": title, "date": "2026-01-01", "duration": 1, "source": source});
    manifest["videos"].as_array_mut().unwrap().push(entry);
    fs::write(list, manifest.to_string()).unwrap();
    id
}

#[gpui_kit::test]
fn a_result_leads_to_its_course_and_back(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (mut driver, shell) = open(dir.path(), cx);
    let id = finished(&dir.path().join("courses"), "c", "第一次錄製");
    driver.act(|window, cx| go(Route::Result(id.clone()), window, cx));
    driver.click("go-to-course");
    driver.until("the course", |window, _| window.try_find("deck-ch1"));
    driver.click("back");
    driver.until("the result again", |window, _| window.try_find("go-to-course"));

    // The course is renamed in the same form.
    driver.click("move");
    driver.until("the form", |window, _| window.try_find("course-name"));
    driver.act(|window, cx| {
        window.click("course-name", cx);
        window.press("secondary-a", cx);
        window.input("作業系統", cx);
        window.press("enter", cx);
    });
    driver.until("the form closed", |window, _| window.try_find("apply-move").is_none().then_some(()));
    let course = fs::read_to_string(dir.path().join("courses/demo/course.json")).unwrap();
    assert!(course.contains("作業系統"), "{course}");

    // The name is ready to be typed over, and Escape leaves the form.
    driver.click("move");
    driver.until("the form again", |window, _| window.try_find("course-name"));
    driver.act(|window, cx| window.press("escape", cx));
    driver.until("the form left", |window, _| window.try_find("apply-move").is_none().then_some(()));

    // A result that is not there says so, and can be asked for again.
    driver.act(|window, cx| go(Route::Result("d".repeat(32)), window, cx));
    driver.until("the reason", |window, _| window.try_find("retry-result"));
    finished(&dir.path().join("courses"), "d", "後來才有");
    driver.click("retry-result");
    driver.until("the result", |window, _| window.try_find("move"));
    let _ = shell;
    driver.close();
}

fn check_shortcut(driver: &mut Driver<'_>) {
    let before = driver.act(|_, cx| crate::theme::tokens(cx).dark);
    driver.act(|window, cx| window.press("secondary-shift-d", cx));
    driver.act(|_, cx| assert_ne!(crate::theme::tokens(cx).dark, before, "the main window lost keyboard focus"));
}

#[gpui_kit::test]
fn an_update_recovers_the_local_tail_even_before_the_first_put(cx: &mut TestAppContext) {
    use crate::{pages::recording::queue_path, session::client};
    use marginalia_client::RecordingState;

    let dir = tempfile::tempdir().unwrap();
    let (mut driver, shell) = open(dir.path(), cx);
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let (client, queue) = driver.act(|_, cx| (client(cx).unwrap(), queue_path(cx)));
    let writer = "1234567890abcdef1234567890abcdef";
    let record = runtime.block_on(client.begin_recording(Some("demo"), "測試", false, writer)).unwrap();
    let local = queue.join(&record.id);
    fs::create_dir_all(&local).unwrap();
    fs::write(local.join("writer"), writer).unwrap();
    // Only exercise durable delivery and finish. This cannot decode or start a model.
    fs::write(local.join("0"), b"fixture").unwrap();

    driver.act(|window, cx| shell.update(cx, |shell, cx| shell.restart_to_update(window, cx)));
    driver.click(("keep-recording", 0usize));
    driver.until("the upload and finish", |window, _| window.try_find("update-now"));
    assert!(!local.exists());
    let stored = runtime.block_on(client.recording(&record.id)).unwrap();
    assert_eq!(stored.next_chunk, 1);
    assert_ne!(stored.state, RecordingState::Recording);
    driver.close();
}

#[gpui_kit::test]
fn a_failed_recording_offers_its_file_but_a_foreign_writer_cannot_be_interrupted(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (mut driver, shell) = open(dir.path(), cx);
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let client = driver.act(|_, cx| crate::session::client(cx).unwrap());
    let other = runtime
        .block_on(client.begin_recording(Some("demo"), "另一台", false, "0123456789abcdef0123456789abcdef"))
        .unwrap();
    let id = "a".repeat(32);
    let folder = dir.path().join("courses/.recordings").join(&id);
    fs::create_dir_all(&folder).unwrap();
    let session = json!({
        "id": id, "title": "未完成", "course": "demo", "kind": "audio", "format": "mp4",
        "createdAt": "2026-01-01T00:00:00+08:00", "nextChunk": 1, "bytes": 1, "job": null, "video": null,
        "mediaUrl": "/files/demo/materials/source.m4a", "state": "failed",
    });
    fs::write(folder.join("session.json"), session.to_string()).unwrap();
    driver.act(|window, cx| go(Route::Recording(None), window, cx));
    driver.until("the failure", |window, _| window.try_find(("report", 1usize)));
    driver.act(|window, _| {
        assert!(window.try_find(("recover", 0usize)).is_none());
        assert!(window.try_find(("delete-recording", 0usize)).is_none());
    });
    driver.click(("report", 1usize));
    driver.until("what can be done", |window, _| window.try_find("process-again"));
    driver.act(|window, _| {
        assert!(window.try_find("download-failed").is_some());
        assert!(window.try_find("move").is_none(), "there is no result to move yet");
    });
    driver.act(|window, cx| shell.update(cx, |shell, cx| shell.restart_to_update(window, cx)));
    driver.until("blocked", |window, _| window.try_find("update-later"));
    driver.act(|window, _| {
        assert!(window.try_find(("keep-recording", 0usize)).is_none());
        assert!(window.try_find(("discard-recording", 0usize)).is_none());
    });
    assert!(runtime.block_on(client.recording(&other.id)).unwrap().active);
    driver.close();
}

/// Opt in only with a private PulseAudio daemon providing a synthetic default source.
/// Use an empty local model folder for this test, which does not exercise transcription.
#[cfg(target_os = "linux")]
#[gpui_kit::test]
#[ignore = "requires an isolated PulseAudio fixture"]
fn an_active_recording_blocks_update_and_switching_folders(cx: &mut TestAppContext) {
    use crate::session::{session, settings};
    let server = std::env::var("MARGINALIA_TEST_PULSE").expect("point to an isolated audio socket");
    assert!(server.starts_with("unix:/"));
    assert_eq!(std::env::var("PULSE_SERVER").unwrap(), server);
    assert!(std::env::var_os("MARGINALIA_COURSES").is_none());
    let dir = tempfile::tempdir().unwrap();
    let (mut driver, shell) = open(dir.path(), cx);
    driver.act(|window, cx| go(Route::Recording(Some("demo".into())), window, cx));
    driver.click("probe");
    driver.until("live input", |window, cx| {
        if window.try_find("start-recording").is_some() {
            window.click("start-recording", cx);
        }
        window.try_find("stop-recording")
    });
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    let chunks = |cx: &mut App| {
        let client = crate::session::client(cx).unwrap();
        runtime.block_on(client.recordings()).unwrap().items[0].next_chunk
    };
    driver.until("first acknowledgement", |_, cx| (chunks(cx) > 0).then_some(()));
    driver.act(|window, cx| {
        assert!(session(cx).read(cx).busy().is_some());
        shell.update(cx, |shell, cx| shell.restart_to_update(window, cx));
    });
    driver.until("refused update", |window, cx| (!window.notifications(cx).is_empty()).then_some(()));
    driver.act(|window, cx| {
        crate::pages::settings::use_courses(Some(dir.path().join("other")), window, cx);
        assert_eq!(settings(cx).courses, Some(dir.path().join("courses")));
    });
    driver.until("refused switch", |window, cx| (window.notifications(cx).len() >= 2).then_some(()));
    driver.until("still uploading", |_, cx| (chunks(cx) >= 3).then_some(()));
    driver.click("stop-recording");
    // What was recorded is shown next.
    driver.until("saved", |window, _| window.try_find("go-to-course"));
    driver.close();
}
