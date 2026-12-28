//! The floating lecture player (apps/web/src/components/VideoPlayer.tsx), with the controls a browser draws itself.

mod projection;

use std::{path::PathBuf, sync::Arc, time::Duration};

use gpui_kit::{
    App, AppContext as _, Context, Entity, EventEmitter, FocusHandle, IntoElement, ObjectFit, ParentElement as _,
    Render, RenderImage, Styled as _, StyledImage as _, Subscription, Task, Window,
    assets::IconName,
    component::{
        Icon, Selectable as _, Sizable as _,
        button::{Button, ButtonVariants as _},
        menu::{DropdownMenu as _, PopupMenuItem},
        slider::{Slider, SliderEvent, SliderState},
        spinner::Spinner,
    },
    div, img,
    prelude::*,
    px,
};
use marginalia_client::Line;
use marginalia_core::time::{VideoTime, format_time};
use marginalia_media::{Frame, Output, Player, Source};

use crate::{
    session::{configure, settings},
    theme::tokens,
    ui::{self, Look as _},
};

gpui_kit::actions!(player, [TogglePlay, Back, Forward]);

pub const CONTEXT: &str = "Player";

const SPEEDS: [f64; 9] = [0.25, 0.5, 0.75, 1., 1.25, 1.5, 1.75, 2., 2.5];
/// A little under the 33 ms between frames, so that none is shown late.
const TICK: Duration = Duration::from_millis(12);
const STEP: f64 = 5.;

#[derive(Clone, Copy, PartialEq)]
enum Shape {
    Small,
    Usual,
    /// The whole page.
    Large,
}

pub enum Event {
    /// A new whole second, which is what times in notes are written in.
    At(VideoTime),
    Close,
}

#[allow(clippy::large_enum_variant)] // one value for the whole app
enum State {
    Opening,
    Open(Player),
    Failed,
}

pub struct PlayerView {
    target: VideoTime,
    title: String,
    file: PathBuf,
    ffmpeg: Option<PathBuf>,
    captions: Vec<Line>,
    show_captions: bool,
    state: State,
    picture: Option<Arc<RenderImage>>,
    shape: Shape,
    speed: f64,
    right_inset: f32,
    second: u64,
    progress: Entity<SliderState>,
    volume: Entity<SliderState>,
    projection: Option<gpui_kit::AnyWindowHandle>,
    /// Where the handle is while it is dragged.
    dragged: Option<f64>,
    focus: FocusHandle,
    opening: Option<Task<()>>,
    ticking: Option<Task<()>>,
    _subscription: Subscription,
}

impl EventEmitter<Event> for PlayerView {}

impl PlayerView {
    pub fn new(
        target: VideoTime,
        title: String,
        file: PathBuf,
        ffmpeg: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let progress = cx.new(|_| SliderState::new().min(0.).max(1.).step(0.001));
        let subscription = cx.subscribe_in(&progress, window, |view, _, event: &SliderEvent, window, cx| {
            let Some(duration) = view.duration() else {
                return;
            };
            match event {
                SliderEvent::Change(value) => view.dragged = Some(f64::from(value.end()) * duration),
                SliderEvent::Release(value) => {
                    view.dragged = None;
                    view.seek(f64::from(value.end()) * duration, window, cx);
                }
            }
            cx.notify();
        });
        let level = settings(cx).volume.min(100);
        let volume = cx.new(|_| SliderState::new().min(0.).max(100.).step(1.).default_value(f32::from(level)));
        cx.subscribe(&volume, |view, _, event: &SliderEvent, cx| {
            let (SliderEvent::Change(value) | SliderEvent::Release(value)) = event;
            let level = value.end() as u8;
            configure(cx, |s| {
                s.volume = level;
                s.muted = level == 0;
            });
            if let State::Open(player) = &mut view.state {
                player.set_volume(f32::from(level) / 100.);
            }
            cx.notify();
        })
        .detach();
        cx.on_release(|view, cx| {
            view.drop_picture(cx);
            view.close_projection(cx);
        })
        .detach();
        let mut view = Self {
            second: target.time as u64,
            target,
            title,
            file,
            ffmpeg,
            captions: Vec::new(),
            show_captions: false,
            state: State::Opening,
            picture: None,
            shape: Shape::Usual,
            speed: if SPEEDS.contains(&settings(cx).player_rate) { settings(cx).player_rate } else { 1. },
            right_inset: 0.,
            progress,
            volume,
            projection: None,
            dragged: None,
            focus: cx.focus_handle(),
            opening: None,
            ticking: None,
            _subscription: subscription,
        };
        view.open(window, cx);
        view
    }

    pub fn video(&self) -> &str {
        &self.target.video
    }

    /// The whole second being shown.
    pub fn at(&self) -> VideoTime {
        VideoTime { video: self.target.video.clone(), time: self.second as f64 }
    }

    /// The assistant takes this much room on the right of the reader.
    pub fn set_right_inset(&mut self, inset: f32, cx: &mut Context<Self>) {
        if self.right_inset != inset {
            self.right_inset = inset;
            cx.notify();
        }
    }

    pub fn set_captions(&mut self, captions: Vec<Line>, cx: &mut Context<Self>) {
        self.captions = captions;
        cx.notify();
    }

    /// Plays from `time` on.
    pub fn go(&mut self, time: f64, window: &mut Window, cx: &mut Context<Self>) {
        self.target.time = time;
        match &mut self.state {
            State::Opening => {}
            State::Failed => self.open(window, cx),
            State::Open(_) => {
                self.act(window, cx, |player| {
                    player.seek(time)?;
                    player.play()
                });
            }
        }
    }

    fn open(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.state = State::Opening;
        cx.notify();
        let Some(ffmpeg) = self.ffmpeg.clone() else {
            self.fail("找不到 FFmpeg。請到設定裡的「電腦檢查」看怎麼安裝。".into(), window, cx);
            return;
        };
        let file = self.file.clone();
        let opened = cx.background_spawn(async move {
            let source = Source::open(&ffmpeg, &file)?;
            let output = source.audio.then(Output::open).flatten();
            Ok::<_, marginalia_media::Error>((source, output))
        });
        self.opening = Some(cx.spawn_in(window, async move |view, cx| {
            let opened = opened.await;
            let _ = view.update_in(cx, |view, window, cx| {
                let size = view.pixels(window);
                let player = opened.and_then(|(source, output)| {
                    let mut player = Player::new(source, output, view.target.time, size)?;
                    player.set_volume(if settings(cx).muted {
                        0.
                    } else {
                        f32::from(settings(cx).volume.min(100)) / 100.
                    });
                    if view.speed != 1. {
                        player.set_speed(view.speed)?;
                    }
                    Ok(player)
                });
                match player {
                    Ok(player) => {
                        view.state = State::Open(player);
                        view.tick(window, cx);
                    }
                    Err(error) => view.fail(error.to_string(), window, cx),
                }
                cx.notify();
            });
        }));
    }

    fn fail(&mut self, why: String, window: &mut Window, cx: &mut Context<Self>) {
        log::error!("{}: {why}", self.file.display());
        ui::notify_error("錄影無法播放", "請確認檔案還在，而且沒有損壞。", window, cx);
        self.state = State::Failed;
        self.ticking = None;
        self.drop_picture(cx);
        cx.notify();
    }

    fn act(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        change: impl FnOnce(&mut Player) -> Result<(), marginalia_media::Error>,
    ) {
        let State::Open(player) = &mut self.state else {
            return;
        };
        match change(player) {
            Ok(()) => self.tick(window, cx),
            Err(error) => self.fail(error.to_string(), window, cx),
        }
        cx.notify();
    }

    fn seek(&mut self, to: f64, window: &mut Window, cx: &mut Context<Self>) {
        self.act(window, cx, |player| player.seek(to));
    }

    fn toggle(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.act(window, cx, |player| {
            if player.playing() {
                player.pause();
                Ok(())
            } else {
                player.play()
            }
        });
    }

    fn step(&mut self, by: f64, window: &mut Window, cx: &mut Context<Self>) {
        self.act(window, cx, |player| player.seek(player.position() + by));
    }

    fn reshape(&mut self, shape: Shape, window: &mut Window, cx: &mut Context<Self>) {
        self.shape = shape;
        let size = self.pixels(window);
        self.act(window, cx, |player| player.resize(size));
    }

    /// What to decode at: enough for the screen, no more. The small shape keeps the usual size.
    fn pixels(&self, window: &Window) -> (u32, u32) {
        match (self.shape, window.scale_factor() > 1.25) {
            (Shape::Large, true) => (1920, 1080),
            (Shape::Large, false) => (1280, 720),
            (_, true) => (880, 495),
            (_, false) => (440, 248),
        }
    }

    fn duration(&self) -> Option<f64> {
        match &self.state {
            State::Open(player) => player.duration(),
            _ => None,
        }
    }

    /// Shows pictures as they come due, for as long as there are any to wait for.
    fn tick(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.ticking = Some(cx.spawn_in(window, async move |view, cx| {
            loop {
                cx.background_executor().timer(TICK).await;
                if !matches!(view.update_in(cx, Self::advance), Ok(true)) {
                    return;
                }
            }
        }));
    }

    fn advance(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let State::Open(player) = &mut self.state else {
            return false;
        };
        let waited = player.waiting();
        let frame = match player.poll() {
            Ok(frame) => frame,
            Err(error) => {
                self.fail(error.to_string(), window, cx);
                return false;
            }
        };
        let (position, duration) = (player.position(), player.duration());
        let (going, changed) = (player.playing() || !player.settled(), waited != player.waiting());
        if let Some(Frame { width, height, pixels }) = frame
            && let Some(pixels) = image::RgbaImage::from_raw(width, height, pixels)
        {
            // Already BGRA, which is what GPUI draws.
            let picture = Arc::new(RenderImage::new(smallvec::smallvec![image::Frame::new(pixels)]));
            self.drop_picture(cx);
            self.picture = Some(picture);
            cx.notify();
        }
        let second = position as u64;
        if second != self.second {
            self.second = second;
            cx.emit(Event::At(self.at()));
            cx.notify();
        }
        if self.dragged.is_none()
            && let Some(duration) = duration.filter(|duration| *duration > 0.)
        {
            let share = (position / duration) as f32;
            if (self.progress.read(cx).value().end() - share).abs() > 0.0005 {
                self.progress.update(cx, |progress, cx| progress.set_value(share, window, cx));
            }
        }
        if changed || !going {
            cx.notify();
        }
        going
    }

    /// Each picture is a texture of its own: it has to be given back.
    fn drop_picture(&mut self, cx: &mut App) {
        if let Some(picture) = self.picture.take() {
            cx.drop_image(picture, None);
        }
    }

    fn header(&self, can_move: bool, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let t = *tokens(cx);
        let small = self.shape == Shape::Small;
        let button = |id, icon, label, shape| {
            ui::tool(id, icon, label)
                .xsmall()
                .on_click(cx.listener(move |view, _, window, cx| view.reshape(shape, window, cx)))
        };
        div()
            .flex()
            .flex_shrink_0()
            .items_center()
            .gap_1()
            .h(px(36.))
            .border_b_1()
            .border_color(t.hairline)
            .pl_2p5()
            .pr_1p5()
            .child(ui::icon(IconName::Film).text_color(t.muted_foreground))
            .child(div().flex_1().min_w_0().ml_1().truncate().font_px(12.5).medium().child(self.title.clone()))
            .when(can_move, |row| {
                let (icon, label) = if settings(cx).player_left {
                    (IconName::ArrowRight, "播放器移到右邊")
                } else {
                    (IconName::ArrowLeft, "播放器移到左邊")
                };
                row.child(ui::tool("move-player", icon, label).xsmall().on_click(cx.listener(|_, _, _, cx| {
                    configure(cx, |s| s.player_left = !s.player_left);
                    cx.notify();
                })))
            })
            .child(
                ui::tool("picture-in-picture", IconName::ExternalLink, "子母畫面")
                    .xsmall()
                    .on_click(cx.listener(|view, _, window, cx| view.project(false, window, cx))),
            )
            .child(
                ui::tool("fullscreen", IconName::Maximize, "全螢幕")
                    .xsmall()
                    .on_click(cx.listener(|view, _, window, cx| view.project(true, window, cx))),
            )
            .child(if small {
                button("bigger", IconName::Maximize2, "放大播放器", Shape::Usual)
            } else {
                button("smaller", IconName::Minimize2, "縮小播放器", Shape::Small)
            })
            .child(
                ui::tool("close-player", IconName::X, "關閉播放器")
                    .xsmall()
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(Event::Close))),
            )
    }

    fn screen(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let shown = self.dragged.unwrap_or(match &self.state {
            State::Open(player) => player.position(),
            _ => self.target.time,
        });
        let caption = self.show_captions.then(|| caption_at(&self.captions, shown)).flatten();
        let waiting = match &self.state {
            State::Opening => true,
            State::Open(player) => player.waiting() && self.picture.is_none(),
            State::Failed => false,
        };
        let failed = matches!(self.state, State::Failed);
        let screen = div()
            .id("screen")
            .relative()
            .flex()
            .items_center()
            .justify_center()
            .w_full()
            .bg(gpui_kit::black())
            .map(|screen| match self.shape {
                _ if self.projection.is_some() => screen.flex_1().min_h_0(),
                Shape::Large => screen.flex_1().min_h_0(),
                Shape::Usual | Shape::Small => screen.aspect_ratio(16. / 9.),
            })
            .on_click(cx.listener(|view, _, window, cx| view.toggle(window, cx)));
        screen
            .children(self.picture.clone().map(|picture| img(picture).size_full().object_fit(ObjectFit::Contain)))
            .when(waiting, |screen| screen.child(Spinner::new().color(gpui_kit::white())))
            .when(failed, |screen| {
                screen.child(
                    div()
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap_2()
                        .text_color(gpui_kit::white())
                        .font_px(12.5)
                        .child("這段錄影無法播放")
                        .child(ui::outline("again", "再試一次").small().on_click(cx.listener(
                            |view, _, window, cx| {
                                cx.stop_propagation();
                                view.open(window, cx);
                            },
                        ))),
                )
            })
            .children(caption.map(|text| {
                div().absolute().bottom_2().left_2().right_2().flex().justify_center().child(
                    div()
                        .rounded(px(4.))
                        .bg(gpui_kit::black().opacity(0.75))
                        .px_2()
                        .py_0p5()
                        .font_px(if self.shape == Shape::Large { 20. } else { 13. })
                        .text_color(gpui_kit::white())
                        .child(text),
                )
            }))
    }

    fn controls(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let t = *tokens(cx);
        let State::Open(player) = &self.state else {
            return div().h(px(40.));
        };
        let small = self.shape == Shape::Small;
        let now = format_time(self.dragged.unwrap_or(player.position()));
        let time = match player.duration() {
            Some(duration) if !small => format!("{now} / {}", format_time(duration)),
            _ => now,
        };
        let muted = settings(cx).muted;
        let view = cx.weak_entity();
        let speed = self.speed;
        let (icon, label) = if player.playing() {
            (IconName::Pause, "暫停")
        } else if player.ended() {
            (IconName::RotateCcw, "從頭播放")
        } else {
            (IconName::Play, "播放")
        };
        div()
            .flex()
            .flex_shrink_0()
            .items_center()
            .gap_1()
            .h(px(40.))
            .px_1p5()
            .child(ui::tool("play", icon, label).on_click(cx.listener(|view, _, window, cx| view.toggle(window, cx))))
            .child(
                div().flex_1().min_w(px(40.)).px_2().child(Slider::new(&self.progress).accessibility_label("播放位置")),
            )
            .child(div().flex_shrink_0().font_px(12.).text_color(t.muted_foreground).child(time))
            .when(!small, |row| {
                row.child(
                    Button::new("speed").ghost().small().label(format!("{speed}×")).tooltip("播放速度").dropdown_menu(
                        move |menu, _, _| {
                            SPEEDS.iter().fold(menu, |menu, &choice| {
                                let view = view.clone();
                                menu.item(PopupMenuItem::new(format!("{choice}×")).checked(choice == speed).on_click(
                                    move |_, window, cx| {
                                        let _ = view.update(cx, |view, cx| {
                                            view.speed = choice;
                                            configure(cx, |s| s.player_rate = choice);
                                            view.act(window, cx, |player| player.set_speed(choice));
                                        });
                                    },
                                ))
                            })
                        },
                    ),
                )
                .when(player.has_sound(), |row| {
                    let (icon, label) =
                        if muted { (IconName::VolumeX, "開啟聲音") } else { (IconName::Volume2, "靜音") };
                    row.child(ui::tool("mute", icon, label).on_click(cx.listener(move |view, _, window, cx| {
                        if muted && settings(cx).volume == 0 {
                            view.volume.update(cx, |slider, cx| slider.set_value(100., window, cx));
                            configure(cx, |s| s.volume = 100);
                        }
                        configure(cx, |settings| settings.muted = !muted);
                        let level = f32::from(settings(cx).volume.min(100)) / 100.;
                        view.act(window, cx, |player| {
                            player.set_volume(if muted { level } else { 0. });
                            Ok(())
                        });
                    })))
                    .child(div().w(px(58.)).mx_1().child(Slider::new(&self.volume).accessibility_label("音量")))
                })
                .when(!self.captions.is_empty(), |row| {
                    let shown = self.show_captions;
                    let label = if shown { "關閉字幕" } else { "顯示本頁逐字稿字幕" };
                    row.child(ui::tool("captions", IconName::Captions, label).selected(shown).on_click(cx.listener(
                        |view, _, _, cx| {
                            view.show_captions = !view.show_captions;
                            cx.notify();
                        },
                    )))
                })
                .when(self.projection.is_none(), |row| {
                    row.child({
                        let large = self.shape == Shape::Large;
                        let (icon, label, shape) = if large {
                            (IconName::Shrink, "離開大畫面", Shape::Usual)
                        } else {
                            (IconName::Expand, "大畫面", Shape::Large)
                        };
                        Button::new("large")
                            .ghost()
                            .small()
                            .icon(Icon::new(icon))
                            .tooltip(label)
                            .accessibility_label(label)
                            .on_click(cx.listener(move |view, _, window, cx| view.reshape(shape, window, cx)))
                    })
                })
            })
    }
}

impl Render for PlayerView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = *tokens(cx);
        if self.projection.is_some() {
            return div()
                .absolute()
                .right(px(16. + self.right_inset))
                .bottom_4()
                .child(
                    ui::outline("bring-back", "收回播放器")
                        .on_click(cx.listener(|view, _, _, cx| view.close_projection(cx))),
                )
                .into_any_element();
        }
        let width: f32 = if self.shape == Shape::Small { 260. } else { 440. };
        let available = f32::from(window.viewport_size().width) - self.right_inset - 32.;
        let ring = t.ring;
        div()
            .id("player")
            .key_context(CONTEXT)
            .role(gpui_kit::Role::Region)
            .aria_label("上課錄影")
            .track_focus(&self.focus)
            .on_action(cx.listener(|view, _: &TogglePlay, window, cx| view.toggle(window, cx)))
            .on_action(cx.listener(|view, _: &Back, window, cx| view.step(-STEP, window, cx)))
            .on_action(cx.listener(|view, _: &Forward, window, cx| view.step(STEP, window, cx)))
            .occlude()
            .absolute()
            .flex()
            .flex_col()
            .overflow_hidden()
            .border_1()
            .border_color(t.border)
            .bg(t.card)
            .focus_visible(move |style| style.border_color(ring))
            .map(|panel| match self.shape {
                Shape::Large => panel.inset_0().right(px(self.right_inset)),
                Shape::Usual | Shape::Small => {
                    let side =
                        if settings(cx).player_left { panel.left_4() } else { panel.right(px(16. + self.right_inset)) };
                    side.bottom_4().w(px(width.min(available))).rounded(px(10.)).shadow_lg()
                }
            })
            .child(self.header(self.shape != Shape::Large && width < available, cx))
            .child(self.screen(cx))
            .child(self.controls(cx))
            .into_any_element()
    }
}

fn caption_at(lines: &[Line], time: f64) -> Option<String> {
    lines
        .iter()
        .find(|line| line.start <= time && time < line.end)
        .map(|line| line.text.trim().to_owned())
        .filter(|text| !text.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_caption_shows_only_while_it_is_said() {
        let lines = [
            Line { start: 1., end: 2., text: " 第一句 ".into() },
            Line { start: 2., end: 3., text: "第二句".into() },
            Line { start: 5., end: 6., text: " ".into() },
        ];
        let at = |time| caption_at(&lines, time);
        assert_eq!((at(0.5), at(1.), at(2.)), (None, Some("第一句".into()), Some("第二句".into())));
        assert_eq!((at(4.), at(5.5)), (None, None));
    }
}
