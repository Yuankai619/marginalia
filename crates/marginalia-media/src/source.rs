//! What is in a recording, and the ffmpeg commands that decode it.

use std::{
    ffi::OsString,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

use crate::Error;

pub const FPS: u32 = 30;

#[derive(Clone, Debug, PartialEq)]
pub struct Source {
    ffmpeg: PathBuf,
    file: PathBuf,
    /// Seconds, when the file says so.
    pub duration: Option<f64>,
    pub audio: bool,
    pub video: bool,
}

impl Source {
    /// Looks inside `file`. Blocks for as long as ffmpeg takes to read the header.
    pub fn open(ffmpeg: &Path, file: &Path) -> Result<Self, Error> {
        let mut source =
            Self { ffmpeg: ffmpeg.to_owned(), file: file.to_owned(), duration: None, audio: false, video: false };
        // Without an output ffmpeg describes the input on stderr and exits with an error.
        let output = source.command(0.).stderr(Stdio::piped()).output()?;
        let text = String::from_utf8_lossy(&output.stderr);
        for line in text.lines().map(str::trim) {
            if let Some(rest) = line.strip_prefix("Duration: ") {
                source.duration = rest.split(',').next().and_then(seconds);
            } else if line.starts_with("Stream #") {
                source.audio |= line.contains(": Audio:");
                // A cover picture is not a moving image, but showing it beats showing nothing.
                source.video |= line.contains(": Video:");
            }
        }
        if !source.audio && !source.video {
            let why = text.lines().rev().find(|line| !line.trim().is_empty()).unwrap_or("nothing to play");
            return Err(Error::Unplayable(why.trim().to_owned()));
        }
        Ok(source)
    }

    fn command(&self, start: f64) -> Command {
        let mut command = Command::new(&self.ffmpeg);
        // `file:` keeps a name such as `concat:x` from being read as a protocol, and the whitelist keeps a playlist
        // posing as a recording from fetching anything over the network.
        let mut input = OsString::from("file:");
        input.push(&self.file);
        command
            .args(["-hide_banner", "-nostdin", "-protocol_whitelist", "file"])
            .args(["-ss", &format!("{start:.3}"), "-i"])
            .arg(input)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt as _;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            command.creation_flags(CREATE_NO_WINDOW);
        }
        command
    }

    /// BGRA frames of exactly `size`, `FPS` of them for each second that passes at `speed`.
    pub(crate) fn frames(&self, start: f64, speed: f64, (width, height): (u32, u32)) -> Command {
        let mut command = self.command(start);
        command
            .args(["-map", "0:v:0", "-an", "-sn", "-vf"])
            .arg(format!(
                "setpts=(PTS-STARTPTS)/{speed},fps={FPS},\
                 scale={width}:{height}:force_original_aspect_ratio=decrease:flags=bilinear,\
                 pad={width}:{height}:(ow-iw)/2:(oh-ih)/2,setsar=1"
            ))
            .args(["-f", "rawvideo", "-pix_fmt", "bgra", "-"])
            .stdout(Stdio::piped());
        command
    }

    /// Stereo samples as little-endian floats at `rate`.
    pub(crate) fn samples(&self, start: f64, speed: f64, rate: u32) -> Command {
        let mut command = self.command(start);
        // A single atempo filter only goes down to half speed.
        let tempo = if speed < 0.5 { format!("atempo=0.5,atempo={}", speed * 2.) } else { format!("atempo={speed}") };
        command
            .args(["-map", "0:a:0", "-vn", "-sn", "-af", &tempo])
            .args(["-ac", "2", "-ar", &rate.to_string(), "-f", "f32le", "-"])
            .stdout(Stdio::piped());
        command
    }
}

/// `01:02:03.45` in seconds.
fn seconds(text: &str) -> Option<f64> {
    let mut total = 0.;
    for part in text.trim().split(':') {
        total = total * 60. + part.parse::<f64>().ok()?;
    }
    Some(total)
}

#[cfg(test)]
mod tests {
    use super::{Source, seconds};
    use std::{path::PathBuf, process::Command};

    #[test]
    fn quarter_speed_stretches_the_audio_too() {
        let ffmpeg = std::env::var_os("MARGINALIA_TEST_FFMPEG").map_or_else(|| "ffmpeg".into(), PathBuf::from);
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("tone.wav");
        let status =
            Command::new(&ffmpeg).args(["-v", "error", "-f", "lavfi", "-i", "sine=d=1"]).arg(&file).status().unwrap();
        assert!(status.success());
        let source = Source::open(&ffmpeg, &file).unwrap();
        let output = source.samples(0., 0.25, 48000).output().unwrap();
        assert!(output.status.success());
        let seconds = output.stdout.len() as f64 / (48000. * 2. * 4.);
        assert!((3.8..4.1).contains(&seconds), "{seconds}");
    }

    #[test]
    fn durations() {
        assert_eq!(seconds("01:02:03.50"), Some(3723.5));
        assert_eq!(seconds("N/A"), None);
    }
}
