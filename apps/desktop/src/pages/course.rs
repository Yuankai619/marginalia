//! One course: materials, the note-writing job, exams, recordings and their alignment
//! (apps/web/src/pages/CourseHome.tsx).

use std::{collections::BTreeSet, rc::Rc};

use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, IntoElement, ObjectFit, ParentElement as _, Render,
    SharedString, Styled as _, StyledImage as _, Subscription, Task, Window,
    assets::IconName,
    component::{
        Disableable as _, Icon, Sizable as _, WindowExt as _, button::Button, checkbox::Checkbox, spinner::Spinner,
    },
    div,
    prelude::*,
    px, relative,
};
use marginalia_client::{Alignment, CourseDetail, Deck, ExamSummary, Job, JobState, Material, TrashEntry, Video};
use marginalia_core::{images::file_url, time::VideoTime};

use super::{
    alignment::AlignmentView,
    exams,
    import::Import,
    prompt::{self, Wording},
    reader::playable,
    trash::{self, Changed},
};
use crate::{
    clock, export, images, net,
    player::{self, PlayerView},
    session::{self, Owner, client, session},
    shell::{self, Route},
    theme::tokens,
    ui::{self, Action, Empty, Look as _},
};

pub struct CoursePage {
    id: String,
    owner: Option<Owner>,
    course: Option<Result<CourseDetail, String>>,
    alignment: Entity<AlignmentView>,
    import: Entity<Import>,
    exams: Vec<ExamSummary>,
    deleted: Vec<TrashEntry>,
    /// The job started from this page; an earlier one is shown only while it runs.
    job: Option<String>,
    retrying: Option<Task<()>>,
    show_hidden: bool,
    player: Option<(Entity<PlayerView>, Subscription)>,
    refreshing: Option<Task<()>>,
    _subscriptions: Vec<Subscription>,
}

type Loaded = (marginalia_client::Result<CourseDetail>, Alignment, Vec<ExamSummary>, Vec<TrashEntry>);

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
        let this = cx.entity().downgrade();
        let mut page = Self {
            alignment: cx.new(|_| AlignmentView::new(id.clone())),
            import: cx.new(|_| Import::new(id.clone(), this)),
            id,
            owner: None,
            course: None,
            deleted: Vec::new(),
            exams: Vec::new(),
            job: None,
            retrying: None,
            show_hidden: false,
            player: None,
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
        let (course, alignment, exams, trash) =
            tokio::join!(client.course(&id), client.alignment(&id), client.exams(&id), client.trash());
        let mut trash = trash.unwrap_or_default();
        trash.retain(|entry| !entry.damaged && entry.course == id);
        (course, alignment.unwrap_or_default(), exams.unwrap_or_default(), trash)
    }

    fn show(&mut self, folder: String, (course, alignment, exams, trash): Loaded, cx: &mut Context<Self>) {
        let (decks, videos) =
            course.as_ref().map(|course| (course.decks.clone(), course.videos.clone())).unwrap_or_default();
        self.alignment.update(cx, |view, cx| view.show(alignment, decks, videos, cx));
        if let Ok(course) = &course {
            images::loaded(&course.info, cx);
            self.owner = Owner::new(folder, course.info.uid.clone());
        }
        self.course = Some(course.map_err(|error| error.to_string()));
        self.exams = exams;
        self.deleted = trash;
    }

    /// The names of what is in the course.
    pub fn titles(&self) -> Vec<String> {
        let Some(Ok(course)) = &self.course else {
            return Vec::new();
        };
        let decks = course.decks.iter().map(|deck| &deck.title);
        decks.chain(course.videos.iter().map(|video| &video.title)).cloned().collect()
    }

    /// For what changes the course from a dialog or a notification: reads the page again if it is still there.
    fn changed(cx: &mut Context<Self>) -> Changed {
        let page = cx.entity().downgrade();
        Rc::new(move |window, cx| {
            let _ = page.update(cx, |page, cx| page.refresh(window, cx));
        })
    }

    pub fn refresh(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(client) = client(cx) else { return };
        let folder = session(cx).read(cx).folder().to_owned();
        self.refreshing =
            Some(net::load(window, cx, Self::fetch(client, self.id.clone()), move |page: &mut Self, loaded, _, cx| {
                page.show(folder, loaded, cx)
            }));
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
        // What is left to do; everything when nothing is.
        let unfinished: BTreeSet<_> =
            decks.iter().filter(|deck| CourseDetail::unfinished(deck)).map(|deck| deck.id.clone()).collect();
        let all = || decks.iter().map(|deck| deck.id.clone()).collect();
        let selected = if unfinished.is_empty() { all() } else { unfinished };
        let (page, videos) = (cx.entity(), !course.videos.is_empty());
        let review = session::settings(cx).review_after;
        let form = cx.new(|_| Generate { page, decks, videos, selected, review, sending: None });
        window
            .open_dialog(cx, move |dialog, _, _| ui::asking(dialog).title("產生筆記").w(px(520.)).child(form.clone()));
    }

    fn deck_card(&self, deck: &Deck, cx: &mut Context<Self>) -> impl IntoElement + use<> {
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
                .object_fit(ObjectFit::Contain)
                .with_fallback(empty)
                .into_any_element()
        };
        let place = {
            let place = self.owner.as_ref().map(|course| course.key("", &format!("/{}", deck.id)));
            place.and_then(|place| session::settings(cx).places.get(&place).copied())
        };
        let last = place.filter(|slide| (2..=deck.slide_count.unwrap_or(0)).contains(slide));
        let route = Route::Reader { course: self.id.clone(), deck: deck.id.clone(), slide: last.unwrap_or(1) };
        let menu = ui::more(
            SharedString::from(format!("deck-menu-{}", deck.id)).into(),
            format!("「{}」的更多動作", deck.title).into(),
            self.deck_actions(deck, cx),
        );
        let card = ui::pressable(
            SharedString::from(format!("deck-{}", deck.id)),
            deck.title.clone(),
            cx,
            move |_, window, cx| shell::go(route.clone(), window, cx),
        )
        .card(cx)
        .size_full()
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
                        .flex_wrap()
                        .child(note_progress(deck))
                        .children(last.map(|slide| format!("上次讀到第 {slide} 頁"))),
                ),
        );
        div().relative().child(card).child(
            div()
                .occlude()
                .absolute()
                .top_1p5()
                .right_1p5()
                .rounded(px(6.))
                .border_1()
                .border_color(t.border)
                .bg(t.background)
                .child(menu),
        )
    }

    fn material_actions(
        &self,
        kind: Material,
        id: &str,
        title: &str,
        goes: &'static str,
        cx: &mut Context<Self>,
    ) -> [Action; 2] {
        let (course, id, title, changed) = (self.id.clone(), id.to_owned(), title.to_owned(), Self::changed(cx));
        let rename = {
            let (course, id, title, changed) = (course.clone(), id.clone(), title.clone(), changed.clone());
            move |window: &mut Window, cx: &mut App| {
                let (course, id, changed) = (course.clone(), id.clone(), changed.clone());
                prompt::open(
                    Wording::rename("重新命名", "名稱"),
                    &title,
                    move |title, _, cx| {
                        let (course, id) = (course.clone(), id.clone());
                        client(cx).map(|client| {
                            net::send(async move { client.rename_material(&course, kind, &id, &title).await })
                        })
                    },
                    move |(), window, cx| changed(window, cx),
                    window,
                    cx,
                );
            }
        };
        let delete = move |window: &mut Window, cx: &mut App| {
            let (course, id) = (course.clone(), id.clone());
            let request = move |client: marginalia_client::Client| {
                let (course, id) = (course.clone(), id.clone());
                net::send(async move { client.delete_material(&course, kind, &id).await })
            };
            trash::delete(title.clone(), goes, request, changed.clone(), changed.clone(), window, cx);
        };
        [Action::new("重新命名", IconName::Pencil, rename), Action::new("刪除", IconName::Trash, delete).danger()]
    }

    fn deck_actions(&self, deck: &Deck, cx: &mut Context<Self>) -> Vec<Action> {
        let [rename, delete] =
            self.material_actions(Material::Deck, &deck.id, &deck.title, "和它的筆記都不會再出現。", cx);
        let Some(Ok(course)) = &self.course else {
            return vec![rename, delete];
        };
        let listed = course.info.hidden_decks.contains(&deck.id);
        if deck.hidden && !listed {
            // Set aside by the backend (a syllabus and the like); only the course's own list can be changed.
            return vec![rename, delete];
        }
        let mut hidden = course.info.hidden_decks.clone();
        if listed {
            hidden.retain(|id| *id != deck.id);
        } else {
            hidden.push(deck.id.clone());
        }
        let (id, changed) = (self.id.clone(), Self::changed(cx));
        let move_it = move |window: &mut Window, cx: &mut App| {
            let Some(client) = client(cx) else { return };
            let (id, hidden, changed) = (id.clone(), hidden.clone(), changed.clone());
            let request = net::send(async move { client.set_hidden_decks(&id, &hidden).await });
            window
                .spawn(cx, async move |cx| {
                    let result = request.await;
                    let _ = cx.update(|window, cx| match result {
                        Ok(_) => changed(window, cx),
                        Err(error) => ui::notify_error("移動失敗", error, window, cx),
                    });
                })
                .detach();
        };
        let (label, icon) =
            if listed { ("移回投影片", IconName::Eye) } else { ("移到其他文件", IconName::EyeOff) };
        vec![rename, Action::new(label, icon, move_it), delete]
    }

    fn course_actions(&self, course: &CourseDetail, cx: &mut Context<Self>) -> Vec<Action> {
        let (id, title) = (self.id.clone(), course.info.title.clone());
        let rename = {
            let (id, title, changed) = (id.clone(), title.clone(), Self::changed(cx));
            let subtitle = course.info.subtitle.clone().unwrap_or_default();
            move |window: &mut Window, cx: &mut App| {
                let (id, changed) = (id.clone(), changed.clone());
                prompt::open_with(
                    Wording::rename("修改課程名稱", "課程名稱"),
                    &title,
                    Some(("副標題（選填）".into(), subtitle.clone())),
                    move |title, subtitle, _, cx| {
                        let id = id.clone();
                        client(cx)
                            .map(|client| net::send(async move { client.rename_course(&id, &title, &subtitle).await }))
                    },
                    move |_, window, cx| changed(window, cx),
                    window,
                    cx,
                );
            }
        };
        let publish = {
            let (id, title) = (id.clone(), title.clone());
            move |window: &mut Window, cx: &mut App| export::open(id.clone(), title.clone(), window, cx)
        };
        let delete = move |window: &mut Window, cx: &mut App| {
            let (course, back) = (id.clone(), Route::Course(id.clone()));
            let request = move |client: marginalia_client::Client| {
                let course = course.clone();
                net::send(async move { client.delete_course(&course).await })
            };
            trash::delete(
                title.clone(),
                "的投影片、錄影、筆記和考前複習會一起刪除。",
                request,
                Rc::new(|window, cx| shell::go(Route::Courses, window, cx)),
                Rc::new(move |window, cx| shell::go(back.clone(), window, cx)),
                window,
                cx,
            );
        };
        let nothing = !course.visible_decks().iter().any(|deck| deck.rendered == Some(true));
        vec![
            Action::new("修改名稱", IconName::Pencil, rename),
            Action::new("匯出網站", IconName::Download, publish).disabled(nothing),
            Action::new("刪除課程", IconName::Trash, delete).danger(),
        ]
    }

    fn deck_grid(&self, decks: &[Deck], cx: &mut Context<Self>) -> impl IntoElement + use<> {
        div()
            .grid()
            .grid_cols(4)
            .gap_3()
            .children(decks.iter().map(|deck| self.deck_card(deck, cx)).collect::<Vec<_>>())
    }

    /// Does the same work again; what the first run finished is kept.
    fn retry(&mut self, job: &Job, window: &mut Window, cx: &mut Context<Self>) {
        let Some(client) = client(cx).filter(|_| self.retrying.is_none()) else {
            return;
        };
        let job = job.clone();
        let work = async move { client.repeat_job(&job).await };
        self.retrying = Some(net::load(window, cx, work, |page: &mut Self, result, window, cx| {
            page.retrying = None;
            match result {
                Ok(job) => page.job = Some(job),
                Err(error) => ui::notify_error("無法開始", error, window, cx),
            }
        }));
        cx.notify();
    }

    fn play(&mut self, video: &Video, window: &mut Window, cx: &mut Context<Self>) {
        let at = VideoTime { video: video.id.clone(), time: 0. };
        let session = session(cx);
        let file = session.read(cx).courses().join(&self.id).join(video.source.as_deref().unwrap_or_default());
        let (title, ffmpeg) = (video.title.clone(), session.read(cx).ffmpeg.clone());
        let player = cx.new(|cx| PlayerView::new(at, title, file, ffmpeg, window, cx));
        let closed = cx.subscribe(&player, |page, _, event, cx| {
            if let player::Event::Close = event {
                page.player = None;
                cx.notify();
            }
        });
        self.player = Some((player, closed));
        cx.notify();
    }

    fn job_card(&self, job: &Job, cx: &mut Context<Self>) -> impl IntoElement + use<> {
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
        let time = job.started_at.as_deref().filter(|_| job.state == JobState::Running).map(clock::seconds_since);
        let first = match &self.course {
            Some(Ok(course)) => course.visible_decks().into_iter().find(|deck| deck.note_count > 0),
            _ => None,
        };
        let read =
            first.filter(|_| done).map(|deck| Route::Reader { course: self.id.clone(), deck: deck.id, slide: 1 });
        let again = job.clone();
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
                    .when(!job.state.finished(), |row| {
                        row.children(time.and_then(elapsed).map(|time| div().font_px(12.5).quiet(cx).child(time)))
                            .child(div().font_px(12.5).quiet(cx).child(format!("{}%", (job.progress * 100.).round())))
                    })
                    .children(read.map(|route| {
                        ui::outline("start-reading", "開始讀")
                            .small()
                            .on_click(move |_, window, cx| shell::go(route.clone(), window, cx))
                    }))
                    .when(failed, |row| {
                        row.child(
                            ui::outline("retry-job", "再試一次")
                                .small()
                                .loading(self.retrying.is_some())
                                .on_click(cx.listener(move |page, _, window, cx| page.retry(&again, window, cx))),
                        )
                    })
                    .when(job.state.finished(), |row| {
                        row.child(ui::tool("close-job", IconName::X, "關閉這則訊息").on_click(cx.listener(
                            |page, _, _, cx| {
                                page.job = None;
                                cx.notify();
                            },
                        )))
                    })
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
            .when(!done, |card| {
                card.child(div().mt_3().h(px(4.)).rounded_full().overflow_hidden().bg(t.muted).child(
                    div().h_full().w(relative(job.progress.clamp(0.02, 1.))).rounded_full().bg(if failed {
                        t.danger
                    } else {
                        t.brand
                    }),
                ))
            })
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

    fn videos(&self, videos: &[Video], cx: &mut Context<Self>) -> AnyElement {
        let t = *tokens(cx);
        if videos.is_empty() {
            return dashed(
                Empty::new(IconName::Film, "還沒有錄影")
                    .description("加入錄影後，筆記會附上老師講到那一頁的時間點。沒有也可以產生筆記。"),
                cx,
            );
        }
        div()
            .card(cx)
            .overflow_hidden()
            .children(
                videos
                    .iter()
                    .enumerate()
                    .map(|(n, video)| {
                        let goes = "刪除後，筆記會留著，但裡面指向它的時間點就不能播放。";
                        let menu = ui::more(
                            SharedString::from(format!("video-menu-{}", video.id)).into(),
                            format!("「{}」的更多動作", video.title).into(),
                            self.material_actions(Material::Video, &video.id, &video.title, goes, cx).into(),
                        );
                        let play = playable(video).then(|| {
                            let video = video.clone();
                            ui::ghost(("play", n), "播放")
                                .small()
                                .icon(IconName::Play)
                                .accessibility_label(format!("播放「{}」", video.title))
                                .on_click(cx.listener(move |page, _, window, cx| page.play(&video, window, cx)))
                        });
                        div()
                            .flex()
                            .items_center()
                            .gap_3()
                            .px_4()
                            .py_2()
                            .when(n > 0, |row| row.border_t_1().border_color(t.hairline))
                            .child(Icon::new(IconName::Film).size(px(16.)).text_color(t.muted_foreground))
                            .child(
                                div().flex_1().min_w_0().truncate().font_px(13.5).medium().child(video.title.clone()),
                            )
                            .children(
                                video
                                    .date
                                    .as_ref()
                                    .map(|date| div().font_px(12.5).quiet(cx).child(date.replace('-', "/"))),
                            )
                            .child(
                                div().w(px(96.)).text_right().font_px(12.5).quiet(cx).child(duration(video.duration)),
                            )
                            .children(play)
                            .child(menu)
                    })
                    .collect::<Vec<_>>(),
            )
            .into_any_element()
    }

    fn content(&self, course: &CourseDetail, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let visible = course.visible_decks();
        let others: Vec<Deck> = course.decks.iter().filter(|deck| course.is_hidden(deck)).cloned().collect();
        let job = self.current_job(cx);
        let running = job.as_ref().is_some_and(|job| !job.state.finished());
        let changed = Self::changed(cx);
        let menu = ui::more("course-menu".into(), "課程的更多動作".into(), self.course_actions(course, cx));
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
                    .child(div().flex_1())
                    .when(!course.decks.is_empty(), |header| {
                        header.child(
                            ui::primary("generate", "產生筆記")
                                .icon(IconName::Sparkles)
                                .disabled(running)
                                .on_click(cx.listener(|page, _, window, cx| page.ask_what_to_generate(window, cx))),
                        )
                    })
                    .child(super::recording::button(Some(self.id.clone())))
                    .child(menu),
            )
            .children(job.map(|job| self.job_card(&job, cx)))
            .child(self.import.clone())
            .child(
                div()
                    .child(heading("投影片"))
                    .child(if visible.is_empty() {
                        dashed(
                            Empty::new(IconName::Presentation, "還沒有投影片")
                                .description("先在上面加入投影片，就能產生筆記。"),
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
                                    ui::ghost("hidden", format!("其他文件 {} 份（不產生筆記）", others.len()))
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
            .child(exams::section(&self.id, &self.exams, &changed, cx))
            .child(div().child(heading("上課錄影")).child(self.videos(&course.videos, cx)))
            .child(self.alignment.clone())
            .children(trash::button(&self.deleted, changed).map(|button| div().flex().child(button)))
    }
}

fn dashed(empty: Empty, cx: &App) -> AnyElement {
    empty.render(cx).rounded(px(10.)).border_1().border_dashed().border_color(tokens(cx).border).into_any_element()
}

/// How far a deck is: its pages before there are notes, then how many of them have one.
fn note_progress(deck: &Deck) -> String {
    match (deck.slide_count.unwrap_or(0), deck.note_count) {
        (0, _) => "尚未處理".into(),
        _ if deck.stale => "檔案換過，還沒重新轉換".into(),
        (slides, 0) => format!("{slides} 頁"),
        (slides, notes) if notes >= slides => format!("{slides} 頁，筆記已完成"),
        (slides, notes) => format!("{slides} 頁，{notes} 頁有筆記"),
    }
}

pub(super) fn elapsed(seconds: u64) -> Option<String> {
    match seconds / 60 {
        0 => None,
        minutes @ 1..60 => Some(format!("已跑 {minutes} 分鐘")),
        minutes => Some(format!("已跑 {} 小時 {} 分鐘", minutes / 60, minutes % 60)),
    }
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

fn duration(seconds: Option<f64>) -> String {
    let Some(seconds) = seconds.filter(|seconds| *seconds > 0.) else {
        return "長度不明".into();
    };
    if seconds.round() < 60. {
        return format!("{} 秒", seconds.round().max(1.));
    }
    let minutes = (seconds / 60.).round() as u64;
    if minutes >= 60 { format!("{} 小時 {} 分", minutes / 60, minutes % 60) } else { format!("{minutes} 分鐘") }
}

/// Which decks to write notes for.
struct Generate {
    page: Entity<CoursePage>,
    decks: Vec<Deck>,
    videos: bool,
    /// Have the notes checked afterwards.
    review: bool,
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
        let review = self.review;
        let work = async move { client.start_pipeline(&course, &decks, review).await };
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
            Checkbox::new(SharedString::from(format!("pick-{id}")))
                .label(format!("{}（{}）", deck.title, note_progress(deck)))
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
        let all = self.selected.len() == self.decks.len();
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(div().font_px(12.5).quiet(cx).child(
                if self.videos {
                    "錄影會先轉成文字，再逐頁寫筆記。兩小時的錄影大約要半小時以上。你編輯過的筆記會保留，離開這一頁也會繼續做。"
                } else {
                    "依投影片內容逐頁寫筆記。你編輯過的筆記會保留，離開這一頁也會繼續做。"
                },
            ))
            .child(div().font_px(12.5).quiet(cx).child(
                if self.videos {
                    "語音轉文字在這台電腦上做，第一次會先下載語音模型；寫筆記和檢查時，投影片圖片、逐字稿和筆記會送到你登入的 Claude 或 Codex。"
                } else {
                    "寫筆記和檢查時，投影片圖片和筆記會送到你登入的 Claude 或 Codex。"
                },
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
                    .child(Checkbox::new("review").label("寫完後再檢查一遍").checked(self.review).on_change(cx.listener(
                        |form, checked: &bool, _, cx| {
                            form.review = *checked;
                            let review = form.review;
                            session::configure(cx, |settings| settings.review_after = review);
                            cx.notify();
                        },
                    )))
                    .child(
                        div()
                            .ml_6()
                            .font_px(12.)
                            .quiet(cx)
                            .child("核對內容和投影片、逐字稿是否一致，會多用一些額度。"),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(div().font_px(12.).quiet(cx).child(format!("已選 {} 份", self.selected.len())))
                    .child(ui::ghost("all", if all { "全部不選" } else { "全選" }).xsmall().on_click(cx.listener(
                        move |form, _, _, cx| {
                            let decks = form.decks.iter().filter(|_| !all);
                            form.selected = decks.map(|deck| deck.id.clone()).collect();
                            cx.notify();
                        },
                    )))
                    .child(div().flex_1())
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
        div()
            .relative()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .child(div().id("course").flex_1().min_h_0().overflow_y_scroll().child(content))
            .children(self.player.as_ref().map(|(player, _)| player.clone()))
    }
}
