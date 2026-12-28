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
    },
    div,
    prelude::*,
    px, relative,
};
use marginalia_client::{CourseDetail, Deck, ExamDetail, ExamOptions, ExamScope, ExamUpload, QuestionType, UploadFile};

use crate::{
    accounts,
    images::course_image,
    markdown::lightbox,
    net,
    pages::trash,
    session::{Owner, client, configure, session, settings, strings},
    theme::{mix, tokens},
    ui::{self, Look as _},
};

/// Which decks an exam is about. On disk no deck at all means the whole course.
#[derive(Clone, Debug, PartialEq)]
struct Scope {
    picked: Vec<String>,
    /// In the scope, but hidden or deleted since.
    away: Vec<String>,
}

impl Scope {
    fn new(saved: &[String], shown: &[String]) -> Self {
        let picked = shown.iter().filter(|id| saved.is_empty() || saved.contains(id)).cloned().collect();
        Self { picked, away: saved.iter().filter(|id| !shown.contains(id)).cloned().collect() }
    }

    fn saved(&self, shown: &[String]) -> Vec<String> {
        if self.picked.len() == shown.len() && self.away.is_empty() {
            return Vec::new();
        }
        self.picked.iter().chain(&self.away).cloned().collect()
    }
}

/// What the user changed here and is not saved yet; everything else shows what is on disk.
#[derive(Clone, Debug, Default, PartialEq)]
struct Edit {
    scope: Option<Scope>,
    options: Option<ExamOptions>,
}

pub struct Setup {
    course_id: String,
    /// Names the exam for pasted text that was not added yet.
    key: Option<String>,
    decks: Vec<Deck>,
    /// The course's decks with their titles, also the hidden ones.
    titles: Vec<(String, String)>,
    detail: ExamDetail,
    edit: Edit,
    count: Entity<InputState>,
    pub minutes: Entity<InputState>,
    pub text: Entity<TextareaState>,
    /// The generation started here; it may not have been heard of yet.
    job: Option<String>,
    saving: Option<Task<()>>,
    /// The last change could not be saved.
    failed: bool,
    uploading: Option<Task<()>>,
    starting: Option<Task<()>>,
    _subscriptions: Vec<Subscription>,
}

impl Setup {
    pub fn new(
        course_id: String,
        owner: Option<Owner>,
        course: CourseDetail,
        detail: ExamDetail,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let options = &detail.exam.options;
        let number = |value: Option<u32>, placeholder: &'static str, window: &mut Window, cx: &mut Context<Self>| {
            let value = value.map(|value| value.to_string()).unwrap_or_default();
            cx.new(|cx| InputState::new(window, cx).placeholder(placeholder).default_value(value))
        };
        let count = number(options.question_count, "15", window, cx);
        let minutes = number(options.minutes, "60", window, cx);
        let placeholder = strings(cx).paste_placeholder;
        let key = owner.map(|exam| exam.key("paste/", ""));
        let pasted = key.as_ref().and_then(|key| settings(cx).pasted.get(key)).cloned().unwrap_or_default();
        let text = cx.new(|cx| TextareaState::new(window, cx).rows(4).placeholder(placeholder).default_value(pasted));
        let subscriptions = vec![
            cx.subscribe_in(&count, window, |setup: &mut Self, input, event, window, cx| {
                if let InputEvent::Change = event {
                    let value = whole_number(&input.read(cx).value(), 100);
                    setup.change_options(|options| options.question_count = value, window, cx);
                }
            }),
            cx.subscribe_in(&minutes, window, |setup: &mut Self, input, event, window, cx| {
                if let InputEvent::Change = event {
                    let value = whole_number(&input.read(cx).value(), 600);
                    setup.change_options(|options| options.minutes = value, window, cx);
                }
            }),
            cx.subscribe(&text, |setup: &mut Self, text, event, cx| {
                if let InputEvent::Change = event {
                    setup.keep_text(text.read(cx).value().to_string(), cx);
                    cx.notify();
                }
            }),
            cx.observe(&session(cx), |_, _, cx| cx.notify()),
            cx.observe(&accounts::accounts(cx), |_, _, cx| cx.notify()),
        ];
        Self {
            job: None,
            course_id,
            key,
            titles: course.decks.iter().map(|deck| (deck.id.clone(), deck.title.clone())).collect(),
            decks: course.visible_decks(),
            detail,
            edit: Edit::default(),
            count,
            minutes,
            text,
            saving: None,
            failed: false,
            uploading: None,
            starting: None,
            _subscriptions: subscriptions,
        }
    }

    fn keep_text(&self, text: String, cx: &mut Context<Self>) {
        let Some(key) = self.key.clone() else { return };
        configure(cx, |settings| {
            if text.trim().is_empty() {
                settings.pasted.remove(&key);
            } else {
                settings.pasted.insert(key, text);
            }
        });
    }

    fn shown(&self) -> Vec<String> {
        self.decks.iter().map(|deck| deck.id.clone()).collect()
    }

    fn saved_scope(&self) -> Scope {
        Scope::new(&self.detail.exam.scope.decks, &self.shown())
    }

    fn scope(&self) -> Scope {
        self.edit.scope.clone().unwrap_or_else(|| self.saved_scope())
    }

    /// As they are on screen.
    pub fn options(&self) -> &ExamOptions {
        self.edit.options.as_ref().unwrap_or(&self.detail.exam.options)
    }

    fn change_scope(&mut self, change: impl FnOnce(&mut Scope), window: &mut Window, cx: &mut Context<Self>) {
        let mut scope = self.scope();
        change(&mut scope);
        self.edit.scope = Some(scope);
        self.autosave(window, cx);
    }

    fn change_options(&mut self, change: impl FnOnce(&mut ExamOptions), window: &mut Window, cx: &mut Context<Self>) {
        let mut options = self.options().clone();
        change(&mut options);
        self.edit.options = Some(options);
        self.autosave(window, cx);
    }

    /// An exam about nothing cannot be saved: on disk that would be the whole course.
    fn valid(&self) -> bool {
        !self.scope().picked.is_empty() || self.decks.is_empty()
    }

    /// Takes what a finished job changed; choices not saved yet stay.
    pub fn refresh(&mut self, detail: ExamDetail, cx: &mut Context<Self>) {
        self.detail.uploads = detail.uploads;
        self.detail.handout = detail.handout;
        cx.notify();
    }

    /// The parts of the edit that differ from what is saved.
    fn changes(&self) -> Edit {
        Edit {
            scope: self.edit.scope.clone().filter(|scope| *scope != self.saved_scope()),
            options: self.edit.options.clone().filter(|options| *options != self.detail.exam.options),
        }
    }

    /// Whether leaving now would drop a change.
    pub fn unsaved(&self) -> bool {
        self.changes() != Edit::default()
    }

    /// Resolves to whether the settings are saved; the page says so either way.
    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Task<bool> {
        let Some(client) = client(cx).filter(|_| self.valid()) else {
            return Task::ready(false);
        };
        let (course, exam) = (self.course_id.clone(), self.detail.exam.id.clone());
        let (edit, Edit { scope, options }) = (self.edit.clone(), self.changes());
        let scope =
            scope.map(|scope| ExamScope { decks: scope.saved(&self.shown()), ..self.detail.exam.scope.clone() });
        self.failed = false;
        let request =
            net::send(async move { client.update_exam(&course, &exam, scope.as_ref(), options.as_ref()).await });
        cx.spawn_in(window, async move |setup, cx| {
            let result = request.await;
            setup
                .update_in(cx, |setup, window, cx| {
                    cx.notify();
                    match result {
                        Ok(exam) => {
                            setup.detail.exam = exam;
                            // Anything changed while this was on its way is saved next.
                            if setup.edit == edit {
                                setup.edit = Edit::default();
                                setup.show_numbers(window, cx);
                            }
                            true
                        }
                        Err(error) => {
                            log::warn!("the exam settings were not saved: {error}");
                            setup.failed = true;
                            false
                        }
                    }
                })
                .unwrap_or(false)
        })
    }

    /// The fields take what another window saved.
    fn show_numbers(&self, window: &mut Window, cx: &mut Context<Self>) {
        let saved = self.options();
        for (input, saved, max) in [(&self.count, saved.question_count, 100), (&self.minutes, saved.minutes, 600)] {
            if whole_number(&input.read(cx).value(), max) != saved {
                let text = saved.map(|value| value.to_string()).unwrap_or_default();
                input.update(cx, |input, cx| input.set_value(text, window, cx));
            }
        }
    }

    /// Saves after a change, one request at a time, until nothing is left to save.
    fn autosave(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.failed = false;
        cx.notify();
        if self.saving.is_some() {
            return;
        }
        self.saving = Some(cx.spawn_in(window, async move |setup, cx| {
            loop {
                cx.background_executor().timer(Duration::from_millis(400)).await;
                let next = setup.update_in(cx, |setup, window, cx| {
                    (setup.valid() && setup.unsaved()).then(|| setup.save(window, cx))
                });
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

    /// The user gave the changes up.
    pub fn discard(&mut self, cx: &mut Context<Self>) {
        self.saving = None;
        self.failed = false;
        self.edit = Edit::default();
        cx.notify();
    }

    pub fn save_before_leaving(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Task<bool> {
        self.saving = None;
        if !self.valid() {
            let s = strings(cx);
            ui::notify_error(s.save_failed, s.scope_empty, window, cx);
            return Task::ready(false);
        }
        let saved = self.save(window, cx);
        cx.spawn_in(window, async move |setup, cx| {
            let saved = saved.await;
            if !saved {
                let _ = setup.update_in(cx, |_, window, cx| {
                    ui::notify_error(strings(cx).save_failed, "設定還在畫面上，請再試一次。", window, cx);
                });
            }
            saved
        })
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
        self.change_uploads(async move { client.upload_exam_files(&course, &exam, files).await }, window, cx);
    }

    fn add_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.text.read(cx).value().to_string();
        let Some(client) = client(cx).filter(|_| self.uploading.is_none() && !text.trim().is_empty()) else {
            return;
        };
        let (course, exam) = (self.course_id.clone(), self.detail.exam.id.clone());
        let sent = text.clone();
        let work = async move { client.upload_exam_text(&course, &exam, &text).await };
        self.uploading = Some(net::load(window, cx, work, move |setup: &mut Self, result, window, cx| {
            setup.uploading = None;
            match result {
                Ok(_) => {
                    // What was typed meanwhile stays. Setting the value does not count as a change.
                    if setup.text.read(cx).value() == sent {
                        setup.text.update(cx, |text, cx| text.set_value("", window, cx));
                        setup.keep_text(String::new(), cx);
                    }
                    setup.reload_uploads(window, cx);
                }
                Err(error) => ui::notify_error(strings(cx).upload_failed, error, window, cx),
            }
        }));
        cx.notify();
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
                Err(error) => ui::notify_error(strings(cx).remove_failed, error, window, cx),
            }
        }));
        cx.notify();
    }

    fn reload_uploads(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(client) = client(cx) else { return };
        let (course, exam) = (self.course_id.clone(), self.detail.exam.id.clone());
        let work = async move { client.exam(&course, &exam).await.map(|detail| detail.uploads) };
        self.change_uploads(work, window, cx);
    }

    fn change_uploads(
        &mut self,
        work: impl Future<Output = marginalia_client::Result<Vec<ExamUpload>>> + Send + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.uploading = Some(net::load(window, cx, work, move |setup: &mut Self, uploads, window, cx| {
            setup.uploading = None;
            match uploads {
                Ok(uploads) => setup.detail.uploads = uploads,
                Err(error) => ui::notify_error(strings(cx).upload_failed, error, window, cx),
            }
        }));
        cx.notify();
    }

    fn start(&mut self, parts: &'static [&'static str], window: &mut Window, cx: &mut Context<Self>) {
        let (Some(client), Some(chosen)) = (client(cx), accounts::chosen(cx)) else { return };
        if self.starting.is_some() {
            return;
        }
        let saved = if self.unsaved() { self.save(window, cx) } else { Task::ready(true) };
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
                    Some(Err(error)) => ui::notify_error(strings(cx).start_failed, error, window, cx),
                    None => ui::notify_error(strings(cx).start_failed, strings(cx).save_failed, window, cx),
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn scope_panel(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let (t, s, scope) = (*tokens(cx), strings(cx), self.scope());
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
                                .checked(scope.picked.contains(&id))
                                .on_change(cx.listener(move |setup, checked: &bool, window, cx| {
                                    let (old, mut picked) = (setup.scope().picked, setup.shown());
                                    picked.retain(|deck| if *deck == id { *checked } else { old.contains(deck) });
                                    setup.change_scope(|scope| scope.picked = picked, window, cx);
                                })),
                        ),
                    )
                    .child(div().flex_shrink_0().font_px(12.).quiet(cx).child(match deck.slide_count {
                        Some(count) if count > 0 => s.pages(count),
                        _ => s.not_converted.into(),
                    }))
            })
            .collect();
        let (picked, all) = (scope.picked.len(), self.decks.len());
        let away = scope.away.iter().enumerate().map(|(n, id)| {
            let title = self.titles.iter().find(|(deck, _)| deck == id).map(|(_, title)| title.clone());
            let title = title.unwrap_or_else(|| s.deleted_deck(id));
            let id = id.clone();
            div().flex().items_center().gap_2().pl_3p5().child(div().flex_1().min_w_0().child(title.clone())).child(
                ui::ghost(("remove-away", n), s.remove)
                    .small()
                    .accessibility_label(format!("{} {title}", s.remove))
                    .on_click(cx.listener(move |setup, _, window, cx| {
                        setup.change_scope(|scope| scope.away.retain(|other| *other != id), window, cx);
                    })),
            )
        });
        let away: Vec<_> = away.collect();
        panel(s.scope, None, cx)
            .child(
                div().mb_1p5().px_3p5().child(
                    Checkbox::new("scope-all")
                        .label(s.select_all(picked, all))
                        .checked(picked == all)
                        .indeterminate(picked > 0 && picked < all)
                        .on_change(cx.listener(move |setup, _: &bool, window, cx| {
                            let next = if picked == all { Vec::new() } else { setup.shown() };
                            setup.change_scope(|scope| scope.picked = next, window, cx);
                        })),
                ),
            )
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
            .when(!away.is_empty(), |panel| panel.child(div().mt_3().font_px(13.).child(s.away).children(away)))
            .when(!self.valid(), |panel| panel.child(ui::problem(s.scope_empty, cx).mt_2()))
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
            .when(!uploads.is_empty(), |panel| panel.child(div().mt_3().grid().grid_cols(4).gap_2().children(uploads)))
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
        let chosen = self.options().types.clone().unwrap_or(QuestionType::ALL.to_vec());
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
                        setup.change_options(|options| options.types = Some(next), window, cx);
                    }
                    cx.notify();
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
            .child(div().mt_3().flex().items_center().gap_2().min_h(px(28.)).font_px(12.).map(|line| {
                match () {
                    () if self.failed => line.child(ui::problem(s.save_failed, cx)).child(
                        ui::outline("save-again", s.try_again)
                            .xsmall()
                            .on_click(cx.listener(|setup, _, window, cx| setup.autosave(window, cx))),
                    ),
                    () if self.unsaved() && !self.valid() => line.quiet(cx).child(s.unsaved),
                    () if self.saving.is_some() || self.unsaved() => line.quiet(cx).child(s.saving),
                    () => line.quiet(cx).child(s.saved),
                }
            }))
    }

    /// While this exam is being generated.
    fn running(&self, cx: &gpui_kit::App) -> bool {
        let jobs = &session(cx).read(cx).jobs;
        let mine = |job: &&marginalia_client::Job| {
            job.course == self.course_id && job.exam() == Some(&self.detail.exam.id) && !job.state.finished()
        };
        self.starting.is_some()
            || self.job.as_ref().is_some_and(|id| !jobs.contains_key(id))
            || jobs.values().any(|job| mine(&job))
    }

    fn generate(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let s = strings(cx);
        let accounts = accounts::accounts(cx);
        let accounts = accounts.read(cx);
        let running = self.running(cx);
        let ready = accounts::chosen(cx).is_some();
        // Not being able to ask says nothing about the login.
        let notice = match accounts.error() {
            _ if ready => None,
            Some(why) => Some((
                s.account_unknown(why),
                ui::outline("recheck-accounts", s.try_again)
                    .loading(accounts.checking)
                    .on_click(|_, _, cx| accounts::accounts(cx).update(cx, |accounts, cx| accounts.reload(cx))),
            )),
            None if accounts.list.is_some() => Some((
                s.no_account.into(),
                ui::outline("connect-account", s.connect).on_click(|_, window, cx| accounts::open_connect(window, cx)),
            )),
            None => None,
        };
        let t = *tokens(cx);
        let notice = notice.map(|(text, action)| {
            div()
                .mb_3()
                .flex()
                .items_center()
                .gap_3()
                .rounded(px(8.))
                .bg(mix(t.warning, t.background, 0.1))
                .px_3()
                .py_2p5()
                .font_px(13.)
                .child(Icon::new(IconName::CircleAlert).size(px(16.)).text_color(t.warning))
                .child(div().flex_1().min_w_0().child(text))
                .child(action.small())
        });
        let blocked = running || !ready || !self.valid();
        let part = |id: &'static str, label: &'static str, parts: &'static [&'static str]| {
            ui::ghost(id, label)
                .small()
                .disabled(blocked)
                .on_click(cx.listener(move |setup, _, window, cx| setup.start(parts, window, cx)))
        };
        let menu = accounts::model_menu(running, accounts::open_connect, cx);
        panel(s.generate, Some(s.generate_hint), cx).children(notice).child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_2()
                .children(menu)
                .child(div().flex_1())
                .child(part("only-handout", s.generate_handout, &["handout"]))
                .child(part("only-quiz", s.generate_quiz, &["quiz"]))
                .child(
                    ui::primary("generate", s.generate)
                        .loading(self.starting.is_some())
                        .disabled(blocked)
                        .on_click(cx.listener(|setup, _, window, cx| setup.start(&["handout", "quiz"], window, cx))),
                ),
        )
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
                .child(self.scope_panel(cx))
                .child(self.papers(cx))
                .child(self.question_settings(cx))
                .child(self.generate(cx)),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{Scope, whole_number};

    #[test]
    fn a_scope_keeps_the_decks_that_are_not_listed() {
        let ids = |ids: &[&str]| ids.iter().map(ToString::to_string).collect::<Vec<_>>();
        let shown = ids(&["a", "b"]);
        // Nothing on disk is the whole course, which shows as every deck ticked.
        let whole = Scope::new(&[], &shown);
        assert_eq!((whole.picked.clone(), whole.saved(&shown)), (shown.clone(), ids(&[])));
        let mut some = Scope::new(&ids(&["hidden", "a"]), &shown);
        assert_eq!((some.picked.clone(), some.away.clone()), (ids(&["a"]), ids(&["hidden"])));
        some.picked = shown.clone();
        assert_eq!(some.saved(&shown), ids(&["a", "b", "hidden"]));
        some.away.clear();
        assert_eq!(some.saved(&shown), ids(&[]));
    }

    #[test]
    fn numbers_are_kept_in_range() {
        assert_eq!(
            (whole_number("15", 100), whole_number("0", 100), whole_number("999", 100)),
            (Some(15), Some(1), Some(100))
        );
        assert_eq!((whole_number("３０", 100), whole_number("", 100), whole_number("一", 100)), (Some(30), None, None));
    }
}
