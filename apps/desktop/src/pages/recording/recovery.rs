//! The history page and the update dialog must offer exactly the same choices.
use super::*;

#[derive(Clone, Copy)]
pub struct Recovery {
    pub active: bool,
    pub force: bool,
    pub can_save: bool,
    server_only: bool,
}

impl Recovery {
    pub fn new(record: &Recording, local: Option<&Pending>) -> Self {
        let mine = local.is_some_and(|p| p.has_writer);
        let active = !mine && record.active;
        let force = !mine && !active;
        let server_only = force && record.protected;
        let tail = !server_only && local.is_some_and(|p| p.parts > 0);
        Self { active, force, server_only, can_save: !active && (record.next_chunk > 0 || tail) }
    }

    pub fn status(self, record: &Recording) -> String {
        if self.active {
            "正在錄製，請在錄製的裝置上結束".into()
        } else {
            format!("錄製中斷，後端收到 {} 段", record.next_chunk)
        }
    }

    pub fn label(self) -> &'static str {
        if self.server_only { "儲存已收到的部分" } else { "復原並儲存" }
    }

    pub fn save(self, window: &mut Window, cx: &mut App, then: impl Fn(&mut Window, &mut App) + 'static) {
        if !self.can_save {
            return;
        }
        if self.force {
            let why = if self.server_only {
                "只會保留已經上傳的內容，這台電腦上的分段可以另外匯出。"
            } else {
                "那台裝置可能還在離線錄製。繼續後只會保留已經上傳的內容。"
            };
            ui::confirm("其他裝置的錄製已經停止了嗎？", why, "已停止，繼續", window, cx, then);
        } else {
            // Let the click listener finish updating its entity first.
            window.defer(cx, then);
        }
    }

    pub fn discard_warning(self) -> &'static str {
        if self.force {
            "這次錄下的內容會全部刪除，無法復原。其他裝置可能還在離線錄製，之後也不能再上傳。"
        } else {
            "這次錄下的內容會全部刪除，無法復原。"
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_unacknowledged_tail_is_deliverable_only_with_permission() {
        let mut record: Recording = serde_json::from_value(serde_json::json!({
            "id":"rec", "title":"test", "kind":"audio", "format":"mp4", "createdAt":"today", "course":"test",
            "state":"recording", "nextChunk":0, "bytes":0, "protected":true, "active":true,
        }))
        .unwrap();
        let local = Pending { id: record.id.clone(), has_writer: true, parts: 1 };
        let mine = Recovery::new(&record, Some(&local));
        assert!(mine.can_save && !mine.force);
        let lost = Pending { has_writer: false, ..local };
        let active = Recovery::new(&record, Some(&lost));
        assert!(active.active && !active.can_save);
        record.active = false;
        assert!(!Recovery::new(&record, Some(&lost)).can_save);
        record.next_chunk = 1;
        let prefix = Recovery::new(&record, Some(&lost));
        assert!(prefix.force && prefix.server_only && prefix.can_save);
        record.next_chunk = 0;
        record.protected = false;
        assert!(Recovery::new(&record, Some(&lost)).can_save);
    }
}
