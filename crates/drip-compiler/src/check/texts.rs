//! `tr(..)`: the build looks for all of them, so each has to be a plain text.

use super::*;
use crate::texts::{Raw, escaped, pieces, placed, values, written};

const CODE: &str = "E091";

impl<'a> Checker<'a> {
    /// Notes a text for the translators. Without a mistake in it, nothing.
    pub(super) fn tr(&mut self, inputs: &[Option<Expr>], span: Span) {
        let [Some(words), one, about] = inputs else {
            return;
        };
        if words.ty.is_wrong() {
            return;
        }
        let Some(raw) = self.pieces_of(words, "What `tr` gets") else {
            return;
        };
        let typed: Vec<&Expr> = match &words.kind {
            ExprKind::Text(pieces) => pieces.iter().filter_map(value_in).collect(),
            _ => vec![],
        };
        if raw.is_empty() {
            self.error(
                CODE,
                words.span,
                "There is nothing to translate in this text",
                "",
            );
            return;
        }
        if edge(&raw) {
            self.error(
                CODE,
                words.span,
                "A text to translate can't begin or end with a space, which nobody sees in a file",
                "put it outside, as in `\"{tr(\"Name\")} \"`, or use a `gap`",
            );
            return;
        }
        let names = values(&raw);
        let place = |it: &Raw| match it {
            Raw::Value(name) => names.iter().position(|it| it == name),
            Raw::Text(_) => None,
        };
        let order: Vec<usize> = raw.iter().filter_map(place).collect();
        let mut both = order.iter().zip(&typed);
        let counts = |value: &Expr| {
            let shown = shows_int(value).filter(|&(id, _)| {
                self.decls[id].file == self.language && self.decls[id].name == "show"
            });
            *value.ty.open().0 == Type::Int || shown.is_some()
        };
        let first = both.find(|(_, value)| counts(value)).map(|(at, _)| *at);
        let mut count = None;
        let key = written(&raw);
        let main = placed(raw, &names).expect("these are its own values");
        let mut own = vec![main];
        if let Some(one) = one {
            let Some(raw) = self.pieces_of(one, "What `one:` gets") else {
                return;
            };
            let Some(at) = first else {
                self.error(
                    CODE,
                    one.span,
                    "`one:` is for a text with a whole number in it, which says how many there are",
                    "leave it out, or put the number into the text",
                );
                return;
            };
            match placed(raw, &names) {
                Ok(parts) => own.insert(0, parts),
                Err(value) => {
                    self.error(
                        CODE,
                        one.span,
                        format!("`{{{value}}}` isn't in the text itself"),
                        "both have the same values, only the number can be left out here",
                    );
                    return;
                }
            }
            count = Some(at);
        }
        let about = match about {
            None => String::new(),
            Some(about) => match crate::typed::written(about) {
                Some(text) if !text.trim().is_empty() && !text.contains('\n') => {
                    text.trim().to_string()
                }
                _ => {
                    self.error(
                        CODE,
                        about.span,
                        "`about:` is for the translator, so it's a plain text on one line",
                        "write what the text means, such as `\"a day off\"`",
                    );
                    return;
                }
            },
        };
        let words = Words {
            file: self.ctx.file,
            span,
            words: key,
            about,
            values: names,
            count,
            own,
            message: false,
        };
        // A body can be looked at twice.
        if !self.words_at.insert((words.file, words.span)) {
            return;
        }
        let key = words.key();
        if let Some(&at) = self.words_key.get(&key) {
            let other = &self.words[at];
            if other.count.is_some() != words.count.is_some() {
                let (file, place) = (other.file, other.span);
                self.error(
                    CODE,
                    span,
                    "This text is there twice, and only one of them has `one:`",
                    "give both the same `one:`. When they mean different things, one gets an `about:`",
                )
                .note(file, place, "the other one");
            }
        } else {
            self.words_key.insert(key, self.words.len());
        }
        self.words.push(words);
    }

    /// The text as it's written between the quotes.
    fn pieces_of(&mut self, value: &Expr, what: &str) -> Option<Vec<Raw>> {
        let source = self.source(value.span);
        let inside = source.strip_prefix('"').and_then(|it| it.strip_suffix('"'));
        let inside = inside.filter(|_| matches!(value.kind, ExprKind::Text(_)));
        if let Some(raw) = inside.and_then(|it| pieces(it).ok()) {
            return Some(raw);
        }
        self.error(
            CODE,
            value.span,
            format!("{what} has to be a text that is written right here, because the build looks for all of them"),
            "write it as `tr(\"..\")`. When there are several, put `tr` around each where it's written",
        );
        None
    }

    /// The messages of errors are for people too, and an `enum` has no place for a `tr`.
    pub(super) fn messages(&mut self) {
        let mut all = vec![];
        for decl in &self.decls {
            let DeclKind::Enum { cases, .. } = &decl.kind else {
                continue;
            };
            for text in cases.iter().filter_map(|case| case.message.as_deref()) {
                all.push(Words {
                    file: decl.file,
                    span: decl.span,
                    words: escaped(text),
                    about: String::new(),
                    values: vec![],
                    count: None,
                    own: vec![vec![Part::Text(text.into())]],
                    message: true,
                });
            }
        }
        self.words.extend(all);
    }
}

fn value_in(piece: &Piece) -> Option<&Expr> {
    match piece {
        Piece::Value(value) => Some(value),
        Piece::Text(_) => None,
    }
}

/// The function and the number of a call such as `n.show()`, which has only an `int`.
pub(crate) fn shows_int(value: &Expr) -> Option<(Id, &Expr)> {
    let ExprKind::Call(call) = &value.kind else {
        return None;
    };
    match (&call.to, &*call.inputs) {
        (Target::Decl(id), [Some(n)]) if n.ty == Type::Int => Some((*id, n)),
        _ => None,
    }
}

fn edge(raw: &[Raw]) -> bool {
    let first =
        matches!(raw.first(), Some(Raw::Text(text)) if text.starts_with(char::is_whitespace));
    let last = matches!(raw.last(), Some(Raw::Text(text)) if text.ends_with(char::is_whitespace));
    first || last
}
