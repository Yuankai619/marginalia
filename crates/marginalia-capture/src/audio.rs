//! Core Audio mic and WASAPI input. On Windows opening an input stream on a render
//! endpoint selects AUDCLNT_STREAMFLAGS_LOOPBACK in CPAL.

use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use cpal::{
    FromSample, SampleFormat, SizedSample,
    traits::{DeviceTrait as _, HostTrait as _, StreamTrait as _},
};

use crate::{
    Bus, RATE,
    inputs::MIC,
    timing::{Fault, fault, retry_open},
};

pub struct Device {
    bus: Arc<Bus>,
    source: usize,
    stream: Option<cpal::Stream>,
    opened: bool,
    reopen: Arc<AtomicBool>,
    next: Instant,
}

impl Device {
    pub fn open(bus: &Arc<Bus>, source: usize) -> Self {
        let mut device = Self {
            bus: bus.clone(),
            source,
            stream: None,
            opened: false,
            reopen: Arc::new(AtomicBool::new(true)),
            next: Instant::now(),
        };
        device.poll();
        device
    }

    /// Never tear down a stream on its own callback thread. A fresh default
    /// endpoint can have a different sample rate, format and channel count.
    pub fn poll(&mut self) {
        if Instant::now() < self.next || !self.reopen.swap(false, Ordering::AcqRel) {
            return;
        }
        self.stream = None;
        self.next = Instant::now() + Duration::from_secs(1);
        match stream(&self.bus, self.source, &self.reopen) {
            Ok(stream) => {
                self.opened = true;
                self.stream = Some(stream);
            }
            Err(error) => {
                self.bus.lost(self.source);
                if retry_open(self.opened, error.kind()) {
                    self.reopen.store(true, Ordering::Release);
                }
            }
        }
    }
}

fn stream(bus: &Arc<Bus>, source: usize, reopen: &Arc<AtomicBool>) -> Result<cpal::Stream, cpal::Error> {
    let host = cpal::default_host();
    let (device, config) = if source == MIC {
        let device = host.default_input_device().ok_or(cpal::ErrorKind::DeviceNotAvailable)?;
        let config = device.default_input_config()?;
        (device, config)
    } else {
        let device = host.default_output_device().ok_or(cpal::ErrorKind::DeviceNotAvailable)?;
        let config = device.default_output_config()?;
        (device, config)
    };
    let stream = match config.sample_format() {
        SampleFormat::F32 => build::<f32>(&device, config.config(), bus, source, reopen),
        SampleFormat::I16 => build::<i16>(&device, config.config(), bus, source, reopen),
        SampleFormat::U16 => build::<u16>(&device, config.config(), bus, source, reopen),
        SampleFormat::I32 => build::<i32>(&device, config.config(), bus, source, reopen),
        _ => return Err(cpal::ErrorKind::UnsupportedConfig.into()),
    }?;
    stream.play()?;
    Ok(stream)
}

fn build<T: SizedSample>(
    device: &cpal::Device,
    config: cpal::StreamConfig,
    bus: &Arc<Bus>,
    source: usize,
    reopen: &Arc<AtomicBool>,
) -> Result<cpal::Stream, cpal::Error>
where
    f32: FromSample<T>,
{
    let reopen = reopen.clone();
    let (feed, errors) = (bus.clone(), bus.clone());
    let channels = usize::from(config.channels);
    let rate = config.sample_rate as usize;
    let mut phase = 0;
    let mut last = 0.;
    let mut mono = Vec::new();
    device.build_input_stream(
        config,
        move |data: &[T], _| {
            mono.clear();
            for frame in data.chunks_exact(channels) {
                let value = frame.iter().map(|s| f32::from_sample_(*s)).sum::<f32>() / channels as f32;
                while phase < RATE {
                    mono.push(last + (value - last) * phase as f32 / RATE as f32);
                    phase += rate;
                }
                phase -= RATE;
                last = value;
            }
            feed.samples(source, mono.iter().copied());
        },
        move |error| match fault(error.kind()) {
            Fault::Continue => {}
            Fault::Glitch => errors.glitch(),
            Fault::Stop => errors.lost(source),
            Fault::Reopen => {
                errors.lost(source);
                reopen.store(true, Ordering::Release);
            }
        },
        None,
    )
}
