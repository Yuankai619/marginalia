use gpui_kit::component::checkbox::Checkbox;
use marginalia_client::{Correction, Speaker, Utterance};
use marginalia_core::time::VideoTime;

use super::*;

const LINES: usize = 80;

pub(super) struct Edit {
    speaker: Speaker,
    name: Entity<InputState>,
    role: Entity<InputState>,
    enroll: bool,
}

fn correction(speaker: &Speaker, name: String, role: String, enroll: bool, profiles: &[Voiceprint]) -> Correction {
    let role = (role != speaker.role).then_some(role);
    if enroll && speaker.can_enroll {
        let add_to = profiles.iter().find(|p| p.name.trim() == name).map(|p| p.id.clone());
        Correction::Enroll { name, role, enroll: true, add_to }
    } else {
        Correction::Label { name: (name != speaker.name).then_some(name), role }
    }
}

fn placeholder(name: &str) -> bool {
    name.trim().strip_prefix("說話者 ").is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

fn identification(person: &Speaker) -> &'static str {
    match person.identification.as_str() {
        "automatic" => "聲紋自動辨識",
        "uncertain" => "辨識結果不確定",
        "manual" if person.voiceprint.is_some() => "已儲存聲紋",
        "manual" => "已手動確認",
        _ => "",
    }
}

pub(super) fn captions(report: &Report) -> Vec<marginalia_client::Line> {
    report
        .segments
        .iter()
        .map(|line| {
            let mut caption = line.line.clone();
            caption.text = format!("{}：{}", attribution(report, line), caption.text);
            caption
        })
        .collect()
}

fn attribution(report: &Report, line: &Utterance) -> String {
    if let Some(person) = report.speakers.iter().find(|s| Some(&s.id) == line.speaker.as_ref()) {
        return person.name.clone();
    }
    match line.uncertain.as_deref() {
        Some("overlap") => "多人同時說話",
        Some("short") => "語音太短",
        _ => "無法判斷",
    }
    .to_string()
}

impl RecordingPage {
    pub(super) fn open_report(&mut self, record: Recording, window: &mut Window, cx: &mut Context<Self>) {
        let Some(client) = client(cx) else { return };
        self.preview = None;
        self.submit(window, cx, async move {
            let report = client.report(&record.id).await?;
            Ok(Change::Report(Box::new(record), report, ""))
        });
    }

    fn play(&mut self, time: f64, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((view, _)) = &self.player {
            view.update(cx, |view, cx| view.go(time, window, cx));
            return;
        }
        let View::Result(record, report) = &self.view else { return };
        let (Some(video), Some(url)) = (&record.video, &record.media_url) else { return };
        let Some(path) = url
            .strip_prefix("/files/")
            .filter(|p| std::path::Path::new(p).components().all(|c| matches!(c, std::path::Component::Normal(_))))
        else {
            return;
        };
        let shared = session(cx);
        let file = shared.read(cx).courses().join(path);
        let ffmpeg = shared.read(cx).ffmpeg.clone();
        let target = VideoTime { video: video.clone(), time };
        let player = cx.new(|cx| PlayerView::new(target, record.title.clone(), file, ffmpeg, window, cx));
        player.update(cx, |view, cx| view.set_captions(captions(report), cx));
        let close = cx.subscribe_in(&player, window, |page, _, event, window, cx| {
            if let crate::player::Event::Close = event {
                page.player = None;
                page.focus.focus(window, cx);
                cx.notify();
            }
        });
        self.player = Some((player, close));
        cx.notify();
    }

    fn correct(&mut self, id: String, change: Correction, window: &mut Window, cx: &mut Context<Self>) {
        let Some(client) = client(cx) else { return };
        let View::Result(record, _) = &self.view else { return };
        let record = record.clone();
        let text = if matches!(change, Correction::Undo { .. }) {
            "已復原並移除這份樣本。請檢查其他錄製，先前辨識的姓名不會自動更改。"
        } else {
            "已更新說話者"
        };
        self.submit(window, cx, async move {
            let report = client.correct(&record.id, &id, &change).await?;
            Ok(Change::Report(record, report, text))
        });
    }

    fn save_speaker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Form::Speaker(edit)) = &mut self.form else { return };
        let name = edit.name.read(cx).value().trim().to_owned();
        let role = edit.role.read(cx).value().trim().to_owned();
        if name.is_empty() || name.chars().count() > 120 || role.chars().count() > 40 {
            return ui::notify_error("請檢查姓名與角色", "姓名請填 1 到 120 個字，角色最多 40 個字。", window, cx);
        }
        if edit.enroll && placeholder(&name) {
            return ui::notify_error("請先更改姓名", "儲存聲紋前，請把預設名稱改成能辨識的姓名。", window, cx);
        }
        let id = edit.speaker.id.clone();
        let change = correction(&edit.speaker, name.clone(), role, edit.enroll, &self.library.profiles);
        if let Correction::Enroll { add_to: Some(_), .. } = &change {
            // Consume consent before the dialog opens. Cancelling requires a fresh opt-in.
            edit.enroll = false;
            let page = cx.entity();
            ui::confirm(
                "是聲紋庫裡的同一個人嗎？",
                format!("會把這段聲音的特徵加入「{name}」。如果只是同名，請取消並改用其他名稱。"),
                "同一人，加入樣本",
                window,
                cx,
                move |window, cx| {
                    page.update(cx, |page, cx| page.correct(id.clone(), change.clone(), window, cx));
                },
            );
            cx.notify();
        } else {
            self.correct(id, change, window, cx);
        }
    }

    fn edit_speaker(&self, edit: &Edit, cx: &Context<Self>) -> gpui_kit::Div {
        let busy = self.busy();
        div()
            .flex()
            .flex_col()
            .gap_3()
            .mt_3()
            .child(
                row()
                    .child("姓名")
                    .child(
                        div()
                            .flex_1()
                            .child(Input::new(&edit.name).id("speaker-name").aria_label("姓名").disabled(busy)),
                    )
                    .child("角色")
                    .child(div().flex_1().child(Input::new(&edit.role).aria_label("角色").disabled(busy)))
                    .child(self.cancel(cx))
                    .child(
                        ui::primary("save-speaker", "儲存")
                            .disabled(busy)
                            .on_click(cx.listener(|page, _, window, cx| page.save_speaker(window, cx))),
                    ),
            )
            .when(edit.speaker.can_enroll, |form| {
                form.child(
                    Checkbox::new("enroll")
                        .checked(edit.enroll)
                        .disabled(busy)
                        .label("已取得本人同意，將聲紋存到本機，供之後的錄製辨識")
                        .on_change(cx.listener(|page, checked: &bool, _, cx| {
                            if !page.busy()
                                && let Some(Form::Speaker(edit)) = &mut page.form
                            {
                                edit.enroll = *checked;
                                cx.notify();
                            }
                        })),
                )
            })
            .when(!edit.speaker.can_enroll && edit.speaker.voiceprint.is_none(), |form| {
                form.child(hint("單人語音不足，無法儲存聲紋。", cx))
            })
    }

    fn speaker(&self, n: usize, person: &Speaker, cx: &Context<Self>) -> gpui_kit::Div {
        let role = if person.role_inferred { format!("{}（推測）", person.role) } else { person.role.clone() };
        let matched = identification(person);
        let busy = self.busy();
        let item = person.clone();
        let mut bar = row()
            .child(div().medium().child(person.name.clone()))
            .child(hint(role, cx))
            .child(hint(matched, cx))
            .child(div().flex_1())
            .child(ui::outline(("edit-speaker", n), "編輯").small().disabled(busy).on_click(cx.listener(
                move |page, _, window, cx| {
                    page.form = Some(Form::Speaker(Edit {
                        speaker: item.clone(),
                        name: field(&item.name, "姓名", window, cx),
                        role: field(&item.role, "角色", window, cx),
                        enroll: false,
                    }));
                    cx.notify();
                },
            )));
        if let Some(handle) = person.undo_confirmation.clone() {
            let id = person.id.clone();
            bar = bar.child(ui::ghost(("undo-speaker", n), "復原確認").small().disabled(busy).on_click(cx.listener(
                move |page, _, window, cx| {
                    page.correct(id.clone(), Correction::Undo { undo_confirmation: handle.clone() }, window, cx)
                },
            )));
        }
        let mut card = div().card(cx).p_3().child(bar);
        if let Some(Form::Speaker(edit)) = &self.form
            && edit.speaker.id == person.id
        {
            card = card.child(self.edit_speaker(edit, cx));
        } else if let Some(name) = &person.suggestion {
            let (id, other, accept, reject) = (person.id.clone(), person.id.clone(), name.clone(), name.clone());
            card = card.child(
                row()
                    .mt_2()
                    .child(format!("可能是「{name}」。確認會把這份聲紋加入本機樣本。"))
                    .child(
                        ui::primary(("confirm-speaker", n), "已取得同意，確認並儲存")
                            .small()
                            .disabled(busy || !person.can_enroll)
                            .on_click(cx.listener(move |page, _, window, cx| {
                                page.correct(
                                    id.clone(),
                                    Correction::Confirm { confirm_suggestion: accept.clone(), enroll: true },
                                    window,
                                    cx,
                                )
                            })),
                    )
                    .child(ui::ghost(("reject-speaker", n), "不是這個人").small().disabled(busy).on_click(
                        cx.listener(move |page, _, window, cx| {
                            page.correct(
                                other.clone(),
                                Correction::Dismiss { dismiss_suggestion: reject.clone() },
                                window,
                                cx,
                            )
                        }),
                    )),
            );
        }
        card
    }

    pub(super) fn report(&self, record: &Recording, report: &Report, cx: &Context<Self>) -> gpui_kit::Div {
        let (id, url) = (record.id.clone(), record.media_url.clone());
        let mut filters = vec![("all".into(), "全部說話者".into()), ("".into(), "無法判斷與重疊語音".into())];
        filters.extend(report.speakers.iter().map(|s| (s.id.clone(), s.name.clone())));
        let selected = self.filter.as_deref().unwrap_or("all");
        let lines = report
            .segments
            .iter()
            .filter(|line| selected == "all" || line.speaker.as_deref().unwrap_or("") == selected);
        let total = lines.clone().count();
        let table = lines.skip(self.page * LINES).take(LINES).enumerate().map(|(n, line)| {
            let time = line.line.start;
            div()
                .flex()
                .items_start()
                .gap_3()
                .py_2()
                .border_b_1()
                .border_color(tokens(cx).hairline)
                .child(
                    ui::ghost(("play-line", n), format_time(time))
                        .small()
                        .on_click(cx.listener(move |page, _, window, cx| page.play(time, window, cx))),
                )
                .child(div().w(px(130.)).truncate().pt_1().medium().child(attribution(report, line)))
                .child(div().flex_1().pt_1().child(line.line.text.clone()))
        });
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                row()
                    .child(hint(format!("{}　{}", date(&record.created_at), self.library.course(&record.course)), cx))
                    .child(div().flex_1())
                    .child(
                        ui::primary("play-recording", "播放")
                            .icon(IconName::Play)
                            .on_click(cx.listener(|page, _, window, cx| page.play(0., window, cx))),
                    )
                    .child(
                        ui::outline("download-recording", "下載原始錄製")
                            .disabled(url.is_none() || self.busy())
                            .on_click(cx.listener(move |page, _, window, cx| {
                                page.save_file(id.clone(), url.clone(), window, cx)
                            })),
                    ),
            )
            .child(heading("說話者"))
            .children(report.speakers.iter().enumerate().map(|(n, s)| self.speaker(n, s, cx)))
            .child(
                row()
                    .mt_3()
                    .child(heading("逐字稿"))
                    .child(hint(format!("{total} 段"), cx))
                    .child(div().flex_1())
                    .child(choices(
                        "speaker-filter",
                        "全部說話者",
                        filters,
                        Some(selected),
                        cx,
                        |page, key, _, _| {
                            page.filter = Some(key);
                            page.page = 0;
                        },
                    ))
                    .when(total > LINES, |r| {
                        r.child(ui::ghost("prev-lines", "上一頁").disabled(self.page == 0).on_click(cx.listener(
                            |page, _, _, cx| {
                                page.page = page.page.saturating_sub(1);
                                cx.notify();
                            },
                        )))
                        .child(format!("{} / {}", self.page + 1, total.div_ceil(LINES)))
                        .child(
                            ui::ghost("next-lines", "下一頁").disabled((self.page + 1) * LINES >= total).on_click(
                                cx.listener(|page, _, _, cx| {
                                    page.page += 1;
                                    cx.notify();
                                }),
                            ),
                        )
                    }),
            )
            .child(div().children(table))
            .when(total == 0, |v| v.child(hint("沒有符合的逐字稿", cx)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enrolment_needs_a_real_name_and_manual_changes_refresh_captions() {
        for generated in ["說話者 1", " 說話者 321 "] {
            assert!(placeholder(generated));
        }
        for name in ["說話者", "說話者 2 班", "老師 1"] {
            assert!(!placeholder(name));
        }
        let report: Report = serde_json::from_value(serde_json::json!({
            "speakers":[{"id":"s1","name":"Ada","role":"","roleInferred":false,"match":"manual","voiceprint":"p","canEnroll":false}],
            "segments":[{"start":1.0,"end":2.0,"text":"Hello","speaker":"s1"}]
        })).unwrap();
        assert_eq!(identification(&report.speakers[0]), "已儲存聲紋");
        assert_eq!(captions(&report)[0].text, "Ada：Hello");
    }

    #[test]
    fn duplicate_only_targets_a_profile_after_this_edits_opt_in() {
        let speaker = Speaker {
            id: "s1".into(),
            name: "unknown".into(),
            role: String::new(),
            identification: "unknown".into(),
            role_inferred: false,
            voiceprint: None,
            can_enroll: true,
            suggestion: None,
            undo_confirmation: None,
        };
        let profiles = [Voiceprint { id: "p".into(), name: "Eva".into(), samples: 1 }];
        let change = |opt_in| correction(&speaker, "Eva".into(), String::new(), opt_in, &profiles);
        assert!(matches!(change(true),Correction::Enroll{add_to:Some(id),..} if id=="p"));
        assert!(matches!(change(false), Correction::Label { .. }));
    }
}
