//! Jobs for this deck or this page. Converting slides never starts the note pipeline.

use std::rc::Rc;

use gpui_kit::{
    AnyElement, App, Context, IntoElement, ParentElement as _, Styled as _, Window, assets::IconName,
    component::Disableable as _, div, px,
};
use marginalia_client::{Job, JobState, NoteStatus, ReaderJob};

use super::ReaderPage;
use crate::{
    jobs, net,
    session::{Working, client, session},
    ui::{self, Empty},
};

fn for_deck(job: &Job, course: &str, deck: &str) -> bool {
    job.course == course && job.params["decks"].as_array().is_none_or(|decks| decks.iter().any(|d| d == deck))
}

fn active(job: &Job, course: &str, deck: &str, slide: u32) -> bool {
    !job.state.finished()
        && matches!(job.kind.as_str(), "pipeline" | "render" | "generate" | "review")
        && for_deck(job, course, deck)
        && job.params["slides"].as_array().is_none_or(|slides| slides.iter().any(|i| i == slide))
}

/// The jobs endpoint returns newest first. A later cancellation or success supersedes an old failure.
pub(super) fn failed_conversion(jobs: Vec<Job>, course: &str, deck: &str) -> Option<Job> {
    jobs.into_iter()
        .find(|job| matches!(job.kind.as_str(), "pipeline" | "render") && for_deck(job, course, deck))
        .filter(|job| job.state == JobState::Failed)
}

impl ReaderPage {
    pub(super) fn active_job(&self, cx: &App) -> Option<Job> {
        session(cx).read(cx).jobs.values().find(|job| active(job, &self.course_id, &self.deck_id, self.slide)).cloned()
    }

    pub(super) fn busy(&self, cx: &App) -> bool {
        self.starting.is_some() || self.awaiting.is_some() || self.active_job(cx).is_some()
    }

    pub(super) fn regenerate(&self, window: &mut Window, cx: &mut Context<Self>) {
        let page = cx.weak_entity();
        let slide = self.slide;
        ui::confirm(
            "重新產生這頁筆記？",
            "AI 會再寫一份，現在這份會被換掉。",
            "重新產生",
            window,
            cx,
            move |window, cx| {
                let _ = page.update(cx, |page, cx| {
                    if page.slide == slide {
                        page.start_job(ReaderJob::Generate(slide), window, cx);
                    }
                });
            },
        );
    }

    pub(super) fn start_job(&mut self, kind: ReaderJob, window: &mut Window, cx: &mut Context<Self>) {
        let Some(client) = client(cx) else { return };
        if self.busy(cx) || self.editing.editor().is_some() {
            return;
        }
        let (course, deck, slide) = (self.course_id.clone(), self.deck_id.clone(), self.slide);
        let launch = async move {
            if let ReaderJob::Generate(index) = kind {
                // Another editor may have saved while the confirmation was open.
                let latest = client.note(&course, &deck, index).await?;
                if latest.meta.status == Some(NoteStatus::Edited) {
                    return Ok(None);
                }
            }
            client.start_reader_job(&course, &deck, kind).await.map(Some)
        };
        let working = Working::start("閱讀頁的工作", cx);
        self.starting = Some(net::load(window, cx, launch, move |page: &mut Self, result, window, cx| {
            working.finish(cx);
            page.starting = None;
            match result {
                Ok(Some(id)) => {
                    if !session(cx).read(cx).jobs.contains_key(&id) {
                        page.awaiting = Some(id);
                    }
                }
                Ok(None) => {
                    if page.slide == slide && page.editing.editor().is_none() {
                        page.load_note(window, cx);
                    }
                    ui::notify_error("無法開始", "你在別的地方改過這頁筆記，所以沒有重新產生。", window, cx);
                }
                Err(error) => ui::notify_error("無法開始", error, window, cx),
            }
        }));
        cx.notify();
    }

    pub(super) fn conversion(&self, cx: &Context<Self>) -> AnyElement {
        if let Some(job) =
            self.active_job(cx).or_else(|| self.conversion_failed.clone().filter(|job| !jobs::dismissed(&job.id, cx)))
        {
            return div().mx_auto().mt_8().w(px(520.)).child(self.job_card(&job, cx)).into_any_element();
        }
        Empty::new(IconName::FileText, "這份投影片還沒處理")
            .description("先轉成圖片就能開始看，之後再產生筆記也可以。")
            .action(
                ui::primary("convert", "轉換投影片")
                    .disabled(self.busy(cx))
                    .on_click(cx.listener(|page, _, window, cx| page.start_job(ReaderJob::Render, window, cx))),
            )
            .render(cx)
            .into_any_element()
    }

    pub(super) fn job_card(&self, job: &Job, cx: &Context<Self>) -> impl IntoElement + use<> {
        let page = cx.weak_entity();
        jobs::Card {
            job,
            labels: &jobs::LABELS,
            // Even if a full pipeline failed, the reader only retries conversion.
            retry: Some(Rc::new(move |window, cx| {
                let _ = page.update(cx, |page, cx| page.start_job(ReaderJob::Render, window, cx));
            })),
            retrying: self.busy(cx),
            note: None,
            result: Vec::new(),
        }
        .render(cx)
        .mb_4()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_page_job_only_blocks_that_page() {
        let mut job = Job {
            course: "c".into(),
            kind: "review".into(),
            params: json!({"decks":["a"],"slides":[2]}),
            ..Default::default()
        };
        assert!(active(&job, "c", "a", 2));
        assert!(!active(&job, "c", "b", 2));
        assert!(!active(&job, "c", "a", 1));
        assert!(!active(&job, "d", "a", 2));
        job.kind = "pipeline".into();
        job.params = json!({"decks":null});
        assert!(active(&job, "c", "a", 1));
        job.state = JobState::Done;
        assert!(!active(&job, "c", "a", 1));
    }

    #[test]
    fn conversion_retry_is_only_offered_for_the_last_attempt_at_this_deck() {
        let old = Job { course: "c".into(), kind: "pipeline".into(), state: JobState::Failed, ..Default::default() };
        let other = Job { kind: "render".into(), state: JobState::Done, params: json!({"decks":["b"]}), ..old.clone() };
        assert_eq!(failed_conversion(vec![other.clone(), old.clone()], "c", "a"), Some(old.clone()));
        assert!(failed_conversion(vec![other, old], "c", "b").is_none());
    }
}
