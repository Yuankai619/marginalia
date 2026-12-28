//! Native capture. Preview owns the devices, then moves into the recorder without
//! reopening them. Only a disk cursor, never a queue of media buffers, crosses to HTTP.

mod awake;
mod encode;
mod inputs;
mod queue;
mod timing;

#[cfg(any(windows, target_os = "macos"))]
mod audio;
#[cfg_attr(target_os = "linux", path = "linux.rs")]
#[cfg_attr(target_os = "macos", path = "macos.rs")]
#[cfg_attr(windows, path = "windows.rs")]
mod platform;

use std::{
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use anyhow::{Result, ensure};
use inputs::Bus;
use marginalia_client::{Client, Recording};
use tokio::sync::watch;

pub use inputs::{Levels, State};
pub use platform::sources;
pub use queue::{Pending, Queue};

const RATE: usize = 48_000;
const SAMPLES: usize = RATE / 10;
const WIDTH: usize = 1280;
const HEIGHT: usize = 720;

#[derive(Clone, Debug)]
pub struct Source {
    pub title: String,
    window: bool,
    id: usize,
}

pub struct Preview {
    bus: Arc<Bus>,
    stop: Arc<AtomicBool>,
    video: bool,
}

impl Preview {
    /// None means microphone only. Dropping a test releases all selected sources.
    pub fn open(source: Option<Source>) -> Self {
        let bus = Arc::new(Bus::default());
        let stop = Arc::new(AtomicBool::new(false));
        let probe = Self { bus: bus.clone(), stop: stop.clone(), video: source.is_some() };
        thread::spawn(move || platform::listen(source, bus, stop));
        probe
    }

    pub fn levels(&self) -> Levels {
        self.bus.levels()
    }

    pub fn picture(&self) -> Option<Arc<[u8]>> {
        self.bus.frame()
    }

    pub const SIZE: (u32, u32) = (WIDTH as u32, HEIGHT as u32);

    fn stopped(&self) -> bool {
        self.stop.load(Ordering::Acquire)
    }

    pub async fn start(
        self,
        client: Client,
        queue: Queue,
        ffmpeg: PathBuf,
        course: Option<&str>,
        title: &str,
    ) -> Result<Active> {
        let levels = self.levels();
        ensure!(levels.mic == State::Live || (self.video && levels.system == State::Live), "no audio input");
        ensure!(!self.video || levels.screen == State::Live, "no screen input");
        let mut key = [0u8; 16];
        getrandom::fill(&mut key).map_err(|_| anyhow::anyhow!("could not create recording writer"))?;
        let writer = format!("{:032x}", u128::from_be_bytes(key));
        let record = client.begin_recording(course, title, self.video, &writer).await?;
        let id = record.id.clone();
        if let Err(e) = queue.create(&id, &writer) {
            let _ = client.remove_recording(&id, true, Some(&writer), false).await;
            return Err(e);
        }
        let progress = Arc::new(Mutex::new(Progress::default()));
        let active = Active { record, bus: self.bus.clone(), stop: self.stop.clone(), progress: progress.clone() };
        let (tx, rx) = watch::channel(0);
        let spool = queue.clone();
        let recording = id.clone();
        let status = progress.clone();
        let encoding = tokio::task::spawn_blocking(move || {
            let mut n = 0;
            let result = encode::run(self, &ffmpeg, &status, |bytes| {
                spool.save(&recording, n, bytes)?;
                n += 1;
                tx.send_replace(n);
                Ok(())
            });
            drop(tx);
            result
        });
        tokio::spawn(async move {
            let sent = upload(&client, &queue, &id, &writer, rx, &progress).await;
            let encoded = encoding.await;
            let result = async {
                let end = encoded??;
                progress.lock().unwrap().end = Some(end);
                let n = sent?;
                ensure!(n > 0, "encoder produced no media");
                let rec = client.finish_recording(&id, n, Some(&writer), false).await?;
                queue.clear(&id)?;
                Ok::<_, anyhow::Error>(rec)
            }
            .await;
            progress.lock().unwrap().done = Some(result);
        });
        Ok(active)
    }
}

impl Drop for Preview {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
    }
}

#[derive(Default)]
struct Progress {
    timeline: timing::Timeline,
    end: Option<End>,
    disk_wait: Option<Instant>,
    sleep_possible: bool,
    warning: Option<Warning>,
    done: Option<Result<Recording>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
    Stopped,
    NoSources,
    EncoderTimeout,
    DiskTimeout,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Warning {
    Conflict,
    Disk,
    Offline,
}

pub struct Active {
    pub record: Recording,
    bus: Arc<Bus>,
    stop: Arc<AtomicBool>,
    progress: Arc<Mutex<Progress>>,
}

impl Active {
    pub fn levels(&self) -> Levels {
        self.bus.levels()
    }

    pub fn duration(&self) -> Duration {
        self.progress.lock().unwrap().timeline.recorded
    }

    pub fn missing(&self) -> Duration {
        self.progress.lock().unwrap().timeline.missing
    }

    pub fn dropped_audio(&self) -> bool {
        self.bus.dropped()
    }

    pub fn sleep_possible(&self) -> bool {
        self.progress.lock().unwrap().sleep_possible
    }

    pub fn end(&self) -> Option<End> {
        self.progress.lock().unwrap().end
    }

    pub fn all_lost(&self) -> bool {
        !self.bus.any_live()
    }

    pub fn source_lost(&self) -> bool {
        !self.stopping() && self.bus.source_lost()
    }

    pub fn stop(&self) {
        self.stop.store(true, Ordering::Release);
    }

    pub fn stopping(&self) -> bool {
        self.stop.load(Ordering::Acquire)
    }

    pub fn warning(&self) -> Option<Warning> {
        self.progress.lock().unwrap().warning
    }

    pub fn waiting_for_disk(&self) -> bool {
        self.progress.lock().unwrap().disk_wait.is_some()
    }

    pub fn take_result(&self) -> Option<Result<Recording>> {
        self.progress.lock().unwrap().done.take()
    }
}

impl Drop for Active {
    fn drop(&mut self) {
        self.stop();
    }
}

async fn upload(
    client: &Client,
    queue: &Queue,
    id: &str,
    writer: &str,
    mut rx: watch::Receiver<u64>,
    progress: &Mutex<Progress>,
) -> Result<u64> {
    let mut n = 0;
    let mut retry = false;
    loop {
        if n == *rx.borrow_and_update() {
            if rx.changed().await.is_err() {
                return Ok(n);
            }
            continue;
        }
        let put = async {
            if retry {
                client.recording(id).await?;
            }
            queue.send(client, id, n, Some(writer)).await
        }
        .await;
        match put {
            Ok(()) => {
                progress.lock().unwrap().warning = None;
                n += 1;
                retry = false;
            }
            Err(error) => {
                let status = error.downcast_ref::<marginalia_client::Error>().and_then(|e| e.status());
                let warning = match status {
                    Some(404 | 409) => Warning::Conflict,
                    Some(507) => Warning::Disk,
                    _ => Warning::Offline,
                };
                progress.lock().unwrap().warning = Some(warning);
                if warning == Warning::Conflict || rx.has_changed().is_err() {
                    return Err(error);
                }
                retry = true;
                tokio::time::sleep(Duration::from_secs(2)).await;
            }
        }
    }
}
