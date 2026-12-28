//! Device callbacks may run at different rates. Cap the audio backlog, keep only the newest
//! picture, and let the mux clock replace a lost input with silence or a black frame.

use std::{
    collections::VecDeque,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use crate::{HEIGHT, SAMPLES, WIDTH};

pub(crate) const MIC: usize = 0;
pub(crate) const SYSTEM: usize = 1;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum State {
    #[default]
    Waiting,
    Live,
    Lost,
}

#[derive(Clone, Copy, Default)]
pub struct Levels {
    pub mic: State,
    pub system: State,
    pub screen: State,
    pub mic_peak: f32,
    pub system_peak: f32,
    pub system_heard: bool,
}

#[derive(Default)]
struct Audio {
    state: State,
    samples: VecDeque<f32>,
    peak: f32,
    heard: bool,
    last: Option<Instant>,
}

impl Audio {
    fn meter(&mut self) -> f32 {
        let fresh = self.last.is_some_and(|at| at.elapsed() < Duration::from_millis(500));
        if fresh && self.state == State::Live { std::mem::take(&mut self.peak) } else { 0. }
    }
}

#[derive(Default)]
struct Video {
    state: State,
    frame: Option<Arc<[u8]>>,
}

#[derive(Default)]
pub(crate) struct Bus {
    audio: Mutex<[Audio; 2]>,
    video: Mutex<Video>,
    dropped: AtomicBool,
}

impl Bus {
    pub fn samples(&self, source: usize, values: impl Iterator<Item = f32>) {
        let mut tracks = self.audio.lock().unwrap();
        let track = &mut tracks[source];
        track.state = State::Live;
        track.last = Some(Instant::now());
        for sample in values {
            track.samples.push_back(sample);
            track.peak = track.peak.max(sample.abs().min(1.));
        }
        track.heard |= track.peak >= 0.003;
        let overflow = track.samples.len().saturating_sub(3 * SAMPLES);
        if overflow > 0 {
            track.samples.drain(..overflow);
            self.glitch();
        }
    }

    pub fn glitch(&self) {
        self.dropped.store(true, Ordering::Relaxed);
    }

    pub fn dropped(&self) -> bool {
        self.dropped.load(Ordering::Relaxed)
    }

    pub fn lost(&self, source: usize) {
        let mut tracks = self.audio.lock().unwrap();
        // Never play the previous device's backlog after the route has changed.
        tracks[source] = Audio { state: State::Lost, ..Audio::default() };
    }

    pub fn screen_lost(&self) {
        *self.video.lock().unwrap() = Video { state: State::Lost, frame: None };
    }

    pub fn picture(&self, pixels: &[u8], width: usize, height: usize, stride: usize) {
        if width == 0 || height == 0 || stride < width * 4 || pixels.len() < stride * height {
            return;
        }
        let mut frame = vec![0; WIDTH * HEIGHT * 4];
        let w = WIDTH.min(HEIGHT * width / height).max(1);
        let h = HEIGHT.min(WIDTH * height / width).max(1);
        let left = (WIDTH - w) / 2;
        let top = (HEIGHT - h) / 2;
        for y in 0..h {
            let from = y * height / h * stride;
            let to = ((y + top) * WIDTH + left) * 4;
            let row = &mut frame[to..to + w * 4];
            if w == width {
                row.copy_from_slice(&pixels[from..from + w * 4]);
            } else {
                for (x, pixel) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                    let i = from + x * width / w * 4;
                    pixel.copy_from_slice(&pixels[i..i + 4]);
                }
            }
        }
        *self.video.lock().unwrap() = Video { state: State::Live, frame: Some(frame.into()) };
    }

    pub fn frame(&self) -> Option<Arc<[u8]>> {
        self.video.lock().unwrap().frame.clone()
    }

    pub fn levels(&self) -> Levels {
        let mut tracks = self.audio.lock().unwrap();
        Levels {
            mic: tracks[MIC].state,
            system: tracks[SYSTEM].state,
            mic_peak: tracks[MIC].meter(),
            system_peak: tracks[SYSTEM].meter(),
            system_heard: tracks[SYSTEM].heard,
            screen: self.video.lock().unwrap().state,
        }
    }

    pub fn source_lost(&self) -> bool {
        self.audio.lock().unwrap().iter().any(|a| a.state == State::Lost)
            || self.video.lock().unwrap().state == State::Lost
    }

    pub fn any_live(&self) -> bool {
        self.audio.lock().unwrap().iter().any(|a| a.state == State::Live)
            || self.video.lock().unwrap().state == State::Live
    }

    pub fn reset(&self) {
        let mut tracks = self.audio.lock().unwrap();
        for track in tracks.iter_mut() {
            track.samples.clear();
        }
        self.dropped.store(false, Ordering::Relaxed);
    }

    pub fn mix(&self) -> Vec<u8> {
        let mut tracks = self.audio.lock().unwrap();
        let mut pcm = Vec::with_capacity(SAMPLES * 2);
        for _ in 0..SAMPLES {
            let sum: f32 = tracks.iter_mut().filter_map(|a| a.samples.pop_front()).sum();
            // Leave normal speech alone, round peaks when both people talk at once.
            let level =
                if sum.abs() < 0.75 { sum } else { sum.signum() * (1. - 0.25 / (1. + (sum.abs() - 0.75) * 4.)) };
            pcm.extend(((level * i16::MAX as f32) as i16).to_le_bytes());
        }
        pcm
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_drops_after_start_are_reported() {
        let bus = Bus::default();
        bus.samples(MIC, std::iter::repeat_n(0.4, 5 * SAMPLES));
        bus.reset();
        assert!(!bus.dropped());
        bus.samples(MIC, std::iter::repeat_n(0.3, 4 * SAMPLES));
        assert!(bus.dropped());
        assert!(bus.any_live());
    }

    #[test]
    fn changing_outputs_clears_only_the_old_monitor_and_keeps_the_clock() {
        let bus = Bus::default();
        bus.samples(SYSTEM, std::iter::repeat_n(0.5, 2 * SAMPLES));
        bus.samples(MIC, std::iter::repeat_n(0.25, SAMPLES));
        bus.lost(SYSTEM);
        let mic = bus.mix();
        assert_eq!(mic.len(), SAMPLES * 2);
        assert!(mic.as_chunks::<2>().0.iter().all(|&s| i16::from_le_bytes(s) == 8191));
        assert_eq!(bus.mix(), vec![0; SAMPLES * 2]);
        bus.samples(SYSTEM, std::iter::repeat_n(0.125, SAMPLES));
        assert_eq!(bus.levels().system_peak, 0.125);
        assert!(bus.mix().as_chunks::<2>().0.iter().all(|&s| i16::from_le_bytes(s) == 4095));
    }

    #[test]
    fn preview_is_excluded_and_sources_fail_independently() {
        let bus = Bus::default();
        bus.samples(MIC, std::iter::repeat_n(0.4, 100 * SAMPLES));
        assert_eq!(bus.audio.lock().unwrap()[0].samples.len(), 3 * SAMPLES);
        bus.reset();
        assert!(bus.mix().iter().all(|&b| b == 0));
        bus.samples(SYSTEM, std::iter::repeat_n(0.5, SAMPLES));
        assert!(!bus.source_lost());
        bus.lost(MIC);
        assert!(bus.source_lost());
        assert!(bus.any_live());
        assert!(bus.mix().as_chunks::<2>().0.iter().all(|v| i16::from_le_bytes([v[0], v[1]]) > 16000));
        bus.picture(&[255; 16], 2, 2, 8);
        bus.lost(SYSTEM);
        assert!(bus.any_live());
        bus.screen_lost();
        assert!(!bus.any_live());
        assert!(bus.frame().is_none());
    }
}
