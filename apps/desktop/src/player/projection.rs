//! The second window borrows the same decoder, clock and controls. It cannot keep a lecture
//! playing after the page closes.

use gpui_kit::{
    AnyWindowHandle, Bounds, TitlebarOptions, WeakEntity, WindowBounds, WindowDecorations, WindowKind, WindowOptions,
    size,
};

use super::*;

struct Projection {
    player: WeakEntity<PlayerView>,
    home: AnyWindowHandle,
    previous: Shape,
    full: bool,
}

impl PlayerView {
    pub(super) fn project(&mut self, full: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.projection.is_some() {
            return;
        }
        let bounds = Bounds::centered(None, size(px(500.), px(352.)), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            kind: if full { WindowKind::Normal } else { WindowKind::Floating },
            window_min_size: Some(size(px(420.), px(228.))),
            titlebar: Some(TitlebarOptions { title: Some(self.title.clone().into()), ..Default::default() }),
            window_decorations: Some(WindowDecorations::Server),
            ..Default::default()
        };
        let home = window.window_handle();
        let player = cx.weak_entity();
        let previous = self.shape;
        let task = gpui_kit::open_window(options, cx, move |window, cx| {
            // X11 ignores a fullscreen request before the window manager maps the window.
            if full {
                window.on_next_frame(|window, _| {
                    if !window.is_fullscreen() {
                        window.toggle_fullscreen();
                    }
                });
            }
            let handle = window.window_handle();
            cx.new(|cx| {
                if let Some(view) = player.upgrade() {
                    cx.observe(&view, |_, _, cx| cx.notify()).detach();
                    view.update(cx, |view, cx| {
                        view.projection = Some(handle);
                        view.reshape(if full { Shape::Large } else { Shape::Usual }, window, cx);
                        view.focus.focus(window, cx);
                        cx.notify();
                    });
                } else {
                    window.remove_window();
                }
                cx.on_release(|projection: &mut Projection, cx| {
                    let (player, previous, home) = (projection.player.clone(), projection.previous, projection.home);
                    cx.defer(move |cx| {
                        let _ = home.update(cx, |_, window, cx| {
                            let _ = player.update(cx, |view, cx| {
                                view.projection = None;
                                view.reshape(previous, window, cx);
                                let focus = view.focus.clone();
                                window.activate_window();
                                window.on_next_frame(move |window, cx| focus.focus(window, cx));
                                cx.notify();
                            });
                        });
                    });
                })
                .detach();
                Projection { player, home, previous, full }
            })
        });
        cx.spawn_in(window, async move |this, cx| {
            if task.await.is_err() {
                let _ = this
                    .update_in(cx, |_, window, cx| ui::notify_error("無法開啟播放器視窗", "請再試一次。", window, cx));
            }
        })
        .detach();
    }

    pub(super) fn close_projection(&mut self, cx: &mut App) {
        if let Some(handle) = self.projection.take() {
            cx.defer(move |cx| {
                let _ = handle.update(cx, |_, window, _| window.remove_window());
            });
        }
    }
}

impl Render for Projection {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(player) = self.player.upgrade() else {
            window.remove_window();
            return div().into_any_element();
        };
        let label = if self.full { "離開全螢幕" } else { "收回播放器" };
        player.update(cx, |view, cx| {
            let t = *tokens(cx);
            div()
                .size_full()
                .flex()
                .flex_col()
                .bg(t.card)
                .text_color(t.foreground)
                .key_context(CONTEXT)
                .track_focus(&view.focus)
                .on_key_down(|key, window, _| {
                    if key.keystroke.key == "escape" {
                        window.remove_window()
                    }
                })
                .on_action(cx.listener(|view, _: &TogglePlay, window, cx| view.toggle(window, cx)))
                .on_action(cx.listener(|view, _: &Back, window, cx| view.step(-STEP, window, cx)))
                .on_action(cx.listener(|view, _: &Forward, window, cx| view.step(STEP, window, cx)))
                .child(view.screen(cx))
                .child(
                    div().flex().items_center().child(div().flex_1().min_w_0().child(view.controls(cx))).child(
                        ui::tool("return-player", IconName::Minimize, label)
                            .on_click(|_, window, _| window.remove_window()),
                    ),
                )
                .into_any_element()
        })
    }
}
