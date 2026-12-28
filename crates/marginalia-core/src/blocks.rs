//! The lists and quotes of a Markdown text, and where each ends while it is being written. Follows the block rules of
//! `@lezer/markdown`, which the web editor goes by; a renderer's parser leaves out half-typed markers and trailing
//! spaces. Offsets are UTF-8 bytes, and markup is ASCII.

use std::ops::Range;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Document,
    Quote,
    Bullets,
    Numbers,
    Item,
    /// The `-`, `1.` or `>` itself.
    Mark,
    Fence,
    Html,
    /// Anything else, which has no blocks in it.
    Text,
}

#[derive(Debug)]
pub struct Block {
    pub kind: Kind,
    pub from: usize,
    pub to: usize,
    pub parent: usize,
    pub children: Vec<usize>,
    /// How far an item's text is indented, or the character a list is marked with.
    value: usize,
    blank_first_line: bool,
}

pub struct Blocks(Vec<Block>);

impl std::ops::Index<usize> for Blocks {
    type Output = Block;

    fn index(&self, at: usize) -> &Block {
        &self.0[at]
    }
}

impl Blocks {
    pub fn of(doc: &str) -> Self {
        let mut parser = Parser {
            doc,
            start: 0,
            at_end: false,
            line: Line::default(),
            blocks: vec![Block {
                kind: Kind::Document,
                from: 0,
                to: 0,
                parent: 0,
                children: Vec::new(),
                value: 0,
                blank_first_line: false,
            }],
            stack: vec![0],
        };
        parser.read_line();
        while parser.advance() {}
        while parser.stack.len() > 1 {
            parser.finish();
        }
        parser.blocks[0].to = doc.len();
        Self(parser.blocks)
    }

    /// The innermost block with text before `at`.
    pub fn at(&self, at: usize) -> usize {
        let mut found = 0;
        while let Some(child) =
            self[found].children.iter().copied().find(|&child| self[child].from < at && at <= self[child].to)
        {
            found = child;
        }
        found
    }

    /// The last block in `parent` that starts before `at`.
    pub fn before(&self, parent: usize, at: usize) -> Option<usize> {
        self[parent].children.iter().copied().rfind(|&child| self[child].from < at)
    }

    pub fn items(&self, list: usize) -> impl Iterator<Item = usize> + '_ {
        self[list].children.iter().copied().filter(|&child| self[child].kind == Kind::Item)
    }
}

#[derive(Default)]
struct Line<'a> {
    text: &'a [u8],
    /// Where the text begins behind the markup of the blocks it continues.
    base: usize,
    base_indent: usize,
    /// How many of the open blocks it continues.
    depth: usize,
    /// The `>` of quotes it continues.
    marks: Vec<usize>,
    /// The next character that is not a space.
    pos: usize,
    indent: usize,
}

fn space(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t' | b'\r')
}

impl Line<'_> {
    fn next(&self) -> u8 {
        self.text.get(self.pos).copied().unwrap_or(0)
    }

    fn blank(&self) -> bool {
        self.pos == self.text.len()
    }

    fn skip_space(&self, from: usize) -> usize {
        let from = from.min(self.text.len());
        from + self.text[from..].iter().take_while(|&&byte| space(byte)).count()
    }

    fn indent_at(&self, to: usize, from: usize, indent: usize) -> usize {
        self.text.get(from..to).unwrap_or_default().iter().fold(indent, |indent, &byte| widen(indent, byte))
    }

    fn forward(&mut self) {
        if self.base > self.pos || self.depth == 0 {
            let pos = self.skip_space(self.base);
            self.indent = self.indent_at(pos, self.pos, self.indent);
            self.pos = pos;
        }
    }

    fn move_base(&mut self, to: usize) {
        self.base = to;
        self.base_indent = self.indent_at(to, self.pos, self.indent);
    }

    fn move_base_column(&mut self, column: usize) {
        self.base_indent = column;
        let mut indent = 0;
        self.base = self
            .text
            .iter()
            .take_while(|&&byte| {
                let inside = indent < column;
                indent = widen(indent, byte);
                inside
            })
            .count();
    }

    /// How many of `mark` stand at `pos`.
    fn run(&self, mark: u8) -> usize {
        self.text[self.pos..].iter().take_while(|&&byte| byte == mark).count()
    }

    fn fence(&self) -> Option<usize> {
        let mark = self.next();
        let length = self.run(mark);
        let fence = matches!(mark, b'`' | b'~')
            && length >= 3
            && !(mark == b'`' && self.text[self.pos + length..].contains(&b'`'));
        fence.then_some(length)
    }

    fn heading(&self) -> bool {
        let length = self.run(b'#');
        (1..=6).contains(&length) && self.text.get(self.pos + length).is_none_or(|&byte| space(byte))
    }

    fn setext(&self) -> bool {
        let mark = self.next();
        matches!(mark, b'-' | b'=')
            && self.indent < self.base_indent + 4
            && self.skip_space(self.pos + self.run(mark)) == self.text.len()
    }

    fn rule(&self) -> bool {
        let mark = self.next();
        let rest = &self.text[self.pos..];
        matches!(mark, b'*' | b'-' | b'_')
            && rest.iter().all(|&byte| byte == mark || space(byte))
            && rest.iter().filter(|&&byte| byte == mark).count() >= 3
    }

    /// The column where the text of an item begins whose marker ends at `pos`.
    fn item_indent(&self, pos: usize) -> usize {
        let after = self.indent_at(pos, self.pos, self.indent);
        let skipped = self.skip_space(pos);
        let indented = self.indent_at(skipped, pos, after);
        if indented >= after + 5 || skipped == self.text.len() { after + 1 } else { indented }
    }

    fn html(&self, breaking: bool) -> Option<HtmlEnd> {
        let rest = std::str::from_utf8(&self.text[self.pos..]).ok()?;
        let tag = rest.strip_prefix('<')?;
        if tag.starts_with("!--") {
            return Some(HtmlEnd::Text("-->"));
        }
        let name = tag.strip_prefix('/').unwrap_or(tag);
        let length = name.bytes().take_while(|byte| byte.is_ascii_alphanumeric() || *byte == b'-').count();
        let (name, after) = name.split_at(length);
        let name = name.to_ascii_lowercase();
        let ends = after.is_empty() || after.starts_with(|next: char| next.is_whitespace() || next == '>');
        if let (Some(&(_, end)), true, false) =
            (RAW_TAGS.iter().find(|(raw, _)| *raw == name), ends, tag.starts_with('/'))
        {
            return Some(HtmlEnd::Text(end));
        }
        if BLOCK_TAGS.contains(&name.as_str()) && (ends || after.starts_with("/>")) {
            return Some(HtmlEnd::Blank);
        }
        // Any other tag, if it is alone on the line.
        let alone = name.starts_with(|first: char| first.is_ascii_alphabetic())
            && after.starts_with(|next: char| next.is_whitespace() || matches!(next, '>' | '/'))
            && after.trim_end().ends_with('>')
            && after.matches(['<', '>']).count() == 1;
        (alone && !breaking).then_some(HtmlEnd::Blank)
    }
}

fn widen(indent: usize, byte: u8) -> usize {
    indent + if byte == b'\t' { 4 - indent % 4 } else { 1 }
}

#[derive(Clone, Copy)]
enum HtmlEnd {
    Blank,
    Text(&'static str),
}

impl HtmlEnd {
    fn is_in(self, line: &[u8]) -> bool {
        let line = String::from_utf8_lossy(line);
        match self {
            Self::Blank => line.trim().is_empty(),
            Self::Text(end) => line.to_ascii_lowercase().contains(end),
        }
    }
}

const RAW_TAGS: [(&str, &str); 4] =
    [("script", "</script>"), ("pre", "</pre>"), ("style", "</style>"), ("textarea", "</textarea>")];
#[rustfmt::skip]
const BLOCK_TAGS: [&str; 62] = [
    "address", "article", "aside", "base", "basefont", "blockquote", "body", "caption", "center", "col", "colgroup",
    "dd", "details", "dialog", "dir", "div", "dl", "dt", "fieldset", "figcaption", "figure", "footer", "form", "frame",
    "frameset", "h1", "h2", "h3", "h4", "h5", "h6", "head", "header", "hr", "html", "iframe", "legend", "li", "link",
    "main", "menu", "menuitem", "nav", "noframes", "ol", "optgroup", "option", "p", "param", "section", "source",
    "summary", "table", "tbody", "td", "tfoot", "th", "thead", "title", "tr", "track", "ul",
];

struct Parser<'a> {
    doc: &'a str,
    /// Where the current line begins.
    start: usize,
    at_end: bool,
    line: Line<'a>,
    blocks: Vec<Block>,
    /// The blocks that are still open, the document first.
    stack: Vec<usize>,
}

impl Parser<'_> {
    fn top(&self) -> usize {
        self.stack[self.stack.len() - 1]
    }

    fn line_end(&self) -> usize {
        self.start + self.line.text.len()
    }

    fn previous_line_end(&self) -> usize {
        if self.at_end { self.start } else { self.start - 1 }
    }

    fn next_line(&mut self) -> bool {
        self.start = self.line_end();
        self.at_end = self.start >= self.doc.len();
        if !self.at_end {
            self.start += 1;
        }
        self.read_line();
        !self.at_end
    }

    /// Reads the line at `start`, past the markup of the open blocks it continues.
    fn read_line(&mut self) {
        let text = if self.at_end { "" } else { self.doc[self.start..].split('\n').next().unwrap_or_default() };
        self.line = Line { text: text.as_bytes(), ..Line::default() };
        self.line.forward();
        self.line.depth = 1;
        while self.line.depth < self.stack.len() {
            let continues = self.continues(self.stack[self.line.depth]);
            self.line.forward();
            if !continues {
                break;
            }
            self.line.depth += 1;
        }
    }

    fn continues(&mut self, at: usize) -> bool {
        let top = self.top();
        let line = &mut self.line;
        let block = &mut self.blocks[at];
        match block.kind {
            Kind::Quote => {
                if line.next() != b'>' {
                    return false;
                }
                line.marks.push(self.start + line.pos);
                let wide = line.text.get(line.pos + 1).is_some_and(|&byte| space(byte));
                line.move_base(line.pos + if wide { 2 } else { 1 });
                block.to = self.start + line.text.len();
                true
            }
            Kind::Item => {
                let outside = if line.blank() {
                    block.blank_first_line && block.children.len() == 1
                } else {
                    line.indent < line.base_indent + block.value
                };
                if !outside {
                    line.move_base_column(line.base_indent + block.value);
                }
                !outside
            }
            Kind::Bullets | Kind::Numbers => {
                let (kind, value) = (block.kind, block.value);
                let line = &self.line;
                if line.blank()
                    || (at != top && line.indent >= self.blocks[self.stack[line.depth + 1]].value + line.base_indent)
                {
                    return true;
                }
                if line.indent >= line.base_indent + 4 {
                    return false;
                }
                let size = if kind == Kind::Numbers { self.number(false) } else { self.bullet(false) };
                size.is_some_and(|size| {
                    (kind == Kind::Numbers || !line.rule()) && usize::from(line.text[line.pos + size - 1]) == value
                })
            }
            _ => true,
        }
    }

    fn inside(&self, kind: Kind) -> bool {
        self.stack.iter().any(|&at| self.blocks[at].kind == kind)
    }

    /// The length of a bullet; `breaking` when it would end a paragraph.
    fn bullet(&self, breaking: bool) -> Option<usize> {
        let line = &self.line;
        let bullet = matches!(line.next(), b'-' | b'+' | b'*')
            && line.text.get(line.pos + 1).is_none_or(|&byte| space(byte))
            && (!breaking || self.inside(Kind::Bullets) || line.skip_space(line.pos + 2) < line.text.len());
        bullet.then_some(1)
    }

    fn number(&self, breaking: bool) -> Option<usize> {
        let line = &self.line;
        let digits = line.text[line.pos..].iter().take_while(|byte| byte.is_ascii_digit()).count();
        let end = line.pos + digits;
        let number = (1..=9).contains(&digits)
            && matches!(line.text.get(end), Some(b'.' | b')'))
            && line.text.get(end + 1).is_none_or(|&byte| space(byte))
            && (!breaking
                || self.inside(Kind::Numbers)
                || (line.skip_space(end + 1) < line.text.len() && digits == 1 && line.next() == b'1'));
        number.then_some(digits + 1)
    }

    fn ends_paragraph(&self) -> bool {
        let line = &self.line;
        let underline = line.next() == b'-' && line.setext() && line.depth == self.stack.len();
        line.heading()
            || line.fence().is_some()
            || line.next() == b'>'
            || self.bullet(true).is_some()
            || self.number(true).is_some()
            || (line.rule() && !underline)
            || line.html(true).is_some()
    }

    fn add(&mut self, kind: Kind, range: Range<usize>) -> usize {
        let parent = self.top();
        let at = self.blocks.len();
        self.blocks.push(Block {
            kind,
            from: range.start,
            to: range.end,
            parent,
            children: Vec::new(),
            value: 0,
            blank_first_line: false,
        });
        self.blocks[parent].children.push(at);
        at
    }

    fn open(&mut self, kind: Kind, from: usize, value: usize) {
        let at = self.add(kind, self.start + from..self.line_end());
        self.blocks[at].value = value;
        self.stack.push(at);
    }

    fn finish(&mut self) {
        if let Some(at) = self.stack.pop() {
            let inside = self.blocks[at].children.last().map_or(0, |&last| self.blocks[last].to);
            self.blocks[at].to = self.blocks[at].to.max(inside);
        }
    }

    fn open_item(&mut self, list: Kind, size: usize) {
        let mark = self.start + self.line.pos;
        if self.blocks[self.top()].kind != list {
            let value = self.line.text[self.line.pos + size - 1];
            self.open(list, self.line.base, value.into());
        }
        let indent = self.line.item_indent(self.line.pos + size);
        self.open(Kind::Item, self.line.base, indent - self.line.base_indent);
        self.add(Kind::Mark, mark..mark + size);
        self.line.move_base_column(indent);
        let item = self.top();
        self.blocks[item].blank_first_line = indent >= self.line.text.len();
    }

    /// Goes past one block without blocks in it. False at the end of the text.
    fn advance(&mut self) -> bool {
        loop {
            let mut marks = std::mem::take(&mut self.line.marks).into_iter().peekable();
            loop {
                let ended = (self.line.depth < self.stack.len()).then(|| self.blocks[self.top()].to);
                while let Some(mark) = marks.next_if(|&mark| ended.is_none_or(|end| mark < end)) {
                    self.add(Kind::Mark, mark..mark + 1);
                }
                if ended.is_none() {
                    break;
                }
                self.finish();
            }
            if !self.line.blank() {
                break;
            }
            if !self.next_line() {
                return false;
            }
        }
        loop {
            let from = self.start + self.line.pos;
            if self.line.indent >= self.line.base_indent + 4 {
                self.code(from);
                return true;
            } else if let Some(length) = self.line.fence() {
                self.fence(from, length);
                return true;
            } else if self.line.next() == b'>' {
                let pos = self.line.pos;
                let wide = self.line.text.get(pos + 1) == Some(&b' ');
                self.open(Kind::Quote, pos, 0);
                self.add(Kind::Mark, from..from + 1);
                self.line.move_base(pos + if wide { 2 } else { 1 });
            } else if self.line.rule() || self.line.heading() {
                // A rule comes before a bullet, and a heading is never one.
                self.add(Kind::Text, from..self.line_end());
                self.next_line();
                return true;
            } else if let Some(size) = self.bullet(false) {
                self.open_item(Kind::Bullets, size);
            } else if let Some(size) = self.number(false) {
                self.open_item(Kind::Numbers, size);
            } else if let Some(end) = self.line.html(false) {
                self.html(from, end);
                return true;
            } else {
                break;
            }
            self.line.forward();
        }
        if self.line.blank() {
            return self.next_line();
        }
        let from = self.start + self.line.pos;
        let mut to = self.line_end();
        while self.next_line() && !self.line.blank() {
            if self.line.indent < self.line.base_indent + 4 && self.ends_paragraph() {
                break;
            }
            to = self.line_end();
            if self.line.depth == self.stack.len() && self.line.setext() {
                self.next_line();
                break;
            }
        }
        self.add(Kind::Text, from..to);
        true
    }

    fn continues_all(&mut self) -> bool {
        self.next_line() && self.line.depth >= self.stack.len()
    }

    fn code(&mut self, from: usize) {
        let base = self.line.base_indent + 4;
        let mut to = self.line_end();
        let mut marks = Vec::new();
        while self.continues_all() {
            if self.line.blank() {
                marks.append(&mut self.line.marks);
            } else if self.line.indent < base {
                break;
            } else {
                marks.clear();
                to = self.line_end();
            }
        }
        self.add(Kind::Text, from..to);
        marks.append(&mut self.line.marks);
        self.line.marks = marks;
    }

    fn fence(&mut self, from: usize, length: usize) {
        let mark = self.line.next();
        while self.continues_all() {
            let line = &self.line;
            let run = if line.indent < line.base_indent + 4 { line.run(mark) } else { 0 };
            if run >= length && line.skip_space(line.pos + run) == line.text.len() {
                self.next_line();
                break;
            }
        }
        self.add(Kind::Fence, from..self.previous_line_end());
    }

    fn html(&mut self, from: usize, end: HtmlEnd) {
        let mut within = true;
        while within && !end.is_in(self.line.text) && self.next_line() {
            within = self.line.depth >= self.stack.len();
        }
        if within && matches!(end, HtmlEnd::Text(_)) {
            self.next_line();
        }
        self.add(Kind::Html, from..self.previous_line_end());
    }
}
