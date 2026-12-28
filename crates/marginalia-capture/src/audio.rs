//! Core Audio mic and WASAPI input. On Windows opening an input stream on a render
//! endpoint selects AUDCLNT_STREAMFLAGS_LOOPBACK in CPAL.

use std::sync::Arc;

use cpal::{
    FromSample, SampleFormat, SizedSample,
    traits::{DeviceTrait as _, HostTrait as _, StreamTrait as _},
};

use crate::{Bus, RATE, inputs::MIC};

pub fn open(bus: &Arc<Bus>, source: usize) -> Option<cpal::Stream> {
    let stream = stream(bus, source);
    if stream.is_none() {
        bus.lost(source);
    }
    stream
}

fn stream(bus: &Arc<Bus>, source: usize) -> Option<cpal::Stream> {
    let host = cpal::default_host();
    let (device, config) = if source == MIC {
        let device = host.default_input_device()?;
        let config = device.default_input_config().ok()?;
        (device, config)
    } else {
        let device = host.default_output_device()?;
        let config = device.default_output_config().ok()?;
        (device, config)
    };
    let stream = match config.sample_format() {
        SampleFormat::F32 => build::<f32>(&device, config.config(), bus, source),
        SampleFormat::I16 => build::<i16>(&device, config.config(), bus, source),
        SampleFormat::U16 => build::<u16>(&device, config.config(), bus, source),
        SampleFormat::I32 => build::<i32>(&device, config.config(), bus, source),
        _ => return None,
    }
    .ok()?;
    stream.play().ok()?;
    Some(stream)
}

fn build<T: SizedSample>(
    device: &cpal::Device,
    config: cpal::StreamConfig,
    bus: &Arc<Bus>,
    source: usize,
) -> Result<cpal::Stream, cpal::Error>
where
    f32: FromSample<T>,
{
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
        move |_| errors.lost(source),
        None,
    )
}
