//! Functions that nobody wrote: `==` for one type, the messages of errors, and calling a function that is a value.

use super::types::Says;
use super::*;

impl<'t> Lower<'t> {
    pub(super) fn make_own(&mut self, id: FuncId, key: Key) {
        // They are only reached from code that has a place of its own.
        let code = Code {
            file: self.language,
            owner: 0,
            of: [].into(),
            locals: &[],
            slots: HashMap::new(),
            scope: None,
        };
        self.start(id, code, Span::default());
        match key {
            Key::Same(ty) => {
                self.gives(&Type::Bool);
                let (a, b) = (self.input(&ty), self.input(&ty));
                self.same_body(&ty, &a, &b, false);
            }
            Key::Alike(ty) => self.alike_body(&ty),
            Key::Put(source, ty) => self.put_fields(source, &ty),
            Key::Message(kind) => {
                self.gives(&Type::Text);
                let error = self.input(&Type::named(kind, &[]));
                self.message_body(kind, &error);
            }
            Key::Plain(kind) => {
                let plain = Type::named(self.types.error, &[]);
                self.gives(&plain);
                let error = self.input(&Type::named(kind, &[]));
                self.plain_body(kind, &error);
            }
            _ => unreachable!("the others are written in Drip"),
        }
    }

    pub(super) fn answer(&mut self, value: bool) {
        let value = self.bool(value);
        self.end(End::Give(vec![value]));
    }

    /// Goes on only when these are the same, and otherwise gives `false`.
    /// `deep`: also when the same is in another record.
    pub(super) fn need_same(&mut self, ty: &Type, a: &[Slot], b: &[Slot], deep: bool) {
        let test = if deep {
            self.alike(ty, a, b)
        } else {
            self.same(a, ty, b, ty)
        };
        let (yes, no) = (self.block(), self.block());
        self.end(End::If { test, yes, no });
        self.begin(no);
        self.answer(false);
        self.begin(yes);
    }

    pub(super) fn same_body(&mut self, ty: &Type, a: &[Slot], b: &[Slot], deep: bool) {
        match ty {
            Type::Maybe(of) => {
                let (there, missing) = (self.block(), self.block());
                let first = self.is_there(a, ty, there, missing);
                self.begin(missing);
                let (one, none) = (self.block(), self.block());
                self.is_there(b, ty, one, none);
                self.begin(one);
                self.answer(false);
                self.begin(none);
                self.answer(true);
                self.begin(there);
                let (both, one) = (self.block(), self.block());
                let second = self.is_there(b, ty, both, one);
                self.begin(one);
                self.answer(false);
                self.begin(both);
                self.need_same(of, &first, &second, deep);
                self.answer(true);
            }
            Type::Named(id, of) => {
                let cases = self.types.cases(*id, of);
                let (first, second) = (self.case_of(a, &cases), self.case_of(b, &cases));
                self.need_same(&Type::Int, &[first], &[second], false);
                for (case, values) in cases.values.iter().enumerate() {
                    if values.is_empty() {
                        continue;
                    }
                    let no = self.when_case(first, case);
                    for (ty, places) in values {
                        let (a, b) = (self.part(a, &cases, places), self.part(b, &cases, places));
                        self.need_same(ty, &a, &b, deep);
                    }
                    self.answer(true);
                    self.begin(no);
                }
                self.answer(true);
            }
            _ => self.own_mistake(self.f.place.span, "`==` for something that has none"),
        }
    }

    /// Goes on only for this case, and gives the block for the others.
    fn when_case(&mut self, which: Slot, case: usize) -> BlockId {
        let number = self.int(case as i64);
        let test = self.act(Op::EqI, Raw::Bool, &[which, number]);
        let (yes, no) = (self.block(), self.block());
        self.end(End::If { test, yes, no });
        self.begin(yes);
        no
    }

    pub(super) fn message(&mut self, slots: Vec<Slot>, kind: Id) -> Slot {
        let id = self.function(Key::Message(kind));
        self.call_function(id, slots, &Type::Text)[0]
    }

    fn message_body(&mut self, kind: Id, error: &[Slot]) {
        let app = self.app;
        let DeclKind::Enum { cases: names, .. } = &app.decls[kind].kind else {
            return self.own_mistake(self.f.place.span, "an error that isn't an `enum`");
        };
        let cases = self.types.cases(kind, &[].into());
        let own = self.part(error, &cases, &[1]);
        let (there, missing) = (self.block(), self.block());
        let text = self.is_there(&own, &Type::maybe(Type::Text), there, missing);
        self.begin(there);
        self.end(End::Give(vec![text[0]]));
        self.begin(missing);
        let which = self.case_of(error, &cases);
        for (case, name) in names.iter().enumerate() {
            let no = self.when_case(which, case);
            let text = match self.types.says(name) {
                Some(Says::Text(text)) => self.translated_message(text),
                Some(Says::Value(at)) => self.case_value(error, &cases, case, at)[0],
                Some(Says::Error(at)) => {
                    let inner = self.case_value(error, &cases, case, at);
                    self.message(inner, self.types.error)
                }
                None => self.text_of(""),
            };
            self.end(End::Give(vec![text]));
            self.begin(no);
        }
        self.stop("An error has no such case");
    }

    fn plain_body(&mut self, kind: Id, error: &[Slot]) {
        let app = self.app;
        let DeclKind::Enum { cases: names, .. } = &app.decls[kind].kind else {
            return self.own_mistake(self.f.place.span, "an error that isn't an `enum`");
        };
        let cases = self.types.cases(kind, &[].into());
        let which = self.case_of(error, &cases);
        for (case, name) in names.iter().enumerate() {
            let Some(Says::Error(at)) = self.types.says(name) else {
                continue;
            };
            let no = self.when_case(which, case);
            let inner = self.case_value(error, &cases, case, at);
            // A text from `fail(err, "why")` counts more than what is inside.
            let own = self.part(error, &cases, &[1]);
            let (there, missing) = (self.block(), self.block());
            let text = self.is_there(&own, &Type::maybe(Type::Text), there, missing);
            self.begin(there);
            let with = self.with_message(inner.clone(), self.types.error, text[0]);
            self.give(with);
            self.begin(missing);
            self.give(inner);
            self.begin(no);
        }
        let text = self.message(error.to_vec(), kind);
        let failed = self.failed_with(text);
        self.give(failed);
    }

    /// An error of one kind as what another one makes of it.
    pub(super) fn passed(&mut self, error: Vec<Slot>, kind: Id, to: Id, pass: Pass) -> Vec<Slot> {
        let plain = self.types.error;
        if kind == to || pass == Pass::Same {
            return error;
        }
        let error = if kind == plain {
            error
        } else {
            let id = self.function(Key::Plain(kind));
            self.call_function(id, error, &Type::named(plain, &[]))
        };
        match pass {
            Pass::Inside(case) => {
                let cases = self.types.cases(to, &[].into());
                self.case(&cases, case, vec![error])
            }
            _ => error,
        }
    }
}

/// Calls the function that is in a value of a function type: one of `cases`, which are the only ones that anything makes.
pub(crate) fn apply(types: &mut Types, at: usize, cases: &[usize]) -> Func {
    let place = Place::default();
    let number = types.number(Raw::Int);
    let test = types.number(Raw::Bool);
    let record = types.functions[at].record;
    let (inputs, result) = (
        types.functions[at].inputs.clone(),
        types.functions[at].result.clone(),
    );
    let mut slots = vec![types.number(Raw::Record(record))];
    for ty in &inputs {
        slots.extend(&*types.slots(ty));
    }
    let results = types.results(&result);
    let inputs = slots.len();
    let mut func = Func {
        place,
        owner: None,
        sites: vec![],
        inputs,
        inside: false,
        pauses: false,
        sets: false,
        tells: false,
        results: results.clone(),
        slots,
        blocks: vec![new_block(place)],
    };
    let functions = &types.functions[at];
    let which = new_slot(&mut func, number);
    push(&mut func, 0, What::Get(0), vec![which], vec![0]);
    // Halves what is left with each test.
    let mut left = vec![(0, cases)];
    while let Some((block, cases)) = left.pop() {
        match cases {
            [] => {}
            [case] => {
                let (id, places) = &functions.cases[*case];
                let mut given = vec![];
                for &at in places {
                    let slot = new_slot(&mut func, functions.shared.slots[usize::from(at)]);
                    push(&mut func, block, What::Get(at), vec![slot], vec![0]);
                    given.push(slot);
                }
                given.extend(1..inputs);
                let out: Vec<Slot> = results.iter().map(|&ty| new_slot(&mut func, ty)).collect();
                push(&mut func, block, What::Call(*id), out.clone(), given);
                func.blocks[block].end = End::Give(out);
            }
            _ => {
                let (low, high) = cases.split_at(cases.len() / 2);
                let (first, less) = (new_slot(&mut func, number), new_slot(&mut func, test));
                push(
                    &mut func,
                    block,
                    What::Int(high[0] as i64),
                    vec![first],
                    vec![],
                );
                push(
                    &mut func,
                    block,
                    What::Do(Op::LtI),
                    vec![less],
                    vec![which, first],
                );
                let yes = func.blocks.len();
                func.blocks.extend([new_block(place), new_block(place)]);
                func.blocks[block].end = End::If {
                    test: less,
                    yes,
                    no: yes + 1,
                };
                left.extend([(yes, low), (yes + 1, high)]);
            }
        }
    }
    func
}

fn new_slot(func: &mut Func, ty: u16) -> Slot {
    func.slots.push(ty);
    func.slots.len() - 1
}

fn push(func: &mut Func, block: BlockId, what: What, out: Vec<Slot>, from: Vec<Slot>) {
    func.blocks[block].steps.push(Step {
        what,
        out,
        from,
        place: Place::default(),
    });
}
