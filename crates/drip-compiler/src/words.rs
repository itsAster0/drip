//! Splits source into words. Comments and line breaks are kept beside the word that follows them: the reader decides
//! which line breaks end a statement, and the formatter puts the comments back.

use crate::error::{Error, Span};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Name,
    // The 16 reserved words.
    Let,
    Var,
    Fn,
    Return,
    If,
    Else,
    Match,
    For,
    In,
    While,
    Break,
    Continue,
    True,
    False,
    Nil,
    Fail,
    // Values.
    Int,
    Num,
    Duration,
    Color,
    /// The `"` that starts a text. Then come pieces and values, and a `QuoteEnd`.
    Quote,
    Piece,
    ValueOpen,
    ValueClose,
    QuoteEnd,
    // Signs.
    ParenOpen,
    ParenClose,
    BracketOpen,
    BracketClose,
    BraceOpen,
    BraceClose,
    Comma,
    Colon,
    Dot,
    DotDot,
    Arrow,
    FatArrow,
    Question,
    Bang,
    Plus,
    Minus,
    Star,
    Slash,
    Percent,
    Less,
    LessEqual,
    More,
    MoreEqual,
    Equal,
    NotEqual,
    And,
    Or,
    OrElse,
    Set,
    SetAdd,
    SetSub,
    SetMul,
    SetDiv,
    /// A line break that ends something. Only the reader makes these, from [`Word::line`].
    Line,
    End,
}

#[derive(Clone, Copy, Debug)]
pub struct Word {
    pub kind: Kind,
    pub start: usize,
    pub end: usize,
    /// A line break comes before it.
    pub line: bool,
    /// An empty line comes right before it.
    pub blank: bool,
    /// The comments before it, as a range of [`Words::comments`].
    pub comments: (usize, usize),
}

#[derive(Clone, Copy, Debug)]
pub struct Comment {
    pub start: usize,
    pub end: usize,
    /// It has a line of its own.
    pub line: bool,
    pub blank: bool,
}

pub struct Words {
    /// The last one is always `End`.
    pub words: Vec<Word>,
    pub comments: Vec<Comment>,
    pub errors: Vec<Error>,
}

pub fn reserved(text: &str) -> Option<Kind> {
    Some(match text {
        "let" => Kind::Let,
        "var" => Kind::Var,
        "fn" => Kind::Fn,
        "return" => Kind::Return,
        "if" => Kind::If,
        "else" => Kind::Else,
        "match" => Kind::Match,
        "for" => Kind::For,
        "in" => Kind::In,
        "while" => Kind::While,
        "break" => Kind::Break,
        "continue" => Kind::Continue,
        "true" => Kind::True,
        "false" => Kind::False,
        "nil" => Kind::Nil,
        "fail" => Kind::Fail,
        _ => return None,
    })
}

/// The character that `rest` begins with, where `rest` comes after a `\` in a text, and how many bytes of `rest` that takes.
pub fn escape(rest: &str) -> Option<(char, usize)> {
    let c = match rest.chars().next()? {
        c @ ('{' | '"' | '\\') => c,
        'n' => '\n',
        'r' => '\r',
        't' => '\t',
        'u' => {
            let digits = rest[1..].strip_prefix('{')?.split_once('}')?.0;
            let good =
                (1..=6).contains(&digits.len()) && digits.bytes().all(|b| b.is_ascii_hexdigit());
            let code = u32::from_str_radix(digits, 16).ok().filter(|_| good)?;
            return Some((char::from_u32(code)?, digits.len() + 3));
        }
        _ => return None,
    };
    Some((c, 1))
}

/// The length of a time such as `300ms`, in milliseconds.
pub fn milliseconds(text: &str) -> Option<i64> {
    let digits = text.bytes().take_while(u8::is_ascii_digit).count();
    let unit = match &text[digits..] {
        "ms" => 1,
        "s" => 1000,
        "m" => 60 * 1000,
        "h" => 60 * 60 * 1000,
        "d" => 24 * 60 * 60 * 1000,
        _ => return None,
    };
    text[..digits].parse::<i64>().ok()?.checked_mul(unit)
}

/// A value inside a text that isn't closed yet.
struct Value {
    quote: usize,
    /// Braces opened inside the value.
    braces: usize,
}

struct Splitter<'a> {
    source: &'a str,
    at: usize,
    out: Words,
    values: Vec<Value>,
    line: bool,
    blank: bool,
    /// The first comment that has no word after it yet.
    comments: usize,
    /// The error about the first `;`.
    semicolon: Option<usize>,
}

pub fn split(source: &str) -> Words {
    let out = Words {
        words: vec![],
        comments: vec![],
        errors: vec![],
    };
    let mut splitter = Splitter {
        source,
        at: 0,
        out,
        values: vec![],
        line: false,
        blank: false,
        comments: 0,
        semicolon: None,
    };
    while splitter.next() {}
    splitter.out
}

impl Splitter<'_> {
    fn rest(&self) -> &str {
        &self.source[self.at..]
    }

    fn byte(&self, ahead: usize) -> u8 {
        self.source
            .as_bytes()
            .get(self.at + ahead)
            .copied()
            .unwrap_or(0)
    }

    fn ends_line(&self, ahead: usize) -> bool {
        self.rest()[ahead..]
            .split('\n')
            .next()
            .is_none_or(|line| line.trim().is_empty())
    }

    fn error(
        &mut self,
        start: usize,
        end: usize,
        message: impl Into<String>,
        fix: &str,
    ) -> &mut Error {
        let fix = if fix.is_empty() {
            None
        } else {
            Some(fix.to_string())
        };
        self.out.errors.push(Error {
            code: "E001".into(),
            span: Span { start, end },
            message: message.into(),
            fix,
            ..Error::default()
        });
        self.out.errors.last_mut().expect("it was just added")
    }

    /// Adds the word from `start` up to here.
    fn push(&mut self, kind: Kind, start: usize) {
        let comments = (self.comments, self.out.comments.len());
        // Nothing comes before the first word, so a line break there means nothing.
        let line = self.line && !self.out.words.is_empty();
        self.out.words.push(Word {
            kind,
            start,
            end: self.at,
            line,
            blank: self.blank,
            comments,
        });
        self.comments = comments.1;
        self.line = false;
        self.blank = false;
    }

    fn next(&mut self) -> bool {
        let start = self.at;
        let Some(c) = self.rest().chars().next() else {
            self.close_values();
            self.push(Kind::End, start);
            return false;
        };
        match c {
            '\n' => {
                self.close_values();
                self.blank = self.line;
                self.line = true;
                self.at += 1;
            }
            '\u{feff}' if start == 0 => self.at += c.len_utf8(),
            _ if c.is_whitespace() => self.at += c.len_utf8(),
            '/' if self.byte(1) == b'/' => self.comment(),
            '/' if self.byte(1) == b'*' => {
                let line = self.rest().find('\n').unwrap_or(self.rest().len());
                self.at += self.rest().find("*/").map_or(line, |end| end + 2);
                self.error(
                    start,
                    start + 2,
                    "There are no `/* */` comments",
                    "start each line with `//`",
                );
            }
            '"' => {
                self.at += 1;
                self.push(Kind::Quote, start);
                self.text(start);
            }
            '\'' => {
                let line = self.rest().find('\n').unwrap_or(self.rest().len());
                let end = self.rest()[1..].find('\'').map_or(1, |end| end + 2);
                self.at += if end <= line { end } else { 1 };
                let inside = self.source[start + 1..self.at].strip_suffix('\'');
                let right = inside
                    .filter(|text| !text.contains(['"', '{', '\\']))
                    .map(|text| format!("\"{text}\""));
                let error = self.error(
                    start,
                    self.at,
                    "Text goes between double quotes",
                    "write `\"` in place of `'`",
                );
                if let Some(right) = right {
                    error.edit(error.span, right);
                }
                self.push(Kind::Quote, start);
                self.push(Kind::QuoteEnd, self.at);
            }
            '0'..='9' => self.number(),
            '#' => self.color(),
            _ if c == '_' || c.is_alphabetic() => self.name(),
            _ => self.sign(c),
        }
        true
    }

    fn comment(&mut self) {
        self.close_values();
        let start = self.at;
        let end = self.rest().find('\n').unwrap_or(self.rest().len());
        let text = self.rest()[..end].trim_end().len();
        let line = self.line || self.out.words.is_empty();
        self.out.comments.push(Comment {
            start,
            end: start + text,
            line,
            blank: self.blank,
        });
        self.blank = false;
        self.line = false;
        self.at += end;
    }

    /// The rest of a text, up to its end or its next value.
    fn text(&mut self, quote: usize) {
        let start = self.at;
        loop {
            match self.byte(0) {
                b'"' => {
                    self.piece(start);
                    self.at += 1;
                    return self.push(Kind::QuoteEnd, self.at - 1);
                }
                // `if a == "b {` most likely forgot the quote, and the block still starts here.
                b'{' if self.ends_line(1) => {
                    self.at = start + self.source[start..self.at].trim_end().len();
                    self.unclosed(quote);
                    self.piece(start);
                    return self.push(Kind::QuoteEnd, self.at);
                }
                b'{' => {
                    self.piece(start);
                    self.at += 1;
                    self.values.push(Value { quote, braces: 0 });
                    return self.push(Kind::ValueOpen, self.at - 1);
                }
                b'\\' => {
                    let escape = self.at;
                    self.at += 1;
                    if let Some((_, length)) = self::escape(self.rest()) {
                        self.at += length;
                        continue;
                    }
                    match self.rest().chars().next() {
                        Some('u') => self.wrong_number(escape),
                        Some('}') => {
                            self.at += 1;
                            self.error(
                                escape,
                                self.at,
                                "A `}` in a text needs no `\\`",
                                "write only `}`",
                            );
                        }
                        Some(c) if c != '\n' && c != '\r' => {
                            self.at += c.len_utf8();
                            let message = format!("`\\{c}` means nothing in a text");
                            let known = "use `\\{`, `\\\"`, `\\\\`, `\\n`, `\\r`, `\\t` or `\\u{915}`, and `\\\\` for a `\\` itself";
                            self.error(escape, self.at, message, known);
                        }
                        _ => {}
                    }
                }
                b'\n' | 0 if self.at == self.source.len() || self.byte(0) == b'\n' => {
                    self.unclosed(quote);
                    self.piece(start);
                    return self.push(Kind::QuoteEnd, self.at);
                }
                _ => self.at += self.rest().chars().next().map_or(1, char::len_utf8),
            }
        }
    }

    /// `\u` without the number of a character in braces.
    fn wrong_number(&mut self, escape: usize) {
        self.at += 1;
        let hex = |text: &str| text.bytes().take_while(u8::is_ascii_hexdigit).count();
        let braces = self.byte(0) == b'{';
        let digits = hex(&self.rest()[usize::from(braces)..]);
        let ends = braces && self.byte(1 + digits) == b'}';
        self.at += digits + usize::from(braces) + usize::from(ends);
        let shown = &self.source[escape..self.at];
        let fix = "write its number with 1 to 6 digits from 0 to F, as in `\\u{915}`";
        if ends && digits > 0 {
            let message = format!("No character has the number in `{shown}`");
            self.error(escape, self.at, message, fix);
            return;
        }
        // As other languages write it.
        let four = self
            .source
            .get(escape + 2..escape + 6)
            .filter(|it| !braces && hex(it) == 4);
        let right = four.map(|it| format!("\\u{{{it}}}"));
        let right = right.filter(|it| self::escape(&it[1..]).is_some());
        let message = "The number of a character goes between braces";
        let error = self.error(escape, self.at, message, fix);
        if let Some(right) = right {
            let end = escape + 6;
            error.edit(Span { start: escape, end }, right);
        }
    }

    fn piece(&mut self, start: usize) {
        if self.at > start {
            self.push(Kind::Piece, start);
        }
    }

    fn unclosed(&mut self, quote: usize) {
        let end = quote + self.source[quote..self.at].trim_end().len();
        self.error(
            quote,
            end,
            "This text has no end on its line",
            "put a `\"` where it ends",
        );
    }

    /// A line or the file ends inside a value of a text.
    fn close_values(&mut self) {
        if let Some(first) = self.values.first() {
            self.unclosed(first.quote);
        }
        for _ in 0..std::mem::take(&mut self.values).len() {
            self.push(Kind::ValueClose, self.at);
            self.push(Kind::QuoteEnd, self.at);
        }
    }

    /// Takes letters, digits and `_`.
    fn letters(&mut self) {
        let rest = self.rest();
        self.at += rest
            .find(|c: char| c != '_' && !c.is_alphanumeric())
            .unwrap_or(rest.len());
    }

    fn number(&mut self) {
        let start = self.at;
        while self.byte(0).is_ascii_digit() {
            self.at += 1;
        }
        let decimal = self.byte(0) == b'.' && self.byte(1).is_ascii_digit();
        if decimal {
            self.at += 1;
            while self.byte(0).is_ascii_digit() {
                self.at += 1;
            }
        }
        let unit = self.at;
        self.letters();
        let text = &self.source[start..self.at];
        let kind = if unit < self.at {
            let known = matches!(&self.source[unit..self.at], "ms" | "s" | "m" | "h" | "d");
            if known && decimal {
                let fix = "use a smaller unit, such as `1500ms` for a second and a half";
                self.error(start, self.at, "A length of time is a whole number", fix);
            } else if known && milliseconds(text).is_none() {
                self.error(start, self.at, "This length of time is too large", "");
            } else if !known && self.source[unit..].starts_with('_') {
                self.error(
                    start,
                    self.at,
                    "A number has only digits",
                    "leave out the `_`",
                );
            } else if !known {
                let message = format!("`{text}` is neither a number nor a length of time");
                self.error(
                    start,
                    self.at,
                    message,
                    "a length of time ends in `ms`, `s`, `m`, `h` or `d`",
                );
            }
            Kind::Duration
        } else if decimal {
            if text.parse::<f64>().is_ok_and(f64::is_infinite) {
                self.error(start, self.at, "This number is too large", "");
            }
            Kind::Num
        } else {
            if text.parse::<i64>().is_err() {
                self.error(
                    start,
                    self.at,
                    "This number is too large for an `int`",
                    "add `.0` to make it a `num`",
                );
            }
            Kind::Int
        };
        self.push(kind, start);
    }

    fn color(&mut self) {
        let start = self.at;
        self.at += 1;
        self.letters();
        let digits = &self.source[start + 1..self.at];
        let hex = digits.bytes().all(|b| b.is_ascii_hexdigit());
        if !hex || digits.len() != 6 {
            let fix = if hex && digits.len() == 3 {
                let long: String = digits.chars().flat_map(|c| [c, c]).collect();
                format!("write `#{long}`")
            } else {
                "write it like `#F7F7F8`".to_string()
            };
            self.error(
                start,
                self.at,
                "A colour is `#` and six digits from 0 to F",
                &fix,
            );
        }
        self.push(Kind::Color, start);
    }

    fn name(&mut self) {
        let start = self.at;
        self.letters();
        let text = &self.source[start..self.at];
        let kind = reserved(text).unwrap_or(Kind::Name);
        if !text.is_ascii() {
            self.error(
                start,
                self.at,
                "A name has only the letters a to z, digits and `_`",
                "",
            );
        }
        self.push(kind, start);
    }

    fn sign(&mut self, c: char) {
        let start = self.at;
        let (kind, length) = match (c, self.byte(1)) {
            ('=', b'=') | ('!', b'=') if self.byte(2) == b'=' => {
                let right = &self.source[start..start + 2];
                let fix = format!("write `{right}`");
                let extra = Span {
                    start: start + 2,
                    end: start + 3,
                };
                self.error(start, start + 3, format!("There is no `{right}=`"), &fix)
                    .edit(extra, "");
                (
                    if c == '=' {
                        Kind::Equal
                    } else {
                        Kind::NotEqual
                    },
                    3,
                )
            }
            ('=', b'=') => (Kind::Equal, 2),
            ('=', b'>') => (Kind::FatArrow, 2),
            ('=', _) => (Kind::Set, 1),
            ('!', b'=') => (Kind::NotEqual, 2),
            ('!', _) => (Kind::Bang, 1),
            ('<', b'=') => (Kind::LessEqual, 2),
            ('<', _) => (Kind::Less, 1),
            ('>', b'=') => (Kind::MoreEqual, 2),
            ('>', _) => (Kind::More, 1),
            ('&', b'&') => (Kind::And, 2),
            ('|', b'|') => (Kind::Or, 2),
            ('&' | '|', _) => {
                self.error(
                    start,
                    start + 1,
                    format!("There is no `{c}`"),
                    &format!("write `{c}{c}`"),
                )
                .edit(Span { start, end: start }, c);
                (if c == '&' { Kind::And } else { Kind::Or }, 1)
            }
            ('?', b'?') => (Kind::OrElse, 2),
            ('?', _) => (Kind::Question, 1),
            ('+', b'=') => (Kind::SetAdd, 2),
            ('+', _) => (Kind::Plus, 1),
            ('-', b'>') => (Kind::Arrow, 2),
            ('-', b'=') => (Kind::SetSub, 2),
            ('-', _) => (Kind::Minus, 1),
            ('*', b'=') => (Kind::SetMul, 2),
            ('*', _) => (Kind::Star, 1),
            ('/', b'=') => (Kind::SetDiv, 2),
            ('/', _) => (Kind::Slash, 1),
            ('%', _) => (Kind::Percent, 1),
            ('.', b'.') => (Kind::DotDot, 2),
            ('.', _) => (Kind::Dot, 1),
            (',', _) => (Kind::Comma, 1),
            (':', _) => (Kind::Colon, 1),
            ('(', _) => (Kind::ParenOpen, 1),
            (')', _) => (Kind::ParenClose, 1),
            ('[', _) => (Kind::BracketOpen, 1),
            (']', _) => (Kind::BracketClose, 1),
            ('{', _) => {
                if let Some(value) = self.values.last_mut() {
                    value.braces += 1;
                }
                (Kind::BraceOpen, 1)
            }
            ('}', _) => match self.values.last_mut() {
                Some(value) if value.braces == 0 => {
                    let quote = value.quote;
                    self.values.pop();
                    self.at += 1;
                    self.push(Kind::ValueClose, start);
                    return self.text(quote);
                }
                value => {
                    if let Some(value) = value {
                        value.braces -= 1;
                    }
                    (Kind::BraceClose, 1)
                }
            },
            (';', _) => {
                self.at += 1;
                // Whoever writes one writes many, and it's one habit.
                let first = *self.semicolon.get_or_insert(self.out.errors.len());
                if first == self.out.errors.len() {
                    self.error(
                        start,
                        self.at,
                        "There is no `;`. The end of the line ends a statement",
                        "leave out every one",
                    );
                }
                if self.ends_line(0) {
                    let end = self.at;
                    self.out.errors[first].edit(Span { start, end }, "");
                }
                self.line = true;
                return;
            }
            _ => {
                self.at += c.len_utf8();
                if c == '\\' && !self.values.is_empty() {
                    self.error(
                        start,
                        self.at,
                        "`\\` means nothing inside `{ }` of a text",
                        "write `\\{` for a literal `{` in a text",
                    );
                    return;
                }
                let shown: String = if c == '\\' {
                    "\\".into()
                } else {
                    c.escape_debug().collect()
                };
                self.error(start, self.at, format!("`{shown}` means nothing here"), "");
                return;
            }
        };
        self.at += length;
        self.push(kind, start);
    }
}
