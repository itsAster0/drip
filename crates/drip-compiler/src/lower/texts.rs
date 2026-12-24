//! Texts in the language of the app: a comparison for each language that has the text, and the original for all others.
//! So an app without translations pays nothing, and one with them only for the languages that it has.

use super::*;
use crate::texts::ORIGINAL_RULE;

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
        // Every form is for a number without its sign.
        let count = count.filter(|_| of.count.is_some());
        let count = count.map(|n| self.call_language("abs", &[Type::Int], vec![n], &Type::Int)[0]);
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

    /// The start that keeps this state as the phone or the window is. A test has a window, but no phone.
    pub(super) fn heard(&mut self, state: &Hidden) -> Option<usize> {
        let app = self.app;
        let named = |name| matches!(state, Hidden::Own(id) if self.is_language(*id, name));
        // Their order in the file of the language.
        let which = match state {
            _ if named("app_wide") => 2,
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
        let app = self.app;
        let types = self.slots(&Type::List(Type::Text.into()));
        let list = self.fresh(What::Do(Op::NewL), types[0], vec![]);
        let own = [crate::texts::ORIGINAL];
        let names = own
            .into_iter()
            .chain(app.languages.iter().map(|it| &*it.name));
        for name in names {
            let name = self.text_of(name);
            self.step(What::Change(Op::Push), Some(list), vec![list, name]);
        }
        list
    }
}
