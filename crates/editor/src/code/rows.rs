// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Breaks lines that are too long for the window, so nothing lies outside of it. The font has
//! one width for all letters, so counting is enough.

use std::ops::Range;

use super::text::Text;

pub const TAB: usize = 4;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub range: Range<usize>,
    pub line: usize,
    /// The first of its line, which gets the number.
    pub is_first: bool,
}

/// Letters that cannot be seen, or that turn the order of others around. Code can hide
/// something with them.
fn is_hidden(letter: char) -> bool {
    letter.is_control()
        || matches!(letter, '\u{ad}' | '\u{61c}' | '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}'
            | '\u{2060}'..='\u{2069}' | '\u{feff}' | '\u{e0000}'..='\u{e007f}')
}

fn columns(letter: char, column: usize) -> usize {
    match letter {
        '\t' => TAB - column % TAB,
        ' '..='~' => 1,
        // East Asian letters and emoji take two.
        '\u{1100}'..='\u{115f}' | '\u{2e80}'..='\u{a4cf}' | '\u{ac00}'..='\u{d7a3}' => 2,
        '\u{f900}'..='\u{faff}' | '\u{fe30}'..='\u{fe6f}' | '\u{ff00}'..='\u{ff60}' => 2,
        '\u{1f300}'..='\u{1faff}' | '\u{20000}'..='\u{3fffd}' => 2,
        _ => 1,
    }
}

pub fn rows(text: &Text, width: usize) -> Vec<Row> {
    let width = width.max(8);
    let mut rows = Vec::with_capacity(text.line_count());
    for line in 0..text.line_count() {
        let all = text.line(line);
        let code = &text.as_str()[all.clone()];
        let mut start = 0;
        let mut add = |range: Range<usize>| {
            rows.push(Row {
                is_first: range.start == 0,
                range: all.start + range.start..all.start + range.end,
                line,
            });
        };
        // The usual case. A letter never has more columns than bytes, except for a tab.
        if code.len() > width || code.contains('\t') {
            let (mut column, mut space) = (0, None);
            for (at, letter) in code.char_indices() {
                let more = columns(letter, column);
                if column + more > width && at > start {
                    // After the last space, if there is one.
                    let end = space.filter(|space| *space > start).unwrap_or(at);
                    add(start..end);
                    let moved = code[end..at].chars();
                    column = moved.fold(0, |column, letter| column + columns(letter, column));
                    start = end;
                    space = None;
                }
                column += columns(letter, column);
                if letter == ' ' || letter == '\t' {
                    space = Some(at + letter.len_utf8());
                }
            }
        }
        add(start..code.len());
    }
    rows
}

/// What is drawn for a row, and where each part of the code is in it.
pub struct Shown {
    pub text: String,
    /// Where letters have another length than in the code: the place behind them in both.
    moved: Vec<(usize, usize)>,
}

impl Shown {
    pub fn new(code: &str) -> Self {
        let mut text = String::with_capacity(code.len());
        let mut moved = Vec::new();
        let mut column = 0;
        for (at, letter) in code.char_indices() {
            let more = columns(letter, column);
            column += more;
            if letter == '\t' {
                text.extend(std::iter::repeat_n(' ', more));
            } else if is_hidden(letter) {
                text.push('\u{fffd}');
            } else {
                text.push(letter);
                continue;
            }
            moved.push((at + letter.len_utf8(), text.len()));
        }
        Self { text, moved }
    }

    pub fn shown_at(&self, at: usize) -> usize {
        let next = self.moved.partition_point(|(code, _)| *code <= at);
        match next.checked_sub(1).map(|ix| self.moved[ix]) {
            Some((code, shown)) => shown + (at - code),
            None => at,
        }
    }

    /// Inside of a tab this is its nearer end.
    pub fn code_at(&self, at: usize) -> usize {
        let next = self.moved.partition_point(|(_, shown)| *shown <= at);
        let last = next.checked_sub(1).map(|ix| self.moved[ix]);
        let (code, shown) = last.unwrap_or((0, 0));
        let place = code + (at - shown);
        match self.moved.get(next) {
            // The letter itself is at least one byte before its end.
            Some((end, shown_end)) if place >= end - 1 => {
                let start = end - 1;
                if at.saturating_sub(self.shown_at(start)) * 2 > shown_end - self.shown_at(start) {
                    *end
                } else {
                    start
                }
            }
            _ => place,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parts(code: &str, width: usize) -> Vec<String> {
        let text = Text::new(code);
        let rows = rows(&text, width);
        rows.into_iter()
            .map(|row| text.as_str()[row.range].to_string())
            .collect()
    }

    #[test]
    fn long_lines_break_at_spaces() {
        assert_eq!(parts("short\n\nend", 8), ["short", "", "end"]);
        assert_eq!(parts("one two three", 8), ["one two ", "three"]);
        assert_eq!(
            parts("0123456789abcdefgh", 8),
            ["01234567", "89abcdef", "gh"]
        );
        assert_eq!(parts("漢字漢字漢字", 8), ["漢字漢字", "漢字"]);
        assert_eq!(parts("\t\tab", 9), ["\t\t", "ab"]);
    }

    #[test]
    fn places_fit_the_code() {
        let shown = Shown::new("\ta\tb");
        assert_eq!(shown.text, "    a   b");
        let all: Vec<_> = (0..=4).map(|at| shown.shown_at(at)).collect();
        assert_eq!(all, [0, 4, 5, 8, 9]);
        for at in 0..=4 {
            assert_eq!(shown.code_at(shown.shown_at(at)), at);
        }
        assert_eq!((shown.code_at(1), shown.code_at(3)), (0, 1));
    }

    #[test]
    fn hidden_letters_are_seen() {
        let code = "a\u{202e}b";
        let shown = Shown::new(code);
        assert_eq!(shown.text, "a\u{fffd}b");
        assert_eq!(shown.shown_at(4), 4);
        assert!(code.is_char_boundary(shown.code_at(1)));
    }
}
