//! Made-up notes for the tests of the editor's keys, here and in the desktop app.

/// Made-up notes, the same ones every time.
pub struct Notes(pub u64);

impl Notes {
    pub fn below(&mut self, limit: usize) -> usize {
        // splitmix64
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut mixed = self.0;
        mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((mixed ^ (mixed >> 31)) % limit as u64) as usize
    }

    fn pick(&mut self, from: &[&'static str]) -> &'static str {
        from[self.below(from.len())]
    }

    pub fn next(&mut self) -> String {
        const SPACE: [&str; 9] = ["", "", "", " ", "  ", "   ", "    ", "\t", "　"];
        const MARK: [&str; 16] =
            ["", "", "- ", "* ", "-", "1. ", "2. ", "10) ", "- [ ] ", "- [x] ", ">", "> ", ">  ", "-　", "# ", "- > "];
        const TEXT: [&str; 26] = [
            "",
            "",
            "行程",
            "word",
            "a 乙",
            "🍎",
            "👩‍👩‍👧",
            "e\u{301}",
            "　全形　",
            "\u{a0}",
            "**粗**",
            "==重==",
            "`碼`",
            "```",
            "~~~",
            "    code",
            "<!-- 註",
            "-->",
            "<!--　甲　-->",
            "[連](https://a.b)",
            "USB_C!",
            "\\*",
            "&amp;",
            "---",
            "<div>",
            "| 甲 | b |",
        ];
        let lines = 1 + self.below(6);
        let line = |notes: &mut Self| {
            let marks = notes.below(3);
            let markup: String = (0..=marks).map(|_| notes.pick(&SPACE).to_owned() + notes.pick(&MARK)).collect();
            markup + notes.pick(&TEXT) + notes.pick(&["", "", " ", "　", "尾"])
        };
        (0..lines).map(|_| line(self)).collect::<Vec<_>>().join("\n")
    }

    /// An offset between two characters.
    pub fn place(&mut self, doc: &str) -> usize {
        let count = doc.chars().count();
        doc.char_indices().nth(self.below(count + 1)).map_or(doc.len(), |(at, _)| at)
    }
}
