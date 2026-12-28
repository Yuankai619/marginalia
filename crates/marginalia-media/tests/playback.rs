//! Plays short generated recordings without a sound card. Needs ffmpeg on the PATH, or at MARGINALIA_TEST_FFMPEG.

use std::{
    path::{Path, PathBuf},
    process::Command,
    thread::sleep,
    time::{Duration, Instant},
};

use marginalia_media::{Error, Frame, Player, Source};

const SIZE: (u32, u32) = (64, 36);

fn ffmpeg() -> PathBuf {
    std::env::var_os("MARGINALIA_TEST_FFMPEG").map_or_else(|| "ffmpeg".into(), Into::into)
}

/// Red for the first second, blue for the second one, with a tone.
fn recording(folder: &Path) -> Source {
    let file = folder.join("第一週 錄影.mkv");
    let status = Command::new(ffmpeg())
        .args(["-v", "error", "-f", "lavfi", "-i", "color=red:s=128x72:r=10:d=1", "-f", "lavfi", "-i"])
        .args(["color=blue:s=128x72:r=10:d=1", "-f", "lavfi", "-i", "sine=d=2", "-filter_complex"])
        .args(["[0][1]concat=n=2[v]", "-map", "[v]", "-map", "2:a", "-c:v", "mpeg4", "-g", "5", "-c:a", "pcm_s16le"])
        .arg(&file)
        .status()
        .expect("ffmpeg runs");
    assert!(status.success());
    Source::open(&ffmpeg(), &file).unwrap()
}

fn next(player: &mut Player) -> Frame {
    let deadline = Instant::now() + Duration::from_secs(20);
    while Instant::now() < deadline {
        if let Some(frame) = player.poll().unwrap() {
            return frame;
        }
        sleep(Duration::from_millis(5));
    }
    panic!("no picture arrived");
}

fn color(frame: &Frame) -> &'static str {
    let middle = (frame.height / 2 * frame.width + frame.width / 2) as usize * 4;
    if frame.pixels[middle] > 128 {
        "blue"
    } else if frame.pixels[middle + 2] > 128 {
        "red"
    } else {
        "other"
    }
}

#[test]
fn describes_a_recording() {
    let folder = tempfile::tempdir().unwrap();
    let source = recording(folder.path());
    assert!(source.audio && source.video);
    assert!((source.duration.unwrap() - 2.).abs() < 0.1);
}

#[test]
fn plays_to_the_end_in_real_time_and_again() {
    let folder = tempfile::tempdir().unwrap();
    let mut player = Player::new(recording(folder.path()), None, 0., SIZE).unwrap();
    let first = next(&mut player);
    assert_eq!((first.pixels.len(), color(&first)), (64 * 36 * 4, "red"));
    let started = Instant::now();
    let mut last = first;
    while !player.ended() {
        assert!(started.elapsed() < Duration::from_secs(20));
        last = player.poll().unwrap().unwrap_or(last);
        sleep(Duration::from_millis(5));
    }
    assert!(started.elapsed() > Duration::from_millis(1800));
    assert_eq!((color(&last), player.playing()), ("blue", false));
    player.play().unwrap();
    assert_eq!(color(&next(&mut player)), "red");
}

#[test]
fn a_seek_while_paused_shows_the_picture_there_and_stays() {
    let folder = tempfile::tempdir().unwrap();
    let mut player = Player::new(recording(folder.path()), None, 0., SIZE).unwrap();
    next(&mut player);
    player.pause();
    player.seek(1.4).unwrap();
    assert_eq!(color(&next(&mut player)), "blue");
    sleep(Duration::from_millis(200));
    assert!(player.poll().unwrap().is_none());
    assert_eq!(player.position(), 1.4);
    // Past the end is the end.
    player.seek(99.).unwrap();
    assert!((player.position() - 2.).abs() < 0.1);
}

#[test]
fn keeps_its_place_when_the_speed_changes() {
    let folder = tempfile::tempdir().unwrap();
    let mut player = Player::new(recording(folder.path()), None, 1.2, SIZE).unwrap();
    next(&mut player);
    player.pause();
    let at = player.position();
    player.set_speed(2.).unwrap();
    assert!((player.position() - at).abs() < 0.01);
    player.play().unwrap();
    let frame = next(&mut player);
    assert_eq!((color(&frame), player.speed()), ("blue", 2.));
}

#[test]
fn says_when_a_file_cannot_be_played() {
    let folder = tempfile::tempdir().unwrap();
    let broken = folder.path().join("broken.mp4");
    std::fs::write(&broken, "not a recording").unwrap();
    assert!(matches!(Source::open(&ffmpeg(), &broken), Err(Error::Unplayable(_))));
    assert!(matches!(Source::open(&ffmpeg(), &folder.path().join("missing.mp4")), Err(Error::Unplayable(_))));
    assert!(matches!(Source::open(&folder.path().join("no-ffmpeg"), &broken), Err(Error::Io(_))));
}

#[test]
fn a_playlist_cannot_reach_the_network() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let folder = tempfile::tempdir().unwrap();
    let playlist = folder.path().join("lecture.m3u8");
    let address = listener.local_addr().unwrap();
    std::fs::write(
        &playlist,
        format!("#EXTM3U\n#EXT-X-TARGETDURATION:2\n#EXTINF:2,\nhttp://{address}/a.ts\n#EXT-X-ENDLIST\n"),
    )
    .unwrap();
    let _ = Source::open(&ffmpeg(), &playlist);
    assert!(listener.accept().is_err(), "ffmpeg fetched a segment");
}
