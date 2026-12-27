//! Everything that stands at the top of a file.

use super::{PartKind, Place, Reader, Res, Stop};
use crate::error::Span;
use crate::tree::*;
use crate::words::Kind;
use drip_code::Place as SavedIn;

impl Reader<'_> {
    pub(super) fn item(&mut self) -> Res<Item> {
        let (doc, start) = (self.doc(), self.at);
        let public = self.is("pub")
            && matches!(self.ahead(1), Kind::Name | Kind::Fn | Kind::Let | Kind::Var);
        if public {
            self.bump();
        }
        self.checker = None;
        let kind = self.nested(Self::item_kind)?;
        let checker = self.checker.take();
        if let Some(checker) = &checker {
            let good = matches!(
                kind,
                ItemKind::Fn(_)
                    | ItemKind::View(_)
                    | ItemKind::Behavior(_)
                    | ItemKind::Screen(_)
                    | ItemKind::Type(_)
            );
            if !good {
                let fix = "write it at a `fn`, a `view`, a `behavior`, a `screen` or a `type`";
                self.error_at(
                    checker.span,
                    "Nothing can be `checked by` a function here",
                    fix,
                );
            }
        }
        if public {
            let private = matches!(
                kind,
                ItemKind::Use(_)
                    | ItemKind::UseMade(_)
                    | ItemKind::Ignore(_)
                    | ItemKind::Targets(_)
                    | ItemKind::Limit(..)
                    | ItemKind::SourcePlace(_)
                    | ItemKind::TestEnv(..)
                    | ItemKind::Needs(_)
                    | ItemKind::Answer { .. }
                    | ItemKind::On(_)
                    | ItemKind::Test(_)
                    | ItemKind::Always(_)
                    | ItemKind::Word(_)
                    | ItemKind::Statement(_)
            );
            if private {
                self.error_at(
                    self.word_span(start),
                    "`pub` means nothing here",
                    "leave it out",
                );
            }
        }
        Ok(Item {
            doc,
            public,
            kind,
            checker,
            span: self.span(start),
        })
    }

    fn item_kind(&mut self) -> Res<ItemKind> {
        let next = self.ahead(1);
        // A word means something only before a name. A wrong name is still meant as one.
        let named = next == Kind::Name
            || crate::words::reserved(self.text(self.at + 1)).is_some() && next != Kind::Line;
        let word = if self.kind() == Kind::Name {
            self.text(self.at)
        } else {
            ""
        };
        if word == "private" && self.text(self.at + 1) == "env" {
            return Err(self.error(
                "An environment value in an app is public",
                "keep secrets on a server",
            ));
        }
        if word == "test" && self.text(self.at + 1) == "env" && self.ahead(2) == Kind::Name {
            self.bump();
            self.bump();
            let name = self.name("an environment name")?;
            self.expect(Kind::Set, "`=` and a test value")?;
            return Ok(ItemKind::TestEnv(name, self.first()?));
        }
        if word == "env" && next == Kind::Name && self.ahead(2) == Kind::Set {
            return Err(self.error(
                "An environment name needs a type",
                "write `env NAME: text = ...`",
            ));
        }
        if word == "env" && next == Kind::Name && self.ahead(2) == Kind::Colon {
            self.bump();
            let name = self.name("an environment name")?;
            self.bump();
            let ty = self.ty()?;
            let has_default = self.eat(Kind::Set);
            let value = if has_default {
                self.first()?
            } else {
                Expr {
                    kind: ExprKind::Nil,
                    span: name.span,
                }
            };
            let binding = Let {
                var: false,
                apart: false,
                names: vec![name],
                ty: Some(ty),
                value,
                handler: None,
            };
            return Ok(ItemKind::Env {
                binding,
                has_default,
            });
        }
        if word == "settings"
            && (next == Kind::BraceOpen || next == Kind::Name && self.ahead(2) == Kind::BraceOpen)
        {
            self.bump();
            let owner = if next == Kind::Name {
                Some(self.name("a plugin")?)
            } else {
                None
            };
            let fields = self.braces(|r| {
                let doc = r.doc();
                let name = r.lower("a setting")?;
                r.expect(Kind::Colon, "`:` after the setting")?;
                let ty = if owner.is_none() {
                    let ty = r.name("a setting type")?;
                    r.expect(Kind::Set, "`=` and a default")?;
                    Some(ty)
                } else {
                    None
                };
                let value = r.setting_value()?;
                let range = if r.is("from") {
                    r.bump();
                    let low = r.setting_value()?;
                    if !r.is("to") {
                        return Err(r.expected("`to` and the largest value"));
                    }
                    r.bump();
                    Some((low, r.setting_value()?))
                } else {
                    None
                };
                let mut ceiling_names = vec![];
                let ceiling = if r.is("at") && r.text(r.at + 1) == "most" {
                    r.bump();
                    r.bump();
                    let first = r.name("a limit")?;
                    let mut bound = first.text.clone();
                    ceiling_names.push(first);
                    if r.kind() == Kind::Dot {
                        r.tighten();
                        r.bump();
                        r.tighten();
                        let second = r.name("an app setting")?;
                        bound.push('.');
                        bound.push_str(&second.text);
                        ceiling_names.push(second);
                    }
                    Some(bound)
                } else {
                    None
                };
                Ok(Setting {
                    name,
                    doc,
                    ty,
                    value,
                    range,
                    ceiling,
                    ceiling_names,
                })
            })?;
            return Ok(ItemKind::Settings(owner, fields));
        }
        // A declaration such as `saved each = 3` or `source kept: int` still names a value.
        let limit = matches!(
            word,
            "memory" | "saved" | "workers" | "script" | "source" | "display"
        );
        if self.kind() == Kind::Name && (limit || !self.fragment) {
            let mut n = 1;
            while n < 4 && self.ahead(n) == Kind::Name {
                n += 1;
            }
            if matches!(
                self.ahead(n),
                Kind::Int | Kind::Num | Kind::Duration | Kind::True | Kind::False
            ) || (word == "memory"
                && self.text(self.at + 1) == "lower"
                && n == 3
                && matches!(self.ahead(n), Kind::Line | Kind::End))
            {
                if self.ahead(n) == Kind::Line || self.ahead(n) == Kind::End {
                    n -= 1;
                }
                let key = (self.at..self.at + n)
                    .map(|at| self.text(at))
                    .collect::<Vec<_>>()
                    .join(" ");
                // Retain misspellings for suggestions, but report malformed declarations
                // such as `use 5` here, while we can still recover on the next line.
                if !limit {
                    let fields = drip_code::settings::Settings::default().fields();
                    if crate::check::closest(&key, fields.iter().map(|f| f.0)).is_none() {
                        return Err(self.expected("a declaration, such as `fn` or `screen`"));
                    }
                }
                self.at += n;
                let value = self.text(self.at).to_string();
                self.bump();
                let unit = if self.kind() == Kind::Percent
                    || self.kind() == Kind::Name && self.gap() < 2
                {
                    if self.kind() == Kind::Percent {
                        self.tighten();
                    }
                    let at = self.bump();
                    self.text(at).to_string()
                } else {
                    String::new()
                };
                return Ok(ItemKind::Limit(key, value, unit));
            }
        }
        match word {
            "use" if named => {
                self.bump();
                let file = self.lower("a file or a plugin")?;
                if self.kind() == Kind::Dot {
                    return self.use_made(file);
                }
                Ok(ItemKind::Use(file))
            }
            "ignore" if next == Kind::Name && self.ahead(2) != Kind::ParenOpen => self.ignore(),
            "targets" if next == Kind::Name && self.ahead(2) != Kind::ParenOpen => self.targets(),
            "needs" if named => {
                self.bump();
                Ok(ItemKind::Needs(
                    self.event("something that the phone does")?,
                ))
            }
            "test" if named && self.text(self.at + 1) == "answer" => {
                self.bump();
                self.answer(true)
            }
            "answer" if next == Kind::Name => self.answer(false),
            "state" | "saved" | "source" if named => self.state_or_source(),
            "saved" if next == Kind::ParenOpen && (!self.fragment || self.ahead(2) == Kind::In) => {
                self.state_or_source()
            }
            "scope" if named => self.scope(),
            "single" | "word" | "worker" if next == Kind::Fn => {
                let kind = match word {
                    "single" => FnKind::Single,
                    "word" => FnKind::Word,
                    _ => FnKind::Worker,
                };
                self.bump();
                self.function(kind)
            }
            "type" if named => self.type_(false),
            "value" if next == Kind::Name && self.text(self.at + 1) == "type" => {
                self.bump();
                self.type_(true)
            }
            "enum" if named => self.enum_(),
            "effect" if named => self.effect(),
            "screen" if named => self.screen(),
            "view" if named => Ok(ItemKind::View(self.view()?)),
            "look" if named => Ok(ItemKind::Look(self.look()?)),
            "theme" if named => self.theme(),
            "behavior" if named => self.behavior(),
            "on" if named => Ok(ItemKind::On(self.on()?)),
            "test" if next == Kind::Quote => self.test(),
            "always" if next == Kind::Quote => self.always(),
            "type" | "enum" | "effect" | "screen" | "scope" | "theme" | "behavior"
                if next == Kind::BraceOpen =>
            {
                let word = word.to_string();
                self.bump();
                Err(self.error(format!("This `{word}` needs a name"), ""))
            }
            _ => match self.kind() {
                Kind::Fn => self.function(FnKind::Plain),
                Kind::Let if self.fragment && self.ahead(1) == Kind::BraceOpen => {
                    Ok(ItemKind::Statement(self.statement(Place::Fragment)?))
                }
                Kind::Let if self.ahead(1) == Kind::BraceOpen => Err(self.error(
                    "Only a function or a view takes a record apart",
                    "write one `let` for each name",
                )),
                Kind::Let => {
                    let let_ = self.let_()?;
                    if let (Some(handler), false) = (&let_.handler, self.fragment) {
                        let message = "A `let` at the top of a file is worked out by the build, so it can't use `else`";
                        self.error_at(handler.span, message, "");
                    }
                    Ok(ItemKind::Let(let_))
                }
                Kind::Var if !self.fragment => Err(self.error(
                    "A `var` can only be in a function",
                    "use `let` for a value that never changes, or `state` for one that does",
                )),
                _ if self.names_something() => self.plugin_word(),
                _ if self.fragment => Ok(ItemKind::Statement(self.statement(Place::Fragment)?)),
                Kind::Name
                | Kind::If
                | Kind::Match
                | Kind::For
                | Kind::While
                | Kind::Return
                | Kind::Fail => {
                    self.other_language()?;
                    Err(self.error(
                        "Only declarations can be at the top of a file",
                        "put this in a function, a screen, an `on` or a `test`",
                    ))
                }
                _ => Err(self.expected("a declaration, such as `fn` or `screen`")),
            },
        }
    }

    /// `answer Http with http_android`, `answer Http { .. }`, or the second one after `test`.
    fn setting_value(&mut self) -> Res<Expr> {
        let from = self.at;
        let mut value = self.first()?;
        if let ExprKind::Int(n) = value.kind
            && (self.is("MB") || self.is("KB"))
        {
            let size = if self.is("MB") { 1 << 20 } else { 1 << 10 };
            self.bump();
            value.span = self.span(from);
            value.kind = ExprKind::Int(n.checked_mul(size).ok_or_else(|| {
                self.error_at(value.span, "This size is too large", "use fewer MB")
            })?);
        }
        Ok(value)
    }

    fn answer(&mut self, test: bool) -> Res<ItemKind> {
        self.bump();
        let effect = self.path("an effect")?;
        let with = if self.is("with") {
            self.bump();
            Some(self.path("a plugin")?)
        } else {
            None
        };
        let parts = if self.kind() == Kind::BraceOpen {
            self.braces(|r| r.function_of(FnKind::Plain))?
        } else {
            vec![]
        };
        Ok(ItemKind::Answer {
            effect,
            with,
            parts,
            test,
        })
    }

    /// The rest of `use form.of(Outing) as outing`.
    fn use_made(&mut self, file: Name) -> Res<ItemKind> {
        let example = format!("use {}", file.text);
        self.tighten();
        self.bump();
        self.tighten();
        let maker = self.lower("a function")?;
        if self.kind() != Kind::ParenOpen {
            let message = format!("`use` brings a whole file, and not only `{}`", maker.text);
            let fix = format!("write `{example}` and then `{}.{}`", file.text, maker.text);
            return Err(self.error_at(maker.span, message, &fix));
        }
        self.tighten();
        let (open, errors) = (self.at, self.errors.len());
        let of = self.list(Kind::ParenClose, Self::ty);
        let brackets = self.span(open);
        let example = format!("{example}.{}(..) as name", maker.text);
        if of.is_empty() && self.errors.len() == errors {
            let message = "There is no type or screen here to make something from";
            let fix = format!("write it in the brackets of `{example}`");
            self.error_at(brackets, message, &fix);
        }
        if !self.is("as") {
            let found = self.found();
            let message = format!("Expected `as` and a name for what is made, but found {found}");
            return Err(self.error(message, &format!("write `{example}`")));
        }
        self.bump();
        let name = self.lower("what is made")?;
        Ok(ItemKind::UseMade(UseMade {
            file,
            maker,
            of,
            name,
        }))
    }

    /// `ignore http/1`
    fn ignore(&mut self) -> Res<ItemKind> {
        const FIX: &str = "write the code that the warning shows, as in `ignore http/1`";
        self.bump();
        let plugin = self.name("the plugin that warns")?;
        if self.kind() != Kind::Slash {
            let fix = if plugin.text.starts_with(|c: char| c.is_ascii_uppercase()) {
                format!(
                    "see `drip explain {}`, which says what to write instead",
                    plugin.text
                )
            } else {
                FIX.to_string()
            };
            let message = "Only a warning of a plugin can be ignored";
            return Err(self.error_at(plugin.span, message, &fix));
        }
        self.tighten();
        self.bump();
        self.tighten();
        let code = (self.kind() == Kind::Int).then(|| self.text(self.at).parse().ok());
        let Some(code) = code.flatten() else {
            let found = self.found();
            let message = format!("Expected the number of a warning, but found {found}");
            return Err(self.error(message, FIX));
        };
        self.bump();
        Ok(ItemKind::Ignore(Ignore { plugin, code }))
    }

    /// `targets android-arm64, android-arm32, android-x86`
    fn targets(&mut self) -> Res<ItemKind> {
        self.bump();
        let mut all = vec![];
        loop {
            let mut part = self.name("a target")?;
            while self.kind() == Kind::Minus {
                self.tighten();
                self.bump();
                self.tighten();
                let next = self.name("the rest of the target's name")?;
                part.text.push('-');
                part.text.push_str(&next.text);
                part.span.end = next.span.end;
            }
            all.push(part);
            if !self.eat(Kind::Comma) {
                break;
            }
            self.join();
        }
        Ok(ItemKind::Targets(all))
    }

    /// Words from other languages, before a name.
    pub(super) fn other_language(&mut self) -> Res<()> {
        if self.kind() != Kind::Name || self.ahead(1) != Kind::Name {
            return Ok(());
        }
        match ours(self.text(self.at)) {
            Some(ours) => Err(self.replace(ours)),
            None => Ok(()),
        }
    }

    /// `job CheckForChanges`: a word from a plugin and a name with a capital letter.
    fn names_something(&self) -> bool {
        let mut at = 0;
        while self.ahead(at) == Kind::Name && self.ahead(at + 1) == Kind::Dot {
            at += 2;
        }
        let capital = |text: &str| text.starts_with(|c: char| c.is_ascii_uppercase());
        self.ahead(at) == Kind::Name
            && !capital(self.text(self.at + at))
            && self.ahead(at + 1) == Kind::Name
            && capital(self.text(self.at + at + 1))
            && (at > 0 || ours(self.text(self.at)).is_none())
    }

    fn plugin_word(&mut self) -> Res<ItemKind> {
        let word = self.path("a word")?;
        let name = self.capital("what this makes")?;
        if self.kind() != Kind::ParenOpen {
            let (found, word) = (self.found(), self.text(self.at.max(2) - 2).to_string());
            let message = format!("Expected the inputs in `( )`, but found {found}");
            return Err(self.error(
                message,
                &format!(
                    "a word from a plugin is written `{word} {}() {{ }}`",
                    name.text
                ),
            ));
        }
        let inputs = self.call_inputs();
        Ok(ItemKind::Word(Word {
            word,
            name,
            inputs,
            body: self.block(Place::Function, true)?,
        }))
    }

    /// `state`, `saved`, `saved(in: .cache)`, `source`, `saved source`, `saved(in: .device) source`, or `saved source in .device`.
    pub(super) fn state_or_source(&mut self) -> Res<ItemKind> {
        let saved = self.is("saved");
        let source = self.is("source");
        let first = self.bump();
        if source {
            return Ok(ItemKind::Source(self.source(false, None)?));
        }
        if saved && self.kind() == Kind::In {
            return Err(self.error(
                "A place for all answers is written `saved source in .device`",
                "write `saved source in .device` (only `saved source` answers use it, not plain `saved` values)",
            ));
        }
        let start = self.at;
        let place = if saved && self.kind() == Kind::ParenOpen {
            Some(self.saved_in()?)
        } else {
            None
        };
        if saved && self.is("source") && self.ahead(1) == Kind::In {
            if place.is_some() {
                let span = crate::error::Span {
                    start: self.words[start].start,
                    end: self.words[self.at - 1].end,
                };
                self.error_at(
                    span,
                    "A `saved source in` line sets the place at the end",
                    "write `saved source in .device` without `(in: ..)`",
                );
            }
            self.bump();
            self.bump();
            return Ok(ItemKind::SourcePlace(self.place_name("saved source")?));
        }
        if saved && self.is("source") && self.ahead(1) == Kind::Name {
            self.bump();
            return Ok(ItemKind::Source(self.source(true, place)?));
        }
        let saved = saved.then(|| place.unwrap_or_default());
        let name = self.lower("a state")?;
        let ty = self.optional_type()?;
        if self.kind() != Kind::Set {
            let (found, name) = (self.found(), &name.text);
            let fix = format!("write `{name} = 0`, or whatever it starts with");
            return Err(self.error(
                format!("`{name}` needs a value to start with, but found {found}"),
                &fix,
            ));
        }
        self.bump();
        self.join();
        let value = self.value()?;
        let restart = if self.kind() == Kind::For {
            self.bump();
            Some(self.value()?)
        } else {
            None
        };
        let (was, points) = self.was(saved.is_some())?;
        if !points.is_empty() {
            self.part(PartKind::Dots, first, points);
        }
        Ok(ItemKind::State(State {
            saved,
            name,
            ty,
            value,
            restart,
            was,
        }))
    }

    /// `(in: .cache)` or `(in: .device)`
    fn saved_in(&mut self) -> Res<SavedIn> {
        const FIX: &str = "write `saved(in: .cache)` for what the phone may clear, `saved(in: .device)` for what stays out of backups, or only `saved`";
        self.tighten();
        self.bump();
        if self.kind() != Kind::In || self.ahead(1) != Kind::Colon {
            let found = self.found();
            return Err(self.error(format!("Expected `in:`, but found {found}"), FIX));
        }
        self.bump();
        self.bump();
        let place = self.place_name("saved")?;
        self.expect(Kind::ParenClose, "`)`")?;
        Ok(place)
    }

    /// `.cache` or `.device`
    fn place_name(&mut self, what: &str) -> Res<SavedIn> {
        let fix = if what == "saved source" {
            "write `.device` for answers that stay on this phone, or `.cache` for answers the phone may clear"
        } else {
            "write `saved(in: .cache)` for what the phone may clear, `saved(in: .device)` for what stays out of backups, or only `saved`"
        };
        let place = match (self.kind(), self.text(self.at + 1)) {
            (Kind::Dot, "cache") => SavedIn::Cache,
            (Kind::Dot, "device") => SavedIn::Device,
            _ => {
                if self.kind() == Kind::Dot {
                    self.bump();
                }
                let found = self.found();
                return Err(self.error(format!("{found} is no place for a `{what}`"), fix));
            }
        };
        self.bump();
        self.tighten();
        self.bump();
        Ok(place)
    }

    pub(super) fn optional_type(&mut self) -> Res<Option<Ty>> {
        if !self.eat(Kind::Colon) {
            return Ok(None);
        }
        self.join();
        self.ty().map(Some)
    }

    fn source(&mut self, saved: bool, place: Option<SavedIn>) -> Res<Source> {
        let start = self.at;
        let name = self.lower("a source")?;
        let inputs = if self.kind() == Kind::ParenOpen {
            self.inputs(false)?
        } else {
            vec![]
        };
        let ty = self.optional_type()?;
        self.expect(Kind::Set, "`=` and the function that fetches it")?;
        self.join();
        let mut points = vec![self.at];
        let value = self.value()?;
        let fresh_for = self.age("fresh")?;
        let keep_for = self.age("keep")?;
        if self.is("fresh") && self.ahead(1) == Kind::For {
            let message = if fresh_for.is_some() {
                "There are two `fresh for`"
            } else {
                "`fresh for` goes before `keep for`"
            };
            return Err(self.error(message, ""));
        }
        let (was, more) = self.was(saved)?;
        points.extend(more);
        // The longest declaration there is, often with nothing in it that can break.
        self.part(PartKind::Dots, start, points);
        Ok(Source {
            saved,
            place,
            name,
            inputs,
            ty,
            value,
            fresh_for,
            keep_for,
            was,
        })
    }

    /// `was weekly, app.dark: bool => if dark { .Dark } else { .Light }`, also on the next line, and where a line can begin in it.
    fn was(&mut self, saved: bool) -> Res<(Vec<Was>, Vec<usize>)> {
        let (mut all, mut points) = (vec![], vec![self.at]);
        if self.kind() == Kind::Line && self.text(self.at) == "was" && self.ahead(1) == Kind::Name {
            self.join();
        }
        if !self.is("was") {
            return Ok((all, vec![]));
        }
        if !saved {
            return Err(self.error(
                "Only a `saved` value has a name from before",
                "write `saved`, or leave out the `was`",
            ));
        }
        self.bump();
        loop {
            let path = self.path("the name that it had before")?;
            if path.names.len() > 2 {
                self.error_at(
                    path.span,
                    "The name from before has one dot at most",
                    "write it with its file, as in `was app.weekly`",
                );
            }
            let turn = self.turn(&path)?;
            all.push(Was { path, turn });
            if !self.eat(Kind::Comma) {
                return Ok((all, points));
            }
            self.join();
            points.push(self.at);
        }
    }

    /// `: bool => if dark { .Dark } else { .Light }`
    fn turn(&mut self, path: &Path) -> Res<Option<Turn>> {
        let last = &path.names[path.names.len() - 1];
        let name = last.text.clone();
        if self.kind() == Kind::FatArrow {
            return Err(self.error(
                format!("Nothing says which type `{name}` had"),
                &format!("write it too, as in `was {name}: bool => ..`"),
            ));
        }
        let start = self.at;
        let Some(ty) = self.optional_type()? else {
            return Ok(None);
        };
        if self.kind() != Kind::FatArrow {
            return Err(self.error(
                format!("Nothing makes the new value from the old `{name}`"),
                &format!("write how after its type, as in `was {name}: bool => ..`. When the type is the same, only `was {name}`"),
            ));
        }
        self.bump();
        let body = match self.after_arrow()? {
            SmallBody::Block(block) => block,
            SmallBody::Expr(value) => Block {
                names: vec![],
                span: value.span,
                statements: vec![Stmt {
                    span: value.span,
                    kind: StmtKind::Expr {
                        value: *value,
                        handler: None,
                    },
                }],
            },
        };
        let input = Field {
            doc: None,
            key: false,
            name: last.clone(),
            ty,
            outside: None,
            default: None,
            span: self.span(start),
        };
        Ok(Some(Turn {
            inputs: vec![input],
            body,
        }))
    }

    /// `fresh for 6h`
    fn age(&mut self, word: &str) -> Res<Option<Expr>> {
        if !self.is(word) {
            return Ok(None);
        }
        if self.ahead(1) != Kind::For {
            self.bump();
            let found = self.found();
            return Err(self.error(
                format!("Expected `for`, but found {found}"),
                &format!("write `{word} for 6h`"),
            ));
        }
        self.bump();
        self.bump();
        self.value().map(Some)
    }

    fn within(&mut self) -> Res<Option<Path>> {
        if self.eat(Kind::In) {
            self.path("a scope").map(Some)
        } else {
            Ok(None)
        }
    }

    fn scope(&mut self) -> Res<ItemKind> {
        let start = self.bump();
        let head = self.attempt(|r| {
            let name = r.capital("a scope")?;
            let inputs = r.inputs(true)?;
            let within = r.within()?;
            let (was, points) = r.was(true)?;
            if !points.is_empty() {
                r.part(PartKind::Dots, start, points);
            }
            if r.is("saved") {
                return Err(r.error(
                    "Write `saved source in .device` inside the scope, not on its header",
                    "put `saved source in .device` inside `{ .. }` so it applies only to `saved source` answers, not plain `saved` values",
                ));
            }
            Ok((name, inputs, within, was))
        })?;
        let items = self.braces(|r| {
            let at = r.at;
            let item = r.item()?;
            let span = r.word_span(at);
            match item.kind {
                ItemKind::State(_)
                | ItemKind::Source(_)
                | ItemKind::SourcePlace(_)
                | ItemKind::On(_)
                | ItemKind::Word(_) => {}
                ItemKind::Fn(_) | ItemKind::Screen(_) | ItemKind::View(_) => {
                    let fix = "put it after the scope and write `in` and the scope's name before its `{`";
                    r.error_at(span, "Functions, screens and views aren't written inside a scope", fix);
                }
                _ => {
                    r.error_at(span, "A scope holds only `state`, `saved`, `source`, `on` and words from plugins", "");
                }
            }
            Ok(item)
        })?;
        let (name, inputs, within, was) = head.ok_or(Stop)?;
        if let Some(turn) = was.iter().find_map(|was| was.turn.as_ref()) {
            let fix = "write only its old name here, and the types at each `saved` in it";
            self.error_at(turn.inputs[0].ty.span, "A scope has no type", fix);
        }
        Ok(ItemKind::Scope(Scope {
            name,
            inputs,
            within,
            was,
            items,
        }))
    }

    /// Reads what comes before a block. Nothing when it has a mistake but the block can be read.
    fn attempt<T>(&mut self, read: impl FnOnce(&mut Self) -> Res<T>) -> Res<Option<T>> {
        let head = read(self);
        self.skip_to_brace(head)
    }

    /// Things in braces, each on its line or after two spaces.
    fn braces<T>(&mut self, read: impl FnMut(&mut Self) -> Res<T>) -> Res<Vec<T>> {
        let open = self.expect(Kind::BraceOpen, "a `{`")?;
        Ok(self.sequence(Some(open), read))
    }

    fn function(&mut self, kind: FnKind) -> Res<ItemKind> {
        self.bump();
        self.function_of(kind).map(ItemKind::Fn)
    }

    /// From its name on.
    fn function_of(&mut self, kind: FnKind) -> Res<Fn> {
        let head = self.attempt(|r| {
            let name = r.lower("a function")?;
            let (generics, inputs) = (r.generics()?, r.inputs(false)?);
            let (result, within) = (r.result()?, r.within()?);
            let start = r.at;
            let maker = r.maker()?;
            r.checked_by()?;
            Ok((name, generics, inputs, result, within, maker, start))
        })?;
        let written = head.as_ref().is_none_or(|it| it.5.is_none());
        let written = written.then(|| self.block(Place::Function, false));
        let (name, generics, inputs, result, within, maker, start) = head.ok_or(Stop)?;
        let body = match written {
            Some(body) => body?,
            None if self.kind() == Kind::BraceOpen => {
                let fix = "leave out `made by`, or the block";
                return Err(self.error(
                    "This function is made by another one, so it has no block",
                    fix,
                ));
            }
            None => Block {
                names: vec![],
                statements: vec![],
                span: self.span(start),
            },
        };
        Ok(Fn {
            kind,
            name,
            generics,
            inputs,
            result,
            within,
            maker,
            body,
        })
    }

    /// `made by decoder`
    fn maker(&mut self) -> Res<Option<Name>> {
        if !self.is("made") {
            return Ok(None);
        }
        self.bump();
        if !self.is("by") {
            let found = self.found();
            return Err(self.error(
                format!("Expected `by`, but found {found}"),
                "write `made by` and the function that writes the body",
            ));
        }
        self.bump();
        self.lower("a function").map(Some)
    }

    /// `checked by pattern`, which is kept for the whole of what is being read.
    fn checked_by(&mut self) -> Res<()> {
        if !self.is("checked") {
            return Ok(());
        }
        self.bump();
        if !self.is("by") {
            let found = self.found();
            return Err(self.error(
                format!("Expected `by`, but found {found}"),
                "write `checked by` and the function that looks at each use",
            ));
        }
        self.bump();
        self.checker = Some(self.lower("a function")?);
        Ok(())
    }

    fn result(&mut self) -> Res<Option<Ty>> {
        if self.kind() == Kind::Colon {
            return Err(self.error(
                "What a function gives comes after `->`",
                "write `->` in place of `:`",
            ));
        }
        if !self.eat(Kind::Arrow) {
            return Ok(None);
        }
        self.join();
        self.ty().map(Some)
    }

    fn type_(&mut self, is_value: bool) -> Res<ItemKind> {
        let start = self.bump();
        let name = self.capital("a type")?;
        let generics = self.generics()?;
        if let (true, Some(generic)) = (is_value, generics.first()) {
            let message = format!(
                "A value type can't be for any `{}`, because that can be something that changes",
                generic.name.text
            );
            let fix = "write one for each type that you need";
            self.error_at(generic.name.span, message, fix);
        }
        if self.eat(Kind::Set) {
            self.join();
            if !self.is("new") {
                let name = &name.text;
                let fix = format!(
                    "write `type {name} = new text` for a text of its own kind, or `type {name} {{ name: text }}` for a record"
                );
                return Err(self.error("A type can't be a second name for another type", &fix));
            }
            if is_value {
                let message = "A `new` type is a value already";
                let fix = format!("write `type {} = new ..`", name.text);
                self.error_at(name.span, message, &fix);
            }
            self.bump();
            let kind = TypeKind::New(self.ty()?);
            let (was, points) = self.was(true)?;
            if !points.is_empty() {
                self.part(PartKind::Dots, start, points);
            }
            self.no_type_turn(&was);
            self.checked_by()?;
            return Ok(ItemKind::Type(Type {
                name,
                generics,
                was,
                kind,
                is_value: false,
                rules: None,
                defaults: vec![],
            }));
        }
        self.checked_by()?;
        let (was, points) = self.was(true)?;
        if !points.is_empty() {
            self.part(PartKind::Dots, start, points);
        }
        self.no_type_turn(&was);
        if self.checker.is_none() {
            self.checked_by()?;
        }
        if self.kind() == Kind::ParenOpen {
            let fix = format!("write `type {} {{ name: text }}`", name.text);
            return Err(self.error("The fields of a type go in `{ }`", &fix));
        }
        if self.kind() != Kind::BraceOpen {
            return Err(self.expected("the fields in `{ }`, or `= new` and a type"));
        }
        let (mut fields, mut rules) = (vec![], vec![]);
        self.list(Kind::BraceClose, |r| {
            // A field can have this name too.
            if r.is("rule") && r.ahead(1) != Kind::Colon {
                rules.push(r.rule()?);
            } else {
                fields.push(r.field("a field", true)?);
            }
            Ok(())
        });
        if is_value && fields.is_empty() {
            let message = "A value type needs a field, because it's equal by what is inside";
            let fix = format!("write `value type {} {{ x: int }}`", name.text);
            self.error_at(name.span, message, &fix);
        }
        if let (true, Some(field)) = (is_value, fields.iter().find(|it| it.key)) {
            let message =
                "A value type has no `key`, because two with the same in them are the same";
            let fix =
                "leave `key` out, or leave `value` out when it can change and stay the same one";
            self.error_at(field.name.span, message, fix);
        }
        let rules = self.rules(&name, &generics, &fields, rules);
        let defaults = defaults(&name, &generics, &fields);
        Ok(ItemKind::Type(Type {
            name,
            generics,
            was,
            kind: TypeKind::Record(fields),
            is_value,
            rules,
            defaults,
        }))
    }

    fn no_type_turn(&mut self, was: &[Was]) {
        if let Some(turn) = was.iter().find_map(|was| was.turn.as_ref()) {
            let fix = "write only its old name here";
            self.error_at(
                turn.inputs[0].ty.span,
                "A type has no value of its own",
                fix,
            );
        }
    }

    /// `rule back > leave, "Come back after you leave"`
    fn rule(&mut self) -> Res<ReadRule> {
        let start = self.bump();
        let test = self.value()?;
        if !self.eat(Kind::Comma) {
            return Err(self.error(
                "A rule needs a text for people, which says what is wrong",
                "write it after the rule, as in `rule back > leave, \"Come back after you leave\"`",
            ));
        }
        self.join();
        let text = self.value()?;
        if !matches!(text.kind, ExprKind::Text(_) | ExprKind::Call { .. }) {
            return Err(self.error_at(
                text.span,
                "The text of a rule stands right there, so that it can be translated",
                "write it between `\"`, as in `rule back > leave, \"Come back after you leave\"`",
            ));
        }
        let is_name = |at: &usize| {
            let kind = |at: usize| self.words.get(at).map(|word| word.kind);
            kind(*at) == Some(Kind::Name)
                && kind(at - 1) != Some(Kind::Dot)
                && kind(at + 1) != Some(Kind::Colon)
        };
        let names = (start + 1..self.at).filter(is_name);
        let names = names.map(|at| self.text(at).to_string()).collect();
        let span = self.span(start);
        let first = match &text.kind {
            ExprKind::Call { inputs, .. } => inputs.first().map_or(text.span, |it| it.value.span),
            _ => text.span,
        };
        let said = self.source[first.start..first.end]
            .trim_matches('"')
            .to_string();
        Ok(ReadRule {
            span,
            test,
            text,
            said,
            names,
        })
    }

    /// Writes the functions for the rules of a type.
    fn rules(
        &mut self,
        of: &Name,
        generics: &[Generic],
        fields: &[Field],
        read: Vec<ReadRule>,
    ) -> Option<Box<Rules>> {
        if let (Some(first), Some(generic)) = (read.first(), generics.first()) {
            let message = format!("A type for any `{}` can't have rules", generic.name.text);
            let fix = "write a type for the one that you need, or look at it in a function that makes the record";
            self.error_at(first.span, message, fix);
            return None;
        }
        let mut each = vec![];
        for rule in read {
            let mut own: Vec<usize> = vec![];
            for name in &rule.names {
                let at = fields.iter().position(|field| field.name.text == *name);
                own.extend(at.filter(|at| !own.contains(at)));
            }
            if own.is_empty() {
                let message = format!("This rule names no field of `{}`", of.text);
                let fix = "name one, because the text of a rule is shown at the first field that it names";
                self.error_at(rule.span, message, fix);
                continue;
            }
            let write = Write(rule.span);
            let text = match &rule.text.kind {
                ExprKind::Text(_) => write.call(TRANSLATED, vec![rule.text.clone()]),
                _ => rule.text.clone(),
            };
            let test = format!("test {} of {}", each.len() + 1, of.text);
            let inputs = own.iter().map(|&at| Field {
                doc: None,
                key: false,
                outside: None,
                default: None,
                ..fields[at].clone()
            });
            let inputs: Vec<_> = inputs.collect();
            let names = inputs.iter();
            let names = names.map(|it| write.expr(ExprKind::Name(it.name.text.clone())));
            let is_kept = Condition::Is(write.call(&test, names.collect()));
            let nil = write.expr(ExprKind::Nil);
            let body = write.if_(is_kept, vec![nil], Some(text));
            // One of the fields can be private. That the rule is broken is said anyway.
            let bool = write.ty(TyKind::Private(write.named("bool").into()));
            let kind = FnKind::Rule;
            let test = write.function(test, kind, inputs.clone(), bool, vec![rule.test]);
            let result = write.ty(TyKind::Maybe(write.named("text").into()));
            let name = format!("rule {} of {}", each.len() + 1, of.text);
            let kind = FnKind::RuleText;
            let broken = write.function(name, kind, inputs, result, vec![body]);
            each.push(Rule {
                span: rule.span,
                text: rule.said,
                fields: own,
                test,
                broken,
            });
        }
        if each.is_empty() {
            return None;
        }
        let keeps = look_at_rules(of, fields, &each, FnKind::Plain);
        let sure = look_at_rules(of, fields, &each, FnKind::Sure);
        Some(Box::new(Rules { each, keeps, sure }))
    }

    fn enum_(&mut self) -> Res<ItemKind> {
        let start = self.bump();
        let name = self.capital("an enum")?;
        let generics = self.generics()?;
        // Not allowed, which is said once all of it is read.
        self.checked_by()?;
        let (was, points) = self.was(true)?;
        if !points.is_empty() {
            self.part(PartKind::Dots, start, points);
        }
        self.no_type_turn(&was);
        if self.kind() != Kind::BraceOpen {
            return Err(self.expected("the cases in `{ }`"));
        }
        let cases = self.list(Kind::BraceClose, |r| {
            let (doc, start) = (r.doc(), r.at);
            if r.kind() == Kind::Dot {
                return Err(r.error("A case is declared without a dot", "leave out the `.`"));
            }
            let name = r.capital("a case")?;
            let mut values = vec![];
            if r.kind() == Kind::ParenOpen {
                r.tighten();
                values = r.list(Kind::ParenClose, |r| {
                    let named = r.kind() == Kind::Name && r.ahead(1) == Kind::Colon;
                    let name = if named {
                        Some(r.lower("a value")?)
                    } else {
                        None
                    };
                    if named {
                        r.bump();
                        r.join();
                    }
                    Ok(CaseValue { name, ty: r.ty()? })
                });
            }
            let message = if r.kind() == Kind::Quote {
                Some(r.text_value()?)
            } else {
                None
            };
            let outside = r.outside()?;
            Ok(Case {
                doc,
                name,
                values,
                message,
                outside,
                span: r.span(start),
            })
        });
        Ok(ItemKind::Enum(Enum {
            name,
            generics,
            was,
            cases,
        }))
    }

    fn effect(&mut self) -> Res<ItemKind> {
        self.bump();
        let name = self.capital("an effect")?;
        let inputs = if self.kind() == Kind::ParenOpen {
            self.inputs(false)?
        } else {
            vec![]
        };
        let parts = self.braces(|r| {
            let (doc, start) = (r.doc(), r.at);
            let event = r.is("on") && r.ahead(1) == Kind::Name;
            if event {
                r.bump();
            }
            let name = r.lower(if event { "an event" } else { "a function" })?;
            let generics = r.generics()?;
            let kind = if event {
                r.expect(Kind::Colon, "`:` and the type of what it sends")?;
                r.join();
                EffectKind::Event(r.ty()?)
            } else {
                EffectKind::Call {
                    inputs: r.inputs(false)?,
                    result: r.result()?,
                }
            };
            if r.kind() == Kind::BraceOpen {
                let fix = "leave out the block, and write it in `answer Name { }`";
                return Err(r.error("An effect only says what it looks like", fix));
            }
            Ok(EffectPart {
                doc,
                name,
                generics,
                kind,
                span: r.span(start),
            })
        })?;
        Ok(ItemKind::Effect(Effect {
            name,
            inputs,
            parts,
        }))
    }

    fn screen(&mut self) -> Res<ItemKind> {
        self.bump();
        let head = self.attempt(|r| {
            let (name, inputs) = (r.capital("a screen")?, r.inputs(false)?);
            let (result, mut within) = (r.result()?, r.within()?);
            let over = if r.is("over") {
                r.bump();
                Some(r.path("a view")?)
            } else {
                None
            };
            if within.is_none() {
                within = r.within()?;
            }
            let needs = if r.is("needs") {
                r.bump();
                Some(r.path("something that the phone does")?)
            } else {
                None
            };
            r.checked_by()?;
            Ok((name, inputs, result, within, over, needs))
        })?;
        let body = self.block(Place::View, false)?;
        let (name, inputs, result, within, over, needs) = head.ok_or(Stop)?;
        Ok(ItemKind::Screen(Screen {
            name,
            inputs,
            result,
            within,
            over,
            needs,
            body,
        }))
    }

    fn view(&mut self) -> Res<View> {
        self.bump();
        // The parts of a kit are views in lower case, such as `card`, so any name is right.
        let head = self.attempt(|r| {
            // A theme can also build one of another file, such as `design.page`.
            let (name, of) = if r.theme && r.ahead(1) == Kind::Dot {
                let path = r.path("the name of a view")?;
                (path.names[path.names.len() - 1].clone(), Some(path))
            } else {
                (r.name("the name of a view")?, None)
            };
            let head = (
                (name, of),
                r.generics()?,
                r.inputs(true)?,
                match r.kind() {
                    Kind::Arrow => {
                        return Err(r.error(
                            "A `view` gives nothing back",
                            "leave out the `->`, or write `fn` for something that gives a value",
                        ));
                    }
                    _ => r.within()?,
                },
            );
            r.checked_by()?;
            Ok(head)
        })?;
        let body = self.block(Place::View, false)?;
        let ((name, of), generics, inputs, within) = head.ok_or(Stop)?;
        Ok(View {
            name,
            of,
            generics,
            inputs,
            within,
            body,
        })
    }

    fn behavior(&mut self) -> Res<ItemKind> {
        self.bump();
        let head = self.attempt(|r| {
            let head = (r.capital("a behaviour")?, r.inputs(false)?);
            r.checked_by()?;
            Ok(head)
        })?;
        let body = self.block(Place::Behavior, false)?;
        let (name, inputs) = head.ok_or(Stop)?;
        Ok(ItemKind::Behavior(Behavior { name, inputs, body }))
    }

    pub(super) fn look(&mut self) -> Res<Look> {
        self.bump();
        let of = if self.kind() == Kind::BraceOpen {
            None
        } else {
            Some(self.path("a part")?)
        };
        Ok(Look {
            of,
            entries: self.entries()?,
        })
    }

    /// `{ pad: 12  pressed { scale: 0.97 } }`
    fn entries(&mut self) -> Res<Vec<Entry>> {
        self.nested(|r| {
            r.braces(|r| {
                let start = r.at;
                let name = r.lower("a value")?;
                let value = if r.kind() == Kind::BraceOpen {
                    EntryValue::Group(r.entries()?)
                } else {
                    if r.kind() != Kind::Colon {
                        let (found, name) = (r.found(), &name.text);
                        let message = format!("Expected `:` and a value, but found {found}");
                        return Err(
                            r.error(message, &format!("write `{name}: 12`, or whatever it is"))
                        );
                    }
                    r.bump();
                    r.join();
                    EntryValue::Value(r.value()?)
                };
                Ok(Entry {
                    name,
                    value,
                    span: r.span(start),
                })
            })
        })
    }

    fn theme(&mut self) -> Res<ItemKind> {
        self.bump();
        let name = self.capital("a theme")?;
        let from = if self.is("from") {
            self.bump();
            Some(self.path("a theme")?)
        } else {
            None
        };
        self.theme = true;
        let parts = self.braces(|r| {
            let start = r.at;
            if r.is("look") && r.ahead(1) == Kind::Name {
                return Ok(ThemePart::Look(r.look()?));
            }
            if r.is("view") && r.ahead(1) == Kind::Name {
                return Ok(ThemePart::View(r.view()?));
            }
            let name = r.lower("a group of values")?;
            if r.kind() != Kind::BraceOpen {
                return Err(r.expected("the values in `{ }`"));
            }
            let value = EntryValue::Group(r.entries()?);
            Ok(ThemePart::Values(Entry {
                name,
                value,
                span: r.span(start),
            }))
        });
        self.theme = false;
        Ok(ItemKind::Theme(Theme {
            name,
            from,
            parts: parts?,
        }))
    }

    pub(super) fn on(&mut self) -> Res<On> {
        self.bump();
        let head = self.attempt(|r| r.event("an event"))?;
        let body = self.block(Place::Function, true)?;
        Ok(On {
            event: head.ok_or(Stop)?,
            body,
        })
    }

    /// A name, a member or a call, before a block or the end of the line.
    fn event(&mut self, what: &str) -> Res<Expr> {
        let start = self.at;
        if self.kind() != Kind::Name {
            return Err(self.expected(what));
        }
        let event = self.before_brace(Self::value)?;
        if !matches!(
            event.kind,
            ExprKind::Name(_) | ExprKind::Member { .. } | ExprKind::Call { .. }
        ) {
            return Err(self.error_at(self.span(start), format!("This isn't {what}"), ""));
        }
        Ok(event)
    }

    fn test(&mut self) -> Res<ItemKind> {
        Ok(ItemKind::Test(self.named_block("a test")?))
    }

    fn always(&mut self) -> Res<ItemKind> {
        Ok(ItemKind::Always(self.named_block("an `always` block")?))
    }

    fn named_block(&mut self, what: &str) -> Res<Test> {
        self.bump();
        let at = self.at;
        let text = self.text_value()?;
        let name = match text.kind {
            ExprKind::Text(pieces) => match pieces.as_slice() {
                [Piece::Text(name)] => name.clone(),
                [] => String::new(),
                _ => {
                    let span = self.span(at);
                    self.error_at(
                        span,
                        format!("The name of {what} has no values in it"),
                        "write `\\{` for a brace",
                    );
                    String::new()
                }
            },
            _ => String::new(),
        };
        Ok(Test {
            name,
            body: self.block(Place::Function, false)?,
        })
    }
}

/// The word of this language for one from another.
fn ours(word: &str) -> Option<&'static str> {
    Some(match word {
        "function" | "func" | "fun" | "def" => "fn",
        "class" | "struct" | "record" | "data" | "interface" => "type",
        "import" | "require" | "include" => "use",
        "const" | "val" | "local" => "let",
        "component" => "view",
        _ => return None,
    })
}

/// A rule before the fields around it are known.
struct ReadRule {
    span: Span,
    test: Expr,
    text: Expr,
    /// The same as it's written
    said: String,
    /// All names in it that could be a field.
    names: Vec<String>,
}

/// Names that nobody can write. Another one is [`TRANSLATED`].
const RECORD: &str = "the record";
const WHY: &str = "why not";

/// A function for each default of a type, because what is made for the type can't see all that a default can use.
fn defaults(of: &Name, generics: &[Generic], fields: &[Field]) -> Vec<(usize, Fn)> {
    let one = |(at, field): (usize, &Field)| {
        let value = field.default.clone()?;
        if matches!(value.kind, ExprKind::Nil) {
            return None;
        }
        let name = format!("default {} of {}", field.name.text, of.text);
        let ty = field.ty.clone();
        let mut function = Write(value.span).function(name, FnKind::Plain, vec![], ty, vec![value]);
        function.generics = generics.to_vec();
        Some((at, function))
    };
    fields.iter().enumerate().filter_map(one).collect()
}

/// The function that takes a new record, and gives it when it keeps to all rules.
fn look_at_rules(of: &Name, fields: &[Field], each: &[Rule], kind: FnKind) -> Fn {
    let mut body: Vec<Expr> = vec![];
    for rule in each {
        let write = Write(rule.span);
        let inputs = rule.fields.iter().map(|&at| {
            write.expr(ExprKind::Member {
                of: write.expr(ExprKind::Name(RECORD.into())).into(),
                name: write.name(&fields[at].name.text),
            })
        });
        let inputs = inputs.collect();
        let fail = |why| write.expr(ExprKind::Fail(write.expr(why).into(), None));
        body.push(match kind {
            FnKind::Sure => {
                let why = format!("A rule of `{}` is broken: {}", of.text, rule.text);
                let fail = fail(ExprKind::Text(vec![Piece::Text(why)]));
                let is_kept = Condition::Is(write.call(&rule.test.name.text, inputs));
                write.if_(is_kept, vec![], Some(fail))
            }
            _ => {
                let why = write.call(&rule.broken.name.text, inputs);
                let fail = fail(ExprKind::Name(WHY.into()));
                write.if_(Condition::Let(write.name(WHY), why), vec![fail], None)
            }
        });
    }
    let write = Write(of.span);
    let ty = write.named(&of.text);
    let input = Field {
        doc: None,
        key: false,
        name: write.name(RECORD),
        ty: ty.clone(),
        outside: None,
        default: None,
        span: of.span,
    };
    let (what, result) = match kind {
        FnKind::Sure => ("sure", ty),
        _ => ("made", write.ty(TyKind::OrError(ty.into(), None))),
    };
    let name = format!("{what} {}", of.text);
    let mut function = write.function(name, kind, vec![input], result, body);
    let record = write.expr(ExprKind::Name(RECORD.into()));
    function.body.statements.push(Stmt {
        kind: StmtKind::Return(Some(record)),
        span: of.span,
    });
    function
}

/// Writes code that isn't in the source, as if it stood at this place.
struct Write(Span);

impl Write {
    fn expr(&self, kind: ExprKind) -> Expr {
        Expr { kind, span: self.0 }
    }

    fn ty(&self, kind: TyKind) -> Ty {
        Ty { kind, span: self.0 }
    }

    fn name(&self, text: &str) -> Name {
        Name {
            text: text.into(),
            span: self.0,
        }
    }

    fn named(&self, name: &str) -> Ty {
        let path = Path {
            names: vec![self.name(name)],
            span: self.0,
        };
        self.ty(TyKind::Named { path, of: vec![] })
    }

    fn call(&self, name: &str, inputs: Vec<Expr>) -> Expr {
        let inputs = inputs.into_iter().map(|value| Arg { name: None, value });
        self.expr(ExprKind::Call {
            of: self.expr(ExprKind::Name(name.into())).into(),
            inputs: inputs.collect(),
            block: None,
        })
    }

    fn block(&self, values: Vec<Expr>) -> Block {
        let statements = values.into_iter().map(|value| Stmt {
            span: self.0,
            kind: StmtKind::Expr {
                value,
                handler: None,
            },
        });
        Block {
            names: vec![],
            statements: statements.collect(),
            span: self.0,
        }
    }

    fn if_(&self, condition: Condition, then: Vec<Expr>, otherwise: Option<Expr>) -> Expr {
        self.expr(ExprKind::If {
            branches: vec![Branch {
                condition,
                body: self.block(then),
            }],
            otherwise: otherwise.map(|value| self.block(vec![value])),
        })
    }

    fn function(
        &self,
        name: String,
        kind: FnKind,
        inputs: Vec<Field>,
        result: Ty,
        body: Vec<Expr>,
    ) -> Fn {
        Fn {
            kind,
            name: self.name(&name),
            generics: vec![],
            inputs,
            result: Some(result),
            within: None,
            maker: None,
            body: self.block(body),
        }
    }
}
