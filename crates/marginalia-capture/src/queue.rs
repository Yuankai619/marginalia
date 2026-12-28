//! The only copy of the writer outside the protected request headers. The backend's cursor
//! and the numbered files are the journal: a crash between PUT and unlink replays identical bytes.

use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
};

use anyhow::{Result, ensure};
use marginalia_client::{Client, Recording, RecordingState};
use tempfile::NamedTempFile;

fn key(value: &str) -> bool {
    value.len() == 32 && value.bytes().all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
}

fn private(path: &Path) -> io::Result<()> {
    let options = fs::DirBuilder::new();
    #[cfg(unix)]
    let options = {
        use std::os::unix::fs::DirBuilderExt;
        let mut options = options;
        options.mode(0o700);
        options
    };
    match options.create(path) {
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists && path.symlink_metadata()?.is_dir() => Ok(()),
        result => result,
    }
}

fn sync(path: &Path) -> io::Result<()> {
    #[cfg(unix)]
    fs::File::open(path)?.sync_all()?;
    #[cfg(not(unix))]
    let _ = path;
    Ok(())
}

fn store(folder: &Path, name: &str, data: &[u8]) -> io::Result<()> {
    let mut file = NamedTempFile::new_in(folder)?;
    file.write_all(data)?;
    file.as_file().sync_all()?;
    file.persist_noclobber(folder.join(name))?;
    sync(folder)
}

fn read(path: &Path) -> io::Result<Vec<u8>> {
    let metadata = path.symlink_metadata()?;
    if !metadata.is_file() || metadata.len() > 16 * 1024 * 1024 {
        return Err(io::Error::other("invalid recording part"));
    }
    fs::read(path)
}

#[derive(Clone)]
pub struct Queue(PathBuf);

#[derive(Clone)]
pub struct Pending {
    pub id: String,
    pub has_writer: bool,
    pub parts: usize,
}

impl Queue {
    /// The private directory for one courses folder.
    pub fn new(directory: &Path) -> Self {
        Self(directory.to_owned())
    }

    fn folder(&self, id: &str) -> io::Result<PathBuf> {
        if !key(id) || !self.0.symlink_metadata()?.is_dir() {
            return Err(io::Error::other("invalid recording folder"));
        }
        let folder = self.0.join(id);
        if !folder.symlink_metadata()?.is_dir() {
            return Err(io::Error::other("invalid pending capture"));
        }
        Ok(folder)
    }

    pub(crate) fn create(&self, id: &str, writer: &str) -> Result<()> {
        ensure!(key(id) && key(writer), "invalid recording identifiers");
        private(&self.0)?;
        let folder = self.0.join(id);
        private(&folder)?;
        store(&folder, "writer", writer.as_bytes())?;
        sync(&self.0)?;
        Ok(())
    }

    fn writer(&self, id: &str) -> Option<String> {
        let secret = String::from_utf8(read(&self.folder(id).ok()?.join("writer")).ok()?).ok()?;
        key(&secret).then_some(secret)
    }

    pub(crate) fn save(&self, id: &str, index: u64, bytes: &[u8]) -> io::Result<()> {
        store(&self.folder(id)?, &index.to_string(), bytes)
    }

    fn indices(&self, id: &str) -> io::Result<Vec<u64>> {
        let mut parts = Vec::new();
        for item in fs::read_dir(self.folder(id)?)? {
            let name = item?.file_name();
            if let Some(n) = name.to_str().and_then(|s| s.parse::<u64>().ok()) {
                parts.push(n);
            }
        }
        parts.sort_unstable();
        Ok(parts)
    }

    pub fn pending(&self) -> io::Result<Vec<Pending>> {
        let mut pending = Vec::new();
        if !self.0.try_exists()? {
            return Ok(pending);
        }
        if !self.0.symlink_metadata()?.is_dir() {
            return Err(io::Error::other("invalid recording queue"));
        }
        for item in fs::read_dir(&self.0)? {
            let item = item?;
            let id = item.file_name().to_string_lossy().to_string();
            if key(&id) && item.file_type()?.is_dir() {
                pending.push(Pending { parts: self.indices(&id)?.len(), has_writer: self.writer(&id).is_some(), id });
            }
        }
        Ok(pending)
    }

    pub fn export(&self, id: &str, directory: &Path) -> Result<PathBuf> {
        let parts = self.indices(id)?;
        ensure!(!parts.is_empty(), "no pending parts");
        let folder = self.folder(id)?;
        let path = directory.join(format!("rec-{}-from-{}.part", id, parts[0]));
        let mut out = NamedTempFile::new_in(directory)?;
        for index in parts {
            out.write_all(&read(&folder.join(index.to_string()))?)?;
        }
        out.as_file().sync_all()?;
        out.persist_noclobber(&path)?;
        Ok(path)
    }

    pub fn clear(&self, id: &str) -> io::Result<()> {
        match self.folder(id) {
            Ok(folder) => fs::remove_dir_all(folder),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(e),
        }
    }

    pub(crate) async fn send(&self, client: &Client, id: &str, n: u64, writer: Option<&str>) -> Result<()> {
        let path = self.folder(id)?.join(n.to_string());
        let receipt = client.put_chunk(id, n, read(&path)?, writer).await?;
        ensure!(receipt.next_chunk > n, "missing chunk acknowledgement");
        fs::remove_file(path)?;
        Ok(())
    }

    /// Force applies only to the prefix held by the server. A protected tail without its
    /// writer stays on disk even after the user has finalized that prefix.
    pub async fn recover(&self, client: &Client, id: &str, force: bool) -> Result<Recording> {
        let rec = client.recording(id).await?;
        ensure!(rec.state == RecordingState::Recording, "capture is no longer open");
        let writer = self.writer(id);
        let mut count = rec.next_chunk;
        let preserve = rec.protected && force;
        if !preserve {
            ensure!(writer.is_some() || !rec.protected, "missing recording writer");
            let indices = match self.indices(id) {
                Err(e) if e.kind() == io::ErrorKind::NotFound => Vec::new(),
                other => other?,
            };
            for n in indices {
                ensure!(n <= count, "missing recording chunk");
                self.send(client, id, n, writer.as_deref()).await?;
                count = count.max(n + 1);
            }
        }
        ensure!(count != 0, "empty recording");
        let result = client.finish_recording(id, count, writer.as_deref(), force).await?;
        if !preserve {
            self.clear(id)?;
        }
        Ok(result)
    }

    pub async fn discard(&self, client: &Client, id: &str, force: bool) -> Result<()> {
        client.remove_recording(id, true, self.writer(id).as_deref(), force).await?;
        self.clear(id)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "0102030405060708090a0b0c0d0e0f10";
    const SECRET: &str = "12341234123412341234123412341234";

    // A loopback fixture, including the case where the backend accepted a PUT just
    // before the app closed. The writer must never end up in a URL or in a forced request.
    const OPEN: &str = r#"{"id":"0102030405060708090a0b0c0d0e0f10","course":"os","title":"Class",
        "kind":"video","format":"mp4","createdAt":"2026-01-01","state":"recording",
        "protected":true,"active":false,"nextChunk":1,"bytes":5}"#;

    fn serve(steps: Vec<(&'static str, &'static str, &'static str, bool)>) -> (Client, std::thread::JoinHandle<()>) {
        use std::io::{BufRead, BufReader, Read};

        let http = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let client = Client::new(http.local_addr().unwrap().port(), "test");
        let server = std::thread::spawn(move || {
            for (route, payload, reply, writer) in steps {
                let (mut stream, _) = http.accept().unwrap();
                let mut reader = BufReader::new(&stream);
                let mut start = String::new();
                reader.read_line(&mut start).unwrap();
                assert!(start.contains(route));
                assert!(!start.contains(SECRET));
                let mut len = 0;
                let mut found = false;
                for line in reader.by_ref().lines() {
                    let line = line.unwrap().to_lowercase();
                    if line.is_empty() {
                        break;
                    }
                    if let Some(value) = line.strip_prefix("content-length: ") {
                        len = value.parse().unwrap();
                    }
                    found |= line == format!("x-recording-writer: {SECRET}");
                }
                assert_eq!(found, writer);
                let mut bytes = vec![0; len];
                reader.read_exact(&mut bytes).unwrap();
                assert_eq!(bytes, payload.as_bytes());
                let status = if reply.is_empty() { "409 Conflict" } else { "200 OK" };
                write!(
                    stream,
                    "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}",
                    reply.len()
                )
                .unwrap();
            }
        });
        (client, server)
    }

    #[tokio::test]
    async fn replay_acknowledged_part_then_finish_only_after_tail() {
        let data = tempfile::tempdir().unwrap();
        let queue = Queue::new(&data.path().join("recordings"));
        queue.create(ID, SECRET).unwrap();
        queue.save(ID, 0, b"start").unwrap();
        queue.save(ID, 1, b"tail").unwrap();
        let (client, server) = serve(vec![
            ("GET /api/recordings/", "", OPEN, false),
            ("/chunks/0 ", "start", r#"{"nextChunk":1}"#, true),
            ("/chunks/1 ", "tail", r#"{"nextChunk":2}"#, true),
            ("/finish?force=false ", r#"{"chunks":2}"#, OPEN, true),
        ]);
        queue.recover(&client, ID, false).await.unwrap();
        server.join().unwrap();
        assert!(queue.pending().unwrap().is_empty());
    }

    #[tokio::test]
    async fn conflict_and_writerless_finish_both_preserve_local_media() {
        let data = tempfile::tempdir().unwrap();
        let queue = Queue::new(&data.path().join("recordings"));
        queue.create(ID, SECRET).unwrap();
        queue.save(ID, 1, b"tail").unwrap();
        let (client, server) = serve(vec![
            ("GET /api/recordings/", "", OPEN, false),
            ("/chunks/1 ", "tail", "", true),
            ("GET /api/recordings/", "", OPEN, false),
            ("/finish?force=true ", r#"{"chunks":1}"#, OPEN, false),
        ]);
        assert!(queue.recover(&client, ID, false).await.is_err());
        fs::remove_file(queue.folder(ID).unwrap().join("writer")).unwrap();
        queue.recover(&client, ID, true).await.unwrap();
        server.join().unwrap();
        assert_eq!(fs::read(queue.export(ID, data.path()).unwrap()).unwrap(), b"tail");
    }

    #[test]
    fn reopen_keeps_order_and_export_excludes_the_writer() {
        let data = tempfile::tempdir().unwrap();
        let q = Queue::new(&data.path().join("recordings"));
        q.create(ID, SECRET).unwrap();
        q.save(ID, 10, b"later").unwrap();
        q.save(ID, 9, b"first").unwrap();
        assert!(q.save(ID, 9, b"duplicate").is_err());
        let q = Queue::new(&data.path().join("recordings"));
        let pending = q.pending().unwrap();
        assert_eq!(pending[0].parts, 2);
        assert!(pending[0].has_writer);
        let path = q.export(ID, data.path()).unwrap();
        assert_eq!(fs::read(path).unwrap(), b"firstlater");
        assert!(q.export(ID, data.path()).is_err());
        q.clear(ID).unwrap();
        assert!(q.pending().unwrap().is_empty());
    }

    #[test]
    fn missing_writer_does_not_hide_local_bytes() {
        let data = tempfile::tempdir().unwrap();
        let q = Queue::new(&data.path().join("recordings"));
        q.create(ID, SECRET).unwrap();
        q.save(ID, 1, b"tail").unwrap();
        fs::remove_file(q.folder(ID).unwrap().join("writer")).unwrap();
        assert!(!q.pending().unwrap()[0].has_writer);
        assert_eq!(fs::read(q.export(ID, data.path()).unwrap()).unwrap(), b"tail");
        assert!(q.clear("../").is_err());
    }
}
