// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! The text of the code editor, with cursor, undo, indenting and finding. It knows no window.

use std::ops::Range;

use unicode_segmentation::GraphemeCursor;

const STEPS_KEPT: usize = 1000;
/// Large pastes would add up.
const BYTES_KEPT: usize = 16 * 1024 * 1024;
const INDENT: &str = "  ";

struct Edit {
    at: usize,
    old: String,
    new: String,
}

struct Step {
    edits: Vec<Edit>,
    before: (usize, usize),
    after: (usize, usize),
}

impl Step {
    fn bytes(&self) -> usize {
        let edits = self.edits.iter();
        edits.map(|edit| edit.old.len() + edit.new.len()).sum()
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Typing {
    Not,
    Letters,
    Erasing,
}

/// Where the cursor can go.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum To {
    Left,
    Right,
    WordLeft,
    WordRight,
    LineStart,
    LineEnd,
    Start,
    End,
}

pub struct Text {
    text: String,
    /// Where each line starts.
    lines: Vec<usize>,
    /// The selection reaches from here to the cursor.
    pub anchor: usize,
    pub cursor: usize,
    undo: Vec<Step>,
    redo: Vec<Step>,
    typing: Typing,
    /// The first line that changed since somebody asked.
    changed: Option<usize>,
}

fn starts(text: &str) -> Vec<usize> {
    let breaks = text.bytes().enumerate().filter(|(_, byte)| *byte == b'\n');
    std::iter::once(0)
        .chain(breaks.map(|(at, _)| at + 1))
        .collect()
}

pub fn with_plain_breaks(text: &str) -> String {
    text.replace("\r\n", "\n").replace('\r', "\n")
}

pub fn is_word(letter: char) -> bool {
    letter.is_alphanumeric() || letter == '_' || letter == '$'
}

fn is_space(letter: char) -> bool {
    letter.is_whitespace()
}

impl Text {
    pub fn new(text: &str) -> Self {
        let text = with_plain_breaks(text);
        Self {
            lines: starts(&text),
            text,
            anchor: 0,
            cursor: 0,
            undo: Vec::new(),
            redo: Vec::new(),
            typing: Typing::Not,
            changed: Some(0),
        }
    }

    pub fn as_str(&self) -> &str {
        &self.text
    }

    pub fn line_count(&self) -> usize {
        self.lines.len()
    }

    /// Without its line break.
    pub fn line(&self, line: usize) -> Range<usize> {
        let start = self.lines[line];
        let end = self.lines.get(line + 1).map(|next| next - 1);
        start..end.unwrap_or(self.text.len())
    }

    pub fn line_of(&self, offset: usize) -> usize {
        self.lines.partition_point(|start| *start <= offset) - 1
    }

    pub fn take_changed(&mut self) -> Option<usize> {
        self.changed.take()
    }

    pub fn selection(&self) -> Range<usize> {
        self.anchor.min(self.cursor)..self.anchor.max(self.cursor)
    }

    pub fn select(&mut self, anchor: usize, cursor: usize) {
        self.anchor = anchor;
        self.cursor = cursor;
        self.typing = Typing::Not;
    }

    // Changes

    fn put(&mut self, at: usize, old: usize, new: &str) {
        let line = self.line_of(at);
        self.text.replace_range(at..at + old, new);
        self.lines = starts(&self.text);
        self.changed = Some(self.changed.map_or(line, |changed| changed.min(line)));
    }

    fn step(&mut self, edits: Vec<Edit>, after: (usize, usize), typing: Typing) {
        if edits.iter().all(|edit| edit.old == edit.new) {
            (self.anchor, self.cursor) = after;
            return;
        }
        let before = (self.anchor, self.cursor);
        for edit in &edits {
            self.put(edit.at, edit.old.len(), &edit.new);
        }
        self.redo.clear();
        let goes_on = typing != Typing::Not && typing == self.typing;
        match self.undo.last_mut().filter(|_| goes_on) {
            Some(last) => {
                last.edits.extend(edits);
                last.after = after;
            }
            None => self.undo.push(Step {
                edits,
                before,
                after,
            }),
        }
        let mut bytes: usize = self.undo.iter().map(Step::bytes).sum();
        while self.undo.len() > 1 && (self.undo.len() > STEPS_KEPT || bytes > BYTES_KEPT) {
            bytes -= self.undo.remove(0).bytes();
        }
        self.typing = typing;
        (self.anchor, self.cursor) = after;
    }

    fn edit(&self, range: Range<usize>, new: impl Into<String>) -> Edit {
        Edit {
            at: range.start,
            old: self.text[range].into(),
            new: new.into(),
        }
    }

    /// Puts the cursor behind the new part, and returns where that is.
    pub fn replace(&mut self, range: Range<usize>, new: &str) -> Range<usize> {
        let new = with_plain_breaks(new);
        let mut letters = new.chars();
        let is_letter = letters.next().is_some_and(is_word) && letters.next().is_none();
        // A word and the space before it are one step.
        let typing = if is_letter && range.is_empty() {
            Typing::Letters
        } else {
            Typing::Not
        };
        let end = range.start + new.len();
        let at = range.start;
        let edit = self.edit(range, new);
        self.step(vec![edit], (end, end), typing);
        at..end
    }

    /// Everything, as one step. The cursor stays about where it is.
    pub fn replace_all(&mut self, new: &str) {
        let new = with_plain_breaks(new);
        if new == self.text {
            return;
        }
        let (old, new) = (self.text.as_bytes(), new.as_str());
        let same = old.iter().zip(new.as_bytes());
        let mut start = same.take_while(|(old, new)| old == new).count();
        while !self.text.is_char_boundary(start) || !new.is_char_boundary(start) {
            start -= 1;
        }
        let most = (self.text.len() - start).min(new.len() - start);
        let same = old.iter().rev().zip(new.as_bytes().iter().rev());
        let mut end = same.take(most).take_while(|(old, new)| old == new).count();
        while !self.text.is_char_boundary(self.text.len() - end)
            || !new.is_char_boundary(new.len() - end)
        {
            end -= 1;
        }
        let range = start..self.text.len() - end;
        let part = &new[start..new.len() - end];
        let move_along = |at: usize| {
            if at <= start {
                at
            } else if at >= range.end {
                at - range.end + start + part.len()
            } else {
                let mut inside = (at - start).min(part.len());
                while !part.is_char_boundary(inside) {
                    inside -= 1;
                }
                start + inside
            }
        };
        let after = (move_along(self.anchor), move_along(self.cursor));
        let edit = self.edit(range.clone(), part);
        self.step(vec![edit], after, Typing::Not);
    }

    /// Deletes the selection, or up to there.
    pub fn erase(&mut self, to: To) {
        let selection = self.selection();
        let (range, typing) = if selection.is_empty() {
            let mut goal = self.goal(to);
            // Spaces at the start of a line go as they came.
            let line = self.line(self.line_of(self.cursor)).start;
            let before = &self.text[line..self.cursor];
            if to == To::Left && !before.is_empty() && before.bytes().all(|byte| byte == b' ') {
                let extra = (before.len() - 1) % INDENT.len() + 1;
                goal = self.cursor - extra;
            }
            let range = self.cursor.min(goal)..self.cursor.max(goal);
            (range, Typing::Erasing)
        } else {
            (selection, Typing::Not)
        };
        let at = range.start;
        let edit = self.edit(range, "");
        self.step(vec![edit], (at, at), typing);
    }

    pub fn undo(&mut self) -> bool {
        let Some(step) = self.undo.pop() else {
            return false;
        };
        for edit in step.edits.iter().rev() {
            self.put(edit.at, edit.new.len(), &edit.old);
        }
        (self.anchor, self.cursor) = step.before;
        self.typing = Typing::Not;
        self.redo.push(step);
        true
    }

    pub fn redo(&mut self) -> bool {
        let Some(step) = self.redo.pop() else {
            return false;
        };
        for edit in &step.edits {
            self.put(edit.at, edit.old.len(), &edit.new);
        }
        (self.anchor, self.cursor) = step.after;
        self.typing = Typing::Not;
        self.undo.push(step);
        true
    }

    // Indenting

    fn unit(&self) -> &'static str {
        if self.text.starts_with('\t') || self.text.contains("\n\t") {
            "\t"
        } else {
            INDENT
        }
    }

    fn space_before(&self, line: usize, until: usize) -> &str {
        let line = self.line(line);
        let text = &self.text[line.start..line.end.min(until)];
        let rest = text.trim_start_matches([' ', '\t']);
        &text[..text.len() - rest.len()]
    }

    /// A line break with the space of this line, and more inside of brackets.
    pub fn new_line(&mut self) {
        let selection = self.selection();
        let space = self.space_before(self.line_of(selection.start), selection.start);
        let before = self.text[..selection.start].trim_end_matches([' ', '\t']);
        let opens = before.chars().next_back();
        let opens = opens.filter(|letter| "([{".contains(*letter));
        let next = self.text[selection.end..].chars().next();
        let mut new = format!("\n{space}");
        if opens.is_some() {
            new.push_str(self.unit());
        }
        let cursor = selection.start + new.len();
        let is_pair = matches!(
            (opens, next),
            (Some('('), Some(')')) | (Some('['), Some(']')) | (Some('{'), Some('}'))
        );
        if is_pair {
            new.push('\n');
            new.push_str(space);
        }
        let edit = self.edit(selection, new);
        self.step(vec![edit], (cursor, cursor), Typing::Not);
    }

    /// What somebody typed. A closing bracket at the start of a line moves out.
    pub fn type_text(&mut self, range: Range<usize>, new: &str) -> Range<usize> {
        if matches!(new, ")" | "]" | "}") && range.is_empty() {
            let line = self.line(self.line_of(range.start));
            let before = &self.text[line.start..range.start];
            let is_blank = !before.is_empty() && before.chars().all(is_space);
            if is_blank && let Some(less) = before.strip_suffix(self.unit()) {
                let start = line.start + less.len();
                return self.replace(start..range.start, new);
            }
        }
        self.replace(range, new)
    }

    fn selected_lines(&self) -> Range<usize> {
        let selection = self.selection();
        let first = self.line_of(selection.start);
        let mut last = self.line_of(selection.end);
        // A selection up to the start of a line does not mean that line.
        if last > first && self.line(last).start == selection.end {
            last -= 1;
        }
        first..last + 1
    }

    pub fn indent(&mut self) {
        let lines = self.selected_lines();
        let unit = self.unit();
        if lines.len() == 1 {
            let selection = self.selection();
            let line = self.line(lines.start);
            if selection != line || line.is_empty() {
                let new = if unit == "\t" {
                    unit.into()
                } else {
                    let column = self.text[line.start..selection.start].chars().count();
                    " ".repeat(INDENT.len() - column % INDENT.len())
                };
                let end = selection.start + new.len();
                let edit = self.edit(selection, new);
                self.step(vec![edit], (end, end), Typing::Not);
                return;
            }
        }
        self.each_line(lines, |space| Some(format!("{unit}{space}")));
    }

    pub fn outdent(&mut self) {
        let less = |space: &str| {
            let less = space.strip_prefix('\t');
            let less = less.or_else(|| space.strip_prefix(INDENT));
            less.or_else(|| space.strip_prefix(' ')).map(String::from)
        };
        self.each_line(self.selected_lines(), less);
    }

    /// Changes the space at the start of lines. Empty lines stay empty.
    fn each_line(&mut self, lines: Range<usize>, change: impl Fn(&str) -> Option<String>) {
        let mut edits = Vec::new();
        let mut moved = 0_isize;
        let mut after = (self.anchor, self.cursor);
        for line in lines {
            let range = self.line(line);
            let space = self.space_before(line, range.end);
            let Some(new) = change(space).filter(|_| !range.is_empty()) else {
                continue;
            };
            let by = new.len() as isize - space.len() as isize;
            let end = range.start + space.len();
            let follow = |old: usize, now: &mut usize| {
                if old >= end {
                    *now = now.saturating_add_signed(by);
                } else if old > range.start {
                    *now = range.start.saturating_add_signed(moved);
                }
            };
            follow(self.anchor, &mut after.0);
            follow(self.cursor, &mut after.1);
            edits.push(Edit {
                at: range.start.saturating_add_signed(moved),
                old: space.into(),
                new,
            });
            moved += by;
        }
        self.step(edits, after, Typing::Not);
    }

    // Moving

    pub fn goal(&self, to: To) -> usize {
        let at = self.cursor;
        match to {
            To::Left => self.previous(at),
            To::Right => self.next(at),
            To::WordLeft => {
                let before = self.text[..at].trim_end_matches(|letter| !is_word(letter));
                before.trim_end_matches(is_word).len()
            }
            To::WordRight => {
                let after = self.text[at..].trim_start_matches(|letter| !is_word(letter));
                self.text.len() - after.trim_start_matches(is_word).len()
            }
            To::LineStart => {
                // First to the text, then to the edge.
                let line = self.line_of(at);
                let start = self.line(line).start;
                let text = start + self.space_before(line, usize::MAX).len();
                if at == text { start } else { text }
            }
            To::LineEnd => self.line(self.line_of(at)).end,
            To::Start => 0,
            To::End => self.text.len(),
        }
    }

    pub fn previous(&self, at: usize) -> usize {
        let mut cursor = GraphemeCursor::new(at, self.text.len(), true);
        let before = cursor.prev_boundary(&self.text, 0);
        before.ok().flatten().unwrap_or(0)
    }

    pub fn next(&self, at: usize) -> usize {
        let mut cursor = GraphemeCursor::new(at, self.text.len(), true);
        let after = cursor.next_boundary(&self.text, 0);
        after.ok().flatten().unwrap_or(self.text.len())
    }

    /// The word at a place, or the single letter there.
    pub fn word_at(&self, at: usize) -> Range<usize> {
        let before = self.text[..at].trim_end_matches(is_word).len();
        let after = self.text.len() - self.text[at..].trim_start_matches(is_word).len();
        if before == after {
            at..self.next(at).min(self.line(self.line_of(at)).end.max(at))
        } else {
            before..after
        }
    }

    /// The whole lines of the selection, with the last break.
    pub fn lines_at(&self, offset: usize) -> Range<usize> {
        let line = self.line(self.line_of(offset));
        line.start..(line.end + 1).min(self.text.len())
    }

    // Finding

    /// Upper and lower case are the same.
    pub fn find_all(&self, what: &str, most: usize) -> Vec<usize> {
        if what.is_empty() {
            return Vec::new();
        }
        // Only these keep the places of all letters.
        let text = self.text.to_ascii_lowercase();
        let what = what.to_ascii_lowercase();
        let found = text.match_indices(&what).map(|(at, _)| at);
        found.take(most).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `|` is the cursor and `^` the other end of the selection.
    fn text(marked: &str) -> Text {
        let mut text = Text::new(&marked.replace(['|', '^'], ""));
        let cursor = marked.replace('^', "").find('|').unwrap();
        let anchor = marked.replace('|', "").find('^').unwrap_or(cursor);
        text.select(anchor, cursor);
        text
    }

    #[track_caller]
    fn check(text: &Text, marked: &str) {
        let mut shown = text.as_str().to_string();
        let (first, last) = (text.selection().start, text.selection().end);
        if first != last {
            shown.insert(last, if text.cursor == last { '|' } else { '^' });
        }
        shown.insert(first, if text.cursor == first { '|' } else { '^' });
        assert_eq!(shown, marked);
    }

    #[test]
    fn a_new_line_keeps_the_space() {
        let mut one = text("  a|");
        one.new_line();
        check(&one, "  a\n  |");
        let mut two = text("  if (x) {|}");
        two.new_line();
        check(&two, "  if (x) {\n    |\n  }");
        let mut three = text("{\n\ta {|");
        three.new_line();
        check(&three, "{\n\ta {\n\t\t|");
        three.type_text(9..9, "}");
        check(&three, "{\n\ta {\n\t}|");
    }

    #[test]
    fn tab_moves_lines() {
        let mut one = text("a|b");
        one.indent();
        check(&one, "a |b");
        let mut many = text("a^a\n\n  bb|\nc");
        many.indent();
        check(&many, "  a^a\n\n    bb|\nc");
        many.outdent();
        many.outdent();
        check(&many, "a^a\n\nbb|\nc");
        many.undo();
        many.undo();
        check(&many, "  a^a\n\n    bb|\nc");
        many.undo();
        check(&many, "a^a\n\n  bb|\nc");
        assert!(!many.undo());
        assert!(many.redo());
        check(&many, "  a^a\n\n    bb|\nc");
    }

    #[test]
    fn typing_is_undone_by_words() {
        let mut it = text("|");
        for letter in ["o", "n", "e", " ", "t", "w", "o"] {
            it.type_text(it.selection(), letter);
        }
        it.undo();
        check(&it, "one |");
        it.undo();
        it.undo();
        check(&it, "|");
        it.redo();
        check(&it, "one|");
        it.erase(To::Left);
        it.erase(To::Left);
        check(&it, "o|");
        it.undo();
        check(&it, "one|");
    }

    #[test]
    fn moves_by_words_and_lines() {
        let mut it = text("  let größe = a.b|;\nnext");
        for goal in [
            "  let größe = a.|b;",
            "  let größe = |a.b;",
            "  let |größe = a.b;",
        ] {
            let to = it.goal(To::WordLeft);
            it.select(to, to);
            check(&it, &format!("{goal}\nnext"));
        }
        assert_eq!(it.goal(To::LineStart), 2);
        it.select(2, 2);
        assert_eq!(it.goal(To::LineStart), 0);
        assert_eq!(&it.as_str()[it.word_at(8)], "größe");
        assert_eq!(it.line_of(it.goal(To::End)), 1);
    }

    #[test]
    fn space_in_front_goes_at_once() {
        let mut it = text("     |a");
        it.erase(To::Left);
        check(&it, "    |a");
        it.erase(To::Left);
        check(&it, "  |a");
    }

    #[test]
    fn a_new_text_changes_only_what_differs() {
        let mut it = text("aä b| c");
        it.replace_all("aö b c d");
        check(&it, "aö b| c d");
        it.undo();
        check(&it, "aä b| c");
    }

    #[test]
    fn line_breaks_of_windows_become_plain() {
        let mut it = Text::new("a\r\nb");
        assert_eq!(it.line_count(), 2);
        it.replace(0..0, "x\r\ny");
        assert_eq!(it.as_str(), "x\nya\nb");
        assert_eq!(it.find_all("YA", 9), [2]);
    }
}
