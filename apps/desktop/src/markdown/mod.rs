//! Notes, handouts and chat replies, drawn natively: the web reader's `Markdown.tsx` in GPUI.

mod drawings;
mod numbering;
mod plugins;
mod style;

use std::{collections::HashSet, sync::Arc};

use gpui_kit::{
    Action, AnyElement, Context, EventEmitter, IntoElement, ParentElement as _, Pixels, Point, Render, SharedString,
    Styled as _, Window,
    assets::IconName,
    base::text::{Link, MarkdownExtensions, TextView},
    div,
    prelude::*,
    px, relative,
};
use marginalia_core::{
    images::ImageSource,
    note::{self, Block},
    time::VideoTime,
};

pub use drawings::init;

use crate::{
    theme::{self, tokens},
    ui::{self, Look as _},
};

/// A timestamp in the text was pressed.
#[derive(Clone, PartialEq, Debug, Action)]
#[action(namespace = marginalia, no_json)]
pub struct Play(pub VideoTime);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Note,
    Chat,
}

impl Kind {
    fn font_size(self) -> f32 {
        match self {
            Self::Note => 15.,
            Self::Chat => 13.5,
        }
    }

    fn line_height(self) -> f32 {
        match self {
            Self::Note => 1.85,
            Self::Chat => 1.75,
        }
    }
}

/// The reader finished selecting text (or cleared the selection), at a point of the window.
pub struct Selected(pub Option<(String, Point<Pixels>)>);

/// Rendered markdown. Parsing happens when the text changes, not on every frame.
pub struct Markdown {
    kind: Kind,
    source: SharedString,
    /// Of the theme the blocks were prepared for: highlights are written into the text.
    mark: String,
    blocks: Vec<Shown>,
    images: Option<ImageSource>,
    /// Videos whose timestamps can be played.
    playable: Arc<HashSet<String>>,
    revision: usize,
}

enum Shown {
    Text(SharedString),
    Details { summary: SharedString, open: bool, body: Vec<Shown> },
}

impl EventEmitter<Selected> for Markdown {}

impl Markdown {
    pub fn new(kind: Kind, source: impl Into<SharedString>) -> Self {
        Self {
            kind,
            source: source.into(),
            mark: String::new(),
            blocks: Vec::new(),
            images: None,
            playable: Arc::default(),
            revision: 0,
        }
    }

    /// Where the text's images are. Without it they show as their description.
    pub fn images(mut self, images: ImageSource) -> Self {
        self.images = Some(images);
        self
    }

    pub fn playable(mut self, videos: Arc<HashSet<String>>) -> Self {
        self.playable = videos;
        self
    }

    pub fn set_text(&mut self, source: impl Into<SharedString>, cx: &mut Context<Self>) {
        let source = source.into();
        if source != self.source {
            self.source = source;
            self.mark.clear();
            cx.notify();
        }
    }

    /// Another document: folds and selections of the old one do not carry over.
    pub fn show(&mut self, source: impl Into<SharedString>, images: Option<ImageSource>, cx: &mut Context<Self>) {
        self.images = images;
        self.source = source.into();
        self.mark.clear();
        self.blocks.clear();
        self.revision += 1;
        cx.notify();
    }

    pub fn set_playable(&mut self, videos: Arc<HashSet<String>>, cx: &mut Context<Self>) {
        self.playable = videos;
        cx.notify();
    }

    fn prepare(&mut self, cx: &Context<Self>) {
        let mark = theme::hex(tokens(cx).mark);
        if self.mark != mark {
            let old = std::mem::take(&mut self.blocks);
            self.blocks = shown(note::blocks(&self.source, &mark), &old);
            self.mark = mark;
        }
    }

    fn text(
        &self,
        id: SharedString,
        text: SharedString,
        view: gpui_kit::WeakEntity<Self>,
        cx: &gpui_kit::App,
    ) -> AnyElement {
        let extensions = plugins::register(MarkdownExtensions::default(), self.images.clone(), self.playable.clone())
            .plugin(numbering::Numbering(view.clone()));
        TextView::markdown(id, text)
            .style(style::prose(self.kind, cx))
            .markdown_extensions(extensions)
            .link(|link: &Link, _| web_link(&link.url).then(|| link.clone()))
            .on_selection_change(move |selection, _, cx| {
                let selected = selection.and_then(|selection| Some((selection.text.clone(), selection.position?)));
                let _ = view.update(cx, |_, cx| cx.emit(Selected(selected)));
            })
            .into_any_element()
    }

    /// `path` leads to a block through the folds around it.
    fn draw(&self, blocks: &[Shown], path: &[usize], cx: &Context<Self>) -> Vec<AnyElement> {
        let t = tokens(cx);
        let mut out = Vec::new();
        for (index, block) in blocks.iter().enumerate() {
            let path: Vec<usize> = path.iter().copied().chain([index]).collect();
            let id = SharedString::from(format!("markdown-{}-{path:?}", self.revision));
            out.push(match block {
                Shown::Text(text) => self.text(id, text.clone(), cx.weak_entity(), cx),
                Shown::Details { summary, open, body } => {
                    let toggle = path.clone();
                    let arrow = if *open { IconName::ChevronDown } else { IconName::ChevronRight };
                    let summary = ui::pressable(id, summary.clone(), cx, {
                        let view = cx.weak_entity();
                        move |_, _, cx| {
                            let _ = view.update(cx, |view, cx| view.toggle(&toggle, cx));
                        }
                    })
                    .aria_expanded(*open)
                    .flex()
                    .items_center()
                    .gap_1()
                    .border_1()
                    .border_color(gpui_kit::transparent_black())
                    .rounded(px(5.))
                    .text_size(px(self.kind.font_size() * 0.93))
                    .medium()
                    .text_color(t.brand)
                    .child(ui::icon(arrow))
                    .child(div().min_w_0().child(summary.clone()));
                    div()
                        .rounded(px(8.))
                        .border_1()
                        .border_color(t.border)
                        .bg(t.card)
                        .px(px(12.))
                        .py(px(7.))
                        .child(summary)
                        .when(*open, |details| {
                            details.child(
                                div().mt(px(6.)).flex().flex_col().gap(px(12.)).children(self.draw(body, &path, cx)),
                            )
                        })
                        .into_any_element()
                }
            });
        }
        out
    }

    fn toggle(&mut self, path: &[usize], cx: &mut Context<Self>) {
        let Some((last, folds)) = path.split_last() else {
            return;
        };
        let mut blocks = &mut self.blocks;
        for index in folds {
            let Some(Shown::Details { body, .. }) = blocks.get_mut(*index) else {
                return;
            };
            blocks = body;
        }
        if let Some(Shown::Details { open, .. }) = blocks.get_mut(*last) {
            *open = !*open;
            cx.notify();
        }
    }
}

/// `old` keeps folds as the reader left them while the text around them is edited.
fn shown(blocks: Vec<Block>, old: &[Shown]) -> Vec<Shown> {
    let mut folds = old.iter().filter_map(|block| match block {
        Shown::Details { summary, open, body } => Some((summary, *open, body)),
        Shown::Text(_) => None,
    });
    blocks
        .into_iter()
        .map(|block| match block {
            Block::Text(text) => Shown::Text(text.into()),
            Block::Details { summary, open, body } => {
                let before = folds.next().filter(|(old, ..)| **old == summary);
                let (open, body) = match before {
                    Some((_, open, old)) => (open, shown(body, old)),
                    None => (open, shown(body, &[])),
                };
                Shown::Details { summary: summary.into(), open, body }
            }
        })
        .collect()
}

fn web_link(url: &str) -> bool {
    let lower = url.get(..8).unwrap_or(url).to_ascii_lowercase();
    lower.starts_with("https://") || lower.starts_with("http://")
}

impl Render for Markdown {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.prepare(cx);
        div()
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(12.))
            .text_size(px(self.kind.font_size()))
            .line_height(relative(self.kind.line_height()))
            .children(self.draw(&self.blocks, &[], cx))
    }
}

/// A picture over the whole window.
pub fn lightbox(
    title: impl Into<SharedString>,
    image: impl Fn() -> gpui_kit::Img + 'static,
    window: &mut Window,
    cx: &mut gpui_kit::App,
) {
    use gpui_kit::component::WindowExt as _;
    let title = title.into();
    window.open_dialog(cx, move |dialog, window, _| {
        let view = window.viewport_size();
        dialog
            .title(div().font_px(13.).truncate().child(title.clone()))
            .w(view.width - px(64.))
            .margin_top(px(32.))
            .child(
                div()
                    .h(view.height - px(150.))
                    .w_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(image().size_full().object_fit(gpui_kit::ObjectFit::Contain)),
            )
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_web_links_open() {
        assert!(web_link("https://example.com/a"));
        assert!(web_link("HTTP://example.com"));
        for url in ["javascript:alert(1)", "file:///etc/passwd", "", "圖片圖片圖片", "notes/a.md"] {
            assert!(!web_link(url), "{url}");
        }
    }

    #[test]
    fn editing_the_text_keeps_folds() {
        let details =
            |open, text: &str| Block::Details { summary: "答案".into(), open, body: vec![Block::Text(text.into())] };
        let mut blocks = shown(vec![details(false, "一")], &[]);
        if let Shown::Details { open, .. } = &mut blocks[0] {
            *open = true;
        }
        let blocks = shown(vec![Block::Text("前言".into()), details(false, "二")], &blocks);
        assert!(matches!(&blocks[1], Shown::Details { open: true, .. }));
    }
}
