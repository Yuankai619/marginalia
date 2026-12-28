//! Deleting with a way back: the undo offer right after, and「最近刪除」for 30 days
//! (apps/web/src/components/course/TrashList.tsx, lib/undo.ts).

use std::rc::Rc;

use gpui_kit::{
    App, AppContext as _, Context, IntoElement, ParentElement as _, Render, Styled as _, Task, Window,
    assets::IconName,
    component::{Disableable as _, Sizable as _, WindowExt as _},
    div,
    prelude::*,
    px,
};
use marginalia_client::TrashEntry;

use crate::{
    clock,
    conflict::offer_undo,
    net,
    session::{client, strings},
    theme::tokens,
    ui::{self, Look as _},
};

pub type Changed = Rc<dyn Fn(&mut Window, &mut App)>;

fn kind(kind: &str) -> &'static str {
    match kind {
        "course" => "課程",
        "deck" => "投影片",
        "video" => "錄影",
        "exam" => "考前複習",
        _ => "考古題檔案",
    }
}

fn restore(token: String, title: String, changed: Changed, window: &mut Window, cx: &mut App) {
    let Some(client) = client(cx) else { return };
    let request = net::send(async move { client.restore(&token).await });
    window
        .spawn(cx, async move |cx| {
            let result = request.await;
            let _ = cx.update(|window, cx| match result {
                Ok(()) => {
                    ui::notify_done(format!("已復原「{title}」"), window, cx);
                    changed(window, cx);
                }
                Err(error) => ui::notify_error("復原失敗", error, window, cx),
            });
        })
        .detach();
}

/// Says what was deleted and offers to put it back.
pub fn deleted(title: String, token: String, changed: Changed, window: &mut Window, cx: &mut App) {
    let undo = strings(cx).undo;
    offer_undo(format!("已刪除「{title}」"), undo, false, window, cx, move |window, cx| {
        restore(token.clone(), title.clone(), changed.clone(), window, cx);
    });
}

/// What is about to be deleted, and what the question says about it.
pub struct Doomed {
    pub title: String,
    pub description: &'static str,
    pub action: &'static str,
}

/// Asks, deletes, and offers to take it back. `changed` runs after the first, `restored` after the second.
pub fn delete(
    Doomed { title, description, action }: Doomed,
    request: impl Fn(marginalia_client::Client) -> net::Request<marginalia_client::Result<String>> + 'static,
    changed: Changed,
    restored: Changed,
    window: &mut Window,
    cx: &mut App,
) {
    ui::confirm(format!("刪除「{title}」？"), description, action, window, cx, move |window, cx| {
        let Some(client) = client(cx) else { return };
        let (request, title) = (request(client), title.clone());
        let (changed, restored) = (changed.clone(), restored.clone());
        window
            .spawn(cx, async move |cx| {
                let result = request.await;
                let _ = cx.update(|window, cx| match result {
                    Ok(token) => {
                        changed(window, cx);
                        deleted(title, token, restored, window, cx);
                    }
                    Err(error) => ui::notify_error("刪除失敗", error, window, cx),
                });
            })
            .detach();
    });
}

/// The button that opens the list; nothing while there is nothing to restore.
pub fn button(entries: &[TrashEntry], changed: Changed) -> Option<impl IntoElement + use<>> {
    let entries = entries.to_vec();
    (!entries.is_empty()).then(|| {
        ui::ghost("trash", format!("最近刪除（{}）", entries.len())).small().icon(IconName::Trash).on_click(
            move |_, window, cx| {
                let list = cx.new(|_| List { entries: entries.clone(), changed: changed.clone(), restoring: None });
                window.open_dialog(cx, move |dialog, _, _| {
                    ui::asking(dialog).title("最近刪除").w(px(480.)).child(list.clone())
                });
            },
        )
    })
}

struct List {
    entries: Vec<TrashEntry>,
    changed: Changed,
    restoring: Option<Task<()>>,
}

impl List {
    fn restore(&mut self, entry: &TrashEntry, window: &mut Window, cx: &mut Context<Self>) {
        let Some(client) = client(cx).filter(|_| self.restoring.is_none()) else {
            return;
        };
        let (token, title) = (entry.token.clone(), entry.title.clone());
        let work = async move { client.restore(&token).await.map(|()| token) };
        self.restoring = Some(net::load(window, cx, work, move |list: &mut Self, result, window, cx| {
            list.restoring = None;
            match result {
                Ok(token) => {
                    list.entries.retain(|entry| entry.token != token);
                    ui::notify_done(format!("已復原「{title}」"), window, cx);
                    let changed = list.changed.clone();
                    window.defer(cx, move |window, cx| changed(window, cx));
                }
                Err(error) => ui::notify_error("復原失敗", error, window, cx),
            }
        }));
        cx.notify();
    }
}

impl Render for List {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = *tokens(cx);
        let (damaged, entries): (Vec<_>, Vec<_>) = self.entries.iter().cloned().partition(|entry| entry.damaged);
        let rows: Vec<_> = entries
            .into_iter()
            .enumerate()
            .map(|(n, entry)| {
                let when = clock::date_time(&entry.deleted_at).unwrap_or_default();
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .px_3()
                    .py_2()
                    .when(n > 0, |row| row.border_t_1().border_color(t.hairline))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(div().font_px(13.).medium().child(entry.title.clone()))
                            .child(div().font_px(12.).quiet(cx).child(format!("{}，{when} 刪除", kind(&entry.kind)))),
                    )
                    .child(
                        ui::outline(("restore", n), "復原")
                            .small()
                            .accessibility_label(format!("復原「{}」", entry.title))
                            .disabled(self.restoring.is_some())
                            .on_click(cx.listener(move |list, _, window, cx| list.restore(&entry, window, cx))),
                    )
            })
            .collect();
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(div().font_px(13.).child("刪除 30 天後就無法復原。"))
            .map(|list| {
                if rows.is_empty() {
                    return list.when(damaged.is_empty(), |list| {
                        list.child(div().py_4().text_center().font_px(13.).quiet(cx).child("沒有可以復原的項目"))
                    });
                }
                list.child(
                    div()
                        .id("deleted")
                        .max_h(px(360.))
                        .overflow_y_scroll()
                        .rounded(px(8.))
                        .border_1()
                        .border_color(t.border)
                        .children(rows),
                )
            })
            .when(!damaged.is_empty(), |list| {
                let tokens = damaged.iter().map(|entry| div().font_px(12.).child(entry.token.clone()));
                list.child(
                    div()
                        .font_px(13.)
                        .child(format!(
                            "有 {} 個項目的紀錄讀不出來，沒辦法從這裡復原。檔案還在課程資料夾旁的 .trash 裡：",
                            damaged.len()
                        ))
                        .children(tokens),
                )
            })
    }
}
