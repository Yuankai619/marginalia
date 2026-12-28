//! What keys do in the note editor, as in the web one (CodeMirror's default, history and Markdown keymaps).
//! Offsets are UTF-8 bytes. `tests/editor_keys.json` has what the web editor answered to each of these keys.

use std::ops::Range;

use crate::{
    blocks::{Blocks, Kind},
    edit::{Edit, line_start},
    note::parse,
};
use markdown::mdast::Node;

const INDENT: usize = 2;
const TAB: usize = 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Towards {
    Up,
    Down,
}

/// Enter: goes on with the list or quote the cursor is in, or ends it on an empty item.
pub fn enter(doc: &str, selection: Range<usize>) -> Edit {
    let continued = if selection.is_empty() { continue_markup(doc, selection.start) } else { None };
    continued.filter(|edit| keeps_text(doc, edit)).unwrap_or_else(|| new_line(doc, selection))
}

/// A new line as far in as this one.
pub fn new_line(doc: &str, selection: Range<usize>) -> Edit {
    let Range { start: mut from, end: mut to } = selection;
    let line = line_at(doc, from);
    let indent = " ".repeat(columns(leading_space(&doc[line.clone()])));
    let within = from == to
        && ["()", "[]", "{}"]
            .iter()
            .any(|pair| doc[..from].ends_with(&pair[..1]) && doc[from..].starts_with(&pair[1..]));
    if to < line.end {
        to += leading_space(&doc[to..line.end]).len();
    }
    let text = if within {
        format!("\n{indent}\n{indent}")
    } else {
        // The web editor takes the space before the cursor away on the first line, and further down on blank ones.
        let start = cut(&doc[line.clone()], doc[..from].chars().count());
        if doc[line.start..line.start + start].trim().is_empty() {
            from = line.start;
        }
        format!("\n{indent}")
    };
    let cursor = from + 1 + indent.len();
    Edit { range: from..to, text, select: cursor..cursor }
}

/// A new line below this one, wherever the cursor is in it.
pub fn line_below(doc: &str, selection: Range<usize>) -> Edit {
    let end = line_at(doc, selection.end).end;
    new_line(doc, end..end)
}

/// Tab. Puts the cursor's line, or all the selected ones, further in.
pub fn indent(doc: &str, selection: Range<usize>) -> Edit {
    let changes = selected_lines(doc, &selection)
        .into_iter()
        .map(|line| (line.start..line.start, " ".repeat(INDENT)))
        .collect::<Vec<_>>();
    let select = moved(&changes, selection.start, true)..moved(&changes, selection.end, true);
    merge(doc, changes, select).unwrap_or_else(|| nothing(0..0))
}

/// Shift+Tab. `None` when no line can go back.
pub fn outdent(doc: &str, selection: Range<usize>) -> Option<Edit> {
    let changes = selected_lines(doc, &selection)
        .into_iter()
        .filter_map(|line| {
            let space = leading_space(&doc[line.clone()]);
            let less = " ".repeat(columns(space).saturating_sub(INDENT));
            let keep = space.bytes().zip(less.bytes()).take_while(|(a, b)| a == b).count();
            (!space.is_empty()).then(|| (line.start + keep..line.start + space.len(), less[keep..].to_owned()))
        })
        .collect::<Vec<_>>();
    let select = moved(&changes, selection.start, true)..moved(&changes, selection.end, true);
    merge(doc, changes, select)
}

/// Swaps the selected lines with the one next to them.
pub fn move_lines(doc: &str, selection: Range<usize>, towards: Towards) -> Option<Edit> {
    let block = selected_block(doc, &selection);
    let lines = &doc[block.clone()];
    match towards {
        Towards::Up => {
            let other = line_at(doc, block.start.checked_sub(1)?);
            let by = other.len() + 1;
            Some(Edit {
                text: format!("{lines}\n{}", &doc[other.clone()]),
                range: other.start..block.end,
                select: selection.start - by..selection.end - by,
            })
        }
        Towards::Down => {
            if block.end == doc.len() {
                return None;
            }
            let other = line_at(doc, block.end + 1);
            let place = |at: usize| (at + other.len() + 1).min(doc.len());
            Some(Edit {
                text: format!("{}\n{lines}", &doc[other.clone()]),
                range: block.start..other.end,
                select: place(selection.start)..place(selection.end),
            })
        }
    }
}

/// Repeats the selected lines. The selection goes to the copy on the side of `towards`.
pub fn copy_lines(doc: &str, selection: Range<usize>, towards: Towards) -> Edit {
    let block = selected_block(doc, &selection);
    let lines = &doc[block.clone()];
    match towards {
        Towards::Up => {
            let changes = [(block.end..block.end, format!("\n{lines}"))];
            Edit {
                select: moved(&changes, selection.start, !selection.is_empty())..moved(&changes, selection.end, false),
                range: block.end..block.end,
                text: format!("\n{lines}"),
            }
        }
        Towards::Down => {
            let by = lines.len() + 1;
            Edit {
                range: block.start..block.start,
                text: format!("{lines}\n"),
                select: selection.start + by..selection.end + by,
            }
        }
    }
}

/// Deletes the selected lines. The cursor, which is at `head`, goes to the line below.
pub fn delete_lines(doc: &str, selection: Range<usize>, head: usize) -> Edit {
    let block = selected_block(doc, &selection);
    let range = if block.start > 0 { block.start - 1..block.end } else { 0..(block.end + 1).min(doc.len()) };
    let line = line_at(doc, head);
    let below = if line.end < doc.len() {
        let next = line_at(doc, line.end + 1);
        let column = doc[line.start..head].chars().count();
        doc[next.clone()].char_indices().nth(column).map_or(next.end, |(at, _)| next.start + at)
    } else {
        doc.len()
    };
    let cursor = moved(&[(range.clone(), String::new())], below, false);
    Edit { range, text: String::new(), select: cursor..cursor }
}

/// The selected lines with the line break after them.
pub fn whole_lines(doc: &str, selection: &Range<usize>) -> Range<usize> {
    let block = selected_block(doc, selection);
    block.start..(block.end + 1).min(doc.len())
}

/// Makes the selected lines a comment, or takes the comment around them away.
pub fn comment_lines(doc: &str, selection: Range<usize>) -> Edit {
    let block = selected_block(doc, &selection);
    let first = line_at(doc, block.start);
    let range = block.start + leading_space(&doc[first]).len()..block.end;
    comment(doc, range, selection)
}

/// The same for exactly what is selected.
pub fn comment_selection(doc: &str, selection: Range<usize>) -> Edit {
    comment(doc, selection.clone(), selection)
}

fn comment(doc: &str, range: Range<usize>, selection: Range<usize>) -> Edit {
    const OPEN: &str = "<!--";
    const CLOSE: &str = "-->";
    /// How much space there may be between a selection and the comment it is in.
    const MARGIN: usize = 50;
    let space = |text: &str| text.len() - text.trim_end().len();
    // The space next to a mark goes with it, however wide it is.
    let wide = |space: Option<char>| space.filter(|space| space.is_whitespace()).map_or(0, char::len_utf8);
    let (before, inside, after) = (&doc[..range.start], &doc[range.clone()], &doc[range.end..]);
    let (space_before, space_after) = (space(before), leading_space(after).len());
    let around = space_before + OPEN.len() <= MARGIN
        && space_after + CLOSE.len() <= MARGIN
        && before.trim_end().ends_with(OPEN)
        && after.trim_start().starts_with(CLOSE);
    let changes = if around {
        let open = range.start - space_before;
        let close = range.end + space_after;
        vec![
            (open - OPEN.len()..open + wide(doc[open..range.start].chars().next()), String::new()),
            (close - wide(doc[range.end..close].chars().next_back())..close + CLOSE.len(), String::new()),
        ]
    } else if let Some(text) =
        inside.trim().strip_prefix(OPEN).and_then(|text| text.strip_suffix(CLOSE)).filter(|text| !text.is_empty())
    {
        let open = range.start + leading_space(inside).len();
        let close = range.end - space(inside);
        let head = wide(text.chars().next());
        let tail = if text.trim().is_empty() { 0 } else { wide(text.chars().next_back()) };
        vec![(open..open + OPEN.len() + head, String::new()), (close - CLOSE.len() - tail..close, String::new())]
    } else {
        vec![(range.start..range.start, format!("{OPEN} ")), (range.end..range.end, format!(" {CLOSE}"))]
    };
    let select = if selection.is_empty() {
        let cursor = moved(&changes, selection.start, false);
        cursor..cursor
    } else {
        moved(&changes, selection.start, true)..moved(&changes, selection.end, false)
    };
    merge(doc, changes, select).unwrap_or_else(|| nothing(selection))
}

/// What pasting `text` over a selection does if it is an address: the selected words become a link to it.
pub fn link(doc: &str, selection: Range<usize>, text: &str) -> Option<Edit> {
    let address = text.trim();
    let known = ["http://", "https://", "mailto:", "xmpp:", "www."].iter().any(|start| address.starts_with(start));
    let selected = &doc[selection.clone()];
    if selected.is_empty() || !known || address.contains(char::is_whitespace) || !plain(doc, &selection) {
        return None;
    }
    let scheme = if address.starts_with("www.") { "https://" } else { "" };
    let start = selection.start + 1;
    Some(Edit {
        text: format!("[{selected}]({scheme}{address})"),
        select: start..start + selected.len(),
        range: selection,
    })
}

/// Whether `range` is running text: in one paragraph or heading, with no markup in it or right next to it.
fn plain(doc: &str, range: &Range<usize>) -> bool {
    // Spaces at the ends of a paragraph are not in its text.
    let words = doc[range.clone()].trim_end_matches([' ', '\t']);
    let start = range.end.min(range.start + words.len() - words.trim_start_matches([' ', '\t']).len());
    let range = &(start..range.start + words.len());
    if range.is_empty() {
        return false;
    }
    let Some(mut node) = parse(doc, &markdown::ParseOptions::default()) else {
        return false;
    };
    let mut quoted = false;
    loop {
        quoted |= matches!(node, Node::Blockquote(_));
        let prose = matches!(node, Node::Paragraph(_) | Node::Heading(_));
        if matches!(node, Node::Link(_) | Node::LinkReference(_)) {
            return false;
        }
        let Some(children) = node.children() else {
            return false;
        };
        let place = |node: &Node| node.position().map_or(0..0, |at| at.start.offset..at.end.offset);
        let Some(at) = children.iter().position(|child| {
            let child = place(child);
            child.start <= range.start && range.end <= child.end
        }) else {
            return false;
        };
        let text = place(&children[at]);
        if matches!(children[at], Node::Text(_)) {
            let clear_before = range.start > text.start || (prose && at == 0 && !doc[..text.start].ends_with('>'));
            let clear_after = range.end < text.end || (prose && at + 1 == children.len());
            // The next line of a quote begins with its mark.
            let one_line = !quoted || !doc[range.clone()].contains('\n');
            return clear_before && clear_after && one_line && !marked(doc, &text, range);
        }
        node = children[at].clone();
    }
}

/// Whether `\*`, `&amp;` or words in brackets in `text` touch `range`.
fn marked(doc: &str, text: &Range<usize>, range: &Range<usize>) -> bool {
    let touches = |from: usize, to: usize| from <= range.end && range.start <= to;
    let mut at = text.start;
    let mut brackets = Vec::new();
    while at < text.end {
        let rest = &doc[at..text.end];
        let next = rest.as_bytes().get(1);
        let length = if rest.starts_with('\\') && next.is_some_and(u8::is_ascii_punctuation) {
            2
        } else if let Some(name) = rest.strip_prefix('&') {
            let name = name.trim_start_matches('#');
            let name = name.len() - name.trim_start_matches(|char: char| char.is_ascii_alphanumeric()).len();
            rest.find(';').filter(|&end| name > 0 && end <= name + 2).map_or(0, |end| end + 1)
        } else {
            0
        };
        let bracketed = match rest.as_bytes()[0] {
            b'[' => {
                brackets.push(at);
                false
            }
            b']' => brackets.pop().is_some_and(|from| touches(from, at + 1)),
            _ => false,
        };
        if bracketed || (length > 0 && touches(at, at + length)) {
            return true;
        }
        at += length.max(rest.chars().next().map_or(1, char::len_utf8));
    }
    false
}

// ---- lists and quotes ---------------------------------------------------------------------------------------------

/// The marker of a list item or quote, at these columns of the line it begins on.
struct Context {
    /// The list, or the quote itself.
    node: usize,
    item: Option<usize>,
    from: usize,
    to: usize,
    before: String,
    after: String,
    mark: String,
}

impl Context {
    /// Spaces instead of the marker. A quote keeps its `>`.
    fn blank(&self, width: Option<usize>, trailing: bool) -> String {
        let mut text = self.before.clone();
        if self.item.is_none() {
            text.push('>');
        }
        let fill = |text: &mut String, to: usize| text.extend(std::iter::repeat_n(' ', to.saturating_sub(text.len())));
        if let Some(width) = width {
            fill(&mut text, width);
        } else {
            fill(&mut text, (self.to - self.from).saturating_sub(self.after.len()));
            if trailing {
                text.push_str(&self.after);
            }
        }
        text
    }

    fn marker(&self, doc: &str, blocks: &Blocks, add: usize) -> String {
        let number = match self.item {
            Some(item) if blocks[self.node].kind == Kind::Numbers => (number(doc, blocks, item).1 + add).to_string(),
            _ => String::new(),
        };
        format!("{}{number}{}{}", self.before, self.mark, self.after)
    }
}

/// The lists and quotes `node` is in, the outermost first.
fn contexts(doc: &str, blocks: &Blocks, node: usize) -> Vec<Context> {
    let mut nodes = Vec::new();
    let mut current = node;
    while current != 0 {
        match blocks[current].kind {
            Kind::Fence => return Vec::new(),
            Kind::Item | Kind::Quote => nodes.push(current),
            _ => {}
        }
        current = blocks[current].parent;
    }
    nodes.into_iter().rev().filter_map(|node| context(doc, blocks, node)).collect()
}

fn context(doc: &str, blocks: &Blocks, node: usize) -> Option<Context> {
    let block = &blocks[node];
    let line = line_at(doc, block.from);
    let from = block.from - line.start;
    let text = &doc[block.from..line.end];
    let rest = text.trim_start_matches(' ');
    let before = &text[..text.len() - rest.len()];
    if block.kind == Kind::Quote {
        let rest = rest.strip_prefix('>')?;
        let after = if rest.starts_with(' ') { " " } else { "" };
        return Some(Context {
            node,
            item: None,
            from,
            to: from + before.len() + 1 + after.len(),
            before: String::new(),
            after: after.into(),
            mark: ">".into(),
        });
    }
    let numbered = blocks[block.parent].kind == Kind::Numbers;
    let digits = if numbered { rest.bytes().take_while(u8::is_ascii_digit).count() } else { 0 };
    let mut mark = rest.get(digits..digits + 1)?.to_owned();
    let mut rest = &rest[digits + 1..];
    if !numbered && let Some((task, after)) = task(rest) {
        mark.push_str(&task);
        rest = after;
    }
    let mut spaces = rest.len() - rest.trim_start_matches(' ').len();
    let to = text.len() - rest.len() + spaces;
    if !numbered && spaces == 0 {
        return None;
    }
    // That far behind the marker it is code, except for one space.
    let code = if spaces > 4 || (numbered && spaces == 4) { 4 } else { 0 };
    spaces -= code;
    Some(Context {
        node: block.parent,
        item: Some(node),
        from,
        to: from + to - code,
        before: before.into(),
        after: " ".repeat(spaces),
        mark,
    })
}

/// Where the markup of each of `contexts` is on `line`, up to the first one the line does not go on with. The lines of
/// a quote may each have a different space around the `>`, so what one of them has is not where another has it.
fn places(doc: &str, blocks: &Blocks, contexts: &[Context], line: &Range<usize>) -> Vec<Range<usize>> {
    let mut places = Vec::new();
    let mut at = line.start;
    for context in contexts {
        let begins = blocks[context.item.unwrap_or(context.node)].from;
        let rest = &doc[at.min(line.end)..line.end];
        let spaces = rest.len() - rest.trim_start_matches([' ', '\t']).len();
        let place = if begins > line.end {
            break;
        } else if begins >= line.start {
            line.start + context.from..line.start + context.to
        } else if context.item.is_some() {
            at..at + spaces.min(context.to - context.from)
        } else if let Some(after) = rest[spaces..].strip_prefix('>') {
            at + spaces..at + spaces + 1 + usize::from(after.starts_with(' '))
        } else {
            break;
        };
        at = place.end;
        places.push(place);
    }
    places
}

/// The ` [x]` behind a bullet, unticked, and what comes after it.
fn task(text: &str) -> Option<(String, &str)> {
    let rest = text.trim_start_matches(' ');
    let spaces = text.len() - rest.len();
    let after = ["[ ]", "[x]", "[X]"].iter().find_map(|mark| rest.strip_prefix(mark))?;
    ((1..=4).contains(&spaces) && after.starts_with(' ')).then(|| (format!("{}[ ]", &text[..spaces]), after))
}

/// Where the number of an item is, and what it is.
fn number(doc: &str, blocks: &Blocks, item: usize) -> (Range<usize>, usize) {
    let text = &doc[blocks[item].from..blocks[item].to];
    let start = blocks[item].from + leading_space(text).len();
    let digits = doc[start..].bytes().take_while(u8::is_ascii_digit).count();
    (start..start + digits, doc[start..start + digits].parse().unwrap_or(0))
}

/// Counts the items after `item` on, as long as they are in order.
fn renumber(doc: &str, blocks: &Blocks, item: usize, less: usize, changes: &mut Vec<(Range<usize>, String)>) {
    let mut previous = None;
    for item in blocks.items(blocks[item].parent).skip_while(|&other| other != item) {
        let (range, number) = number(doc, blocks, item);
        if let Some(previous) = previous {
            if number != previous + 1 {
                return;
            }
            changes.push((range, (number + 1).saturating_sub(less).to_string()));
        }
        previous = Some(number);
    }
}

/// Whether there are blank lines between the items.
fn loose(doc: &str, blocks: &Blocks, list: usize) -> bool {
    let mut items = blocks.items(list);
    let (Some(first), Some(second)) = (items.next(), items.next()) else {
        return false;
    };
    let end = blocks[first].to;
    let empty = only_quotes(&doc[line_at(doc, end)]);
    let breaks = doc[end..blocks[second].from.max(end)].matches('\n').count();
    breaks > usize::from(!empty)
}

fn only_quotes(text: &str) -> bool {
    text.chars().all(|char| char.is_whitespace() || char == '>')
}

/// The markup of a blank line between two items.
fn blank_line(contexts: &[Context], line: &str) -> String {
    let mut text = String::new();
    for (at, context) in contexts.iter().enumerate().take(contexts.len().saturating_sub(1)) {
        let last = at + 2 == contexts.len();
        let width = (!last).then(|| columns(&line[..cut(line, contexts[at + 1].from)]).saturating_sub(text.len()));
        text.push_str(&context.blank(width, !last));
    }
    text
}

fn continue_markup(doc: &str, at: usize) -> Option<Edit> {
    let blocks = Blocks::of(doc);
    let around = &blocks[blocks.at(at)];
    if around.kind == Kind::Html && at < around.to {
        return None;
    }
    let range = line_at(doc, at);
    let line = &doc[range.clone()];
    let before = &line[..at - range.start];
    let column = before.chars().count();
    let mut contexts = contexts(doc, &blocks, blocks.at(at));
    while contexts.last().is_some_and(|context| context.from > column) {
        contexts.pop();
    }
    let inner = contexts.last()?;
    let places = places(doc, &blocks, &contexts, &range);
    let place = |context: usize| places.get(context).cloned();
    let here = place(contexts.len() - 1);
    let marked = match &here {
        Some(here) if inner.item.is_none() => here.start < at,
        _ => inner.to - inner.after.len() <= column,
    };
    if !marked {
        return None;
    }
    let numbered = blocks[inner.node].kind == Kind::Numbers;
    if let Some(item) = inner.item {
        let (marker, content) = line.split_at(cut(line, inner.to));
        let empty = content.trim().is_empty();
        if empty && blocks[item].from < range.start && !only_quotes(marker) {
            return None;
        }
        if empty {
            let mut items = blocks.items(inner.node);
            let first = items.next().is_some_and(|first| blocks[first].to >= at);
            let later = items.next().is_some_and(|second| blocks[second].to < at);
            let apart = range.start > 0 && only_quotes(&doc[line_at(doc, range.start - 1)]);
            if !(first || later || apart) {
                // The second item of a list: first the list gets blank lines, as someone may want paragraphs in it.
                let text = blank_line(&contexts, line) + "\n";
                let cursor = at + text.len();
                return Some(Edit { range: range.start..range.start, text, select: cursor..cursor });
            }
            let outer = contexts.len().checked_sub(2);
            let nested = outer.map(|outer| &contexts[outer]).filter(|outer| outer.item.is_some());
            let from = match outer {
                Some(outer) if nested.is_some() => place(outer)?.start,
                Some(outer) => place(outer)?.end,
                None => range.start,
            };
            let marker = nested.map_or(String::new(), |outer| outer.marker(doc, &blocks, 1));
            let cursor = from + marker.len();
            let mut changes = vec![(from..at, marker)];
            if numbered {
                renumber(doc, &blocks, item, 2, &mut changes);
            }
            if let Some(outer) = nested.filter(|outer| blocks[outer.node].kind == Kind::Numbers) {
                renumber(doc, &blocks, outer.item?, 0, &mut changes);
            }
            return merge(doc, changes, cursor..cursor);
        }
    } else if let Some(here) = here.filter(|here| range.start > 0 && doc[here.end..range.end].trim().is_empty()) {
        let above = line_at(doc, range.start - 1);
        let quote = self::places(doc, &blocks, &contexts, &above).get(contexts.len() - 1).cloned();
        if let Some(quote) = quote.filter(|quote| doc[quote.end..above.end].trim().is_empty()) {
            // Two empty lines of a quote end it.
            let changes = vec![(quote.start..above.end, String::new()), (here.start..range.end, String::new())];
            let cursor = moved(&changes, at, false);
            return merge(doc, changes, cursor..cursor);
        }
    }
    let mut after = Vec::new();
    if let (true, Some(item)) = (numbered, inner.item) {
        renumber(doc, &blocks, item, 0, &mut after);
    }
    let continued = inner.item.is_some_and(|item| blocks[item].from < range.start);
    let markup = |char: char| char.is_whitespace() || char.is_ascii_digit() || ".)-+*>".contains(char);
    let markup = line.chars().take_while(|&char| markup(char)).count();
    let mut text = String::new();
    if !continued || markup >= inner.to {
        for (at, context) in contexts.iter().enumerate() {
            let next = contexts.get(at + 1);
            text += &if next.is_none() && !continued {
                context.marker(doc, &blocks, 1)
            } else {
                let width = next.map(|next| columns(&line[..cut(line, next.from)]).saturating_sub(text.len()));
                context.blank(width, true)
            };
        }
    }
    if loose(doc, &blocks, inner.node) {
        text = format!("{}\n{text}", blank_line(&contexts, line));
    }
    let from = range.start + before.trim_end().len();
    let cursor = from + 1 + text.len();
    let mut changes = vec![(from..at, format!("\n{text}"))];
    changes.append(&mut after);
    merge(doc, changes, cursor..cursor)
}

/// Backspace where it takes more than a character: a list or quote marker, or a step of indentation.
pub fn delete_back(doc: &str, at: usize) -> Option<Edit> {
    delete_markup(doc, at).filter(|edit| keeps_text(doc, edit)).or_else(|| {
        let before = &doc[line_start(doc, at)..at];
        let spaces = before.len() - before.trim_end_matches(' ').len();
        let width = columns(before) % INDENT;
        let step = spaces.min(if width == 0 { INDENT } else { width });
        let only_space = before.bytes().all(|byte| matches!(byte, b' ' | b'\t'));
        (only_space && step > 0).then(|| Edit {
            range: at - step..at,
            text: String::new(),
            select: at - step..at - step,
        })
    })
}

fn delete_markup(doc: &str, at: usize) -> Option<Edit> {
    let blocks = Blocks::of(doc);
    let range = line_at(doc, at);
    // A blank line below a list still belongs to it.
    let (mut node, mut scan) = (blocks.at(at), at);
    if blocks[node].kind == Kind::Mark {
        scan = blocks[node].from;
        node = blocks[node].parent;
    }
    while let Some(before) = blocks.before(node, scan) {
        match blocks[before].kind {
            Kind::Mark => scan = blocks[before].from,
            Kind::Numbers | Kind::Bullets => {
                node = *blocks[before].children.last()?;
                scan = blocks[node].to;
            }
            _ => break,
        }
    }
    let contexts = contexts(doc, &blocks, node);
    let inner = contexts.last()?;
    let place = places(doc, &blocks, &contexts, &range).get(contexts.len() - 1)?.clone();
    let here = inner.item.is_some_and(|item| range.start <= blocks[item].from);
    let end = if inner.item.is_none() {
        place.end
    } else if place.len() == inner.to - inner.from {
        place.end - inner.after.len().saturating_sub(1)
    } else {
        return None;
    };
    if at > end && doc[end..at].trim().is_empty() {
        return Some(Edit { range: end..at, text: String::new(), select: end..end });
    }
    let marker = &doc[range.start..place.end];
    if at != end || !(here || only_quotes(marker)) {
        return None;
    }
    let start = place.start;
    if inner.item.is_some_and(|item| blocks[inner.node].from < blocks[item].from)
        && !doc[place.clone()].trim().is_empty()
    {
        let text = inner.blank(Some(columns(marker) - columns(&doc[range.start..start])), true);
        let cursor = start + text.len();
        return Some(Edit { range: place, text, select: cursor..cursor });
    }
    (start < at).then(|| Edit { range: start..at, text: String::new(), select: start..start })
}

// ---- lines and changes --------------------------------------------------------------------------------------------

fn line_at(doc: &str, at: usize) -> Range<usize> {
    let start = line_start(doc, at);
    start..doc[at..].find('\n').map_or(doc.len(), |end| at + end)
}

fn leading_space(text: &str) -> &str {
    &text[..text.len() - text.trim_start_matches(|char: char| char.is_whitespace() && char != '\r').len()]
}

/// Where the character after the first `count` ones begins. Markup is counted in characters, text in bytes.
fn cut(text: &str, count: usize) -> usize {
    text.char_indices().nth(count).map_or(text.len(), |(at, _)| at)
}

/// How wide `text` is, tabs being up to four spaces.
fn columns(text: &str) -> usize {
    text.chars().fold(0, |width, char| width + if char == '\t' { TAB - width % TAB } else { 1 })
}

/// Every line with something of the selection in it.
fn selected_lines(doc: &str, selection: &Range<usize>) -> Vec<Range<usize>> {
    let mut lines = vec![line_at(doc, selection.start)];
    while let Some(line) = lines.last().filter(|line| line.end + 1 < selection.end) {
        lines.push(line_at(doc, line.end + 1));
    }
    lines
}

/// The same as one range.
fn selected_block(doc: &str, selection: &Range<usize>) -> Range<usize> {
    let lines = selected_lines(doc, selection);
    lines[0].start..lines[lines.len() - 1].end
}

fn nothing(selection: Range<usize>) -> Edit {
    Edit { range: selection.start..selection.start, text: String::new(), select: selection }
}

/// Whether `edit` leaves every character that cannot be part of a marker, and does not cut one in two.
fn keeps_text(doc: &str, edit: &Edit) -> bool {
    let written = |text: &str| {
        let markup = |char: &char| char.is_whitespace() || char.is_ascii_digit() || ">-+*.)[]xX".contains(*char);
        text.chars().filter(|char| !markup(char)).collect::<String>()
    };
    doc.get(edit.range.clone()).is_some_and(|replaced| written(replaced) == written(&edit.text))
}

/// One edit for changes in different places, so that undo takes them back together.
fn merge(doc: &str, changes: Vec<(Range<usize>, String)>, select: Range<usize>) -> Option<Edit> {
    let range = changes.first()?.0.start..changes.last()?.0.end;
    let mut text = String::new();
    let mut from = range.start;
    for (replaced, new) in changes {
        text.push_str(doc.get(from..replaced.start)?);
        text.push_str(&new);
        from = replaced.end;
    }
    Some(Edit { range, text, select })
}

/// Where `at` is after `changes`; `behind` what is written exactly there.
fn moved(changes: &[(Range<usize>, String)], at: usize, behind: bool) -> usize {
    let mut place = at;
    for (range, text) in changes {
        if range.end < at || (range.end == at && (behind || !range.is_empty())) {
            place = place - range.len() + text.len();
        } else if range.start < at {
            return place - (at - range.start) + if behind { text.len() } else { 0 };
        } else {
            break;
        }
    }
    place
}
