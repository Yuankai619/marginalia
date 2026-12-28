//! Page numbers and titles. Like the filmstrip, only load the visible thumbnails.

use super::ReaderPage;
use crate::{
    images::course_image,
    theme::tokens,
    ui::{self, Look as _},
};
use gpui_kit::{
    App, Context, FocusHandle, IntoElement, ObjectFit, ParentElement as _, ScrollStrategy, Styled as _,
    StyledImage as _,
    component::{Sizable as _, VirtualListScrollHandle, popover::Popover, v_virtual_list},
    div,
    prelude::*,
    px, size,
};
use marginalia_client::Slide;
use std::rc::Rc;

const ROW: f32 = 48.;

pub(super) fn title(slide: &Slide) -> &str {
    if slide.title == format!("第 {} 頁", slide.index) { "" } else { &slide.title }
}

pub(super) fn name(slide: &Slide) -> String {
    format!("第 {} 頁 {}", slide.index, title(slide)).trim_end().to_owned()
}

pub(super) struct Picker {
    focus: FocusHandle,
    scroll: VirtualListScrollHandle,
    cursor: usize,
}

impl Picker {
    pub(super) fn new(cx: &mut App) -> Self {
        Self { focus: cx.focus_handle(), scroll: VirtualListScrollHandle::new(), cursor: 0 }
    }
}

impl ReaderPage {
    pub(super) fn picker(&self, position: usize, cx: &Context<Self>) -> Popover {
        let count = self.slides().len();
        let page = cx.weak_entity();
        let on_open = page.clone();
        let scroll = self.picker.scroll.clone();
        let focus = self.picker.focus.clone();
        let label = format!("{} / {count}", position + 1);
        Popover::new("page-picker")
            .anchor(gpui_kit::Anchor::TopRight)
            .trigger(
                ui::ghost("pages", label.clone())
                    .small()
                    .dropdown_caret(true)
                    .accessibility_label(format!("{label}，選擇頁面")),
            )
            .track_focus(&focus)
            .on_open_change(move |open, _, cx| {
                // Dismissing a picked row runs inside the reader's own click handler.
                if *open {
                    let _ = on_open.update(cx, |page, cx| {
                        page.picker.cursor = position;
                        page.picker.scroll.scroll_to_item(position, ScrollStrategy::Center);
                        cx.notify();
                    });
                }
            })
            .content(move |_, window, cx| {
                let Some(page) = page.upgrade() else { return div().into_any_element() };
                let height = (ROW * count as f32).min(408.).min(f32::from(window.viewport_size().height) - 180.);
                let sizes = Rc::new(vec![size(px(300.), px(ROW)); count]);
                let popup = cx.entity();
                let dismiss = popup.clone();
                let list = v_virtual_list(page.clone(), "pages-list", sizes, move |page, range, _, cx| {
                    let t = *tokens(cx);
                    range
                        .filter_map(|i| {
                            let slide = page.slides().get(i)?;
                            let index = slide.index;
                            let title = title(slide);
                            let popup = popup.clone();
                            Some(
                                ui::pressable(
                                    ("pick", index),
                                    name(slide),
                                    cx,
                                    cx.listener(move |page, _, window, cx| {
                                        popup.update(cx, |state, cx| state.dismiss(window, cx));
                                        page.turn_to(index, window, cx);
                                    }),
                                )
                                .flex()
                                .items_center()
                                .gap_2()
                                .w_full()
                                .h(px(ROW))
                                .px_2()
                                .rounded(px(5.))
                                .aria_selected(i == position)
                                .border_1()
                                .border_color(gpui_kit::transparent_black())
                                .when(i == position, |s| s.bg(t.brand_soft).medium())
                                .when(i == page.picker.cursor, |s| s.border_color(t.ring))
                                .hover(|s| s.bg(t.muted))
                                .font_px(13.)
                                .child(div().w(px(25.)).flex_shrink_0().text_right().quiet(cx).child(index.to_string()))
                                .children(slide.thumb.clone().map(|url| {
                                    course_image(url)
                                        .flex_shrink_0()
                                        .w(px(56.))
                                        .h(px(32.))
                                        .rounded(px(3.))
                                        .object_fit(ObjectFit::Contain)
                                }))
                                .child(
                                    div().flex_1().min_w_0().line_clamp(2).child(if title.is_empty() {
                                        "沒有標題".to_owned()
                                    } else {
                                        title.to_owned()
                                    }),
                                ),
                            )
                        })
                        .collect()
                });
                div()
                    .id("page-options")
                    .track_focus(&focus)
                    .w(px(300.))
                    .h(px(height))
                    .overflow_hidden()
                    .on_key_down(move |event, window, cx| {
                        let key = event.keystroke.key.as_str();
                        let cursor = page.read(cx).picker.cursor;
                        let next = match key {
                            "left" | "right" => return cx.stop_propagation(),
                            "up" => cursor.saturating_sub(1),
                            "down" => (cursor + 1).min(count - 1),
                            "home" => 0,
                            "end" => count - 1,
                            "tab" if event.keystroke.modifiers.shift => (cursor + count - 1) % count,
                            "tab" => (cursor + 1) % count,
                            "enter" | "space" => {
                                cx.stop_propagation();
                                dismiss.update(cx, |state, cx| state.dismiss(window, cx));
                                page.update(cx, |page, cx| {
                                    if let Some(slide) = page.slides().get(cursor) {
                                        page.turn_to(slide.index, window, cx);
                                    }
                                });
                                return;
                            }
                            _ => return,
                        };
                        cx.stop_propagation();
                        page.update(cx, |page, cx| {
                            page.picker.cursor = next;
                            page.picker.scroll.scroll_to_item(next, ScrollStrategy::Nearest);
                            cx.notify();
                        });
                    })
                    .child(list.track_scroll(&scroll))
                    .into_any_element()
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_generated_title_does_not_repeat_the_page_number() {
        let mut slide = Slide { index: 3, title: "第 3 頁".into(), ..Default::default() };
        assert_eq!(name(&slide), "第 3 頁");
        assert_eq!(title(&slide), "");
        slide.title = "水循環".into();
        assert_eq!(name(&slide), "第 3 頁 水循環");
    }
}
