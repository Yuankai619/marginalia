//! The course page's「考前複習」section (apps/web/src/components/exam/ExamList.tsx).

use gpui_kit::{
    App, IntoElement, ParentElement as _, SharedString, Styled as _, Window,
    assets::IconName,
    component::{Icon, Sizable as _},
    div,
    prelude::*,
    px,
};
use marginalia_client::ExamSummary;

use super::{
    exam::Tab,
    prompt::{self, Wording},
    trash::{self, Changed},
};
use crate::{
    net,
    session::{client, strings},
    shell::{self, Route},
    theme::tokens,
    ui::{self, Action, Look as _},
};

fn create(course: String, window: &mut Window, cx: &mut App) {
    let s = strings(cx);
    let wording = Wording {
        title: s.new_exam.into(),
        description: s.exam_prep_hint.into(),
        label: s.exam_title.into(),
        placeholder: s.exam_title_placeholder.into(),
        action: s.create.into(),
        cancel: s.cancel.into(),
        failed: s.save_failed.into(),
    };
    let target = course.clone();
    prompt::open(
        wording,
        "",
        move |title, _, cx| {
            let course = course.clone();
            client(cx).map(|client| net::send(async move { client.create_exam(&course, &title).await }))
        },
        move |exam, window, cx| {
            shell::go(Route::Exam { course: target.clone(), exam: exam.id.clone(), tab: Some(Tab::Setup) }, window, cx);
        },
        window,
        cx,
    );
}

fn actions(course: &str, exam: &ExamSummary, changed: &Changed) -> Vec<Action> {
    let rename = {
        let (course, id, title, changed) = (course.to_owned(), exam.id.clone(), exam.title.clone(), changed.clone());
        move |window: &mut Window, cx: &mut App| {
            let (course, id, changed) = (course.clone(), id.clone(), changed.clone());
            prompt::open(
                Wording::rename("重新命名", "名稱"),
                &title,
                move |title, _, cx| {
                    let (course, id) = (course.clone(), id.clone());
                    client(cx).map(|client| net::send(async move { client.rename_exam(&course, &id, &title).await }))
                },
                move |_, window, cx| changed(window, cx),
                window,
                cx,
            );
        }
    };
    let delete = {
        let (course, id, title, changed) = (course.to_owned(), exam.id.clone(), exam.title.clone(), changed.clone());
        move |window: &mut Window, cx: &mut App| {
            let (course, id) = (course.clone(), id.clone());
            let request = move |client: marginalia_client::Client| {
                let (course, id) = (course.clone(), id.clone());
                net::send(async move { client.delete_exam(&course, &id).await })
            };
            let goes = "的講義、題目和作答紀錄會一起刪除。";
            trash::delete(title.clone(), goes, request, changed.clone(), changed.clone(), window, cx);
        }
    };
    vec![Action::new("重新命名", IconName::Pencil, rename), Action::new("刪除", IconName::Trash, delete).danger()]
}

/// `changed` runs after an exam was renamed, deleted or restored.
pub fn section(course: &str, exams: &[ExamSummary], changed: &Changed, cx: &App) -> impl IntoElement + use<> {
    let t = *tokens(cx);
    let s = strings(cx);
    let id = course.to_owned();
    let heading = div()
        .flex()
        .items_center()
        .gap_2()
        .mb_3()
        .child(div().font_px(15.).strong().child(s.exam_prep))
        .child(div().flex_1().min_w_0().truncate().font_px(12.5).quiet(cx).child(s.exam_prep_hint))
        .child(ui::outline("new-exam", s.new_exam).small().icon(IconName::Plus).on_click({
            let id = id.clone();
            move |_, window, cx| create(id.clone(), window, cx)
        }));
    let content = if exams.is_empty() {
        ui::pressable("first-exam", s.no_exams, cx, move |_, window, cx| create(id.clone(), window, cx))
            .flex()
            .items_center()
            .gap_3()
            .rounded(px(10.))
            .border_1()
            .border_dashed()
            .border_color(t.border)
            .px_4()
            .py_5()
            .hover(|style| style.bg(t.muted))
            .child(Icon::new(IconName::ClipboardList).size(px(20.)).text_color(t.muted_foreground))
            .child(
                div()
                    .child(div().font_px(13.5).medium().child(s.no_exams))
                    .child(div().font_px(12.5).quiet(cx).child(s.no_exams_hint)),
            )
            .into_any_element()
    } else {
        div()
            .grid()
            .grid_cols(3)
            .gap_3()
            .children(exams.iter().map(|exam| {
                let route = Route::Exam { course: course.to_owned(), exam: exam.id.clone(), tab: None };
                let menu = ui::more(
                    SharedString::from(format!("exam-menu-{}", exam.id)).into(),
                    format!("「{}」的更多動作", exam.title).into(),
                    actions(course, exam, changed),
                );
                let card = ui::pressable(
                    SharedString::from(format!("exam-{}", exam.id)),
                    exam.title.clone(),
                    cx,
                    move |_, window, cx| shell::go(route.clone(), window, cx),
                )
                .card(cx)
                .flex()
                .items_center()
                .gap_3()
                .p_3p5()
                .pr(px(48.))
                .hover(|style| style.border_color(t.foreground.opacity(0.35)))
                .child(
                    div()
                        .flex()
                        .flex_shrink_0()
                        .items_center()
                        .justify_center()
                        .size(px(36.))
                        .rounded(px(8.))
                        .bg(t.brand_soft)
                        .text_color(t.brand)
                        .child(Icon::new(IconName::GraduationCap).size(px(18.))),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(div().truncate().font_px(14.).medium().child(exam.title.clone()))
                        .child(
                            div()
                                .flex()
                                .gap_3()
                                .font_px(12.)
                                .quiet(cx)
                                .child(s.sections(exam.section_count))
                                .child(s.questions(exam.question_count)),
                        ),
                );
                div().relative().child(card).child(
                    div()
                        .absolute()
                        .right_2()
                        .top_0()
                        .bottom_0()
                        .flex()
                        .items_center()
                        .child(div().occlude().child(menu)),
                )
            }))
            .into_any_element()
    };
    div().child(heading).child(content)
}
