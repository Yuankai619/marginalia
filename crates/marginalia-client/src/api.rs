use std::{path::PathBuf, time::Duration};

use bytes::Bytes;
use futures_util::StreamExt as _;
use reqwest::{
    Method, RequestBuilder, Response, StatusCode,
    multipart::{Form, Part},
};
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::{Value, json};

use crate::{FrameParser, types::*};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// The backend answered with an error; `detail` is its own zh-TW message.
    #[error("{detail}")]
    Status { status: u16, detail: String },
    #[error("無法連上本機後端")]
    Connection(#[source] reqwest::Error),
    #[error("本機後端傳回看不懂的資料")]
    Decode(String),
    #[error("讀不到檔案 {name}")]
    File {
        name: String,
        #[source]
        source: std::io::Error,
    },
    /// The chat stream ended without a `done` or `error` event.
    #[error("和助教的連線中斷了，回覆可能不完整")]
    Interrupted,
}

impl Error {
    pub fn status(&self) -> Option<u16> {
        match self {
            Self::Status { status, .. } => Some(*status),
            _ => None,
        }
    }
}

pub type Result<T> = std::result::Result<T, Error>;

/// A file to upload: from disk (streamed) or already in memory (pasted images).
#[derive(Clone, Debug)]
pub enum UploadFile {
    Path(PathBuf),
    Bytes { name: String, data: Bytes },
}

impl UploadFile {
    pub fn name(&self) -> String {
        match self {
            Self::Path(path) => path.file_name().map_or_else(|| "upload".into(), |n| n.to_string_lossy().into_owned()),
            Self::Bytes { name, .. } => name.clone(),
        }
    }

    async fn part(self) -> Result<Part> {
        let name = self.name();
        let part = match self {
            Self::Bytes { data, .. } => Part::stream_with_length(data.clone(), data.len() as u64),
            Self::Path(path) => {
                let wrap = |source| Error::File { name: name.clone(), source };
                let file = tokio::fs::File::open(&path).await.map_err(wrap)?;
                let length = file.metadata().await.map_err(wrap)?.len();
                let stream = tokio_util::io::ReaderStream::with_capacity(file, 256 * 1024);
                Part::stream_with_length(reqwest::Body::wrap_stream(stream), length)
            }
        };
        Ok(part.file_name(name))
    }
}

/// Percent-encodes one path segment (course and deck ids may be Chinese).
pub fn encode_segment(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for byte in value.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(byte as char),
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

/// The backend's API. Cheap to clone; every request carries the session token.
#[derive(Clone)]
pub struct Client {
    http: reqwest::Client,
    base: String,
    token: String,
}

impl std::fmt::Debug for Client {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Client").field("base", &self.base).finish_non_exhaustive()
    }
}

macro_rules! path {
    ($format:literal $(, $part:expr)*) => { format!($format $(, encode_segment($part))*) };
}

impl Client {
    pub fn new(port: u16, token: impl Into<String>) -> Self {
        let http = reqwest::Client::builder()
            // The token must reach this backend only: never a proxy, never a redirect target.
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(Duration::from_secs(5))
            .build()
            .expect("a client without TLS options always builds");
        Self { http, base: format!("http://127.0.0.1:{port}"), token: token.into() }
    }

    fn request(&self, method: Method, path: &str) -> RequestBuilder {
        self.http.request(method, format!("{}{path}", self.base)).bearer_auth(&self.token)
    }

    async fn send(request: RequestBuilder) -> Result<Response> {
        let response = request.send().await.map_err(Error::Connection)?;
        let status = response.status();
        if status.is_success() {
            return Ok(response);
        }
        // FastAPI's own validation errors carry a list, which says nothing to a reader.
        let detail = response.json::<Value>().await.ok();
        let detail = detail.as_ref().and_then(|body| body["detail"].as_str()).unwrap_or("本機後端無法完成這個動作");
        Err(Error::Status { status: status.as_u16(), detail: detail.into() })
    }

    async fn json<T: DeserializeOwned>(request: RequestBuilder) -> Result<T> {
        let body = Self::send(request).await?.bytes().await.map_err(Error::Connection)?;
        serde_json::from_slice(&body).map_err(|error| Error::Decode(error.to_string()))
    }

    async fn get<T: DeserializeOwned>(&self, path: &str) -> Result<T> {
        Self::json(self.request(Method::GET, path)).await
    }

    async fn call<T: DeserializeOwned>(&self, method: Method, path: &str, body: &impl serde::Serialize) -> Result<T> {
        Self::json(self.request(method, path).json(body)).await
    }

    /// `None` when the backend has no such thing (404).
    async fn find<T: DeserializeOwned>(&self, path: &str) -> Result<Option<T>> {
        match self.get(path).await {
            Ok(value) => Ok(Some(value)),
            Err(error) if error.status() == Some(StatusCode::NOT_FOUND.as_u16()) => Ok(None),
            Err(error) => Err(error),
        }
    }

    async fn upload<T: DeserializeOwned>(&self, path: &str, field: &'static str, files: Vec<UploadFile>) -> Result<T> {
        let mut form = Form::new();
        for file in files {
            form = form.part(field, file.part().await?);
        }
        Self::json(self.request(Method::POST, path).multipart(form)).await
    }

    /// A file under `/files/…`, as named by `Slide::image` and the like.
    pub async fn file(&self, url: &str) -> Result<Bytes> {
        if !url.starts_with("/files/") {
            return Err(Error::Decode(format!("not a course file: {url}")));
        }
        Self::send(self.request(Method::GET, url)).await?.bytes().await.map_err(Error::Connection)
    }

    pub async fn courses(&self) -> Result<Vec<Course>> {
        self.get("/api/courses").await
    }

    pub async fn create_course(&self, title: &str) -> Result<CourseInfo> {
        self.call(Method::POST, "/api/courses", &json!({ "title": title })).await
    }

    pub async fn course(&self, course: &str) -> Result<CourseDetail> {
        self.get(&path!("/api/courses/{}", course)).await
    }

    pub async fn upload_materials(&self, course: &str, files: Vec<UploadFile>) -> Result<()> {
        self.upload::<Value>(&path!("/api/courses/{}/upload", course), "files", files).await.map(drop)
    }

    pub async fn scan(&self, course: &str) -> Result<()> {
        Self::send(self.request(Method::POST, &path!("/api/courses/{}/scan", course))).await.map(drop)
    }

    pub async fn deck(&self, course: &str, deck: &str) -> Result<DeckDetail> {
        self.get(&path!("/api/courses/{}/decks/{}", course, deck)).await
    }

    pub async fn note(&self, course: &str, deck: &str, slide: u32) -> Result<Note> {
        let path = path!("/api/courses/{}/decks/{}/notes/{}", course, deck, &slide.to_string());
        Ok(self.find(&path).await?.unwrap_or_else(Note::missing))
    }

    pub async fn save_note(&self, course: &str, deck: &str, slide: u32, markdown: &str) -> Result<NoteMeta> {
        #[derive(Deserialize)]
        struct Saved {
            meta: NoteMeta,
        }
        let path = path!("/api/courses/{}/decks/{}/notes/{}", course, deck, &slide.to_string());
        Ok(self.call::<Saved>(Method::PUT, &path, &json!({ "markdown": markdown })).await?.meta)
    }

    async fn asset(&self, path: &str, file: UploadFile) -> Result<String> {
        #[derive(Deserialize)]
        struct Saved {
            path: String,
        }
        Ok(self.upload::<Saved>(path, "file", vec![file]).await?.path)
    }

    /// Saves an image beside the deck's notes and returns its markdown path (`assets/<name>`).
    pub async fn upload_note_asset(&self, course: &str, deck: &str, file: UploadFile) -> Result<String> {
        self.asset(&path!("/api/courses/{}/decks/{}/assets", course, deck), file).await
    }

    pub async fn transcript(&self, course: &str, video: &str) -> Result<Transcript> {
        self.get(&path!("/api/courses/{}/videos/{}/transcript", course, video)).await
    }

    pub async fn alignment(&self, course: &str) -> Result<Alignment> {
        self.get(&path!("/api/courses/{}/alignment", course)).await
    }

    pub async fn update_segment(&self, course: &str, segment: &Segment) -> Result<Alignment> {
        self.call(Method::PUT, &path!("/api/courses/{}/alignment/segments", course), segment).await
    }

    async fn create_job(&self, course: &str, body: Value) -> Result<String> {
        #[derive(Deserialize)]
        struct Created {
            id: String,
        }
        Ok(self.call::<Created>(Method::POST, &path!("/api/courses/{}/jobs", course), &body).await?.id)
    }

    /// Renders, aligns, transcribes and writes notes for `decks`; returns the job id.
    pub async fn start_pipeline(&self, course: &str, decks: &[String]) -> Result<String> {
        self.create_job(course, json!({ "kind": "pipeline", "decks": decks })).await
    }

    pub async fn jobs(&self) -> Result<Vec<Job>> {
        self.get("/api/jobs").await
    }

    pub async fn cancel_job(&self, job: &str) -> Result<Job> {
        self.call(Method::POST, &path!("/api/jobs/{}/cancel", job), &json!({})).await
    }

    /// Runs until the connection ends, handing over every job update.
    pub async fn job_events(&self, mut on_job: impl FnMut(Job)) -> Result<()> {
        self.stream(self.request(Method::GET, "/api/events"), |data| {
            if let Ok(job) = serde_json::from_str(data) {
                on_job(job);
            }
        })
        .await
    }

    async fn stream(&self, request: RequestBuilder, mut on_data: impl FnMut(&str)) -> Result<()> {
        let mut chunks = Self::send(request).await?.bytes_stream();
        let mut parser = FrameParser::default();
        while let Some(chunk) = chunks.next().await {
            parser.push(&chunk.map_err(Error::Connection)?).iter().for_each(|data| on_data(data));
        }
        if let Some(data) = parser.finish() {
            on_data(&data);
        }
        Ok(())
    }

    pub async fn accounts(&self) -> Result<Vec<Account>> {
        self.get("/api/agents/accounts").await
    }

    /// Streams one reply. Dropping the future closes the connection, which stops the agent.
    pub async fn chat(&self, request: &ChatRequest, mut on_event: impl FnMut(ChatEvent)) -> Result<()> {
        let mut completed = false;
        let mut malformed = None;
        self.stream(self.request(Method::POST, "/api/agents/chat").json(request), |data| {
            match serde_json::from_str::<ChatEvent>(data) {
                Ok(event) => {
                    completed |= matches!(event, ChatEvent::Done { .. } | ChatEvent::Error { .. });
                    on_event(event);
                }
                Err(error) => malformed = Some(error.to_string()),
            }
        })
        .await?;
        match malformed {
            Some(error) => Err(Error::Decode(error)),
            None if completed => Ok(()),
            None => Err(Error::Interrupted),
        }
    }

    pub async fn chats(&self, course: &str) -> Result<Vec<ChatSummary>> {
        self.get(&path!("/api/courses/{}/chats", course)).await
    }

    pub async fn conversation(&self, course: &str, chat: &str) -> Result<Chat> {
        self.get(&path!("/api/courses/{}/chats/{}", course, chat)).await
    }

    pub async fn exams(&self, course: &str) -> Result<Vec<ExamSummary>> {
        self.get(&path!("/api/courses/{}/exams", course)).await
    }

    pub async fn create_exam(&self, course: &str, title: &str) -> Result<ExamInfo> {
        self.call(Method::POST, &path!("/api/courses/{}/exams", course), &json!({ "title": title })).await
    }

    pub async fn exam(&self, course: &str, exam: &str) -> Result<ExamDetail> {
        self.get(&path!("/api/courses/{}/exams/{}", course, exam)).await
    }

    pub async fn update_exam(
        &self,
        course: &str,
        exam: &str,
        scope: &ExamScope,
        options: &ExamOptions,
    ) -> Result<ExamInfo> {
        let body = json!({ "scope": scope, "options": options });
        self.call(Method::PUT, &path!("/api/courses/{}/exams/{}", course, exam), &body).await
    }

    pub async fn upload_exam_files(&self, course: &str, exam: &str, files: Vec<UploadFile>) -> Result<Vec<ExamUpload>> {
        let path = path!("/api/courses/{}/exams/{}/uploads", course, exam);
        Ok(self.upload::<Uploads>(&path, "files", files).await?.uploads)
    }

    pub async fn upload_exam_text(&self, course: &str, exam: &str, text: &str) -> Result<ExamUpload> {
        let path = path!("/api/courses/{}/exams/{}/uploads/text", course, exam);
        self.call(Method::POST, &path, &json!({ "text": text })).await
    }

    pub async fn delete_exam_upload(&self, course: &str, exam: &str, name: &str) -> Result<Vec<ExamUpload>> {
        let path = path!("/api/courses/{}/exams/{}/uploads/{}", course, exam, name);
        Ok(Self::json::<Uploads>(self.request(Method::DELETE, &path)).await?.uploads)
    }

    pub async fn handout(&self, course: &str, exam: &str) -> Result<Vec<Section>> {
        self.get(&path!("/api/courses/{}/exams/{}/handout", course, exam)).await
    }

    /// Saves a section and returns its title as the backend now has it.
    pub async fn save_section(&self, course: &str, exam: &str, section: u32, markdown: &str) -> Result<String> {
        let path = path!("/api/courses/{}/exams/{}/handout/{}", course, exam, &section.to_string());
        let saved: Value = self.call(Method::PUT, &path, &json!({ "markdown": markdown })).await?;
        Ok(saved["meta"]["title"].as_str().unwrap_or_default().to_owned())
    }

    pub async fn upload_exam_asset(&self, course: &str, exam: &str, file: UploadFile) -> Result<String> {
        self.asset(&path!("/api/courses/{}/exams/{}/assets", course, exam), file).await
    }

    pub async fn quiz(&self, course: &str, exam: &str) -> Result<Option<Quiz>> {
        self.find(&path!("/api/courses/{}/exams/{}/quiz", course, exam)).await
    }

    pub async fn attempts(&self, course: &str, exam: &str) -> Result<Vec<AttemptSummary>> {
        self.get(&path!("/api/courses/{}/exams/{}/attempts", course, exam)).await
    }

    pub async fn attempt(&self, course: &str, exam: &str, attempt: &str) -> Result<Attempt> {
        self.get(&path!("/api/courses/{}/exams/{}/attempts/{}", course, exam, attempt)).await
    }

    /// 409 when the quiz was regenerated after the answers were written.
    pub async fn submit_attempt(&self, course: &str, exam: &str, submission: &Submission) -> Result<Attempt> {
        self.call(Method::POST, &path!("/api/courses/{}/exams/{}/attempts", course, exam), submission).await
    }

    pub async fn grade(&self, course: &str, exam: &str, attempt: &str, request: &GradeRequest) -> Result<Attempt> {
        #[derive(Deserialize)]
        struct Graded {
            attempt: Attempt,
        }
        let path = path!("/api/courses/{}/exams/{}/attempts/{}/grade", course, exam, attempt);
        Ok(self.call::<Graded>(Method::POST, &path, request).await?.attempt)
    }

    /// Generates `parts` (`handout`, `quiz`) of an exam; returns the job id.
    pub async fn start_exam(
        &self,
        course: &str,
        exam: &str,
        parts: &[&str],
        account: &str,
        model: Option<&str>,
        effort: Option<&str>,
    ) -> Result<String> {
        let mut options = json!({ "exam": exam, "parts": parts, "account": account });
        if let Some(model) = model {
            options["model"] = model.into();
        }
        if let Some(effort) = effort {
            options["effort"] = effort.into();
        }
        self.create_job(course, json!({ "kind": "exam", "options": options })).await
    }
}

#[derive(Deserialize)]
struct Uploads {
    uploads: Vec<ExamUpload>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn segments_are_encoded_like_the_web_client() {
        assert_eq!(encode_segment("課堂一"), "%E8%AA%B2%E5%A0%82%E4%B8%80");
        assert_eq!(encode_segment("a/../b c"), "a%2F..%2Fb%20c");
    }

    #[test]
    fn the_token_is_never_printed() {
        assert!(!format!("{:?}", Client::new(1, "sekrit")).contains("sekrit"));
    }
}
