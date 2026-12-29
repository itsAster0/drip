//! Statements and values.

use super::{Limits, PartKind, Place, Reader, Res, Stop};
use crate::tree::*;
use crate::words::{Kind, Word, milliseconds};

/// The sign, and how strongly it holds: more is stronger.
fn sign(kind: Kind) -> Option<(Binary, u8)> {
    Some(match kind {
        Kind::Star => (Binary::Mul, 9),
        Kind::Slash => (Binary::Div, 9),
        Kind::Percent => (Binary::Rem, 9),
        Kind::Plus => (Binary::Add, 8),
        Kind::Minus => (Binary::Sub, 8),
        Kind::DotDot => (Binary::Range, RANGE),
        Kind::Less => (Binary::Less, COMPARE),
        Kind::LessEqual => (Binary::LessEqual, COMPARE),
        Kind::More => (Binary::More, COMPARE),
        Kind::MoreEqual => (Binary::MoreEqual, COMPARE),
        Kind::Equal => (Binary::Equal, 5),
        Kind::NotEqual => (Binary::NotEqual, 5),
        Kind::And => (Binary::And, 4),
        Kind::Or => (Binary::Or, 3),
        Kind::OrElse => (Binary::OrElse, 2),
        _ => return None,
    })
}

const RANGE: u8 = 7;
const COMPARE: u8 = 6;

impl Reader<'_> {
    pub(super) fn statement(&mut self, place: Place) -> Res<Stmt> {
        let start = self.at;
        let kind = self.statement_kind(place)?;
        Ok(Stmt {
            kind,
            span: self.span(start),
        })
    }

    fn statement_kind(&mut self, place: Place) -> Res<StmtKind> {
        match self.kind() {
            Kind::Let | Kind::Var => return Ok(StmtKind::Let(self.let_()?)),
            Kind::Return => {
                self.bump();
                let ends =
                    matches!(self.kind(), Kind::Line | Kind::End) || super::closes(self.raw());
                return Ok(StmtKind::Return(if ends {
                    None
                } else {
                    Some(self.value()?)
                }));
            }
            Kind::Break => {
                self.bump();
                return Ok(StmtKind::Break);
            }
            Kind::Continue => {
                self.bump();
                return Ok(StmtKind::Continue);
            }
            Kind::For => return self.for_(),
            Kind::While => {
                self.bump();
                let condition = self.condition(Self::value)?;
                let body = self.block(Place::Function, false)?;
                return Ok(StmtKind::While {
                    condition: condition.ok_or(Stop)?,
                    body,
                });
            }
            Kind::Fn => {
                let fix = "put it at the top of the file, or write `let f = x => ..`";
                return Err(self.error("A function can't be inside another one", fix));
            }
            Kind::Else => return Err(self.misplaced_else()),
            Kind::Name => {
                if let Some(kind) = self.word_statement(place)? {
                    return Ok(kind);
                }
                self.other_language()?;
                if self.ahead(1) == Kind::Colon {
                    let name = self.text(self.at).to_string();
                    let fix = format!(
                        "write `let {name}: ..` for a new value, or `{name} = ..` to set one"
                    );
                    self.bump();
                    return Err(self.error("A statement can't have a `:` here", &fix));
                }
            }
            kind if sign(kind).is_some() && kind != Kind::Minus => {
                let found = self.found();
                let fix = "put it at the end of the line before";
                return Err(self.error(format!("A line can't start with {found}"), fix));
            }
            _ => {}
        }
        let start = self.at;
        let value = self.value()?;
        let with = match self.kind() {
            Kind::Set => None,
            Kind::SetAdd => Some(Binary::Add),
            Kind::SetSub => Some(Binary::Sub),
            Kind::SetMul => Some(Binary::Mul),
            Kind::SetDiv => Some(Binary::Div),
            Kind::Line if self.raw() != Kind::Else => {
                return Ok(StmtKind::Expr {
                    value,
                    handler: None,
                });
            }
            _ => {
                if self.raw() == Kind::Else && !matches!(value.kind, ExprKind::Call { .. }) {
                    return Err(self.misplaced_else());
                }
                return Ok(StmtKind::Expr {
                    value,
                    handler: self.handler()?,
                });
            }
        };
        if let ExprKind::IfThere { .. } = &value.kind {
            return Err(self.sets_if_there(&value));
        }
        if !matches!(
            value.kind,
            ExprKind::Name(_) | ExprKind::Member { .. } | ExprKind::Index { .. }
        ) {
            let fix = "to compare, use `==`";
            return Err(self.error_at(
                self.span(start),
                "Only a name, a field or a place in a list can be set",
                fix,
            ));
        }
        self.bump();
        self.join();
        let (to, value) = (value, self.value()?);
        Ok(StmtKind::Set {
            to,
            with,
            value,
            handler: self.handler()?,
        })
    }

    /// A statement that starts with a word that is a name elsewhere.
    fn word_statement(&mut self, place: Place) -> Res<Option<StmtKind>> {
        let next = self.ahead(1);
        let word = self.text(self.at);
        let is_look = word == "look" && next == Kind::BraceOpen && place == Place::Behavior;
        let has_place = word == "saved" && next == Kind::ParenOpen && self.ahead(2) == Kind::In;
        if next != Kind::Name && !is_look && !has_place {
            return Ok(None);
        }
        let (kind, places) = match word {
            "state" | "saved" | "source" => {
                let word = word.to_string();
                if place == Place::Function {
                    self.error(
                        format!("`{word}` can't be inside a function or a block"),
                        "move it to the top of the file, the screen or the view. A row that keeps something is a `view` of its own. A function has `var`",
                    );
                }
                let kind = match self.state_or_source()? {
                    ItemKind::Source(source) => StmtKind::Source(source),
                    ItemKind::State(state) => StmtKind::State(state),
                    ItemKind::SourcePlace(_) => {
                        self.error(
                            "`saved source in` belongs in `app.drip` or a `scope`",
                            "move it to `app.drip`, inside a `scope`, or write `saved(in: .device) source` on one source",
                        );
                        return Err(Stop);
                    }
                    _ => return Err(Stop),
                };
                return Ok(Some(kind));
            }
            "on" => (
                StmtKind::On,
                "the top of the file, a scope, a screen, a view or a behaviour",
            ),
            "look" if is_look => return Ok(Some(StmtKind::Look(self.look()?))),
            "use" | "needs" | "type" | "enum" | "screen" | "view" | "look" | "theme" | "scope"
            | "effect" | "behavior" => {
                let word = word.to_string();
                return Err(self.error(
                    format!("`{word}` can't be inside a block"),
                    "move it to the top of the file",
                ));
            }
            _ => return Ok(None),
        };
        // This one can stand in an `if`, which says when it counts. The checker knows whether anything is drawn there.
        let is_back = self.text(self.at + 1) == "back" && self.ahead(2) == Kind::BraceOpen;
        if place == Place::Function && !is_back {
            self.error(
                "`on` can't be inside a function or a block",
                &format!("move it to {places}"),
            );
        }
        Ok(Some(kind(self.on()?)))
    }

    pub(super) fn let_(&mut self) -> Res<Let> {
        let word = self.at;
        let var = self.raw() == Kind::Var;
        self.bump();
        match self.kind() {
            Kind::BraceOpen => return self.apart(word),
            Kind::BracketOpen | Kind::ParenOpen => {
                let message = "`let` takes only a record apart, as in `let { id, name } = item`";
                return Err(self.error(message, "write one `let` for each value"));
            }
            _ => {}
        }
        let mut names = vec![self.name("a name")?];
        while self.eat(Kind::Comma) {
            self.join();
            names.push(self.name("a name")?);
        }
        let ty = self.optional_type()?;
        if self.kind() != Kind::Set {
            let (found, name) = (self.found(), &names[0].text);
            let message = format!("`{name}` needs a value, but found {found}");
            let fix = format!("write `{} {name} = 0`, or whatever it is", self.text(word));
            return Err(self.error(message, &fix));
        }
        self.bump();
        self.join();
        let value = self.value()?;
        if names.len() > 1 && (var || !calls_together(&value)) {
            let fix = "write one `let` for each name";
            self.error_at(
                names[1].span,
                "Only `let` with `together` takes several names",
                fix,
            );
        }
        Ok(Let {
            var,
            apart: false,
            names,
            ty,
            value,
            handler: self.handler()?,
        })
    }

    /// `let { attended, total } = course`: fields by their own names, and nothing else. The next word is the `{`.
    fn apart(&mut self, word: usize) -> Res<Let> {
        let (open, errors) = (self.at, self.errors.len());
        if self.words[word].kind == Kind::Var {
            let fix = "write `let { .. }`, and a `var` of its own for what changes";
            self.error_at(self.word_span(word), "Only `let` takes a record apart", fix);
        }
        // The names after a `:`, or nothing when it goes on with something else
        let mut others: Vec<(Name, Option<Name>)> = vec![];
        let names = self.list(Kind::BraceClose, |r| {
            if r.raw() == Kind::DotDot {
                let message = "`let { }` only names the fields it takes";
                return Err(r.error(message, "leave the `..` out"));
            }
            let name = r.name("the name of a field")?;
            if r.eat(Kind::Colon) {
                r.join();
                let other = match r.kind() {
                    Kind::Name => Some(r.name("a name")?),
                    _ => {
                        r.skip(true);
                        None
                    }
                };
                others.push((name.clone(), other));
            }
            Ok(name)
        });
        if names.is_empty() && self.errors.len() == errors {
            let message = "This takes no field out of the record";
            self.error_at(
                self.word_span(open),
                message,
                "name them, as in `let { id, name } = item`",
            );
        }
        if self.kind() == Kind::Colon {
            let message = "The fields have their types already";
            return Err(self.error(message, "leave the type out"));
        }
        self.expect(Kind::Set, "`=` and a record")?;
        self.join();
        let value = self.value()?;
        let of = match &value.kind {
            ExprKind::Name(_) | ExprKind::Member { .. } => {
                &self.source[value.span.start..value.span.end]
            }
            // Written twice, it would be worked out twice.
            _ => "it",
        };
        let of = of.to_string();
        for (name, other) in others {
            let (span, name) = (name.span, name.text);
            let fix = match other {
                Some(other) if other.text == name => format!("write only `{name}`"),
                Some(other) => {
                    format!(
                        "write `let {} = {of}.{name}` on a line of its own",
                        other.text
                    )
                }
                None => format!("write `let {{ .. }} = {of}.{name}` on a line of its own"),
            };
            let message = format!("`{name}` keeps its own name in a `let {{ }}`");
            self.error_at(span, message, &fix);
        }
        Ok(Let {
            var: false,
            apart: true,
            names,
            ty: None,
            value,
            handler: self.handler()?,
        })
    }

    /// `else fail`, `else undo`, `else { }` or `else err { }`, also on the next line.
    fn handler(&mut self) -> Res<Option<Handler>> {
        if self.raw() != Kind::Else {
            return Ok(None);
        }
        self.join();
        let start = self.bump();
        let kind = match self.kind() {
            Kind::Fail => {
                self.bump();
                if self.kind() == Kind::ParenOpen {
                    let fix =
                        "write `else { fail(\"why\") }`, or only `else fail` to pass the error on";
                    return Err(self.error("An `else fail` has no message of its own", fix));
                }
                HandlerKind::Fail
            }
            Kind::Name if self.is("undo") && self.ahead(1) != Kind::BraceOpen => {
                self.bump();
                HandlerKind::Undo
            }
            Kind::Name if self.ahead(1) == Kind::BraceOpen => {
                let error = Some(self.lower("the error")?);
                HandlerKind::Block {
                    error,
                    body: self.block(Place::Function, false)?,
                }
            }
            Kind::BraceOpen => HandlerKind::Block {
                error: None,
                body: self.block(Place::Function, false)?,
            },
            Kind::Return | Kind::Break | Kind::Continue => {
                let word = self.text(self.at).to_string();
                let message = format!("`{word}` after `else` needs braces");
                return Err(self.error(message, &format!("write `else {{ {word} }}`")));
            }
            _ => {
                let found = self.found();
                let fix = "write `else nil`, `else fail`, or `else { return }`";
                return Err(self.error(
                    format!("Expected a value or a block after `else`, but found {found}"),
                    fix,
                ));
            }
        };
        Ok(Some(Handler {
            kind,
            span: self.span(start),
        }))
    }

    fn for_(&mut self) -> Res<StmtKind> {
        self.bump();
        let head = self.condition(|r| {
            if r.kind() == Kind::ParenOpen {
                return Err(r.error("A `for` has no brackets", "write `for item in items { }`"));
            }
            let mut names = vec![r.name_or_any("a name")?];
            if r.eat(Kind::Comma) {
                names.push(r.name_or_any("a name")?);
            }
            r.expect(Kind::In, "`in` and a list")?;
            Ok((names, r.value()?))
        })?;
        let body = self.block(Place::Function, false)?;
        let (names, over) = head.ok_or(Stop)?;
        Ok(StmtKind::For { names, over, body })
    }

    /// Reads something where the next `{` isn't a part of it.
    pub(super) fn before_brace<T>(&mut self, read: impl FnOnce(&mut Self) -> Res<T>) -> Res<T> {
        let limits = self.limits;
        self.limits = Limits {
            brace: true,
            ..limits
        };
        let result = read(self);
        self.limits = limits;
        result
    }

    /// What comes between `if`, `for` or `while` and the block. Nothing when it has a mistake.
    fn condition<T>(&mut self, read: impl FnOnce(&mut Self) -> Res<T>) -> Res<Option<T>> {
        let mut result = self.before_brace(read);
        if result.is_ok() && self.kind() == Kind::Set {
            result = Err(self.error("`=` sets a value", "to compare, use `==`"));
        }
        if result.is_ok() && !matches!(self.kind(), Kind::BraceOpen) {
            if !self.sign_in_letters() {
                let found = self.found();
                self.error(
                    format!("Expected a block, but found {found}"),
                    "write `{ }` around what it does",
                );
            }
            result = Err(Stop);
        }
        self.skip_to_brace(result)
    }

    // Values.

    pub(super) fn value(&mut self) -> Res<Expr> {
        self.nested(|r| r.signs(0))
    }

    /// Values with signs between them that hold more than `weakest`.
    fn signs(&mut self, weakest: u8) -> Res<Expr> {
        let start = self.at;
        let mut left = self.single()?;
        // The last strength, the part that breaks lines at these signs, and the sign before.
        let mut last: Option<(u8, usize, Binary)> = None;
        while let Some((with, strength)) = sign(self.kind()) {
            if strength <= weakest {
                break;
            }
            let again = last.filter(|last| last.0 == strength);
            if let Some((_, _, before)) = again
                && strength == COMPARE
            {
                if before == Binary::Less
                    && with == Binary::More
                    && self.ahead(1) == Kind::ParenOpen
                {
                    return Err(self.error(
                        "A call doesn't take type inputs in `< >`",
                        "write the type on `let`, as in `let x: T = f(..)`",
                    ));
                }
                return Err(self.error(
                    "Only two values can be compared at a time",
                    "write `a < b && b < c`",
                ));
            }
            if again.is_some() && strength == RANGE {
                return Err(self.error("A range has one `..`", ""));
            }
            if with == Binary::Range {
                self.tighten();
            }
            self.bump();
            if with == Binary::Range {
                self.tighten();
                self.three_dots()?;
            }
            self.join();
            let point = self.at;
            let right = self.signs(strength)?;
            match again {
                Some((_, part, _)) => {
                    self.parts[part].points.push(point);
                    self.parts[part].end = self.at - 1;
                }
                None => {
                    last = Some((strength, self.parts.len(), with));
                    self.part(
                        PartKind::Signs,
                        start,
                        if with == Binary::Range {
                            vec![]
                        } else {
                            vec![point]
                        },
                    );
                }
            }
            self.wrap()?;
            let kind = ExprKind::Binary(with, Box::new(left), Box::new(right));
            left = Expr {
                kind,
                span: self.span(start),
            };
        }
        if weakest == 0 && self.is_value_else() {
            let mut chain = vec![left];
            let mut points = vec![];
            while self.is_value_else() {
                self.join();
                points.push(self.bump());
                self.join();
                chain.push(self.signs(1)?);
                self.wrap()?;
            }
            self.part(PartKind::Dots, start, points);
            let mut iter = chain.into_iter().rev();
            let mut acc = iter.next().expect("chain has at least two values");
            for prev in iter {
                let span = crate::error::Span {
                    start: prev.span.start,
                    end: acc.span.end,
                };
                acc = Expr {
                    kind: ExprKind::Binary(Binary::Else, Box::new(prev), Box::new(acc)),
                    span,
                };
            }
            left = acc;
        }
        Ok(left)
    }

    /// Whether `else` here starts a fallback value (not `else fail`, `else undo`, `else { .. }`, `else err { .. }`).
    fn is_value_else(&self) -> bool {
        if self.raw() != Kind::Else {
            return false;
        }
        let next = self.at + 1;
        let Some(word) = self.words.get(next) else {
            return false;
        };
        match word.kind {
            Kind::Colon
            | Kind::Fail
            | Kind::BraceOpen
            | Kind::Return
            | Kind::Break
            | Kind::Continue
            | Kind::Let
            | Kind::Var
            | Kind::For
            | Kind::While
            | Kind::End
            | Kind::BraceClose => false,
            Kind::Name if self.text(next) == "undo" => {
                let after = self.words.get(next + 1);
                if after.is_some_and(|w| w.kind == Kind::BraceOpen && !w.line) {
                    self.limits.brace
                } else {
                    after.is_some_and(|w| {
                        !w.line
                            && (matches!(w.kind, Kind::ParenOpen | Kind::Dot | Kind::BracketOpen)
                                || sign(w.kind).is_some())
                    })
                }
            }
            Kind::Name
                if !self.limits.brace
                    && !self
                        .text(next)
                        .starts_with(|c: char| c.is_ascii_uppercase())
                    && self
                        .words
                        .get(next + 1)
                        .is_some_and(|w| w.kind == Kind::BraceOpen && !w.line) =>
            {
                false
            }
            _ => true,
        }
    }

    fn three_dots(&mut self) -> Res<()> {
        if self.raw() == Kind::Dot {
            Err(self.error("There is no `...`", "write `..`"))
        } else {
            Ok(())
        }
    }

    /// One value, with `!` or `-` before it and dots, calls and places after it.
    fn single(&mut self) -> Res<Expr> {
        let start = self.at;
        let with = match self.kind() {
            Kind::Bang => Unary::Not,
            Kind::Minus => Unary::Minus,
            _ if !self.limits.arrow
                && self.kind() != Kind::Line
                && self.ahead(1) == Kind::FatArrow
                && crate::words::reserved(self.text(self.at)).is_some() =>
            {
                return self.small(1);
            }
            Kind::If => return self.if_(),
            Kind::Match => return self.match_(),
            Kind::Name if !self.limits.arrow && self.names_before_arrow() == 1 => {
                return self.small(1);
            }
            Kind::ParenOpen => {
                if !self.limits.arrow {
                    if let Some(count) = self.names_in_brackets() {
                        return self.small_in_brackets(count);
                    }
                    if let Some(err) = self.typed_in_brackets() {
                        return Err(err);
                    }
                }
                return self.whole();
            }
            _ => return self.whole(),
        };
        self.bump();
        self.tighten();
        let value = self.nested(Self::single)?;
        Ok(Expr {
            kind: ExprKind::Unary(with, Box::new(value)),
            span: self.span(start),
        })
    }

    /// The number of names in `(a, b) =>`.
    fn names_in_brackets(&self) -> Option<usize> {
        let kind = |at: usize| self.words.get(at).map_or(Kind::End, |word| word.kind);
        let (mut at, mut count) = (self.at + 1, 0);
        while kind(at) == Kind::Name {
            count += 1;
            at += 1;
            if kind(at) != Kind::Comma {
                break;
            }
            at += 1;
        }
        (kind(at) == Kind::ParenClose && kind(at + 1) == Kind::FatArrow).then_some(count)
    }

    /// `(x: int?) => { .. }`: types belong on the binding, not on the inputs of `=>`.
    fn typed_in_brackets(&mut self) -> Option<Stop> {
        let kind = |at: usize| self.words.get(at).map_or(Kind::End, |word| word.kind);
        let mut at = self.at + 1;
        let mut params: Vec<(String, String)> = vec![];
        let mut saw_type = false;
        while kind(at) == Kind::Name {
            let name = self.text(at).to_string();
            at += 1;
            let ty = if kind(at) == Kind::Colon {
                saw_type = true;
                at += 1;
                let ty_start = self.words.get(at)?.start;
                let mut depth = 0usize;
                while at < self.words.len() {
                    let k = kind(at);
                    if depth == 0
                        && matches!(k, Kind::Comma | Kind::ParenClose | Kind::Line | Kind::End)
                    {
                        break;
                    }
                    if super::end_of(k).is_some() {
                        depth += 1;
                    } else if super::closes(k) {
                        depth = depth.saturating_sub(1);
                    }
                    at += 1;
                }
                if at == 0 || self.words[at - 1].end <= ty_start {
                    return None;
                }
                self.source[ty_start..self.words[at - 1].end]
                    .trim()
                    .to_string()
            } else {
                "..".to_string()
            };
            params.push((name, ty));
            if kind(at) == Kind::Comma {
                at += 1;
                continue;
            }
            break;
        }
        if !saw_type || kind(at) != Kind::ParenClose {
            return None;
        }
        let close = at;
        at += 1;
        let ret = if kind(at) == Kind::Arrow {
            at += 1;
            let ret_start = self.words.get(at)?.start;
            let mut depth = 0usize;
            while at < self.words.len() {
                let k = kind(at);
                if depth == 0 && matches!(k, Kind::FatArrow | Kind::Line | Kind::End) {
                    break;
                }
                if super::end_of(k).is_some() {
                    depth += 1;
                } else if super::closes(k) {
                    depth = depth.saturating_sub(1);
                }
                at += 1;
            }
            if kind(at) != Kind::FatArrow || self.words[at - 1].end <= ret_start {
                return None;
            }
            self.source[ret_start..self.words[at - 1].end]
                .trim()
                .to_string()
        } else {
            if kind(at) != Kind::FatArrow {
                return None;
            }
            "nil".to_string()
        };
        let body = if kind(at + 1) == Kind::BraceOpen {
            "{ .. }"
        } else {
            ".."
        };
        let types: String = params
            .iter()
            .map(|(_, ty)| ty.as_str())
            .collect::<Vec<_>>()
            .join(", ");
        let names = if params.len() == 1 {
            params[0].0.clone()
        } else {
            let joined = params
                .iter()
                .map(|(n, _)| n.as_str())
                .collect::<Vec<_>>()
                .join(", ");
            format!("({joined})")
        };
        let span = crate::Span {
            start: self.words[self.at].start,
            end: self.words[close].end,
        };
        let fix = if self.at >= 3
            && self.words[self.at - 1].kind == Kind::Set
            && self.words[self.at - 2].kind == Kind::Name
            && matches!(self.words[self.at - 3].kind, Kind::Let | Kind::Var)
        {
            let kw = self.text(self.at - 3);
            let bind = self.text(self.at - 2);
            format!("write `{kw} {bind}: ({types}) -> {ret} = {names} => {body}`")
        } else {
            format!(
                "write `{names} => {body}`, or put the type on a `let`: `let f: ({types}) -> {ret} = {names} => {body}`"
            )
        };
        // Skip past `=>` (and its block if braced) so recovery doesn't cascade errors on the body.
        self.at = at + 1;
        if kind(self.at) == Kind::BraceOpen {
            let mut depth = 0usize;
            while self.at < self.words.len() {
                let k = kind(self.at);
                if k == Kind::BraceOpen {
                    depth += 1;
                } else if k == Kind::BraceClose {
                    depth -= 1;
                    self.at += 1;
                    if depth == 0 {
                        break;
                    }
                    continue;
                }
                self.at += 1;
            }
        }
        Some(self.error_at(
            span,
            "A function without a name takes no types on its inputs",
            &fix,
        ))
    }

    fn small_in_brackets(&mut self, count: usize) -> Res<Expr> {
        let start = self.at;
        let names = self.list(Kind::ParenClose, |r| r.name_or_any("a name"));
        if names.len() != count {
            return Err(Stop);
        }
        self.small_body(start, names)
    }

    /// `c => c.likes`
    fn small(&mut self, count: usize) -> Res<Expr> {
        let start = self.at;
        let mut names = vec![];
        for _ in 0..count {
            names.push(self.name_or_any("a name")?);
        }
        self.small_body(start, names)
    }

    fn small_body(&mut self, start: usize, names: Vec<Name>) -> Res<Expr> {
        self.expect(Kind::FatArrow, "`=>`")?;
        let body = self.after_arrow()?;
        Ok(Expr {
            kind: ExprKind::Small { names, body },
            span: self.span(start),
        })
    }

    pub(super) fn after_arrow(&mut self) -> Res<SmallBody> {
        self.join();
        if self.kind() == Kind::BraceOpen {
            return Ok(SmallBody::Block(self.block(Place::Function, false)?));
        }
        let statement = matches!(
            self.kind(),
            Kind::Return | Kind::Break | Kind::Continue | Kind::Let | Kind::Var
        );
        let value = if statement { None } else { Some(self.value()?) };
        let sets = matches!(
            self.kind(),
            Kind::Set | Kind::SetAdd | Kind::SetSub | Kind::SetMul | Kind::SetDiv
        );
        match value {
            Some(value) if !sets => Ok(SmallBody::Expr(Box::new(value))),
            _ => {
                let fix = "write `=> { .. }`";
                Err(self.error(
                    "After `=>` comes one value, and a statement needs braces",
                    fix,
                ))
            }
        }
    }

    fn if_(&mut self) -> Res<Expr> {
        let start = self.at;
        let (mut branches, mut otherwise) = (vec![], None);
        let (mut points, mut blocks, mut wrong) = (vec![], vec![], false);
        loop {
            self.bump();
            let condition = self.condition(|r| {
                if !r.eat(Kind::Let) {
                    return Ok(Condition::Is(r.value()?));
                }
                if r.kind() == Kind::Dot {
                    let pattern = r.pattern()?;
                    r.expect(Kind::Set, "`=` and a value of an `enum`")?;
                    r.join();
                    return Ok(Condition::Case(pattern, r.value()?));
                }
                if r.kind() == Kind::BraceOpen {
                    let message = "`if let` gives one value a name, and takes no record apart";
                    let fix = "write `if let x = .. { }`, and in it `let { id, name } = x`";
                    return Err(r.error(message, fix));
                }
                let name = r.name("a name")?;
                r.expect(Kind::Set, "`=` and a value that can be `nil`")?;
                r.join();
                Ok(Condition::Let(name, r.value()?))
            })?;
            blocks.push(self.at);
            let body = self.block(Place::Function, false)?;
            match condition {
                Some(condition) => branches.push(Branch { condition, body }),
                None => wrong = true,
            }
            if self.raw() != Kind::Else {
                break;
            }
            self.join();
            points.push(self.bump());
            if self.kind() == Kind::If {
                continue;
            }
            if self.kind() != Kind::BraceOpen {
                let found = self.found();
                let message = format!("Expected `if` or a block after `else`, but found {found}");
                return Err(self.error(message, "put what it does in `{ }`"));
            }
            blocks.push(self.at);
            otherwise = Some(self.block(Place::Function, false)?);
            break;
        }
        if wrong {
            return Err(Stop);
        }
        self.part(PartKind::If, start, points);
        if let Some(part) = self.parts.last_mut() {
            part.blocks = blocks;
        }
        Ok(Expr {
            kind: ExprKind::If {
                branches,
                otherwise,
            },
            span: self.span(start),
        })
    }

    fn match_(&mut self) -> Res<Expr> {
        let start = self.bump();
        let value = self.condition(Self::value)?;
        if self.kind() != Kind::BraceOpen {
            return Err(self.expected("the cases in `{ }`"));
        }
        let arms = self.nested(|r| Ok(r.list(Kind::BraceClose, Self::arm)))?;
        let value = Box::new(value.ok_or(Stop)?);
        Ok(Expr {
            kind: ExprKind::Match { value, arms },
            span: self.span(start),
        })
    }

    fn arm(&mut self) -> Res<Arm> {
        let start = self.at;
        let pattern = self.pattern()?;
        let mut test = None;
        if self.eat(Kind::If) {
            let limits = self.limits;
            self.limits = Limits {
                arrow: true,
                dot_line: true,
                ..limits
            };
            let value = self.value();
            self.limits = limits;
            test = Some(value?);
        }
        if self.kind() != Kind::FatArrow {
            let found = self.found();
            return Err(self.error(
                format!("Expected `=>` after the case, but found {found}"),
                "",
            ));
        }
        self.bump();
        self.limits.dot_line = true;
        let body = self.after_arrow();
        self.limits.dot_line = false;
        Ok(Arm {
            pattern,
            test,
            body: body?,
            span: self.span(start),
        })
    }

    fn pattern(&mut self) -> Res<Pattern> {
        if self.is("_") {
            self.bump();
            return Ok(Pattern::Any);
        }
        if self.kind() == Kind::Else {
            return Err(self.error("Every other case is `_`", "write `_ =>`"));
        }
        if self.kind() != Kind::Dot {
            let mut at = self.at;
            while self.words[at].kind == Kind::Name && self.words[at + 1].kind == Kind::Dot {
                at += 2;
            }
            let fix = if matches!(self.text(at), "Some" | "None") {
                "a value that can be `nil` has no cases. Write `if let x = .. { } else { }`".into()
            } else if self.words[at].kind == Kind::Name {
                format!("write `.{}`", self.text(at))
            } else {
                String::new()
            };
            let found = self.found();
            return Err(self.error(
                format!("A case starts with a dot or is `_`, but found {found}"),
                &fix,
            ));
        }
        self.bump();
        self.tighten();
        let name = self.capital("a case")?;
        let mut values = vec![];
        if self.kind() == Kind::ParenOpen {
            self.tighten();
            values = self.list(Kind::ParenClose, |r| match r.kind() {
                Kind::Int
                | Kind::Num
                | Kind::Duration
                | Kind::True
                | Kind::False
                | Kind::Nil
                | Kind::Quote
                | Kind::Minus
                | Kind::Dot => Ok(Held::Value(r.value()?)),
                _ => Ok(Held::Name(r.name_or_any("a name for the value")?)),
            });
        }
        Ok(Pattern::Case { name, values })
    }

    /// A value with everything after it that belongs to it.
    fn whole(&mut self) -> Res<Expr> {
        let start = self.at;
        let mut left = self.first()?;
        let (mut dots, mut calls) = (vec![], vec![]);
        // What stands before each `?.`
        let mut asked = vec![];
        loop {
            let ended = matches!(&left.kind, ExprKind::Call { block: Some(_), .. });
            let asks = self.asks_if_there();
            // `.Name` with a capital letter begins a new item or statement (an enum case), not a chain.
            let capital_dot = self.raw() == Kind::Dot
                && self.words.get(self.at + 1).is_some_and(|w| {
                    w.kind == Kind::Name
                        && !w.line
                        && self
                            .text(self.at + 1)
                            .starts_with(|c: char| c.is_ascii_uppercase())
                });
            let kind = match self.kind() {
                // A line that starts with a dot goes on with the one before, unless it's a `.Case`.
                Kind::Line
                    if (self.raw() == Kind::Dot && !capital_dot || asks)
                        && !self.limits.dot_line =>
                {
                    Kind::Dot
                }
                Kind::Question if asks => Kind::Dot,
                kind => kind,
            };
            let of = match kind {
                Kind::Dot => {
                    self.join();
                    self.tighten();
                    let dot = self.at;
                    if asks {
                        self.bump();
                        self.tighten();
                        let there = Expr {
                            kind: ExprKind::There,
                            span: self.span(start),
                        };
                        asked.push(std::mem::replace(&mut left, there));
                        self.wrap()?;
                    }
                    self.bump();
                    dots.push(dot);
                    self.tighten();
                    let name = self.name("a name after the dot")?;
                    if self.kind() == Kind::ParenOpen {
                        calls.push(dot);
                    }
                    ExprKind::Member {
                        of: Box::new(left),
                        name,
                    }
                }
                Kind::ParenOpen if !ended => {
                    let inputs = self.call_inputs();
                    ExprKind::Call {
                        of: Box::new(left),
                        inputs,
                        block: None,
                    }
                }
                Kind::BracketOpen if !ended => {
                    self.tighten();
                    let index = Box::new(self.only(
                        Kind::BracketClose,
                        "A place in a list or a map is one value",
                    )?);
                    ExprKind::Index {
                        of: Box::new(left),
                        index,
                    }
                }
                Kind::BraceOpen if !ended && !self.limits.brace => match self.record_path(&left) {
                    Some(path) => self.record(path)?,
                    None => match left.kind {
                        ExprKind::Name(_) | ExprKind::Member { .. } => {
                            let block = Some(self.block(Place::Function, true)?);
                            ExprKind::Call {
                                of: Box::new(left),
                                inputs: vec![],
                                block,
                            }
                        }
                        ExprKind::Call {
                            of,
                            inputs,
                            block: None,
                        } => ExprKind::Call {
                            of,
                            inputs,
                            block: Some(self.block(Place::Function, true)?),
                        },
                        _ => break,
                    },
                },
                Kind::Question => {
                    return Err(
                        self.error("There is no `a ? b : c`", "write `if a { b } else { c }`")
                    );
                }
                _ => break,
            };
            self.wrap()?;
            left = Expr {
                kind: of,
                span: self.span(start),
            };
        }
        // With two calls or more the lines break before each, and without any before each dot. One call breaks in its
        // brackets. The first dot stays where it is, as in `cards.filter(..)`.
        if !self.limits.dot_line {
            let first = start + 1;
            let mut points = match calls.len() {
                0 => dots,
                1 => vec![],
                _ => calls,
            };
            points.retain(|&at| at != first);
            if !points.is_empty() {
                self.part(PartKind::Dots, start, points);
            }
        }
        for of in asked.into_iter().rev() {
            let (of, then) = (Box::new(of), Box::new(left));
            left = Expr {
                kind: ExprKind::IfThere { of, then },
                span: self.span(start),
            };
        }
        Ok(left)
    }

    /// Whether `?.` comes next. With a space in it, it's the habit `a ? .Full : .Empty`.
    fn asks_if_there(&self) -> bool {
        let dot = self.words.get(self.at + 1);
        self.raw() == Kind::Question
            && dot.is_some_and(|it| it.kind == Kind::Dot && it.start == self.words[self.at].end)
    }

    /// `a?.b = c`, which could do nothing in silence.
    fn sets_if_there(&mut self, to: &Expr) -> Stop {
        let mut last = to;
        while let ExprKind::IfThere { then, .. } = &last.kind
            && let ExprKind::IfThere { .. } = &then.kind
        {
            last = then;
        }
        let ExprKind::IfThere { of, .. } = &last.kind else {
            return Stop;
        };
        let text = |from: usize, to: usize| &self.source[from..to];
        let (before, after) = (
            text(of.span.start, of.span.end),
            text(of.span.end, to.span.end)
                .trim_start()
                .trim_start_matches('?'),
        );
        let sign = self.text(self.at);
        let fix = format!("write `if let x = {before} {{ x{after} {sign} .. }}`");
        self.error_at(
            to.span,
            "What comes after `?.` can't be set, because it may not be there",
            &fix,
        )
    }

    /// `(a, name: b, id:)`. A line that ends with the `:` doesn't go on, so the short form never takes what is below it.
    pub(super) fn call_inputs(&mut self) -> Vec<Arg> {
        self.tighten();
        self.list(Kind::ParenClose, |r| {
            let mut name = None;
            // After a line's start only the word itself counts, so `in: zone` works too.
            if r.ahead(1) == Kind::Colon
                && (r.raw() == Kind::Name || crate::words::reserved(r.text(r.at)).is_some())
            {
                let at = r.bump();
                let own = Name {
                    text: r.text(at).to_string(),
                    span: r.word_span(at),
                };
                r.bump();
                if matches!(r.kind(), Kind::Comma | Kind::Line) || super::closes(r.raw()) {
                    if crate::words::reserved(&own.text).is_some() {
                        let message = format!(
                            "`{}` is a word of the language, so no value has this name",
                            own.text
                        );
                        let fix = format!("write `{}: ..` with its value", own.text);
                        return Err(r.error_at(own.span, message, &fix));
                    }
                    let value = own.as_value();
                    let name = Some(own);
                    return Ok(Arg { name, value });
                }
                r.says_twice(&own, at + 2, at + 2);
                name = Some(own);
            }
            if r.kind() == Kind::Int
                && matches!(r.text(r.at + 1), "MB" | "KB" | "%")
                && matches!(r.ahead(2), Kind::Comma | Kind::ParenClose | Kind::Line)
            {
                let from = r.bump();
                let scale = match r.text(r.at) {
                    "MB" => 1 << 20,
                    "KB" => 1 << 10,
                    _ => {
                        r.tighten();
                        1
                    }
                };
                r.bump();
                let span = r.span(from);
                let n = r
                    .text(from)
                    .replace('_', "")
                    .parse::<i64>()
                    .ok()
                    .and_then(|n| n.checked_mul(scale))
                    .ok_or_else(|| {
                        r.error_at(span, "This setting is too large", "use a smaller number")
                    })?;
                return Ok(Arg {
                    name,
                    value: Expr {
                        kind: ExprKind::Int(n),
                        span,
                    },
                });
            }
            Ok(Arg {
                name,
                value: r.value()?,
            })
        })
    }

    /// The next word is a value. When it's only `name` again, the formatter leaves out the words `from` to `to`. A comment stays where
    /// it is, and so do the words around it.
    fn says_twice(&mut self, name: &Name, from: usize, to: usize) {
        let value = self.at;
        let again = self.raw() == Kind::Name && self.text(value) == name.text;
        // A line that starts with `.name` (small letter) goes on with the one before; `.Name` begins a new item.
        let next_capital = self.words.get(value + 2).is_some_and(|w| {
            w.kind == Kind::Name
                && !w.line
                && self
                    .text(value + 2)
                    .starts_with(|c: char| c.is_ascii_uppercase())
        });
        let ends = |word: &Word| match word.kind {
            Kind::Comma => true,
            Kind::Dot if word.line && next_capital => true,
            Kind::Dot | Kind::Question => false,
            kind => word.line || super::closes(kind),
        };
        let noted = |word: &Word| word.comments.0 < word.comments.1;
        if again && ends(&self.words[value + 1]) && !self.words[from..=to].iter().any(noted) {
            self.short.extend(from..=to);
        }
    }

    /// One value in brackets.
    fn only(&mut self, close: Kind, message: &str) -> Res<Expr> {
        let (open, errors) = (self.at, self.errors.len());
        let mut values = self.list(close, Self::value);
        match values.pop() {
            Some(value) if values.is_empty() => Ok(value),
            _ if self.errors.len() > errors => Err(Stop),
            _ => Err(self.error_at(self.span(open), message, "")),
        }
    }

    /// The type of a record, when `{` starts one: `Item { id: 1 }`, `Item { id, name }` or `Item { ..old }`. Everything
    /// else is a block, as in `Swipe { remove(c) }`.
    fn record_path(&self, of: &Expr) -> Option<Path> {
        let mut names = vec![];
        let mut at = of;
        loop {
            match &at.kind {
                ExprKind::Member { of, name } => {
                    names.push(name.clone());
                    at = of;
                }
                ExprKind::Name(text) => {
                    names.push(Name {
                        text: text.clone(),
                        span: at.span,
                    });
                    break;
                }
                _ => return None,
            }
        }
        if !names[0].text.starts_with(|c: char| c.is_ascii_uppercase()) {
            return None;
        }
        names.reverse();
        let next = |count: usize| self.words.get(self.at + count);
        let is_record = match next(1)?.kind {
            Kind::DotDot | Kind::BraceClose => true,
            Kind::Name => {
                let after = next(2)?;
                match after.kind {
                    Kind::Colon | Kind::BraceClose => true,
                    Kind::Comma => {
                        let mut at = 2;
                        while next(at)?.kind == Kind::Comma && next(at + 1)?.kind == Kind::Name {
                            at += 2;
                        }
                        next(at)?.kind != Kind::FatArrow
                    }
                    // `Standing {`, then `safe` and `can_skip` on their own lines.
                    Kind::Name => after.line,
                    _ => false,
                }
            }
            _ => false,
        };
        is_record.then_some(Path {
            names,
            span: of.span,
        })
    }

    fn record(&mut self, path: Path) -> Res<ExprKind> {
        let mut from = None;
        let first = self.at + 1;
        let fields = self.list(Kind::BraceClose, |r| {
            if r.raw() == Kind::DotDot {
                if r.at != first {
                    return Err(r.error(
                        "The record that is copied goes first",
                        "write `Item { ..old, count: 2 }`",
                    ));
                }
                r.bump();
                r.tighten();
                r.three_dots()?;
                from = Some(Box::new(r.value()?));
                return Ok(None);
            }
            let name = r.name("the name of a field")?;
            if r.kind() == Kind::Set {
                return Err(r.error(
                    "A field gets its value with `:`",
                    &format!("write `{}: ..`", name.text),
                ));
            }
            let colon = r.at;
            if !r.eat(Kind::Colon) {
                let value = name.as_value();
                return Ok(Some(RecordField { name, value }));
            }
            if r.kind() == Kind::Comma || super::closes(r.raw()) {
                let span = r.word_span(colon);
                let fix = format!("write only `{}`", name.text);
                r.error_at(
                    span,
                    "A field that is named like its value has no `:`",
                    &fix,
                );
                if let Some(error) = r.errors.last_mut() {
                    error.edit(span, "");
                }
                return Err(Stop);
            }
            r.join();
            r.says_twice(&name, colon, colon + 1);
            let value = r.value()?;
            Ok(Some(RecordField { name, value }))
        });
        Ok(ExprKind::Record {
            path,
            from,
            fields: fields.into_iter().flatten().collect(),
        })
    }

    pub(super) fn first(&mut self) -> Res<Expr> {
        let start = self.at;
        let text = self.text(start);
        // The words were checked before, and a wrong number has its own error.
        let kind = match self.kind() {
            Kind::Int => ExprKind::Int(text.parse().unwrap_or(0)),
            Kind::Num => ExprKind::Num(text.parse().unwrap_or(0.0)),
            Kind::Duration => ExprKind::Duration(milliseconds(text).unwrap_or(0)),
            Kind::Color => ExprKind::Color(
                text.get(1..)
                    .and_then(|t| u32::from_str_radix(t, 16).ok())
                    .unwrap_or(0),
            ),
            Kind::True => ExprKind::Bool(true),
            Kind::False => ExprKind::Bool(false),
            Kind::Nil => ExprKind::Nil,
            Kind::Quote => return self.text_value(),
            Kind::ParenOpen => {
                let value = self.only(Kind::ParenClose, "Brackets hold one value")?;
                return Ok(Expr {
                    kind: ExprKind::Paren(Box::new(value)),
                    span: self.span(start),
                });
            }
            Kind::BracketOpen => return self.list_or_map(),
            Kind::Dot => {
                self.bump();
                self.tighten();
                let name = self.name("a name after the dot")?;
                return Ok(Expr {
                    kind: ExprKind::Dot(name),
                    span: self.span(start),
                });
            }
            Kind::Fail => {
                self.bump();
                if self.kind() != Kind::ParenOpen {
                    return Err(self.error("`fail` needs to say why", "write `fail(\"why\")`"));
                }
                self.tighten();
                let (open, errors) = (self.at, self.errors.len());
                let mut values = self.list(Kind::ParenClose, Self::value).into_iter();
                let (Some(why), message, None) = (values.next(), values.next(), values.next())
                else {
                    if self.errors.len() > errors {
                        return Err(Stop);
                    }
                    let message = "`fail` takes why it failed, or an error and a message";
                    let fix = "write `fail(\"why\")` or `fail(err, \"why\")`";
                    return Err(self.error_at(self.span(open), message, fix));
                };
                return Ok(Expr {
                    kind: ExprKind::Fail(Box::new(why), message.map(Box::new)),
                    span: self.span(start),
                });
            }
            Kind::Name if text == "has" && self.ahead(1) == Kind::Name => {
                self.bump();
                let bare = self.text(self.at) == "sound" && self.ahead(1) == Kind::Quote;
                if bare
                    || matches!(self.text(self.at), "font" | "picture" | "icon" | "sound")
                        && self.ahead(1) == Kind::ParenOpen
                {
                    let kind = match self.text(self.at) {
                        "font" => AssetKind::Font,
                        "picture" => AssetKind::Picture,
                        "sound" => AssetKind::Sound,
                        _ => AssetKind::Icon,
                    };
                    let what = kind.label();
                    let example = match kind {
                        AssetKind::Font => "has font(\"Inter\")",
                        AssetKind::Picture => "has picture(\"logo.png\")",
                        AssetKind::Sound => "has sound \"tick\"",
                        AssetKind::Icon => "has icon(\"bell\")",
                    };
                    self.bump();
                    self.tighten();
                    let (open, errors) = (self.at, self.errors.len());
                    let mut values = if bare {
                        vec![self.text_value()?]
                    } else {
                        self.list(Kind::ParenClose, Self::value)
                    }
                    .into_iter();
                    let (Some(arg), None) = (values.next(), values.next()) else {
                        if self.errors.len() > errors {
                            return Err(Stop);
                        }
                        return Err(self.error_at(
                            self.span(open),
                            format!("`has {what}` takes one text"),
                            &format!("write `{example}`"),
                        ));
                    };
                    let name = match arg.kind {
                        ExprKind::Text(pieces) => match pieces.as_slice() {
                            [] => Some(String::new()),
                            [Piece::Text(text)] => Some(text.clone()),
                            _ => None,
                        },
                        _ => None,
                    };
                    let Some(name) = name else {
                        return Err(self.error_at(
                            arg.span,
                            format!("`has {what}` needs a name written as text"),
                            &format!("write `{example}`"),
                        ));
                    };
                    return Ok(Expr {
                        kind: ExprKind::HasAsset(kind, name),
                        span: self.span(start),
                    });
                }
                let path = self.path("something that the phone does")?;
                return Ok(Expr {
                    kind: ExprKind::Has(path),
                    span: self.span(start),
                });
            }
            Kind::Name
                if matches!(text, "null" | "undefined")
                    || text == "None" && !matches!(self.ahead(1), Kind::BraceOpen | Kind::Dot) =>
            {
                return Err(self.replace("nil"));
            }
            Kind::Name if text == "not" && self.ahead(1) == Kind::Name => {
                return Err(self.error("There is no `not`", "write `!`"));
            }
            Kind::Name => {
                let name = self.name("a value")?;
                return Ok(Expr {
                    kind: ExprKind::Name(name.text),
                    span: name.span,
                });
            }
            Kind::Fn => {
                return Err(self.error("A function without a name has no `fn`", "write `x => ..`"));
            }
            Kind::Plus if start > 0 && self.words[start - 1].kind == Kind::Plus => {
                return Err(self.error("There is no `++`", "write `+= 1`"));
            }
            Kind::Line
                if start > 1
                    && self.words[start - 1].kind == Kind::Minus
                    && self.text(start - 2) == "-" =>
            {
                return Err(self.error("There is no `--`", "write `-= 1`"));
            }
            Kind::BraceOpen if self.ahead(1) == Kind::BraceClose => {
                // `var counts = {}` needs a type too, so both are said at once.
                let named = start > 2
                    && self.words[start - 1].kind == Kind::Set
                    && self.words[start - 2].kind == Kind::Name
                    && matches!(self.text(start - 3), "let" | "var" | "state" | "saved");
                let fix = if named {
                    let (word, name) = (self.text(start - 3), self.text(start - 2));
                    format!(
                        "write `{word} {name}: [text: int] = [:]` for an empty map, with the types of what it will hold"
                    )
                } else {
                    "write `[:]` for an empty map, or `[]` for an empty list".into()
                };
                return Err(self.error("`{ }` isn't a value", &fix));
            }
            Kind::BraceOpen => {
                return Err(self.error(
                    "A value can't start with `{`",
                    "a map is written `[\"a\": 1]`, and a record has its name before the `{`",
                ));
            }
            _ => return Err(self.expected("a value")),
        };
        self.bump();
        Ok(Expr {
            kind,
            span: self.span(start),
        })
    }

    fn list_or_map(&mut self) -> Res<Expr> {
        let start = self.at;
        if self.ahead(1) == Kind::Colon && self.ahead(2) == Kind::BracketClose {
            self.at += 3;
            self.tight[start + 2] = true;
            return Ok(Expr {
                kind: ExprKind::Map(vec![]),
                span: self.span(start),
            });
        }
        let things = self.list(Kind::BracketClose, |r| {
            let key = r.value()?;
            if !r.eat(Kind::Colon) {
                return Ok((key, None));
            }
            r.join();
            Ok((key, Some(r.value()?)))
        });
        let span = self.span(start);
        let count = things.iter().filter(|(_, value)| value.is_some()).count();
        if count > 0 && count < things.len() {
            let fix = "write `key: value` for each one, or for none";
            return Err(self.error_at(span, "This is half a list and half a map", fix));
        }
        let kind = if count > 0 {
            ExprKind::Map(
                things
                    .into_iter()
                    .filter_map(|(key, value)| Some((key, value?)))
                    .collect(),
            )
        } else {
            ExprKind::List(things.into_iter().map(|(value, _)| value).collect())
        };
        Ok(Expr { kind, span })
    }

    pub(super) fn text_value(&mut self) -> Res<Expr> {
        let start = self.bump();
        let limits = std::mem::take(&mut self.limits);
        let mut pieces = vec![];
        loop {
            self.join();
            self.tighten();
            match self.raw() {
                Kind::Piece => {
                    let at = self.bump();
                    pieces.push(Piece::Text(unescape(self.text(at))));
                }
                Kind::ValueOpen => {
                    self.bump();
                    self.tighten();
                    let value = if self.raw() == Kind::ValueClose {
                        Err(self.error(
                            "There is no value between these braces",
                            "write `\\{` for a brace",
                        ))
                    } else {
                        self.value()
                    };
                    if value.is_ok() && self.raw() != Kind::ValueClose {
                        let found = self.found();
                        self.error(
                            format!("Expected the `}}` after the value, but found {found}"),
                            "",
                        );
                    }
                    if let Ok(value) = value {
                        pieces.push(Piece::Value(value));
                    }
                    self.skip_to_value_end();
                    self.tighten();
                    self.bump();
                }
                // The words always have an end for each start.
                _ => {
                    self.bump();
                    break;
                }
            }
        }
        self.limits = limits;
        self.part(PartKind::Text, start, vec![]);
        Ok(Expr {
            kind: ExprKind::Text(pieces),
            span: self.span(start),
        })
    }

    fn skip_to_value_end(&mut self) {
        let mut open = 0;
        while self.raw() != Kind::End && (open > 0 || self.raw() != Kind::ValueClose) {
            match self.raw() {
                Kind::ValueOpen => open += 1,
                Kind::ValueClose => open -= 1,
                _ => {}
            }
            self.bump();
        }
    }
}

fn calls_together(value: &Expr) -> bool {
    matches!(&value.kind, ExprKind::Call { of, .. } if matches!(&of.kind, ExprKind::Name(name) if name == "together"))
}

fn unescape(raw: &str) -> String {
    let mut out = String::new();
    let mut parts = raw.split('\\');
    out += parts.next().unwrap_or_default();
    let mut rest = &raw[out.len()..];
    while let Some(after) = rest.strip_prefix('\\') {
        // One that means nothing is a mistake already, and stands for itself here.
        let (c, length) = crate::words::escape(after).unwrap_or(('\\', 0));
        out.push(c);
        let plain = &after[length..];
        let end = plain.find('\\').unwrap_or(plain.len());
        out += &plain[..end];
        rest = &plain[end..];
    }
    out
}
