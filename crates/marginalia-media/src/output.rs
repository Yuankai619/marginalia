//! The sound card. What it has played is the clock that the picture follows.

use std::{
    collections::VecDeque,
    sync::{Arc, Condvar, Mutex, MutexGuard, mpsc},
    thread,
};

use cpal::{
    ErrorKind, FromSample, OutputCallbackInfo, SampleFormat, SizedSample,
    traits::{DeviceTrait as _, HostTrait as _, StreamTrait as _},
};

/// Sound decoded ahead, in seconds.
const AHEAD: usize = 1;

/// Stereo samples on their way to the sound card.
#[derive(Default)]
pub(crate) struct Feed {
    samples: VecDeque<f32>,
    /// Which run the samples belong to; a decoder of an earlier run may still be finishing.
    run: u64,
    pub playing: bool,
    /// No more samples will come.
    pub complete: bool,
    /// Stereo frames handed to the sound card in this run.
    pub played: u64,
    /// Seconds until what was handed over last is heard.
    pub latency: f64,
    pub volume: f32,
    /// The sound card went away.
    pub lost: bool,
}

impl Feed {
    pub fn buffered(&self) -> bool {
        self.complete || !self.samples.is_empty()
    }

    pub fn exhausted(&self) -> bool {
        self.complete && self.samples.is_empty()
    }

    fn full(&self, rate: u32) -> bool {
        self.samples.len() > rate as usize * 2 * AHEAD
    }

    fn fill<T: SizedSample + FromSample<f32>>(&mut self, out: &mut [T], channels: usize) {
        for frame in out.chunks_mut(channels) {
            let pair = match (self.playing && self.samples.len() >= 2).then(|| self.samples.drain(..2)) {
                Some(mut pair) => {
                    self.played += 1;
                    [pair.next().unwrap_or(0.), pair.next().unwrap_or(0.)]
                }
                None => [0., 0.],
            }
            .map(|sample| sample * self.volume);
            for (channel, out) in frame.iter_mut().enumerate() {
                *out = T::from_sample(match (channels, channel) {
                    (1, _) => (pair[0] + pair[1]) / 2.,
                    (_, 0 | 1) => pair[channel],
                    _ => 0.,
                });
            }
        }
    }
}

pub(crate) struct Shared {
    feed: Mutex<Feed>,
    room: Condvar,
}

impl Shared {
    pub fn feed(&self) -> MutexGuard<'_, Feed> {
        self.feed.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Drops what is buffered and gets ready for the samples of `run`.
    pub fn restart(&self, run: u64) {
        let mut feed = self.feed();
        let (volume, lost, latency) = (feed.volume, feed.lost, feed.latency);
        *feed = Feed { run, volume, lost, latency, ..Feed::default() };
        self.room.notify_all();
    }

    /// Waits for room, then queues. `false` when the samples are no longer wanted.
    pub fn push(&self, run: u64, samples: &[f32], rate: u32) -> bool {
        let mut feed = self.feed();
        while feed.run == run && feed.full(rate) {
            feed = self.room.wait(feed).unwrap_or_else(|poisoned| poisoned.into_inner());
        }
        if feed.run == run {
            feed.samples.extend(samples);
        }
        feed.run == run
    }

    pub fn complete(&self, run: u64) {
        let mut feed = self.feed();
        if feed.run == run {
            feed.complete = true;
        }
    }
}

/// The default sound card, open for as long as this lives.
pub struct Output {
    pub(crate) shared: Arc<Shared>,
    pub(crate) rate: u32,
    /// Dropping it ends the thread that holds the stream: streams cannot be sent between threads everywhere.
    _open: mpsc::Sender<()>,
}

impl Output {
    /// `None` when there is no usable sound card. Blocks while it opens.
    pub fn open() -> Option<Self> {
        let shared =
            Arc::new(Shared { feed: Mutex::new(Feed { volume: 1., ..Feed::default() }), room: Condvar::new() });
        let (open, closed) = mpsc::channel::<()>();
        let (report, opened) = mpsc::channel();
        let feed = shared.clone();
        thread::Builder::new()
            .name("sound".into())
            .spawn(move || match stream(&feed) {
                Ok((stream, rate)) => {
                    let _ = report.send(rate);
                    let _ = closed.recv();
                    drop(stream);
                }
                Err(error) => log::warn!("no sound: {error}"),
            })
            .ok()?;
        let rate = opened.recv().ok()?;
        Some(Self { shared, rate, _open: open })
    }
}

#[cfg(test)]
impl Output {
    /// A sound card that takes nothing.
    pub(crate) fn silent(rate: u32) -> Self {
        let shared = Arc::new(Shared { feed: Mutex::default(), room: Condvar::new() });
        Self { shared, rate, _open: mpsc::channel().0 }
    }
}

#[cfg(test)]
impl Shared {
    pub fn full(&self, rate: u32) -> bool {
        self.feed().full(rate)
    }
}

fn stream(shared: &Arc<Shared>) -> Result<(cpal::Stream, u32), cpal::Error> {
    let device = cpal::default_host().default_output_device().ok_or(ErrorKind::DeviceNotAvailable)?;
    let config = device.default_output_config()?;
    let rate = config.sample_rate();
    let stream = match config.sample_format() {
        SampleFormat::F32 => build::<f32>(&device, config.config(), shared)?,
        SampleFormat::I16 => build::<i16>(&device, config.config(), shared)?,
        SampleFormat::U16 => build::<u16>(&device, config.config(), shared)?,
        SampleFormat::I32 => build::<i32>(&device, config.config(), shared)?,
        _ => return Err(ErrorKind::UnsupportedConfig.into()),
    };
    stream.play()?;
    Ok((stream, rate))
}

fn build<T: SizedSample + FromSample<f32>>(
    device: &cpal::Device,
    config: cpal::StreamConfig,
    shared: &Arc<Shared>,
) -> Result<cpal::Stream, cpal::Error> {
    let channels = usize::from(config.channels);
    let (samples, state) = (shared.clone(), shared.clone());
    device.build_output_stream(
        config,
        move |out: &mut [T], info: &OutputCallbackInfo| {
            let times = info.timestamp();
            let mut feed = samples.feed();
            feed.latency = times.playback.saturating_duration_since(times.callback).as_secs_f64().min(0.5);
            feed.fill(out, channels);
            drop(feed);
            samples.room.notify_all();
        },
        move |error| match error.kind() {
            ErrorKind::DeviceChanged | ErrorKind::Xrun | ErrorKind::RealtimeDenied => {
                log::debug!("sound: {error}")
            }
            _ => {
                log::warn!("sound stopped: {error}");
                state.feed().lost = true;
            }
        },
        None,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plays_only_while_playing_and_counts_what_it_played() {
        let mut feed = Feed { samples: [0.5, -0.5, 1., 0.].into(), volume: 0.5, ..Feed::default() };
        let mut out = [9f32; 4];
        feed.fill(&mut out, 2);
        assert_eq!((out, feed.played), ([0.; 4], 0));
        feed.playing = true;
        feed.fill(&mut out, 2);
        assert_eq!((out, feed.played), ([0.25, -0.25, 0.5, 0.], 2));
        // Running dry is silence, not progress.
        feed.fill(&mut out, 2);
        assert_eq!((out, feed.played), ([0.; 4], 2));
    }

    #[test]
    fn mixes_down_to_one_channel_and_leaves_extra_ones_silent() {
        let feed = || Feed { samples: [1., 0.].into(), playing: true, volume: 1., ..Feed::default() };
        let mut mono = [0f32; 1];
        feed().fill(&mut mono, 1);
        assert_eq!(mono, [0.5]);
        let mut four = [9f32; 4];
        feed().fill(&mut four, 4);
        assert_eq!(four, [1., 0., 0., 0.]);
    }
}
