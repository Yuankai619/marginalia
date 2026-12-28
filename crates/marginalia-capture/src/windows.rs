//! Windows Graphics Capture. Keep WASAPI running when the selected window closes.

use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use anyhow::Result;
use windows_capture::{
    capture::{Context, GraphicsCaptureApiHandler},
    frame::Frame,
    graphics_capture_api::InternalCaptureControl,
    monitor::Monitor,
    settings::{
        ColorFormat, CursorCaptureSettings, DirtyRegionSettings, DrawBorderSettings, MinimumUpdateIntervalSettings,
        SecondaryWindowSettings, Settings,
    },
    window::Window,
};

use crate::{
    Bus, Source, audio,
    inputs::{MIC, SYSTEM},
};

pub fn sources() -> Result<Vec<Source>> {
    let mut result = Vec::new();
    for (n, monitor) in Monitor::enumerate()?.into_iter().enumerate() {
        result.push(Source {
            title: format!("螢幕 {}　{}", n + 1, monitor.name().unwrap_or_default()),
            window: false,
            id: monitor.as_raw_hmonitor() as usize,
        });
    }
    for window in Window::enumerate()? {
        if let Ok(title) = window.title()
            && !title.is_empty()
        {
            result.push(Source { title, window: true, id: window.as_raw_hwnd() as usize });
        }
    }
    Ok(result)
}

struct Screen {
    bus: Arc<Bus>,
    last: Option<Instant>,
}

impl GraphicsCaptureApiHandler for Screen {
    type Flags = Arc<Bus>;
    type Error = Box<dyn std::error::Error + Send + Sync>;

    fn new(ctx: Context<Self::Flags>) -> Result<Self, Self::Error> {
        Ok(Self { bus: ctx.flags, last: None })
    }

    fn on_frame_arrived(&mut self, frame: &mut Frame, _: InternalCaptureControl) -> Result<(), Self::Error> {
        if self.last.is_some_and(|t| t.elapsed() < Duration::from_millis(80)) {
            return Ok(());
        }
        self.last = Some(Instant::now());
        let mut buf = frame.buffer()?;
        let (w, h, stride) = (buf.width(), buf.height(), buf.row_pitch());
        self.bus.picture(buf.as_raw_buffer(), w as usize, h as usize, stride as usize);
        Ok(())
    }

    fn on_closed(&mut self) -> Result<(), Self::Error> {
        self.bus.screen_lost();
        Ok(())
    }
}

pub fn listen(source: Option<Source>, bus: Arc<Bus>, stop: Arc<AtomicBool>) {
    let _mic = audio::open(&bus, MIC);
    let _system = source.as_ref().and_then(|_| audio::open(&bus, SYSTEM));
    let mut screen = source.and_then(|item| {
        macro_rules! start {
            ($item:expr) => {
                Screen::start_free_threaded(Settings::new(
                    $item,
                    CursorCaptureSettings::Default,
                    DrawBorderSettings::Default,
                    SecondaryWindowSettings::Default,
                    MinimumUpdateIntervalSettings::Default,
                    DirtyRegionSettings::Default,
                    ColorFormat::Bgra8,
                    bus.clone(),
                ))
            };
        }
        let capture = if item.window {
            start!(Window::from_raw_hwnd(item.id as *mut _))
        } else {
            start!(Monitor::from_raw_hmonitor(item.id as *mut _))
        };
        if capture.is_err() {
            bus.screen_lost();
        }
        capture.ok()
    });
    while !stop.load(Ordering::Acquire) {
        if screen.as_ref().is_some_and(|s| s.is_finished()) {
            bus.screen_lost();
            screen = None;
        }
        thread::sleep(Duration::from_millis(50));
    }
    if let Some(screen) = screen {
        let _ = screen.stop();
    }
}
