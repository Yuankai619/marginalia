//! What the lecturer said on this page, line by line.

use std::{collections::HashSet, sync::Arc};

use gpui_kit::{
    Context, EventEmitter, IntoElement, ParentElement as _, Render, SharedString, Styled as _, TestSupportExt as _,
    Window, assets::IconName, base::text::TextView, component::ActiveTheme as _, div, prelude::*, px, relative,
};
use marginalia_client::Line;
use marginalia_core::time::{VideoTime, format_time};

use crate::{
    markdown::{Play, Selected},
    theme::tokens,
    ui::{self, Empty, Look as _},
};

#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    pub video: String,
    pub line: Line,
}

/// `None` while loading.
pub struct TranscriptList {
    parts: Option<Vec<(Part, SharedString)>>,
    playable: Arc<HashSet<String>>,
    /// For the strip under the slide.
    compact: bool,
}

impl EventEmitter<Selected> for TranscriptList {}

impl TranscriptList {
    pub fn new(compact: bool) -> Self {
        Self { parts: None, playable: Arc::default(), compact }
    }

    pub fn show(&mut self, parts: Option<Vec<Part>>, playable: Arc<HashSet<String>>, cx: &mut Context<Self>) {
        let escape = |part: Part| {
            let text = escaped(&part.line.text).into();
            (part, text)
        };
        self.parts = parts.map(|parts| parts.into_iter().map(escape).collect());
        self.playable = playable;
        cx.notify();
    }
}

/// Spoken text is not Markdown, but the selectable text element reads it.
fn escaped(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '\n' | '\r' => out.push(' '),
            c if c.is_ascii_punctuation() => out.extend(['\\', c]),
            c => out.push(c),
        }
    }
    out.trim().to_owned()
}

impl Render for TranscriptList {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = *tokens(cx);
        let parts = match &self.parts {
            None => return ui::loading("讀取逐字稿", cx),
            Some(parts) if parts.is_empty() => {
                return Empty::new(IconName::Captions, "這頁沒有逐字稿")
                    .description("錄影還沒轉成文字，或老師沒有在這頁停留。")
                    .render(cx)
                    .into_any_element();
            }
            Some(parts) => parts,
        };
        let mono = cx.theme().mono_font_family.clone();
        let size = if self.compact { 13. } else { 13.5 };
        let last = parts.len() - 1;
        let rows = parts.iter().enumerate().map(|(index, (part, text))| {
            let at = VideoTime { video: part.video.clone(), time: part.line.start };
            let label = format_time(part.line.start);
            let time = if self.playable.contains(&part.video) {
                ui::pressable(("play", index), format!("從 {label} 播放"), cx, move |_, window, cx| {
                    window.dispatch_action(Box::new(Play(at.clone())), cx);
                })
                .border_1()
                .border_color(gpui_kit::transparent_black())
                .text_color(t.brand)
                .hover(|style| style.bg(t.brand_soft))
            } else {
                div().id(("time", index)).test_support().quiet(cx)
            };
            let view = cx.weak_entity();
            div()
                .flex()
                .gap_3()
                .py(px(8.))
                .when(index != last, |row| row.border_b_1().border_color(t.hairline))
                .child(
                    div()
                        .flex_shrink_0()
                        .child(time.rounded(px(5.)).px_1p5().font_family(mono.clone()).font_px(12.).child(label)),
                )
                .child(div().flex_1().min_w_0().font_px(size).line_height(relative(1.6)).child(
                    TextView::markdown(("line", index), text.clone()).on_selection_change(move |selection, _, cx| {
                        let selected =
                            selection.and_then(|selection| Some((selection.text.clone(), selection.position?)));
                        let _ = view.update(cx, |_, cx| cx.emit(Selected(selected)));
                    }),
                ))
        });
        div().flex().flex_col().children(rows).into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spoken_text_stays_text() {
        assert_eq!(escaped("第 1. 點 *重要* <b>\n下一行"), "第 1\\. 點 \\*重要\\* \\<b\\> 下一行");
    }
}
