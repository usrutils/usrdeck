// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Finds the parts of HTML, CSS and JavaScript that get a color. It goes line by line, and what
//! a line leaves open is the state for the next one. It is no parser: unfinished code is the
//! normal case here.

use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;

use super::text::{Text, is_word};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Plain,
    Comment,
    Text,
    Number,
    /// Words of the language, and tags.
    Word,
    /// Attributes and properties.
    Name,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Language {
    Html,
    Css,
    Js,
}

/// A part of a line.
pub type Token = (Range<usize>, Kind);

#[derive(Clone, Debug, Default, PartialEq)]
struct Css {
    is_comment: bool,
    /// Between `{` and `}`, with rules inside of rules.
    depth: u32,
    is_value: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
struct Js {
    is_comment: bool,
    /// In a text with backticks.
    is_template: bool,
    /// The brackets that are open in each `${`.
    holes: Vec<u32>,
}

#[derive(Clone, Debug, PartialEq)]
enum State {
    Html,
    HtmlComment,
    /// The open quote, and the name of the tag.
    Tag(Option<char>, String),
    Style(Css),
    Script(Js),
    Css(Css),
    Js(Js),
}

struct Line<'a> {
    text: &'a str,
    at: usize,
    tokens: Vec<Token>,
}

impl<'a> Line<'a> {
    fn rest(&self) -> &'a str {
        &self.text[self.at..]
    }

    fn take(&mut self, bytes: usize, kind: Kind) {
        let end = (self.at + bytes).min(self.text.len());
        if kind != Kind::Plain && end > self.at {
            self.tokens.push((self.at..end, kind));
        }
        self.at = end;
    }

    /// Up to the end of this, or of the line. Returns whether it was there.
    fn take_until(&mut self, end: &str, kind: Kind) -> bool {
        let found = self.rest().find(end);
        self.take(
            found.map_or(usize::MAX - self.at, |at| at + end.len()),
            kind,
        );
        found.is_some()
    }

    /// Up to the closing quote. Returns whether it was there.
    fn take_quoted(&mut self, quote: char, from: usize) -> bool {
        let mut is_escaped = false;
        for (at, letter) in self.rest().char_indices().skip_while(|(at, _)| *at < from) {
            if letter == quote && !is_escaped {
                self.take(at + letter.len_utf8(), Kind::Text);
                return true;
            }
            is_escaped = letter == '\\' && !is_escaped;
        }
        self.take(usize::MAX - self.at, Kind::Text);
        false
    }

    fn word(&self, is_part: impl Fn(char) -> bool) -> usize {
        let rest = self.rest();
        rest.len() - rest.trim_start_matches(is_part).len()
    }
}

fn css(line: &mut Line, mut state: Css, end: usize) -> Css {
    while line.at < end {
        if state.is_comment {
            state.is_comment = !line.take_until("*/", Kind::Comment);
            continue;
        }
        let rest = line.rest();
        if let Some(inside) = rest.strip_prefix("/*") {
            let closes = inside.find("*/");
            state.is_comment = closes.is_none();
            line.take(closes.map_or(rest.len(), |at| at + 4), Kind::Comment);
            continue;
        }
        let first = rest.chars().next().unwrap_or(' ');
        let is_part = |letter: char| letter.is_alphanumeric() || "-_%".contains(letter);
        match first {
            '"' | '\'' => {
                line.take_quoted(first, 1);
                continue;
            }
            '{' => {
                state.depth += 1;
                state.is_value = false;
            }
            '}' => {
                state.depth = state.depth.saturating_sub(1);
                state.is_value = false;
            }
            ';' => state.is_value = false,
            ':' if state.depth > 0 => {
                // `a:hover {` inside of a rule is no value.
                let next = rest.find(['{', ';', '}']);
                let is_rule = next.is_some_and(|at| rest[at..].starts_with('{'));
                state.is_value = !is_rule;
            }
            '@' | '!' => {
                let word = line.text[line.at + 1..].len();
                let after = line.text[line.at + 1..].trim_start_matches(is_part).len();
                line.take(1 + word - after, Kind::Word);
                continue;
            }
            '#' if state.is_value => {
                let digits = rest[1..].trim_start_matches(|l: char| l.is_ascii_hexdigit());
                line.take(rest.len() - digits.len(), Kind::Number);
                continue;
            }
            '0'..='9' => {
                let number = line.word(|letter| is_part(letter) || letter == '.');
                line.take(number, Kind::Number);
                continue;
            }
            _ if is_part(first) => {
                let word = line.word(is_part);
                let is_property = state.depth > 0
                    && !state.is_value
                    && rest[word..].trim_start().starts_with(':')
                    && !rest[word..]
                        .split([';', '}'])
                        .next()
                        .unwrap_or("")
                        .contains('{');
                let kind = if is_property || rest.starts_with("--") {
                    Kind::Name
                } else if state.is_value || first == '-' {
                    Kind::Plain
                } else if state.depth == 0 || !rest[word..].trim_start().is_empty() {
                    Kind::Word
                } else {
                    Kind::Plain
                };
                line.take(word, kind);
                continue;
            }
            _ => {}
        }
        line.take(first.len_utf8(), Kind::Plain);
    }
    state
}

const WORDS: &[&str] = &[
    "as",
    "async",
    "await",
    "break",
    "case",
    "catch",
    "class",
    "const",
    "continue",
    "debugger",
    "default",
    "delete",
    "do",
    "else",
    "export",
    "extends",
    "false",
    "finally",
    "for",
    "from",
    "function",
    "get",
    "if",
    "import",
    "in",
    "instanceof",
    "let",
    "new",
    "null",
    "of",
    "return",
    "set",
    "static",
    "super",
    "switch",
    "this",
    "throw",
    "true",
    "try",
    "typeof",
    "undefined",
    "var",
    "void",
    "while",
    "with",
    "yield",
];

/// `get` and `from` are names as well, for example in `map.get(…)`.
const SOMETIMES: &[&str] = &["as", "from", "get", "of", "set", "static", "async"];

fn js(line: &mut Line, mut state: Js, end: usize) -> Js {
    // Whether a `/` divides here, or starts a pattern.
    let mut after_value = false;
    while line.at < end {
        if state.is_comment {
            state.is_comment = !line.take_until("*/", Kind::Comment);
            continue;
        }
        let rest = line.rest();
        if state.is_template {
            let mut is_escaped = false;
            let stop = rest.char_indices().find(|(at, letter)| {
                let stops = !is_escaped && (*letter == '`' || rest[*at..].starts_with("${"));
                is_escaped = *letter == '\\' && !is_escaped;
                stops
            });
            match stop {
                None => line.take(rest.len(), Kind::Text),
                Some((at, '`')) => {
                    line.take(at + 1, Kind::Text);
                    state.is_template = false;
                    after_value = true;
                }
                Some((at, _)) => {
                    line.take(at, Kind::Text);
                    line.take(2, Kind::Word);
                    state.is_template = false;
                    state.holes.push(0);
                    after_value = false;
                }
            }
            continue;
        }
        if rest.starts_with("//") {
            line.take(rest.len(), Kind::Comment);
            continue;
        }
        if let Some(inside) = rest.strip_prefix("/*") {
            let closes = inside.find("*/");
            state.is_comment = closes.is_none();
            line.take(closes.map_or(rest.len(), |at| at + 4), Kind::Comment);
            continue;
        }
        let first = rest.chars().next().unwrap_or(' ');
        match first {
            '`' => {
                line.take(1, Kind::Text);
                state.is_template = true;
                continue;
            }
            '"' | '\'' => {
                line.take_quoted(first, 1);
                after_value = true;
                continue;
            }
            '/' if !after_value => {
                line.take(pattern(rest), Kind::Text);
                after_value = true;
                continue;
            }
            '{' => {
                if let Some(open) = state.holes.last_mut() {
                    *open += 1;
                }
            }
            '}' => {
                if state.holes.last() == Some(&0) {
                    state.holes.pop();
                    state.is_template = true;
                    line.take(1, Kind::Word);
                    continue;
                }
                if let Some(open) = state.holes.last_mut() {
                    *open -= 1;
                }
            }
            '0'..='9' => {
                let number = line.word(|letter| is_word(letter) || letter == '.');
                line.take(number, Kind::Number);
                after_value = true;
                continue;
            }
            _ if is_word(first) => {
                let length = line.word(is_word);
                let (word, after) = (&rest[..length], rest[length..].trim_start());
                let is_field = line.text[..line.at].trim_end().ends_with('.');
                let is_call = after.starts_with(['(', '.', ',', ')', ';', '=']);
                let is_of_language = !is_field
                    && WORDS.contains(&word)
                    && !(SOMETIMES.contains(&word) && is_call && !(word == "async"));
                let is_key = after.starts_with(':') && !after.starts_with("::");
                line.take(
                    length,
                    if is_of_language {
                        Kind::Word
                    } else if after.starts_with('(') || is_key {
                        Kind::Name
                    } else {
                        Kind::Plain
                    },
                );
                let is_value = ["this", "super", "null", "true", "false", "undefined"];
                after_value = !is_of_language || is_value.contains(&word);
                continue;
            }
            _ => {}
        }
        if !first.is_whitespace() {
            after_value = matches!(first, ')' | ']' | '}');
        }
        line.take(first.len_utf8(), Kind::Plain);
    }
    state
}

/// The length of a pattern such as `/a[/]b/g`, or of a single `/`.
fn pattern(text: &str) -> usize {
    let (mut is_escaped, mut in_class) = (false, false);
    for (at, letter) in text.char_indices().skip(1) {
        match letter {
            _ if is_escaped => is_escaped = false,
            '\\' => is_escaped = true,
            '[' => in_class = true,
            ']' => in_class = false,
            '/' if !in_class => {
                let after = &text[at + 1..];
                let flags = after.trim_start_matches(|letter: char| letter.is_ascii_lowercase());
                return at + 1 + after.len() - flags.len();
            }
            _ => {}
        }
    }
    1
}

fn find_end(text: &str, tag: &str) -> Option<usize> {
    let mut from = 0;
    while let Some(at) = text[from..].find("</") {
        let start = from + at;
        let name = text.get(start + 2..start + 2 + tag.len());
        if name.is_some_and(|name| name.eq_ignore_ascii_case(tag)) {
            return Some(start);
        }
        from = start + 2;
    }
    None
}

fn html(line: &mut Line, mut state: State) -> State {
    while line.at < line.text.len() {
        let rest = line.rest();
        state = match state {
            State::HtmlComment => {
                if line.take_until("-->", Kind::Comment) {
                    State::Html
                } else {
                    State::HtmlComment
                }
            }
            State::Style(inside) => {
                let end = find_end(rest, "style");
                let inside = css(line, inside, end.map_or(line.text.len(), |at| line.at + at));
                if end.is_some() {
                    State::Html
                } else {
                    State::Style(inside)
                }
            }
            State::Script(inside) => {
                let end = find_end(rest, "script");
                let until = end.map_or(line.text.len(), |at| line.at + at);
                let inside = js(line, inside, until);
                // A comment or text without an end reaches over the tag, but the page ends it.
                if end.is_some() {
                    line.at = until;
                    line.tokens.retain(|(range, _)| range.start < until);
                    if let Some((range, _)) = line.tokens.last_mut() {
                        range.end = range.end.min(until);
                    }
                    State::Html
                } else {
                    State::Script(inside)
                }
            }
            State::Tag(Some(quote), name) => {
                let is_closed = line.take_quoted(quote, 0);
                State::Tag((!is_closed).then_some(quote), name)
            }
            State::Tag(None, name) => {
                let first = rest.chars().next().unwrap_or(' ');
                let word =
                    line.word(|letter| !letter.is_whitespace() && !"=>\"'/".contains(letter));
                if first == '>' {
                    line.take(1, Kind::Word);
                    match name.to_ascii_lowercase().as_str() {
                        "script" => State::Script(Js::default()),
                        "style" => State::Style(Css::default()),
                        _ => State::Html,
                    }
                } else if first == '"' || first == '\'' {
                    let is_closed = line.take_quoted(first, 1);
                    State::Tag((!is_closed).then_some(first), name)
                } else if word > 0 {
                    let is_value = line.text[..line.at].trim_end().ends_with('=');
                    line.take(word, if is_value { Kind::Text } else { Kind::Name });
                    State::Tag(None, name)
                } else {
                    let kind = if first == '/' {
                        Kind::Word
                    } else {
                        Kind::Plain
                    };
                    line.take(first.len_utf8(), kind);
                    State::Tag(None, name)
                }
            }
            _ => match rest.find(['<', '&']) {
                None => {
                    line.take(rest.len(), Kind::Plain);
                    State::Html
                }
                Some(at) if at > 0 => {
                    line.take(at, Kind::Plain);
                    State::Html
                }
                Some(_) if rest.starts_with("<!--") => {
                    line.take(4, Kind::Comment);
                    State::HtmlComment
                }
                Some(_) if rest.starts_with('&') => {
                    let name =
                        rest[1..].trim_start_matches(|l: char| l.is_alphanumeric() || l == '#');
                    let length = rest.len() - name.len();
                    if name.starts_with(';') {
                        line.take(length + 1, Kind::Number);
                    } else {
                        line.take(1, Kind::Plain);
                    }
                    State::Html
                }
                Some(_) => {
                    let sign = 1 + usize::from(rest[1..].starts_with(['/', '!']));
                    let name = rest[sign..].split(|l: char| !l.is_alphanumeric() && l != '-');
                    let name = name.into_iter().next().unwrap_or("").to_string();
                    if name.is_empty() {
                        line.take(1, Kind::Plain);
                        State::Html
                    } else {
                        line.take(sign + name.len(), Kind::Word);
                        let is_end = rest.starts_with("</");
                        State::Tag(None, if is_end { String::new() } else { name })
                    }
                }
            },
        };
    }
    state
}

fn read(text: &str, state: State) -> (Vec<Token>, State) {
    let mut line = Line {
        text,
        at: 0,
        tokens: Vec::new(),
    };
    let state = match state {
        State::Css(inside) => State::Css(css(&mut line, inside, text.len())),
        State::Js(inside) => State::Js(js(&mut line, inside, text.len())),
        other => html(&mut line, other),
    };
    (line.tokens, state)
}

/// Remembers the state at each line, so a change is read again only from its place.
pub struct Colors {
    states: Vec<State>,
    lines: HashMap<usize, Rc<Vec<Token>>>,
}

/// More are not on the screen.
const LINES_KEPT: usize = 500;

impl Colors {
    pub fn new(language: Language) -> Self {
        let first = match language {
            Language::Html => State::Html,
            Language::Css => State::Css(Css::default()),
            Language::Js => State::Js(Js::default()),
        };
        Self {
            states: vec![first],
            lines: HashMap::new(),
        }
    }

    pub fn changed(&mut self, line: usize) {
        self.states.truncate(line + 1);
        self.lines.clear();
    }

    pub fn of_line(&mut self, text: &Text, line: usize) -> Rc<Vec<Token>> {
        if let Some(tokens) = self.lines.get(&line) {
            return Rc::clone(tokens);
        }
        while self.states.len() <= line {
            let next = self.states.len() - 1;
            let range = text.line(next);
            let (_, state) = read(&text.as_str()[range], self.states[next].clone());
            self.states.push(state);
        }
        let range = text.line(line);
        let (tokens, _) = read(&text.as_str()[range], self.states[line].clone());
        let tokens = Rc::new(tokens);
        if self.lines.len() > LINES_KEPT {
            self.lines.clear();
        }
        self.lines.insert(line, Rc::clone(&tokens));
        tokens
    }

    fn is_code(&mut self, text: &Text, at: usize) -> bool {
        let line = text.line_of(at);
        let at = at - text.line(line).start;
        let tokens = self.of_line(text, line);
        let next = tokens.partition_point(|(range, _)| range.end <= at);
        let token = tokens.get(next).filter(|(range, _)| range.contains(&at));
        token.is_none_or(|(_, kind)| !matches!(kind, Kind::Comment | Kind::Text))
    }

    /// The bracket beside the cursor and the one that belongs to it.
    pub fn pair(&mut self, text: &Text, cursor: usize) -> Option<(usize, usize)> {
        let code = text.as_str();
        let is_bracket = |at: usize| {
            code.as_bytes()
                .get(at)
                .is_some_and(|b| b"()[]{}".contains(b))
        };
        let at = [Some(cursor), cursor.checked_sub(1)];
        let at = at.into_iter().flatten().find(|at| is_bracket(*at))?;
        if !self.is_code(text, at) {
            return None;
        }
        let own = code.as_bytes()[at];
        let (other, forward) = match own {
            b'(' => (b')', true),
            b'[' => (b']', true),
            b'{' => (b'}', true),
            b')' => (b'(', false),
            b']' => (b'[', false),
            _ => (b'{', false),
        };
        let mut depth = 0;
        let mut see = |byte: u8, place: usize, colors: &mut Self| {
            if (byte != own && byte != other) || !colors.is_code(text, place) {
                return false;
            }
            depth += if byte == own { 1 } else { -1 };
            depth == 0
        };
        let bytes = code.as_bytes();
        let found = if forward {
            let end = code.len().min(at + FARTHEST);
            (at..end).find(|place| see(bytes[*place], *place, self))
        } else {
            let start = at.saturating_sub(FARTHEST);
            (start..=at)
                .rev()
                .find(|place| see(bytes[*place], *place, self))
        };
        Some((at, found?))
    }
}

/// So that a bracket in a huge file does not stop the window.
const FARTHEST: usize = 100_000;

#[cfg(test)]
mod tests {
    use super::*;

    fn colors(language: Language, code: &str) -> Vec<(String, Kind)> {
        let text = Text::new(code);
        let mut colors = Colors::new(language);
        let mut all = Vec::new();
        for line in 0..text.line_count() {
            let start = text.line(line).start;
            for (range, kind) in colors.of_line(&text, line).iter() {
                let range = start + range.start..start + range.end;
                all.push((text.as_str()[range].to_string(), *kind));
            }
        }
        all
    }

    #[track_caller]
    fn check(language: Language, code: &str, expected: &[(&str, Kind)]) {
        let expected: Vec<_> = expected
            .iter()
            .map(|(t, kind)| (t.to_string(), *kind))
            .collect();
        assert_eq!(colors(language, code), expected);
    }

    #[test]
    fn reads_javascript() {
        use Kind::*;
        check(
            Language::Js,
            "const a = b / 2 / c; // no\nx = /[/]\"/g.test('\\'');",
            &[
                ("const", Word),
                ("2", Number),
                ("// no", Comment),
                ("/[/]\"/g", Text),
                ("test", Name),
                ("'\\''", Text),
            ],
        );
        check(
            Language::Js,
            "`a ${f({b: `c`})} d\ne` /* f\ng */ map.get(1)",
            &[
                ("`", Text),
                ("a ", Text),
                ("${", Word),
                ("f", Name),
                ("b", Name),
                ("`", Text),
                ("c`", Text),
                ("}", Word),
                (" d", Text),
                ("e`", Text),
                ("/* f", Comment),
                ("g */", Comment),
                ("get", Name),
                ("1", Number),
            ],
        );
    }

    #[test]
    fn reads_css() {
        use Kind::*;
        check(
            Language::Css,
            "@media print {\n  a:hover { color: #fff; margin: 0 1.5em }\n}\n/* x\n*/ #b { --c: 'd' }",
            &[
                ("@media", Word),
                ("print", Word),
                ("a", Word),
                ("hover", Word),
                ("color", Name),
                ("#fff", Number),
                ("margin", Name),
                ("0", Number),
                ("1.5em", Number),
                ("/* x", Comment),
                ("*/", Comment),
                ("b", Word),
                ("--c", Name),
                ("'d'", Text),
            ],
        );
    }

    #[test]
    fn reads_html_with_the_others_inside() {
        use Kind::*;
        check(
            Language::Html,
            "<!-- a\nb --><p id=\"x\ny\" hidden>&amp; 1 < 2</p>\n<script>let a = '</script><style>b{}</style>",
            &[
                ("<!--", Comment),
                (" a", Comment),
                ("b -->", Comment),
                ("<p", Word),
                ("id", Name),
                ("\"x", Text),
                ("y\"", Text),
                ("hidden", Name),
                (">", Word),
                ("&amp;", Number),
                ("</p", Word),
                (">", Word),
                ("<script", Word),
                (">", Word),
                ("let", Word),
                ("'", Text),
                ("</script", Word),
                (">", Word),
                ("<style", Word),
                (">", Word),
                ("b", Word),
                ("</style", Word),
                (">", Word),
            ],
        );
    }

    #[test]
    fn finds_the_other_bracket() {
        let text = Text::new("f(a, \")\", [1])\n// )");
        let mut colors = Colors::new(Language::Js);
        assert_eq!(colors.pair(&text, 1), Some((1, 13)));
        assert_eq!(colors.pair(&text, 14), Some((13, 1)));
        assert_eq!(colors.pair(&text, 6), None);
        assert_eq!(colors.pair(&text, 3), None);
    }

    #[test]
    fn anything_ends() {
        // Broken code must not loop or cut a letter in two.
        let parts = [
            "<", "ä", "`${", "}", "/*", "'", "\"", "\\", "<!--", "</script", "{", ":", "/",
        ];
        for language in [Language::Html, Language::Css, Language::Js] {
            for one in parts {
                for two in parts {
                    for three in parts {
                        colors(language, &format!("{one}{two}{three}\n{three}{one} x{two}"));
                        let inside = format!(
                            "<style>{one}{two}{three}</style><script>{two}{one}{three}</script>"
                        );
                        colors(language, &inside);
                    }
                }
            }
        }
    }
}
