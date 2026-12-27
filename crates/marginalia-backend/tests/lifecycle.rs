//! Against the real Python backend in `server/.venv`; CI sets it up with `uv sync` first.

use std::{
    path::Path,
    time::{Duration, Instant},
};

use marginalia_backend::{Backend, Error, Launch, Runtime, tools};
use marginalia_client::Client;

fn launch(dir: &Path) -> Launch {
    let server = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../server");
    let runtime = Runtime::checkout(&server);
    assert!(runtime.exists(), "run `uv sync` in server/ first");
    Launch { runtime, courses: dir.join("courses"), path: tools::search_path(), log: dir.join("backend.log") }
}

#[tokio::test(flavor = "multi_thread")]
async fn serves_only_the_token_holder_and_stops() {
    let dir = tempfile::tempdir().unwrap();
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

    let begun = Instant::now();
    backend.stop();
    assert!(begun.elapsed() < Duration::from_secs(6), "took {:?}", begun.elapsed());
    assert!(matches!(client.courses().await, Err(marginalia_client::Error::Connection(_))));
    assert!(dir.path().join("courses").join(&course.id).join("course.json").is_file());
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
