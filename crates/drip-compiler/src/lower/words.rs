//! `job CheckForChanges(every: 2h) { }`: what a word makes, and how the engine finds all of them. `docs/events.md` says what for.

use super::*;
use drip_code::told::word;

/// The record that a word made: which one, with the types it's made of, and its fields.
type Fields<'t> = (Id, Rc<[Type]>, &'t [Input]);

impl<'t> Lower<'t> {
    /// Two starts for each word of the app: one that tells what it made, and one that runs the function in it.
    pub(super) fn words(&mut self) -> Vec<FuncId> {
        let app = self.app;
        let is = |id: &Id| matches!(app.decls[*id].kind, DeclKind::Word(_));
        let mut funcs = vec![];
        for (at, id) in (0..app.decls.len()).filter(is).enumerate() {
            let tells = self.function(Key::Word(id));
            self.start_of(tells, format!("word {at}"));
            funcs.push(tells);
            if self.word_runs(id).is_some() {
                let runs = self.function(Key::Runs(id));
                self.start_of(runs, self.word_start(id));
                funcs.push(runs);
            }
        }
        funcs
    }

    fn word_start(&self, id: Id) -> String {
        format!("word {}", self.types.path(id))
    }

    /// Anything else than a record holds nothing that has a name.
    fn word_fields(&self, id: Id) -> Option<Fields<'t>> {
        let DeclKind::Word(value) = &self.app.decls[id].kind else {
            return None;
        };
        let Type::Named(record, of) = self.types.stored(&value.ty) else {
            return None;
        };
        match &self.app.decls[record].kind {
            DeclKind::Record { fields, .. } => Some((record, of, fields)),
            _ => None,
        }
    }

    /// The first field that is a function without inputs.
    fn word_runs(&self, id: Id) -> Option<usize> {
        let (_, _, fields) = self.word_fields(id)?;
        let runs = |field: &Input| matches!(&field.ty, Type::Fn(inputs, _) if inputs.is_empty());
        fields.iter().position(runs)
    }

    /// The slots of one field of what the word made.
    fn word_field(&mut self, id: Id, at: usize) -> Option<(Type, Vec<Slot>)> {
        let (record, of, _) = self.word_fields(id)?;
        let row = self.types.row(record, &of);
        self.report_type();
        let made = self.read_state(&Hidden::Own(id), None);
        let (ty, places) = row.fields[at].clone();
        let types = self.slots(&ty);
        let slots = self.fields(made[0], &places, &types);
        Some((ty, slots))
    }

    /// Tells the word, the name, the start that runs it, and each field that is one plain value.
    pub(super) fn word_body(&mut self, id: FuncId, decl: Id) {
        self.start_decl(id, decl, &[]);
        self.gives(&Type::Nil);
        let app = self.app;
        let DeclKind::Word(value) = &app.decls[decl].kind else {
            unreachable!("only a word is asked for like this");
        };
        let word = match &value.body.core(app).block.value.as_ref().map(|it| &it.kind) {
            Some(ExprKind::Call(call)) => match call.to {
                Target::Decl(word) => self.types.path(word),
                _ => String::new(),
            },
            _ => String::new(),
        };
        let (word, name) = (self.text_of(&word), self.text_of(&self.types.path(decl)));
        let mut inputs = vec![(word::WORD, Say::Slot(word)), (word::NAME, Say::Slot(name))];
        if self.word_runs(decl).is_some() {
            let runs = self.function(Key::Runs(decl));
            self.start_of(runs, self.word_start(decl));
            inputs.push((word::START, Say::Start(runs)));
        }
        self.tell_at("word", inputs, vec![]);
        let fields = self.word_fields(decl).map_or(&[][..], |it| it.2);
        for (at, field) in fields.iter().enumerate() {
            // A private value stays inside the scripts.
            let plain = |ty: &Type| {
                matches!(
                    ty,
                    Type::Int | Type::Num | Type::Bool | Type::Text | Type::Duration
                )
            };
            let maybe = matches!(&field.ty, Type::Maybe(of) if plain(of));
            if !maybe && !plain(&field.ty) {
                continue;
            }
            let Some((ty, slots)) = self.word_field(decl, at) else {
                continue;
            };
            if maybe {
                // Nobody hears of a `nil`.
                let (there, done) = (self.block(), self.block());
                let slots = self.is_there(&slots, &ty, there, done);
                self.begin(there);
                self.tell_field(&field.name, slots);
                self.jump(done);
                self.begin(done);
            } else {
                self.tell_field(&field.name, slots);
            }
        }
        self.give(vec![]);
    }

    fn tell_field(&mut self, name: &str, slots: Vec<Slot>) {
        let mut from = vec![self.text_of(name)];
        from.extend(slots);
        self.tell("word.field", from, vec![]);
    }

    /// Runs the function, and says how it ended to whoever asked for it: a message when it failed.
    pub(super) fn runs_body(&mut self, id: FuncId, decl: Id) {
        self.start_decl(id, decl, &[]);
        self.gives(&Type::Nil);
        let at = self.word_runs(decl).expect("it was there before");
        let (ty, from) = self.word_field(decl, at).expect("it was there before");
        let Type::Fn(_, result) = &ty else {
            unreachable!("the field is a function");
        };
        let at = self.types.function(&ty);
        self.report_type();
        let given = self.call_value_of(at, from, result);
        if let Type::OrError(_, kind) = &**result {
            let (failed, error, _) = self.parts(given, *kind);
            let (yes, no) = (self.block(), self.block());
            self.end(End::If {
                test: failed,
                yes,
                no,
            });
            self.begin(yes);
            let why = self.message(error, *kind);
            self.ask("word.failed".into(), vec![why], &Type::Nil);
            self.give(vec![]);
            self.begin(no);
        }
        self.ask("word.done".into(), vec![], &Type::Nil);
        self.give(vec![]);
    }
}
