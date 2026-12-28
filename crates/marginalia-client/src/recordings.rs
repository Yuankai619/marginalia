//! Recording, attribution and the opt-in voice library. No embeddings cross this boundary.

use reqwest::header::HeaderValue;
use serde::Serialize;

use super::*;

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RecordingState {
    Recording,
    Processing,
    Failed,
    Ready,
}

#[derive(Clone, Debug, Deserialize)]
pub struct OriginalCourse {
    pub course: String,
    pub title: String,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Recording {
    pub id: String,
    pub course: String,
    pub title: String,
    pub kind: String,
    pub format: String,
    pub created_at: String,
    pub state: RecordingState,
    pub next_chunk: u64,
    pub bytes: u64,
    pub job: Option<String>,
    pub video: Option<String>,
    pub media_url: Option<String>,
    pub original_course: Option<OriginalCourse>,
    #[serde(default)]
    pub protected: bool,
    #[serde(default)]
    pub active: bool,
}

#[derive(Default)]
pub struct Recordings {
    pub items: Vec<Recording>,
    pub damaged: usize,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Receipt {
    pub next_chunk: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Speaker {
    pub id: String,
    pub name: String,
    pub role: String,
    pub role_inferred: bool,
    #[serde(rename = "match")]
    pub identification: String,
    pub voiceprint: Option<String>,
    pub can_enroll: bool,
    pub suggestion: Option<String>,
    pub undo_confirmation: Option<String>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct Utterance {
    #[serde(flatten)]
    pub line: Line,
    pub speaker: Option<String>,
    pub uncertain: Option<String>,
}

#[derive(Clone, Deserialize)]
pub struct Report {
    pub speakers: Vec<Speaker>,
    pub segments: Vec<Utterance>,
}

/// One HTTP shape per action. Saving a name alone never adds a sample.
#[derive(Clone, Serialize)]
#[serde(untagged, rename_all_fields = "camelCase")]
pub enum Correction {
    Label {
        #[serde(skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        role: Option<String>,
    },
    Enroll {
        name: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        role: Option<String>,
        enroll: bool,
        #[serde(skip_serializing_if = "Option::is_none")]
        add_to: Option<String>,
    },
    Confirm {
        confirm_suggestion: String,
        enroll: bool,
    },
    Dismiss {
        dismiss_suggestion: String,
    },
    Undo {
        undo_confirmation: String,
    },
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Voiceprint {
    pub id: String,
    pub name: String,
    pub samples: usize,
    pub created_at: String,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SampleOrigin {
    pub recording: String,
    pub title: String,
    pub recorded_at: String,
    pub speaker: String,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VoiceSample {
    pub id: String,
    pub added_at: Option<String>,
    pub source: Option<SampleOrigin>,
}

fn protected(request: RequestBuilder, writer: Option<&str>) -> Result<RequestBuilder> {
    let request = request.timeout(Duration::from_secs(30));
    let Some(writer) = writer else { return Ok(request) };
    let mut value = HeaderValue::from_str(writer).map_err(|_| Error::Decode("invalid writer".into()))?;
    value.set_sensitive(true);
    Ok(request.header("X-Recording-Writer", value))
}

impl Client {
    pub async fn recordings(&self) -> Result<Recordings> {
        let response = Self::send(self.request(Method::GET, "/api/recordings")).await?;
        let damaged = response
            .headers()
            .get("X-Damaged-Recordings")
            .and_then(|v| v.to_str().ok()?.parse().ok())
            .unwrap_or_default();
        let items = response.json().await.map_err(Error::Connection)?;
        Ok(Recordings { items, damaged })
    }

    pub async fn recording(&self, id: &str) -> Result<Recording> {
        Self::json(self.request(Method::GET, &path!("/api/recordings/{}", id)).timeout(Duration::from_secs(15))).await
    }

    pub async fn begin_recording(
        &self,
        course: Option<&str>,
        title: &str,
        video: bool,
        writer: &str,
    ) -> Result<Recording> {
        let mut body = json!({"course":course, "kind":if video {"video"} else {"audio"}, "format":"mp4"});
        if !title.trim().is_empty() {
            body["title"] = title.trim().into();
        }
        let request = self.request(Method::POST, "/api/recordings").json(&body);
        Self::json(protected(request, Some(writer))?).await
    }

    pub async fn put_chunk(&self, id: &str, index: u64, bytes: Vec<u8>, writer: Option<&str>) -> Result<Receipt> {
        let request = self
            .request(Method::PUT, &path!("/api/recordings/{}/chunks/{}", id, &index.to_string()))
            .header("Content-Type", "application/octet-stream")
            .body(bytes);
        Self::json(protected(request, writer)?).await
    }

    pub async fn finish_recording(&self, id: &str, count: u64, writer: Option<&str>, force: bool) -> Result<Recording> {
        let request = self
            .request(Method::POST, &path!("/api/recordings/{}/finish", id))
            .query(&[("force", force)])
            .json(&json!({"chunks":count}));
        Self::json(protected(request, writer)?).await
    }

    /// Has a recording that failed worked on once more; what was recorded is all there.
    pub async fn process_again(&self, id: &str) -> Result<Recording> {
        let count = self.recording(id).await?.next_chunk;
        self.finish_recording(id, count, None, false).await
    }

    pub async fn remove_recording(&self, id: &str, pending: bool, writer: Option<&str>, force: bool) -> Result<()> {
        let request = self
            .request(Method::DELETE, &path!("/api/recordings/{}", id))
            .query(&[("pending", pending), ("force", force)]);
        Self::send(protected(request, writer)?).await.map(drop)
    }

    pub async fn move_recording(&self, id: &str, title: &str, course: &str) -> Result<Recording> {
        self.call(Method::PATCH, &path!("/api/recordings/{}", id), &json!({"title":title,"course":course})).await
    }

    pub async fn report(&self, id: &str) -> Result<Report> {
        self.get(&path!("/api/recordings/{}/result", id)).await
    }

    pub async fn correct(&self, id: &str, speaker: &str, change: &Correction) -> Result<Report> {
        self.call(Method::PATCH, &path!("/api/recordings/{}/speakers/{}", id, speaker), change).await
    }

    pub async fn download_recording(&self, url: &str, file: &Path) -> Result<()> {
        if !url.starts_with("/files/") {
            return Err(Error::Decode("invalid recording path".into()));
        }
        self.download(url, file).await
    }

    pub async fn voiceprints(&self) -> Result<Vec<Voiceprint>> {
        self.get("/api/voiceprints").await
    }

    pub async fn rename_voiceprint(&self, id: &str, name: &str) -> Result<Voiceprint> {
        self.call(Method::PATCH, &path!("/api/voiceprints/{}", id), &json!({"name":name})).await
    }

    pub async fn merge_voiceprints(&self, source: &str, into: &str) -> Result<Voiceprint> {
        self.call(Method::POST, &path!("/api/voiceprints/{}/merge", into), &json!({"source":source})).await
    }

    pub async fn samples(&self, id: &str) -> Result<Vec<VoiceSample>> {
        self.get(&path!("/api/voiceprints/{}/samples", id)).await
    }

    pub async fn remove_voiceprint(&self, id: &str, sample: Option<&str>) -> Result<()> {
        let path = match sample {
            None => path!("/api/voiceprints/{}", id),
            Some(sample) => path!("/api/voiceprints/{}/samples/{}", id, sample),
        };
        Self::send(self.request(Method::DELETE, &path)).await.map(drop)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn corrections_do_not_combine_actions() {
        let label = Correction::Label { name: Some("A".into()), role: None };
        assert_eq!(json!(label), json!({"name":"A"}));
        let add = Correction::Enroll { name: "A".into(), role: None, enroll: true, add_to: Some("p".into()) };
        assert_eq!(json!(add), json!({"name":"A","enroll":true,"addTo":"p"}));
        assert_eq!(
            json!(Correction::Confirm { confirm_suggestion: "A".into(), enroll: true }),
            json!({"confirmSuggestion":"A","enroll":true})
        );
        assert_eq!(json!(Correction::Dismiss { dismiss_suggestion: "A".into() }), json!({"dismissSuggestion":"A"}));
        assert_eq!(
            json!(Correction::Undo { undo_confirmation: "handle".into() }),
            json!({"undoConfirmation":"handle"})
        );
    }

    #[test]
    fn writer_is_sensitive_and_only_in_header() {
        let req = Client::new(1, "token").request(Method::POST, "/api/recordings");
        let req = protected(req, Some("private-writer")).unwrap().build().unwrap();
        assert_eq!(req.headers()["X-Recording-Writer"], "private-writer");
        assert!(!format!("{req:?}").contains("private-writer"));
    }
}
