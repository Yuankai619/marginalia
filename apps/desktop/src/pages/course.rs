//! One course: materials, the note-writing job, exams, recordings and their alignment
//! (apps/web/src/pages/CourseHome.tsx).

use std::{collections::BTreeSet, rc::Rc, time::Duration};

use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, IntoElement, ObjectFit, ParentElement as _, Render,
    SharedString, Styled as _, StyledImage as _, Subscription, Task, Window,
    assets::IconName,
    component::{Disableable as _, Icon, Sizable as _, WindowExt as _, button::Button, checkbox::Checkbox},
    div,
    prelude::*,
    px,
};
use marginalia_client::{Alignment, CourseDetail, Deck, ExamSummary, Job, JobState, Material, TrashEntry, Video};
use marginalia_core::{images::file_url, time::VideoTime};

use super::{
    alignment::AlignmentView,
    exams,
    import::Import,
    prompt::{self, Wording},
    reader::playable,
    trash::{self, Changed, Doomed},
};
use crate::{
    accounts::{self, Claude},
    export, images, jobs, net,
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
    exams: Option<Result<Vec<ExamSummary>, String>>,
    deleted: Vec<TrashEntry>,
    /// Jobs that ended while this page was open.
    finished: BTreeSet<String>,
    retrying: Option<Task<()>>,
    show_hidden: bool,
    player: Option<(Entity<PlayerView>, Subscription)>,
    refreshing: Option<Task<()>>,
    _clock: Task<()>,
    _subscriptions: Vec<Subscription>,
}

type Loaded = (
    marginalia_client::Result<CourseDetail>,
    Option<Alignment>,
    marginalia_client::Result<Vec<ExamSummary>>,
    Vec<TrashEntry>,
);

impl CoursePage {
    pub fn new(id: String, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let subscription = cx.subscribe_in(&session(cx), window, |page: &mut Self, _, event, window, cx| {
            if let session::Event::Job(job) = event
                && job.course == page.id
            {
                if job.state.finished() {
                    page.finished.insert(job.id.clone());
                    images::forget(&file_url(&page.id, &["generated"]), cx);
                    page.refresh(window, cx);
                }
                cx.notify();
            }
        });
        let clock = cx.spawn(async move |page, cx| {
            // Whoever waits for a long job sees that time is passing.
            loop {
                cx.background_executor().timer(Duration::from_secs(20)).await;
                if page.update(cx, |_: &mut Self, cx| cx.notify()).is_err() {
                    break;
                }
            }
        });
        let this = cx.entity().downgrade();
        let mut page = Self {
            alignment: cx.new(|_| AlignmentView::new(id.clone())),
            import: Import::of(&id, this, cx),
            id,
            owner: None,
            course: None,
            deleted: Vec::new(),
            exams: None,
            finished: BTreeSet::new(),
            retrying: None,
            show_hidden: false,
            player: None,
            refreshing: None,
            _clock: clock,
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
        (course, alignment.ok(), exams, trash)
    }

    fn show(
        &mut self,
        folder: String,
        (course, alignment, exams, trash): Loaded,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let (Some(Ok(_)), Err(error)) = (&self.course, &course) {
            // What is on screen is still good.
            return ui::notify_error("更新畫面失敗", error, window, cx);
        }
        let (decks, videos) =
            course.as_ref().map(|course| (course.decks.clone(), course.videos.clone())).unwrap_or_default();
        self.alignment.update(cx, |view, cx| view.show(alignment.unwrap_or_default(), decks, videos, cx));
        if let Ok(course) = &course {
            images::loaded(&course.info, cx);
            self.owner = Owner::new(folder, course.info.uid.clone());
        }
        self.course = Some(course.map_err(|error| error.to_string()));
        self.exams = Some(exams.map_err(|error| error.to_string()));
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
        self.refreshing = Some(net::load(
            window,
            cx,
            Self::fetch(client, self.id.clone()),
            move |page: &mut Self, loaded, window, cx| page.show(folder, loaded, window, cx),
        ));
    }

    fn read_again(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.course = None;
        self.refresh(window, cx);
        cx.notify();
    }

    /// What the page shows of the course's jobs, the newest first: those under way, those that ended here, and an earlier
    /// failure nobody has seen to yet.
    fn jobs(&self, cx: &App) -> Vec<Job> {
        let session = session(cx);
        let mut jobs: Vec<_> = session.read(cx).jobs.values().filter(|job| job.course == self.id).cloned().collect();
        jobs.sort_by(|a, b| b.created_at.cmp(&a.created_at));
        let quiet = jobs.iter().all(|job| job.state.finished());
        let last = jobs.iter().find(|job| job.state.finished()).map(|job| job.id.clone());
        jobs.retain(|job| {
            let forgotten = quiet && job.state == JobState::Failed && last.as_ref() == Some(&job.id);
            !job.state.finished() || (!jobs::dismissed(&job.id, cx) && (self.finished.contains(&job.id) || forgotten))
        });
        jobs
    }

    fn ask_what_to_generate(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Ok(course)) = &self.course else {
            return;
        };
        let decks = course.visible_decks();
        // What is left to do; everything when nothing is.
        let unfinished: BTreeSet<_> =
            decks.iter().filter(|deck| CourseDetail::unfinished(deck)).map(|deck| deck.id.clone()).collect();
        let all = || decks.iter().map(|deck| deck.id.clone()).collect();
        let selected = if unfinished.is_empty() { all() } else { unfinished };
        let (page, videos) = (cx.entity(), !course.videos.is_empty());
        let review = session::settings(cx).review_after;
        accounts::accounts(cx).update(cx, |accounts, cx| accounts.reload(cx));
        let form = cx.new(|cx| Generate {
            page,
            decks,
            videos,
            selected,
            review,
            sending: None,
            error: None,
            _accounts: cx.observe(&accounts::accounts(cx), |_, _, cx| cx.notify()),
        });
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

    fn material_actions(&self, kind: Material, id: &str, title: &str, cx: &mut Context<Self>) -> [Action; 2] {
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
            let goes = match kind {
                Material::Video => "筆記會留著，但裡面指向這部錄影的時間點就不能播放。30 天內可以復原。",
                Material::Deck => "它的筆記也不會再出現。30 天內可以復原。",
            };
            let about = Doomed { title: title.clone(), description: goes, action: "刪除" };
            trash::delete(about, request, changed.clone(), changed.clone(), window, cx);
        };
        [Action::new("重新命名", IconName::Pencil, rename), Action::new("刪除", IconName::Trash, delete).danger()]
    }

    fn deck_actions(&self, deck: &Deck, cx: &mut Context<Self>) -> Vec<Action> {
        let [rename, delete] = self.material_actions(Material::Deck, &deck.id, &deck.title, cx);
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
            let id = id.clone();
            move |window: &mut Window, cx: &mut App| export::open(id.clone(), window, cx)
        };
        let delete = move |window: &mut Window, cx: &mut App| {
            let (course, back) = (id.clone(), Route::Course(id.clone()));
            let request = move |client: marginalia_client::Client| {
                let course = course.clone();
                net::send(async move { client.delete_course(&course).await })
            };
            trash::delete(
                Doomed {
                    title: title.clone(),
                    description: "投影片、錄影、筆記和考前複習會一起刪除。30 天內可以在課程列表的「最近刪除」復原。",
                    action: "刪除課程",
                },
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
        if job.kind == "export" {
            // What it would publish has to be confirmed again.
            return export::open(self.id.clone(), window, cx);
        }
        let Some(client) = client(cx).filter(|_| self.retrying.is_none()) else {
            return;
        };
        let (job, old) = (job.clone(), job.id.clone());
        let work = async move {
            match job.recording() {
                Some(recording) => client.process_again(recording).await.map(drop),
                None => client.repeat_job(&job).await.map(drop),
            }
        };
        self.retrying = Some(net::load(window, cx, work, move |page: &mut Self, result, window, cx| {
            page.retrying = None;
            match result {
                Ok(()) => jobs::dismiss(&old, cx),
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

    fn job_card(&self, course: &CourseDetail, job: &Job, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let to = |label: &'static str, route: Route| {
            ui::outline(SharedString::from(format!("open-{}", job.id)), label)
                .small()
                .on_click(move |_, window, cx| shell::go(route.clone(), window, cx))
                .into_any_element()
        };
        let result = match (job.kind.as_str(), job.recording(), job.exam()) {
            ("export", ..) => Some(export::download(&self.id, &job.id).into_any_element()),
            (_, Some(recording), _) => Some(to("看逐字稿", Route::Result(recording.into()))),
            ("exam", _, Some(exam)) => {
                Some(to("打開考前複習", Route::Exam { course: self.id.clone(), exam: exam.into(), tab: None }))
            }
            ("pipeline", ..) => course
                .visible_decks()
                .into_iter()
                .find(|deck| deck.note_count > 0)
                .map(|deck| to("開始讀", Route::Reader { course: self.id.clone(), deck: deck.id, slide: 1 })),
            _ => None,
        };
        let retry = jobs::retryable(job).then(|| {
            let (page, job) = (cx.entity(), job.clone());
            Rc::new(move |window: &mut Window, cx: &mut App| page.update(cx, |page, cx| page.retry(&job, window, cx)))
                as Rc<dyn Fn(&mut Window, &mut App)>
        });
        jobs::Card {
            job,
            labels: &jobs::LABELS,
            retry,
            retrying: self.retrying.is_some(),
            note: None,
            result: result.into_iter().collect(),
        }
        .render(cx)
    }

    /// One recorded here leads to its result: who says what, and the transcript.
    fn video_title(&self, video: &Video, cx: &App) -> AnyElement {
        let title = div().font_px(13.5).medium();
        let Some(recording) = video.recording() else {
            return title.child(video.title.clone()).into_any_element();
        };
        let route = Route::Result(recording.into());
        let id = SharedString::from(format!("result-{}", video.id));
        title
            .flex()
            .child(
                ui::pressable(id, video.title.clone(), cx, move |_, window, cx| shell::go(route.clone(), window, cx))
                    .role(gpui_kit::Role::Link)
                    .min_w_0()
                    .rounded(px(4.))
                    .border_1()
                    .border_color(gpui_kit::transparent_black())
                    .text_color(tokens(cx).brand)
                    .hover(|style| style.underline())
                    .child(video.title.clone()),
            )
            .into_any_element()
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
                        let menu = ui::more(
                            SharedString::from(format!("video-menu-{}", video.id)).into(),
                            format!("「{}」的更多動作", video.title).into(),
                            self.material_actions(Material::Video, &video.id, &video.title, cx).into(),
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
                            .min_h(px(48.))
                            .child(
                                Icon::new(if video.kind.as_deref() == Some("audio") {
                                    IconName::AudioLines
                                } else {
                                    IconName::Film
                                })
                                .size(px(16.))
                                .text_color(t.muted_foreground),
                            )
                            .child(
                                div().flex_1().min_w_0().child(self.video_title(video, cx)).child(
                                    div()
                                        .flex()
                                        .flex_wrap()
                                        .gap_x_3()
                                        .font_px(12.)
                                        .quiet(cx)
                                        .children(video.date.as_ref().map(|date| date.replace('-', "/")))
                                        .child(duration(video.duration))
                                        .children(video.transcript_status.as_ref().map(|status| {
                                            if status == "done" { "已有逐字稿" } else { "還沒轉成文字" }
                                        })),
                                ),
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
        let jobs = self.jobs(cx);
        let running = jobs.iter().any(|job| job.kind == "pipeline" && !job.state.finished());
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
                    .when(!visible.is_empty(), |header| {
                        header.child(
                            ui::primary("generate", "產生筆記")
                                .disabled(running)
                                .on_click(cx.listener(|page, _, window, cx| page.ask_what_to_generate(window, cx))),
                        )
                    })
                    .child(super::recording::button(Some(self.id.clone())))
                    .child(menu),
            )
            .when(!jobs.is_empty(), |page| {
                let cards: Vec<_> = jobs.iter().map(|job| self.job_card(course, job, cx).into_any_element()).collect();
                page.child(div().flex().flex_col().gap_3().children(cards))
            })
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
            .children(self.exams.as_ref().map(|exams| exams::section(&self.id, exams, &changed, cx)))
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
    error: Option<String>,
    _accounts: Subscription,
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
        self.error = None;
        let work = async move { client.start_pipeline(&course, &decks, review).await };
        self.sending = Some(net::load(window, cx, work, |form: &mut Self, result, window, cx| {
            form.sending = None;
            match result {
                Ok(_) => window.close_dialog(cx),
                Err(error) => form.error = Some(error.to_string()),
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
            let pick = Checkbox::new(SharedString::from(format!("pick-{id}")))
                .label(deck.title.clone())
                .checked(self.selected.contains(&id))
                .on_change(cx.listener(move |form, checked: &bool, _, cx| {
                    if *checked {
                        form.selected.insert(id.clone());
                    } else {
                        form.selected.remove(&id);
                    }
                    cx.notify();
                }));
            div()
                .flex()
                .items_center()
                .gap_3()
                .child(div().flex_1().min_w_0().child(pick))
                .child(div().flex_shrink_0().font_px(12.).quiet(cx).child(note_progress(deck)))
        });
        let rows: Vec<_> = rows.collect();
        let all = self.selected.len() == self.decks.len();
        let some = !all && !self.selected.is_empty();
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
            .children(accounts::claude_notice(cx))
            .child(
                Checkbox::new("all")
                    .label(format!("全選（已選 {} 份）", self.selected.len()))
                    .checked(all)
                    .indeterminate(some)
                    .on_change(cx.listener(move |form, _: &bool, _, cx| {
                        let decks = form.decks.iter().filter(|_| !all);
                        form.selected = decks.map(|deck| deck.id.clone()).collect();
                        cx.notify();
                    })),
            )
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
                            .child("核對內容和投影片、逐字稿是否一致，會多用一些 Claude 額度。"),
                    ),
            )
            .children(self.error.as_ref().map(|why| ui::problem(format!("無法開始：{why}"), cx)))
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap_2()
                    .child(ui::ghost("cancel", "取消").on_click(|_, window, cx| window.close_dialog(cx)))
                    .child(start_button(self, cx)),
            )
    }
}

fn start_button(form: &Generate, cx: &mut Context<Generate>) -> Button {
    let claude = accounts::claude(cx);
    let label = match (&form.sending, claude) {
        (Some(_), _) => "開始中…",
        (_, Claude::Asking) => "確認帳號中…",
        _ => "開始產生",
    };
    ui::primary("start", label)
        .disabled(form.selected.is_empty() || form.sending.is_some() || claude != Claude::Ready)
        .on_click(cx.listener(|form, _, window, cx| form.start(window, cx)))
}

impl Render for CoursePage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let content = match &self.course {
            None => ui::loading("讀取課程", cx),
            Some(Err(error)) => {
                let page = cx.entity();
                let again = move |window: &mut Window, cx: &mut App| {
                    page.update(cx, |page, cx| page.read_again(window, cx));
                };
                Empty::failed("無法開啟這門課", error.clone())
                    .action(
                        div().flex().gap_2().child(ui::retry("read-again", again)).child(
                            ui::ghost("home", "回到課程列表")
                                .on_click(|_, window, cx| shell::go(Route::Courses, window, cx)),
                        ),
                    )
                    .render(cx)
                    .into_any_element()
            }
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
