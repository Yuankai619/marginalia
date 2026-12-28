//! What the note editor's toolbar does (apps/web/src/components/notes/NoteEditor.tsx). Offsets are UTF-8 bytes.

use std::ops::Range;

/// Replace `range` with `text`, then select `select` (in the new document).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Edit {
    pub range: Range<usize>,
    pub text: String,
    pub select: Range<usize>,
}

/// Surrounds the selection (or `fallback`) with `mark`.
pub fn wrap(doc: &str, selection: Range<usize>, mark: &str, fallback: &str) -> Edit {
    let selected = Some(&doc[selection.clone()]).filter(|text| !text.is_empty()).unwrap_or(fallback);
    let start = selection.start + mark.len();
    Edit { text: format!("{mark}{selected}{mark}"), select: start..start + selected.len(), range: selection }
}

pub fn insert(selection: Range<usize>, text: String) -> Edit {
    let end = selection.start + text.len();
    Edit { range: selection, text, select: end..end }
}

/// Inserts `text` as its own block; `select` is the part of it to select.
pub fn block(doc: &str, selection: Range<usize>, text: &str, select: Option<Range<usize>>) -> Edit {
    let line = line_start(doc, selection.start);
    let before = if !current_line(doc, line).trim().is_empty() {
        "\n\n"
    } else if line == 0 {
        ""
    } else {
        "\n"
    };
    let text = format!("{before}{text}\n");
    let start = selection.start;
    let select = select.map_or(start + text.len()..start + text.len(), |part| {
        start + before.len() + part.start..start + before.len() + part.end
    });
    Edit { range: selection, text, select }
}

/// Puts `prefix(n)` before every line the selection touches.
pub fn prefix_lines(doc: &str, selection: Range<usize>, prefix: impl Fn(usize) -> String) -> Edit {
    let start = line_start(doc, selection.start);
    let end = selection.end + current_line(doc, selection.end).len();
    let mut text = String::new();
    let mut head = selection.start;
    let mut tail = selection.end;
    for (n, line) in doc[start..end].split('\n').enumerate() {
        let prefix = prefix(n);
        if n == 0 {
            head += prefix.len();
        } else {
            text.push('\n');
        }
        tail += prefix.len();
        text.push_str(&prefix);
        text.push_str(line);
    }
    Edit { range: start..end, text, select: head..tail }
}

pub fn alert(kind: &str) -> (String, Range<usize>) {
    let head = format!("> [!{}]\n> ", kind.to_uppercase());
    let start = head.len();
    (format!("{head}內容"), start..start + "內容".len())
}

pub const TABLE: (&str, Range<usize>) = ("| 項目 | 說明 |\n| --- | --- |\n| 內容 | 內容 |", 2..8);
pub const DIAGRAM: &str = "```mermaid\nflowchart LR\n  A[\"開始\"] --> B[\"結束\"]\n```";

pub(crate) fn line_start(doc: &str, at: usize) -> usize {
    doc[..at].rfind('\n').map_or(0, |newline| newline + 1)
}

fn current_line(doc: &str, from: usize) -> &str {
    doc[from..].split('\n').next().unwrap_or_default()
}

/// What was replaced between two texts, and the length of what is there now.
pub fn change(old: &str, new: &str) -> (Range<usize>, usize) {
    let same = |pairs: &mut dyn Iterator<Item = (char, char)>| -> usize {
        pairs.take_while(|(a, b)| a == b).map(|(a, _)| a.len_utf8()).sum()
    };
    let start = same(&mut old.chars().zip(new.chars()));
    let end = same(&mut old[start..].chars().rev().zip(new[start..].chars().rev()));
    (start..old.len() - end, new.len() - end - start)
}

/// Where `range` is after `change`. Text typed at a point goes behind it, and a range somebody wrote into becomes a
/// point: what they wrote is not part of it.
pub fn moved(range: &Range<usize>, (replaced, length): &(Range<usize>, usize)) -> Range<usize> {
    if replaced.start >= range.end {
        range.clone()
    } else if replaced.end <= range.start {
        let by = |offset: usize| offset - replaced.len() + length;
        by(range.start)..by(range.end)
    } else {
        replaced.start..replaced.start
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn apply(doc: &str, edit: &Edit) -> (String, String) {
        let mut out = doc.to_owned();
        out.replace_range(edit.range.clone(), &edit.text);
        let selected = out[edit.select.clone()].to_owned();
        (out, selected)
    }

    #[test]
    fn wrapping() {
        let doc = "行程與執行緒";
        assert_eq!(apply(doc, &wrap(doc, 0..6, "**", "粗體")), ("**行程**與執行緒".into(), "行程".into()));
        assert_eq!(apply(doc, &wrap(doc, 6..6, "==", "重點")), ("行程==重點==與執行緒".into(), "重點".into()));
    }

    #[test]
    fn blocks_get_room() {
        let (text, select) = TABLE;
        assert_eq!(apply("", &block("", 0..0, text, Some(select))).1, "項目");
        assert_eq!(apply("字", &block("字", 3..3, "圖", None)).0, "字\n\n圖\n");
        assert_eq!(apply("字\n", &block("字\n", 4..4, "圖", None)).0, "字\n\n圖\n");
        let (text, select) = alert("tip");
        assert_eq!(apply("", &block("", 0..0, &text, Some(select))), ("> [!TIP]\n> 內容\n".into(), "內容".into()));
    }

    #[test]
    fn prefixes_cover_every_touched_line() {
        let doc = "零\n一二\n三\n四";
        let edit = prefix_lines(doc, 7..14, |n| format!("{}. ", n + 1));
        assert_eq!(apply(doc, &edit), ("零\n1. 一二\n2. 三\n四".into(), "二\n2. 三".into()));
    }

    #[test]
    fn a_place_follows_the_text_around_it() {
        let after = |old: &str, new: &str, range: Range<usize>| moved(&range, &change(old, new));
        assert_eq!(change("講義一", "講義第一"), (6..6, 3));
        assert_eq!(change("abc", "abc"), (3..3, 0));
        assert_eq!(after("ab", "xab", 1..1), 2..2, "typed before");
        assert_eq!(after("ab", "axb", 1..1), 1..1, "typed there: it goes behind");
        assert_eq!(after("abcd", "ad", 2..2), 1..1, "deleted around it");
        assert_eq!(after("abcd", "abcdx", 1..3), 1..3);
        assert_eq!(after("abcd", "abxcd", 1..3), 2..2, "written into: nothing of it is replaced");
        assert_eq!(after("好的", "", 3..3), 0..0);
    }
}
