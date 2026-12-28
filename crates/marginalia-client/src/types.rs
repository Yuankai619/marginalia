//! JSON shapes of docs/architecture.md (HTTP API, Exam prep). Fields the backend may omit default, so an
//! older or newer course file never makes a whole page unreadable.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum NoteStatus {
    #[default]
    Generated,
    Reviewed,
    Edited,
    Skipped,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Course {
    pub id: String,
    pub title: String,
    pub subtitle: Option<String>,
    pub deck_count: u32,
    pub video_count: u32,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct CourseInfo {
    pub id: String,
    pub title: String,
    pub subtitle: Option<String>,
    pub hidden_decks: Vec<String>,
    /// Never used again by another course; see "Unsaved text" in docs/architecture.md.
    pub uid: Option<String>,
    pub video_urls: BTreeMap<String, String>,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Deck {
    pub id: String,
    pub title: String,
    pub slide_count: Option<u32>,
    pub hidden: bool,
    pub date: Option<String>,
    pub width: Option<f64>,
    pub height: Option<f64>,
    pub rendered: Option<bool>,
    /// How many pages have a note.
    pub note_count: u32,
    /// The pictures are from an older file.
    pub stale: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Video {
    pub id: String,
    pub title: String,
    /// `None` when the file is damaged.
    pub duration: Option<f64>,
    pub source: Option<String>,
    pub date: Option<String>,
    /// `audio` or `video`.
    pub kind: Option<String>,
    /// `done` or `pending`.
    pub transcript_status: Option<String>,
}

impl Video {
    /// The recording made in the app that this is.
    pub fn recording(&self) -> Option<&str> {
        let id = self.id.strip_prefix("rec-")?;
        (id.len() == 32 && id.bytes().all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))).then_some(id)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct CourseDetail {
    pub info: CourseInfo,
    pub decks: Vec<Deck>,
    pub videos: Vec<Video>,
}

impl CourseDetail {
    pub fn is_hidden(&self, deck: &Deck) -> bool {
        deck.hidden || self.info.hidden_decks.contains(&deck.id)
    }

    /// Decks no page can be shown of yet, or whose notes are not all there.
    pub fn unfinished(deck: &Deck) -> bool {
        deck.rendered != Some(true) || deck.stale || deck.slide_count.is_none_or(|slides| deck.note_count < slides)
    }

    pub fn visible_decks(&self) -> Vec<Deck> {
        self.decks.iter().filter(|deck| !self.is_hidden(deck)).cloned().collect()
    }
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
pub struct Range {
    pub video: String,
    pub start: f64,
    pub end: f64,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct SlideNote {
    pub status: Option<NoteStatus>,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Slide {
    pub index: u32,
    pub title: String,
    pub image: Option<String>,
    pub thumb: Option<String>,
    pub ranges: Vec<Range>,
    pub note: Option<SlideNote>,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
pub struct DeckDetail {
    pub deck: Deck,
    pub slides: Vec<Slide>,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct NoteMeta {
    pub status: Option<NoteStatus>,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Note {
    pub markdown: String,
    pub meta: NoteMeta,
    pub review: Option<Value>,
    /// Names this exact text; `None` when there is no note yet.
    pub version: Option<String>,
}

impl Note {
    /// What the reader shows for a slide that has no note file.
    pub fn missing() -> Self {
        Self { meta: NoteMeta { status: Some(NoteStatus::Skipped) }, ..Self::default() }
    }
}

/// A text as it is saved now, and the name of that text.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct SavedText<M> {
    pub markdown: String,
    pub meta: M,
    pub version: Option<String>,
}

/// What became of a save that named the version it was written on.
#[derive(Clone, Debug, PartialEq)]
pub enum Outcome<M> {
    Saved {
        meta: M,
        version: Option<String>,
    },
    /// Something else was saved meanwhile, and nothing was written. `None`: the text was deleted.
    Conflict(Option<SavedText<M>>),
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
pub struct Rejected {
    pub name: String,
    pub reason: String,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Uploaded {
    pub saved: Vec<String>,
    pub rejected: Vec<Rejected>,
    /// Files the course already had, byte for byte.
    pub unchanged: Vec<String>,
    /// The files are saved; only the scan has to be repeated.
    pub scan_failed: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Material {
    Deck,
    Video,
}

impl Material {
    pub(crate) fn folder(self) -> &'static str {
        match self {
            Self::Deck => "decks",
            Self::Video => "videos",
        }
    }
}

/// Something deleted that can still be restored, or (`damaged`) an entry nobody can read.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct TrashEntry {
    pub token: String,
    pub kind: String,
    pub title: String,
    pub course: String,
    pub deleted_at: String,
    pub damaged: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ExportedExam {
    pub id: String,
    pub title: String,
    pub sections: u32,
    pub edited_sections: u32,
    pub questions: u32,
    /// Parts that stay out because of the slides they came from.
    pub withheld: u32,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Named {
    pub id: String,
    pub title: String,
}

/// What an export would publish now.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ExportContents {
    pub decks: u32,
    pub slides: u32,
    pub notes: u32,
    pub edited_notes: u32,
    pub speaker_notes: u32,
    pub transcripts: u32,
    pub unconverted: Vec<String>,
    pub exams: Vec<ExportedExam>,
    pub videos: Vec<Named>,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
pub struct ExportOffer {
    pub contents: ExportContents,
    /// Names exactly these contents; an export has to send it back.
    pub version: String,
    pub latest: Option<LatestExport>,
}

/// The last export, while the course would still publish the same.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LatestExport {
    pub job: String,
    pub created_at: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportExclude {
    pub transcripts: bool,
    pub speaker_notes: bool,
    pub edited: bool,
    pub edited_sections: bool,
    pub exams: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportOptions {
    pub version: String,
    pub video_urls: BTreeMap<String, String>,
    pub base: String,
    pub exclude: ExportExclude,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
pub struct Line {
    pub start: f64,
    pub end: f64,
    pub text: String,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Transcript {
    pub segments: Vec<Line>,
    pub partial: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize, Serialize)]
#[serde(default)]
pub struct Segment {
    pub video: String,
    pub start: f64,
    pub end: f64,
    pub deck: Option<String>,
    pub slide: Option<u32>,
    #[serde(skip_serializing)]
    pub manual: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Alignment {
    pub segments: Vec<Segment>,
}

impl Alignment {
    /// The segments to show: the server keeps the automatic one beside a correction, and adds the newest last.
    pub fn corrected(&self) -> Vec<&Segment> {
        let same = |a: &Segment, b: &Segment| a.video == b.video && a.start == b.start && a.end == b.end;
        let later = |at: usize| self.segments[at + 1..].iter();
        self.segments
            .iter()
            .enumerate()
            .filter(|(at, segment)| !later(*at).any(|other| other.manual && same(other, segment)))
            .map(|(_, segment)| segment)
            .collect()
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum JobState {
    #[default]
    Queued,
    Running,
    Done,
    Failed,
    Cancelled,
}

impl JobState {
    pub fn finished(self) -> bool {
        !matches!(self, Self::Queued | Self::Running)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct JobStep {
    pub name: String,
    pub state: JobState,
    pub progress: f32,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Job {
    pub id: String,
    pub course: String,
    pub kind: String,
    pub state: JobState,
    pub progress: f32,
    pub message: String,
    pub error: Option<String>,
    pub steps: Vec<JobStep>,
    pub created_at: Option<String>,
    pub started_at: Option<String>,
    /// What the job was created with; `params.options.exam` names the exam of an `exam` job.
    pub params: Value,
}

impl Job {
    pub fn exam(&self) -> Option<&str> {
        self.params.pointer("/options/exam")?.as_str()
    }

    /// The recording a `recording` job is about.
    pub fn recording(&self) -> Option<&str> {
        self.params.get("recording")?.as_str()
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
pub struct Model {
    pub id: String,
    pub label: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Account {
    pub id: String,
    pub provider: String,
    pub label: String,
    pub plan: Option<String>,
    pub logged_in: bool,
    pub models: Vec<Model>,
    pub efforts: Vec<String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Region {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SelectionSource {
    Note,
    Transcript,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Selection {
    pub text: String,
    pub source: SelectionSource,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ChatContext {
    pub deck: String,
    pub slide: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub selection: Option<Selection>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub region: Option<Region>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatRequest {
    pub course: String,
    pub chat_id: Option<String>,
    pub mode: String,
    pub account: String,
    pub model: String,
    pub effort: String,
    pub context: ChatContext,
    pub message: String,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum ChatEvent {
    Start {
        #[serde(rename = "chatId")]
        chat_id: Option<String>,
    },
    Text {
        #[serde(default)]
        delta: String,
    },
    Tool {
        #[serde(default)]
        title: String,
        #[serde(default)]
        detail: String,
    },
    Done {
        #[serde(rename = "chatId")]
        chat_id: Option<String>,
    },
    Error {
        #[serde(default)]
        message: String,
    },
    #[serde(other)]
    Unknown,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ChatSummary {
    pub id: String,
    pub title: Option<String>,
    pub mode: Option<String>,
    pub updated_at: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct ChatMessage {
    pub role: String,
    pub content: String,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Chat {
    pub id: String,
    pub mode: Option<String>,
    pub messages: Vec<ChatMessage>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum QuestionType {
    Choice,
    Fill,
    #[default]
    Short,
    Essay,
    Calc,
}

impl QuestionType {
    pub const ALL: [Self; 5] = [Self::Choice, Self::Fill, Self::Short, Self::Essay, Self::Calc];

    /// Graded by the agent or by the reader, never by comparing answers.
    pub fn subjective(self) -> bool {
        !matches!(self, Self::Choice | Self::Fill)
    }
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(untagged)]
pub enum Answer {
    Text(String),
    List(Vec<String>),
}

impl Answer {
    pub fn is_blank(&self) -> bool {
        match self {
            Self::Text(text) => text.trim().is_empty(),
            Self::List(items) => items.iter().all(|item| item.trim().is_empty()),
        }
    }

    pub fn list(&self) -> &[String] {
        match self {
            Self::Text(_) => &[],
            Self::List(items) => items,
        }
    }

    pub fn text(&self) -> &str {
        match self {
            Self::Text(text) => text,
            Self::List(_) => "",
        }
    }
}

pub type Answers = BTreeMap<String, Answer>;

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
pub struct Choice {
    pub id: String,
    pub text: String,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
pub struct RubricItem {
    pub point: String,
    pub points: f64,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Question {
    pub id: String,
    #[serde(rename = "type")]
    pub kind: QuestionType,
    pub origin: String,
    pub prompt: String,
    pub points: f64,
    pub options: Vec<Choice>,
    pub multiple: bool,
    pub answer: Vec<String>,
    pub blanks: Vec<Vec<String>>,
    pub solution: String,
    pub rubric: Vec<RubricItem>,
    pub topic: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
pub struct Quiz {
    pub hash: String,
    pub questions: Vec<Question>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ResultStatus {
    Correct,
    Partial,
    Incorrect,
    Blank,
    #[default]
    Pending,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct QuestionResult {
    pub status: ResultStatus,
    pub score: Option<f64>,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Issue {
    pub quote: String,
    pub problem: String,
    pub fix: String,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Grading {
    pub id: String,
    pub answer: String,
    pub score: f64,
    pub max_score: f64,
    pub verdict: ResultStatus,
    pub summary: String,
    pub issues: Vec<Issue>,
    pub missing: Vec<String>,
    pub created_at: String,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Attempt {
    pub id: String,
    pub quiz_hash: String,
    /// The questions as answered; missing on attempts saved before snapshots existed.
    pub questions: Option<Vec<Question>>,
    pub submitted_at: String,
    pub answers: Answers,
    pub results: BTreeMap<String, QuestionResult>,
    pub score: f64,
    pub max_score: f64,
    pub gradings: BTreeMap<String, Vec<Grading>>,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct AttemptSummary {
    pub id: String,
    pub submitted_at: String,
    pub score: f64,
    pub max_score: f64,
}

impl From<&Attempt> for AttemptSummary {
    fn from(attempt: &Attempt) -> Self {
        Self {
            id: attempt.id.clone(),
            submitted_at: attempt.submitted_at.clone(),
            score: attempt.score,
            max_score: attempt.max_score,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Submission {
    pub quiz_hash: String,
    pub answers: Answers,
    pub started_at: String,
    pub duration_sec: u64,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct GradeRequest {
    pub question: String,
    pub answer: String,
    pub account: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize, Serialize)]
#[serde(default)]
pub struct ExamScope {
    pub decks: Vec<String>,
    pub videos: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ExamOptions {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub question_count: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub types: Option<Vec<QuestionType>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub minutes: Option<u32>,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct ExamInfo {
    pub id: String,
    pub uid: Option<String>,
    pub title: String,
    pub scope: ExamScope,
    pub options: ExamOptions,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ExamSummary {
    pub id: String,
    pub title: String,
    pub section_count: u32,
    pub question_count: u32,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct ExamUpload {
    pub name: String,
    pub kind: String,
    pub url: String,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct SectionMeta {
    pub section: u32,
    pub title: String,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct ExamDetail {
    pub exam: ExamInfo,
    pub uploads: Vec<ExamUpload>,
    pub handout: Vec<SectionMeta>,
    pub quiz: Option<QuizMeta>,
}

/// Which questions there are now, without the questions.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct QuizMeta {
    pub hash: String,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Section {
    pub section: u32,
    pub title: String,
    pub markdown: String,
    pub version: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct SectionInfo {
    pub title: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_correction_hides_what_it_corrects() {
        let segment = |start: f64, slide: u32, manual: bool| Segment {
            video: "v".into(),
            start,
            end: start + 10.,
            deck: Some("d".into()),
            slide: Some(slide),
            manual,
        };
        let segments = vec![segment(0., 1, false), segment(0., 4, true), segment(0., 5, true), segment(10., 2, false)];
        let alignment = Alignment { segments };
        let shown: Vec<_> = alignment.corrected().iter().map(|segment| segment.slide).collect();
        assert_eq!(shown, [Some(5), Some(2)]);
    }
}
