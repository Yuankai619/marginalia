//! Jobs for this deck or this page. Converting slides never starts the note pipeline.

use gpui_kit::{
    AnyElement, App, Context, IntoElement, ParentElement as _, Styled as _, Window,
    assets::IconName,
    component::{Disableable as _, Icon, Sizable as _},
    div,
    prelude::*,
    px, relative,
};
use marginalia_client::{Job, JobState, NoteStatus, ReaderJob};

use super::ReaderPage;
use crate::{
    clock, net,
    session::{Working, client, session},
    theme::tokens,
    ui::{self, Empty, Look as _},
};

// The pipeline reports one overall fraction, with the step at the start of each message (web's job-view.ts).
const PHASES: [(&str, &str, f32); 6] = [
    ("掃描教材", "整理檔案", 0.),
    ("轉出投影片", "轉換投影片", 0.05),
    ("對齊影片", "比對錄影", 0.35),
    ("轉錄影片", "語音轉文字", 0.60),
    ("產生筆記", "寫筆記", 0.85),
    ("檢查筆記", "檢查筆記", 1.),
];

fn detail(job: &Job) -> String {
    match job.state {
        JobState::Failed => return job.error.as_ref().filter(|s| !s.is_empty()).unwrap_or(&job.message).clone(),
        JobState::Queued => return "排隊中，前一個工作完成後就會開始".into(),
        _ => {}
    }
    let text = PHASES
        .iter()
        .find_map(|(prefix, ..)| job.message.strip_prefix(prefix))
        .unwrap_or(&job.message)
        .trim_start_matches('：');
    if text == "完成" { "準備下一步".into() } else { text.replace("審稿", "檢查") }
}

fn phases(job: &Job) -> impl Iterator<Item = (&'static str, JobState)> + use<> {
    let review = job.params["options"]["review"] == true;
    let steps = &PHASES[..if review { 6 } else { 5 }];
    let fraction = if review { 0.8 } else { 1. };
    let current = steps
        .iter()
        .position(|(prefix, ..)| job.message.starts_with(prefix))
        .or_else(|| steps.iter().rposition(|(_, _, at)| job.progress >= at * fraction))
        .unwrap_or_default();
    let state = job.state;
    steps.iter().enumerate().map(move |(i, (_, label, _))| {
        let step = match i.cmp(&current) {
            std::cmp::Ordering::Less => JobState::Done,
            std::cmp::Ordering::Equal => state,
            std::cmp::Ordering::Greater => JobState::Queued,
        };
        (*label, step)
    })
}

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
        if let Some(job) = self.active_job(cx).or_else(|| self.conversion_failed.clone()) {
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
        let t = *tokens(cx);
        let name = match job.kind.as_str() {
            "render" => "轉換投影片",
            "generate" => "寫筆記",
            "review" => "檢查筆記",
            _ => "產生筆記",
        };
        let failed = job.state == JobState::Failed;
        let title = if failed { format!("{name}沒有完成") } else { format!("正在{name}") };
        let message = detail(job);
        let elapsed = job
            .started_at
            .as_deref()
            .filter(|_| job.state == JobState::Running)
            .map(clock::seconds_since)
            .and_then(crate::pages::course::elapsed);
        let id = job.id.clone();
        let action = if failed {
            ui::outline("retry-conversion", "再試一次")
                .small()
                .icon(Icon::new(IconName::RotateCw))
                .disabled(self.busy(cx))
                .on_click(cx.listener(|page, _, window, cx| page.start_job(ReaderJob::Render, window, cx)))
        } else {
            ui::outline("cancel-job", "取消").small().disabled(job.message.starts_with("取消中")).on_click(
                move |_, window, cx| {
                    let Some(client) = client(cx) else { return };
                    let id = id.clone();
                    let request = net::send(async move { client.cancel_job(&id).await });
                    window
                        .spawn(cx, async move |cx| {
                            if let Err(error) = request.await {
                                let _ = cx.update(|window, cx| ui::notify_error("取消失敗", error, window, cx));
                            }
                        })
                        .detach();
                },
            )
        };
        let progress = job.progress.clamp(0., 1.);
        div()
            .card(cx)
            .mb_4()
            .p_3()
            .when(failed, |card| card.border_color(t.danger.opacity(0.5)))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(div().flex_1().min_w_0().font_px(13.5).medium().child(title))
                    .when(!failed, |row| {
                        row.children(elapsed.map(|text| div().quiet(cx).font_px(12.).child(text)))
                            .child(div().quiet(cx).font_px(12.).child(format!("{:.0}%", progress * 100.)))
                    })
                    .child(action),
            )
            .when(!message.is_empty(), |card| card.child(div().mt_1().quiet(cx).font_px(12.5).child(message)))
            .when(!failed, |card| {
                card.child(
                    div()
                        .mt_2()
                        .h(px(4.))
                        .bg(t.muted)
                        .child(div().h_full().bg(t.brand).w(relative(progress.max(0.02)))),
                )
            })
            .when(job.kind == "pipeline", |card| {
                card.child(div().mt_2().flex().flex_wrap().gap_2().children(phases(job).map(|(label, state)| {
                    div()
                        .flex()
                        .items_center()
                        .gap_1()
                        .font_px(12.)
                        .quiet(cx)
                        .when(state == JobState::Running, |step| step.text_color(t.foreground).medium())
                        .when(state == JobState::Done, |step| {
                            step.child(ui::icon(IconName::Check).text_color(t.success))
                        })
                        .when(state == JobState::Failed, |step| step.text_color(t.danger))
                        .child(label)
                })))
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn pipeline_progress_accounts_for_the_optional_review() {
        let mut job = Job {
            kind: "pipeline".into(),
            state: JobState::Running,
            progress: 0.81,
            message: "完成".into(),
            params: json!({"options":{"review":true}}),
            ..Default::default()
        };
        assert_eq!(detail(&job), "準備下一步");
        assert_eq!(phases(&job).last(), Some(("檢查筆記", JobState::Running)));
        job.message = "產生筆記：第 3 頁".into();
        assert_eq!(detail(&job), "第 3 頁");
        assert_eq!(phases(&job).nth(4), Some(("寫筆記", JobState::Running)));
        job.params = json!({});
        assert_eq!(phases(&job).count(), 5);
    }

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
