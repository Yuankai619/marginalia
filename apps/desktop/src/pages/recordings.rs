//! Recordings that keep an update waiting, for the user to decide about. A device that is offline may send the rest at
//! any moment, so nobody else can.

use gpui_kit::{
    App, AppContext as _, Context, IntoElement, ParentElement as _, Render, Styled as _, Task, Window,
    component::{Disableable as _, Sizable as _, WindowExt as _},
    div,
    prelude::*,
    px,
};
use marginalia_capture::{Pending, Queue};
use marginalia_client::{Recording, RecordingState};

use super::recording::{self, Access, access};

use crate::{
    clock, net,
    session::client,
    shell,
    theme::tokens,
    ui::{self, Look as _},
};

/// After the backend refused to be paused with `why`: lists the unfinished recordings, or only says why.
pub fn ask(why: String, window: &mut Window, cx: &mut App) {
    let Some(client) = client(cx) else { return };
    let queue = recording::queue(cx);
    let request = net::send(async move {
        let pending = queue.pending()?;
        let recordings = client.recordings().await?;
        Ok::<_, anyhow::Error>((queue, pending, recordings.items))
    });
    window
        .spawn(cx, async move |cx| {
            let (queue, pending, mut unfinished) = match request.await {
                Ok(data) => data,
                Err(error) => {
                    let _ = cx.update(|window, cx| ui::notify_error(why, recording::message(&error), window, cx));
                    return;
                }
            };
            unfinished.retain(|recording| recording.state == RecordingState::Recording);
            let _ = cx.update(|window, cx| {
                if unfinished.is_empty() {
                    return ui::notify_error("還不能更新", why, window, cx);
                }
                let list = cx.new(|_| List { queue, pending, unfinished, working: None });
                window.open_dialog(cx, move |dialog, _, _| {
                    ui::asking(dialog).title("還有錄製沒有結束").w(px(520.)).child(list.clone())
                });
            });
        })
        .detach();
}

struct List {
    queue: Queue,
    pending: Vec<Pending>,
    unfinished: Vec<Recording>,
    working: Option<Task<()>>,
}

impl List {
    fn end(&mut self, recording: Recording, keep: bool, force: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(client) = client(cx).filter(|_| self.working.is_none()) else {
            return;
        };
        let queue = self.queue.clone();
        let work = async move {
            let done = if keep {
                queue.recover(&client, &recording.id, force).await.map(drop)
            } else {
                queue.discard(&client, &recording.id, force).await
            };
            // Something may have arrived, or another device may have ended it: show how it is now.
            (done, client.recordings().await)
        };
        self.working = Some(net::load(window, cx, work, |list: &mut Self, (done, now), window, cx| {
            list.working = None;
            if let Ok(now) = now {
                list.unfinished = now.items.into_iter().filter(|r| r.state == RecordingState::Recording).collect();
            }
            if let Err(error) = done {
                ui::notify_error("沒有完成", recording::message(&error), window, cx);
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
            return page.child("錄製都處理好了。").child(div().flex().justify_end().child(
                ui::primary("update-now", "重新啟動並更新").on_click(|_, window, cx| {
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
            let local = self.pending.iter().find(|p| p.id == recording.id);
            let who = access(recording, local);
            let force = who == Access::Force;
            let can_upload = (!force || !recording.protected) && local.is_some_and(|p| p.parts > 0);
            if who == Access::Active {
                return row.child(div().font_px(12.5).child("正在錄製，請在錄製的裝置上結束"));
            }
            row.child(ui::ghost(("discard-recording", n), "捨棄").small().disabled(busy).on_click(cx.listener(
                move |_, _, window, cx| {
                    let (list, drop) = (cx.entity(), drop.clone());
                    let text = format!("「{}」的分段會永久刪除。其他裝置尚未送達的分段也無法再補傳。", drop.title);
                    ui::confirm("要捨棄這份錄製嗎？", text, "捨棄", window, cx, move |window, cx| {
                        list.update(cx, |list, cx| list.end(drop.clone(), false, force, window, cx));
                    });
                },
            )))
            .child(
                ui::outline(("keep-recording", n), if force { "儲存已收到的部分" } else { "復原並儲存" })
                    .small()
                    .disabled(busy || (recording.next_chunk == 0 && !can_upload))
                    .on_click(cx.listener(move |list, _, window, cx| {
                        if force {
                            let (list, keep) = (cx.entity(), keep.clone());
                            ui::confirm(
                                "確定只儲存已收到的部分？",
                                "其他裝置尚未送達的分段將無法再補傳。",
                                "儲存",
                                window,
                                cx,
                                move |window, cx| {
                                    list.update(cx, |list, cx| list.end(keep.clone(), true, true, window, cx));
                                },
                            );
                        } else {
                            list.end(keep.clone(), true, false, window, cx);
                        }
                    })),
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
