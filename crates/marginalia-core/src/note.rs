//! Prepares note markdown for the native renderer (apps/web/src/lib/remark-notes.ts and Markdown.tsx).
//!
//! The renderer knows CommonMark, GFM, math, alerts and `<mark>`. What it lacks is done on the source: `==text==`
//! becomes `<mark>`, `<details>` blocks are split off so they can fold, and other raw HTML is dropped as in the
//! web reader.

use std::{
    ops::Range,
    panic::{AssertUnwindSafe, catch_unwind},
};

use markdown::{Constructs, ParseOptions, mdast::Node};

#[derive(Clone, Debug, PartialEq)]
pub enum Block {
    Text(String),
    Details { summary: String, open: bool, body: Vec<Block> },
}

pub const ALERTS: [(&str, &str); 5] =
    [("note", "補充說明"), ("tip", "小技巧"), ("important", "重點"), ("warning", "注意"), ("caution", "易混淆")];

/// Splits `source` into what the renderer shows in order. `mark` is the highlight colour as `#rrggbbaa`.
pub fn blocks(source: &str, mark: &str) -> Vec<Block> {
    let source = source.replace("\r\n", "\n");
    split_details(&source)
        .into_iter()
        .map(|block| match block {
            Block::Text(text) => Block::Text(prepare(&text, mark)),
            Block::Details { summary, open, body } => {
                let body = body.into_iter().flat_map(|inner| match inner {
                    Block::Text(text) => blocks(&text, mark),
                    details => vec![details],
                });
                Block::Details { summary, open, body: body.collect() }
            }
        })
        .collect()
}

/// The tree of `source`. `markdown` panics on some half-written notes (wooorm/markdown-rs#275), such as a code fence in a numbered list with a
/// bullet right below; those have no tree.
pub(crate) fn parse(source: &str) -> Option<Node> {
    let options = options();
    catch_unwind(AssertUnwindSafe(|| markdown::to_mdast(source, &options))).ok()?.ok()
}

fn options() -> ParseOptions {
    ParseOptions {
        constructs: Constructs { math_flow: true, math_text: true, ..Constructs::gfm() },
        ..ParseOptions::gfm()
    }
}

// ---- <details> --------------------------------------------------------------------------------------------------

/// Cuts at `<details>` … `</details>` lines outside code fences. An unclosed one takes the rest, as browsers do.
fn split_details(source: &str) -> Vec<Block> {
    let mut out = Vec::new();
    let mut text = String::new();
    let mut inside: Option<(bool, String, usize)> = None;
    let mut fence: Option<(char, usize)> = None;
    for line in source.split_inclusive('\n') {
        let trimmed = line.trim();
        let lower = trimmed.to_ascii_lowercase();
        let fenced = fence.is_some();
        track_fence(&mut fence, trimmed);
        let (opens, closes) = if fenced || fence.is_some() {
            (0, 0)
        } else {
            (lower.matches("<details").count(), lower.matches("</details>").count())
        };
        match &mut inside {
            None if opens > 0 && lower.starts_with("<details") => {
                flush(&mut out, &mut text);
                let end = trimmed.find('>').map_or(trimmed.len(), |at| at + 1);
                let open = lower[..end].contains(" open");
                let mut body = trimmed[end..].to_owned();
                body.push('\n');
                let mut depth = opens;
                if closes >= depth {
                    if let Some(at) = body.to_ascii_lowercase().rfind("</details>") {
                        body.truncate(at);
                    }
                    depth = 0;
                } else {
                    depth -= closes;
                }
                if depth == 0 { out.push(details(open, &body)) } else { inside = Some((open, body, depth)) }
            }
            None => text.push_str(line),
            Some((open, body, depth)) => {
                *depth += opens;
                if closes >= *depth {
                    let at = lower.rfind("</details>").unwrap_or(0);
                    body.push_str(&trimmed[..at]);
                    let after = trimmed[at + "</details>".len()..].to_owned();
                    out.push(details(*open, body));
                    inside = None;
                    if !after.is_empty() {
                        text.push_str(&after);
                        text.push('\n');
                    }
                } else {
                    *depth -= closes;
                    body.push_str(line);
                }
            }
        }
    }
    if let Some((open, body, _)) = inside {
        out.push(details(open, &body));
    }
    flush(&mut out, &mut text);
    out
}

fn flush(out: &mut Vec<Block>, text: &mut String) {
    let text = std::mem::take(text);
    if !text.trim().is_empty() {
        out.push(Block::Text(text));
    }
}

fn track_fence(fence: &mut Option<(char, usize)>, line: &str) {
    let Some(char) = line.chars().next().filter(|c| matches!(c, '`' | '~')) else {
        return;
    };
    let length = line.chars().take_while(|c| *c == char).count();
    if length < 3 {
        return;
    }
    match *fence {
        None if char == '~' || !line[length..].contains('`') => *fence = Some((char, length)),
        Some((open, least)) if open == char && length >= least && line[length..].trim().is_empty() => *fence = None,
        _ => {}
    }
}

fn details(open: bool, body: &str) -> Block {
    let lower = body.to_ascii_lowercase();
    let found = lower.find("<summary").and_then(|start| {
        let from = start + lower[start..].find('>')? + 1;
        let to = from + lower[from..].find("</summary>")?;
        Some((start, from, to))
    });
    let (summary, rest) = match found {
        Some((start, from, to)) => {
            let rest = format!("{}\n{}", &body[..start], &body[to + "</summary>".len()..]);
            (plain(&body[from..to]), rest)
        }
        None => ("詳細資料".to_owned(), body.to_owned()),
    };
    Block::Details { summary, open, body: split_details(&rest) }
}

/// Text without tags and emphasis marks, for a summary line.
fn plain(html: &str) -> String {
    let mut out = String::new();
    let mut tag = false;
    for c in html.chars() {
        match c {
            '<' => tag = true,
            '>' if tag => tag = false,
            _ if !tag => out.push(c),
            _ => {}
        }
    }
    let out = out.replace("**", "").replace("==", "").replace('`', "");
    let out = out.replace("&lt;", "<").replace("&gt;", ">").replace("&amp;", "&");
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

// ---- highlights and raw HTML --------------------------------------------------------------------------------------

/// Tags the renderer understands inline. Others go, their text stays; `REMOVED` go with their content.
const KEPT: [&str; 13] = ["br", "code", "del", "em", "strong", "sub", "sup", "kbd", "mark", "b", "i", "u", "s"];
const REMOVED: [&str; 6] = ["iframe", "script", "style", "svg", "math", "object"];

type Edits = Vec<(Range<usize>, String)>;

fn prepare(source: &str, mark: &str) -> String {
    let Some(tree) = parse(source) else {
        return source.to_owned();
    };
    let mut edits = Edits::new();
    walk(&tree, source, mark, &mut edits);
    edits.sort_by_key(|(range, _)| (range.start, range.end));
    let mut out = String::with_capacity(source.len() + edits.len() * 32);
    let mut at = 0;
    for (range, text) in edits {
        if range.start < at {
            continue;
        }
        out.push_str(&source[at..range.start]);
        out.push_str(&text);
        at = range.end;
    }
    out.push_str(&source[at..]);
    out
}

pub(crate) fn span(node: &Node) -> Range<usize> {
    node.position().map_or(0..0, |position| position.start.offset..position.end.offset)
}

fn walk(node: &Node, source: &str, mark: &str, edits: &mut Edits) {
    let phrasing = matches!(
        node,
        Node::Paragraph(_)
            | Node::Heading(_)
            | Node::TableCell(_)
            | Node::Emphasis(_)
            | Node::Strong(_)
            | Node::Delete(_)
            | Node::Link(_)
    );
    let children = node.children().map_or(&[][..], Vec::as_slice);
    if phrasing {
        highlight(children, source, mark, edits);
    }
    let mut removing: Option<(&str, usize)> = None;
    for child in children {
        let range = span(child);
        if let Node::Html(html) = child {
            let tag = tag_name(&html.value);
            if let Some((name, start)) = removing {
                if html.value.to_ascii_lowercase().starts_with(&format!("</{name}")) {
                    edits.push((start..range.end, String::new()));
                    removing = None;
                }
                continue;
            }
            match REMOVED.iter().find(|name| **name == tag) {
                Some(name) if phrasing && !html.value.starts_with("</") && !html.value.ends_with("/>") => {
                    removing = Some((name, range.start));
                }
                _ => edits.push((range, clean_html(&html.value))),
            }
        } else if removing.is_none() {
            walk(child, source, mark, edits);
        }
    }
    if let (Some((_, start)), Some(last)) = (removing, children.last()) {
        edits.push((start..span(last).end, String::new()));
    }
}

fn tag_name(tag: &str) -> String {
    let name = tag.trim_start_matches('<').trim_start_matches('/');
    name.chars().take_while(char::is_ascii_alphanumeric).collect::<String>().to_ascii_lowercase()
}

/// Keeps the allowed tags without attributes and drops the others, removing dangerous elements with their content.
fn clean_html(html: &str) -> String {
    let mut out = String::new();
    let mut rest = html;
    while let Some(start) = rest.find('<') {
        out.push_str(&rest[..start]);
        rest = &rest[start..];
        if rest.starts_with("<!--") {
            rest = rest.find("-->").map_or("", |end| &rest[end + 3..]);
            continue;
        }
        let Some(end) = rest.find('>') else {
            return out;
        };
        let (tag, after) = rest.split_at(end + 1);
        let name = tag_name(tag);
        let closing = tag.starts_with("</");
        rest = after;
        if REMOVED.contains(&name.as_str()) {
            if !closing && !tag.ends_with("/>") {
                let close = format!("</{name}");
                rest = match rest.to_ascii_lowercase().find(&close) {
                    Some(at) => rest[at..].find('>').map_or("", |end| &rest[at + end + 1..]),
                    None => "",
                };
            }
        } else if KEPT.contains(&name.as_str()) {
            out.push_str(&if closing { format!("</{name}>") } else { format!("<{name}>") });
        }
    }
    out.push_str(rest);
    out
}

/// `==text==` like markdown-it-mark: `==` opens only before a non-space and closes only after one, so
/// `pid == 0 … pid == -1` stays as written. A highlight may span emphasis, links or code of the same parent.
fn highlight(children: &[Node], source: &str, mark: &str, edits: &mut Edits) {
    let mut open: Option<usize> = None;
    let first = children.first().map_or(0, |node| span(node).start);
    let last = children.last().map_or(0, |node| span(node).end);
    for child in children {
        let Node::Text(_) = child else { continue };
        let range = span(child);
        let mut at = range.start;
        while let Some(found) = source.get(at..range.end).and_then(|text| text.find("==")) {
            let position = at + found;
            at = position + 2;
            let before = source[first..position].chars().next_back();
            let after = source[at..last].chars().next();
            let spaced = |c: Option<char>| c.is_none_or(char::is_whitespace);
            match open {
                Some(start) if !spaced(before) && position > start + 2 => {
                    edits.push((start..start + 2, format!("<mark style=\"background-color:{mark}\">")));
                    edits.push((position..at, "</mark>".to_owned()));
                    open = None;
                }
                None if !spaced(after) => open = Some(position),
                _ => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(source: &str) -> String {
        match blocks(source, "#ff0").as_slice() {
            [Block::Text(text)] => text.replace("<mark style=\"background-color:#ff0\">", "<mark>"),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_note_the_parser_cannot_read_is_shown_as_it_is() {
        let note = "2. ```\n- >     >  ~~~";
        assert_eq!(blocks(note, "#fff"), [Block::Text(note.into())]);
    }

    #[test]
    fn highlights_follow_the_web_rules() {
        assert_eq!(text("這是 ==重點== 喔"), "這是 <mark>重點</mark> 喔");
        assert_eq!(text("==有 **粗體** 的重點=="), "<mark>有 **粗體** 的重點</mark>");
        assert_eq!(text("**==都有==**"), "**<mark>都有</mark>**");
        assert_eq!(text("| a |\n| - |\n| ==格子== |"), "| a |\n| - |\n| <mark>格子</mark> |");
        for literal in [
            "若 pid == 0，而 pid == -1",
            "`a==b==c`",
            "$a==b==c$",
            "```\n==x==\n```",
            "只有 ==開頭",
            "a **==b** c==",
            "a ==== b",
        ] {
            assert_eq!(text(literal), literal);
        }
    }

    #[test]
    fn details_fold_and_nest() {
        let source = "前\n\n<details open>\n<summary>**看** 答案</summary>\n\n==內容==\n\n<details><summary>裡面</summary>深</details>\n\n</details>\n\n後";
        let found = blocks(source, "#ff0");
        let [Block::Text(before), Block::Details { summary, open: true, body }, Block::Text(after)] = &found[..] else {
            panic!("{found:?}")
        };
        assert_eq!((before.trim(), summary.as_str(), after.trim()), ("前", "看 答案", "後"));
        let [Block::Text(inner), Block::Details { summary, open: false, body }] = &body[..] else { panic!("{body:?}") };
        assert!(inner.contains("</mark>"), "{inner}");
        assert_eq!((summary.as_str(), body.len()), ("裡面", 1));
    }

    #[test]
    fn details_in_code_are_text() {
        let source = "```html\n<details>\n</details>\n```";
        assert_eq!(text(source), source);
        assert!(matches!(blocks("<details>\n沒關", "#ff0")[..], [Block::Details { .. }]));
    }

    #[test]
    fn raw_html_is_reduced_to_text() {
        assert_eq!(text("a <span style=\"x\">b</span> <kbd>c</kbd> <u onclick=x>d</u>"), "a b <kbd>c</kbd> <u>d</u>");
        assert_eq!(text("a <script>alert(1)</script> b"), "a  b");
        assert_eq!(text("前\n\n<div>\n<iframe src=x>y</iframe>內容\n</div>").trim(), "前\n\n\n內容");
    }
}
