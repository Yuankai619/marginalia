//! Scope, past papers, question settings and generating (apps/web/src/components/exam/ExamSetup.tsx).

use std::{path::PathBuf, time::Duration};

use gpui_kit::{
    AppContext as _, Context, Entity, ExternalPaths, IntoElement, ObjectFit, ParentElement as _, PathPromptOptions,
    Render, SharedString, Styled as _, StyledImage as _, Subscription, Task, Window,
    assets::IconName,
    component::{
        Disableable as _, Icon, Sizable as _,
        checkbox::Checkbox,
        input::{Input, InputEvent, InputState, Textarea, TextareaState},
        spinner::Spinner,
    },
    div,
    prelude::*,
    px, relative,
};
use marginalia_client::{CourseDetail, Deck, ExamDetail, ExamOptions, ExamUpload, JobState, QuestionType, UploadFile};

use crate::{
    accounts,
    images::course_image,
    markdown::lightbox,
    net,
    pages::trash,
    session::{client, session, strings},
    theme::tokens,
    ui::{self, Look as _},
};

pub struct Setup {
    course_id: String,
    decks: Vec<Deck>,
    detail: ExamDetail,
    scope: Vec<String>,
    options: ExamOptions,
    count: Entity<InputState>,
    pub minutes: Entity<InputState>,
    text: Entity<TextareaState>,
    /// The generation started here, or one still running from before.
    job: Option<String>,
    saving: Option<Task<()>>,
    uploading: Option<Task<()>>,
    starting: Option<Task<()>>,
    _subscriptions: Vec<Subscription>,
}

impl Setup {
    pub fn new(
        course_id: String,
        course: CourseDetail,
        detail: ExamDetail,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let options = detail.exam.options.clone();
        let number = |value: Option<u32>, placeholder: &'static str, window: &mut Window, cx: &mut Context<Self>| {
            let value = value.map(|value| value.to_string()).unwrap_or_default();
            cx.new(|cx| InputState::new(window, cx).placeholder(placeholder).default_value(value))
        };
        let count = number(options.question_count, "15", window, cx);
        let minutes = number(options.minutes, "60", window, cx);
        let placeholder = strings(cx).paste_placeholder;
        let text = cx.new(|cx| TextareaState::new(window, cx).rows(4).placeholder(placeholder));
        let subscriptions = vec![
            cx.subscribe_in(&count, window, |setup: &mut Self, input, event, window, cx| {
                if let InputEvent::Change = event {
                    setup.options.question_count = whole_number(&input.read(cx).value(), 100);
                    setup.autosave(window, cx);
                }
            }),
            cx.subscribe_in(&minutes, window, |setup: &mut Self, input, event, window, cx| {
                if let InputEvent::Change = event {
                    setup.options.minutes = whole_number(&input.read(cx).value(), 600);
                    setup.autosave(window, cx);
                }
            }),
            cx.subscribe(&text, |_, _, event, cx| {
                if let InputEvent::Change = event {
                    cx.notify();
                }
            }),
            cx.observe(&session(cx), |_, _, cx| cx.notify()),
            cx.observe(&accounts::accounts(cx), |_, _, cx| cx.notify()),
        ];
        let running = session(cx)
            .read(cx)
            .jobs
            .values()
            .find(|job| job.course == course_id && job.exam() == Some(&detail.exam.id) && !job.state.finished());
        Self {
            job: running.map(|job| job.id.clone()),
            course_id,
            decks: course.visible_decks(),
            scope: detail.exam.scope.decks.clone(),
            detail,
            options,
            count,
            minutes,
            text,
            saving: None,
            uploading: None,
            starting: None,
            _subscriptions: subscriptions,
        }
    }

    /// Takes what a finished job changed; choices not saved yet stay.
    pub fn refresh(&mut self, detail: ExamDetail, cx: &mut Context<Self>) {
        self.detail.uploads = detail.uploads;
        self.detail.handout = detail.handout;
        cx.notify();
    }

    fn dirty(&self) -> bool {
        self.scope != self.detail.exam.scope.decks || self.options != self.detail.exam.options
    }

    /// Resolves to whether the settings are saved. Says so only when they are not.
    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Task<bool> {
        let Some(client) = client(cx) else {
            return Task::ready(false);
        };
        let (course, exam) = (self.course_id.clone(), self.detail.exam.id.clone());
        let mut scope = self.detail.exam.scope.clone();
        scope.decks = self.scope.clone();
        let options = self.options.clone();
        let request = net::send(async move { client.update_exam(&course, &exam, &scope, &options).await });
        cx.spawn_in(window, async move |setup, cx| {
            let result = request.await;
            setup
                .update_in(cx, |setup, window, cx| {
                    let s = strings(cx);
                    cx.notify();
                    match result {
                        Ok(exam) => {
                            setup.detail.exam = exam;
                            true
                        }
                        Err(error) => {
                            ui::notify_error(s.save_failed, error, window, cx);
                            false
                        }
                    }
                })
                .unwrap_or(false)
        })
    }

    /// Saves after a change, one request at a time, until nothing is left to save.
    fn autosave(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        cx.notify();
        if self.saving.is_some() {
            return;
        }
        self.saving = Some(cx.spawn_in(window, async move |setup, cx| {
            loop {
                cx.background_executor().timer(Duration::from_millis(400)).await;
                let next = setup.update_in(cx, |setup, window, cx| setup.dirty().then(|| setup.save(window, cx)));
                let Ok(Some(saved)) = next else { break };
                if !saved.await {
                    break;
                }
            }
            let _ = setup.update(cx, |setup, cx| {
                setup.saving = None;
                cx.notify();
            });
        }));
    }

    /// As they are on screen.
    pub fn options(&self) -> &ExamOptions {
        &self.options
    }

    /// Whether leaving now would drop a change.
    pub fn unsaved(&self) -> bool {
        self.dirty()
    }

    /// The user gave the changes up.
    pub fn discard(&mut self, cx: &mut Context<Self>) {
        self.saving = None;
        self.scope = self.detail.exam.scope.decks.clone();
        self.options = self.detail.exam.options.clone();
        cx.notify();
    }

    pub fn save_before_leaving(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Task<bool> {
        self.saving = None;
        self.save(window, cx)
    }

    fn choose_files(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let options = PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some(strings(cx).add_text.into()),
        };
        let chosen = cx.prompt_for_paths(options);
        cx.spawn_in(window, async move |setup, cx| {
            let result = chosen.await;
            let _ = setup.update_in(cx, |setup, window, cx| match result {
                Ok(Ok(Some(paths))) => setup.upload(paths, window, cx),
                Ok(Err(error)) => ui::notify_error("無法開啟檔案視窗", error, window, cx),
                _ => {}
            });
        })
        .detach();
    }

    fn upload(&mut self, paths: Vec<PathBuf>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(client) = client(cx).filter(|_| self.uploading.is_none() && !paths.is_empty()) else {
            return;
        };
        let (course, exam) = (self.course_id.clone(), self.detail.exam.id.clone());
        let files = paths.into_iter().map(UploadFile::Path).collect();
        self.change_uploads(async move { client.upload_exam_files(&course, &exam, files).await }, false, window, cx);
    }

    fn add_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.text.read(cx).value().to_string();
        let Some(client) = client(cx).filter(|_| self.uploading.is_none() && !text.trim().is_empty()) else {
            return;
        };
        let (course, exam) = (self.course_id.clone(), self.detail.exam.id.clone());
        let work = async move {
            client.upload_exam_text(&course, &exam, &text).await?;
            client.exam(&course, &exam).await.map(|detail| detail.uploads)
        };
        self.change_uploads(work, true, window, cx);
    }

    fn remove(&mut self, name: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(client) = client(cx).filter(|_| self.uploading.is_none()) else {
            return;
        };
        let (course, exam) = (self.course_id.clone(), self.detail.exam.id.clone());
        let title = name.clone();
        let work = async move { client.delete_exam_upload(&course, &exam, &name).await };
        self.uploading = Some(net::load(window, cx, work, move |setup: &mut Self, result, window, cx| {
            setup.uploading = None;
            match result {
                Ok(token) => {
                    setup.detail.uploads.retain(|upload| upload.name != title);
                    let setup = cx.entity().downgrade();
                    let changed = std::rc::Rc::new(move |window: &mut Window, cx: &mut gpui_kit::App| {
                        let _ = setup.update(cx, |setup, cx| setup.reload_uploads(window, cx));
                    });
                    trash::deleted(title, token, changed, window, cx);
                }
                Err(error) => ui::notify_error("沒有移除", error, window, cx),
            }
        }));
        cx.notify();
    }

    fn reload_uploads(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(client) = client(cx) else { return };
        let (course, exam) = (self.course_id.clone(), self.detail.exam.id.clone());
        let work = async move { client.exam(&course, &exam).await.map(|detail| detail.uploads) };
        self.change_uploads(work, false, window, cx);
    }

    fn change_uploads(
        &mut self,
        work: impl Future<Output = marginalia_client::Result<Vec<ExamUpload>>> + Send + 'static,
        clear_text: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.uploading = Some(net::load(window, cx, work, move |setup: &mut Self, uploads, window, cx| {
            setup.uploading = None;
            match uploads {
                Ok(uploads) => {
                    setup.detail.uploads = uploads;
                    if clear_text {
                        setup.text.update(cx, |text, cx| text.set_value("", window, cx));
                    }
                }
                Err(error) => ui::notify_error(strings(cx).save_failed, error, window, cx),
            }
        }));
        cx.notify();
    }

    fn start(&mut self, parts: &'static [&'static str], window: &mut Window, cx: &mut Context<Self>) {
        let Some(client) = client(cx) else { return };
        let Some(chosen) = accounts::chosen(cx) else {
            return ui::notify_error(strings(cx).generate_failed, "還沒有登入 Claude 或 Codex", window, cx);
        };
        let saved = if self.dirty() { self.save(window, cx) } else { Task::ready(true) };
        let (course, exam) = (self.course_id.clone(), self.detail.exam.id.clone());
        self.starting = Some(cx.spawn_in(window, async move |setup, cx| {
            let started = if saved.await {
                let request = net::send(async move {
                    let effort = Some(chosen.effort.as_str()).filter(|effort| !effort.is_empty());
                    client.start_exam(&course, &exam, parts, &chosen.account.id, Some(&chosen.model.id), effort).await
                });
                Some(request.await)
            } else {
                None
            };
            let _ = setup.update_in(cx, |setup, window, cx| {
                setup.starting = None;
                match started {
                    Some(Ok(id)) => setup.job = Some(id),
                    Some(Err(error)) => ui::notify_error(strings(cx).generate_failed, error, window, cx),
                    None => {}
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn scope(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let (t, s) = (*tokens(cx), strings(cx));
        let rows: Vec<_> = self
            .decks
            .iter()
            .map(|deck| {
                let id = deck.id.clone();
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .w(relative(0.5))
                    .rounded(px(6.))
                    .px_2p5()
                    .py_1p5()
                    .hover(|style| style.bg(t.muted))
                    .child(
                        div().flex_1().min_w_0().overflow_hidden().child(
                            Checkbox::new(SharedString::from(format!("scope-{id}")))
                                .label(deck.title.clone())
                                .checked(self.scope.contains(&id))
                                .on_change(cx.listener(move |setup, checked: &bool, window, cx| {
                                    let (decks, old) = (&setup.decks, &setup.scope);
                                    let wanted = |deck: &&Deck| {
                                        if deck.id == id { *checked } else { old.contains(&deck.id) }
                                    };
                                    setup.scope = decks.iter().filter(wanted).map(|deck| deck.id.clone()).collect();
                                    setup.autosave(window, cx);
                                })),
                        ),
                    )
                    .children(deck.slide_count.map(|count| div().font_px(12.).quiet(cx).child(count.to_string())))
            })
            .collect();
        let count = if self.scope.is_empty() { self.decks.len() } else { self.scope.len() };
        panel(s.scope, Some(s.scope_hint), cx)
            .child(
                div()
                    .id("scope")
                    .flex()
                    .flex_wrap()
                    .max_h(px(288.))
                    .overflow_y_scroll()
                    .rounded(px(8.))
                    .border_1()
                    .border_color(t.border)
                    .p_1()
                    .children(rows),
            )
            .child(div().mt_2().font_px(12.).quiet(cx).child(s.selected_decks(count)))
    }

    fn papers(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let (t, s) = (*tokens(cx), strings(cx));
        let busy = self.uploading.is_some();
        let uploads: Vec<_> =
            self.detail.uploads.iter().enumerate().map(|(n, upload)| self.paper(n, upload, cx)).collect();
        panel(s.past_papers, Some(s.past_papers_hint), cx)
            .child(
                div()
                    .id("papers")
                    .flex()
                    .items_center()
                    .gap_3()
                    .rounded(px(8.))
                    .border_1()
                    .border_dashed()
                    .border_color(t.border)
                    .px_4()
                    .py_4()
                    .drag_over::<ExternalPaths>(move |style, _, _, _| style.border_color(t.brand).bg(t.brand_soft))
                    .on_drop(cx.listener(|setup, paths: &ExternalPaths, window, cx| {
                        setup.upload(paths.paths().to_vec(), window, cx)
                    }))
                    .child(Icon::new(IconName::FileUp).size(px(20.)).text_color(t.muted_foreground))
                    .child(
                        ui::outline("choose-papers", s.choose_files)
                            .small()
                            .loading(busy)
                            .disabled(busy)
                            .on_click(cx.listener(|setup, _, window, cx| setup.choose_files(window, cx))),
                    ),
            )
            .child(div().mt_3().mb_1p5().font_px(12.5).medium().child(s.paste_text))
            .child(Textarea::new(&self.text).aria_label(s.paste_text).text_size(px(13.5)))
            .child(
                div().mt_2().flex().justify_end().child(
                    ui::outline("add-text", s.add_text)
                        .small()
                        .disabled(busy || self.text.read(cx).value().trim().is_empty())
                        .on_click(cx.listener(|setup, _, window, cx| setup.add_text(window, cx))),
                ),
            )
            .child(if uploads.is_empty() {
                div().mt_3().font_px(12.5).quiet(cx).child(s.no_uploads).into_any_element()
            } else {
                div().mt_3().grid().grid_cols(4).gap_2().children(uploads).into_any_element()
            })
    }

    fn paper(&self, n: usize, upload: &ExamUpload, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let (t, s) = (*tokens(cx), strings(cx));
        let image = upload.kind == "image";
        let (name, url) = (upload.name.clone(), upload.url.clone());
        let file = session(cx)
            .read(cx)
            .courses()
            .join(&self.course_id)
            .join("exams")
            .join(&self.detail.exam.id)
            .join("uploads")
            .join(&name);
        let open = {
            let (name, url) = (name.clone(), url.clone());
            move |_: &gpui_kit::ClickEvent, window: &mut Window, cx: &mut gpui_kit::App| {
                if image {
                    let url = url.clone();
                    lightbox(name.clone(), move || course_image(url.clone()), window, cx);
                } else {
                    cx.open_with_system(&file);
                }
            }
        };
        let label = format!("{} {name}", s.remove);
        div()
            .overflow_hidden()
            .rounded(px(8.))
            .border_1()
            .border_color(t.border)
            .bg(t.muted)
            .child(
                ui::pressable(("paper", n), name.clone(), cx, open)
                    .flex()
                    .items_center()
                    .justify_center()
                    .h(px(130.))
                    .w_full()
                    .map(|cell| {
                        if image {
                            cell.child(course_image(url).size_full().object_fit(ObjectFit::Cover))
                        } else {
                            cell.child(Icon::new(IconName::FileText).size(px(24.)).text_color(t.muted_foreground))
                        }
                    }),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .border_t_1()
                    .border_color(t.hairline)
                    .bg(t.card)
                    .pl_2()
                    .pr_1()
                    .py_0p5()
                    .child(div().flex_1().min_w_0().truncate().font_px(11.5).child(name.clone()))
                    .child(
                        ui::tool(("remove-paper", n), IconName::Trash, label)
                            .xsmall()
                            .on_click(cx.listener(move |setup, _, window, cx| setup.remove(name.clone(), window, cx))),
                    ),
            )
    }

    fn question_settings(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let s = strings(cx);
        let number = |label: &'static str, input: &Entity<InputState>| {
            div()
                .w(px(150.))
                .child(div().mb_1p5().font_px(12.5).medium().child(label))
                .child(Input::new(input).aria_label(label).w(px(112.)))
        };
        let chosen = self.options.types.clone().unwrap_or(QuestionType::ALL.to_vec());
        let types = QuestionType::ALL.map(|kind| {
            let chosen = chosen.clone();
            Checkbox::new(("type", kind as usize)).label(s.type_name(kind)).checked(chosen.contains(&kind)).on_change(
                cx.listener(move |setup, checked: &bool, window, cx| {
                    let next: Vec<_> = QuestionType::ALL
                        .into_iter()
                        .filter(|&other| if other == kind { *checked } else { chosen.contains(&other) })
                        .collect();
                    // At least one type has to stay.
                    if !next.is_empty() {
                        setup.options.types = Some(next);
                    }
                    setup.autosave(window, cx);
                }),
            )
        });
        panel(s.options, None, cx)
            .child(
                div()
                    .flex()
                    .gap_4()
                    .child(number(s.question_count, &self.count))
                    .child(number(s.minutes, &self.minutes)),
            )
            .child(div().mt_3().mb_1p5().font_px(12.5).medium().child(s.types))
            .child(div().flex().flex_wrap().gap_x_4().gap_y_2().children(types))
    }

    fn generate(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let (t, s) = (*tokens(cx), strings(cx));
        let shared = session(cx);
        let job = self.job.as_ref().map(|id| shared.read(cx).jobs.get(id).cloned());
        let running = self.starting.is_some()
            || matches!(&job, Some(job) if job.as_ref().is_none_or(|job| !job.state.finished()));
        let connect = |_: &mut Window, cx: &mut gpui_kit::App| {
            accounts::accounts(cx).update(cx, |accounts, cx| accounts.reload(cx))
        };
        let progress = job.map(|job| {
            let job = job.unwrap_or_default();
            let share = if job.state == JobState::Done { 1. } else { job.progress.clamp(0., 1.) };
            let (icon, text) = match job.state {
                JobState::Done => (
                    ui::icon(IconName::CircleCheck).text_color(t.success).into_any_element(),
                    [s.generated, &job.message]
                        .into_iter()
                        .filter(|part| !part.is_empty())
                        .collect::<Vec<_>>()
                        .join("："),
                ),
                JobState::Failed | JobState::Cancelled => (
                    ui::icon(IconName::CircleAlert).text_color(t.danger).into_any_element(),
                    [Some(s.generate_failed), job.error.as_deref()]
                        .into_iter()
                        .flatten()
                        .collect::<Vec<_>>()
                        .join("："),
                ),
                _ => (
                    Spinner::new().small().color(t.brand).into_any_element(),
                    if job.message.is_empty() { s.generating.to_owned() } else { job.message.clone() },
                ),
            };
            let cancel = (!job.state.finished() && !job.id.is_empty()).then(|| {
                let id = job.id.clone();
                ui::ghost("cancel-job", s.cancel).xsmall().on_click(move |_, _, cx| {
                    let (Some(client), id) = (client(cx), id.clone()) else {
                        return;
                    };
                    cx.background_spawn(async move {
                        if let Err(error) = net::send(async move { client.cancel_job(&id).await }).await {
                            log::warn!("could not cancel: {error}");
                        }
                    })
                    .detach();
                })
            });
            div()
                .mt_4()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .font_px(13.)
                        .child(icon)
                        .child(div().flex_1().min_w_0().child(text))
                        .child(div().font_px(12.).quiet(cx).child(format!("{}%", (share * 100.).round())))
                        .children(cancel),
                )
                .child(
                    div()
                        .mt_2()
                        .h(px(4.))
                        .overflow_hidden()
                        .rounded_full()
                        .bg(t.muted)
                        .child(div().h_full().rounded_full().bg(t.brand).w(relative(share.max(0.02)))),
                )
        });
        let chosen = accounts::chosen(cx);
        let service = chosen.as_ref().map(|chosen| accounts::provider_name(&chosen.account.provider));
        let menu = accounts::model_menu(running, connect, cx);
        panel(s.generate, Some(s.generate_hint), cx)
            .children(service.map(|service| {
                div().mt(px(-8.)).mb_3().font_px(12.5).quiet(cx).child(if crate::session::settings(cx).english_exams {
                    format!("What it reads is sent to {service} through your own login.")
                } else {
                    format!("讀到的內容會透過你自己的登入送到 {service}。")
                })
            }))
            .child(match menu {
                Some(menu) => div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .child(menu)
                    .child(div().flex_1())
                    .child(
                        ui::ghost("only-handout", s.generate_handout)
                            .small()
                            .disabled(running)
                            .on_click(cx.listener(|setup, _, window, cx| setup.start(&["handout"], window, cx))),
                    )
                    .child(
                        ui::ghost("only-quiz", s.generate_quiz)
                            .small()
                            .disabled(running)
                            .on_click(cx.listener(|setup, _, window, cx| setup.start(&["quiz"], window, cx))),
                    )
                    .child(
                        ui::primary("generate", s.generate)
                            .icon(Icon::new(IconName::Sparkles))
                            .disabled(running)
                            .on_click(
                                cx.listener(|setup, _, window, cx| setup.start(&["handout", "quiz"], window, cx)),
                            ),
                    )
                    .into_any_element(),
                None => accounts::connect_view(cx).into_any_element(),
            })
            .children(progress)
    }
}

fn panel(title: &'static str, hint: Option<&'static str>, cx: &gpui_kit::App) -> gpui_kit::Div {
    div()
        .card(cx)
        .p_5()
        .child(div().font_px(15.).strong().child(title))
        .children(hint.map(|hint| div().mt_1().font_px(12.5).quiet(cx).child(hint)))
        .child(div().h(px(14.)))
}

/// 1 to `max`; anything that is not a number counts as empty.
fn whole_number(text: &str, max: u32) -> Option<u32> {
    let digits: String = text
        .trim()
        .chars()
        .map(|c| if ('０'..='９').contains(&c) { (c as u32 - '０' as u32 + '0' as u32) as u8 as char } else { c })
        .collect();
    digits.parse::<u32>().ok().map(|number| number.clamp(1, max))
}

impl Render for Setup {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div().id("setup").size_full().overflow_y_scroll().child(
            div()
                .mx_auto()
                .w_full()
                .max_w(px(896.))
                .flex()
                .flex_col()
                .gap_5()
                .px_6()
                .py_8()
                .child(self.scope(cx))
                .child(self.papers(cx))
                .child(self.question_settings(cx))
                .child(self.generate(cx)),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::whole_number;

    #[test]
    fn numbers_are_kept_in_range() {
        assert_eq!(
            (whole_number("15", 100), whole_number("0", 100), whole_number("999", 100)),
            (Some(15), Some(1), Some(100))
        );
        assert_eq!((whole_number("３０", 100), whole_number("", 100), whole_number("一", 100)), (Some(30), None, None));
    }
}
