use gpui_kit::component::checkbox::Checkbox;
use marginalia_client::{Correction, Speaker, Utterance};
use marginalia_core::time::VideoTime;

use super::*;

/// Lines shown at first, and added each time.
pub(super) const LINES: usize = 150;

pub(super) struct Edit {
    speaker: Speaker,
    name: Entity<InputState>,
    role: Entity<InputState>,
    pub(super) enroll: bool,
    _changes: [Subscription; 2],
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
        "uncertain" if person.suggestion.is_none() => "聲紋比對不確定",
        "manual" if person.voiceprint.is_some() => "已儲存聲紋",
        _ => "",
    }
}

pub(super) fn captions(report: &Report) -> Vec<marginalia_client::Line> {
    report
        .segments
        .iter()
        .map(|line| {
            let mut caption = line.line.clone();
            let name = speaker_name(report, line).unwrap_or("不確定");
            caption.text = format!("{name}　{}", caption.text);
            caption
        })
        .collect()
}

fn speaker_name<'a>(report: &'a Report, line: &Utterance) -> Option<&'a str> {
    report.speakers.iter().find(|s| Some(&s.id) == line.speaker.as_ref()).map(|person| person.name.as_str())
}

fn attribution(report: &Report, line: &Utterance) -> String {
    match line.uncertain.as_deref() {
        Some("overlap") => "不確定（同時說話）".into(),
        Some("short") => "不確定（語音過短）".into(),
        Some(_) => "不確定（歸屬不明）".into(),
        None => speaker_name(report, line).unwrap_or("不確定").into(),
    }
}

/// What the speaker list and the lines say about this person now.
fn differs(id: &str, before: &Report, now: &Report) -> bool {
    let find = |report: &Report| report.speakers.iter().find(|s| s.id == id).cloned();
    find(before) != find(now)
}

impl RecordingPage {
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
        let View::Result(record, before) = &self.view else { return };
        let (record, before) = (record.clone(), before.clone());
        let text = if matches!(change, Correction::Undo { .. }) {
            "已復原確認。請檢查其他錄製中自動辨識的姓名。"
        } else {
            ""
        };
        self.submit(window, cx, async move {
            match client.correct(&record.id, &id, &change).await {
                Ok(report) => Ok(Change::Report(record, report, text)),
                // Decided about elsewhere since: show how it is now. Never repeat an enrolment.
                Err(error) if error.status() == Some(409) => match client.report(&record.id).await {
                    Ok(report) if differs(&id, &before, &report) => {
                        Ok(Change::Report(record, report, "說話者資料已變更，已載入最新結果。"))
                    }
                    _ => Err(error.into()),
                },
                Err(error) => Err(error.into()),
            }
        });
    }

    pub(super) fn save_speaker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy() {
            return;
        }
        let Some(Form::Speaker(edit)) = &mut self.form else { return };
        let name = edit.name.read(cx).value().trim().to_owned();
        let role = edit.role.read(cx).value().trim().to_owned();
        if name.is_empty() || (edit.enroll && placeholder(&name)) {
            return;
        }
        let id = edit.speaker.id.clone();
        let change = correction(&edit.speaker, name.clone(), role, edit.enroll, &self.library.profiles);
        if let Correction::Enroll { add_to: Some(_), .. } = &change {
            // Consume consent before the dialog opens. Cancelling requires a fresh opt-in.
            edit.enroll = false;
            let page = cx.entity();
            ui::confirm(
                format!("聲紋庫已有「{name}」，是同一人嗎？"),
                "這次的聲音會加入既有樣本。",
                "是同一人，加入",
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
        let name = edit.name.read(cx).value().trim().to_owned();
        let label = |text: &'static str| div().mb_1p5().font_px(13.).medium().child(text);
        let role = if edit.speaker.role_inferred { "角色（推測）" } else { "角色" };
        div()
            .flex()
            .flex_col()
            .gap_3()
            .mt_3()
            .child(
                div()
                    .flex()
                    .gap_3()
                    .child(
                        div()
                            .flex_1()
                            .child(label("姓名"))
                            .child(Input::new(&edit.name).id("speaker-name").aria_label("姓名").disabled(busy)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .child(label(role))
                            .child(Input::new(&edit.role).id("speaker-role").aria_label(role).disabled(busy)),
                    ),
            )
            .children(edit.speaker.suggestion.clone().map(|name| {
                row().child(
                    ui::outline("take-suggestion", format!("填入建議姓名「{name}」")).small().disabled(busy).on_click(
                        cx.listener(move |page, _, window, cx| {
                            if let Some(Form::Speaker(edit)) = &page.form {
                                edit.name.update(cx, |input, cx| input.set_value(name.clone(), window, cx));
                                cx.notify();
                            }
                        }),
                    ),
                )
            }))
            .when(edit.speaker.can_enroll, |form| {
                form.child(
                    Checkbox::new("enroll")
                        .checked(edit.enroll)
                        .disabled(busy)
                        .label("已取得本人同意，將聲紋存到本機，供下次錄製辨識")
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
            .when(!edit.speaker.can_enroll, |form| {
                form.child(if edit.speaker.voiceprint.is_some() {
                    "改名只套用到這次錄製。"
                } else {
                    "單人語音太短或聲音不一致，無法儲存聲紋。"
                })
            })
            .child(
                row().justify_end().child(self.cancel(cx)).child(
                    ui::primary("save-speaker", if busy { "儲存中…" } else { "儲存" })
                        .disabled(busy || name.is_empty() || (edit.enroll && placeholder(&name)))
                        .on_click(cx.listener(|page, _, window, cx| page.save_speaker(window, cx))),
                ),
            )
    }

    fn speaker(&self, n: usize, person: &Speaker, cx: &Context<Self>) -> gpui_kit::Div {
        let role = if person.role_inferred { format!("{}（推測）", person.role) } else { person.role.clone() };
        let matched = identification(person);
        let busy = self.busy();
        let item = person.clone();
        let mut bar = row()
            .child(div().medium().child(person.name.clone()))
            .child(div().font_px(13.).child(role))
            .child(
                div()
                    .font_px(13.)
                    .when(person.identification != "uncertain", |text| text.text_color(tokens(cx).brand))
                    .child(matched),
            )
            .child(div().flex_1());
        if let Some(handle) = person.undo_confirmation.clone() {
            let id = person.id.clone();
            let undo = ui::outline(("undo-speaker", n), "復原確認並移除樣本");
            bar = bar.child(undo.small().disabled(busy).on_click(cx.listener(move |page, _, window, cx| {
                page.correct(id.clone(), Correction::Undo { undo_confirmation: handle.clone() }, window, cx)
            })));
        }
        bar = bar.child(
            ui::tool(("edit-speaker", n), IconName::Pencil, format!("編輯{}", person.name)).disabled(busy).on_click(
                cx.listener(move |page, _, window, cx| {
                    let name = limited(&item.name, 120, window, cx);
                    let role = limited(&item.role, 40, window, cx);
                    role.update(cx, |input, cx| input.set_placeholder("例如：老師", window, cx));
                    name.read(cx).focus_handle(cx).focus(window, cx);
                    page.form = Some(Form::Speaker(Edit {
                        _changes: [page.form_field(&name, window, cx), page.form_field(&role, window, cx)],
                        speaker: item.clone(),
                        name,
                        role,
                        // Consent given in an earlier, cancelled edit does not count.
                        enroll: false,
                    }));
                    cx.notify();
                }),
            ),
        );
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
                    .font_px(13.)
                    .child(format!("可能是「{name}」。加入本機聲紋庫前，請先取得本人同意。"))
                    .child(ui::primary(("confirm-speaker", n), "確認並加入樣本").small().disabled(busy).on_click(
                        cx.listener(move |page, _, window, cx| {
                            page.correct(
                                id.clone(),
                                Correction::Confirm { confirm_suggestion: accept.clone(), enroll: true },
                                window,
                                cx,
                            )
                        }),
                    ))
                    .child(ui::ghost(("reject-speaker", n), "不是").small().disabled(busy).on_click(cx.listener(
                        move |page, _, window, cx| {
                            page.correct(
                                other.clone(),
                                Correction::Dismiss { dismiss_suggestion: reject.clone() },
                                window,
                                cx,
                            )
                        },
                    ))),
            );
        }
        card
    }

    pub(super) fn report(&self, record: &Recording, report: &Report, cx: &Context<Self>) -> gpui_kit::Div {
        let (id, url) = (record.id.clone(), record.media_url.clone());
        let mut filters = vec![("all".into(), "全部發言".into())];
        filters.extend(report.speakers.iter().map(|s| (s.id.clone(), s.name.clone())));
        filters.push(("".into(), "不確定".into()));
        let selected = self.filter.as_deref().unwrap_or("all");
        let lines = report
            .segments
            .iter()
            .filter(|line| selected == "all" || line.speaker.as_deref().unwrap_or("") == selected);
        let total = lines.clone().count();
        let table = lines.take(self.shown).enumerate().map(|(n, line)| {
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
                        .icon(IconName::Play)
                        .accessibility_label(format!("播放 {}", format_time(time)))
                        .on_click(cx.listener(move |page, _, window, cx| page.play(time, window, cx))),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .pt_1()
                        .child(div().font_px(13.).medium().child(attribution(report, line)))
                        .child(div().mt_1().font_px(15.).line_height(px(27.)).child(line.line.text.clone())),
                )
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
            .when(report.speakers.is_empty(), |view| view.child("沒有足夠的單人語音。"))
            .children(report.speakers.iter().enumerate().map(|(n, s)| self.speaker(n, s, cx)))
            .child(row().mt_3().child(heading("逐字稿")).child(div().flex_1()).child(choices(
                "speaker-filter",
                "全部發言",
                filters,
                Some(selected),
                cx,
                |page, key, _, _| {
                    page.filter = Some(key);
                    page.shown = LINES;
                },
            )))
            .child(div().children(table))
            .when(total == 0, |v| v.child(div().py_4().child("沒有符合的發言。")))
            .when(total > self.shown, |v| {
                v.child(row().child(ui::outline("more-lines", "載入更多發言").on_click(cx.listener(
                    |page, _, _, cx| {
                        page.shown += LINES;
                        cx.notify();
                    },
                ))))
            })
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
        assert_eq!(captions(&report)[0].text, "Ada　Hello");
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
        let profiles = [Voiceprint { id: "p".into(), name: "Eva".into(), samples: 1, created_at: String::new() }];
        let change = |opt_in| correction(&speaker, "Eva".into(), String::new(), opt_in, &profiles);
        assert!(matches!(change(true),Correction::Enroll{add_to:Some(id),..} if id=="p"));
        assert!(matches!(change(false), Correction::Label { .. }));
    }
}
