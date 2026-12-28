//! Lecture times and `video:` links (apps/web/src/lib/video.ts).

use marginalia_client::encode_segment;
use percent_encoding::percent_decode_str;

#[derive(Clone, Debug, PartialEq)]
pub struct VideoTime {
    pub video: String,
    pub time: f64,
}

/// `video:<id>?t=<seconds>`; anything else is not a lecture time.
pub fn parse_video_link(href: &str) -> Option<VideoTime> {
    let (video, time) = href.strip_prefix("video:")?.split_once("?t=")?;
    let digits = |part: &str| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit());
    let valid = match time.split_once('.') {
        Some((whole, fraction)) => digits(whole) && digits(fraction),
        None => digits(time),
    };
    let video = percent_decode_str(video).decode_utf8().ok()?.into_owned();
    let plain = !video.is_empty()
        && !video.starts_with('-')
        && video.chars().all(|c| c.is_alphanumeric() || c == '_' || c == '-');
    let time: f64 = time.parse().ok()?;
    (valid && plain && time.is_finite()).then_some(VideoTime { video, time })
}

/// `5:07`, or `1:02:03` past an hour.
pub fn format_time(seconds: f64) -> String {
    let whole = seconds.max(0.0) as u64;
    if whole >= 3600 { timestamp_label(seconds) } else { format!("{}:{:02}", whole / 60, whole % 60) }
}

/// `05:07`, or `1:02:03` past an hour: the text of a time written into a note.
pub fn timestamp_label(seconds: f64) -> String {
    let whole = seconds.max(0.0) as u64;
    let (hours, minutes, seconds) = (whole / 3600, whole % 3600 / 60, whole % 60);
    if hours > 0 { format!("{hours}:{minutes:02}:{seconds:02}") } else { format!("{minutes:02}:{seconds:02}") }
}

pub fn timestamp_link(at: &VideoTime) -> String {
    let video = encode_segment(&at.video);
    format!("[{}](video:{video}?t={})", timestamp_label(at.time), at.time.max(0.0) as u64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn video_links() {
        let at = |video: &str, time| Some(VideoTime { video: video.into(), time });
        assert_eq!(parse_video_link("video:lecture-1?t=65"), at("lecture-1", 65.0));
        assert_eq!(parse_video_link("video:%E7%AC%AC1%E8%AC%9B?t=1.5"), at("第1講", 1.5));
        for bad in
            ["video:?t=1", "video:a?t=", "video:a?t=1e9", "video:../x?t=1", "video:-a?t=1", "video:a?t=1.", "https://a"]
        {
            assert_eq!(parse_video_link(bad), None, "{bad}");
        }
        let link = timestamp_link(&VideoTime { video: "第1講".into(), time: 3725.9 });
        assert_eq!(link, "[1:02:05](video:%E7%AC%AC1%E8%AC%9B?t=3725)");
    }

    #[test]
    fn labels() {
        assert_eq!((format_time(65.4), format_time(3600.0)), ("1:05".into(), "1:00:00".into()));
        assert_eq!(timestamp_label(65.4), "01:05");
    }
}
