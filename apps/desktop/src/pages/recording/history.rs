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
        if let Some(why) = &self.failed {
            let page = cx.entity();
            let again = ui::retry("retry-history", move |window, cx| {
                page.update(cx, |page, cx| page.reload(window, cx));
            });
            return section.child(Empty::failed("讀不到錄製紀錄", why.clone()).action(again).render(cx));
        }
        if !self.loaded {
            return section.child(ui::loading("讀取中", cx));
        }
        if list.damaged > 0 {
            section = section.child(ui::problem(format!("有 {} 筆錄製紀錄損壞，已略過。", list.damaged), cx));
        }
        let orphaned: Vec<_> =
            orphaned.enumerate().map(|(n, item)| self.local_parts(n, item, cx).into_any_element()).collect();
        if list.items.is_empty() {
            section = section.children(orphaned).child(
                div().rounded(px(10.)).border_1().border_dashed().border_color(tokens(cx).border).child(
                    Empty::new(IconName::FileMusic, "還沒有錄製紀錄")
                        .description("錄完會自動轉成逐字稿，並分出說話者。")
                        .render(cx),
                ),
            );
            return section;
        }
        let rows: Vec<_> = list.items.iter().enumerate().map(|(n, r)| self.entry(n, r, cx)).collect();
        section.children(orphaned).child(
            div().border_y_1().border_color(tokens(cx).border).children(
                rows.into_iter()
                    .enumerate()
                    .map(|(n, row)| row.when(n > 0, |row| row.border_t_1().border_color(tokens(cx).border))),
            ),
        )
    }

    /// Parts on this computer that belong to no recording that could take them.
    fn local_parts(&self, n: usize, item: &Pending, cx: &mut Context<Self>) -> gpui_kit::Div {
        let id = item.id.clone();
        let name = match self.library.recordings.items.iter().find(|r| r.id == id) {
            Some(record) => format!("「{}」", record.title),
            None => format!("錄製 {} ", &id[..8]),
        };
        let clear = {
            let name = name.clone();
            cx.listener(move |_, _, window, cx| {
                let (page, id) = (cx.entity(), id.clone());
                ui::confirm(
                    format!("清除{name}還沒上傳的內容？"),
                    "清除後無法復原。",
                    "清除",
                    window,
                    cx,
                    move |window, cx| {
                        page.update(cx, |page, cx| {
                            let (queue, id) = (page.queue.clone(), id.clone());
                            page.submit(window, cx, async move {
                                queue.clear(&id)?;
                                Ok(Change::Refresh("已清除本機分段".into()))
                            });
                        });
                    },
                );
            })
        };
        div()
            .card(cx)
            .p_4()
            .flex()
            .flex_col()
            .gap_2()
            .font_px(13.)
            .child(format!("{name}還有內容沒上傳，只存在這台電腦。匯出的檔案不一定能直接播放。"))
            .child(
                row().children(self.export_parts(n, item, cx)).child(
                    ui::ghost(("discard-local", n), "清除本機分段").small().disabled(self.busy()).on_click(clear),
                ),
            )
    }

    fn entry(&self, n: usize, record: &Recording, cx: &mut Context<Self>) -> gpui_kit::Div {
        let local = self.library.pending.iter().find(|p| p.id == record.id);
        let recovery = Recovery::new(record, local);
        let pending = record.state == RecordingState::Recording;
        let kind = if record.kind == "video" { IconName::Film } else { IconName::FileMusic };
        let details = div()
            .flex_1()
            .min_w(px(180.))
            .child(div().medium().truncate().child(record.title.clone()))
            .child(
                div()
                    .flex()
                    .gap_3()
                    .font_px(13.)
                    .quiet(cx)
                    .child(date(&record.created_at))
                    .child(div().min_w_0().truncate().child(self.library.course(&record.course))),
            )
            .when(pending, |details| details.child(hint(recovery.status(record), cx)));
        let mut body = row().gap_3().py_4().child(ui::icon(kind)).child(details);
        let id = record.id.clone();
        if pending {
            if let Some(item) = local {
                body = body.children(self.export_parts(n + self.library.pending.len(), item, cx));
            }
            if recovery.can_save {
                let id = id.clone();
                let recover = cx.listener(move |_, _, window, cx| {
                    let (page, id) = (cx.entity(), id.clone());
                    recovery.save(window, cx, move |window, cx| {
                        page.update(cx, |page, cx| page.recover(id.clone(), recovery.force, window, cx));
                    });
                });
                body = body.child(
                    ui::outline(("recover", n), recovery.label()).small().disabled(self.busy()).on_click(recover),
                );
            }
        } else {
            let label = match record.state {
                RecordingState::Ready => "查看結果",
                RecordingState::Failed => "處理失敗，查看原因",
                _ => "查看進度",
            };
            let to = Route::Result(id.clone());
            body = body.child(
                ui::outline(("report", n), label)
                    .small()
                    .on_click(move |_, window, cx| shell::go(to.clone(), window, cx)),
            );
        }
        if record.state == RecordingState::Processing || (pending && recovery.active) {
            return body;
        }
        let title = record.title.clone();
        let label = if pending { "捨棄" } else { "刪除" };
        let remove = {
            let title = title.clone();
            cx.listener(move |_, _, window, cx| {
                let (page, id, title) = (cx.entity(), id.clone(), title.clone());
                let warning = if pending {
                    recovery.discard_warning()
                } else {
                    "錄製檔、逐字稿、投影片對應和說話者結果都會刪除，無法復原。聲紋樣本和錄製名稱、時間會留在聲紋庫，可個別移除。"
                };
                ui::confirm(format!("{label}「{title}」？"), warning, label, window, cx, move |window, cx| {
                    page.update(cx, |page, cx| {
                        let Some(client) = client(cx) else { return };
                        let (queue, id) = (page.queue.clone(), id.clone());
                        let done = format!("已{label}「{title}」");
                        page.submit(window, cx, async move {
                            if pending {
                                queue.discard(&client, &id, recovery.force).await?;
                            } else {
                                client.remove_recording(&id, false, None, false).await?;
                            }
                            Ok(Change::Refresh(done))
                        });
                    });
                });
            })
        };
        body.child(
            ui::ghost(("delete-recording", n), label)
                .small()
                .accessibility_label(format!("{label}「{title}」"))
                .disabled(self.busy())
                .on_click(remove),
        )
    }

    pub(super) fn ask_to_move(&mut self, record: &Recording, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy() {
            return;
        }
        let course = self.library.course(&record.course);
        let title = limited(&record.title, 120, window, cx);
        let course_name = limited(&course, 200, window, cx);
        title.read(cx).focus_handle(cx).focus(window, cx);
        self.form = Some(Form::Move {
            _changes: [self.form_field(&title, window, cx), self.form_field(&course_name, window, cx)],
            title,
            course: record.course.clone(),
            course_name,
        });
        cx.notify();
    }

    pub(super) fn move_form(&self, record: &Recording, cx: &Context<Self>) -> Option<gpui_kit::Div> {
        let Some(Form::Move { title, course, course_name, .. }) = &self.form else { return None };
        let courses = &self.library.courses;
        let mut options: Vec<_> = courses.iter().map(|c| (c.id.clone(), c.title.clone())).collect();
        if let Some(old) = &record.original_course
            && !options.iter().any(|(key, _)| key == &old.course)
        {
            options.insert(0, (old.course.clone(), format!("{}（重建原課程）", old.title)));
        }
        let moving = *course != record.course;
        let empty = |input: &Entity<InputState>| input.read(cx).value().trim().is_empty();
        let incomplete = empty(title) || (!moving && empty(course_name));
        let label = |text: &'static str| div().mb_1p5().font_px(13.).medium().child(text);
        let save = cx.listener({
            let record = record.clone();
            move |page: &mut Self, _: &gpui_kit::ClickEvent, window, cx| page.apply_move(&record, window, cx)
        });
        Some(
            div()
                .card(cx)
                .p_4()
                .flex()
                .flex_col()
                .gap_3()
                .child(
                    div()
                        .child(label("錄製名稱"))
                        .child(Input::new(title).id("recording-name").aria_label("錄製名稱").disabled(self.busy())),
                )
                .child(div().child(label("所屬課程")).child(row().child(choices(
                    "destination",
                    "選擇課程",
                    options,
                    Some(course),
                    cx,
                    |page, id, _, _| {
                        if let Some(Form::Move { course, .. }) = &mut page.form {
                            *course = id;
                        }
                    },
                ))))
                .when(!moving, |form| {
                    form.child(
                        div().child(label("課程名稱（整門課一起改名）")).child(
                            Input::new(course_name).id("course-name").aria_label("課程名稱").disabled(self.busy()),
                        ),
                    )
                })
                .child(
                    row().justify_end().child(self.cancel(cx)).child(
                        ui::primary(
                            "apply-move",
                            match () {
                                () if self.busy() => "儲存中…",
                                () if moving => "移動並儲存",
                                () => "儲存",
                            },
                        )
                        .disabled(self.busy() || incomplete)
                        .on_click(save),
                    ),
                ),
        )
    }

    pub(super) fn apply_move(&mut self, record: &Recording, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(client), Some(Form::Move { title, course, course_name, .. })) = (client(cx), &self.form) else {
            return;
        };
        let read = |input: &Entity<InputState>| input.read(cx).value().trim().to_owned();
        let (id, title, course, name) = (record.id.clone(), read(title), course.clone(), read(course_name));
        let moving = course != record.course;
        if title.is_empty() || (!moving && name.is_empty()) {
            return;
        }
        let to = self.library.courses.iter().find(|c| c.id == course).map(|c| c.title.clone());
        let rename = !moving && to.as_ref() != Some(&name);
        let done = to.filter(|_| moving).map_or_else(|| "已儲存".into(), |to| format!("已移到「{to}」"));
        self.submit(window, cx, async move {
            client.move_recording(&id, &title, &course).await?;
            if rename {
                client.retitle_course(&course, &name).await?;
            }
            Ok(Change::Reopen(id, done))
        });
    }

    fn recover(&mut self, id: String, force: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(client) = client(cx) else { return };
        let queue = self.queue.clone();
        self.submit(window, cx, async move {
            queue.recover(&client, &id, force).await?;
            Ok(Change::Kept(id))
        });
    }

    fn export_parts(&self, n: usize, item: &Pending, cx: &Context<Self>) -> Option<Button> {
        let id = item.id.clone();
        (item.parts > 0).then(|| {
            ui::outline(("parts", n), "匯出本機分段")
                .small()
                .disabled(self.busy())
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
