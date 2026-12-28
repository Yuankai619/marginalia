//! `.prose-note` and `.prose-chat` of apps/web/src/styles/app.css.

use gpui_kit::{
    App, FontWeight, HighlightStyle, Overflow, StyleRefinement, Styled as _, base::text::TextViewStyle,
    component::ActiveTheme as _, px, relative, rems,
};

use super::Kind;
use crate::theme::tokens;

pub fn prose(kind: Kind, cx: &App) -> TextViewStyle {
    let t = *tokens(cx);
    let mono = cx.theme().mono_font_family.clone();
    let base = kind.font_size();
    let mut table =
        StyleRefinement::default().rounded(px(8.)).border_1().border_color(t.border).text_size(px(base * 0.92));
    table.overflow.x = Some(Overflow::Scroll);
    TextViewStyle::default()
        .with_dark(t.dark)
        .with_foreground(t.foreground)
        .with_muted_foreground(t.muted_foreground)
        .with_link(t.brand)
        .with_link_hover(t.brand)
        .with_selection(cx.theme().colors.selection)
        .with_code_background(t.muted)
        .with_border(t.border)
        .with_strong(HighlightStyle { font_weight: Some(FontWeight::BOLD), ..Default::default() })
        .with_paragraph_gap(rems(if kind == Kind::Note { 0.8 } else { 0.55 }))
        .with_heading(move |level| {
            let heading = StyleRefinement::default().font_weight(FontWeight::BOLD).line_height(relative(1.4));
            match (kind, level) {
                (Kind::Chat, _) => heading.text_size(px(base)).pt(px(6.)),
                (_, 1) => heading.text_size(px(base * 1.35)).pt(px(10.)),
                (_, 2) => {
                    heading.text_size(px(base * 1.18)).pt(px(12.)).pb(px(5.)).border_b_1().border_color(t.hairline)
                }
                (_, 3) => heading.text_size(px(base * 1.04)).pt(px(8.)),
                _ => heading.text_size(px(base)).pt(px(6.)),
            }
        })
        .with_code_block(
            StyleRefinement::default()
                .font_family(mono.clone())
                .text_size(px(12.5))
                .line_height(relative(1.6))
                .px(px(14.))
                .py(px(12.))
                .rounded(px(8.))
                .border_1()
                .border_color(t.hairline)
                .bg(t.muted),
        )
        .with_inline_code_style(
            StyleRefinement::default()
                .font_family(mono)
                .text_size(px(base * 0.88))
                .px(px(4.))
                .rounded(px(4.))
                .bg(t.muted),
        )
        .with_list_style(StyleRefinement::default().text_color(t.muted_foreground))
        .with_blockquote_style(StyleRefinement::default().border_color(t.border).text_color(t.muted_foreground))
        .with_table(table)
        .with_table_head(
            StyleRefinement::default().bg(t.muted).text_color(t.foreground).font_weight(FontWeight::SEMIBOLD),
        )
        .with_table_cell(StyleRefinement::default().px(px(12.)).py(px(7.)).border_color(t.hairline))
}
