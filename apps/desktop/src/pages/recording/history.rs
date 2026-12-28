use super::*;

impl RecordingPage {
    pub(super) fn history(&self, cx: &mut Context<Self>) -> gpui_kit::Div {
        let library = &self.library;
        let list = &library.recordings;
        let orphaned = library
            .pending
            .iter()
            .filter(|p| !list.items.iter().any(|r| r.id == p.id && r.state == RecordingState::Recording));
        let mut section = div().flex().flex_col().gap_3().child(
            row().child(heading("錄製紀錄")).child(div().flex_1()).child(
                ui::tool("refresh", IconName::RotateCcw, "重新整理")
                    .on_click(cx.listener(|page, _, window, cx| page.reload(window, cx))),
            ),
        );
        if list.damaged > 0 {
            section = section
                .child(div().text_color(tokens(cx).danger).child(format!("{} 筆紀錄損壞，無法讀取。", list.damaged)));
        }
        for (n, p) in orphaned.enumerate() {
            let id = p.id.clone();
            let title = if let Some(r) = list.items.iter().find(|r| r.id == id) {
                format!("{} 的本機分段", r.title)
            } else {
                format!("找不到錄製紀錄 {}", &id[..8])
            };
            section = section.child(
                row().card(cx).p_4().child(title).child(div().flex_1()).children(self.export_parts(n, p, cx)).child(
                    ui::ghost(("discard-local", n), "捨棄本機資料").on_click(cx.listener(move |_, _, window, cx| {
                        let (page, id) = (cx.entity(), id.clone());
                        ui::confirm(
                            "確定捨棄本機資料？",
                            "未送達的分段和本機復原資訊會永久刪除。",
                            "捨棄",
                            window,
                            cx,
                            move |window, cx| {
                                page.update(cx, |page, cx| {
                                    let (queue, id) = (page.queue.clone(), id.clone());
                                    page.submit(window, cx, async move {
                                        queue.clear(&id)?;
                                        Ok(Change::Refresh("已捨棄本機資料"))
                                    });
                                });
                            },
                        );
                    })),
                ),
            );
        }
        if list.items.is_empty() && self.loading.is_none() && library.pending.is_empty() {
            section = section.child(hint("還沒有錄製紀錄", cx));
        }
        section.children(list.items.iter().enumerate().map(|(n, r)| self.entry(n, r, cx)))
    }

    fn entry(&self, n: usize, record: &Recording, cx: &mut Context<Self>) -> gpui_kit::Div {
        let local = self.library.pending.iter().find(|p| p.id == record.id);
        let recovery = Recovery::new(record, local);
        let shared = session(cx);
        let job = record.job.as_ref().and_then(|id| shared.read(cx).jobs.get(id));
        let status = match record.state {
            RecordingState::Recording => recovery.status(record),
            RecordingState::Processing => {
                job.map_or_else(|| "正在處理".into(), |job| format!("{}　{:.0}%", job.message, job.progress * 100.))
            }
            RecordingState::Failed => job.and_then(|j| j.error.clone()).unwrap_or_else(|| "處理中斷".into()),
            RecordingState::Ready => "已完成".into(),
        };
        let details = div()
            .flex_1()
            .min_w(px(180.))
            .child(div().medium().truncate().child(record.title.clone()))
            .child(hint(
                format!(
                    "{}　{}　{}",
                    date(&record.created_at),
                    self.library.course(&record.course),
                    if record.kind == "video" { "錄影" } else { "錄音" }
                ),
                cx,
            ))
            .child(
                div()
                    .mt_1()
                    .font_px(13.)
                    .text_color(if record.state == RecordingState::Failed {
                        tokens(cx).danger
                    } else {
                        tokens(cx).muted_foreground
                    })
                    .child(status),
            );
        let mut body = row().child(details);
        let id = record.id.clone();
        let pending = record.state == RecordingState::Recording;
        let force = recovery.force;
        match record.state {
            RecordingState::Recording => {
                if let Some(item) = local {
                    body = body.children(self.export_parts(n + self.library.pending.len(), item, cx));
                }
                if recovery.can_save {
                    let recover_id = id.clone();
                    body = body.child(ui::outline(("recover", n), recovery.label()).on_click(cx.listener(
                        move |_, _, window, cx| {
                            let (page, id) = (cx.entity(), recover_id.clone());
                            recovery.save(window, cx, move |window, cx| {
                                page.update(cx, |page, cx| page.recover(id.clone(), force, window, cx));
                            });
                        },
                    )));
                }
            }
            RecordingState::Failed => {
                if let Some(url) = record.media_url.clone() {
                    let rid = id.clone();
                    body =
                        body.child(ui::outline(("download-failed", n), "下載原始錄製").disabled(self.busy()).on_click(
                            cx.listener(move |page, _, window, cx| {
                                page.save_file(rid.clone(), Some(url.clone()), window, cx)
                            }),
                        ));
                }
                let rec = record.clone();
                body = body.child(ui::outline(("retry-recording", n), "重試").on_click(cx.listener(
                    move |page, _, window, cx| {
                        let Some(client) = client(cx) else { return };
                        let rec = rec.clone();
                        page.submit(window, cx, async move {
                            client.finish_recording(&rec.id, rec.next_chunk, None, false).await?;
                            Ok(Change::Refresh("已重新開始處理"))
                        });
                    },
                )));
            }
            RecordingState::Ready => {
                let (rec, edit) = (record.clone(), record.clone());
                body = body
                    .child(
                        ui::outline(("report", n), "查看結果").on_click(
                            cx.listener(move |page, _, window, cx| page.open_report(rec.clone(), window, cx)),
                        ),
                    )
                    .child(ui::ghost(("move", n), "改名或移動").on_click(cx.listener(move |page, _, window, cx| {
                        if page.busy() {
                            return;
                        }
                        page.preview = None;
                        page.form = Some(Form::Move {
                            id: edit.id.clone(),
                            course: edit.course.clone(),
                            title: field(&edit.title, "名稱", window, cx),
                        });
                        cx.notify();
                    })));
            }
            RecordingState::Processing => {}
        }
        if record.state != RecordingState::Processing && (!pending || !recovery.active) {
            let label = if pending { "捨棄" } else { "刪除" };
            body =
                body.child(ui::ghost(("delete-recording", n), label).on_click(cx.listener(move |_, _, window, cx| {
                    let (page, id) = (cx.entity(), id.clone());
                    let warning = if pending {
                        recovery.discard_warning()
                    } else {
                        "錄製檔、逐字稿與投影片的對應會永久刪除。已儲存的聲紋與樣本來源資料仍會保留。"
                    };
                    ui::confirm(
                        if pending { "確定捨棄錄製？" } else { "確定刪除錄製？" },
                        warning,
                        label,
                        window,
                        cx,
                        move |window, cx| {
                            page.update(cx, |page, cx| {
                                let Some(client) = client(cx) else { return };
                                let (queue, id) = (page.queue.clone(), id.clone());
                                page.submit(window, cx, async move {
                                    if pending {
                                        queue.discard(&client, &id, force).await?;
                                    } else {
                                        client.remove_recording(&id, false, None, false).await?;
                                    }
                                    Ok(Change::Refresh("已移除錄製"))
                                });
                            });
                        },
                    );
                })));
        }
        div().card(cx).p_4().child(body).children(self.move_form(record, cx))
    }

    fn move_form(&self, r: &Recording, cx: &Context<Self>) -> Option<gpui_kit::Div> {
        let Some(Form::Move { id, title, course }) = &self.form else { return None };
        if *id != r.id {
            return None;
        }
        let mut options: Vec<_> = self.library.courses.iter().map(|c| (c.id.clone(), c.title.clone())).collect();
        if let Some(old) = &r.original_course
            && !options.iter().any(|(key, _)| key == &old.course)
        {
            options.push((old.course.clone(), format!("回到原課程「{}」", old.title)));
        }
        Some(
            row()
                .mt_3()
                .child(div().flex_1().child(Input::new(title).aria_label("錄製名稱").disabled(self.busy())))
                .child(choices("destination", "選擇課程", options, Some(course), cx, |page, id, _, _| {
                    if let Some(Form::Move { course, .. }) = &mut page.form {
                        *course = id;
                    }
                }))
                .child(self.cancel(cx))
                .child(ui::primary("apply-move", "儲存").disabled(self.busy()).on_click(cx.listener(
                    |page, _, window, cx| {
                        let Some(client) = client(cx) else { return };
                        let Some(Form::Move { id, title, course }) = &page.form else { return };
                        let (title, course, id) =
                            (title.read(cx).value().trim().to_owned(), course.clone(), id.clone());
                        page.submit(window, cx, async move {
                            client.move_recording(&id, &title, &course).await?;
                            Ok(Change::Refresh("已更新錄製"))
                        });
                    },
                ))),
        )
    }

    fn recover(&mut self, id: String, force: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(client) = client(cx) else { return };
        let queue = self.queue.clone();
        self.submit(window, cx, async move {
            queue.recover(&client, &id, force).await?;
            Ok(Change::Refresh("已復原，正在整理逐字稿"))
        });
    }

    fn export_parts(&self, n: usize, item: &Pending, cx: &Context<Self>) -> Option<Button> {
        let id = item.id.clone();
        (item.parts > 0).then(|| {
            ui::outline(("parts", n), format!("匯出本機分段（{}）", item.parts))
                .tooltip("可能缺少檔頭，無法單獨播放")
                .on_click(cx.listener(move |page, _, window, cx| page.save_file(id.clone(), None, window, cx)))
        })
    }

    pub(super) fn save_file(&mut self, id: String, media: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(client) = client(cx) else { return };
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("存在這裡".into()),
        });
        cx.spawn_in(window, async move |page, cx| {
            let paths = match paths.await {
                Ok(Ok(Some(paths))) => paths,
                Ok(Ok(None)) => return,
                _ => {
                    let _ = page.update_in(cx, |_, window, cx| {
                        ui::notify_error("無法開啟資料夾選擇視窗", "請檢查系統的檔案選擇服務，再試一次。", window, cx);
                    });
                    return;
                }
            };
            let Some(folder) = paths.into_iter().next() else { return };
            let _ = page.update_in(cx, |page, window, cx| {
                let queue = page.queue.clone();
                page.submit(window, cx, async move {
                    let path = if let Some(url) = media {
                        let ext =
                            url.rsplit('.').next().filter(|s| matches!(*s, "mp4" | "m4a" | "webm")).unwrap_or("mp4");
                        let file = folder.join(format!("rec-{id}.{ext}"));
                        client.download_recording(&url, &file).await?;
                        file
                    } else {
                        tokio::task::spawn_blocking(move || queue.export(&id, &folder)).await??
                    };
                    Ok(Change::Saved(path))
                });
            });
        })
        .detach();
    }
}
