//! ScreenCaptureKit supplies the picture and shared audio. Keep the Core Audio
//! microphone independent so this also works on macOS 14.

use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::Duration,
};

use anyhow::Result;
use screencapturekit::{cv::CVPixelBufferLockFlags, prelude::*};

use crate::{
    Bus, HEIGHT, Source, WIDTH, audio,
    inputs::{MIC, SYSTEM},
};

pub fn sources() -> Result<Vec<Source>> {
    let content = SCShareableContent::get().map_err(|_| anyhow::anyhow!("cannot list shareable content"))?;
    let mut result = Vec::new();
    for (n, display) in content.displays().iter().enumerate() {
        result.push(Source {
            title: format!("螢幕 {}　{} × {}", n + 1, display.width(), display.height()),
            window: false,
            id: display.display_id() as usize,
        });
    }
    for window in content.windows() {
        if window.is_on_screen()
            && let Some(title) = window.title().filter(|t| !t.is_empty())
        {
            result.push(Source { title, window: true, id: window.window_id() as usize });
        }
    }
    Ok(result)
}

struct Output(Arc<Bus>);

impl SCStreamDelegateTrait for Output {
    fn did_stop_with_error(&self, _: SCError) {
        self.0.screen_lost();
        self.0.lost(SYSTEM);
    }
}

impl SCStreamOutputTrait for Output {
    fn did_output_sample_buffer(&self, sample: CMSampleBuffer, kind: SCStreamOutputType) {
        match kind {
            SCStreamOutputType::Screen => {
                if let Some(pixel) = sample.pixel_buffer()
                    && let Ok(guard) = pixel.lock(CVPixelBufferLockFlags::READ_ONLY)
                    // The buffer is locked for the entire copy and configured as packed BGRA.
                    && let Some(bytes) = unsafe { guard.as_slice() }
                {
                    self.0.picture(bytes, guard.width(), guard.height(), guard.bytes_per_row());
                }
            }
            SCStreamOutputType::Audio => {
                if let Ok(list) = sample.audio_buffer_list()
                    && let Some(mono) = list.get(0)
                {
                    self.0.samples(SYSTEM, mono.data().as_chunks::<4>().0.iter().copied().map(f32::from_ne_bytes));
                }
            }
            _ => {}
        }
    }
}

fn capture(item: Source, bus: &Arc<Bus>) -> Option<SCStream> {
    let content = SCShareableContent::get().ok()?;
    let filter = SCContentFilter::create();
    let filter = if item.window {
        filter.with_window(content.windows().iter().find(|w| w.window_id() as usize == item.id)?)
    } else {
        filter
            .with_display(content.displays().iter().find(|d| d.display_id() as usize == item.id)?)
            .with_excluding_windows(&[])
    }
    .build()
    .ok()?;
    let config = SCStreamConfiguration::new()
        .with_width(WIDTH as u32)
        .with_height(HEIGHT as u32)
        .with_pixel_format(PixelFormat::BGRA)
        .with_minimum_frame_interval(&CMTime::new(1, 10))
        .with_captures_audio(true)
        .with_sample_rate(48000)
        .with_channel_count(1)
        .with_excludes_current_process_audio(true);
    let mut stream = SCStream::new_with_delegate(&filter, &config, Output(bus.clone())).ok()?;
    stream.add_output_handler(Output(bus.clone()), SCStreamOutputType::Screen).ok()?;
    if stream.add_output_handler(Output(bus.clone()), SCStreamOutputType::Audio).is_err() {
        bus.lost(SYSTEM);
    }
    stream.start_capture().ok()?;
    Some(stream)
}

pub fn listen(source: Option<Source>, bus: Arc<Bus>, stop: Arc<AtomicBool>) {
    let _mic = audio::open(&bus, MIC);
    let screen = source.and_then(|item| {
        let stream = capture(item, &bus);
        if stream.is_none() {
            bus.screen_lost();
            bus.lost(SYSTEM);
        }
        stream
    });
    while !stop.load(Ordering::Acquire) {
        thread::sleep(Duration::from_millis(50));
    }
    if let Some(stream) = screen {
        let _ = stream.stop_capture();
    }
}
