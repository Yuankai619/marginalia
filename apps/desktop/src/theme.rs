//! The web reader's colours (apps/web/src/styles/app.css), given to the component library's theme.

use gpui_kit::{
    App, Global, Hsla, Rgba, SharedString, Window, WindowAppearance,
    component::{Theme, ThemeMode},
    px,
};

use crate::settings::Appearance;

/// Colours the component theme has no name for.
#[derive(Clone, Copy)]
pub struct Tokens {
    pub background: Hsla,
    pub foreground: Hsla,
    pub canvas: Hsla,
    pub card: Hsla,
    pub muted: Hsla,
    pub muted_foreground: Hsla,
    pub border: Hsla,
    pub hairline: Hsla,
    pub ring: Hsla,
    pub brand: Hsla,
    pub brand_foreground: Hsla,
    pub brand_soft: Hsla,
    pub danger: Hsla,
    pub warning: Hsla,
    pub success: Hsla,
    pub mark: Hsla,
    /// note, tip, important, warning, caution
    pub alerts: [Hsla; 5],
    /// Decks in the alignment strip.
    pub decks: [Hsla; 5],
    pub dark: bool,
}

impl Global for Tokens {}

pub fn oklch(l: f32, c: f32, h: f32, alpha: f32) -> Hsla {
    let (sin, cos) = h.to_radians().sin_cos();
    let (a, b) = (c * cos, c * sin);
    let cube = |v: f32| v * v * v;
    let long = cube(l + 0.396_337_78 * a + 0.215_803_76 * b);
    let medium = cube(l - 0.105_561_346 * a - 0.063_854_17 * b);
    let short = cube(l - 0.089_484_18 * a - 1.291_485_5 * b);
    let gamma = |v: f32| {
        let v = if v <= 0.003_130_8 { 12.92 * v } else { 1.055 * v.powf(1. / 2.4) - 0.055 };
        v.clamp(0., 1.)
    };
    Rgba {
        r: gamma(4.076_741_7 * long - 3.307_711_6 * medium + 0.230_969_94 * short),
        g: gamma(-1.268_438 * long + 2.609_757_4 * medium - 0.341_319_38 * short),
        b: gamma(-0.004_196_086_3 * long - 0.703_418_6 * medium + 1.707_614_7 * short),
        a: alpha,
    }
    .into()
}

/// `over` at `share` on top of `under`, as CSS `color-mix` with an opaque result.
pub fn mix(over: Hsla, under: Hsla, share: f32) -> Hsla {
    let (over, under) = (over.to_rgb(), under.to_rgb());
    let blend = |a: f32, b: f32| a * share + b * (1. - share);
    Rgba { r: blend(over.r, under.r), g: blend(over.g, under.g), b: blend(over.b, under.b), a: 1. }.into()
}

const LIGHT: fn() -> Tokens = || Tokens {
    background: oklch(0.992, 0.002, 95., 1.),
    foreground: oklch(0.2, 0.01, 95., 1.),
    canvas: oklch(0.968, 0.004, 95., 1.),
    card: oklch(1., 0., 0., 1.),
    muted: oklch(0.952, 0.004, 95., 1.),
    muted_foreground: oklch(0.5, 0.01, 95., 1.),
    border: oklch(0.905, 0.005, 95., 1.),
    hairline: oklch(0.925, 0.004, 95., 1.),
    ring: oklch(0.5, 0.08, 185., 1.),
    brand: oklch(0.46, 0.075, 185., 1.),
    brand_foreground: oklch(0.985, 0., 0., 1.),
    brand_soft: oklch(0.46, 0.075, 185., 0.1),
    danger: oklch(0.53, 0.19, 27., 1.),
    warning: oklch(0.52, 0.12, 65., 1.),
    success: oklch(0.5, 0.11, 155., 1.),
    mark: oklch(0.93, 0.11, 100., 0.75),
    alerts: [
        oklch(0.5, 0.12, 250., 1.),
        oklch(0.49, 0.11, 155., 1.),
        oklch(0.5, 0.15, 300., 1.),
        oklch(0.52, 0.12, 65., 1.),
        oklch(0.53, 0.19, 27., 1.),
    ],
    decks: DECKS(),
    dark: false,
};

const DARK: fn() -> Tokens = || Tokens {
    background: oklch(0.185, 0.004, 95., 1.),
    foreground: oklch(0.93, 0.005, 95., 1.),
    canvas: oklch(0.13, 0.003, 95., 1.),
    card: oklch(0.205, 0.004, 95., 1.),
    muted: oklch(0.245, 0.004, 95., 1.),
    muted_foreground: oklch(0.69, 0.008, 95., 1.),
    border: oklch(1., 0., 0., 0.12),
    hairline: oklch(1., 0., 0., 0.08),
    ring: oklch(0.7, 0.08, 185., 1.),
    brand: oklch(0.72, 0.09, 185., 1.),
    brand_foreground: oklch(0.17, 0.01, 185., 1.),
    brand_soft: oklch(0.72, 0.09, 185., 0.14),
    danger: oklch(0.7, 0.16, 27., 1.),
    warning: oklch(0.78, 0.12, 75., 1.),
    success: oklch(0.72, 0.12, 155., 1.),
    mark: oklch(0.62, 0.1, 95., 0.42),
    alerts: [
        oklch(0.72, 0.1, 250., 1.),
        oklch(0.72, 0.11, 155., 1.),
        oklch(0.72, 0.12, 300., 1.),
        oklch(0.78, 0.12, 75., 1.),
        oklch(0.72, 0.14, 27., 1.),
    ],
    decks: DECKS(),
    dark: true,
};

// White page numbers are drawn on these.
const DECKS: fn() -> [Hsla; 5] = || {
    [
        oklch(0.48, 0.075, 185., 1.),
        oklch(0.52, 0.09, 65., 1.),
        oklch(0.5, 0.11, 300., 1.),
        oklch(0.5, 0.11, 250., 1.),
        oklch(0.52, 0.13, 25., 1.),
    ]
};

pub fn tokens(cx: &App) -> &Tokens {
    cx.global::<Tokens>()
}

/// `#rrggbbaa`, for colours written into markup.
pub fn hex(color: Hsla) -> String {
    let color = color.to_rgb();
    let byte = |v: f32| (v.clamp(0., 1.) * 255.).round() as u8;
    format!("#{:02x}{:02x}{:02x}{:02x}", byte(color.r), byte(color.g), byte(color.b), byte(color.a))
}

/// The first of the usual Traditional Chinese interface fonts that is installed. Naming one matters: the generic
/// system font may fall back to Japanese or Simplified glyph shapes.
fn pick_font(cx: &App, wanted: &[&str]) -> Option<SharedString> {
    let installed = cx.text_system().all_font_names();
    wanted
        .iter()
        .find(|name| installed.iter().any(|font| font == *name))
        .map(|name| SharedString::from(name.to_string()))
}

/// Applies the chosen appearance, or the system's.
pub fn apply(chosen: Option<Appearance>, window: Option<&Window>, cx: &mut App) {
    let system = window.map_or_else(|| cx.window_appearance(), Window::appearance);
    let dark = match chosen {
        Some(choice) => choice == Appearance::Dark,
        None => matches!(system, WindowAppearance::Dark | WindowAppearance::VibrantDark),
    };
    let t = if dark { DARK() } else { LIGHT() };
    cx.set_global(t);
    let ui = pick_font(
        cx,
        &[
            "PingFang TC",
            "Microsoft JhengHei UI",
            "Microsoft JhengHei",
            "Noto Sans TC",
            "Noto Sans CJK TC",
            "Source Han Sans TC",
        ],
    );
    let mono =
        pick_font(cx, &["SF Mono", "Menlo", "Cascadia Mono", "Consolas", "Noto Sans Mono CJK TC", "DejaVu Sans Mono"]);
    Theme::change(if dark { ThemeMode::Dark } else { ThemeMode::Light }, None, cx);
    Theme::update(cx, |theme| {
        if let Some(ui) = ui {
            theme.font_family = ui;
        }
        if let Some(mono) = mono {
            theme.mono_font_family = mono;
        }
        theme.font_size = px(14.);
        theme.mono_font_size = px(13.);
        theme.radius = px(6.);
        theme.radius_lg = px(10.);
        let press = mix(t.foreground, t.background, 0.8);
        let c = &mut theme.colors;
        c.background = t.background;
        c.foreground = t.foreground;
        c.border = t.border;
        c.input = t.border;
        c.ring = t.ring;
        c.caret = t.foreground;
        c.selection = Hsla { a: 0.25, ..t.brand };
        c.muted = t.muted;
        c.muted_foreground = t.muted_foreground;
        c.accent = t.muted;
        c.accent_foreground = t.foreground;
        c.popover = t.card;
        c.popover_foreground = t.foreground;
        c.button = t.card;
        c.button_foreground = t.foreground;
        c.button_hover = t.muted;
        c.button_active = t.muted;
        for (color, hover, active, text) in [
            (&mut c.primary, &mut c.primary_hover, &mut c.primary_active, &mut c.primary_foreground),
            (
                &mut c.button_primary,
                &mut c.button_primary_hover,
                &mut c.button_primary_active,
                &mut c.button_primary_foreground,
            ),
        ] {
            *color = t.foreground;
            *hover = press;
            *active = press;
            *text = t.background;
        }
        c.secondary = t.muted;
        c.secondary_foreground = t.foreground;
        c.secondary_hover = t.border;
        c.secondary_active = t.border;
        c.button_secondary = t.muted;
        c.button_secondary_foreground = t.foreground;
        c.link = t.brand;
        c.link_hover = t.brand;
        c.link_active = t.brand;
        c.danger = t.danger;
        c.button_danger = t.danger;
        c.success = t.success;
        c.warning = t.warning;
        c.progress_bar = t.brand;
        c.slider_bar = t.brand;
        c.switch = t.border;
        c.list = t.card;
        c.list_hover = t.muted;
        c.list_active = t.brand_soft;
        c.title_bar = t.background;
        c.title_bar_border = t.hairline;
        c.scrollbar_thumb = Hsla { a: 0.28, ..t.foreground };
        c.scrollbar_thumb_hover = Hsla { a: 0.45, ..t.foreground };
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn luminance(color: Hsla) -> f32 {
        let color = color.to_rgb();
        let linear = |v: f32| {
            if v <= 0.03928 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
        };
        0.2126 * linear(color.r) + 0.7152 * linear(color.g) + 0.0722 * linear(color.b)
    }

    fn contrast(a: Hsla, b: Hsla) -> f32 {
        let (a, b) = (luminance(a), luminance(b));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    #[test]
    fn text_is_readable_in_both_themes() {
        for (name, t) in [("light", LIGHT()), ("dark", DARK())] {
            for (surface, under) in
                [("background", t.background), ("canvas", t.canvas), ("card", t.card), ("muted", t.muted)]
            {
                let texts = [t.foreground, t.muted_foreground, t.brand, t.danger, t.warning, t.success];
                for text in texts.iter().chain(&t.alerts) {
                    let ratio = contrast(*text, under);
                    assert!(ratio >= 4.5, "{name}: {} on {surface} is {ratio:.2}:1", hex(*text));
                }
            }
            for deck in t.decks {
                assert!(contrast(gpui_kit::white(), deck) >= 4.5, "{name}: {}", hex(deck));
            }
            assert!(contrast(t.brand_foreground, t.brand) >= 4.5, "{name}");
        }
    }

    #[test]
    fn oklch_matches_css() {
        assert_eq!(hex(oklch(1., 0., 0., 1.)), "#ffffffff");
        assert_eq!(hex(oklch(0.628, 0.2577, 29.23, 1.)), "#ff0000ff");
    }
}
