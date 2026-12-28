//! Images a note or handout may show (apps/web/src/lib/assets.ts): files of its own `assets/` folder and, in
//! handouts, slides. Everything else is shown as its caption, so a note cannot make the app load anything remote.

use std::sync::atomic::{AtomicU32, Ordering};

use marginalia_client::encode_segment;
use percent_encoding::percent_decode_str;

pub const EXTENSIONS: [&str; 5] = ["png", "jpg", "jpeg", "webp", "svg"];

/// Where a markdown text's images live.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum ImageSource {
    Note { course: String, deck: String },
    Handout { course: String, exam: String },
}

/// `/files/<course>/<parts…>`.
pub fn file_url(course: &str, parts: &[&str]) -> String {
    let mut url = format!("/files/{}", encode_segment(course));
    for part in parts {
        url.push('/');
        url.push_str(&encode_segment(part));
    }
    url
}

pub fn image_url(source: &ImageSource, src: &str) -> Option<String> {
    match source {
        ImageSource::Note { course, deck } => Some(file_url(course, &["notes", deck, "assets", &asset_name(src)?])),
        ImageSource::Handout { course, exam } => {
            if let Some((deck, index)) = slide(src) {
                return Some(file_url(course, &["generated", "decks", deck, "slides", &format!("{index:03}.webp")]));
            }
            Some(file_url(course, &["exams", exam, "handout", "assets", &asset_name(src)?]))
        }
    }
}

fn word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// `slide:<deck>/<index>`.
fn slide(src: &str) -> Option<(&str, u32)> {
    let (deck, index) = src.strip_prefix("slide:")?.split_once('/')?;
    let deck_ok = deck.starts_with(word) && deck.chars().all(|c| word(c) || c == '-');
    let index_ok = (1..=4).contains(&index.len()) && index.bytes().all(|byte| byte.is_ascii_digit());
    let index = index.parse().ok().filter(|index| *index > 0)?;
    (deck_ok && index_ok).then_some((deck, index))
}

/// The name in `assets/<name>` when it is a plain image file.
fn asset_name(src: &str) -> Option<String> {
    let path = percent_decode_str(src).decode_utf8().ok()?;
    let name = path.strip_prefix("assets/")?;
    let plain =
        name.starts_with(word) && name.chars().all(|c| word(c) || matches!(c, '.' | '-')) && !name.contains("..");
    let extension = name.rsplit_once('.')?.1.to_ascii_lowercase();
    (plain && EXTENSIONS.contains(&extension.as_str())).then(|| name.to_owned())
}

fn caption(name: &str) -> String {
    let special = |c: char| matches!(c, '[' | ']' | '(' | ')' | '\\' | '\r' | '\n');
    name.split(special).filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" ").trim().to_owned()
}

/// Stands in for an image while it uploads; unique, so two pastes of `image.png` never collide.
pub fn upload_placeholder(name: &str) -> String {
    static COUNT: AtomicU32 = AtomicU32::new(0);
    format!("![上傳中：{} #{}]()", caption(name), COUNT.fetch_add(1, Ordering::Relaxed) + 1)
}

/// Whether an upload placeholder is left; such a note must not be saved.
pub fn has_placeholder(markdown: &str) -> bool {
    markdown
        .split("![上傳中：")
        .skip(1)
        .any(|rest| rest.split_once(']').is_some_and(|(name, after)| !name.contains('\n') && after.starts_with("()")))
}

/// `![<file name>](<path>)` and the caption's range in it.
pub fn uploaded(name: &str, path: &str) -> (String, std::ops::Range<usize>) {
    let stem = name.rsplit_once('.').map_or(name, |(stem, _)| stem);
    let caption = Some(caption(stem)).filter(|caption| !caption.is_empty()).unwrap_or_else(|| "圖片".into());
    (format!("![{caption}]({path})"), 2..2 + caption.len())
}

pub fn slide_image(title: &str, deck: &str, index: u32) -> String {
    format!("![{}](slide:{deck}/{index})", caption(title))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_own_files_resolve() {
        let note = ImageSource::Note { course: "os".into(), deck: "ch1".into() };
        assert_eq!(
            image_url(&note, "assets/%E6%9E%B6%E6%A7%8B.svg").as_deref(),
            Some("/files/os/notes/ch1/assets/%E6%9E%B6%E6%A7%8B.svg")
        );
        for bad in [
            "https://x/a.png",
            "assets/../a.png",
            "assets/a/b.png",
            "assets/.a.png",
            "assets/a.html",
            "slide:ch1/3",
            "a.png",
        ] {
            assert_eq!(image_url(&note, bad), None, "{bad}");
        }
        let handout = ImageSource::Handout { course: "os".into(), exam: "mid".into() };
        assert_eq!(
            image_url(&handout, "slide:ch-1/7").as_deref(),
            Some("/files/os/generated/decks/ch-1/slides/007.webp")
        );
        assert_eq!(image_url(&handout, "assets/a.png").as_deref(), Some("/files/os/exams/mid/handout/assets/a.png"));
        for bad in ["slide:ch1/0", "slide:../1", "slide:ch1/12345", "slide:ch1/+1"] {
            assert_eq!(image_url(&handout, bad), None, "{bad}");
        }
    }

    #[test]
    fn placeholders_are_unique_and_found() {
        let (first, second) = (upload_placeholder("a[1].png"), upload_placeholder("a[1].png"));
        assert_ne!(first, second);
        assert!(has_placeholder(&format!("前文\n{first}\n後文")));
        assert!(!has_placeholder("![上傳中：a](assets/a.png)"));
        assert_eq!(uploaded("架構 (1).png", "assets/x.png").0, "![架構  1](assets/x.png)");
        assert_eq!(uploaded(".png", "assets/x.png").0, "![圖片](assets/x.png)");
    }
}
