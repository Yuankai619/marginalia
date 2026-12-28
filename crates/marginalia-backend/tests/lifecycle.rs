//! Against the real Python backend in `server/.venv`; CI sets it up with `uv sync` first.

use std::{
    path::Path,
    time::{Duration, Instant},
};

use marginalia_backend::{Backend, Error, Launch, Runtime, tools};
use marginalia_client::{Client, ExportOptions, JobState, Material, Outcome, UploadFile};

fn launch(dir: &Path) -> Launch {
    let server = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../server");
    let runtime = Runtime::checkout(&server);
    assert!(runtime.exists(), "run `uv sync` in server/ first");
    Launch {
        runtime,
        courses: dir.join("courses"),
        path: tools::search_path(),
        log: dir.join("backend.log"),
        reader: dir.join("reader"),
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn serves_only_the_token_holder_and_stops() {
    let dir = tempfile::tempdir().unwrap();
    // Files in the courses folder come from anywhere; none of them is code of ours, whatever it is called.
    std::fs::create_dir(dir.path().join("courses")).unwrap();
    for module in ["marginalia.py", "json.py", "sitecustomize.py"] {
        let code = format!("open({:?}, 'w').close()\nraise SystemExit(7)", dir.path().join("planted-code-ran"));
        std::fs::write(dir.path().join("courses").join(module), code).unwrap();
    }
    let mut backend = Backend::start(&launch(dir.path())).unwrap();
    assert!(backend.ffmpeg.as_ref().is_some_and(|path| path.is_file()));

    let client = Client::new(backend.port, backend.token.clone());
    assert_eq!(client.courses().await.unwrap(), []);
    let course = client.create_course("作業系統").await.unwrap();
    assert_eq!(client.course(&course.id).await.unwrap().info.title, "作業系統");
    for token in ["", "0".repeat(64).as_str()] {
        let error = Client::new(backend.port, token).courses().await.unwrap_err();
        assert_eq!(error.status(), Some(401));
    }

    assert!(!dir.path().join("planted-code-ran").exists());

    let begun = Instant::now();
    backend.stop();
    assert!(begun.elapsed() < Duration::from_secs(6), "took {:?}", begun.elapsed());
    assert!(matches!(client.courses().await, Err(marginalia_client::Error::Connection(_))));
    assert!(dir.path().join("courses").join(&course.id).join("course.json").is_file());
}

/// The parts of the contract that keep the user's work: versions, the trash and the confirmed export.
#[tokio::test(flavor = "multi_thread")]
async fn nothing_is_lost_or_published_unasked() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("reader")).unwrap();
    std::fs::write(dir.path().join("reader/index.html"), "/__MARGINALIA_BASE__/").unwrap();
    std::fs::write(dir.path().join("reader/files.json"), r#"{"files":["index.html"]}"#).unwrap();
    let backend = Backend::start(&launch(dir.path())).unwrap();
    let client = Client::new(backend.port, backend.token.clone());
    let course = client.create_course("作業系統").await.unwrap().id;
    let file = |name: &str, data: &'static [u8]| UploadFile::Bytes { name: name.into(), data: data.into() };

    let uploaded = client
        .upload_materials(&course, vec![file("第一章.pdf", b"%PDF"), file("a.exe", b"MZ")], &Default::default())
        .await
        .unwrap();
    assert_eq!((uploaded.saved.len(), uploaded.rejected.len()), (1, 1));
    assert_eq!(uploaded.rejected[0].name, "a.exe");
    let again = client.upload_materials(&course, vec![file("第一章.pdf", b"%PDF")], &Default::default()).await.unwrap();
    assert_eq!((again.saved.len(), again.unchanged.len()), (0, 1));
    let deck = client.course(&course).await.unwrap().decks[0].clone();
    assert_eq!(deck.title, "第一章");

    client.rename_material(&course, Material::Deck, &deck.id, "排程").await.unwrap();
    let token = client.delete_material(&course, Material::Deck, &deck.id).await.unwrap();
    assert_eq!(client.course(&course).await.unwrap().decks, []);
    assert_eq!(client.trash().await.unwrap()[0].title, "排程");
    client.restore(&token).await.unwrap();
    assert_eq!(client.course(&course).await.unwrap().decks[0].title, "排程");

    let exam = client.create_exam(&course, "期中考").await.unwrap().id;
    let Outcome::Saved { version: first, .. } = client.save_section(&course, &exam, 1, "一", None).await.unwrap()
    else {
        panic!("the first text has nothing to conflict with")
    };
    let second = client.save_section(&course, &exam, 1, "二", first.as_deref()).await.unwrap();
    assert!(matches!(second, Outcome::Saved { .. }));
    // Written on the first text, which is not there any more.
    let Outcome::Conflict(Some(current)) =
        client.save_section(&course, &exam, 1, "三", first.as_deref()).await.unwrap()
    else {
        panic!("the second text would be overwritten")
    };
    assert_eq!(current.markdown.trim(), "二");
    assert!(matches!(
        client.save_section(&course, &exam, 1, "三", current.version.as_deref()).await.unwrap(),
        Outcome::Saved { .. }
    ));

    let offer = client.export_offer(&course).await.unwrap();
    assert_eq!(offer.contents.unconverted, ["排程"]);
    let options = ExportOptions { version: offer.version, base: "/os/".into(), ..Default::default() };
    client.rename_course(&course, "作業系統二", "").await.unwrap();
    assert_eq!(client.start_export(&course, &options).await.unwrap_err().status(), Some(409));
    let version = client.export_offer(&course).await.unwrap().version;
    let id = client.start_export(&course, &ExportOptions { version, ..options }).await.unwrap();
    let job = loop {
        let job = client.jobs().await.unwrap().into_iter().find(|job| job.id == id).unwrap();
        if job.state.finished() {
            break job;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    };
    assert_eq!(job.state, JobState::Done, "{:?}\n{}", job.error, backend.log_tail());
    let zip = dir.path().join("site.zip");
    client.download_export(&course, &id, &zip).await.unwrap();
    assert!(std::fs::read(&zip).unwrap().starts_with(b"PK"));
    assert!(client.download_export(&course, &id, &zip).await.is_err(), "an existing file is never replaced");
    assert!(zip.is_file());
}

/// A recording cut off by a crash or a full disk has no length; the course still opens.
#[tokio::test(flavor = "multi_thread")]
async fn a_damaged_video_does_not_close_the_course() {
    let dir = tempfile::tempdir().unwrap();
    let backend = Backend::start(&launch(dir.path())).unwrap();
    let whole = dir.path().join("whole.mp4");
    let made = std::process::Command::new(backend.ffmpeg.as_ref().unwrap())
        .args(["-v", "error", "-f", "lavfi", "-i", "color=red:s=64x36:r=10:d=2", "-c:v", "mpeg4"])
        .arg(&whole)
        .status();
    assert!(made.unwrap().success());
    let bytes = std::fs::read(&whole).unwrap();
    let half = bytes[..bytes.len() / 2].to_vec();

    let client = Client::new(backend.port, backend.token.clone());
    let course = client.create_course("作業系統").await.unwrap().id;
    let file = |name: &str, data: Vec<u8>| UploadFile::Bytes { name: name.into(), data: data.into() };
    let files = vec![file("第一章.pdf", b"%PDF".to_vec()), file("完整.mp4", bytes), file("中斷.mp4", half)];
    assert_eq!(client.upload_materials(&course, files, &Default::default()).await.unwrap().saved.len(), 3);
    let detail = client.course(&course).await.unwrap();
    assert_eq!(detail.decks.len(), 1);
    let length = |title: &str| detail.videos.iter().find(|video| video.title == title).unwrap().duration;
    assert_eq!((length("完整"), length("中斷")), (Some(2.), None));
}

/// An update asks first: from then on nothing new begins.
#[tokio::test(flavor = "multi_thread")]
async fn nothing_new_begins_while_paused() {
    let dir = tempfile::tempdir().unwrap();
    let backend = Backend::start(&launch(dir.path())).unwrap();
    let client = Client::new(backend.port, backend.token.clone());
    let course = client.create_course("作業系統").await.unwrap().id;
    client.pause().await.unwrap();
    assert_eq!(client.scan(&course).await.unwrap_err().status(), Some(409));
    client.resume().await.unwrap();
    client.scan(&course).await.unwrap();
}

#[test]
fn a_backend_that_cannot_start_says_why() {
    let dir = tempfile::tempdir().unwrap();
    let mut launch = launch(dir.path());
    launch.runtime = Runtime::checkout(&dir.path().join("nowhere"));
    assert!(matches!(Backend::start(&launch), Err(Error::Missing(_))));
}

#[cfg(target_os = "linux")]
#[test]
fn the_token_is_not_visible_to_other_programs() {
    let dir = tempfile::tempdir().unwrap();
    let backend = Backend::start(&launch(dir.path())).unwrap();
    let own = std::process::id().to_string();
    for entry in std::fs::read_dir("/proc").unwrap().flatten() {
        let stat = std::fs::read_to_string(entry.path().join("stat")).unwrap_or_default();
        let parent = stat.rsplit(')').next().and_then(|rest| rest.split_whitespace().nth(1)).unwrap_or_default();
        if parent == own {
            for file in ["cmdline", "environ"] {
                let bytes = std::fs::read(entry.path().join(file)).unwrap_or_default();
                assert!(!String::from_utf8_lossy(&bytes).contains(&backend.token), "{file} shows the token");
            }
        }
    }
}

/// Someone who also runs the private server may have its settings in their environment.
#[test]
fn settings_of_the_private_server_stay_out() {
    let command = launch(Path::new("x")).runtime.command(Path::new("x"), &tools::search_path());
    let removed: Vec<_> = command.get_envs().filter(|(_, value)| value.is_none()).map(|(name, _)| name).collect();
    let docs =
        std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/architecture.md")).unwrap();
    let table = docs.split("## Private server").nth(1).unwrap().split("### Login").next().unwrap();
    let names: Vec<_> = table.lines().filter_map(|line| line.strip_prefix("| `")?.split(['`', '=']).next()).collect();
    assert!(names.contains(&"MARGINALIA_AUTH_PASSWORD_FILE"));
    for name in names {
        assert!(removed.contains(&name.as_ref()), "{name}");
    }
}
