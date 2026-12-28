use std::{
    collections::VecDeque,
    io::Read as _,
    process::{Child, Command},
    sync::{Arc, Condvar, Mutex, MutexGuard},
    thread,
    time::{Duration, Instant},
};

use crate::{
    Error,
    output::{Output, Shared},
    source::{FPS, Source},
};

/// Decoded frames waiting to be shown. At 1280×720 one takes 3.7 MB.
const WAITING: usize = 8;
/// A sound card that takes nothing for this long is not keeping time.
const STALLED: Duration = Duration::from_secs(2);

/// One picture, BGRA.
pub struct Frame {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

#[derive(Default)]
struct Pictures {
    /// With the second of the recording each belongs to.
    waiting: VecDeque<(f64, Vec<u8>)>,
    complete: bool,
    /// Nobody wants them any more.
    stopped: bool,
    any: bool,
}

#[derive(Default)]
struct Reel {
    pictures: Mutex<Pictures>,
    room: Condvar,
}

impl Reel {
    fn lock(&self) -> MutexGuard<'_, Pictures> {
        self.pictures.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

/// The decoders started at one place and speed. Dropping it ends them.
struct Run {
    start: f64,
    reel: Arc<Reel>,
    decoders: Vec<Arc<Mutex<Child>>>,
    /// The first picture is shown even while paused, so that a seek is visible.
    shown: bool,
}

impl Drop for Run {
    fn drop(&mut self) {
        self.reel.lock().stopped = true;
        self.reel.room.notify_all();
        for decoder in &self.decoders {
            let _ = decoder.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).kill();
        }
    }
}

/// Where the recording is while no sound card tells.
struct Clock {
    at: f64,
    since: Option<Instant>,
}

pub struct Player {
    source: Source,
    output: Option<Output>,
    run: Run,
    runs: u64,
    size: (u32, u32),
    speed: f64,
    clock: Clock,
    /// How much the sound card had taken, and when that last changed.
    heard: (u64, Instant),
    playing: bool,
    /// Whether time is passing: playing, and the decoders have caught up.
    rolling: bool,
    ended: bool,
}

impl Drop for Player {
    fn drop(&mut self) {
        // The pictures end with `run`. The sound waits for room on its own, which a paused player never makes.
        if let Some(output) = &self.output {
            output.shared.restart(self.runs + 1);
        }
    }
}

impl Player {
    /// Starts at `start`, playing. Without an `output` it plays silently in real time.
    pub fn new(source: Source, output: Option<Output>, start: f64, size: (u32, u32)) -> Result<Self, Error> {
        let output = output.filter(|_| source.audio);
        let run = Run { start, reel: Arc::default(), decoders: Vec::new(), shown: false };
        let mut player = Self {
            source,
            output,
            run,
            runs: 0,
            size,
            speed: 1.,
            clock: Clock { at: start, since: None },
            heard: (0, Instant::now()),
            playing: true,
            rolling: false,
            ended: false,
        };
        player.restart(start)?;
        Ok(player)
    }

    pub fn duration(&self) -> Option<f64> {
        self.source.duration
    }

    pub fn has_sound(&self) -> bool {
        self.output.is_some()
    }

    pub fn playing(&self) -> bool {
        self.playing
    }

    pub fn ended(&self) -> bool {
        self.ended
    }

    /// Playing, but still waiting for the decoders.
    pub fn waiting(&self) -> bool {
        self.playing && !self.rolling
    }

    /// The picture for the current place has been handed out, so while paused there is nothing more to poll for.
    pub fn settled(&self) -> bool {
        self.run.shown || !self.source.video
    }

    pub fn speed(&self) -> f64 {
        self.speed
    }

    pub fn play(&mut self) -> Result<(), Error> {
        if self.ended {
            self.restart(0.)?;
        }
        self.playing = true;
        Ok(())
    }

    pub fn pause(&mut self) {
        self.clock.at = self.position();
        self.playing = false;
        self.stop_rolling();
    }

    pub fn seek(&mut self, to: f64) -> Result<(), Error> {
        self.restart(to)
    }

    pub fn set_speed(&mut self, speed: f64) -> Result<(), Error> {
        let at = self.position();
        self.speed = speed;
        self.restart(at)
    }

    /// The size of the frames; they are padded to fit it.
    pub fn resize(&mut self, size: (u32, u32)) -> Result<(), Error> {
        if self.size == size {
            return Ok(());
        }
        self.size = size;
        self.restart(self.position())
    }

    pub fn set_volume(&mut self, volume: f32) {
        if let Some(output) = &self.output {
            output.shared.feed().volume = volume;
        }
    }

    /// Seconds into the recording.
    pub fn position(&self) -> f64 {
        let passed = self.clock.since.map_or(0., |since| since.elapsed().as_secs_f64() * self.speed);
        let at = self.clock.at + passed;
        self.source.duration.map_or(at, |duration| at.min(duration))
    }

    /// Moves on to now. Returns a picture when a new one is due, and an error when nothing could be decoded.
    pub fn poll(&mut self) -> Result<Option<Frame>, Error> {
        if self.playing && !self.rolling && self.ready() {
            self.rolling = true;
            self.clock.since = Some(Instant::now());
            self.heard = (0, Instant::now());
            if let Some(output) = &self.output {
                let mut feed = output.shared.feed();
                feed.playing = true;
                self.heard.0 = feed.played;
            }
        }
        self.follow_sound();
        let now = self.position();
        let mut pictures = self.run.reel.lock();
        let mut due = None;
        while let Some((at, _)) = pictures.waiting.front()
            && (*at <= now || (!self.run.shown && due.is_none()))
        {
            due = pictures.waiting.pop_front();
        }
        let finished = pictures.complete && pictures.waiting.is_empty();
        let broken = finished && self.source.video && !pictures.any && self.run.start < 1.;
        drop(pictures);
        if broken {
            return Err(Error::Unplayable("no picture could be decoded".into()));
        }
        if due.is_some() {
            self.run.shown = true;
            self.run.reel.room.notify_all();
        }
        let silent = self.output.as_ref().is_none_or(|output| {
            let feed = output.shared.feed();
            feed.exhausted() || feed.lost
        });
        let over = self.source.duration.is_none_or(|duration| now >= duration - 0.05);
        // A file may be shorter than it says; what counts then is that nothing is left to show or hear.
        if self.rolling && finished && silent && (over || self.source.video) {
            self.clock.at = self.source.duration.filter(|_| over).unwrap_or(now);
            self.playing = false;
            self.ended = true;
            self.stop_rolling();
        }
        let (width, height) = self.size;
        Ok(due.map(|(_, pixels)| Frame { width, height, pixels }))
    }

    fn ready(&self) -> bool {
        let pictures = self.run.reel.lock();
        let picture = self.run.shown || pictures.complete || !pictures.waiting.is_empty();
        drop(pictures);
        picture
            && self.output.as_ref().is_none_or(|output| {
                let feed = output.shared.feed();
                feed.lost || feed.buffered()
            })
    }

    /// Sets the clock by the sound card while it plays. The clock runs on by itself when the sound ends first.
    fn follow_sound(&mut self) {
        let (Some(output), true) = (&self.output, self.rolling) else {
            return;
        };
        let feed = output.shared.feed();
        if feed.lost || feed.exhausted() {
            return;
        }
        if feed.played == self.heard.0 {
            if self.heard.1.elapsed() < STALLED {
                return;
            }
            drop(feed);
            log::warn!("the sound card takes no sound; playing without it");
            output.shared.feed().lost = true;
            return;
        }
        let heard = feed.played as f64 / f64::from(output.rate) - feed.latency;
        self.heard = (feed.played, Instant::now());
        self.clock = Clock { at: self.run.start + heard.max(0.) * self.speed, since: Some(Instant::now()) };
    }

    fn stop_rolling(&mut self) {
        self.rolling = false;
        self.clock.since = None;
        if let Some(output) = &self.output {
            output.shared.feed().playing = false;
        }
    }

    fn restart(&mut self, at: f64) -> Result<(), Error> {
        let at = self.source.duration.map_or(at, |duration| at.min(duration)).max(0.);
        self.stop_rolling();
        self.clock.at = at;
        self.ended = false;
        self.runs += 1;
        let reel = Arc::new(Reel::default());
        self.run = Run { start: at, reel: reel.clone(), decoders: Vec::new(), shown: false };
        if self.source.video {
            let (speed, bytes) = (self.speed, self.size.0 as usize * self.size.1 as usize * 4);
            let command = self.source.frames(at, speed, self.size);
            self.run.decoders.push(decode(command, move |out| show(out, &reel, at, speed, bytes))?);
        } else {
            reel.lock().complete = true;
        }
        if let Some(output) = &self.output {
            let (shared, run, rate) = (output.shared.clone(), self.runs, output.rate);
            shared.restart(run);
            let command = self.source.samples(at, self.speed, rate);
            self.run.decoders.push(decode(command, move |out| hear(out, &shared, run, rate))?);
        }
        Ok(())
    }
}

/// Runs `command` and hands its output to `read` on a thread, which also collects the ended process.
fn decode(
    mut command: Command,
    read: impl FnOnce(std::process::ChildStdout) + Send + 'static,
) -> Result<Arc<Mutex<Child>>, Error> {
    let mut child = command.spawn()?;
    let out = child.stdout.take().expect("stdout is piped");
    let child = Arc::new(Mutex::new(child));
    let ended = child.clone();
    thread::Builder::new().name("decode".into()).spawn(move || {
        read(out);
        // The pipe is closed here, so ffmpeg ends by itself if it has not already.
        let _ = ended.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).wait();
    })?;
    Ok(child)
}

fn show(mut out: std::process::ChildStdout, reel: &Reel, start: f64, speed: f64, bytes: usize) {
    for index in 0u64.. {
        let mut pixels = vec![0; bytes];
        if out.read_exact(&mut pixels).is_err() {
            break;
        }
        let at = start + index as f64 / f64::from(FPS) * speed;
        let mut pictures = reel.lock();
        while !pictures.stopped && pictures.waiting.len() >= WAITING {
            pictures = reel.room.wait(pictures).unwrap_or_else(|poisoned| poisoned.into_inner());
        }
        if pictures.stopped {
            return;
        }
        pictures.any = true;
        pictures.waiting.push_back((at, pixels));
    }
    reel.lock().complete = true;
}

fn hear(mut out: std::process::ChildStdout, shared: &Shared, run: u64, rate: u32) {
    let mut bytes = [0u8; 8192];
    let mut kept = 0;
    let mut samples = Vec::with_capacity(bytes.len() / 4);
    while let Ok(read @ 1..) = out.read(&mut bytes[kept..]) {
        let (filled, frames) = (kept + read, (kept + read) / 8 * 8);
        samples.clear();
        samples.extend(bytes[..frames].as_chunks::<4>().0.iter().map(|sample| f32::from_le_bytes(*sample)));
        bytes.copy_within(frames..filled, 0);
        kept = filled - frames;
        if !shared.push(run, &samples, rate) {
            return;
        }
    }
    shared.complete(run);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_paused_player_leaves_no_decoder_behind() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("tone.wav");
        let ffmpeg = std::env::var_os("MARGINALIA_TEST_FFMPEG").unwrap_or_else(|| "ffmpeg".into());
        let made = Command::new(&ffmpeg).args(["-v", "error", "-f", "lavfi", "-i", "sine=d=60"]).arg(&file).status();
        assert!(made.unwrap().success());
        let source = Source::open(ffmpeg.as_ref(), &file).unwrap();
        let output = Output::silent(48000);
        let shared = Arc::downgrade(&output.shared);
        let mut player = Player::new(source, Some(output), 0., (64, 36)).unwrap();
        player.pause();
        let until = |what: &str, done: &dyn Fn() -> bool| {
            let deadline = Instant::now() + Duration::from_secs(20);
            while !done() {
                assert!(Instant::now() < deadline, "{what}");
                thread::sleep(Duration::from_millis(10));
            }
        };
        // More than a second is waiting, so the decoder waits as well.
        until("nothing was decoded", &|| shared.upgrade().is_some_and(|shared| shared.full(48000)));
        let decoder = player.run.decoders[0].clone();
        drop(player);
        until("the decoding thread still waits", &|| shared.strong_count() == 0);
        // `None` would be a process nobody collected.
        until("ffmpeg was not collected", &|| Arc::strong_count(&decoder) == 1);
        assert!(decoder.lock().unwrap().try_wait().unwrap().is_some());
    }
}
