//! What a review record says about the note on screen (apps/web/src/lib/review.ts). Records come from an LLM
//! pipeline, so every field is optional.

use serde_json::Value;
use sha2::{Digest as _, Sha256};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Severity {
    High,
    Medium,
    Low,
}

impl Severity {
    pub fn label(self) -> &'static str {
        match self {
            Self::High => "需要修正",
            Self::Medium => "建議修改",
            Self::Low => "小細節",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Finding {
    pub reviewer: String,
    pub severity: Severity,
    pub quote: String,
    pub problem: String,
    pub fix: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Review {
    pub open: Vec<Finding>,
    pub fixed: Vec<Finding>,
    pub suggestions: Vec<Finding>,
    pub reviewed_at: Option<String>,
    pub revised: bool,
    /// Reviewers that failed this run; their findings are missing.
    pub failed: Vec<String>,
    /// The note changed after the review, so its findings are not shown.
    pub stale: bool,
}

pub const REVIEWERS: [(&str, &str, &str); 5] = [
    ("correctness", "內容正確性", "對照投影片與逐字稿，找錯誤與錯的時間點"),
    ("codex-correctness", "內容正確性（第二意見）", "另一個模型再核對一次事實"),
    ("style", "好不好讀", "沒有基礎的人能不能看懂、條理清不清楚"),
    ("coverage", "重點有沒有漏", "老師講到但筆記沒寫的重點"),
    ("rules", "格式規範", "自動檢查格式：提示框、螢光筆、圖表語法"),
];

pub fn reviewer_name(id: &str) -> &str {
    REVIEWERS.iter().find(|(known, ..)| *known == id).map_or(id, |(_, name, _)| name)
}

/// The server's `notefile.digest`: SHA-256 of the stripped body, first 16 hex digits.
pub fn note_digest(body: &str) -> String {
    Sha256::digest(body.trim().as_bytes()).iter().take(8).map(|byte| format!("{byte:02x}")).collect()
}

fn text<'a>(record: &'a Value, key: &str) -> &'a str {
    record.get(key).and_then(Value::as_str).unwrap_or_default()
}

fn findings(record: &Value, key: &str) -> Vec<Finding> {
    let items = record.get(key).and_then(Value::as_array).map_or(&[][..], Vec::as_slice);
    items.iter().filter_map(finding).collect()
}

fn finding(raw: &Value) -> Option<Finding> {
    let field = |key| text(raw, key).trim().to_owned();
    let problem = Some(field("problem")).filter(|problem| !problem.is_empty())?;
    Some(Finding {
        reviewer: Some(text(raw, "reviewer")).filter(|id| !id.is_empty()).unwrap_or("rules").to_owned(),
        severity: match text(raw, "severity") {
            "high" => Severity::High,
            "low" => Severity::Low,
            _ => Severity::Medium,
        },
        quote: field("quote"),
        problem,
        fix: field("fix"),
    })
}

impl Review {
    /// `findings` describe the text the reviewers read (`reviewedHash`), `unresolved` the text the review left on
    /// disk (`noteHash`). With the current note's `digest`:
    /// - it is `noteHash`: `unresolved` are open; in a revised note every other finding counts as fixed, otherwise
    ///   high and medium ones are open and low ones are suggestions;
    /// - it is only `reviewedHash` (the revision was undone): findings apply as written, nothing counts as fixed;
    /// - it is neither: the record is stale.
    ///
    /// A record without hashes predates them and is taken as it is.
    pub fn of(record: Option<&Value>, digest: &str) -> Option<Self> {
        let record = record.filter(|record| record.is_object())?;
        let (note_hash, reviewed_hash) = (text(record, "noteHash"), text(record, "reviewedHash"));
        let on_disk = (note_hash.is_empty() && reviewed_hash.is_empty()) || digest == note_hash;
        let revised = on_disk && record.get("revised") == Some(&Value::Bool(true));
        let mut review = Self {
            reviewed_at: Some(text(record, "reviewedAt").to_owned()).filter(|at| !at.is_empty()),
            revised,
            failed: record
                .get("errors")
                .and_then(Value::as_object)
                .map_or_else(Vec::new, |errors| errors.keys().cloned().collect()),
            stale: !on_disk && digest != reviewed_hash,
            ..Self::default()
        };
        if review.stale {
            return Some(review);
        }
        if on_disk {
            review.open = findings(record, "unresolved");
        }
        let same =
            |a: &Finding, b: &Finding| (&a.reviewer, &a.quote, &a.problem) == (&b.reviewer, &b.quote, &b.problem);
        let pending = review.open.clone();
        for item in findings(record, "findings") {
            if pending.iter().any(|open| same(open, &item)) {
                continue;
            }
            if revised {
                review.fixed.push(item);
            } else if item.severity == Severity::Low {
                review.suggestions.push(item);
            } else {
                review.open.push(item);
            }
        }
        review.open.sort_by_key(|item| item.severity);
        review.fixed.sort_by_key(|item| item.severity);
        Some(review)
    }

    /// Whether everything was resolved, one line saying so, and the number on the tab.
    pub fn summary(&self) -> (bool, String, usize) {
        if !self.failed.is_empty() {
            let names: Vec<_> = self.failed.iter().map(|id| reviewer_name(id)).collect();
            let count = if self.open.is_empty() { self.failed.len() } else { self.open.len() };
            return (false, format!("筆記檢查沒有做完：{}這次沒有跑完", names.join("、")), count);
        }
        if !self.open.is_empty() {
            return (false, format!("還有 {} 項需要你看一下", self.open.len()), self.open.len());
        }
        let line = match (self.fixed.len(), self.suggestions.len()) {
            (0, 0) => "檢查通過，沒有發現問題".to_owned(),
            (0, _) => "檢查通過，只有幾項小建議".to_owned(),
            (fixed, _) => format!("檢查通過，已自動修正 {fixed} 項"),
        };
        (true, line, 0)
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn record() -> Value {
        let item =
            |severity, problem| json!({"reviewer": "style", "severity": severity, "quote": "q", "problem": problem});
        json!({
            "noteHash": "after", "reviewedHash": "before", "revised": true,
            "findings": [item("low", "a"), item("high", "b"), item("medium", "c"), {"problem": " "}, 3],
            "unresolved": [item("medium", "c")],
        })
    }

    fn problems(items: &[Finding]) -> Vec<&str> {
        items.iter().map(|item| item.problem.as_str()).collect()
    }

    #[test]
    fn a_revised_note() {
        let review = Review::of(Some(&record()), "after").unwrap();
        assert_eq!((problems(&review.open), problems(&review.fixed)), (vec!["c"], vec!["b", "a"]));
        assert_eq!(review.summary(), (false, "還有 1 項需要你看一下".into(), 1));
    }

    #[test]
    fn an_undone_revision_fixes_nothing() {
        let review = Review::of(Some(&record()), "before").unwrap();
        assert_eq!((problems(&review.open), problems(&review.suggestions)), (vec!["b", "c"], vec!["a"]));
        assert!(review.fixed.is_empty() && !review.revised);
    }

    #[test]
    fn a_note_edited_since_is_stale() {
        let review = Review::of(Some(&record()), "other").unwrap();
        assert!(review.stale && review.open.is_empty());
        assert_eq!(Review::of(Some(&json!([])), "x"), None);
        assert_eq!(Review::of(None, "x"), None);
    }

    #[test]
    fn failed_reviewers_are_named() {
        let review = Review::of(Some(&json!({"errors": {"coverage": "timeout"}})), "x").unwrap();
        assert_eq!(review.summary().1, "筆記檢查沒有做完：重點有沒有漏這次沒有跑完");
        assert_eq!(Review::of(Some(&json!({})), "x").unwrap().summary().1, "檢查通過，沒有發現問題");
    }

    #[test]
    fn digest_matches_the_server() {
        // hashlib.sha256("筆記".encode()).hexdigest()[:16]
        assert_eq!(note_digest("  筆記\n"), note_digest("筆記"));
        assert_eq!(note_digest("abc"), "ba7816bf8f01cfea");
    }
}
