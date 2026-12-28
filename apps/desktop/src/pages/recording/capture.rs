use marginalia_capture::{Levels, State, Warning};

use super::*;

#[cfg(target_os = "linux")]
const PERMISSIONS: &str = "請在「設定 → 音效」選擇麥克風和輸出裝置。需要 pulseaudio-utils。Wayland 請在系統分享視窗允許擷取，並安裝 PipeWire、桌面入口和 GStreamer。";
#[cfg(target_os = "macos")]
const PERMISSIONS: &str =
    "請到「系統設定 → 隱私權與安全性」允許 Marginalia 使用「麥克風」與「螢幕與系統音訊錄製」，再重新開啟應用程式。";
#[cfg(windows)]
const PERMISSIONS: &str =
    "請到「設定 → 隱私權與安全性 → 麥克風」允許桌面應用程式存取，並在「螢幕擷取」允許擷取。音效輸出請選預設裝置。";

fn meter(label: &str, state: State, peak: f32, cx: &App) -> gpui_kit::Div {
    let t = *tokens(cx);
    let text = match state {
        State::Waiting => "等待訊號",
        State::Live if peak < 0.003 => "沒有聲音",
        State::Live => "有聲音",
        State::Lost => "已中斷",
    };
    let level = ((peak.max(0.001).log10() * 20. + 60.) / 60.).clamp(0., 1.);
    row()
        .gap_3()
        .child(div().w(px(72.)).child(label.to_owned()))
        .child(
            div()
                .h(px(8.))
                .rounded_full()
                .overflow_hidden()
                .flex_1()
                .bg(t.muted)
                .child(div().h_full().w(relative(level)).bg(if peak > 0.96 { t.warning } else { t.brand })),
        )
        .child(
            div()
                .w(px(72.))
                .text_right()
                .font_px(13.)
                .text_color(if state == State::Lost { t.danger } else { t.foreground })
                .child(text),
        )
}

impl RecordingPage {
    fn mode(&mut self, video: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy() {
            return;
        }
        self.video = video;
        self.preview = None;
        self.sources.clear();
        self.selected = None;
        self.listing = None;
        if video {
            let work = async { tokio::task::spawn_blocking(marginalia_capture::sources).await? };
            self.listing = Some(net::load(window, cx, work, |page, res, window, cx| {
                page.listing = None;
                match res {
                    Ok(sources) if !sources.is_empty() => {
                        page.selected = (sources.len() == 1).then_some(0);
                        page.sources = sources;
                    }
                    _ => ui::notify_error("找不到可錄製的畫面", PERMISSIONS, window, cx),
                }
            }));
        }
        cx.notify();
    }

    fn start(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy() {
            return;
        }
        let Some(client) = client(cx) else { return };
        let Some(ffmpeg) = session(cx).read(cx).ffmpeg.clone() else {
            return ui::notify_error("無法開始錄製", "請在設定的電腦檢查安裝 FFmpeg。", window, cx);
        };
        let title = self.title.read(cx).value().trim().to_owned();
        if title.chars().count() > 120 {
            return ui::notify_error("名稱太長", "請輸入 120 個字以內的名稱。", window, cx);
        }
        let Some(preview) = self.preview.take() else { return };
        self.source_lost = false;
        self.working = Some(Working::start("錄製", cx));
        let (queue, course) = (self.queue.clone(), self.course.clone());
        let work = async move { preview.start(client, queue, ffmpeg, course.as_deref(), &title).await };
        self.request = Some(net::load(window, cx, work, |page, res, window, cx| match res {
            Ok(active) => {
                window.set_window_title("錄製中 — Marginalia");
                page.active = Some(active);
            }
            Err(e) => {
                page.end_work(cx);
                ui::notify_error("無法開始錄製", message(&e), window, cx);
                page.reload(window, cx);
            }
        }));
        cx.notify();
    }

    pub fn stop(&mut self, quit: bool, cx: &mut Context<Self>) {
        self.quit_after_save = quit;
        if let Some(active) = &self.active {
            active.stop();
        }
        cx.notify();
    }

    pub(super) fn poll(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(active) = &self.active {
            let lost = active.source_lost();
            if self.source_lost != lost {
                self.source_lost = lost;
                window.set_window_title(if lost {
                    "錄製中，部分來源已中斷 — Marginalia"
                } else {
                    "錄製中 — Marginalia"
                });
                if lost {
                    ui::notify_error("部分錄製來源已中斷", "其他來源繼續錄製。請回錄製頁檢查訊號。", window, cx);
                }
            }
        }
        if let Some(res) = self.active.as_ref().and_then(Active::take_result) {
            let quit = std::mem::take(&mut self.quit_after_save);
            self.active = None;
            self.end_work(cx);
            window.set_window_title("Marginalia");
            match res {
                Ok(_) if quit => shell::quit_after_capture(window, cx),
                Ok(_) => {
                    self.title = field("", "留白使用開始時間", window, cx);
                    ui::notify_done("已儲存，正在整理逐字稿與說話者", window, cx);
                }
                Err(e) => {
                    ui::notify_error("錄製尚未完成，請從錄製紀錄復原", message(&e), window, cx);
                }
            }
            self.reload(window, cx);
        }
        cx.notify();
    }

    pub(super) fn setup(&self, cx: &mut Context<Self>) -> gpui_kit::Div {
        let busy = self.busy();
        let t = *tokens(cx);
        let levels = self.active.as_ref().map(Active::levels).or_else(|| self.preview.as_ref().map(Preview::levels));
        let container = div().card(cx).p_5().flex().flex_col().gap_4();
        if let Some(active) = &self.active {
            let stopping = active.stopping();
            let warning = match active.warning() {
                Some(Warning::Conflict) => Some("後端找不到這場錄製或寫入者不符。已停止重送，請在停止後匯出本機分段。"),
                Some(Warning::Disk) => Some("後端磁碟空間不足。已暫存在本機，清出空間後會重試。"),
                Some(Warning::Offline) => Some("後端連線中斷，分段暫存在本機。停止後可重新連線並復原。"),
                None => None,
            };
            return container
                .child(
                    row()
                        .child(heading(active.record.title.clone()))
                        .child(div().flex_1())
                        .child(
                            div()
                                .font_px(20.)
                                .medium()
                                .text_color(t.danger)
                                .child(format_time(active.started.elapsed().as_secs_f64())),
                        )
                        .child(
                            ui::primary("stop-recording", if stopping { "儲存中…" } else { "停止並儲存" })
                                .disabled(stopping)
                                .on_click(cx.listener(|page, _, _, cx| page.stop(false, cx))),
                        ),
                )
                .child(self.meters(levels.unwrap(), cx))
                .children(warning.map(|text| div().text_color(t.danger).child(text)));
        }
        if busy {
            return container.child("正在儲存…");
        }
        let page = cx.entity();
        let mode = ui::segmented(
            "mode",
            &[(false, "只錄麥克風", Some(IconName::Mic)), (true, "畫面與聲音", Some(IconName::Film))],
            self.video,
            cx,
            move |video, window, cx| page.update(cx, |page, cx| page.mode(video, window, cx)),
        );
        let mut courses = vec![(String::new(), "自動建立新課程".into())];
        courses.extend(self.library.courses.iter().map(|c| (c.id.clone(), c.title.clone())));
        let ready = levels.is_some_and(|l| {
            if self.video {
                l.screen == State::Live && (l.mic == State::Live || l.system == State::Live)
            } else {
                l.mic == State::Live
            }
        });
        container
            .child(row().child(mode).when(self.video, |r| {
                let options = self.sources.iter().enumerate().map(|(n, s)| (n.to_string(), s.title.clone())).collect();
                r.child(choices(
                    "source",
                    if self.listing.is_some() { "正在讀取…" } else { "選擇螢幕或視窗" },
                    options,
                    self.selected.map(|n| n.to_string()).as_deref(),
                    cx,
                    |page, key, _, _| {
                        page.preview = None;
                        page.selected = key.parse().ok();
                    },
                ))
                .child(
                    ui::tool("refresh-sources", IconName::RotateCcw, "重新列出畫面")
                        .on_click(cx.listener(|page, _, window, cx| page.mode(true, window, cx))),
                )
            }))
            .when(self.video, |v| {
                v.child(hint("系統聲音可能包含其他應用程式。請先播放會議聲音，確認兩個音量表都有反應。", cx))
            })
            .child(
                row()
                    .child("名稱")
                    .child(div().flex_1().min_w(px(160.)).child(Input::new(&self.title).aria_label("錄製名稱")))
                    .child("存入")
                    .child(choices(
                        "course",
                        "自動建立新課程",
                        courses,
                        Some(self.course.as_deref().unwrap_or("")),
                        cx,
                        |page, key, _, _| page.course = (!key.is_empty()).then_some(key),
                    )),
            )
            .children(levels.map(|l| self.meters(l, cx)))
            .child(
                row()
                    .child(hint("錄製前請取得所有參與者同意。", cx))
                    .child(div().flex_1())
                    .child(
                        ui::outline("probe", if levels.is_some() { "結束測試" } else { "測試音量" })
                            .disabled(self.video && self.selected.is_none())
                            .on_click(cx.listener(|page, _, _, cx| {
                                if page.preview.take().is_none() {
                                    let source = page.selected.and_then(|n| page.sources.get(n).cloned());
                                    page.preview = Some(Preview::open(source));
                                }
                                cx.notify();
                            })),
                    )
                    .child(
                        ui::primary("start-recording", "開始錄製")
                            .disabled(!ready)
                            .on_click(cx.listener(|page, _, window, cx| page.start(window, cx))),
                    ),
            )
    }

    fn meters(&self, levels: Levels, cx: &App) -> gpui_kit::Div {
        let interrupted =
            levels.mic != State::Live || (self.video && (levels.system != State::Live || levels.screen != State::Live));
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(meter("麥克風", levels.mic, levels.mic_peak, cx))
            .when(self.video, |v| {
                v.child(meter("系統聲音", levels.system, levels.system_peak, cx)).child(hint(
                    match levels.screen {
                        State::Live => "已連接畫面",
                        State::Waiting => "等待分享畫面",
                        State::Lost => "畫面已中斷",
                    },
                    cx,
                ))
            })
            .when(interrupted, |v| {
                v.child(div().font_px(13.).text_color(tokens(cx).warning).child(if self.recording() {
                    "部分來源沒有訊號，其餘來源繼續錄製。"
                } else {
                    PERMISSIONS
                }))
            })
    }
}
