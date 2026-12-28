use gpui_kit::{
    ObjectFit, RenderImage, StyledImage as _,
    component::{WindowExt as _, notification::Notification},
    img,
};
use marginalia_capture::{End, Levels, State, Warning};
use std::sync::Arc;

use super::*;

#[cfg(target_os = "linux")]
const PERMISSIONS: &str = "請在「設定 → 音效」選擇麥克風和輸出裝置。需要 pulseaudio-utils。Wayland 請在系統分享視窗允許擷取，並安裝 PipeWire、桌面入口和 GStreamer。";
#[cfg(target_os = "macos")]
const PERMISSIONS: &str =
    "請到「系統設定 → 隱私權與安全性」允許 Marginalia 使用「麥克風」與「螢幕與系統音訊錄製」，再重新開啟應用程式。";
#[cfg(windows)]
const PERMISSIONS: &str =
    "請到「設定 → 隱私權與安全性 → 麥克風」允許桌面應用程式存取，並在「螢幕擷取」允許擷取。音效輸出請選預設裝置。";

pub(super) struct Picture {
    source: Arc<[u8]>,
    image: Arc<RenderImage>,
}

const DISK_STOP: &str = "磁碟寫入逾時，錄製已停止";
const DISK_KEEP: &str = "已保留錄到的完整分段。正在等候磁碟恢復，請保持應用程式開啟。";

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub(super) enum CaptureStatus {
    Recording,
    Interrupted,
    AllLost,
    Saving,
    DiskTimeout,
}

impl CaptureStatus {
    fn for_recording(end: Option<End>, stopping: bool, lost: Option<bool>) -> Self {
        match (end, stopping, lost) {
            (Some(End::DiskTimeout), ..) => Self::DiskTimeout,
            (_, true, _) => Self::Saving,
            (_, _, Some(true)) => Self::AllLost,
            (_, _, Some(false)) => Self::Interrupted,
            _ => Self::Recording,
        }
    }

    fn title(self) -> &'static str {
        match self {
            Self::Recording => "錄製中 — Marginalia",
            Self::Interrupted => "錄製中，部分來源已中斷 — Marginalia",
            Self::AllLost => "所有來源已中斷，等待恢復 — Marginalia",
            Self::Saving => "已停止錄製，儲存中 — Marginalia",
            Self::DiskTimeout => "錄製已停止，磁碟寫入逾時 — Marginalia",
        }
    }
}

fn needs_confirmation(video: bool, levels: Levels) -> bool {
    video && (levels.system != State::Live || !levels.system_heard)
}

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
        let Some(preview) = &self.preview else { return };
        if needs_confirmation(self.video, preview.levels()) {
            let page = cx.entity();
            return ui::confirm(
                "沒有偵測到共享聲音，仍要錄製嗎？",
                "目前只收到畫面和麥克風。要錄下會議聲音，請先播放聲音並檢查系統音量表。",
                "仍要錄製",
                window,
                cx,
                move |window, cx| page.update(cx, |page, cx| page.begin(window, cx)),
            );
        }
        self.begin(window, cx);
    }

    fn begin(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy() {
            return;
        }
        let Some(client) = client(cx) else { return };
        let Some(ffmpeg) = session(cx).read(cx).ffmpeg.clone() else {
            return ui::notify_error("無法開始錄製", "請在設定的電腦檢查安裝 FFmpeg。", window, cx);
        };
        let title = self.title.read(cx).value().trim().to_owned();

        let Some(preview) = self.preview.take() else { return };
        self.drop_preview_picture(cx);
        self.status = CaptureStatus::Recording;
        self.working = Some(Working::start("錄製", cx));
        let (queue, course) = (self.queue.clone(), self.course.clone());
        let work = async move { preview.start(client, queue, ffmpeg, course.as_deref(), &title).await };
        self.request = Some(net::load(window, cx, work, |page, res, window, cx| match res {
            Ok(active) => {
                window.set_window_title(page.status.title());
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

    pub(super) fn drop_preview_picture(&mut self, cx: &mut App) {
        if let Some(picture) = self.picture.take() {
            cx.drop_image(picture.image, None);
        }
    }

    fn update_preview(&mut self, cx: &mut App) {
        let Some(source) = self.preview.as_ref().and_then(Preview::picture) else {
            self.drop_preview_picture(cx);
            return;
        };
        if self.picture.as_ref().is_some_and(|p| Arc::ptr_eq(&p.source, &source)) {
            return;
        }
        let (w, h) = Preview::SIZE;
        // GPUI draws BGRA. The unused high byte of a 24-bit X11 pixel is not alpha.
        let pixels = image::RgbaImage::from_fn(w / 4, h / 4, |x, y| {
            let i = ((y * w + x) * 16) as usize;
            image::Rgba([source[i], source[i + 1], source[i + 2], 255])
        });
        let image = Arc::new(RenderImage::new(smallvec::smallvec![image::Frame::new(pixels)]));
        self.drop_preview_picture(cx);
        self.picture = Some(Picture { source, image });
    }

    pub fn recording_label(&self) -> Option<&'static str> {
        self.active.as_ref().map(|_| match self.status {
            CaptureStatus::DiskTimeout => "錄製已停止",
            CaptureStatus::Saving => "儲存中…",
            _ => "錄製中",
        })
    }

    pub(super) fn poll(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.update_preview(cx);
        if let Some(active) = &self.active {
            let lost = active.source_lost().then(|| active.all_lost());
            let status = CaptureStatus::for_recording(active.end(), active.stopping(), lost);
            if self.status != status {
                self.status = status;
                window.set_window_title(status.title());
                // The recording page can be in the background. Redraw the return button too.
                window.refresh();
                match status {
                    CaptureStatus::Interrupted => {
                        ui::notify_error("部分錄製來源已中斷", "其他來源繼續錄製。請回錄製頁檢查訊號。", window, cx);
                    }
                    CaptureStatus::DiskTimeout => {
                        window.push_notification(Notification::warning(DISK_KEEP).title(DISK_STOP), cx);
                    }
                    _ => {}
                }
            }
        }
        if let Some(res) = self.active.as_ref().and_then(Active::take_result) {
            let active = self.active.as_ref().unwrap();
            let reason = match active.end() {
                Some(End::NoSources) => Some("所有來源都已中斷，錄製已結束"),
                Some(End::EncoderTimeout) => Some("編碼器沒有回應，錄製已結束"),
                Some(End::DiskTimeout) => Some(DISK_STOP),
                _ => None,
            };
            let gaps = interruptions(active);
            let quit = std::mem::take(&mut self.quit_after_save);
            let recording = active.record.id.clone();
            self.active = None;
            self.end_work(cx);
            window.set_window_title("Marginalia");
            match res {
                Ok(_) if quit => shell::quit_after_capture(window, cx),
                Ok(_) => {
                    self.title = name_field(window, cx);
                    if reason.is_some() || !gaps.is_empty() {
                        let text = format!("已儲存收到的完整分段。{gaps}");
                        window.push_notification(
                            Notification::warning(text).title(reason.unwrap_or("錄製期間有訊號遺失")).autohide(false),
                            cx,
                        );
                    } else {
                        ui::notify_done("已儲存，正在整理逐字稿與說話者", window, cx);
                    }
                    shell::go_on(&cx.entity(), Route::Result(recording), window, cx);
                }
                Err(e) => {
                    window.push_notification(
                        Notification::error(format!("{} 請從錄製紀錄復原。{gaps}", message(&e)))
                            .title(reason.unwrap_or("錄製尚未完成"))
                            .autohide(false),
                        cx,
                    );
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
                                .child(format_time(active.duration().as_secs_f64())),
                        )
                        .child(
                            ui::primary("stop-recording", if stopping { "儲存中…" } else { "停止並儲存" })
                                .disabled(stopping)
                                .on_click(cx.listener(|page, _, _, cx| page.stop(false, cx))),
                        ),
                )
                .when(!stopping, |v| v.child(self.meters(levels.unwrap(), cx)))
                .when(self.status == CaptureStatus::DiskTimeout, |v| {
                    v.child(div().text_color(t.danger).child(format!("{DISK_STOP}。{DISK_KEEP}")))
                })
                .when(self.status != CaptureStatus::DiskTimeout && active.waiting_for_disk(), |v| {
                    v.child(div().text_color(t.warning).child("正在等候磁碟寫入，請檢查儲存裝置。"))
                })
                .when(active.sleep_possible(), |v| v.child(hint("系統無法暫停自動睡眠，請保持電腦喚醒。", cx)))
                .when(active.dropped_audio() || !active.missing().is_zero(), |v| {
                    v.child(div().text_color(t.warning).child(interruptions(active)))
                })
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
        let mut courses = vec![(String::new(), "開始時建立新課程".into())];
        courses.extend(self.library.courses.iter().map(|c| (c.id.clone(), c.title.clone())));
        let name = if self.course.is_some() { "錄製名稱" } else { "課程與錄製名稱" };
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
                    .child("存入課程")
                    .child(choices(
                        "course",
                        "開始時建立新課程",
                        courses,
                        Some(self.course.as_deref().unwrap_or("")),
                        cx,
                        |page, key, _, _| page.course = (!key.is_empty()).then_some(key),
                    ))
                    .child(name)
                    .child(div().flex_1().min_w(px(200.)).child(Input::new(&self.title).id("title").aria_label(name))),
            )
            .children(levels.map(|l| {
                row()
                    .when_some(self.picture.as_ref(), |v, picture| {
                        v.child(img(picture.image.clone()).w(px(288.)).h(px(162.)).object_fit(ObjectFit::Contain))
                    })
                    .child(div().flex_1().min_w_0().child(self.meters(l, cx)))
            }))
            .child(
                row()
                    .child(div().font_px(13.).child(format!(
                        "錄製前請先取得所有參與者同意。{}",
                        if self.preview.is_some() {
                            "請試說一句，確認收到聲音。"
                        } else {
                            "測試沒問題就能開始錄製。"
                        }
                    )))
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
                v.child(div().font_px(13.).text_color(tokens(cx).warning).child(
                    if self.active.as_ref().is_some_and(Active::all_lost) {
                        "所有來源都已中斷。等待 5 秒，若沒有恢復會結束錄製。"
                    } else if cfg!(target_os = "linux") && self.video && levels.system == State::Lost {
                        "正在重新連接系統聲音，請檢查預設輸出裝置。"
                    } else if self.recording() {
                        "部分來源沒有訊號，其餘來源繼續錄製。"
                    } else {
                        PERMISSIONS
                    },
                ))
            })
    }
}

fn interruptions(active: &Active) -> String {
    let mut notice = String::new();
    if !active.missing().is_zero() {
        notice.push_str(&format!("錄製暫停約 {:.1} 秒，這段時間沒有錄到。", active.missing().as_secs_f64()));
    }
    if active.dropped_audio() {
        notice.push_str("部分聲音遺失，錄音可能不連續。");
    }
    notice
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_disk_timeout_takes_priority_while_the_queue_is_still_saving() {
        let status = CaptureStatus::for_recording(Some(End::DiskTimeout), true, Some(true));
        assert_eq!(status, CaptureStatus::DiskTimeout);
        assert!(status.title().contains("已停止"));
        assert!(!status.title().contains("錄製中"));
        assert_eq!(CaptureStatus::for_recording(None, true, None), CaptureStatus::Saving);
    }

    #[test]
    fn a_missing_shared_track_must_be_acknowledged_for_each_preview() {
        let mut levels = Levels { mic: State::Live, screen: State::Live, ..Default::default() };
        assert!(!needs_confirmation(false, levels));
        assert!(needs_confirmation(true, levels));
        levels.system = State::Lost;
        assert!(needs_confirmation(true, levels));
        levels.system = State::Live;
        assert!(needs_confirmation(true, levels));
        levels.system_heard = true;
        assert!(!needs_confirmation(true, levels));
    }
}
