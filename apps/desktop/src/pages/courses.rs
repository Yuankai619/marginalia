//! All courses (apps/web/src/pages/Courses.tsx).

use gpui_kit::{
    AppContext as _, Context, Entity, IntoElement, ParentElement as _, Render, Styled as _, Task, Window,
    assets::IconName,
    component::{
        Icon,
        input::{Input, InputState},
    },
    div,
    prelude::*,
    px,
};
use marginalia_client::{Course, TrashEntry};

use super::{
    prompt::{self, Wording},
    trash,
};
use crate::{
    net,
    session::client,
    shell::{self, Route},
    theme::tokens,
    ui::{self, Empty, Look as _},
};

pub struct CoursesPage {
    courses: Option<Result<Vec<Course>, String>>,
    deleted: Vec<TrashEntry>,
    query: Entity<InputState>,
    loading: Option<Task<()>>,
}

impl CoursesPage {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let query = cx.new(|cx| InputState::new(window, cx).placeholder("搜尋課程"));
        cx.observe(&query, |_, _, cx| cx.notify()).detach();
        let mut page = Self { courses: None, deleted: Vec::new(), query, loading: None };
        page.load(window, cx);
        page
    }

    fn load(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(client) = client(cx) else { return };
        let work = async move { tokio::join!(client.courses(), client.trash()) };
        self.loading = Some(net::load(window, cx, work, |page: &mut Self, (courses, trash), _, _| {
            page.courses = Some(courses.map_err(|error| error.to_string()));
            // There is no telling which course a damaged entry came from, so they are listed here.
            page.deleted = trash.unwrap_or_default();
            page.deleted.retain(|entry| entry.damaged || entry.kind == "course");
        }));
    }

    fn create(window: &mut Window, cx: &mut gpui_kit::App) {
        let wording = Wording {
            title: "新增課程".into(),
            description: "".into(),
            label: "課程名稱".into(),
            placeholder: "例如：作業系統".into(),
            action: "建立課程".into(),
            sending: "建立中…".into(),
            cancel: "取消".into(),
        };
        prompt::open(
            wording,
            "",
            |title, _, cx| client(cx).map(|client| net::send(async move { client.create_course(&title).await })),
            |course, window, cx| shell::go(Route::Course(course.id), window, cx),
            window,
            cx,
        );
    }

    fn list(&self, courses: &[Course], cx: &mut Context<Self>) -> gpui_kit::Div {
        let new = || {
            ui::primary("create-first", "新增課程")
                .icon(IconName::Plus)
                .on_click(|_, window, cx| Self::create(window, cx))
        };
        if courses.is_empty() {
            return Empty::new(IconName::Library, "還沒有課程")
                .description("新增一門課，再把投影片和錄影放進去。")
                .action(new())
                .render(cx);
        }
        let query = self.query.read(cx).value().trim().to_lowercase();
        let shown: Vec<_> = courses
            .iter()
            .filter(|course| {
                format!("{} {}", course.title, course.subtitle.as_deref().unwrap_or_default())
                    .to_lowercase()
                    .contains(&query)
            })
            .collect();
        if shown.is_empty() {
            let clear = cx.listener(|page, _, window, cx| {
                page.query.update(cx, |query, cx| {
                    query.set_value("", window, cx);
                    query.focus(window, cx);
                });
            });
            return Empty::new(IconName::Search, "找不到符合的課程")
                .action(ui::outline("clear-search", "清除搜尋").on_click(clear))
                .render(cx);
        }
        div().grid().grid_cols(3).gap_3().children(shown.into_iter().map(|course| card(course, cx)))
    }
}

fn card(course: &Course, cx: &gpui_kit::App) -> impl IntoElement + use<> {
    let t = *tokens(cx);
    let route = Route::Course(course.id.clone());
    let count = |icon, text: String| div().flex().items_center().gap_1p5().child(ui::icon(icon)).child(text);
    ui::pressable(
        gpui_kit::SharedString::from(format!("course-{}", course.id)),
        course.title.clone(),
        cx,
        move |_, window, cx| shell::go(route.clone(), window, cx),
    )
    .card(cx)
    .flex()
    .flex_col()
    .p_5()
    .hover(|style| style.border_color(t.foreground.opacity(0.35)))
    .child(
        div()
            .flex()
            .items_center()
            .justify_center()
            .size(px(36.))
            .rounded(px(8.))
            .bg(t.brand_soft)
            .text_color(t.brand)
            .child(Icon::new(IconName::BookOpen).size(px(18.))),
    )
    .child(div().mt_4().font_px(16.).strong().child(course.title.clone()))
    .children(
        course
            .subtitle
            .clone()
            .filter(|text| !text.is_empty())
            .map(|text| div().mt_1().font_px(13.).quiet(cx).child(text)),
    )
    .child(
        div()
            .flex()
            .flex_wrap()
            .flex_1()
            .items_end()
            .gap_x_4()
            .gap_y_1()
            .pt_6()
            .font_px(12.5)
            .quiet(cx)
            .child(count(IconName::Presentation, format!("{} 份投影片", course.deck_count)))
            .child(count(IconName::Film, format!("{} 部錄影", course.video_count))),
    )
}

impl Render for CoursesPage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let many = matches!(&self.courses, Some(Ok(courses)) if courses.len() > 3);
        let any = match &self.courses {
            Some(Ok(courses)) => !courses.is_empty(),
            Some(Err(_)) => true,
            None => false,
        };
        let content = match &self.courses {
            None => ui::loading("讀取課程", cx),
            Some(Err(error)) => {
                let page = cx.entity();
                let again = move |window: &mut Window, cx: &mut gpui_kit::App| {
                    page.update(cx, |page, cx| {
                        page.courses = None;
                        page.load(window, cx);
                        cx.notify();
                    });
                };
                Empty::failed("無法讀取課程", error.clone())
                    .action(ui::retry("read-again", again))
                    .render(cx)
                    .into_any_element()
            }
            Some(Ok(courses)) => self.list(courses, cx).into_any_element(),
        };
        let page = cx.entity().downgrade();
        let changed: trash::Changed = std::rc::Rc::new(move |window, cx| {
            let _ = page.update(cx, |page, cx| page.load(window, cx));
        });
        div().id("courses").flex_1().min_h_0().overflow_y_scroll().child(
            div()
                .w_full()
                .max_w(px(1024.))
                .mx_auto()
                .px_6()
                .py(px(48.))
                .child(
                    div()
                        .flex()
                        .items_end()
                        .justify_between()
                        .gap_4()
                        .child(
                            div()
                                .child(div().font_px(28.).strong().child("我的課程"))
                                .child(div().mt_1p5().font_px(14.).quiet(cx).child("投影片、錄影和筆記放在一起讀")),
                        )
                        .child(div().flex_1())
                        .child(super::recording::button(None))
                        // The empty page has its own, in the middle of it.
                        .children(any.then(|| {
                            ui::primary("create", "新增課程")
                                .icon(IconName::Plus)
                                .on_click(|_, window, cx| Self::create(window, cx))
                        })),
                )
                .when(many, |page| {
                    page.child(
                        div().mt_8().max_w(px(384.)).child(
                            Input::new(&self.query)
                                .prefix(ui::icon(IconName::Search))
                                .cleanable(true)
                                .aria_label("搜尋課程"),
                        ),
                    )
                })
                .child(div().mt_8().child(content))
                .children(trash::button(&self.deleted, changed).map(|button| div().mt_6().flex().child(button))),
        )
    }
}
