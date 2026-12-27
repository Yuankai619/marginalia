//! What notes add to Markdown: timestamps, captioned figures, formulas, diagrams and labelled callouts.

use std::{collections::HashSet, sync::Arc};

use gpui_kit::{
    AnyElement, App, IntoElement, ParentElement as _, SharedString, Styled as _, StyledImage as _, Window,
    assets::IconName,
    base::text::{
        InlineElement, InlineRenderContext, MarkdownExtensions, MarkdownNode, MarkdownParseContext, MarkdownPlugin,
        markdown_ast::Node,
    },
    component::{ActiveTheme as _, Icon},
    div,
    prelude::*,
    px, relative,
};
use marginalia_core::{
    images::{ImageSource, image_url},
    note::ALERTS,
    time::{VideoTime, parse_video_link},
};

use super::{
    Play,
    drawings::{self, Drawing},
    lightbox,
};
use crate::{
    images::{self, course_image},
    theme::{mix, tokens},
    ui::{self, Look as _},
};

pub fn register(
    extensions: MarkdownExtensions,
    images: Option<ImageSource>,
    playable: Arc<HashSet<String>>,
) -> MarkdownExtensions {
    let extensions = extensions
        .plugin(Timestamp { playable })
        .plugin(Figure { images: images.clone() })
        .plugin(InlineImage { images })
        .plugin(InlineMath)
        .plugin(BlockMath)
        .plugin(Diagram);
    ALERTS.iter().enumerate().fold(extensions, |extensions, (index, (name, label))| {
        extensions.block_surface(*name, move |_, cx| {
            let t = tokens(cx);
            let tone = t.alerts[index];
            let icon = [
                IconName::Info,
                IconName::Lightbulb,
                IconName::MessageSquareWarning,
                IconName::TriangleAlert,
                IconName::OctagonAlert,
            ][index];
            div()
                .flex()
                .flex_col()
                .gap(px(4.))
                .border_l_3()
                .border_color(tone)
                .rounded_r(px(8.))
                .bg(mix(tone, t.background, 0.07))
                .px(px(14.))
                .pt(px(9.))
                .pb(px(10.))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .font_px(13.)
                        .strong()
                        .text_color(tone)
                        .child(ui::icon(icon))
                        .child(*label),
                )
        })
    })
}

fn plain_text(node: &Node) -> String {
    match node {
        Node::Text(text) => text.value.clone(),
        Node::InlineCode(code) => code.value.clone(),
        _ => node.children().map(|children| children.iter().map(plain_text).collect()).unwrap_or_default(),
    }
}

// ---- [12:34](video:lecture?t=754) -----------------------------------------------------------------------------------

struct Timestamp {
    playable: Arc<HashSet<String>>,
}

impl MarkdownPlugin for Timestamp {
    fn name(&self) -> &str {
        "timestamp"
    }

    fn parse(&self, node: &Node, _: &MarkdownParseContext<'_>) -> Option<MarkdownNode> {
        let Node::Link(link) = node else { return None };
        let at = parse_video_link(&link.url)?;
        Some(MarkdownNode::new("timestamp", at).text(plain_text(node)))
    }

    fn render_inline(
        &self,
        node: &MarkdownNode,
        context: &InlineRenderContext,
        _: &mut Window,
        cx: &mut App,
    ) -> Option<InlineElement> {
        let at = node.data::<VideoTime>()?.clone();
        let t = *tokens(cx);
        let size = f32::from(context.font_size());
        let can_play = self.playable.contains(&at.video);
        let label = SharedString::from(node.as_text().to_owned());
        let height = size * 1.5;
        let pill = div()
            .flex()
            .items_center()
            .gap(px(3.))
            .mx(px(2.))
            .h(px(height))
            .px(px(size * 0.42))
            .rounded_full()
            .font_family(cx.theme().mono_font_family.clone())
            .text_size(px(size * 0.78))
            .line_height(relative(1.));
        let start = node.source_range().map_or(0, |range| range.start);
        let element = if can_play {
            pill.id(("timestamp", start))
                .role(gpui_kit::Role::Button)
                .aria_label(SharedString::from(format!("從 {label} 播放上課影片")))
                .tab_index(0)
                .cursor_pointer()
                .text_color(t.brand)
                .bg(t.brand_soft)
                .hover(|style| style.bg(mix(t.brand, t.background, 0.22)))
                .focus_visible(|style| style.border_1().border_color(t.ring))
                .on_click(move |_, window, cx| window.dispatch_action(Box::new(Play(at.clone())), cx))
                .child(Icon::new(IconName::Play).size(px(size * 0.66)))
                .child(label)
                .into_any_element()
        } else {
            pill.text_color(t.muted_foreground).bg(t.muted).child(label).into_any_element()
        };
        Some(InlineElement::new(element).with_baseline(px(height * 0.72)))
    }
}

// ---- images -----------------------------------------------------------------------------------------------------

struct Picture {
    src: String,
    alt: SharedString,
}

fn picture(node: &Node) -> Option<Picture> {
    match node {
        Node::Image(image) => Some(Picture { src: image.url.clone(), alt: image.alt.clone().into() }),
        _ => None,
    }
}

fn missing(alt: &str) -> String {
    if alt.is_empty() { String::new() } else { format!("［圖：{alt}］") }
}

/// A paragraph of nothing but images.
struct Figure {
    images: Option<ImageSource>,
}

impl MarkdownPlugin for Figure {
    fn is_block(&self) -> bool {
        true
    }

    fn name(&self) -> &str {
        "figure"
    }

    fn parse(&self, node: &Node, _: &MarkdownParseContext<'_>) -> Option<MarkdownNode> {
        let Node::Paragraph(paragraph) = node else {
            return None;
        };
        let mut pictures = Vec::new();
        for child in &paragraph.children {
            match child {
                Node::Text(text) if text.value.trim().is_empty() => {}
                child => pictures.push(picture(child)?),
            }
        }
        let text = pictures.iter().map(|picture| picture.alt.as_ref()).collect::<Vec<_>>().join("\n");
        (!pictures.is_empty()).then(|| MarkdownNode::new("figure", pictures).text(text))
    }

    fn render(&self, node: &MarkdownNode, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let start = node.source_range().map_or(0, |range| range.start);
        let pictures = node.data::<Vec<Picture>>().map_or(&[][..], Vec::as_slice);
        let figures: Vec<AnyElement> = pictures
            .iter()
            .enumerate()
            .map(|(index, picture)| figure(picture, self.images.as_ref(), start + index, window, cx))
            .collect();
        div().w_full().flex().flex_col().gap(px(12.)).children(figures)
    }
}

fn figure(picture: &Picture, source: Option<&ImageSource>, id: usize, window: &mut Window, cx: &mut App) -> AnyElement {
    let t = *tokens(cx);
    let alt = picture.alt.clone();
    let Some(url) = source.and_then(|source| image_url(source, &picture.src)).map(SharedString::from) else {
        return div().quiet(cx).child(missing(&alt)).into_any_element();
    };
    // Whether it loads is asked here and not left to the image element, which would leave an empty space.
    let size = match images::get(&url, window, cx) {
        images::Loaded::Failed => {
            let name = if alt.is_empty() { picture.src.clone().into() } else { alt };
            return div()
                .flex()
                .child(
                    div()
                        .rounded(px(6.))
                        .border_1()
                        .border_dashed()
                        .border_color(t.border)
                        .px_3()
                        .py_2()
                        .font_px(12.)
                        .quiet(cx)
                        .child(format!("圖片無法載入：{name}")),
                )
                .into_any_element();
        }
        images::Loaded::Pending => None,
        images::Loaded::Ready(image) => Some(images::dimensions(&image)),
    };
    let zoom = {
        let (url, title) = (url.clone(), if alt.is_empty() { SharedString::from("圖片") } else { alt.clone() });
        move |_: &gpui_kit::ClickEvent, window: &mut Window, cx: &mut App| {
            let url = url.clone();
            lightbox(title.clone(), move || course_image(url.clone()), window, cx);
        }
    };
    let picture = match size {
        None => div().w_full().h(px(160.)).rounded(px(6.)).bg(t.muted).into_any_element(),
        Some(size) => {
            // At most 420 px high, never enlarged, and narrower with the column.
            let width = size.width.min(420. * size.width / size.height.max(1.));
            ui::pressable(("figure", id), format!("放大圖片：{alt}"), cx, zoom)
                .border_1()
                .border_color(gpui_kit::transparent_black())
                .rounded(px(6.))
                .w_full()
                .max_w(px(width))
                // The image element itself would take the height of the whole picture, however narrow it is drawn.
                .child(
                    div().relative().w_full().aspect_ratio(size.width / size.height.max(1.)).child(
                        course_image(url)
                            .absolute()
                            .inset_0()
                            .size_full()
                            .object_fit(gpui_kit::ObjectFit::Contain)
                            .rounded(px(6.)),
                    ),
                )
                .into_any_element()
        }
    };
    div()
        .w_full()
        .flex()
        .flex_col()
        .items_center()
        .gap(px(6.))
        .child(picture)
        .when(!alt.is_empty(), |figure| {
            figure.child(div().text_center().font_px(12.3).line_height(relative(1.5)).quiet(cx).child(alt))
        })
        .into_any_element()
}

/// An image between words.
struct InlineImage {
    images: Option<ImageSource>,
}

impl MarkdownPlugin for InlineImage {
    fn name(&self) -> &str {
        "image"
    }

    fn parse(&self, node: &Node, _: &MarkdownParseContext<'_>) -> Option<MarkdownNode> {
        let picture = picture(node)?;
        let text = missing(&picture.alt);
        Some(MarkdownNode::new("image", picture).text(text))
    }

    fn render_inline(
        &self,
        node: &MarkdownNode,
        _: &InlineRenderContext,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<InlineElement> {
        let picture = node.data::<Picture>()?;
        let url = SharedString::from(image_url(self.images.as_ref()?, &picture.src)?);
        let images::Loaded::Ready(image) = images::get(&url, window, cx) else {
            return None;
        };
        let size = images::dimensions(&image);
        let shrink = (320. / size.width).min(200. / size.height).min(1.);
        Some(InlineElement::new(
            course_image(url).w(px(size.width * shrink)).h(px(size.height * shrink)).rounded(px(4.)),
        ))
    }
}

// ---- formulas -----------------------------------------------------------------------------------------------------

struct InlineMath;

impl MarkdownPlugin for InlineMath {
    fn name(&self) -> &str {
        "math"
    }

    fn parse(&self, node: &Node, _: &MarkdownParseContext<'_>) -> Option<MarkdownNode> {
        let Node::InlineMath(math) = node else {
            return None;
        };
        Some(MarkdownNode::new("math", math.value.clone()))
    }

    fn render_inline(
        &self,
        node: &MarkdownNode,
        context: &InlineRenderContext,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<InlineElement> {
        let latex = node.data::<String>()?;
        let color = context.text_style().color;
        let drawing = drawings::formula(latex, false, context.font_size().into(), color, window.scale_factor(), cx)?;
        let baseline = px(drawing.baseline);
        Some(InlineElement::new(shown(&drawing)).with_baseline(baseline))
    }
}

struct BlockMath;

impl MarkdownPlugin for BlockMath {
    fn is_block(&self) -> bool {
        true
    }

    fn name(&self) -> &str {
        "math-block"
    }

    fn parse(&self, node: &Node, _: &MarkdownParseContext<'_>) -> Option<MarkdownNode> {
        let Node::Math(math) = node else { return None };
        Some(MarkdownNode::new("math-block", ()).text(math.value.clone()))
    }

    fn render(&self, node: &MarkdownNode, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let latex = node.as_text().to_owned();
        let style = window.text_style();
        let size = style.font_size.to_pixels(window.rem_size());
        let start = node.source_range().map_or(0, |range| range.start);
        let drawing = drawings::formula(&latex, true, size.into(), style.color, window.scale_factor(), cx);
        match drawing {
            // Wide formulas scroll by themselves.
            Some(drawing) => div()
                .id(("math", start))
                .w_full()
                .overflow_x_scroll()
                .py(px(4.))
                .child(div().min_w_full().flex().justify_center().child(shown(&drawing)))
                .into_any_element(),
            None => source_block(&latex, cx).text_color(tokens(cx).danger).into_any_element(),
        }
    }
}

fn shown(drawing: &Drawing) -> gpui_kit::Img {
    gpui_kit::img(drawing.image.clone()).flex_shrink_0().w(px(drawing.width)).h(px(drawing.height))
}

fn source_block(source: &str, cx: &App) -> gpui_kit::Div {
    div()
        .w_full()
        .px(px(14.))
        .py(px(10.))
        .font_family(cx.theme().mono_font_family.clone())
        .font_px(12.5)
        .line_height(relative(1.6))
        .children(
            source.lines().map(|line| div().child(if line.is_empty() { " ".to_owned() } else { line.to_owned() })),
        )
}

// ---- ```mermaid ---------------------------------------------------------------------------------------------------

struct Diagram;

impl MarkdownPlugin for Diagram {
    fn is_block(&self) -> bool {
        true
    }

    fn name(&self) -> &str {
        "mermaid"
    }

    fn parse(&self, node: &Node, _: &MarkdownParseContext<'_>) -> Option<MarkdownNode> {
        match node {
            Node::Code(code) if code.lang.as_deref() == Some("mermaid") => {
                Some(MarkdownNode::new("mermaid", ()).text(code.value.clone()).accessibility_label("圖表"))
            }
            _ => None,
        }
    }

    fn render(&self, node: &MarkdownNode, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = *tokens(cx);
        let start = node.source_range().map_or(0, |range| range.start);
        let frame = div().w_full().rounded(px(8.)).border_1();
        match drawings::diagram(node.as_text(), window.scale_factor(), cx) {
            None => frame
                .border_color(t.hairline)
                .bg(t.card)
                .p_3()
                .child(div().h(px(96.)).rounded(px(6.)).bg(t.muted))
                .into_any_element(),
            Some(Ok(drawing)) => {
                let image = drawing.image.clone();
                ui::pressable(("diagram", start), "放大圖表", cx, move |_, window, cx| {
                    let image = image.clone();
                    lightbox("圖表", move || gpui_kit::img(image.clone()), window, cx);
                })
                .w_full()
                .flex()
                .justify_center()
                .rounded(px(8.))
                .border_1()
                .border_color(t.hairline)
                .bg(t.card)
                .px_3()
                .py_4()
                .child(
                    gpui_kit::img(drawing.image)
                        .w_full()
                        .max_w(px(drawing.width))
                        .aspect_ratio(drawing.width / drawing.height.max(1.))
                        .object_fit(gpui_kit::ObjectFit::Contain),
                )
                .into_any_element()
            }
            Some(Err(error)) => frame
                .overflow_hidden()
                .border_color(mix(t.warning, t.background, 0.4))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1p5()
                        .px_3()
                        .py_1p5()
                        .font_px(12.)
                        .medium()
                        .text_color(t.warning)
                        .bg(mix(t.warning, t.background, 0.1))
                        .child(ui::icon(IconName::TriangleAlert))
                        .child("圖表語法有誤，先顯示原始碼"),
                )
                .child(source_block(node.as_text(), cx))
                .child(
                    div()
                        .border_t_1()
                        .border_color(t.hairline)
                        .px_3()
                        .py_1p5()
                        .font_px(11.5)
                        .quiet(cx)
                        .child(error.lines().next().unwrap_or_default().chars().take(200).collect::<String>()),
                )
                .into_any_element(),
        }
    }
}
