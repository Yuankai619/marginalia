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
};
use crate::{
    net,
    session::{client, strings},
    shell::{self, Route},
    theme::tokens,
    ui::{self, Look as _},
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

pub fn section(course: &str, exams: &[ExamSummary], cx: &App) -> impl IntoElement + use<> {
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
                ui::pressable(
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
                )
            }))
            .into_any_element()
    };
    div().child(heading).child(content)
}
