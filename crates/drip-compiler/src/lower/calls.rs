//! Calls, functions as values and what they take along, and what the language does itself.

use super::*;
use crate::check::walk::{Part, each_expr};
use crate::tree::{Binary, FnKind};

impl<'t> Lower<'t> {
    /// Whether this is the function of the language with this name.
    pub(super) fn is_language(&self, id: Id, name: &str) -> bool {
        let decl = &self.app.decls[id];
        decl.file == self.language && decl.name == name
    }

    /// Whether this changes the list or map that it gets.
    pub(super) fn is_change(&self, id: Id) -> bool {
        ["push", "insert", "remove", "clear"]
            .iter()
            .any(|name| self.is_language(id, name))
    }

    /// Calls a function without `pub` in the file of the language.
    pub(super) fn call_language(
        &mut self,
        name: &str,
        of: &[Type],
        slots: Vec<Slot>,
        result: &Type,
    ) -> Vec<Slot> {
        let id = self.names[name][0];
        let function = self.function(Key::Decl(id, of.into()));
        self.call_function(function, slots, result)
    }

    /// The inputs that are given, in the order of the source, but each at the place of its input.
    pub(super) fn in_order(
        &mut self,
        inputs: &'t [Option<Expr>],
        types: &[Type],
    ) -> Vec<Vec<Slot>> {
        let mut order: Vec<usize> = (0..inputs.len())
            .filter(|&at| inputs[at].is_some())
            .collect();
        order.sort_by_key(|&at| inputs[at].as_ref().map(|value| value.span.start));
        let values: Vec<_> = order
            .iter()
            .filter_map(|&at| Some((inputs[at].as_ref()?, &types[at])))
            .collect();
        let mut all = vec![vec![]; inputs.len()];
        for (at, slots) in order.iter().zip(self.operands(&values)) {
            all[*at] = slots;
        }
        all
    }

    /// Gives the result, and the type that the function says it has.
    pub(super) fn call(&mut self, call: &'t Call, span: Span) -> (Vec<Slot>, Type) {
        let not_yet = |lower: &mut Self, what: String| {
            lower.cannot(span, format!("{what} can't run yet"), "");
            (vec![], Type::Never)
        };
        let id = match &call.to {
            Target::Decl(id) => *id,
            Target::Value(value) => return self.call_value(value, call),
            Target::Effect(id, at) => {
                let DeclKind::Effect { calls, .. } = &self.app.decls[*id].kind else {
                    return not_yet(self, "Effects".into());
                };
                let name = format!("`{}.{}`", self.app.decls[*id].name, calls[*at].name);
                return not_yet(self, format!("Effects such as {name}"));
            }
            Target::Scope(..) => return not_yet(self, "Scopes".into()),
            Target::Answer => return not_yet(self, "`answer`".into()),
            Target::Calls => return not_yet(self, "`calls`".into()),
            Target::Back => return not_yet(self, "Screens".into()),
        };
        let decl = &self.app.decls[id];
        let DeclKind::Fn(function) = &decl.kind else {
            return not_yet(self, "Screens and views".into());
        };
        if call.scope.is_some() {
            return not_yet(self, "Scopes".into());
        }
        match function.kind {
            FnKind::Plain => {}
            FnKind::Single => return not_yet(self, "A `single fn`".into()),
            FnKind::Word => return not_yet(self, "A `word fn`".into()),
        }
        if self.is_language(id, "check") {
            if let Some(Some(good)) = call.inputs.first() {
                self.check(good, span);
            }
            return (vec![], Type::Nil);
        }
        if self.is_change(id) {
            self.change(call, id);
            return (vec![], Type::Nil);
        }
        if decl.file == self.language && (function.does.pauses || function.does.changes) {
            return not_yet(self, format!("`{}`", decl.name));
        }

        let of: Rc<[Type]> = call.of.iter().map(|ty| self.ty(ty)).collect();
        let result = self.types.stored(&function.result.fill(id, &of));
        let mut types: Vec<Type> = function
            .inputs
            .iter()
            .map(|input| self.types.stored(&input.ty.fill(id, &of)))
            .collect();
        // It says `T` there, but takes the key of a `T`.
        let by_key = self.is_language(id, "find") && !matches!(types[1], Type::Fn(..));
        if by_key && let Some(Some(key)) = call.inputs.get(1) {
            types[1] = self.key_type(&types[1]).unwrap_or_else(|| self.ty(&key.ty));
        }
        if self.is_language(id, "sum")
            && let [Some(all), Some(by)] = &*call.inputs
            && let ExprKind::Small { inputs, body } = &by.kind
            && let ([Some(item)], [], Some(value)) = (&**inputs, &*body.statements, &body.value)
            && let Some((field, ty)) = self.sum_of(value, *item, &result)
        {
            let all = self.expr_as(all, &types[0])[0];
            return (vec![self.fresh(What::Sum(field), ty, vec![all])], result);
        }
        let mut inputs = self.in_order(&call.inputs, &types);
        for (at, input) in function.inputs.iter().enumerate() {
            if call.inputs.get(at).is_none_or(Option::is_none) {
                let slots = match input.default.get() {
                    Some(body) => self.default(body, id, &of, &types[at]),
                    None => self.zeros(&types[at]),
                };
                match inputs.get_mut(at) {
                    Some(input) => *input = slots,
                    None => inputs.push(slots),
                }
            }
        }
        let slots = if by_key {
            let of = [of[0].clone(), types[1].clone()];
            self.call_language("find_key", &of, inputs.concat(), &result)
        } else if function.body.is_none() {
            self.built_in(id, &types, inputs, &result)
        } else {
            let function = self.function(Key::Decl(id, of));
            self.call_function(function, inputs.concat(), &result)
        };
        (slots, result)
    }

    /// The field that `by` in `all.sum(by)` gives, when that is all it does.
    fn sum_of(&mut self, value: &'t Expr, item: LocalId, result: &Type) -> Option<(u16, u16)> {
        let (field, ty) = self.one_field(value, item)?;
        (*self.slots(result) == [ty]).then_some((field, ty))
    }

    /// The type of the field that is marked with `key`.
    fn key_type(&self, ty: &Type) -> Option<Type> {
        let Type::Named(id, of) = ty else {
            return None;
        };
        match &self.app.decls[*id].kind {
            DeclKind::Record {
                fields,
                key: Some(at),
                ..
            } => Some(self.types.stored(&fields[*at].ty.fill(*id, of))),
            _ => None,
        }
    }

    /// What a function with an empty body does.
    pub(super) fn built_in(
        &mut self,
        decl: Id,
        types: &[Type],
        inputs: Vec<Vec<Slot>>,
        result: &Type,
    ) -> Vec<Slot> {
        let slots = inputs.concat();
        let name = &*self.app.decls[decl].name;
        match (name, types.first()) {
            ("floor", _) => vec![self.act(Op::Floor, Raw::Int, &slots)],
            ("div", _) => vec![self.act(Op::DivI, Raw::Int, &slots)],
            ("get", Some(Type::List(of))) => self.found(Op::TryL, slots[0], slots[1], of, result),
            ("zero", _) if *result == Type::Num => vec![self.num(0.0)],
            ("zero", _) => vec![self.int(0)],
            ("split", _) => {
                let text = self.raw(Raw::Text);
                vec![self.act(Op::SplitT, Raw::List(text), &slots)]
            }
            ("join", _) => vec![self.act(Op::JoinL, Raw::Text, &slots)],
            ("plus" | "minus", Some(ty)) => {
                let with = if name == "plus" {
                    Binary::Add
                } else {
                    Binary::Sub
                };
                let (a, b) = (vec![slots[0]], vec![slots[1]]);
                self.sign(with, (a, ty), (b, ty), ty)
            }
            ("key_at", Some(Type::Map(key, _))) => {
                let raw = self.slots(key).first().copied();
                let raw = raw.unwrap_or_else(|| self.raw(Raw::Int));
                let one = self.fresh(What::Do(Op::KeyM), raw, slots);
                self.key_slots(one, key)
            }
            ("key_of", Some(Type::Named(id, of))) => {
                let row = self.types.row(*id, of);
                self.report_type();
                let DeclKind::Record { key: Some(at), .. } = self.app.decls[*id].kind else {
                    self.own_mistake(
                        self.f.place.span,
                        "`find` in a list of things without a key",
                    );
                    return self.zeros(result);
                };
                let (ty, fields) = &row.fields[at];
                let types = self.slots(ty);
                self.fields(slots[0], fields, &types)
            }
            _ => {
                self.cannot(self.f.place.span, format!("`{name}` can't run yet"), "");
                self.zeros(result)
            }
        }
    }

    // Functions as values. Each is a record: which one it is, and what it takes along.

    fn call_value(&mut self, value: &'t Expr, call: &'t Call) -> (Vec<Slot>, Type) {
        let ty = self.ty(&value.ty);
        let Type::Fn(inputs, result) = &ty else {
            self.expr(value);
            return (vec![], Type::Never);
        };
        let of = self.expr(value);
        let of = if call.inputs.iter().flatten().any(|input| self.sets(input)) {
            self.fixed(of)
        } else {
            of
        };
        let mut slots = of;
        slots.extend(self.in_order(&call.inputs, inputs).concat());
        let at = self.types.function(&ty);
        self.report_type();
        let apply = self.function(Key::Apply(at));
        (self.call_function(apply, slots, result), (**result).clone())
    }

    /// A value for this function, which takes these slots along.
    fn closure(&mut self, id: FuncId, ty: &Type, takes: Vec<Slot>) -> Slot {
        let at = self.types.function(ty);
        self.report_type();
        let types: Vec<u16> = takes.iter().map(|&slot| self.f.func.slots[slot]).collect();
        let functions = &mut self.types.functions[at];
        let places = functions.shared.place(&types, &mut vec![0]);
        let known = functions
            .cases
            .iter()
            .position(|(function, _)| *function == id);
        let number = known.unwrap_or_else(|| {
            functions.cases.push((id, places.clone()));
            functions.cases.len() - 1
        });
        let record = functions.record;
        let mut fields = vec![0];
        fields.extend(places);
        let mut slots = vec![self.int(number as i64)];
        slots.extend(takes);
        let raw = self.raw(Raw::Record(record));
        self.fresh(What::New(fields), raw, slots)
    }

    pub(super) fn small(
        &mut self,
        inputs: &'t [Option<LocalId>],
        body: &'t Block,
        ty: &Type,
    ) -> Slot {
        let mut outside = vec![];
        each_expr(Part::Block(body), &mut |value| {
            if let ExprKind::Local(local) = value.kind
                && self.f.code.slots.contains_key(&local)
                && !outside.contains(&local)
            {
                outside.push(local);
            }
        });
        let takes = outside
            .iter()
            .flat_map(|local| self.f.code.slots[local].clone())
            .collect();
        let id = self.reserve();
        self.uses[self.f.id].push(id);
        let code = Code {
            slots: HashMap::new(),
            ..self.f.code.clone()
        };
        self.jobs.push_back((
            id,
            Job::Small {
                inputs,
                body,
                ty: ty.clone(),
                code,
                outside,
            },
        ));
        self.closure(id, ty, takes)
    }

    /// A function with a name as a value.
    pub(super) fn function_value(&mut self, id: Id, ty: &Type, span: Span) -> Slot {
        let want = self.ty(ty);
        let at = self.types.function(&want);
        let raw = Raw::Record(self.types.functions[at].record);
        self.report_type();
        let decl = &self.app.decls[id];
        let DeclKind::Fn(function) = &decl.kind else {
            self.cannot(span, "Screens and views can't run yet", "");
            let raw = self.raw(raw);
            return self.zero(raw);
        };
        let plain =
            function.kind == FnKind::Plain && !self.is_language(id, "check") && !self.is_change(id);
        let inputs: Vec<Type> = function.inputs.iter().map(|it| it.ty.clone()).collect();
        let own = Type::Fn(inputs.into(), function.result.clone().into());
        let mut of = vec![Type::Never; function.generics.len()];
        learn(&self.types, id, &own, &want, &mut of);
        if !plain || self.types.stored(&own.fill(id, &of)) != want {
            self.cannot(
                span,
                format!("`{}` can't be used as a value here yet", decl.name),
                "write a small function that calls it",
            );
            let raw = self.raw(raw);
            return self.zero(raw);
        }
        let function = self.function(Key::Decl(id, of.into()));
        self.closure(function, &want, vec![])
    }

    // Checks.

    fn check(&mut self, good: &'t Expr, span: Span) {
        let place = std::mem::replace(&mut self.f.place.span, span);
        let (yes, no) = (self.block(), self.block());
        let compares = |with: Binary| {
            matches!(
                with,
                Binary::Equal
                    | Binary::NotEqual
                    | Binary::Less
                    | Binary::LessEqual
                    | Binary::More
                    | Binary::MoreEqual
            )
        };
        match &good.kind {
            ExprKind::Binary(with, left, right) if self.f.test.is_some() && compares(*with) => {
                let (l, r) = (self.ty(&left.ty), self.ty(&right.ty));
                let both = self.operands(&[(left, &l), (right, &r)]);
                let same = self.sign(
                    *with,
                    (both[0].clone(), &l),
                    (both[1].clone(), &r),
                    &Type::Bool,
                );
                self.end(End::If {
                    test: same[0],
                    yes,
                    no,
                });
                self.begin(no);
                // One side being private makes the answer private, and then neither is shown.
                let private = matches!(good.ty, Type::Private(_));
                let types = [left, right].map(|side| {
                    let ty = self.filled(&side.ty);
                    if private { Type::private(ty) } else { ty }
                });
                let mut shown = vec![];
                for (ty, slots) in types.iter().zip(both) {
                    if !matches!(ty, Type::Private(_)) {
                        shown.extend(slots);
                    }
                }
                self.failed_test(CheckKind::Sides(types.map(|ty| (ty, vec![]))), &shown);
            }
            _ => {
                self.test_of(good, yes, no);
                self.begin(no);
                if self.f.test.is_some() {
                    self.failed_test(CheckKind::False, &[]);
                } else {
                    self.stop("A `check` was false");
                }
            }
        }
        self.begin(yes);
        self.f.place.span = place;
    }

    /// `fail(why, message)`
    pub(super) fn fail(
        &mut self,
        why: &'t Expr,
        pass: Pass,
        message: Option<&'t Expr>,
        span: Span,
    ) {
        let ty = self.ty(&why.ty);
        let mut values = vec![(why, &ty)];
        values.extend(message.map(|message| (message, &Type::Text)));
        let mut values = self.operands(&values);
        let message = message.and_then(|_| values.pop()).map(|slots| slots[0]);
        let why = values.pop().expect("there is always a reason");
        let (error, kind) = match ty {
            Type::Named(kind, _) => (why, kind),
            // A text is the message of a plain one.
            Type::Text => (self.failed_with(why[0]), self.types.error),
            _ => return,
        };
        self.fail_with(error, kind, pass, message, span);
    }

    /// `.Failed(message)`
    pub(super) fn failed_with(&mut self, message: Slot) -> Vec<Slot> {
        let error = self.types.error;
        let cases = self.types.cases(error, &[].into());
        let failed = cases.values.iter().position(|values| !values.is_empty());
        self.case(
            &cases,
            failed.expect("`Error` has `Failed`"),
            vec![vec![message]],
        )
    }
}

/// Finds out which types the `T`s of a declaration are.
fn learn(types: &Types, id: Id, own: &Type, want: &Type, of: &mut [Type]) {
    match (types.core(own), want) {
        (Type::Generic(owner, at), _) if *owner == id => {
            if of[*at] == Type::Never {
                of[*at] = want.clone();
            }
        }
        (Type::List(a), Type::List(b))
        | (Type::Maybe(a), Type::Maybe(b))
        | (Type::OrError(a, _), Type::OrError(b, _)) => learn(types, id, a, b, of),
        (Type::Map(a, b), Type::Map(c, d)) => {
            learn(types, id, a, c, of);
            learn(types, id, b, d, of);
        }
        (Type::Fn(a, b), Type::Fn(c, d)) => {
            for (a, c) in a.iter().zip(c.iter()) {
                learn(types, id, a, c, of);
            }
            learn(types, id, b, d, of);
        }
        (Type::Named(_, a), Type::Named(_, b)) => {
            for (a, b) in a.iter().zip(b.iter()) {
                learn(types, id, a, b, of);
            }
        }
        _ => {}
    }
}
