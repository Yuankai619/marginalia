//! One pipe, one encoder, one clock. A small streaming Matroska envelope gives FFmpeg
//! timestamped BGRA + PCM on stdin without a listening socket, named pipes or temporary raw media.

use std::{
    io::{self, Read, Write},
    path::Path,
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};

use anyhow::{Result, ensure};

use crate::{HEIGHT, Preview, RATE, WIDTH};

const PERIOD: Duration = Duration::from_millis(100);

fn size(out: &mut Vec<u8>, length: usize) {
    // Four-byte EBML vint, enough for an uncompressed frame.
    out.extend((0x1000_0000 | length as u32).to_be_bytes());
}

fn element(id: &[u8], value: &[u8]) -> Vec<u8> {
    let mut bytes = id.to_vec();
    size(&mut bytes, value.len());
    bytes.extend(value);
    bytes
}

fn number(id: &[u8], n: u32) -> Vec<u8> {
    element(id, &n.to_be_bytes())
}

fn header(video: bool) -> Vec<u8> {
    let ebml = element(&[0x1a, 0x45, 0xdf, 0xa3], &element(&[0x42, 0x82], b"matroska"));
    let segment = vec![0x18, 0x53, 0x80, 0x67, 0xff]; // unknown length
    let info = element(&[0x15, 0x49, 0xa9, 0x66], &number(&[0x2a, 0xd7, 0xb1], 1_000_000));
    let audio =
        [element(&[0xb5], &(RATE as f64).to_be_bytes()), number(&[0x9f], 1), number(&[0x62, 0x64], 16)].concat();
    let mut tracks = element(
        &[0xae],
        &[number(&[0xd7], 1), number(&[0x83], 2), element(&[0x86], b"A_PCM/INT/LIT"), element(&[0xe1], &audio)]
            .concat(),
    );
    if video {
        // BITMAPINFOHEADER: top-down, 32 bits, BI_RGB.
        let bitmap = [40, WIDTH as i32, -(HEIGHT as i32), (32 << 16) | 1, 0, 0, 0, 0, 0, 0]
            .into_iter()
            .flat_map(i32::to_le_bytes)
            .collect::<Vec<_>>();
        let dimensions = [number(&[0xb0], WIDTH as u32), number(&[0xba], HEIGHT as u32)].concat();
        tracks.extend(element(
            &[0xae],
            &[
                number(&[0xd7], 2),
                number(&[0x83], 1),
                element(&[0x86], b"V_MS/VFW/FOURCC"),
                element(&[0x63, 0xa2], &bitmap),
                number(&[0x23, 0xe3, 0x83], 100_000_000),
                element(&[0xe0], &dimensions),
            ]
            .concat(),
        ));
    }
    [ebml, segment, info, element(&[0x16, 0x54, 0xae, 0x6b], &tracks)].concat()
}

fn block(out: &mut Vec<u8>, track: u8, length: usize) {
    out.push(0xa3); // SimpleBlock
    size(out, length + 4);
    out.extend([0x80 | track, 0, 0, 0x80]);
}

fn tick(out: &mut impl Write, n: u32, pcm: &[u8], frame: Option<&[u8]>) -> io::Result<()> {
    let mut cluster = vec![0x1f, 0x43, 0xb6, 0x75];
    let timestamp = number(&[0xe7], n * 100);
    size(&mut cluster, timestamp.len() + 9 + pcm.len() + frame.map_or(0, |f| 9 + f.len()));
    cluster.extend(timestamp);
    block(&mut cluster, 1, pcm.len());
    cluster.extend(pcm);
    if let Some(frame) = frame {
        block(&mut cluster, 2, frame.len());
        out.write_all(&cluster)?;
        out.write_all(frame)
    } else {
        out.write_all(&cluster)
    }
}

fn encoder(ffmpeg: &Path, video: bool) -> io::Result<std::process::Child> {
    let mut cmd = Command::new(ffmpeg);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    cmd.args([
        "-nostdin",
        "-v",
        "error",
        "-probesize",
        "32",
        "-analyzeduration",
        "1",
        "-f",
        "matroska",
        "-i",
        "pipe:0",
    ]);
    if video {
        cmd.args([
            "-c:v",
            "libx264",
            "-pix_fmt",
            "yuv420p",
            "-threads:v",
            "2",
            "-preset",
            "veryfast",
            "-tune",
            "zerolatency",
            "-g",
            "10",
            "-b:v",
            "2200k",
            "-maxrate",
            "3000k",
            "-bufsize",
            "3000k",
        ]);
    }
    cmd.args([
        "-c:a",
        "aac",
        "-b:a",
        "96k",
        "-threads:a",
        "1",
        "-movflags",
        "empty_moov+default_base_moof+frag_keyframe+skip_trailer",
        "-frag_duration",
        "1000000",
        "-flush_packets",
        "1",
        "-f",
        "mp4",
        "pipe:1",
    ])
    .stdin(Stdio::piped())
    .stdout(Stdio::piped())
    .stderr(Stdio::null())
    .spawn()
}

/// Commit at an mdat boundary so even a hard exit leaves complete fragments. Keep ftyp and
/// moov with the first fragment: an interrupted startup shouldn't publish an empty header.
fn fragments(mut input: impl Read, mut save: impl FnMut(&[u8]) -> Result<()>) -> Result<()> {
    let mut part = Vec::new();
    let mut head = [0; 8];
    while input.read(&mut head[..1])? != 0 {
        input.read_exact(&mut head[1..])?;
        let len = u32::from_be_bytes(head[..4].try_into().unwrap()) as usize;
        ensure!(len >= 8 && part.len() + len <= 16 * 1024 * 1024, "unexpected MP4 box size");
        let end = part.len() + len;
        part.extend(head);
        part.resize(end, 0);
        input.read_exact(&mut part[end - len + 8..])?;
        if &head[4..] == b"mdat" {
            save(&part)?;
            part.clear();
        }
    }
    if !part.is_empty() {
        save(&part)?;
    }
    Ok(())
}

pub(crate) fn run(preview: Preview, ffmpeg: &Path, save: impl FnMut(&[u8]) -> Result<()> + Send) -> Result<()> {
    let video = preview.video;
    let mut child = encoder(ffmpeg, video)?;
    let mut input = child.stdin.take().unwrap();
    let output = child.stdout.take().unwrap();
    let result = thread::scope(|scope| {
        let drain = scope.spawn(move || fragments(output, save));
        let write = (|| -> Result<()> {
            input.write_all(&header(video))?;
            preview.bus.reset();
            let mut next = Instant::now() + PERIOD;
            let black = video.then(|| vec![0; WIDTH * HEIGHT * 4]);
            for n in 0.. {
                thread::sleep(next.saturating_duration_since(Instant::now()));
                // Don't encode hours of silence at high speed after suspend.
                next = if next.elapsed() > Duration::from_secs(1) { Instant::now() } else { next } + PERIOD;
                let data = preview.bus.mix();
                let frame = preview.bus.frame();
                tick(&mut input, n, &data, frame.as_deref().or(black.as_deref()))?;
                if preview.stopped() || !preview.bus.any_live() {
                    break;
                }
            }
            Ok(())
        })();
        drop(input);
        drop(preview);
        drain.join().expect("recording drain panicked")?;
        write
    });
    let status = child.wait()?;
    result?;
    ensure!(status.success(), "encoder exited with {status}");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::SAMPLES;

    /// Run at encoder speed with synthetic media. The queue only retains a single chunk here,
    /// as it would with a healthy backend. No device is opened.
    #[test]
    #[ignore = "three hours of synthetic 720p video"]
    fn three_hours_of_capture() {
        use crate::Queue;
        use std::fs;

        const ID: &str = "0123456789abcdef0123456789abcdef";
        let dir = tempfile::tempdir().unwrap();
        let queue = Queue::new(&dir.path().join("recordings"));
        queue.create(ID, "0123456789abcdef0123456789abcdef").unwrap();
        let mut child = encoder(Path::new("ffmpeg"), true).unwrap();
        eprintln!("test {} encoder {}", std::process::id(), child.id());
        let mut input = child.stdin.take().unwrap();
        let output = child.stdout.take().unwrap();
        let path = dir.path().join("session.mp4");
        let mut file = fs::File::create(&path).unwrap();
        let reader = thread::spawn(move || {
            let mut count = 0;
            fragments(output, |bytes| {
                queue.save(ID, count, bytes)?;
                let part = dir.path().join("recordings").join(ID).join(count.to_string());
                file.write_all(&fs::read(&part)?)?;
                fs::remove_file(part)?;
                count += 1;
                Ok(())
            })
            .unwrap();
            (dir, count)
        });
        input.write_all(&header(true)).unwrap();
        let mut frame = vec![0; WIDTH * HEIGHT * 4];
        for n in 0..108_000 {
            if n % 9000 == 0 {
                eprintln!("{} minutes", n / 600);
            }
            frame[..4096].fill(n as u8);
            tick(&mut input, n, &[0; SAMPLES * 2], Some(&frame)).unwrap();
        }
        drop(input);
        assert!(child.wait().unwrap().success());
        let (_dir, count) = reader.join().unwrap();
        assert!(count >= 10800);
        let probe = Command::new("ffprobe")
            .args(["-v", "error", "-show_entries", "stream=duration", "-of", "csv=p=0"])
            .arg(&path)
            .output()
            .unwrap();
        assert!(probe.status.success());
        let times = String::from_utf8(probe.stdout).unwrap();
        eprintln!("{count} fragments, durations in seconds\n{times}");
        assert_eq!(times.lines().count(), 2);
        for time in times.lines() {
            assert!((time.parse::<f64>().unwrap() - 10_800.).abs() < 0.1);
        }
    }

    #[test]
    fn ffmpeg_reads_mixed_frames_and_recoverable_prefix() {
        for video in [false, true] {
            let mut child = encoder(Path::new("ffmpeg"), video).unwrap();
            let mut input = child.stdin.take().unwrap();
            let output = child.stdout.take().unwrap();
            let reader = thread::spawn(move || {
                let mut parts = Vec::new();
                fragments(output, |p| {
                    parts.push(p.to_vec());
                    Ok(())
                })
                .unwrap();
                parts
            });
            input.write_all(&header(video)).unwrap();
            let frame = video.then(|| vec![32; WIDTH * HEIGHT * 4]);
            for n in 0..26 {
                tick(&mut input, n, &[0; SAMPLES * 2], frame.as_deref()).unwrap();
            }
            drop(input);
            assert!(child.wait().unwrap().success());
            let mut parts = reader.join().unwrap();
            assert!(parts.len() >= 3);
            parts.pop();
            let mut decode = Command::new("ffmpeg")
                .args(["-v", "error", "-i", "pipe:0", "-map", "0:a:0"])
                .args(if video { vec!["-map", "0:v:0"] } else { vec![] })
                .args(["-f", "null", "-"])
                .stdin(Stdio::piped())
                .spawn()
                .unwrap();
            decode.stdin.take().unwrap().write_all(&parts.concat()).unwrap();
            assert!(decode.wait().unwrap().success());
        }
    }
}
