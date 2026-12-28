//! What a background job looks like to the reader: the wording, and the card the course, reader and exam pages share
//! (apps/web/src/lib/job-view.ts, components/course/JobCard.tsx).

use std::rc::Rc;

use gpui_kit::{
    AnyElement, App, IntoElement, ParentElement as _, SharedString, Styled as _, Window,
    assets::IconName,
    component::{Disableable as _, Icon, Sizable as _, spinner::Spinner},
    div,
    prelude::*,
    px, relative,
};
use marginalia_client::{Job, JobState};

use crate::{
    clock, net,
    session::{self, client},
    theme::tokens,
    ui::{self, Look as _},
};

/// The steps of a note-writing job: how its messages begin, the reader's word for it, and where it starts. The pipeline
/// reports one overall fraction and a message that begins with the step (server pipeline.py).
const STEPS: [(&str, &str, f32); 5] = [
    ("掃描教材", "整理檔案", 0.),
    ("轉出投影片", "轉換投影片", 0.05),
    ("對齊影片", "比對錄影", 0.35),
    ("轉錄影片", "語音轉文字", 0.6),
    ("產生筆記", "寫筆記", 0.85),
];

#[derive(Clone, Copy, Debug, PartialEq)]
enum Phase {
    Done,
    Running,
    Failed,
    Waiting,
}

/// Other kinds of job have a single step: no list.
fn phases(job: &Job) -> Vec<(&'static str, Phase)> {
    if job.kind != "pipeline" {
        return Vec::new();
    }
    let review = job.params.pointer("/options/review").and_then(|on| on.as_bool()) == Some(true);
    let share = if review { 0.8 } else { 1. };
    let mut steps: Vec<_> = STEPS.iter().map(|(prefix, label, from)| (*prefix, *label, from * share)).collect();
    if review {
        steps.push(("檢查筆記", "檢查筆記", 0.8));
    }
    let named = steps.iter().position(|(prefix, ..)| job.message.starts_with(prefix));
    let current = named.or_else(|| steps.iter().rposition(|(.., from)| job.progress >= *from)).unwrap_or(0);
    let state = |n: usize| match job.state {
        JobState::Done => Phase::Done,
        _ if n < current => Phase::Done,
        JobState::Queued => Phase::Waiting,
        _ if n > current => Phase::Waiting,
        JobState::Running => Phase::Running,
        _ => Phase::Failed,
    };
    steps.iter().enumerate().map(|(n, (_, label, _))| (*label, state(n))).collect()
}

/// The part of the message after the step's name, as 「第一週：投影片 3/8」.
pub fn detail(job: &Job) -> String {
    if job.state == JobState::Queued {
        return "排隊中，前一個工作完成後就會開始".into();
    }
    let step = STEPS.iter().find_map(|(prefix, ..)| job.message.strip_prefix(prefix));
    let text = step.unwrap_or(&job.message);
    let text = text.strip_prefix("檢查筆記：").unwrap_or(text);
    let text = text.strip_prefix("：").unwrap_or(text).replace("審稿", "檢查");
    // Between two steps the server says only 「完成」, which beside a moving bar reads as if the job were over.
    if text == "完成" { "準備下一步".into() } else { text }
}

fn known(kind: &str) -> Option<&'static str> {
    Some(match kind {
        "pipeline" => "產生筆記",
        "render" => "轉換投影片",
        "generate" => "寫筆記",
        "review" => "檢查筆記",
        "exam" => "產生講義與模擬考",
        "export" => "匯出網站",
        "recording" => "處理錄製",
        _ => return None,
    })
}

/// Whether the course page can have it done again.
pub fn retryable(job: &Job) -> bool {
    known(&job.kind).is_some() && (job.kind != "recording" || job.recording().is_some())
}

fn title(job: &Job) -> String {
    let name = known(&job.kind).unwrap_or("處理教材");
    match job.state {
        JobState::Done => format!("{name}完成"),
        JobState::Failed => format!("{name}沒有完成"),
        JobState::Cancelled => format!("已取消{name}"),
        _ => format!("正在{name}"),
    }
}

/// 「已跑 3 分鐘」 since the job started, so a long run shows that time is passing.
pub fn elapsed(seconds: u64) -> Option<String> {
    match seconds / 60 {
        0 => None,
        minutes @ 1..60 => Some(format!("已跑 {minutes} 分鐘")),
        minutes => Some(format!("已跑 {} 小時 {} 分鐘", minutes / 60, minutes % 60)),
    }
}

/// The exam pages come in two languages; everything else uses the default.
pub struct Labels {
    pub title: fn(&Job) -> String,
    pub cancel: &'static str,
    pub retry: &'static str,
    pub close: &'static str,
    pub cancelled: &'static str,
}

pub const LABELS: Labels = Labels {
    title,
    cancel: "取消",
    retry: "再試一次",
    close: "關閉這則訊息",
    cancelled: "已經完成的部分都還在，再試一次就會接著做。",
};

fn cancel(job: &str, window: &mut Window, cx: &mut App) {
    let Some(client) = client(cx) else { return };
    let job = job.to_owned();
    // The answer arrives as a job event.
    let request = net::send(async move { client.cancel_job(&job).await });
    window
        .spawn(cx, async move |cx| {
            if let Err(error) = request.await {
                let _ = cx.update(|window, cx| ui::notify_error("取消失敗", error, window, cx));
            }
        })
        .detach();
}

/// Never shows the card of this finished job again, also after a restart.
pub fn dismiss(job: &str, cx: &mut App) {
    session::configure(cx, |settings| {
        settings.dismissed.push(job.to_owned());
        let extra = settings.dismissed.len().saturating_sub(50);
        settings.dismissed.drain(..extra);
    });
}

pub fn dismissed(job: &str, cx: &App) -> bool {
    session::settings(cx).dismissed.iter().any(|known| known == job)
}

type Act = dyn Fn(&mut Window, &mut App);

/// One background job: what it is doing, for how long, and what to do when it stops.
pub struct Card<'a> {
    pub job: &'a Job,
    pub labels: &'a Labels,
    /// After it failed or was cancelled.
    pub retry: Option<Rc<Act>>,
    /// The request to do it again is on its way.
    pub retrying: bool,
    /// What to say about a finished one.
    pub note: Option<String>,
    /// Where to go once it is done.
    pub result: Vec<AnyElement>,
}

impl Card<'_> {
    pub fn render(self, cx: &App) -> gpui_kit::Div {
        let t = *tokens(cx);
        let Self { job, labels, retry, retrying, note, result } = self;
        let id = |what: &str| SharedString::from(format!("{what}-{}", job.id));
        let (done, failed) = (job.state == JobState::Done, job.state == JobState::Failed);
        let active = !job.state.finished();
        let mark = |name, color| Icon::new(name).size(px(16.)).text_color(color).into_any_element();
        let mark = match job.state {
            JobState::Done => mark(IconName::CircleCheck, t.success),
            JobState::Failed => mark(IconName::CircleAlert, t.danger),
            JobState::Cancelled => mark(IconName::CircleAlert, t.muted_foreground),
            _ => Spinner::new().small().color(t.brand).into_any_element(),
        };
        let what = match job.state {
            JobState::Done => note,
            JobState::Cancelled => Some(labels.cancelled.to_owned()),
            JobState::Failed => {
                Some(job.error.clone().filter(|why| !why.is_empty()).unwrap_or_else(|| job.message.clone()))
            }
            _ => Some(detail(job)),
        };
        let time = job.started_at.as_deref().filter(|_| job.state == JobState::Running).map(clock::seconds_since);
        let percent = (job.progress * 100.).round();
        let phases = if done { Vec::new() } else { phases(job) };
        let (cancelled, closed) = (job.id.clone(), job.id.clone());
        let row = div()
            .flex()
            .items_start()
            .gap_2p5()
            .child(div().mt_0p5().child(mark))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(div().font_px(13.5).medium().child((labels.title)(job)))
                    .children(what.map(|what| div().mt_0p5().font_px(12.5).quiet(cx).child(what))),
            )
            .when(active, |row| {
                row.child(
                    div()
                        .flex_shrink_0()
                        .text_right()
                        .font_px(12.5)
                        .quiet(cx)
                        .child(format!("{percent}%"))
                        .children(time.and_then(elapsed).map(|time| div().child(time))),
                )
                .child(
                    ui::outline(id("cancel-job"), labels.cancel)
                        .small()
                        .disabled(job.message.starts_with("取消中"))
                        .on_click(move |_, window, cx| cancel(&cancelled, window, cx)),
                )
            })
            .when(!active && !done, |row| {
                row.children(retry.map(|retry| {
                    ui::outline(id("retry-job"), labels.retry)
                        .small()
                        .icon(IconName::RotateCw)
                        .disabled(retrying)
                        .on_click(move |_, window, cx| retry(window, cx))
                }))
            })
            .when(!active, |row| {
                row.child(
                    ui::tool(id("close-job"), IconName::X, labels.close).on_click(move |_, _, cx| dismiss(&closed, cx)),
                )
            });
        div()
            .card(cx)
            .when(failed, |card| card.border_color(t.danger.opacity(0.4)))
            .p_4()
            .child(row)
            .when(active, |card| card.child(bar((labels.title)(job), job.progress, cx).mt_3()))
            .when(!phases.is_empty(), |card| {
                card.child(div().mt_3().flex().flex_wrap().gap_x_4().gap_y_1().font_px(12.).children(
                    phases.into_iter().map(|(label, state)| {
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .quiet(cx)
                            .when(state == Phase::Running, |step| step.medium().text_color(t.foreground))
                            .when(state == Phase::Failed && failed, |step| step.medium().text_color(t.danger))
                            .children(
                                (state == Phase::Done)
                                    .then(|| Icon::new(IconName::Check).size(px(12.)).text_color(t.success)),
                            )
                            .child(label)
                    }),
                ))
            })
            .when(done && !result.is_empty(), |card| {
                card.child(div().mt_3().ml(px(26.)).flex().gap_2().children(result))
            })
    }
}

/// How far something is, from 0 to 1.
pub fn bar(label: impl Into<SharedString>, fraction: f32, cx: &App) -> gpui_kit::Stateful<gpui_kit::Div> {
    let t = tokens(cx);
    let label = label.into();
    div()
        .id(SharedString::from(format!("bar-{label}")))
        .role(gpui_kit::Role::ProgressIndicator)
        .aria_label(label)
        .h(px(4.))
        .rounded_full()
        .overflow_hidden()
        .bg(t.muted)
        .child(div().h_full().w(relative(fraction.clamp(0.02, 1.))).rounded_full().bg(t.brand))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn job(value: serde_json::Value) -> Job {
        let mut job = json!({ "id": "a", "course": "c", "kind": "pipeline", "state": "running" });
        job.as_object_mut().unwrap().extend(value.as_object().unwrap().clone());
        serde_json::from_value(job).unwrap()
    }

    // As apps/web/tests/job-view.test.mjs.
    #[test]
    fn a_job_is_named_after_what_it_does_and_how_it_ended() {
        let named = |kind: &str, state: &str| title(&job(json!({ "kind": kind, "state": state })));
        assert_eq!(named("pipeline", "running"), "正在產生筆記");
        assert_eq!(named("exam", "done"), "產生講義與模擬考完成");
        assert_eq!(named("recording", "failed"), "處理錄製沒有完成");
        assert_eq!(named("export", "cancelled"), "已取消匯出網站");
        assert_eq!(named("scan", "queued"), "正在處理教材");
    }

    #[test]
    fn the_steps_follow_the_message_and_then_the_progress() {
        let now = |value| {
            let phases = phases(&job(value));
            phases.iter().find(|(_, state)| *state != Phase::Done).copied()
        };
        assert_eq!(now(json!({ "message": "轉錄影片：第一週：3/8" })), Some(("語音轉文字", Phase::Running)));
        assert_eq!(now(json!({ "message": "?", "progress": 0.4 })), Some(("比對錄影", Phase::Running)));
        assert_eq!(
            now(json!({ "message": "執行失敗", "progress": 0.9, "state": "failed" })),
            Some(("寫筆記", Phase::Failed))
        );
        assert_eq!(now(json!({ "state": "queued" })), Some(("整理檔案", Phase::Waiting)));
        assert_eq!(now(json!({ "state": "done" })), None);
        let reviewed = json!({ "message": "檢查筆記：第 1/3 頁", "params": { "options": { "review": true } } });
        assert_eq!(now(reviewed), Some(("檢查筆記", Phase::Running)));
        assert_eq!(phases(&job(json!({ "kind": "export" }))).len(), 0);
    }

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
        assert_eq!(phases(&job).last().copied(), Some(("檢查筆記", Phase::Running)));
        job.message = "產生筆記：第 3 頁".into();
        assert_eq!(detail(&job), "第 3 頁");
        assert_eq!(phases(&job).get(4).copied(), Some(("寫筆記", Phase::Running)));
        job.params = json!({});
        assert_eq!(phases(&job).len(), 5);
    }

    #[test]
    fn the_detail_leaves_out_what_the_steps_already_say() {
        let detail = |message: &str| detail(&job(json!({ "message": message })));
        assert_eq!(detail("轉錄影片：第一週：3/8"), "第一週：3/8");
        assert_eq!(detail("檢查筆記：審稿 2/9"), "檢查 2/9");
        assert_eq!(detail("對齊影片：完成"), "準備下一步");
        assert_eq!(super::detail(&job(json!({ "state": "queued" }))), "排隊中，前一個工作完成後就會開始");
    }

    #[test]
    fn long_runs_say_how_long() {
        assert_eq!(elapsed(59), None);
        assert_eq!(elapsed(60 * 5).as_deref(), Some("已跑 5 分鐘"));
        assert_eq!(elapsed(3600 + 60 * 2).as_deref(), Some("已跑 1 小時 2 分鐘"));
    }
}
