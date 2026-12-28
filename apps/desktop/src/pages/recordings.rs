//! Recordings that keep an update waiting, for the user to decide about. A device that is offline may send the rest at
//! any moment, so nobody else can.

use gpui_kit::{
    App, AppContext as _, Context, IntoElement, ParentElement as _, Render, Styled as _, Subscription, Task, Window,
    component::{Disableable as _, Sizable as _, WindowExt as _},
    div,
    prelude::*,
    px,
};
use marginalia_client::Recording;

use crate::{
    clock, net,
    session::{client, session},
    shell,
    theme::tokens,
    ui::{self, Look as _},
};

/// After the backend refused to be paused with `why`: lists the unfinished recordings, or only says why.
pub fn ask(why: String, window: &mut Window, cx: &mut App) {
    let Some(client) = client(cx) else { return };
    let request = net::send(async move { client.recordings().await });
    window
        .spawn(cx, async move |cx| {
            let mut unfinished = request.await.unwrap_or_default();
            unfinished.retain(|recording| recording.state == "recording");
            let _ = cx.update(|window, cx| {
                if unfinished.is_empty() {
                    return ui::notify_error("還不能更新", why, window, cx);
                }
                let list = cx.new(|cx| {
                    // What is still under way decides whether an update can go on.
                    let watching = cx.observe(&session(cx), |_, _, cx| cx.notify());
                    List { unfinished, working: None, _watching: watching }
                });
                window.open_dialog(cx, move |dialog, _, cx| {
                    ui::asking(dialog).title(list.read(cx).title()).w(px(520.)).child(list.clone())
                });
            });
        })
        .detach();
}

struct List {
    unfinished: Vec<Recording>,
    working: Option<Task<()>>,
    _watching: Subscription,
}

impl List {
    fn title(&self) -> &'static str {
        if self.unfinished.is_empty() { "沒有未結束的錄製了" } else { "還有錄製沒有結束" }
    }

    /// Keeps what has arrived of `recording`, or deletes it.
    fn end(&mut self, recording: Recording, keep: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(client) = client(cx).filter(|_| self.working.is_none()) else {
            return;
        };
        let work = async move {
            let done = if keep {
                client.finish_recording(&recording).await
            } else {
                client.discard_recording(&recording).await
            };
            // Something may have arrived, or another device may have ended it: show how it is now.
            (done, client.recordings().await)
        };
        self.working = Some(net::load(window, cx, work, |list: &mut Self, (done, now), window, cx| {
            list.working = None;
            if let Ok(now) = now {
                list.unfinished = now.into_iter().filter(|recording| recording.state == "recording").collect();
            }
            if let Err(error) = done {
                ui::notify_error("沒有完成", error, window, cx);
            }
        }));
        cx.notify();
    }
}

impl Render for List {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = *tokens(cx);
        let page = div().flex().flex_col().gap_3().font_px(13.);
        if self.unfinished.is_empty() {
            let work = session(cx).read(cx).busy();
            let text = work
                .as_ref()
                .map_or("現在可以更新了。".into(), |work| format!("{work}還在進行，完成後就能更新。"));
            return page.child(text).child(div().flex().justify_end().child(
                ui::primary("update-now", "重新啟動並更新").disabled(work.is_some()).on_click(|_, window, cx| {
                    window.close_dialog(cx);
                    shell::restart_to_update(window, cx);
                }),
            ));
        }
        let busy = self.working.is_some();
        let rows = self.unfinished.iter().enumerate().map(|(n, recording)| {
            let (keep, drop) = (recording.clone(), recording.clone());
            let row = div()
                .flex()
                .items_center()
                .gap_2()
                .px_3()
                .py_2()
                .when(n > 0, |row| row.border_t_1().border_color(t.hairline))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(div().medium().child(recording.title.clone()))
                        .child(div().font_px(12.).quiet(cx).children(clock::date_time(&recording.created_at))),
                );
            if recording.active {
                return row.child(div().font_px(12.5).child("正在錄製，請在錄製的裝置上結束"));
            }
            row.child(ui::ghost(("discard-recording", n), "捨棄").small().disabled(busy).on_click(cx.listener(
                move |_, _, window, cx| {
                    let (list, drop) = (cx.entity(), drop.clone());
                    let text = format!("「{}」已經收到的內容會刪除，無法復原。", drop.title);
                    ui::confirm("要捨棄這份錄製嗎？", text, "捨棄", window, cx, move |window, cx| {
                        list.update(cx, |list, cx| list.end(drop.clone(), false, window, cx));
                    });
                },
            )))
            .child(
                ui::outline(("keep-recording", n), "儲存已收到的部分")
                    .small()
                    .disabled(busy || recording.next_chunk == 0)
                    .on_click(cx.listener(move |list, _, window, cx| list.end(keep.clone(), true, window, cx))),
            )
        });
        page.child("現在更新會中斷錄製。裝置只是離線的話，剩下的部分連上後還會送過來。要先更新，請決定每一份怎麼處理。")
            .child(
                div()
                    .id("unfinished")
                    .max_h(px(320.))
                    .overflow_y_scroll()
                    .rounded(px(8.))
                    .border_1()
                    .border_color(t.border)
                    .children(rows.collect::<Vec<_>>()),
            )
            .child(
                div()
                    .flex()
                    .justify_end()
                    .child(ui::outline("update-later", "先不更新").on_click(|_, window, cx| window.close_dialog(cx))),
            )
    }
}
