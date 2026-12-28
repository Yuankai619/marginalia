//! Windows Graphics Capture. Keep WASAPI running when the selected window closes.

use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::Duration,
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

#[derive(Default)]
struct Latest {
    pixels: Vec<u8>,
    size: Option<(usize, usize, usize)>,
    closed: bool,
}

struct Screen(Arc<Mutex<Latest>>);

impl GraphicsCaptureApiHandler for Screen {
    type Flags = Arc<Mutex<Latest>>;
    type Error = Box<dyn std::error::Error + Send + Sync>;

    fn new(ctx: Context<Self::Flags>) -> Result<Self, Self::Error> {
        Ok(Self(ctx.flags))
    }

    fn on_frame_arrived(&mut self, frame: &mut Frame, _: InternalCaptureControl) -> Result<(), Self::Error> {
        let mut buf = frame.buffer()?;
        let (w, h, stride) = (buf.width(), buf.height(), buf.row_pitch());
        // The last event of a slide animation may be followed by minutes of silence.
        // Coalesce changes before resizing, never discard the last event.
        let mut latest = self.0.lock().unwrap();
        latest.pixels.clear();
        latest.pixels.extend_from_slice(buf.as_raw_buffer());
        latest.size = Some((w as usize, h as usize, stride as usize));
        Ok(())
    }

    fn on_closed(&mut self) -> Result<(), Self::Error> {
        self.0.lock().unwrap().closed = true;
        Ok(())
    }
}

pub fn listen(source: Option<Source>, bus: Arc<Bus>, stop: Arc<AtomicBool>) {
    let mut mic = audio::Device::open(&bus, MIC);
    let mut system = source.as_ref().map(|_| audio::Device::open(&bus, SYSTEM));
    let latest = Arc::new(Mutex::new(Latest::default()));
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
                    latest.clone(),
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
        mic.poll();
        if let Some(system) = &mut system {
            system.poll();
        }
        if let Some(capture) = &screen {
            let mut frame = latest.lock().unwrap();
            if frame.closed || capture.is_finished() {
                drop(frame);
                bus.screen_lost();
                screen = None;
            } else if let Some((w, h, stride)) = frame.size.take() {
                bus.picture(&frame.pixels, w, h, stride);
            }
        }
        thread::sleep(Duration::from_millis(80));
    }
    if let Some(screen) = screen {
        let _ = screen.stop();
    }
}
