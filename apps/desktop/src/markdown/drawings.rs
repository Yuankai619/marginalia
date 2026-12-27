//! Formulas and diagrams as pictures, kept by source, size and colour.

use std::{collections::HashMap, sync::Arc};

use gpui_kit::{App, AppContext as _, Global, Hsla, RenderImage, SvgRenderer, Task, component::ActiveTheme as _};
use mermaid_rs_renderer::{RenderOptions, Theme};
use ratex_layout::{LayoutOptions, layout, to_display_list};
use ratex_svg::{SvgColorSyntax, SvgOptions};
use ratex_types::{color::Color, math_style::MathStyle};

use crate::theme::{hex, tokens};

/// Enough for any page; a long editing session starts over instead of growing.
const KEEP: usize = 400;

#[derive(Clone)]
pub struct Drawing {
    pub image: Arc<RenderImage>,
    /// Logical pixels.
    pub width: f32,
    pub height: f32,
    /// From the top edge.
    pub baseline: f32,
}

enum Entry {
    Working(#[expect(dead_code, reason = "dropping the task would cancel it")] Task<()>),
    Done(Result<Drawing, String>),
}

#[derive(Default)]
struct Drawings(HashMap<String, Entry>);
impl Global for Drawings {}

pub fn init(cx: &mut App) {
    cx.set_global(Drawings::default());
}

fn keep(key: String, entry: Entry, cx: &mut App) {
    let drawings = cx.global_mut::<Drawings>();
    let old = if drawings.0.len() >= KEEP && !drawings.0.contains_key(&key) {
        std::mem::take(&mut drawings.0)
    } else {
        HashMap::new()
    };
    drawings.0.insert(key, entry);
    for entry in old.into_values() {
        if let Entry::Done(Ok(drawing)) = entry {
            cx.drop_image(drawing.image, None);
        }
    }
}

/// `scale` is device pixels per logical pixel. `None` when the formula has a mistake.
pub fn formula(latex: &str, display: bool, size: f32, color: Hsla, scale: f32, cx: &mut App) -> Option<Drawing> {
    let key = format!("math {display} {size} {} {scale}\n{latex}", hex(color));
    if let Some(Entry::Done(done)) = cx.global::<Drawings>().0.get(&key) {
        return done.as_ref().ok().cloned();
    }
    let drawn = draw_formula(latex, display, size, color, scale, &cx.svg_renderer());
    if let Err(error) = &drawn {
        log::debug!("formula {latex:?}: {error}");
    }
    let result = drawn.as_ref().ok().cloned();
    keep(key, Entry::Done(drawn), cx);
    result
}

fn draw_formula(
    latex: &str,
    display: bool,
    size: f32,
    color: Hsla,
    scale: f32,
    svg: &SvgRenderer,
) -> Result<Drawing, String> {
    // Room for glyphs that reach past their box, such as an italic f.
    const PAD: f32 = 1.;
    let nodes = ratex_parser::parse(latex).map_err(|error| error.to_string())?;
    let color = color.to_rgb();
    let options = LayoutOptions {
        style: if display { MathStyle::Display } else { MathStyle::Text },
        color: Color { r: color.r, g: color.g, b: color.b, a: color.a },
        ..LayoutOptions::default()
    };
    let list = to_display_list(&layout(&nodes, &options));
    // KaTeX sets formulas a fifth larger than the text around them.
    let em = size * 1.15;
    let (width, height) = (list.width as f32 * em + 2. * PAD, (list.height + list.depth) as f32 * em + 2. * PAD);
    let markup = ratex_svg::render_to_svg_with_color_syntax(
        &list,
        &SvgOptions {
            font_size: em.into(),
            padding: PAD.into(),
            stroke_width: f64::from(em) * 0.04,
            embed_glyphs: true,
            ..SvgOptions::default()
        },
        SvgColorSyntax::Rgb,
    );
    let image = svg.render_single_frame(markup.as_bytes(), scale).map_err(|error| error.to_string())?;
    Ok(Drawing { image, width, height, baseline: list.height as f32 * em + PAD })
}

/// `None` while the diagram is being drawn; windows are drawn again when it is there.
pub fn diagram(code: &str, scale: f32, cx: &mut App) -> Option<Result<Drawing, String>> {
    let t = *tokens(cx);
    let key = format!("mermaid {} {scale}\n{code}", t.dark);
    match cx.global::<Drawings>().0.get(&key) {
        Some(Entry::Done(done)) => return Some(done.clone()),
        Some(Entry::Working(_)) => return None,
        None => {}
    }
    let color = |color: Hsla| hex(color)[..7].to_owned();
    let mut theme = if t.dark { Theme::dark() } else { Theme::neutral() };
    theme.font_family = cx.theme().font_family.to_string();
    theme.font_size = 14.;
    theme.background = color(t.card);
    theme.primary_color = color(t.muted);
    theme.primary_text_color = color(t.foreground);
    theme.text_color = color(t.foreground);
    theme.primary_border_color = color(t.muted_foreground);
    theme.line_color = color(t.muted_foreground);
    theme.edge_label_background = color(t.card);
    let (code, svg) = (code.to_owned(), cx.svg_renderer());
    let drawing = cx.background_spawn(async move {
        // The renderer is young: a diagram it chokes on must not take the app down.
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| draw_diagram(&code, theme, scale, &svg)))
            .unwrap_or_else(|_| Err("unsupported diagram".into()))
    });
    let task = cx.spawn({
        let key = key.clone();
        async move |cx| {
            let done = drawing.await;
            cx.update(|cx| {
                keep(key, Entry::Done(done), cx);
                cx.refresh_windows();
            });
        }
    });
    keep(key, Entry::Working(task), cx);
    None
}

fn draw_diagram(code: &str, theme: Theme, scale: f32, svg: &SvgRenderer) -> Result<Drawing, String> {
    let options = RenderOptions { theme, ..RenderOptions::default() };
    let markup = mermaid_rs_renderer::render_strict(code, options).map_err(|error| error.to_string())?;
    // Diagrams are also shown enlarged.
    let factor = scale.max(2.);
    let image = svg.render_single_frame(markup.as_bytes(), factor).map_err(|error| error.to_string())?;
    let size = crate::images::dimensions(&image);
    let factor = factor * gpui_kit::SMOOTH_SVG_SCALE_FACTOR;
    let (width, height) = (size.width / factor, size.height / factor);
    Ok(Drawing { image, width, height, baseline: height })
}
