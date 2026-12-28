//! Decisions that must be the same on all capture backends.
use crate::End;
use std::time::{Duration, Instant};

pub const PERIOD: Duration = Duration::from_millis(100);

#[cfg(any(test, windows, target_os = "macos"))]
#[derive(Debug, PartialEq)]
pub enum Fault {
    Continue,
    Glitch,
    Reopen,
    Stop,
}

#[cfg(any(test, windows, target_os = "macos"))]
pub fn fault(kind: cpal::ErrorKind) -> Fault {
    use cpal::ErrorKind::*;
    match kind {
        DeviceChanged | RealtimeDenied => Fault::Continue,
        Xrun => Fault::Glitch,
        StreamInvalidated | DeviceNotAvailable | DeviceBusy | HostUnavailable | BackendError => Fault::Reopen,
        _ => Fault::Stop,
    }
}

#[cfg(any(test, windows, target_os = "macos"))]
pub fn retry_open(opened: bool, kind: cpal::ErrorKind) -> bool {
    // During a device switch even the supported sample formats can change twice.
    opened || fault(kind) == Fault::Reopen
}

#[derive(Default)]
pub struct Loss(Option<Instant>);

impl Loss {
    pub fn expired(&mut self, live: bool, now: Instant) -> bool {
        if live {
            self.0 = None;
            return false;
        }
        now.duration_since(*self.0.get_or_insert(now)) >= Duration::from_secs(5)
    }
}

#[derive(Clone, Copy, Default)]
pub struct Timeline {
    pub recorded: Duration,
    pub missing: Duration,
}

impl Timeline {
    // Instant can pause during suspend. Wall time catches that case, while Instant
    // still works if the time of day moves backwards.
    pub fn written(&mut self, wall: Duration, monotonic: Duration) {
        self.recorded += PERIOD;
        let gap = wall.max(monotonic).saturating_sub(PERIOD);
        if gap >= Duration::from_secs(1) {
            self.missing += gap;
        }
    }
}

pub struct Watch {
    last: Instant,
    polled: Instant,
    ticks: u32,
    stopping: Option<Instant>,
    disk: Option<Instant>,
}

impl Watch {
    pub fn new(now: Instant) -> Self {
        Self { last: now, polled: now, ticks: 0, stopping: None, disk: None }
    }

    pub fn timeout(&mut self, now: Instant, ticks: u32, stopping: bool, disk_wait: Option<Instant>) -> Option<End> {
        // A suspended watchdog has no evidence that FFmpeg hung while it slept.
        if now.duration_since(self.polled) > Duration::from_secs(1) {
            self.last = now;
            self.stopping = None;
            self.disk = None;
        }
        self.polled = now;
        // FFmpeg cannot make progress while its output is blocked on storage.
        if let Some(since) = disk_wait {
            let observed = *self.disk.get_or_insert(now);
            let wait = now.duration_since(since.max(observed));
            return (wait >= Duration::from_secs(30)).then_some(End::DiskTimeout);
        }
        if self.disk.take().is_some() {
            self.last = now;
            self.stopping = None;
        }
        if self.ticks != ticks {
            self.ticks = ticks;
            self.last = now;
        }
        let stuck = now.duration_since(self.last) >= Duration::from_secs(8)
            || (stopping && now.duration_since(*self.stopping.get_or_insert(now)) >= Duration::from_secs(5));
        stuck.then_some(End::EncoderTimeout)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cpal::ErrorKind::*;

    #[test]
    fn overload_and_route_changes_do_not_end_a_stream() {
        assert_eq!(fault(Xrun), Fault::Glitch);
        assert_eq!(fault(DeviceChanged), Fault::Continue);
        assert_eq!(fault(RealtimeDenied), Fault::Continue);
        for kind in [StreamInvalidated, DeviceNotAvailable, DeviceBusy, HostUnavailable] {
            assert_eq!(fault(kind), Fault::Reopen);
        }
        assert_eq!(fault(PermissionDenied), Fault::Stop);
    }

    #[test]
    fn a_device_that_worked_can_return_with_a_different_format() {
        assert!(!retry_open(false, UnsupportedConfig));
        assert!(!retry_open(false, PermissionDenied));
        assert!(retry_open(false, DeviceNotAvailable));
        for error in [UnsupportedConfig, PermissionDenied, DeviceNotAvailable, BackendError] {
            assert!(retry_open(true, error));
        }
    }

    #[test]
    fn a_full_storage_queue_has_its_own_deadline_and_recovers() {
        let start = Instant::now();
        let mut watch = Watch::new(start);
        let mut poll = |n, full: bool| watch.timeout(start + Duration::from_secs(n), 0, false, full.then_some(start));
        for n in 0..30 {
            assert_eq!(poll(n, true), None);
        }
        assert_eq!(poll(30, false), None, "a freed queue gives the encoder time to resume");
        for n in 31..38 {
            assert_eq!(poll(n, false), None);
        }
        assert_eq!(poll(38, false), Some(crate::End::EncoderTimeout));
        let mut watch = Watch::new(start);
        // The queue can fill again between two polls. Give each blocked send its own deadline.
        let next = start + Duration::from_secs(20);
        for n in 0..50 {
            let blocked = if n < 20 { start } else { next };
            assert_eq!(watch.timeout(start + Duration::from_secs(n), 0, true, Some(blocked)), None);
        }
        assert_eq!(watch.timeout(start + Duration::from_secs(50), 0, true, Some(next)), Some(End::DiskTimeout));
    }

    #[test]
    fn recovery_resets_the_grace_period_for_all_sources() {
        let mut loss = Loss::default();
        let start = Instant::now();
        let unavailable = |loss: &mut Loss, n| loss.expired(false, start + Duration::from_secs(n));
        assert!(!unavailable(&mut loss, 0));
        assert!(!unavailable(&mut loss, 4));
        assert!(!loss.expired(true, start + Duration::from_secs(5)));
        assert!(!unavailable(&mut loss, 6));
        assert!(!unavailable(&mut loss, 10));
        assert!(unavailable(&mut loss, 11));
    }

    #[test]
    fn sleep_is_missing_time_not_recorded_time() {
        let mut timeline = Timeline::default();
        timeline.written(PERIOD, PERIOD);
        timeline.written(Duration::from_millis(12_100), PERIOD);
        timeline.written(PERIOD, Duration::from_millis(3_100));
        timeline.written(PERIOD, PERIOD);
        assert_eq!(timeline.recorded, PERIOD * 4);
        assert_eq!(timeline.missing, Duration::from_secs(15));
    }

    #[test]
    fn both_running_and_flushing_encoders_have_deadlines() {
        let start = Instant::now();
        let mut watch = Watch::new(start);
        let mut poll = |n| watch.timeout(start + Duration::from_secs(n), 1, false, None);
        assert_eq!(poll(7), None);
        assert_eq!(poll(8), None);
        assert_eq!(poll(20), None);
        for n in 21..28 {
            assert_eq!(poll(n), None);
        }
        assert_eq!(poll(28), Some(End::EncoderTimeout));
        let mut watch = Watch::new(start);
        assert_eq!(watch.timeout(start, 100, true, None), None);
        for n in 1..5 {
            assert_eq!(watch.timeout(start + Duration::from_secs(n), 101, true, None), None);
        }
        assert_eq!(watch.timeout(start + Duration::from_secs(5), 101, true, None), Some(End::EncoderTimeout));
    }
}
