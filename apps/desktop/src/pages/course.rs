//! One course: materials, the note-writing job, exams, recordings and their alignment
//! (apps/web/src/pages/CourseHome.tsx).

use std::{collections::BTreeSet, path::PathBuf};

use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, ExternalPaths, IntoElement, ObjectFit, ParentElement as _,
    PathPromptOptions, Render, SharedString, Styled as _, StyledImage as _, Subscription, Task, TestSupportExt as _,
    Window,
    assets::IconName,
    component::{
        Disableable as _, Icon, Sizable as _, WindowExt as _, button::Button, checkbox::Checkbox, spinner::Spinner,
        tooltip::Tooltip,
    },
    div,
    prelude::*,
    px, relative,
};
use marginalia_client::{Alignment, CourseDetail, Deck, ExamSummary, Job, JobState, Segment, UploadFile, Video};
use marginalia_core::{images::file_url, time::format_time};

use super::{exams, prompt};
use crate::{
    export, images, net,
    session::{self, client, session},
    shell::{self, Route},
    theme::tokens,
    ui::{self, Empty, Look as _},
};

pub struct CoursePage {
    id: String,
    course: Option<Result<CourseDetail, String>>,
    alignment: Alignment,
    exams: Vec<ExamSummary>,
    /// The job started from this page; an earlier one is shown only while it runs.
    job: Option<String>,
    importing: bool,
    show_hidden: bool,
    show_alignment: bool,
    refreshing: Option<Task<()>>,
    _subscriptions: Vec<Subscription>,
}

type Loaded = (marginalia_client::Result<CourseDetail>, Alignment, Vec<ExamSummary>);

impl CoursePage {
    pub fn new(id: String, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let subscription = cx.subscribe_in(&session(cx), window, |page: &mut Self, _, event, window, cx| {
            if let session::Event::Job(job) = event
                && job.course == page.id
            {
                if job.state.finished() {
                    images::forget(&file_url(&page.id, &["generated"]), cx);
                    page.refresh(window, cx);
                }
                cx.notify();
            }
        });
        let mut page = Self {
            id,
            course: None,
            alignment: Alignment::default(),
            exams: Vec::new(),
            job: None,
            importing: false,
            show_hidden: false,
            show_alignment: false,
            refreshing: None,
            _subscriptions: vec![subscription],
        };
        page.refresh(window, cx);
        page
    }

    pub fn title(&self) -> SharedString {
        match &self.course {
            Some(Ok(course)) => course.info.title.clone().into(),
            _ => "課程".into(),
        }
    }

    async fn fetch(client: marginalia_client::Client, id: String) -> Loaded {
        let (course, alignment, exams) = tokio::join!(client.course(&id), client.alignment(&id), client.exams(&id));
        (course, alignment.unwrap_or_default(), exams.unwrap_or_default())
    }

    fn show(&mut self, (course, alignment, exams): Loaded) {
        self.course = Some(course.map_err(|error| error.to_string()));
        self.alignment = alignment;
        self.exams = exams;
    }

    fn refresh(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(client) = client(cx) else { return };
        self.refreshing =
            Some(net::load(window, cx, Self::fetch(client, self.id.clone()), |page: &mut Self, loaded, _, _| {
                page.show(loaded)
            }));
    }

    fn choose_files(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let options =
            PathPromptOptions { files: true, directories: false, multiple: true, prompt: Some("匯入".into()) };
        let chosen = cx.prompt_for_paths(options);
        cx.spawn_in(window, async move |page, cx| {
            let result = chosen.await;
            let _ = page.update_in(cx, |page, window, cx| match result {
                Ok(Ok(Some(paths))) => page.import(paths, window, cx),
                Ok(Err(error)) => ui::notify_error("無法開啟檔案視窗", error, window, cx),
                _ => {}
            });
        })
        .detach();
    }

    /// Uploads `paths`, or only rescans the materials folder when there are none.
    fn import(&mut self, paths: Vec<PathBuf>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(client) = client(cx).filter(|_| !self.importing) else {
            return;
        };
        let count = paths.len();
        let id = self.id.clone();
        self.importing = true;
        let working = session::Working::start("匯入教材", cx);
        let work = async move {
            if paths.is_empty() {
                client.scan(&id).await?;
            } else {
                client.upload_materials(&id, paths.into_iter().map(UploadFile::Path).collect()).await?;
            }
            Ok::<_, marginalia_client::Error>(Self::fetch(client, id).await)
        };
        let request = net::send(work);
        // Goes on when the page is left: a recording takes minutes to copy.
        cx.spawn_in(window, async move |page, cx| {
            let result = request.await;
            let _ = cx.update(|_, cx| working.finish(cx));
            let _ = page.update_in(cx, |page, window, cx| {
                page.importing = false;
                match result {
                    Ok(loaded) => {
                        page.show(loaded);
                        let done =
                            if count > 0 { format!("已匯入 {count} 個檔案") } else { "掃描完成".into() };
                        ui::notify_done(done, window, cx);
                    }
                    Err(error) => {
                        ui::notify_error(if count > 0 { "匯入失敗" } else { "掃描失敗" }, error, window, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn current_job(&self, cx: &App) -> Option<Job> {
        let session = session(cx);
        let jobs = &session.read(cx).jobs;
        let own = self.job.as_ref().and_then(|id| jobs.get(id));
        own.or_else(|| {
            jobs.values().find(|job| job.course == self.id && job.kind == "pipeline" && !job.state.finished())
        })
        .cloned()
    }

    fn ask_what_to_generate(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Ok(course)) = &self.course else {
            return;
        };
        let visible = course.visible_decks();
        let decks = if visible.is_empty() { course.decks.clone() } else { visible };
        let selected = decks.iter().map(|deck| deck.id.clone()).collect();
        let page = cx.entity();
        let form = cx.new(|_| Generate { page, decks, selected, sending: None });
        window.open_dialog(cx, move |dialog, _, _| dialog.title("產生筆記").w(px(520.)).child(form.clone()));
    }

    fn deck_card(&self, deck: &Deck, cx: &App) -> impl IntoElement + use<> {
        let t = *tokens(cx);
        let empty = move || {
            div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .child(Icon::new(IconName::Presentation).size(px(24.)).text_color(t.muted_foreground))
                .into_any_element()
        };
        let thumb = if deck.rendered == Some(false) {
            empty()
        } else {
            images::course_image(file_url(&self.id, &["generated", "decks", &deck.id, "thumbs", "001.webp"]))
                .size_full()
                .rounded_t(px(9.))
                .object_fit(ObjectFit::Cover)
                .with_fallback(empty)
                .into_any_element()
        };
        let pages = deck.slide_count.map_or_else(|| "—".into(), |count| count.to_string());
        let route = Route::Reader { course: self.id.clone(), deck: deck.id.clone(), slide: 1 };
        ui::pressable(SharedString::from(format!("deck-{}", deck.id)), deck.title.clone(), cx, move |_, window, cx| {
            shell::go(route.clone(), window, cx)
        })
        .card(cx)
        .flex()
        .flex_col()
        .overflow_hidden()
        .hover(|style| style.border_color(t.foreground.opacity(0.35)))
        .child(div().w_full().aspect_ratio(16. / 9.).bg(t.muted).border_b_1().border_color(t.hairline).child(thumb))
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .gap_1()
                .p_3p5()
                .child(div().line_clamp(2).font_px(14.).medium().child(deck.title.clone()))
                .child(
                    div()
                        .flex()
                        .gap_3()
                        .font_px(12.)
                        .quiet(cx)
                        .child(format!("{pages} 頁"))
                        .children(deck.date.as_ref().map(|date| date.replace('-', "/"))),
                ),
        )
    }

    fn deck_grid(&self, decks: &[Deck], cx: &App) -> impl IntoElement + use<> {
        div().grid().grid_cols(4).gap_3().children(decks.iter().map(|deck| self.deck_card(deck, cx)))
    }

    fn job_card(job: &Job, cx: &App) -> impl IntoElement + use<> {
        let t = *tokens(cx);
        let done = job.state == JobState::Done;
        let failed = matches!(job.state, JobState::Failed | JobState::Cancelled);
        let title = match job.state {
            JobState::Done => "筆記產生完成".to_owned(),
            JobState::Failed => "產生筆記失敗".into(),
            JobState::Cancelled => "已停止產生筆記".into(),
            _ if job.message.is_empty() => "準備中".into(),
            _ => job.message.clone(),
        };
        let state = if done {
            Icon::new(IconName::CircleCheck).size(px(16.)).text_color(t.success).into_any_element()
        } else if failed {
            Icon::new(IconName::CircleAlert).size(px(16.)).text_color(t.danger).into_any_element()
        } else {
            Spinner::new().small().color(t.brand).into_any_element()
        };
        let id = job.id.clone();
        div()
            .card(cx)
            .when(failed, |card| card.border_color(t.danger.opacity(0.5)))
            .p_4()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2p5()
                    .child(state)
                    .child(div().flex_1().min_w_0().truncate().font_px(13.5).medium().child(title))
                    .child(div().font_px(12.5).quiet(cx).child(format!("{}%", (job.progress * 100.).round())))
                    .when(!job.state.finished(), |row| {
                        row.child(ui::ghost("stop-job", "停止").small().on_click(move |_, window, cx| {
                            let id = id.clone();
                            ui::confirm(
                                "要停止產生筆記嗎？",
                                "已經寫好的筆記和逐字稿會留著。",
                                "停止",
                                window,
                                cx,
                                move |_, cx| {
                                    if let Some(client) = client(cx) {
                                        let id = id.clone();
                                        // The answer arrives as a job event.
                                        let request = net::send(async move { client.cancel_job(&id).await });
                                        cx.spawn(async move |_| {
                                            if let Err(error) = request.await {
                                                log::warn!("cancelling a job: {error}");
                                            }
                                        })
                                        .detach();
                                    }
                                },
                            );
                        }))
                    }),
            )
            .child(div().mt_3().h(px(4.)).rounded_full().overflow_hidden().bg(t.muted).child(
                div().h_full().w(relative(job.progress.clamp(0.02, 1.))).rounded_full().bg(if failed {
                    t.danger
                } else {
                    t.brand
                }),
            ))
            .when(job.steps.len() > 1, |card| {
                card.child(div().flex().flex_wrap().gap_1p5().mt_3().children(job.steps.iter().map(|step| {
                    let color = match step.state {
                        JobState::Done => t.success,
                        JobState::Failed => t.danger,
                        JobState::Running => t.brand,
                        _ => t.muted_foreground,
                    };
                    let mut label = step_name(&step.name).to_owned();
                    if step.state == JobState::Running {
                        label += &format!(" {}%", (step.progress * 100.).round());
                    }
                    ui::tag(label, color, cx)
                })))
            })
            .when(failed && !job.message.is_empty(), |card| {
                let why = job.error.clone().filter(|error| !error.is_empty()).unwrap_or_else(|| job.message.clone());
                card.child(div().mt_2().font_px(12.5).text_color(t.danger).child(why))
            })
    }

    fn import_zone(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let t = *tokens(cx);
        div()
            .id("import")
            .flex()
            .items_center()
            .gap_4()
            .rounded(px(10.))
            .border_1()
            .border_dashed()
            .border_color(t.border)
            .px_4()
            .py_3p5()
            .drag_over::<ExternalPaths>(move |style, _, _, _| style.border_color(t.brand).bg(t.brand_soft))
            .on_drop(
                cx.listener(|page, paths: &ExternalPaths, window, cx| page.import(paths.paths().to_vec(), window, cx)),
            )
            .child(Icon::new(IconName::FileUp).size(px(20.)).text_color(t.muted_foreground))
            .child(
                div().flex_1().min_w_0().child(div().font_px(13.).medium().child("拖放投影片或錄影到這裡")).child(
                    div().font_px(12.).quiet(cx).child(
                        "支援 pptx、pdf、mp4，也可以整包 zip；放進課程的 materials 資料夾後按「重新掃描」也行。",
                    ),
                ),
            )
            .child(
                ui::outline("choose", if self.importing { "處理中…" } else { "選擇檔案" })
                    .small()
                    .disabled(self.importing)
                    .on_click(cx.listener(|page, _, window, cx| page.choose_files(window, cx))),
            )
            .child(
                ui::ghost("scan", "重新掃描")
                    .small()
                    .icon(IconName::FolderSearch)
                    .disabled(self.importing)
                    .on_click(cx.listener(|page, _, window, cx| page.import(Vec::new(), window, cx))),
            )
    }

    fn videos(videos: &[Video], cx: &App) -> AnyElement {
        let t = *tokens(cx);
        if videos.is_empty() {
            return dashed(
                Empty::new(IconName::Film, "還沒有錄影").description("有錄影才能把筆記對到老師講解的時間點。"),
                cx,
            );
        }
        div()
            .card(cx)
            .overflow_hidden()
            .children(videos.iter().enumerate().map(|(n, video)| {
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .px_4()
                    .py_3()
                    .when(n > 0, |row| row.border_t_1().border_color(t.hairline))
                    .child(Icon::new(IconName::Film).size(px(16.)).text_color(t.muted_foreground))
                    .child(div().flex_1().min_w_0().truncate().font_px(13.5).medium().child(video.title.clone()))
                    .children(
                        video.date.as_ref().map(|date| div().font_px(12.5).quiet(cx).child(date.replace('-', "/"))),
                    )
                    .child(div().w(px(96.)).text_right().font_px(12.5).quiet(cx).child(duration(video.duration)))
            }))
            .into_any_element()
    }

    fn alignment(&self, decks: &[Deck], cx: &mut Context<Self>) -> AnyElement {
        let t = *tokens(cx);
        let videos: BTreeSet<_> = self.alignment.segments.iter().map(|segment| segment.video.clone()).collect();
        let open = self.show_alignment;
        div()
            .card(cx)
            .child(
                ui::pressable(
                    "alignment",
                    "錄影與投影片的對應",
                    cx,
                    cx.listener(|page, _, _, cx| {
                        page.show_alignment = !page.show_alignment;
                        cx.notify();
                    }),
                )
                .aria_expanded(open)
                .border_1()
                .border_color(gpui_kit::transparent_black())
                .rounded(px(10.))
                .flex()
                .items_center()
                .gap_2()
                .px_4()
                .py_3()
                .child(
                    ui::icon(if open { IconName::ChevronDown } else { IconName::ChevronRight })
                        .text_color(t.muted_foreground),
                )
                .child(div().font_px(13.5).medium().child("錄影與投影片的對應"))
                .child(div().font_px(12.).quiet(cx).child("每一段代表錄影中那段時間畫面上的投影片")),
            )
            .when(open, |card| {
                card.child(div().flex().flex_col().gap_4().border_t_1().border_color(t.hairline).p_4().children(
                    videos.into_iter().map(|video| {
                        let parts = self.alignment.corrected().into_iter().filter(|segment| segment.video == video);
                        div().child(div().mb_1p5().font_px(12.5).medium().child(video.clone())).child(
                            div()
                                .flex()
                                .gap(px(1.))
                                .h(px(32.))
                                .rounded(px(6.))
                                .overflow_hidden()
                                .bg(t.muted)
                                .children(parts.map(|segment| self.segment(segment, decks, cx)).collect::<Vec<_>>()),
                        )
                    }),
                ))
            })
            .into_any_element()
    }

    fn segment(&self, segment: &Segment, decks: &[Deck], cx: &mut Context<Self>) -> AnyElement {
        let t = *tokens(cx);
        let position = decks.iter().position(|deck| Some(&deck.id) == segment.deck.as_ref());
        let title = position.map_or("沒有投影片", |at| decks[at].title.as_str());
        let page = segment.slide.map(|slide| format!(" 第 {slide} 頁")).unwrap_or_default();
        let hint = if segment.deck.is_some() { "（點一下修正）" } else { "" };
        let times = format!("{}–{}", format_time(segment.start), format_time(segment.end));
        let label = SharedString::from(format!("{times} {title}{page}{hint}"));
        let length = (segment.end - segment.start).max(1.);
        let id = SharedString::from(format!("segment-{}-{}", segment.video, segment.start));
        let mut element = if segment.deck.is_some() {
            let (target, title) = (segment.clone(), title.to_owned());
            ui::pressable(
                id,
                label.clone(),
                cx,
                cx.listener(move |page, _, window, cx| page.correct(&target, &title, window, cx)),
            )
            .bg(t.decks[position.unwrap_or(0) % t.decks.len()])
            .border_1()
            .border_color(if segment.manual { t.foreground } else { gpui_kit::transparent_black() })
            .hover(|style| style.opacity(0.85))
        } else {
            div().id(id).test_support()
        };
        element.style().flex_grow = Some(length as f32);
        element.style().flex_basis = Some(px(0.).into());
        element
            .min_w(px(4.))
            .h_full()
            .flex()
            .items_center()
            .justify_center()
            .font_px(11.)
            .text_color(gpui_kit::white())
            .tooltip(move |window, cx| Tooltip::new(label.clone()).build(window, cx))
            .when(length > 120., |element| element.children(segment.slide.map(|slide| slide.to_string())))
            .into_any_element()
    }

    fn content(&self, course: &CourseDetail, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let visible = course.visible_decks();
        let others: Vec<Deck> = course.decks.iter().filter(|deck| course.is_hidden(deck)).cloned().collect();
        let job = self.current_job(cx);
        let running = job.as_ref().is_some_and(|job| !job.state.finished());
        let heading = |text: &'static str| div().mb_3().font_px(15.).strong().child(text);
        div()
            .w_full()
            .max_w(px(1152.))
            .mx_auto()
            .flex()
            .flex_col()
            .gap_8()
            .px_6()
            .py(px(36.))
            .child(
                div()
                    .flex()
                    .items_end()
                    .justify_between()
                    .gap_4()
                    .child(
                        div().min_w_0().child(div().font_px(28.).strong().child(course.info.title.clone())).child(
                            div()
                                .flex()
                                .flex_wrap()
                                .gap_x_4()
                                .mt_1p5()
                                .font_px(14.)
                                .quiet(cx)
                                .children(course.info.subtitle.clone().filter(|text| !text.is_empty()))
                                .child(format!("{} 份投影片", visible.len()))
                                .child(format!("{} 部錄影", course.videos.len())),
                        ),
                    )
                    .when(!course.decks.is_empty(), |header| {
                        let (id, title) = (self.id.clone(), course.info.title.clone());
                        header
                            .child(div().flex_1())
                            .child(
                                ui::outline("export", "匯出網站")
                                    .icon(IconName::Share)
                                    .on_click(move |_, window, cx| export::open(id.clone(), title.clone(), window, cx)),
                            )
                            .child(
                                ui::primary("generate", "產生筆記")
                                    .icon(IconName::Sparkles)
                                    .disabled(running)
                                    .on_click(cx.listener(|page, _, window, cx| page.ask_what_to_generate(window, cx))),
                            )
                    }),
            )
            .children(job.map(|job| Self::job_card(&job, cx)))
            .child(self.import_zone(cx))
            .child(
                div()
                    .child(heading("投影片"))
                    .child(if visible.is_empty() {
                        dashed(
                            Empty::new(IconName::Presentation, "還沒有投影片")
                                .description("把 pptx 或 pdf 拖進上方的區塊。"),
                            cx,
                        )
                    } else {
                        self.deck_grid(&visible, cx).into_any_element()
                    })
                    .when(!others.is_empty(), |section| {
                        let open = self.show_hidden;
                        section
                            .child(
                                div().mt_3().flex().child(
                                    ui::ghost("hidden", format!("其他 {} 份（課程說明等，不產生筆記）", others.len()))
                                        .small()
                                        .aria_expanded(open)
                                        .icon(if open { IconName::ChevronDown } else { IconName::ChevronRight })
                                        .on_click(cx.listener(|page, _, _, cx| {
                                            page.show_hidden = !page.show_hidden;
                                            cx.notify();
                                        })),
                                ),
                            )
                            .when(open, |section| section.child(div().mt_3().child(self.deck_grid(&others, cx))))
                    }),
            )
            .child(exams::section(&self.id, &self.exams, cx))
            .child(div().child(heading("上課錄影")).child(Self::videos(&course.videos, cx)))
            .when(!self.alignment.segments.is_empty(), |content| content.child(self.alignment(&course.decks, cx)))
    }
}

fn dashed(empty: Empty, cx: &App) -> AnyElement {
    empty.render(cx).rounded(px(10.)).border_1().border_dashed().border_color(tokens(cx).border).into_any_element()
}

fn step_name(id: &str) -> &str {
    match id {
        "scan" => "掃描教材",
        "render" => "轉出投影片",
        "align" => "對齊錄影",
        "transcribe" => "語音轉文字",
        "generate" => "撰寫筆記",
        "review" => "筆記檢查",
        other => other,
    }
}

fn duration(seconds: f64) -> String {
    if seconds <= 0. {
        return "—".into();
    }
    let minutes = (seconds / 60.).round() as u64;
    if minutes >= 60 { format!("{} 小時 {} 分", minutes / 60, minutes % 60) } else { format!("{minutes} 分鐘") }
}

impl CoursePage {
    fn correct(&self, segment: &Segment, title: &str, window: &mut Window, cx: &mut Context<Self>) {
        let page = cx.entity();
        let course = self.id.clone();
        let segment = segment.clone();
        let wording = prompt::Wording {
            title: "修正這段的投影片".into(),
            description: format!(
                "{} {}–{}，{title}",
                segment.video,
                format_time(segment.start),
                format_time(segment.end)
            )
            .into(),
            label: "投影片頁碼".into(),
            placeholder: "頁碼".into(),
            action: "儲存".into(),
            cancel: "取消".into(),
            failed: "更新失敗".into(),
        };
        let current = segment.slide.unwrap_or(1).to_string();
        prompt::open(
            wording,
            &current,
            move |text, window, cx| {
                let Some(slide) = text.parse().ok().filter(|slide| *slide >= 1) else {
                    ui::notify_error("更新失敗", "請輸入 1 以上的頁碼", window, cx);
                    return None;
                };
                let (course, segment) = (course.clone(), Segment { slide: Some(slide), ..segment.clone() });
                client(cx).map(|client| net::send(async move { client.update_segment(&course, &segment).await }))
            },
            move |alignment: Alignment, window, cx| {
                page.update(cx, |page, cx| {
                    page.alignment = alignment;
                    cx.notify();
                });
                ui::notify_done("已更新對齊", window, cx);
            },
            window,
            cx,
        );
    }
}

/// Which decks to write notes for.
struct Generate {
    page: Entity<CoursePage>,
    decks: Vec<Deck>,
    selected: BTreeSet<String>,
    sending: Option<Task<()>>,
}

impl Generate {
    fn start(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(client) = client(cx).filter(|_| self.sending.is_none()) else {
            return;
        };
        let course = self.page.read(cx).id.clone();
        let decks: Vec<_> =
            self.decks.iter().filter(|deck| self.selected.contains(&deck.id)).map(|deck| deck.id.clone()).collect();
        let work = async move { client.start_pipeline(&course, &decks).await };
        self.sending = Some(net::load(window, cx, work, |form: &mut Self, result, window, cx| {
            form.sending = None;
            match result {
                Ok(job) => {
                    form.page.update(cx, |page, cx| {
                        page.job = Some(job);
                        cx.notify();
                    });
                    window.close_dialog(cx);
                }
                Err(error) => ui::notify_error("無法開始", error, window, cx),
            }
        }));
        cx.notify();
    }
}

impl Render for Generate {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = *tokens(cx);
        let rows = self.decks.iter().map(|deck| {
            let id = deck.id.clone();
            let pages = deck.slide_count.map(|count| format!("（{count} 頁）")).unwrap_or_default();
            Checkbox::new(SharedString::from(format!("pick-{id}")))
                .label(format!("{}{pages}", deck.title))
                .checked(self.selected.contains(&id))
                .on_change(cx.listener(move |form, checked: &bool, _, cx| {
                    if *checked {
                        form.selected.insert(id.clone());
                    } else {
                        form.selected.remove(&id);
                    }
                    cx.notify();
                }))
        });
        let rows: Vec<_> = rows.collect();
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(div().font_px(12.5).quiet(cx).child(
                "會依序轉出投影片、對齊錄影、把老師的講解轉成文字、逐頁寫筆記，最後做筆記檢查。逐字稿最花時間，一部兩小時的錄影大約要半小時以上。",
            ))
            .child(div().font_px(12.5).quiet(cx).child(
                "語音轉文字在這台電腦上做，第一次會先下載語音模型；寫筆記和檢查時，投影片圖片、逐字稿和筆記會送到你登入的 Claude 或 Codex。",
            ))
            .child(
                div()
                    .id("decks")
                    .flex()
                    .flex_col()
                    .gap_2()
                    .max_h(px(288.))
                    .overflow_y_scroll()
                    .rounded(px(8.))
                    .border_1()
                    .border_color(t.border)
                    .p_3()
                    .children(rows),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(div().flex_1().font_px(12.).quiet(cx).child(format!("已選 {} 份", self.selected.len())))
                    .child(ui::ghost("cancel", "取消").on_click(|_, window, cx| window.close_dialog(cx)))
                    .child(start_button(self, cx)),
            )
    }
}

fn start_button(form: &Generate, cx: &mut Context<Generate>) -> Button {
    ui::primary("start", "開始")
        .icon(IconName::Sparkles)
        .disabled(form.selected.is_empty())
        .loading(form.sending.is_some())
        .on_click(cx.listener(|form, _, window, cx| form.start(window, cx)))
}

impl Render for CoursePage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let content = match &self.course {
            None => ui::loading("讀取課程", cx),
            Some(Err(error)) => Empty::failed("無法讀取課程", error.clone())
                .action(
                    ui::outline("home", "回到課程列表").on_click(|_, window, cx| shell::go(Route::Courses, window, cx)),
                )
                .render(cx)
                .into_any_element(),
            Some(Ok(course)) => {
                let course = course.clone();
                self.content(&course, cx).into_any_element()
            }
        };
        div().id("course").flex_1().min_h_0().overflow_y_scroll().child(content)
    }
}
