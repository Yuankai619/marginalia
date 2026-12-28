//! What the note reviewers found (apps/web/src/components/reader/NoteChecks.tsx).

use std::{collections::HashSet, sync::Arc};

use gpui_kit::{
    AnyElement, AppContext as _, Context, Entity, IntoElement, ParentElement as _, Render, Styled as _, Window,
    assets::IconName,
    component::{Disableable as _, Icon, Sizable as _},
    div,
    prelude::*,
    px,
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

use super::ReaderPage;
use marginalia_client::{NoteStatus, ReaderJob};

impl ReaderPage {
    pub(super) fn note_error(&self, error: &str, cx: &Context<Self>) -> AnyElement {
        Empty::failed("讀不到這頁筆記", error.to_owned())
            .action(
                ui::outline("retry-note", "再試一次")
                    .on_click(cx.listener(|page, _, window, cx| page.load_note(window, cx))),
            )
            .render(cx)
            .into_any_element()
    }

    pub(super) fn check_view(&self, cx: &Context<Self>) -> AnyElement {
        let note = match &self.note {
            Some(Ok(note)) => note,
            Some(Err(error)) => return self.note_error(error, cx),
            None => return ui::loading("讀取筆記", cx),
        };
        if note.markdown.trim().is_empty() {
            return Empty::new(IconName::ClipboardCheck, "這頁還沒有筆記可以檢查").render(cx).into_any_element();
        }
        let busy = self.busy(cx);
        let check = |label: &'static str| {
            ui::outline("check-page", if busy { "處理中…" } else { label })
                .small()
                .icon(Icon::new(IconName::ClipboardCheck))
                .disabled(busy)
                .on_click(cx.listener(|page, _, window, cx| page.start_job(ReaderJob::Review(page.slide), window, cx)))
        };
        if self.review.as_ref().is_none_or(|review| review.stale) {
            let stale = self.review.is_some();
            let description = if note.meta.status == Some(NoteStatus::Edited) {
                "AI 會對照投影片和老師的講解找出問題。你改過的筆記只會列出意見，不會被動到。"
            } else {
                "AI 會對照投影片和老師的講解，看內容對不對、好不好懂、有沒有漏掉重點，能改的直接改好。"
            };
            return Empty::new(
                IconName::ClipboardCheck,
                if stale { "筆記在上次檢查之後改過了" } else { "這頁還沒檢查過" },
            )
            .description(description)
            .action(check(if stale { "重新檢查這頁" } else { "檢查這頁筆記" }))
            .render(cx)
            .into_any_element();
        }
        div()
            .child(div().flex().justify_end().mb_2().child(check("重新檢查")))
            .child(self.checks.clone())
            .into_any_element()
    }
}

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
        let page = div().flex().flex_col().gap_4();
        let Some(review) = &self.review else {
            return page;
        };
        let (fine, title, _) = review.summary();
        let warning = !fine;
        let tone = if warning { t.warning } else { t.success };
        let when = review.reviewed_at.as_deref().and_then(clock::date_time).map(|at| format!("檢查於 {at}"));
        let partial = (!review.failed.is_empty()).then(|| "下面的意見可能不完整".to_owned());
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
        .children(self.group(0, format!("已自動修正 {} 項", self.fixed.len()), "筆記已經改好", &self.fixed, cx))
        .children(self.group(
            1,
            format!("小建議 {} 項", self.suggestions.len()),
            "不影響理解，筆記沒有改",
            &self.suggestions,
            cx,
        ))
    }
}
