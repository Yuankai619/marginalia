//! Saving an export against a server that stops halfway: whatever else is in the folder is none of our business.

use std::{path::Path, time::Duration};

use marginalia_client::{Client, Error};
use tokio::{
    io::{AsyncReadExt as _, AsyncWriteExt as _},
    net::{TcpListener, TcpStream},
};

/// Announces ten bytes, sends five, and hands over the connection.
async fn half_sent(listener: &TcpListener) -> TcpStream {
    let (mut stream, _) = listener.accept().await.unwrap();
    let mut request = [0; 4096];
    assert!(stream.read(&mut request).await.unwrap() > 0);
    stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 10\r\n\r\n12345").await.unwrap();
    stream
}

fn names(folder: &Path) -> Vec<String> {
    let entries = std::fs::read_dir(folder).unwrap();
    entries.map(|entry| entry.unwrap().file_name().into_string().unwrap()).collect()
}

/// Until the first bytes are in a file of ours.
async fn begun(folder: &Path) {
    while names(folder).is_empty() {
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}

async fn client() -> (TcpListener, Client) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    (listener, Client::new(port, "token"))
}

#[tokio::test(flavor = "multi_thread")]
async fn another_file_that_appears_meanwhile_stays() {
    for completes in [false, true] {
        let (listener, client) = client().await;
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("site.zip");
        let server = async {
            let mut stream = half_sent(&listener).await;
            begun(dir.path()).await;
            // The name was free when the download began. Someone saves their own file, or replaces ours.
            let _ = std::fs::remove_file(&file);
            std::fs::write(&file, "someone else's").unwrap();
            if completes {
                stream.write_all(b"67890").await.unwrap();
            }
        };
        let (result, ()) = tokio::join!(client.download_export("os", "job", &file), server);
        assert!(matches!(result, Err(Error::Write { .. } | Error::Connection(_))), "{result:?}");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "someone else's");
        assert_eq!(names(dir.path()), ["site.zip"]);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_cancelled_download_leaves_nothing() {
    let (listener, client) = client().await;
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("site.zip");
    let download = tokio::spawn({
        let file = file.clone();
        async move { client.download_export("os", "job", &file).await }
    });
    let _stream = half_sent(&listener).await;
    begun(dir.path()).await;
    assert!(!file.exists(), "half a ZIP has no business under the chosen name");
    download.abort();
    assert!(download.await.unwrap_err().is_cancelled());
    assert_eq!(names(dir.path()), Vec::<String>::new());
}
