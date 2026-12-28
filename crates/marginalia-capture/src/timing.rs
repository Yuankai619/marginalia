//! Decisions that must be the same on all capture backends.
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
}

impl Watch {
    pub fn new(now: Instant) -> Self {
        Self { last: now, polled: now, ticks: 0, stopping: None }
    }

    pub fn expired(&mut self, now: Instant, ticks: u32, stopping: bool) -> bool {
        // A suspended watchdog has no evidence that FFmpeg hung while it slept.
        if now.duration_since(self.polled) > Duration::from_secs(1) {
            self.last = now;
            self.stopping = None;
        }
        self.polled = now;
        if self.ticks != ticks {
            self.ticks = ticks;
            self.last = now;
        }
        now.duration_since(self.last) >= Duration::from_secs(8)
            || (stopping && now.duration_since(*self.stopping.get_or_insert(now)) >= Duration::from_secs(5))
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
        assert!(!watch.expired(start + Duration::from_secs(7), 1, false));
        assert!(!watch.expired(start + Duration::from_secs(8), 1, false));
        assert!(!watch.expired(start + Duration::from_secs(20), 1, false));
        for n in 21..28 {
            assert!(!watch.expired(start + Duration::from_secs(n), 1, false));
        }
        assert!(watch.expired(start + Duration::from_secs(28), 1, false));
        let mut watch = Watch::new(start);
        assert!(!watch.expired(start, 100, true));
        for n in 1..5 {
            assert!(!watch.expired(start + Duration::from_secs(n), 101, true));
        }
        assert!(watch.expired(start + Duration::from_secs(5), 101, true));
    }
}
