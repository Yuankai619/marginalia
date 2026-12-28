//! What the note reviewers found (apps/web/src/components/reader/NoteChecks.tsx).

use std::{collections::HashSet, sync::Arc};

use gpui_kit::{
    AppContext as _, Context, Entity, IntoElement, ParentElement as _, Render, Styled as _, Window, assets::IconName,
    component::Icon, div, prelude::*, px, relative,
};
use marginalia_core::{
    images::ImageSource,
    review::{Finding, Review, Severity, reviewer_name},
};

use crate::{
    clock,
    markdown::{Kind, Markdown},
    theme::{mix, tokens},
    ui::{self, Empty, Look as _},
};

const INTRO: &str = "三位 AI 檢查員會對照投影片和老師的講解看這頁筆記：內容對不對、沒有基礎的人讀不讀得懂、有沒有漏掉老師講的重點。\
發現問題會自動改好筆記，改不好的才留給你。";

struct Card {
    reviewer: String,
    severity: Severity,
    quote: Option<Entity<Markdown>>,
    problem: Entity<Markdown>,
    fix: Option<Entity<Markdown>>,
}

#[derive(Default)]
pub struct Checks {
    review: Option<Review>,
    open: Vec<Card>,
    fixed: Vec<Card>,
    suggestions: Vec<Card>,
    unfolded: [bool; 2],
}

impl Checks {
    pub fn show(
        &mut self,
        review: Option<Review>,
        images: &ImageSource,
        playable: &Arc<HashSet<String>>,
        cx: &mut Context<Self>,
    ) {
        let mut cards = |findings: &[Finding]| {
            let mut text = |text: &str| {
                let view = Markdown::new(Kind::Chat, text.to_owned()).images(images.clone()).playable(playable.clone());
                (!text.is_empty()).then(|| cx.new(|_| view))
            };
            let mut card = |finding: &Finding| {
                Some(Card {
                    reviewer: reviewer_name(&finding.reviewer).to_owned(),
                    severity: finding.severity,
                    quote: text(&finding.quote),
                    problem: text(&finding.problem)?,
                    fix: text(&finding.fix),
                })
            };
            findings.iter().filter_map(&mut card).collect::<Vec<_>>()
        };
        let (open, fixed, suggestions) = match review.as_ref().filter(|review| !review.stale) {
            Some(review) => (cards(&review.open), cards(&review.fixed), cards(&review.suggestions)),
            None => Default::default(),
        };
        *self = Self { review, open, fixed, suggestions, unfolded: [false; 2] };
        cx.notify();
    }

    fn cards(cards: &[Card], settled: bool, cx: &Context<Self>) -> impl IntoElement + use<> {
        let t = *tokens(cx);
        let tone = |severity| match severity {
            Severity::High => t.danger,
            Severity::Medium => t.warning,
            Severity::Low => t.muted_foreground,
        };
        div().flex().flex_col().gap_2().children(cards.iter().map(|card| {
            div()
                .card(cx)
                .when(!settled && card.severity == Severity::High, |style| style.border_color(t.danger.opacity(0.4)))
                .p(px(14.))
                .flex()
                .flex_col()
                .gap(px(10.))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1p5()
                        .child(div().font_px(12.5).medium().child(card.reviewer.clone()))
                        .when(!settled, |row| row.child(ui::tag(card.severity.label(), tone(card.severity), cx))),
                )
                .children(card.quote.clone().map(|quote| {
                    div()
                        .flex()
                        .gap_2()
                        .rounded(px(6.))
                        .bg(t.muted)
                        .px_2p5()
                        .py_2()
                        .quiet(cx)
                        .child(ui::icon(IconName::Quote).mt(px(5.)))
                        .child(quote)
                }))
                .child(card.problem.clone())
                .children(card.fix.clone().map(|fix| {
                    div()
                        .flex()
                        .gap_2()
                        .border_t_1()
                        .border_color(t.hairline)
                        .pt_2()
                        .child(ui::icon(IconName::Wrench).mt(px(5.)).text_color(t.muted_foreground))
                        .child(fix)
                }))
        }))
    }

    fn group(
        &self,
        index: usize,
        title: String,
        hint: &'static str,
        cards: &[Card],
        cx: &Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        let open = self.unfolded[index];
        (!cards.is_empty()).then(|| {
            div()
                .flex()
                .flex_col()
                .gap_2()
                .child(
                    ui::pressable(
                        ("group", index),
                        title.clone(),
                        cx,
                        cx.listener(move |checks, _, _, cx| {
                            checks.unfolded[index] = !checks.unfolded[index];
                            cx.notify();
                        }),
                    )
                    .aria_expanded(open)
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .rounded(px(6.))
                    .border_1()
                    .border_color(gpui_kit::transparent_black())
                    .px_1()
                    .py_1p5()
                    .hover(|style| style.bg(tokens(cx).muted))
                    .child(ui::icon(if open { IconName::ChevronDown } else { IconName::ChevronRight }))
                    .child(div().flex_shrink_0().font_px(13.).medium().child(title))
                    .child(div().min_w_0().truncate().font_px(12.).quiet(cx).child(hint)),
                )
                .when(open, |group| group.child(Self::cards(cards, index == 0, cx)))
        })
    }
}

impl Render for Checks {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = *tokens(cx);
        let page = div().flex().flex_col().gap_4().child(
            div()
                .flex()
                .gap_2()
                .rounded(px(8.))
                .bg(t.muted)
                .px_3()
                .py_2p5()
                .font_px(12.5)
                .line_height(relative(1.6))
                .quiet(cx)
                .child(ui::icon(IconName::Info).mt(px(3.)))
                .child(div().min_w_0().child(INTRO)),
        );
        let Some(review) = &self.review else {
            return page.child(
                Empty::new(IconName::ClipboardCheck, "這頁還沒做過筆記檢查")
                    .description("產生筆記時會自動檢查；也可以在 AI 助教選「檢查筆記」請它看一遍。")
                    .render(cx),
            );
        };
        if review.stale {
            return page.child(
                Empty::new(IconName::ClipboardCheck, "筆記在檢查之後改過了")
                    .description("之前的檢查意見對應的是舊版內容，所以先不顯示。下次產生或重新檢查筆記時會再檢查一次。")
                    .render(cx),
            );
        }
        let (fine, title, _) = review.summary();
        let warning = !fine;
        let tone = if warning { t.warning } else { t.success };
        let when = review.reviewed_at.as_deref().and_then(clock::date_time).map(|at| format!("檢查於 {at}"));
        let partial =
            (!review.failed.is_empty()).then(|| "下次產生或重新檢查筆記時會再跑一次，下面的意見可能不完整".to_owned());
        let detail = [when, partial].into_iter().flatten().collect::<Vec<_>>().join("。");
        page.child(
            div()
                .flex()
                .gap_2p5()
                .rounded(px(8.))
                .border_1()
                .border_color(mix(tone, t.background, 0.4))
                .bg(mix(tone, t.background, 0.08))
                .px(px(14.))
                .py_3()
                .child(
                    Icon::new(if warning { IconName::Info } else { IconName::CircleCheck })
                        .size(px(16.))
                        .mt(px(2.))
                        .text_color(tone),
                )
                .child(
                    div()
                        .min_w_0()
                        .font_px(13.)
                        .child(div().medium().child(title))
                        .when(!detail.is_empty(), |text| text.child(div().font_px(12.).quiet(cx).child(detail))),
                ),
        )
        .when(!self.open.is_empty(), |page| page.child(Self::cards(&self.open, false, cx)))
        .children(self.group(
            0,
            format!("已自動修正 {} 項", self.fixed.len()),
            "檢查員指出、修訂筆記時已處理的地方",
            &self.fixed,
            cx,
        ))
        .children(self.group(
            1,
            format!("小建議 {} 項", self.suggestions.len()),
            "不影響理解，沒有自動修改",
            &self.suggestions,
            cx,
        ))
    }
}
