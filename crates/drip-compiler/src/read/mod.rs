//! Reads words into a tree, by going down from files to values. After an error it goes on with the next statement or
//! the next thing in a list.

mod items;
mod types;
mod values;

use crate::error::{Error, Span};
use crate::tree::{Block, File, Name, Path};
use crate::words::{Comment, Kind, Word, split};

/// How deep brackets, blocks and signs can be inside each other. Whatever walks the tree later calls itself for each
/// level, so this is what keeps the stack from running out. A tree is at most twice as deep as this.
const DEEPEST: usize = 64;

/// The error is already noted. Whoever knows where the next thing starts goes on from there.
pub struct Stop;
type Res<T> = Result<T, Stop>;

/// What the formatter needs to know about the words.
pub struct Layout {
    pub words: Vec<Word>,
    pub comments: Vec<Comment>,
    /// No space goes before this word.
    pub tight: Vec<bool>,
    /// The formatter leaves out these words: the second `name` of `Row(name: name)`, and `: id` of `Item { id: id }`.
    pub short: Vec<usize>,
    /// In no order. One is inside another or apart from it.
    pub parts: Vec<Part>,
}

/// Words that are laid out together: on one line, or broken at its points.
pub struct Part {
    pub kind: PartKind,
    pub start: usize,
    /// The last word.
    pub end: usize,
    /// The words that can start a line.
    pub points: Vec<usize>,
    /// The open braces of an `if`.
    pub blocks: Vec<usize>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PartKind {
    /// Things with a comma or a line break between them, in any brackets.
    List,
    /// Statements and the like, with two spaces or a line break between them, in braces.
    Block,
    /// `a && b && c`
    Signs,
    /// `cards.filter(..).map(..)`, and a `source` after its `=`.
    Dots,
    If,
    /// Always on one line.
    Text,
}

/// Where a statement is, which decides if it can be `state`, `on` or `look`.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Place {
    Function,
    View,
    Behavior,
    Fragment,
}

/// What a value can't be followed by. Brackets start again with nothing.
#[derive(Clone, Copy, Default)]
struct Limits {
    /// The next `{` starts the branch.
    brace: bool,
    /// A line that starts with a dot is the next case of a `match`.
    dot_line: bool,
    /// The next `=>` starts what a case does.
    arrow: bool,
}

struct Reader<'a> {
    source: &'a str,
    words: Vec<Word>,
    comments: Vec<Comment>,
    at: usize,
    /// A line break before this word means nothing.
    joined: usize,
    limits: Limits,
    depth: usize,
    /// Levels below what is being read. Signs and dots add levels without going deeper in the reader.
    levels: usize,
    errors: Vec<Error>,
    /// Where an open bracket was found to have no end. The ones around it have the same mistake.
    unclosed: usize,
    fragment: bool,
    /// Reading `language.drip`, whose empty built-ins keep `in:` on `time` functions.
    language: bool,
    /// Inside a theme, where a `view` can stand too.
    theme: bool,
    /// The function after `checked by` in what is being read.
    checker: Option<Name>,
    tight: Vec<bool>,
    short: Vec<usize>,
    parts: Vec<Part>,
}

pub fn read(source: &str, fragment: bool) -> (File, Vec<Error>, Layout) {
    read_with(source, fragment, false)
}

pub(crate) fn read_language(source: &str) -> (File, Vec<Error>, Layout) {
    read_with(source, false, true)
}

fn read_with(source: &str, fragment: bool, language: bool) -> (File, Vec<Error>, Layout) {
    let split = split(source);
    let tight = vec![false; split.words.len()];
    let mut reader = Reader {
        source,
        words: split.words,
        comments: split.comments,
        at: 0,
        joined: 0,
        limits: Limits::default(),
        depth: 0,
        levels: 0,
        errors: vec![],
        unclosed: usize::MAX,
        fragment,
        language,
        theme: false,
        checker: None,
        tight,
        short: vec![],
        parts: vec![],
    };
    let items = reader.sequence(None, Reader::item);
    let errors = one_for_each_line(source, split.errors, reader.errors);
    let Reader {
        words,
        comments,
        tight,
        short,
        parts,
        ..
    } = reader;
    (
        File { items },
        errors,
        Layout {
            words,
            comments,
            tight,
            short,
            parts,
        },
    )
}

/// A mistake often makes the rest of its line look wrong too, and a wrong word says more than what it led to.
fn one_for_each_line(source: &str, words: Vec<Error>, rest: Vec<Error>) -> Vec<Error> {
    let mut errors: Vec<_> = words.into_iter().chain(rest).collect();
    let breaks: Vec<usize> = source.match_indices('\n').map(|(at, _)| at).collect();
    let line = |error: &Error| breaks.partition_point(|&at| at < error.span.start);
    // Sorting keeps the order in a line: wrong words first, then the first thing the reader found.
    errors.sort_by_key(line);
    errors.dedup_by_key(|error| line(error));
    errors
}

impl Reader<'_> {
    // Words.

    /// The next word, or `Line` when the line ends here.
    fn kind(&self) -> Kind {
        self.ahead(0)
    }

    /// The same, some words later.
    fn ahead(&self, count: usize) -> Kind {
        let Some(word) = self.words.get(self.at + count) else {
            return Kind::End;
        };
        if word.line && self.joined != self.at + count && word.kind != Kind::End {
            Kind::Line
        } else {
            word.kind
        }
    }

    /// The next word, also when it's on another line.
    fn raw(&self) -> Kind {
        self.words[self.at].kind
    }

    fn text(&self, at: usize) -> &str {
        self.words
            .get(at)
            .map_or("", |word| &self.source[word.start..word.end])
    }

    fn is(&self, name: &str) -> bool {
        self.kind() == Kind::Name && self.text(self.at) == name
    }

    fn bump(&mut self) -> usize {
        let at = self.at;
        if self.raw() != Kind::End {
            self.at += 1;
        }
        at
    }

    fn eat(&mut self, kind: Kind) -> bool {
        let found = self.kind() == kind;
        if found {
            self.bump();
        }
        found
    }

    /// The line goes on here, after a comma, an operator or an open bracket.
    fn join(&mut self) {
        self.joined = self.at;
    }

    /// The next word touches the one before it.
    fn tighten(&mut self) {
        self.tight[self.at] = true;
    }

    /// Bytes between the next word and the one before it. A tab counts as two.
    fn gap(&self) -> usize {
        let (from, to) = (
            self.words[self.at.max(1) - 1].end,
            self.words[self.at].start,
        );
        self.source
            .get(from..to)
            .map_or(0, |gap| gap.len() + gap.matches('\t').count())
    }

    /// From this word to the last one that was read.
    fn span(&self, from: usize) -> Span {
        let start = self.words[from].start;
        Span {
            start,
            end: self.words[self.at.max(1) - 1].end.max(start),
        }
    }

    fn word_span(&self, at: usize) -> Span {
        Span {
            start: self.words[at].start,
            end: self.words[at].end,
        }
    }

    /// The `///` lines right above the next word.
    fn doc(&self) -> Option<String> {
        let (from, to) = self.words[self.at].comments;
        let texts = self.comments[from..to]
            .iter()
            .map(|c| &self.source[c.start..c.end]);
        let mut lines: Vec<&str> = texts
            .rev()
            .map_while(|text| text.strip_prefix("///"))
            .collect();
        lines.reverse();
        let lines: Vec<_> = lines
            .iter()
            .map(|line| line.strip_prefix(' ').unwrap_or(line))
            .collect();
        if lines.is_empty() {
            None
        } else {
            Some(lines.join("\n"))
        }
    }

    // Errors.

    fn error_at(&mut self, span: Span, message: impl Into<String>, fix: &str) -> Stop {
        let fix = if fix.is_empty() {
            None
        } else {
            Some(fix.to_string())
        };
        self.errors.push(Error {
            code: "E001".into(),
            span,
            message: message.into(),
            fix,
            ..Error::default()
        });
        Stop
    }

    /// An error at the next word, or at the end of the line when that is what's wrong.
    fn error(&mut self, message: impl Into<String>, fix: &str) -> Stop {
        let mut span = self.word_span(self.at);
        if matches!(self.kind(), Kind::Line | Kind::End) && self.at > 0 {
            let end = self.words[self.at - 1].end;
            span = Span { start: end, end };
        }
        self.error_at(span, message, fix)
    }

    /// An error at the next word, which has exactly one word that belongs there.
    fn replace(&mut self, right: &str) -> Stop {
        let span = self.word_span(self.at);
        let stop = self.error(
            format!("There is no {}", self.found()),
            &format!("write `{right}`"),
        );
        if let Some(error) = self.errors.last_mut() {
            error.edit(span, right);
        }
        stop
    }

    /// The next word, for a message.
    fn found(&self) -> String {
        match self.kind() {
            Kind::Line => "the end of the line".into(),
            Kind::End => "the end of the file".into(),
            Kind::Quote | Kind::Piece | Kind::QuoteEnd => "a text".into(),
            _ => format!("`{}`", self.text(self.at)),
        }
    }

    fn expected(&mut self, what: &str) -> Stop {
        let found = self.found();
        self.error(format!("Expected {what}, but found {found}"), "")
    }

    fn expect(&mut self, kind: Kind, what: &str) -> Res<usize> {
        if self.kind() == kind {
            Ok(self.bump())
        } else {
            Err(self.expected(what))
        }
    }

    /// Goes past a mistake: to the end of the line or of the brackets around it, and in a list to the next comma.
    fn skip(&mut self, comma: bool) {
        let mut open = vec![];
        while self.raw() != Kind::End && !self.starts_declaration() {
            let kind = self.kind();
            if open.is_empty()
                && (kind == Kind::Line || closes(kind) || comma && kind == Kind::Comma)
            {
                return;
            }
            let raw = self.raw();
            if let Some(end) = end_of(raw) {
                open.push(end);
            } else if closes(raw) {
                match open.iter().rposition(|&end| end == raw) {
                    Some(at) => open.truncate(at),
                    None => return,
                }
            }
            self.bump();
        }
    }

    /// After a mistake before a block, the block itself can still be read.
    fn skip_to_brace<T>(&mut self, read: Res<T>) -> Res<Option<T>> {
        if let Ok(value) = read {
            return Ok(Some(value));
        }
        let mut open = 0;
        while !matches!(self.kind(), Kind::Line | Kind::End) {
            match self.raw() {
                Kind::BraceOpen if open == 0 => return Ok(None),
                Kind::BraceClose | Kind::ValueClose if open == 0 => return Err(Stop),
                kind if end_of(kind).is_some() => open += 1,
                kind if closes(kind) => open = open.max(1) - 1,
                _ => {}
            }
            self.bump();
        }
        Err(Stop)
    }

    /// The next word starts something that stands only at the top of a file, and it isn't moved in. So the brackets
    /// before it have no end.
    fn starts_declaration(&self) -> bool {
        let word = self.words[self.at];
        if !word.line || self.source.as_bytes()[word.start - 1] != b'\n' {
            return false;
        }
        let next = self.words.get(self.at + 1).map_or(Kind::End, |word| {
            if word.line { Kind::Line } else { word.kind }
        });
        match self.text(self.at) {
            "fn" => true,
            "test" | "always" => next == Kind::Quote,
            "pub" => matches!(next, Kind::Name | Kind::Fn | Kind::Let),
            "single" | "word" | "worker" => next == Kind::Fn,
            "value" => next == Kind::Name && self.text(self.at + 1) == "type",
            "view" => next == Kind::Name && !self.theme,
            "use" | "needs" | "type" | "enum" | "screen" | "scope" | "effect" | "theme"
            | "behavior" => next == Kind::Name,
            _ => false,
        }
    }

    fn unclosed(&mut self, open: usize) {
        if self.unclosed != self.at {
            let sign = self.text(open).to_string();
            let end = match self.words[open].kind {
                Kind::ParenOpen => ")",
                Kind::BracketOpen => "]",
                _ => "}",
            };
            self.error_at(
                self.word_span(open),
                format!("This `{sign}` is never closed"),
                &format!("add a `{end}`"),
            );
        }
        self.unclosed = self.at;
        // The line break before the next word ends what the bracket belongs to.
        self.joined = usize::MAX;
    }

    // Shapes that many things share.

    /// Goes a level deeper.
    fn nested<T>(&mut self, read: impl FnOnce(&mut Self) -> Res<T>) -> Res<T> {
        if self.depth >= DEEPEST {
            return Err(self.too_deep());
        }
        self.depth += 1;
        let levels = std::mem::take(&mut self.levels);
        let result = read(self);
        self.levels = levels.max(self.levels + 1);
        self.depth -= 1;
        result
    }

    /// What was just read goes inside something new.
    fn wrap(&mut self) -> Res<()> {
        self.levels += 1;
        if self.levels > DEEPEST {
            Err(self.too_deep())
        } else {
            Ok(())
        }
    }

    fn too_deep(&mut self) -> Stop {
        let message = format!("This is more than {DEEPEST} levels deep");
        self.error(
            message,
            "give a part of it a name with `let`, or move it to a function",
        )
    }

    fn part(&mut self, kind: PartKind, start: usize, points: Vec<usize>) {
        self.parts.push(Part {
            kind,
            start,
            end: self.at - 1,
            points,
            blocks: vec![],
        });
    }

    /// Things in brackets, with commas or line breaks between them. The next word is the open bracket.
    fn list<T>(&mut self, close: Kind, mut read: impl FnMut(&mut Self) -> Res<T>) -> Vec<T> {
        let limits = std::mem::take(&mut self.limits);
        let open = self.bump();
        let (mut things, mut points) = (vec![], vec![]);
        loop {
            self.join();
            let kind = self.raw();
            if kind == close {
                self.bump();
                break;
            }
            let word = self.words[self.at];
            let statement = matches!(
                kind,
                Kind::Let
                    | Kind::Var
                    | Kind::Return
                    | Kind::For
                    | Kind::While
                    | Kind::Break
                    | Kind::Continue
            );
            if matches!(kind, Kind::End | Kind::BraceClose | Kind::ValueClose)
                || self.starts_declaration()
                || word.line && statement
            {
                self.unclosed(open);
                break;
            }
            if closes(kind) {
                let (sign, wrong) = (self.text(open).to_string(), self.found());
                self.error(format!("{wrong} can't close a `{sign}`"), "");
                self.bump();
                break;
            }
            let before = self.at;
            points.push(before);
            match read(self) {
                Ok(thing) => things.push(thing),
                Err(Stop) => self.skip(true),
            }
            if self.eat(Kind::Comma)
                || matches!(self.kind(), Kind::Line | Kind::End)
                || closes(self.raw())
            {
                continue;
            }
            let fix = match self.kind() {
                _ if self.sign_in_letters() => "",
                Kind::Set => "write `name: value`",
                Kind::Name | Kind::Quote | Kind::Int => "put a `,` between them",
                _ => "",
            };
            let found = self.found();
            self.error(
                format!("Expected a `,` or the end of the list, but found {found}"),
                fix,
            );
            self.skip(true);
            self.eat(Kind::Comma);
            if self.at == before {
                self.bump();
            }
        }
        self.part(PartKind::List, open, points);
        self.limits = limits;
        things
    }

    /// Statements and the like, up to a `}` or the end of the file. Each has its own line, or two spaces before it.
    fn sequence<T>(
        &mut self,
        open: Option<usize>,
        mut read: impl FnMut(&mut Self) -> Res<T>,
    ) -> Vec<T> {
        let limits = std::mem::take(&mut self.limits);
        let (mut things, mut points) = (vec![], vec![]);
        loop {
            self.join();
            let kind = self.raw();
            if kind == Kind::End || open.is_some() && self.starts_declaration() {
                if let Some(open) = open {
                    self.unclosed(open);
                }
                break;
            }
            if kind == Kind::BraceClose && open.is_some() {
                self.bump();
                break;
            }
            if closes(kind) {
                let found = self.found();
                self.error(
                    format!("This {found} closes nothing"),
                    "leave it out, or add what it should close",
                );
                self.bump();
                continue;
            }
            let before = self.at;
            points.push(before);
            match read(self) {
                Ok(thing) => things.push(thing),
                Err(Stop) => self.skip(false),
            }
            if self.at == before {
                self.bump();
            } else if !matches!(self.kind(), Kind::Line | Kind::End) && !closes(self.raw()) {
                self.next_on_line();
            }
        }
        if let Some(open) = open {
            self.part(PartKind::Block, open, points);
        } else {
            self.parts.push(Part {
                kind: PartKind::Block,
                start: 0,
                end: self.at,
                points,
                blocks: vec![],
            });
        }
        self.limits = limits;
        things
    }

    /// Something follows a whole statement on its line.
    fn next_on_line(&mut self) {
        let found = self.found();
        let message = format!("The statement ends before {found}");
        match self.kind() {
            Kind::Else => {
                self.misplaced_else();
            }
            Kind::Comma => {
                self.error(message, "leave out the `,`");
            }
            Kind::Set => {
                self.error(
                    "Only a name, a field or a place in a list can be set",
                    "to compare, use `==`",
                );
            }
            Kind::Colon | Kind::FatArrow | Kind::Arrow | Kind::BraceOpen => {
                self.error(message, "");
            }
            _ if self.sign_in_letters() => {}
            _ if self.gap() < 2 => {
                let fix = "put the next statement on its own line, or two spaces after this one";
                self.error(message, fix);
            }
            _ => return,
        }
        self.skip(false);
    }

    /// `a and b`. The error is noted when it's one.
    fn sign_in_letters(&mut self) -> bool {
        let right = if self.is("and") {
            "&&"
        } else if self.is("or") {
            "||"
        } else {
            return false;
        };
        self.replace(right);
        true
    }

    fn misplaced_else(&mut self) -> Stop {
        self.error(
            "`else` can't be here",
            "it goes after an `if`, after the value of a `let` or an `=`, or after a call on its own line",
        )
    }

    /// A block in braces. `names` allows `{ a, b => .. }`.
    fn block(&mut self, place: Place, names: bool) -> Res<Block> {
        if self.kind() != Kind::BraceOpen {
            let found = self.found();
            return Err(self.error(
                format!("Expected a block, but found {found}"),
                "put it in `{ }`",
            ));
        }
        self.nested(|r| {
            let open = r.bump();
            let count = if names { r.names_before_arrow() } else { 0 };
            let mut names = vec![];
            for _ in 0..count {
                r.join();
                names.push(r.name_or_any("a name")?);
                r.eat(Kind::Comma);
            }
            if count > 0 {
                r.bump();
            }
            let statements = r.sequence(Some(open), |r| r.statement(place));
            Ok(Block {
                names,
                statements,
                span: r.span(open),
            })
        })
    }

    /// How many names come before a `=>`, as in `a, b =>`. 0 when it's something else.
    fn names_before_arrow(&self) -> usize {
        let kind = |at: usize| self.words.get(at).map_or(Kind::End, |word| word.kind);
        let mut at = self.at;
        while kind(at) == Kind::Name {
            match kind(at + 1) {
                Kind::Comma => at += 2,
                Kind::FatArrow => return (at - self.at) / 2 + 1,
                _ => return 0,
            }
        }
        0
    }

    /// A name that can't be `_`.
    fn name(&mut self, what: &str) -> Res<Name> {
        if self.is("_") {
            return Err(self.error(
                "`_` isn't a name",
                "only `match`, `for` and small functions take `_`; pick a name here",
            ));
        }
        self.name_or_any(what)
    }

    fn name_or_any(&mut self, what: &str) -> Res<Name> {
        let text = self.text(self.at).to_string();
        match self.kind() {
            Kind::Name if matches!(text.as_str(), "null" | "undefined") => Err(self.error(
                format!("`{text}` can't be a name"),
                "pick another name; for nothing, write `nil`",
            )),
            Kind::Name => {
                let at = self.bump();
                Ok(Name {
                    text,
                    span: self.word_span(at),
                })
            }
            _ if self.kind() != Kind::Line && crate::words::reserved(&text).is_some() => Err(self
                .error(
                    format!("`{text}` is a word of the language, so it can't be a name"),
                    "pick another name",
                )),
            _ => Err(self.expected(what)),
        }
    }

    /// The name of `what`, which starts with a capital letter.
    fn capital(&mut self, what: &str) -> Res<Name> {
        let name = self.name(&format!("the name of {what}"))?;
        if name.text.starts_with(|c: char| !c.is_ascii_uppercase()) {
            let mut letters = name.text.trim_start_matches('_').chars();
            let fixed: String = letters
                .next()
                .map(|c| c.to_ascii_uppercase())
                .into_iter()
                .chain(letters)
                .collect();
            let message = format!("The name of {what} starts with a capital letter");
            self.error_at(name.span, message, &format!("write `{fixed}`"));
        }
        Ok(name)
    }

    /// The name of `what`, which is written in lower case.
    fn lower(&mut self, what: &str) -> Res<Name> {
        let name = self.name(&format!("the name of {what}"))?;
        if name.text.contains(|c: char| c.is_ascii_uppercase()) {
            let mut fixed = String::new();
            for c in name.text.chars() {
                if c.is_ascii_uppercase() && !fixed.is_empty() && !fixed.ends_with('_') {
                    fixed.push('_');
                }
                fixed.push(c.to_ascii_lowercase());
            }
            let message = format!("The name of {what} is written in lower case");
            self.error_at(name.span, message, &format!("write `{fixed}`"));
        }
        Ok(name)
    }

    /// `Course` or `vtop.Course`.
    fn path(&mut self, what: &str) -> Res<Path> {
        let start = self.at;
        let mut names = vec![self.name(what)?];
        while self.kind() == Kind::Dot {
            self.tighten();
            self.bump();
            self.tighten();
            names.push(self.name("a name after the dot")?);
        }
        Ok(Path {
            names,
            span: self.span(start),
        })
    }
}

fn end_of(open: Kind) -> Option<Kind> {
    Some(match open {
        Kind::ParenOpen => Kind::ParenClose,
        Kind::BracketOpen => Kind::BracketClose,
        Kind::BraceOpen => Kind::BraceClose,
        Kind::ValueOpen => Kind::ValueClose,
        _ => return None,
    })
}

fn closes(kind: Kind) -> bool {
    matches!(
        kind,
        Kind::ParenClose | Kind::BracketClose | Kind::BraceClose | Kind::ValueClose
    )
}
