use super::*;

impl RecordingPage {
    pub(super) fn voices(&self, cx: &Context<Self>) -> gpui_kit::Div {
        let profiles = &self.library.profiles;
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(hint("聲紋只用於之後的本機辨識。改名、合併或刪除都不會更改過去的逐字稿。", cx))
            .when(profiles.is_empty(), |view| view.child(hint("尚未儲存聲紋。可在錄製結果編輯說話者時儲存。", cx)))
            .children(profiles.iter().enumerate().map(|(n, p)| self.profile(n, p, cx)))
    }

    fn profile(&self, n: usize, p: &Voiceprint, cx: &Context<Self>) -> gpui_kit::Div {
        let (id, rename, merge, delete) = (p.id.clone(), p.clone(), p.id.clone(), p.clone());
        let samples = self.samples.as_ref().filter(|(id, _)| id == &p.id);
        let busy = self.busy();
        let bar = row()
            .child(div().medium().child(p.name.clone()))
            .child(hint(format!("{} 份樣本", p.samples), cx))
            .child(div().flex_1())
            .child(
                ui::outline(("samples", n), if samples.is_some() { "收起樣本" } else { "查看樣本" })
                    .disabled(busy)
                    .on_click(cx.listener(move |page, _, window, cx| {
                        if page.samples.as_ref().is_some_and(|(key, _)| key == &id) {
                            page.samples = None;
                            cx.notify();
                            return;
                        }
                        let Some(client) = client(cx) else { return };
                        let id = id.clone();
                        page.submit(window, cx, async move {
                            let samples = client.samples(&id).await?;
                            Ok(Change::Samples(id, samples))
                        });
                    })),
            )
            .child(ui::ghost(("rename", n), "改名").disabled(busy).on_click(cx.listener(move |page, _, window, cx| {
                page.form = Some(Form::Name { id: rename.id.clone(), name: field(&rename.name, "姓名", window, cx) });
                cx.notify();
            })))
            .child(ui::ghost(("merge", n), "合併").disabled(busy || self.library.profiles.len() < 2).on_click(
                cx.listener(move |page, _, _, cx| {
                    page.form = Some(Form::Merge { id: merge.clone(), into: None });
                    cx.notify();
                }),
            ))
            .child(ui::ghost(("remove-profile", n), "刪除").disabled(busy).on_click(cx.listener(
                move |_, _, window, cx| {
                    let (page, id) = (cx.entity(), delete.id.clone());
                    ui::confirm(
                        "確定刪除聲紋？",
                        format!(
                            "「{}」的 {} 份聲紋樣本與來源資料都會刪除，無法復原。原始錄製不受影響。",
                            delete.name, delete.samples
                        ),
                        "刪除",
                        window,
                        cx,
                        move |window, cx| {
                            page.update(cx, |page, cx| page.remove(id.clone(), None, window, cx));
                        },
                    );
                },
            )));
        let mut card = div().card(cx).p_4().child(bar);
        if let Some(Form::Name { id, name }) = &self.form
            && id == &p.id
        {
            card = card.child(
                row()
                    .mt_3()
                    .child(div().flex_1().child(Input::new(name).aria_label("聲紋姓名").disabled(busy)))
                    .child(self.cancel(cx))
                    .child(ui::primary("save-profile", "儲存").disabled(busy).on_click(cx.listener(
                        |page, _, window, cx| {
                            let Some(client) = client(cx) else { return };
                            let Some(Form::Name { id, name }) = &page.form else { return };
                            let (id, name) = (id.clone(), name.read(cx).value().trim().to_owned());
                            page.submit(window, cx, async move {
                                client.rename_voiceprint(&id, &name).await?;
                                Ok(Change::Refresh("已更新聲紋姓名"))
                            });
                        },
                    ))),
            );
        }
        if let Some(Form::Merge { id, into }) = &self.form
            && id == &p.id
        {
            let choices = choices(
                "merge-into",
                "選擇保留的姓名",
                self.library.profiles.iter().filter(|v| &v.id != id).map(|v| (v.id.clone(), v.name.clone())).collect(),
                into.as_deref(),
                cx,
                |page, key, _, _| {
                    if let Some(Form::Merge { into, .. }) = &mut page.form {
                        *into = Some(key);
                    }
                },
            );
            let from = p.name.clone();
            card = card.child(row().mt_3().child("合併到").child(choices).child(self.cancel(cx)).child(
                ui::primary("apply-merge", "合併樣本").disabled(busy || into.is_none()).on_click(cx.listener(
                    move |page, _, window, cx| {
                        let Some(Form::Merge { id, into: Some(into) }) = &page.form else { return };
                        let Some(dest) = page.library.profiles.iter().find(|v| &v.id == into) else { return };
                        let (page, id, into) = (cx.entity(), id.clone(), into.clone());
                        ui::confirm(
                            "確定是同一人？",
                            format!("「{from}」的樣本將併入「{}」，只保留後者的姓名。合併後無法復原。", dest.name),
                            "合併",
                            window,
                            cx,
                            move |window, cx| {
                                let Some(client) = client(cx) else { return };
                                let (id, into) = (id.clone(), into.clone());
                                page.update(cx, |page, cx| {
                                    page.submit(window, cx, async move {
                                        client.merge_voiceprints(&id, &into).await?;
                                        Ok(Change::Refresh("已合併聲紋"))
                                    })
                                });
                            },
                        );
                    },
                )),
            ));
        }
        if let Some((_, samples)) = samples {
            card = card.children(samples.iter().enumerate().map(|(i, s)| {
                let (profile, id, last) = (p.id.clone(), s.id.clone(), samples.len() == 1);
                let origin = s.source.as_ref().map_or_else(
                    || "沒有來源紀錄".into(),
                    |source| format!("{}　{}　{}", source.title, date(&source.recorded_at), source.speaker),
                );
                let added =
                    s.added_at.as_deref().map_or_else(|| "加入時間不明".into(), |iso| format!("{} 加入", date(iso)));
                row()
                    .mt_3()
                    .pt_3()
                    .border_t_1()
                    .border_color(tokens(cx).hairline)
                    .child(div().flex_1().child(origin).child(hint(added, cx)))
                    .child(ui::ghost(("remove-sample", i), "移除樣本").disabled(busy).on_click(cx.listener(
                        move |_, _, window, cx| {
                            let (page, profile, id) = (cx.entity(), profile.clone(), id.clone());
                            let warning = if last {
                                "這是最後一份樣本，整筆聲紋也會刪除。過去的姓名不會改變。"
                            } else {
                                "會刪除這份樣本及其來源資料，原始錄製與過去的姓名不會改變。"
                            };
                            ui::confirm(
                                "確定移除這份樣本？",
                                warning,
                                "移除",
                                window,
                                cx,
                                move |window, cx| {
                                    page.update(cx, |page, cx| {
                                        page.remove(profile.clone(), Some(id.clone()), window, cx)
                                    });
                                },
                            );
                        },
                    )))
            }));
        }
        card
    }

    fn remove(&mut self, profile: String, sample: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(client) = client(cx) else { return };
        self.submit(window, cx, async move {
            client.remove_voiceprint(&profile, sample.as_deref()).await?;
            Ok(Change::Refresh(if sample.is_some() { "已移除樣本" } else { "已刪除聲紋" }))
        });
    }
}
