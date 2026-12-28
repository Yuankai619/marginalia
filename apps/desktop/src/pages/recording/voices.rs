//! The voice library (apps/web/src/recordings/Library.tsx).

use super::*;

/// Where a sample comes from, and when it was added.
fn origin(sample: &VoiceSample, number: usize) -> Vec<String> {
    let mut lines = match &sample.source {
        Some(source) => vec![
            format!("{}（說話者 {}）", source.title, source.speaker.strip_prefix('s').unwrap_or(&source.speaker)),
            format!("錄製時間 {}", date(&source.recorded_at)),
        ],
        None => vec![format!("舊版樣本 {number}，未記錄來源")],
    };
    lines.push(match &sample.added_at {
        Some(added) => format!("加入時間 {}", date(added)),
        None => "未記錄加入時間".into(),
    });
    lines
}

impl RecordingPage {
    /// Keeps a name being typed, unless the profile was renamed or is gone.
    pub(super) fn keep_profiles(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut old = std::mem::take(&mut self.profiles);
        let before = std::mem::take(&mut self.profile_names);
        for profile in &self.library.profiles {
            let same = before.get(&profile.id) == Some(&profile.name);
            let entry = old.remove(&profile.id).filter(|_| same).unwrap_or_else(|| {
                let name = limited(&profile.name, 120, window, cx);
                Profile { _changes: cx.observe(&name, |_, _, cx| cx.notify()), name, into: None }
            });
            self.profiles.insert(profile.id.clone(), entry);
            self.profile_names.insert(profile.id.clone(), profile.name.clone());
        }
        // Someone to merge with may be gone.
        for entry in self.profiles.values_mut() {
            entry.into.take_if(|into| !self.library.profiles.iter().any(|p| p.id == *into));
        }
    }

    pub(super) fn voices(&self, cx: &Context<Self>) -> gpui_kit::Div {
        let border = tokens(cx).border;
        let view = div()
            .flex()
            .flex_col()
            .gap_5()
            .mt_2()
            .child("之後的錄製會用聲紋認出說話者。改名、合併或刪除都不會動到已有的逐字稿。");
        if let Some(why) = &self.failed {
            let page = cx.entity();
            let again = ui::retry("retry-voices", move |window, cx| {
                page.update(cx, |page, cx| page.reload(window, cx));
            });
            return view.child(Empty::failed("讀不到聲紋庫", why.clone()).action(again).render(cx));
        }
        if !self.loaded {
            return view.child(ui::loading("讀取中", cx));
        }
        let profiles = &self.library.profiles;
        if profiles.is_empty() {
            return view.child(
                Empty::new(IconName::CircleUser, "還沒有聲紋")
                    .description("在錄製結果幫說話者填上姓名時，可以一起儲存聲紋。")
                    .action(
                        ui::primary("to-recordings", "前往錄製")
                            .on_click(|_, window, cx| shell::go(Route::Recording(None), window, cx)),
                    )
                    .render(cx),
            );
        }
        view.child(
            div().border_y_1().border_color(border).children(
                profiles
                    .iter()
                    .enumerate()
                    .map(|(n, p)| self.profile(n, p, cx).when(n > 0, |row| row.border_t_1().border_color(border))),
            ),
        )
    }

    fn profile(&self, n: usize, p: &Voiceprint, cx: &Context<Self>) -> gpui_kit::Div {
        let entry = div().flex().flex_col().gap_3().py_5();
        let Some(edit) = self.profiles.get(&p.id) else { return entry };
        let busy = self.busy();
        let samples = self.samples.as_ref().filter(|(id, _)| id == &p.id).map(|(_, samples)| samples);
        let typed = edit.name.read(cx).value().trim().to_owned();
        let same = typed.is_empty() || typed == p.name;
        let (id, renamed, removed) = (p.id.clone(), p.id.clone(), p.clone());
        let top = row()
            .child(div().w(px(256.)).child(
                Input::new(&edit.name).id(("profile-name", n)).aria_label(format!("{} 的姓名", p.name)).disabled(busy),
            ))
            .child(ui::outline(("save-profile", n), "儲存姓名").disabled(busy || same).on_click(cx.listener(
                move |page, _, window, cx| {
                    let Some(client) = client(cx) else { return };
                    let (id, name) = (renamed.clone(), typed.clone());
                    page.submit(window, cx, async move {
                        client.rename_voiceprint(&id, &name).await?;
                        Ok(Change::Refresh(format!("已改名為「{name}」")))
                    });
                },
            )))
            .child(
                ui::outline(
                    ("samples", n),
                    if samples.is_some() { "收合樣本".into() } else { format!("查看 {} 個樣本", p.samples) },
                )
                .disabled(busy)
                .on_click(cx.listener(move |page, _, window, cx| {
                    if page.samples.as_ref().is_some_and(|(shown, _)| *shown == id) {
                        page.samples = None;
                        return cx.notify();
                    }
                    let Some(client) = client(cx) else { return };
                    let id = id.clone();
                    page.submit(window, cx, async move {
                        let samples = client.samples(&id).await?;
                        Ok(Change::Samples(id, samples))
                    });
                })),
            )
            .child(div().font_px(13.).child(format!("建立於 {}", clock::day(&p.created_at).unwrap_or_default())));
        let bottom = row().children(self.merge(n, p, edit, cx)).child(div().flex_1()).child(
            ui::ghost(("remove-profile", n), "刪除聲紋").text_color(tokens(cx).danger).disabled(busy).on_click(
                cx.listener(move |_, _, window, cx| {
                    let (page, p) = (cx.entity(), removed.clone());
                    ui::confirm(
                        format!("刪除「{}」的聲紋？", p.name),
                        "全部樣本都會刪除，無法復原。已錄製的媒體與姓名會保留。",
                        "刪除聲紋",
                        window,
                        cx,
                        move |window, cx| {
                            let done = format!("已刪除「{}」的聲紋", p.name);
                            page.update(cx, |page, cx| page.remove(p.id.clone(), None, done, window, cx));
                        },
                    );
                }),
            ),
        );
        entry.child(top).children(samples.map(|samples| self.sample_list(p, samples, cx))).child(bottom)
    }

    /// Two entries of the same person can become one.
    fn merge(&self, n: usize, p: &Voiceprint, edit: &Profile, cx: &Context<Self>) -> Option<gpui_kit::Div> {
        let others = self.library.profiles.iter().filter(|other| other.id != p.id);
        // The number tells namesakes apart.
        let options: Vec<_> =
            others.enumerate().map(|(n, other)| (other.id.clone(), format!("{}（{}）", other.name, n + 1))).collect();
        if options.is_empty() {
            return None;
        }
        let (owner, from) = (p.id.clone(), p.clone());
        let choice = choices(
            ("merge-into", n),
            "選擇同一個人的另一筆",
            options,
            edit.into.as_deref(),
            cx,
            move |page, into, _, _| {
                if let Some(entry) = page.profiles.get_mut(&owner) {
                    entry.into = Some(into);
                }
            },
        );
        let merge = cx.listener(move |page, _: &gpui_kit::ClickEvent, window, cx| {
            let into = page.profiles.get(&from.id).and_then(|entry| entry.into.clone());
            let Some(into) = page.library.profiles.iter().find(|p| Some(&p.id) == into.as_ref()).cloned() else {
                return;
            };
            let (page, from) = (cx.entity(), from.clone());
            ui::confirm(
                format!("將「{}」合併到「{}」？", from.name, into.name),
                "兩份樣本會變成同一個人的，合併後無法復原。",
                "合併聲紋",
                window,
                cx,
                move |window, cx| {
                    let Some(client) = client(cx) else { return };
                    let (from, into) = (from.id.clone(), into.clone());
                    page.update(cx, |page, cx| {
                        page.submit(window, cx, async move {
                            client.merge_voiceprints(&from, &into.id).await?;
                            Ok(Change::Refresh(format!("已合併到「{}」", into.name)))
                        })
                    });
                },
            );
        });
        Some(row().child(choice).child(
            ui::outline(("apply-merge", n), "合併聲紋").disabled(self.busy() || edit.into.is_none()).on_click(merge),
        ))
    }

    fn sample_list(&self, p: &Voiceprint, samples: &[VoiceSample], cx: &Context<Self>) -> gpui_kit::Div {
        let last = samples.len() == 1;
        div().children(samples.iter().enumerate().map(|(n, sample)| {
            let lines = origin(sample, n + 1);
            let (profile, id, about) = (p.clone(), sample.id.clone(), lines.join("，"));
            let remove = cx.listener(move |_, _: &gpui_kit::ClickEvent, window, cx| {
                let (page, profile, id) = (cx.entity(), profile.clone(), id.clone());
                let also = if last { "這是最後一個樣本，這筆聲紋也會刪除。" } else { "" };
                ui::confirm(
                    format!("移除「{}」的這個樣本？", profile.name),
                    format!("{about}。{also}移除後無法復原。過去的逐字稿會保留。"),
                    "移除樣本",
                    window,
                    cx,
                    move |window, cx| {
                        let done = "已移除樣本。請檢查其他錄製中自動辨識的姓名。".to_owned();
                        page.update(cx, |page, cx| {
                            page.remove(profile.id.clone(), Some(id.clone()), done, window, cx);
                        });
                    },
                );
            });
            div()
                .flex()
                .items_center()
                .gap_3()
                .py_2()
                .when(n > 0, |row| row.border_t_1().border_color(tokens(cx).hairline))
                .child(div().flex_1().min_w_0().font_px(13.).children(
                    lines.into_iter().enumerate().map(|(n, line)| div().when(n == 0, |line| line.medium()).child(line)),
                ))
                .child(
                    ui::ghost(("remove-sample", n), "移除樣本")
                        .small()
                        .text_color(tokens(cx).danger)
                        .disabled(self.busy())
                        .on_click(remove),
                )
        }))
    }

    fn remove(
        &mut self,
        profile: String,
        sample: Option<String>,
        done: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(client) = client(cx) else { return };
        self.submit(window, cx, async move {
            client.remove_voiceprint(&profile, sample.as_deref()).await?;
            Ok(Change::Refresh(done))
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sample_says_where_it_comes_from() {
        let sample = |value| serde_json::from_value::<VoiceSample>(value).unwrap();
        let old = sample(serde_json::json!({"id": "a", "addedAt": null, "source": null}));
        assert_eq!(origin(&old, 2), ["舊版樣本 2，未記錄來源", "未記錄加入時間"]);
        let known = sample(serde_json::json!({"id": "a", "addedAt": "2026-01-02T00:00:00+08:00", "source": {
            "recording": "r", "title": "第一週", "recordedAt": "2026-01-01T00:00:00+08:00", "speaker": "s2",
        }}));
        let lines = origin(&known, 1);
        assert_eq!(lines[0], "第一週（說話者 2）");
        assert!(lines[1].starts_with("錄製時間 ") && lines[2].starts_with("加入時間 "));
    }
}
