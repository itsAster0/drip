//! Texts in the language of the app: a comparison for each language that has the text, and the original for all others.
//! So an app without translations pays nothing, and one with them only for the languages that it has.

use super::*;
use crate::texts::{ORIGINAL_FORMS, ORIGINAL_RULE, filled_key};

/// What a text says in one language.
struct Says<'a> {
    rule: &'static str,
    forms: &'a [Vec<Part>],
}

impl<'t> Lower<'t> {
    /// `tr(..)`.
    pub(super) fn tr(&mut self, call: &'t Call, span: Span) -> Vec<Slot> {
        let Some(Some(words)) = call.inputs.first() else {
            return vec![];
        };
        let ExprKind::Text(pieces) = &words.kind else {
            return vec![];
        };
        let app = self.app;
        let place = (self.f.code.file, span);
        let Some(of) = app.words.iter().find(|it| (it.file, it.span) == place) else {
            self.own_mistake(span, "a text to translate that nobody noted");
            return vec![self.text_of("")];
        };
        // One that is there twice is worked out twice, but the second one changes nothing.
        let mut shown: Vec<(Slot, Slot)> = self.shown_values(pieces);
        let mut seen = vec![];
        let own = of.own.last().expect("the original is there");
        let mut order = own.iter().filter_map(|part| match part {
            Part::Value(at) => Some(*at),
            Part::Text(_) => None,
        });
        shown.retain(|_| {
            let at = order.next();
            let new = !seen.contains(&at);
            seen.push(at);
            new
        });
        let count = of.count.map(|at| shown[at].0);
        let shown: Vec<Slot> = shown.iter().map(|it| it.1).collect();
        vec![self.translated(of, &shown, count)]
    }

    /// The message of an error, which has no values.
    pub(super) fn translated_message(&mut self, text: &str) -> Slot {
        let app = self.app;
        let key = crate::texts::escaped(text);
        let of = app.words.iter().find(|it| it.message && it.words == key);
        match of {
            Some(of) => self.translated(of, &[], None),
            None => self.text_of(text),
        }
    }

    fn translated(&mut self, of: &'t Words, values: &[Slot], count: Option<Slot>) -> Slot {
        // Every form is for a number without its sign.
        let count = count.filter(|_| of.count.is_some());
        let count = count.map(|n| self.call_language("abs", &[Type::Int], vec![n], &Type::Int)[0]);
        if !self.app.fills {
            return self.built(of, values, count);
        }
        let key = self.text_of(&filled_key(&of.words, &of.about));
        let n = count.unwrap_or_else(|| self.int(-1));
        let list = self.list_of(values);
        let maybe = Type::Maybe(Type::Text.into());
        let filled = self.call_language("language_said", &[], vec![key, n, list], &maybe);
        self.joined(&Type::Text, |lower, out, done| {
            let (there, missing) = (lower.block(), lower.block());
            let text = lower.is_there(&filled, &maybe, there, missing);
            lower.begin(there);
            lower.copy(text[0], out[0]);
            lower.jump(done);
            lower.begin(missing);
            let text = lower.built(of, values, count);
            lower.copy(text, out[0]);
            lower.jump(done);
        })[0]
    }

    /// What the build knows.
    fn built(&mut self, of: &'t Words, values: &[Slot], count: Option<Slot>) -> Slot {
        let app = self.app;
        let key = of.key();
        let languages = app.languages.iter().zip(1..);
        let all: Vec<(i64, Says)> = languages
            .filter_map(|(language, number)| {
                let forms = language.texts.get(&key)?;
                let rule = language.rule;
                Some((number, Says { rule, forms }))
            })
            .collect();
        let own = Says {
            rule: ORIGINAL_RULE,
            forms: &of.own,
        };
        if all.is_empty() {
            return self.one_form(&own, values, count);
        }
        let spoken = Hidden::Own(self.names["spoken"][0]);
        let now = self.read_state(&spoken, None)[0];
        self.joined(&Type::Text, |lower, out, done| {
            for (number, says) in &all {
                let number = lower.int(*number);
                lower.when_same(now, number, |lower| {
                    let text = lower.one_form(says, values, count);
                    lower.copy(text, out[0]);
                    lower.jump(done);
                });
            }
            let text = lower.one_form(&own, values, count);
            lower.copy(text, out[0]);
            lower.jump(done);
        })[0]
    }

    /// Goes on after `then` when the two numbers aren't the same.
    fn when_same(&mut self, a: Slot, b: Slot, then: impl FnOnce(&mut Self)) {
        let test = self.act(Op::EqI, Raw::Bool, &[a, b]);
        let (yes, no) = (self.block(), self.block());
        self.end(End::If { test, yes, no });
        self.begin(yes);
        then(self);
        self.begin(no);
    }

    fn one_form(&mut self, says: &Says, values: &[Slot], count: Option<Slot>) -> Slot {
        let (last, others) = says.forms.split_last().expect("it has a form");
        let Some(count) = count.filter(|_| !others.is_empty()) else {
            return self.sentence(last, values);
        };
        let which = self.call_language(says.rule, &[], vec![count], &Type::Int)[0];
        self.joined(&Type::Text, |lower, out, done| {
            for (form, at) in others.iter().zip(0..) {
                let at = lower.int(at);
                lower.when_same(which, at, |lower| {
                    let text = lower.sentence(form, values);
                    lower.copy(text, out[0]);
                    lower.jump(done);
                });
            }
            let text = lower.sentence(last, values);
            lower.copy(text, out[0]);
            lower.jump(done);
        })[0]
    }

    fn sentence(&mut self, parts: &[Part], values: &[Slot]) -> Slot {
        let mut all = None;
        for part in parts {
            let next = match part {
                Part::Text(text) => self.text_of(text),
                Part::Value(at) => values[*at],
            };
            all = Some(match all {
                Some(before) => self.act(Op::Join, Raw::Text, &[before, next]),
                None => next,
            });
        }
        all.unwrap_or_else(|| self.text_of(""))
    }

    /// The start that keeps this state as the phone, the window or the engine says. A test has a window, but no phone.
    pub(super) fn heard(&mut self, state: &Hidden) -> Option<usize> {
        let app = self.app;
        let named = |name| matches!(state, Hidden::Own(id) if self.is_language(*id, name));
        // Their order in the file of the language.
        let which = match state {
            _ if named("app_wide") => 2,
            _ if named("locked") => 3,
            _ if named("updates_state") => 4,
            _ if self.test => return None,
            _ if named("spoken") || named("phone") => 0,
            _ if named("here") => 1,
            _ => return None,
        };
        let ons =
            app.decls.iter().enumerate().filter(|(_, decl)| {
                decl.file == self.language && matches!(decl.kind, DeclKind::On(_))
            });
        let (on, _) = { ons }.nth(which)?;
        let func = self.root(on).0;
        self.start_at.get(&func).copied()
    }

    /// The codes of all languages, the original first.
    pub(super) fn languages(&mut self) -> Slot {
        let own = [crate::texts::ORIGINAL];
        let app = self.app;
        let names = own
            .into_iter()
            .chain(app.languages.iter().map(|it| &*it.name));
        let names: Vec<Slot> = names.map(|name| self.text_of(name)).collect();
        self.list_of(&names)
    }

    /// The names of the forms of each language, in the same order.
    pub(super) fn forms(&mut self) -> Slot {
        let app = self.app;
        let all = std::iter::once(ORIGINAL_FORMS).chain(app.languages.iter().map(|it| it.forms));
        let all: Vec<Slot> = all.map(|it| self.text_of(&it.join(" "))).collect();
        self.list_of(&all)
    }

    /// The place of the form for a number, in the language that the app is in. One with a single form has it at 0.
    pub(super) fn form_of(&mut self, n: Slot) -> Slot {
        let app = self.app;
        let spoken = Hidden::Own(self.names["spoken"][0]);
        let now = self.read_state(&spoken, None)[0];
        let rules = std::iter::once(ORIGINAL_RULE).chain(app.languages.iter().map(|it| it.rule));
        self.joined(&Type::Int, |lower, out, done| {
            for (rule, at) in rules.zip(0..).filter(|it| !it.0.is_empty()) {
                let at = lower.int(at);
                lower.when_same(now, at, |lower| {
                    let form = lower.call_language(rule, &[], vec![n], &Type::Int);
                    lower.copy(form[0], out[0]);
                    lower.jump(done);
                });
            }
            let first = lower.int(0);
            lower.copy(first, out[0]);
            lower.jump(done);
        })[0]
    }

    fn list_of(&mut self, texts: &[Slot]) -> Slot {
        let types = self.slots(&Type::List(Type::Text.into()));
        let list = self.fresh(What::Do(Op::NewL), types[0], vec![]);
        for &text in texts {
            self.step(What::Change(Op::Push), Some(list), vec![list, text]);
        }
        list
    }
}
