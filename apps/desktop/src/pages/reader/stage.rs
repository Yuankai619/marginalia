//! The current slide, fitted to its pane. Dragging on it picks a region to ask about.

use gpui_kit::{
    AnyElement, Bounds, Context, EventEmitter, IntoElement, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
    ParentElement as _, Pixels, Point, Render, SharedString, Size, Styled as _, StyledImage as _, TestSupportExt as _,
    Window,
    assets::IconName,
    component::{ElementExt as _, Icon},
    div, point,
    prelude::*,
    px, relative, size,
};
use marginalia_client::{Region, Slide};

use crate::{images::course_image, theme::tokens, ui::Look as _};

/// Spare height under the slide worth filling with what the lecturer said.
pub const BELOW: f32 = 180.;
pub const GAP: f32 = 16.;

#[derive(Default)]
pub struct Stage {
    index: Option<u32>,
    image: Option<SharedString>,
    label: SharedString,
    bounds: Bounds<Pixels>,
    origin: Option<Point<f32>>,
    preview: Option<Region>,
    selected: Option<Region>,
}

impl EventEmitter<Region> for Stage {}

impl Stage {
    pub fn show(&mut self, slide: &Slide, label: String, cx: &mut Context<Self>) {
        // A job may refresh this page mid-drag. The assistant clears the committed selection on page turns.
        if self.index != Some(slide.index) {
            self.index = Some(slide.index);
            self.cancel_drag();
        }
        self.image = slide.image.clone().map(Into::into);
        self.label = label.into();
        cx.notify();
    }

    pub(super) fn cancel_drag(&mut self) {
        self.origin = None;
        self.preview = None;
    }

    pub(super) fn clear_region(&mut self, cx: &mut Context<Self>) {
        self.selected = None;
        self.cancel_drag();
        cx.notify();
    }

    /// The slide's size in a pane of `space`, and the height left under it.
    pub fn fit(space: Size<Pixels>, aspect: f32) -> (Size<Pixels>, f32) {
        let (width, height) = (f32::from(space.width).max(1.), f32::from(space.height).max(1.));
        let fitted = width.min(height * aspect).floor();
        let slide = (fitted / aspect).floor();
        (size(px(fitted), px(slide)), height - slide - GAP)
    }

    fn at(&self, position: Point<Pixels>) -> Point<f32> {
        let part = |at: Pixels, from: Pixels, length: Pixels| ((at - from) / length.max(px(1.))).clamp(0., 1.);
        point(
            part(position.x, self.bounds.origin.x, self.bounds.size.width),
            part(position.y, self.bounds.origin.y, self.bounds.size.height),
        )
    }
}

fn between(a: Point<f32>, b: Point<f32>) -> Region {
    Region { x: a.x.min(b.x), y: a.y.min(b.y), w: (a.x - b.x).abs(), h: (a.y - b.y).abs() }
}

impl Render for Stage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = *tokens(cx);
        let missing = move || -> AnyElement {
            div()
                .size_full()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap_2()
                .bg(t.muted)
                .text_color(t.muted_foreground)
                .font_px(13.)
                .child(Icon::new(IconName::ImageOff).size(px(20.)))
                .child("這一頁的投影片圖片還沒轉出來")
                .into_any_element()
        };
        let slide = match &self.image {
            Some(url) => course_image(url.clone())
                .size_full()
                .rounded(px(4.))
                .object_fit(gpui_kit::ObjectFit::Contain)
                .with_fallback(missing)
                .into_any_element(),
            None => missing(),
        };
        let stage = cx.weak_entity();
        let region = if self.origin.is_some() { self.preview } else { self.selected };
        let pick = move |event: &MouseUpEvent, stage: &mut Self, cx: &mut Context<Self>| {
            let Some(origin) = stage.origin.take() else {
                return;
            };
            let region = between(origin, stage.at(event.position));
            if region.w > 0.01 && region.h > 0.01 {
                stage.selected = Some(region);
                cx.emit(region);
            }
            cx.notify();
        };
        div()
            .id("slide")
            .test_support()
            .role(gpui_kit::Role::Image)
            .aria_label(self.label.clone())
            .relative()
            .size_full()
            .rounded(px(4.))
            .bg(t.card)
            .border_1()
            .border_color(t.hairline)
            .shadow_md()
            .cursor_crosshair()
            .on_prepaint(move |bounds, _, cx| {
                let _ = stage.update(cx, |stage, _| stage.bounds = bounds);
            })
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|stage, event: &MouseDownEvent, _, cx| {
                    stage.origin = Some(stage.at(event.position));
                    stage.preview = None;
                    cx.notify();
                }),
            )
            .on_mouse_move(cx.listener(|stage, event: &MouseMoveEvent, _, cx| {
                if let Some(origin) = stage.origin
                    && event.dragging()
                {
                    stage.preview = Some(between(origin, stage.at(event.position)));
                    cx.notify();
                }
            }))
            .on_mouse_up(MouseButton::Left, cx.listener(move |stage, event, _, cx| pick(event, stage, cx)))
            .on_mouse_up_out(MouseButton::Left, cx.listener(move |stage, event, _, cx| pick(event, stage, cx)))
            .child(slide)
            .children(region.map(|region| {
                div()
                    .id("slide-region")
                    .test_support()
                    .absolute()
                    .left(relative(region.x))
                    .top(relative(region.y))
                    .w(relative(region.w))
                    .h(relative(region.h))
                    .rounded(px(2.))
                    .border_2()
                    .border_color(t.brand)
                    .bg(t.brand.opacity(0.15))
            }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_slide_fits_and_leaves_the_rest() {
        let (slide, spare) = Stage::fit(size(px(800.), px(900.)), 16. / 9.);
        assert_eq!((slide.width, slide.height), (px(800.), px(450.)));
        assert_eq!(spare, 900. - 450. - GAP);
        let (slide, spare) = Stage::fit(size(px(800.), px(300.)), 16. / 9.);
        assert_eq!((slide.width, slide.height), (px(533.), px(299.)));
        assert!(spare < 0.);
    }

    #[test]
    fn a_region_does_not_depend_on_the_drag_direction() {
        let region = between(point(0.75, 0.5), point(0.25, 0.75));
        assert_eq!(region, Region { x: 0.25, y: 0.5, w: 0.5, h: 0.25 });
    }
}
