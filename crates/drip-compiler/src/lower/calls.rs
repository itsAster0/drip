//! Calls, functions as values and what they take along, and what the language does itself.

use super::values::as_nil;
use super::*;
use crate::tree::FnKind;
use drip_code::views::number_of;

/// Whether this function of the language does all it says in its body, also when it changes something or pauses.
fn is_whole(name: &str) -> bool {
    name.starts_with("language_")
        || name.starts_with("permission_")
        || [
            "timeout",
            "ends",
            "is_late",
            "exclusive",
            "still",
            "capture",
        ]
        .contains(&name)
}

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
            Target::Effect(id, at) => return self.effect_call(*id, *at, call, span),
            Target::Scope(id, what) => return self.scope_call(*id, *what, call, span),
            Target::Answer => {
                self.answer_with(call, span);
                return (vec![], Type::Nil);
            }
            Target::Calls => return (self.calls(call, span), Type::Int),
            Target::Happen(id, at) => {
                self.happen(*id, *at, call, span);
                return (vec![], Type::Nil);
            }
            Target::Follows(id, at) => return self.follows_event(*id, *at, call, span),
            Target::SimErrors(id, at) => {
                self.sim_errors(*id, *at, call);
                return (vec![], Type::Nil);
            }
            Target::SimEvent(id, at) => {
                self.sim_event(*id, *at, call);
                return (vec![], Type::Nil);
            }
            Target::Back => {
                self.back(call);
                return (vec![], Type::Nil);
            }
        };
        if self.is_language(id, "font") {
            self.note_asset(
                AssetKind::Font,
                call.inputs.first().and_then(Option::as_ref),
                span,
            );
        } else if self.is_language(id, "picture") {
            self.note_asset(
                AssetKind::Picture,
                call.inputs.first().and_then(Option::as_ref),
                span,
            );
        }
        if self.is_language(id, "svg_path")
            && let Some(Some(arg)) = call.inputs.first()
            && let Some(words) = written(arg)
        {
            return self.lower_svg_path(words);
        }
        if self.is_language(id, "joined") {
            self.used_joined = true;
        }
        if let Some((func, from, result)) = self.plain_call(call) {
            return (self.call_function(func, from, &result), result);
        }
        let decl = &self.app.decls[id];
        let function = match &decl.kind {
            DeclKind::Fn(function) => function,
            DeclKind::Screen(_) => {
                let screen = self.screen_value(id, call);
                return (vec![screen], Type::Fn([].into(), Type::Nil.into()));
            }
            _ => return not_yet(self, "This".into()),
        };
        if let Some(given) = self.screen_effect(id, call) {
            return given;
        }
        if let Some(given) = self.language_effect(id, call) {
            return given;
        }
        if let Some(given) = self.source_call(id, call) {
            return given;
        }
        if self.is_language(id, "tr") {
            return (self.tr(call, span), Type::Text);
        }
        if self.is_language(id, "scrolled") {
            // Only this call has the number, and what follows a list looks for the closest one with it.
            let path = self.types.path(self.f.code.owner);
            let number = number_of(&format!("{path} {span:?}")) & 0x7fff_ffff | 1;
            let number = vec![self.int(number)];
            let ty = self.ty(&function.result);
            return (self.call_language("scrolled_as", &[], number, &ty), ty);
        }
        if self.is_language(id, "slip") {
            return self.slip(call, span);
        }
        if self.is_language(id, "window_edges_mark") {
            self.tell("window.edges", vec![], vec![]);
            return (vec![], Type::Nil);
        }
        if let Some(moving) = self.follows_drag(id, call, span) {
            return moving;
        }
        if self.is_language(id, "event") {
            return (self.event(call, span), Type::Bool);
        }
        if self.is_language(id, "earlier") {
            // It's over when the rest of the test begins.
            return (vec![], Type::Nil);
        }
        if self.is_language(id, "older") {
            self.older(call, span);
            return (vec![], Type::Nil);
        }
        if self.is_change(id) {
            self.change(call, id);
            return (vec![], Type::Nil);
        }
        let does = function.does.pauses || function.does.changes;
        if decl.file == self.language && does && !is_whole(&decl.name) {
            return not_yet(self, format!("`{}`", decl.name));
        }

        let of: Rc<[Type]> = call.of.iter().map(|ty| self.ty(ty)).collect();
        let result = self.types.stored(&function.result.fill(id, &of));
        let mut types = self.input_types(id, &function.inputs, &of);
        // It says `T` there, but takes the key of a `T`.
        let by_key = self.is_language(id, "find")
            && matches!(types[0], Type::List(_))
            && !matches!(types[1], Type::Fn(..));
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
        let inputs = self.given(id, &function.inputs, &call.inputs, &types, &of);
        let slots = if by_key {
            let of = [of[0].clone(), types[1].clone()];
            self.call_language("find_key", &of, inputs.concat(), &result)
        } else if function.body.is_none() && function.maker.is_none() {
            self.built_in(id, &types, inputs, &result)
        } else {
            let mut from = vec![];
            if let Some(scope) = decl.scope {
                from.push(self.scope_slot(scope, call.scope.as_deref()));
            }
            from.extend(inputs.concat());
            if function.kind == FnKind::Single {
                let of = if self.app.exact.contains(&id) {
                    call.of.iter().map(|ty| self.filled(ty)).collect()
                } else {
                    of
                };
                self.single(id, &of, from, &result)
            } else if function.kind == FnKind::Worker {
                let exact_of: Rc<[Type]> = call.of.iter().map(|ty| self.filled(ty)).collect();
                let raw_result = function.result.fill(id, &exact_of);
                let of = if self.app.exact.contains(&id) {
                    exact_of
                } else {
                    of
                };
                self.worker_call(id, &of, from, &result, &raw_result)
            } else {
                let key = self.called(id, &call.of, of, span);
                let function = self.function(key);
                self.call_function(function, from, &result)
            }
        };
        (slots, result)
    }

    /// The types of the inputs of a declaration as they are stored.
    pub(super) fn input_types(&self, id: Id, inputs: &[Input], of: &Rc<[Type]>) -> Vec<Type> {
        let inputs = inputs.iter();
        inputs
            .map(|input| self.types.stored(&input.ty.fill(id, of)))
            .collect()
    }

    /// The inputs of a call, with the defaults of those that aren't given.
    pub(super) fn given(
        &mut self,
        id: Id,
        inputs: &'t [Input],
        given: &'t [Option<Expr>],
        types: &[Type],
        of: &Rc<[Type]>,
    ) -> Vec<Vec<Slot>> {
        let mut all = self.in_order(given, types);
        for (at, input) in inputs.iter().enumerate() {
            if given.get(at).is_none_or(Option::is_none) {
                let slots = match input.default.get() {
                    Some(body) => self.default(body, id, of, &types[at]),
                    None => self.zeros(&types[at]),
                };
                match all.get_mut(at) {
                    Some(input) => *input = slots,
                    None => all.push(slots),
                }
            }
        }
        all
    }

    /// A call that is only a `Call`: its function, what that takes and what it gives. Nothing for any other.
    pub(super) fn plain_call(&mut self, call: &'t Call) -> Option<(FuncId, Vec<Slot>, Type)> {
        let Target::Decl(id) = call.to else {
            return None;
        };
        let decl = &self.app.decls[id];
        let DeclKind::Fn(function) = &decl.kind else {
            return None;
        };
        let answered = self.is_answered(id);
        let there = function.body.is_some() || function.maker.is_some();
        let plain = function.kind == FnKind::Plain && there;
        let language = decl.file == self.language;
        // The language's own functions that do something, and the ones that are more than a call.
        let special = language
            && ((function.does.pauses || function.does.changes) && !is_whole(&decl.name)
                || ["find", "sum"].contains(&&*decl.name));
        if !answered && (!plain || special) {
            return None;
        }
        let of: Rc<[Type]> = call.of.iter().map(|ty| self.ty(ty)).collect();
        let result = self.types.stored(&function.result.fill(id, &of));
        let types = self.input_types(id, &function.inputs, &of);
        let mut from = vec![];
        if let Some(scope) = decl.scope {
            from.push(self.scope_slot(scope, call.scope.as_deref()));
        }
        from.extend(
            self.given(id, &function.inputs, &call.inputs, &types, &of)
                .concat(),
        );
        if answered && (function.maker.is_some() || self.app.exact.contains(&id)) {
            let what = "A test can't answer for a function that is made from a type yet";
            self.cannot(self.f.place.span, what, "answer an effect that it uses");
        }
        let key = if answered {
            Key::Asked(Asked::Decl(id, of))
        } else {
            self.called(id, &call.of, of, self.f.place.span)
        };
        Some((self.function(key), from, result))
    }

    /// The function that a call runs. `of` are the types of the call, and `stored` what is left of them while running.
    fn called(&mut self, id: Id, of: &[Type], stored: Rc<[Type]>, span: Span) -> Key {
        let DeclKind::Fn(function) = &self.app.decls[id].kind else {
            return Key::Decl(id, stored);
        };
        if function.maker.is_none() && !self.app.exact.contains(&id) {
            return Key::Decl(id, stored);
        }
        let of: Vec<Type> = of.iter().map(|ty| self.filled(ty)).collect();
        if function.maker.is_none() {
            return Key::Decl(id, of.into());
        }
        let made = (id, of);
        if let Some(&made) = self.app.made.get(&made) {
            return Key::Decl(made, [].into());
        }
        let name = &self.app.decls[id].name;
        self.cannot(span, format!("Nothing made `{name}` for this type"), "");
        Key::Decl(id, stored)
    }

    /// The field that `by` in `all.sum(by)` gives, when that is all it does.
    fn sum_of(&mut self, value: &'t Expr, item: LocalId, result: &Type) -> Option<(u16, u16)> {
        let (field, ty) = self.one_field(value, item)?;
        (*self.slots(result) == [ty]).then_some((field, ty))
    }

    /// The type of the field that is marked with `key`.
    pub(super) fn key_type(&self, ty: &Type) -> Option<Type> {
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
            ("raw" | "day_at" | "time_at", _) => slots,
            ("picture", _) => {
                let folder = self.text_of("pictures/");
                vec![self.act(Op::Join, Raw::Text, &[folder, slots[0]])]
            }
            ("log" | "span_begins" | "span_ends", _) => {
                self.tell(name.replace('_', "."), slots, vec![]);
                vec![]
            }
            ("lock_give", _) => {
                self.tell("lock.give", slots, vec![]);
                vec![]
            }
            ("date", _) => self.call_language("date_in", &[], slots, result),
            ("time_of_day", _) => self.call_language("time_of_day_in", &[], slots, result),
            ("show", _) => self.call_language("time_text", &[], slots, result),
            ("with", _) => self.call_language("time_with", &[], slots, result),
            ("language_all", _) => vec![self.languages()],
            ("language_forms", _) => vec![self.forms()],
            ("language_form", _) => vec![self.form_of(slots[0])],
            ("floor", _) => vec![self.act(Op::Floor, Raw::Int, &slots)],
            ("div", _) => vec![self.act(Op::DivI, Raw::Int, &slots)],
            ("get", Some(Type::List(of))) => self.found(Op::TryL, slots[0], slots[1], of, result),
            ("zero", _) if *result == Type::Num => vec![self.num(0.0)],
            ("zero", _) => vec![self.int(0)],
            ("split", _) => {
                let text = self.raw(Raw::Text);
                vec![self.act(Op::SplitT, Raw::List(text), &slots)]
            }
            ("in_order", Some(Type::List(of))) if let Type::Maybe(of) = &**of => {
                self.call_language("in_order_nil", &[(**of).clone()], slots, result)
            }
            ("in_order", _) => {
                let int = self.raw(Raw::Int);
                vec![self.act(Op::SortL, Raw::List(int), &slots)]
            }
            ("place_in", _) => vec![self.act(Op::FindT, Raw::Int, &slots)],
            ("slice", _) => vec![self.act(Op::CutT, Raw::Text, &slots)],
            ("read_num", _) => vec![self.act(Op::ReadN, Raw::Num, &slots)],
            ("character", _) => vec![self.act(Op::CharT, Raw::Text, &slots)],
            ("codes", _) => {
                let int = self.raw(Raw::Int);
                vec![self.act(Op::CodesT, Raw::List(int), &slots)]
            }
            ("join", _) => vec![self.act(Op::JoinL, Raw::Text, &slots)],
            ("plus" | "minus", Some(ty)) => {
                let with = if name == "plus" { Sign::Add } else { Sign::Sub };
                let (a, b) = (vec![slots[0]], vec![slots[1]]);
                self.sign(with, (a, ty), (b, ty), ty)
            }
            ("key_at", Some(Type::Map(key, _))) => {
                let raw = self.slots(key).first().copied();
                let raw = raw.unwrap_or_else(|| self.raw(Raw::Int));
                let one = self.fresh(What::Do(Op::KeyM), raw, slots);
                self.key_slots(one, key)
            }
            ("has", Some(Type::Map(_, of))) => {
                let at = self.key(&inputs[1]);
                self.truth(|lower, yes, no| {
                    lower.find(Op::TryM, slots[0], at, of, |lower| lower.jump(no));
                    lower.jump(yes);
                })
            }
            ("value_of", Some(Type::Map(_, of))) => {
                let at = self.key(&inputs[1]);
                self.find(Op::TryM, slots[0], at, of, |lower| {
                    lower.stop("A key of a map had no value");
                })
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
            ("put_in", _) => {
                let row = self.types.row(self.names["Kept"][0], &types.into());
                for (&slot, &place) in slots[1..].iter().zip(&row.fields[0].1) {
                    self.step(What::Set(place), None, vec![slots[0], slot]);
                }
                vec![]
            }
            ("copy_of", Some(Type::Named(id, of))) => {
                let row = self.types.row(*id, of);
                self.report_type();
                let mut all = vec![];
                for (ty, places) in &row.fields {
                    let types = self.slots(ty);
                    all.extend(self.fields(slots[0], places, &types));
                }
                let raw = self.raw(Raw::Record(row.record));
                let places = (0..all.len() as u16).collect();
                vec![self.fresh(What::New(places), raw, all)]
            }
            _ => {
                self.cannot(self.f.place.span, format!("`{name}` can't run yet"), "");
                self.zeros(result)
            }
        }
    }

    // Functions as values. Each knows which one it is, and what it takes along.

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
        (self.call_value_of(at, slots, result), (**result).clone())
    }

    /// A value for this function, which takes these slots along.
    /// `called` tells it apart from the others of its type, also in another version.
    pub(super) fn closure(
        &mut self,
        id: FuncId,
        ty: &Type,
        takes: Vec<Slot>,
        called: String,
    ) -> Slot {
        let at = self.types.function(ty);
        self.report_type();
        if self.types.functions[at].case(id).is_none() {
            let types: Vec<u16> = takes.iter().map(|&slot| self.f.func.slots[slot]).collect();
            let record = (!types.is_empty()).then(|| self.types.tuple(&types));
            self.report_type();
            self.types.functions[at].cases.push(types::FuncCase {
                func: id,
                takes: record,
                called,
            });
        }
        let raw = self.raw(Raw::Func(at as u16));
        self.fresh(What::Value(id), raw, takes)
    }

    pub(super) fn small(
        &mut self,
        inputs: Vec<Option<LocalId>>,
        body: &'t Block,
        ty: &Type,
    ) -> Slot {
        let (outside, takes) = self.outside(Part::Block(body));
        let id = self.reserve();
        let code = Code {
            slots: HashMap::new(),
            ..self.f.code.clone()
        };
        let of = self.f.code.of.iter();
        let mut parts: Vec<String> = of.map(|ty| self.types.means(ty, &mut vec![])).collect();
        parts.extend(outside.iter().map(|&local| {
            let local = &self.f.code.locals[local];
            let ty = self.types.means(&self.filled(&local.ty), &mut vec![]);
            format!("{}: {ty}", local.name)
        }));
        let owner = self.types.path(self.f.code.owner);
        let number = self.smalls.entry(self.f.code.owner).or_default();
        *number += 1;
        let called = format!("{owner} {number}({})", parts.join(", "));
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
        self.closure(id, ty, takes, called)
    }

    /// A function with a name as a value.
    pub(super) fn function_value(&mut self, id: Id, ty: &Type, span: Span) -> Slot {
        let want = self.ty(ty);
        let at = self.types.function(&want);
        let raw = Raw::Func(at as u16);
        self.report_type();
        let decl = &self.app.decls[id];
        let DeclKind::Fn(function) = &decl.kind else {
            self.cannot(
                span,
                "A view can't be used as a value yet",
                "write a small function that draws it",
            );
            let raw = self.raw(raw);
            return self.zero(raw);
        };
        let special = ["check", "event"]
            .iter()
            .any(|name| self.is_language(id, name));
        let special = special || function.maker.is_some() || self.app.exact.contains(&id);
        let plain = function.kind == FnKind::Plain && !special && !self.is_change(id);
        let of = self.types_of(id, &want).filter(|_| plain);
        let Some(of) = of else {
            self.cannot(
                span,
                format!("`{}` can't be used as a value here yet", decl.name),
                "write a small function that calls it",
            );
            let raw = self.raw(raw);
            return self.zero(raw);
        };
        let mut takes = vec![];
        if let Some(scope) = decl.scope {
            takes.push(self.scope_slot(scope, None));
        }
        let parts: Vec<String> = of
            .iter()
            .map(|ty| self.types.means(ty, &mut vec![]))
            .collect();
        let called = format!("{}<{}>", self.types.path(id), parts.join(", "));
        let function = self.function(if self.is_answered(id) {
            Key::Asked(Asked::Decl(id, of))
        } else {
            Key::Decl(id, of)
        });
        self.closure(function, &want, takes, called)
    }

    /// Which types the `T`s of a function are when it's used as a value of this type.
    pub(super) fn types_of(&self, id: Id, want: &Type) -> Option<Rc<[Type]>> {
        let DeclKind::Fn(function) = &self.app.decls[id].kind else {
            return None;
        };
        let inputs: Vec<Type> = function.inputs.iter().map(|it| it.ty.clone()).collect();
        let own = Type::Fn(inputs.into(), function.result.clone().into());
        let mut of = vec![Type::Never; function.generics.len()];
        learn(&self.types, id, &own, want, &mut of);
        (self.types.stored(&own.fill(id, &of)) == *want).then(|| of.into())
    }

    // Checks.

    pub(super) fn check(&mut self, good: &'t Test, span: Span) {
        let decl = self.f.test.map(|decl| &self.app.decls[decl].kind);
        if self.app.sim && matches!(decl, Some(DeclKind::Test(_))) {
            // It's worked out, but its answer changes nothing.
            let done = self.block();
            self.test_of(good, done, done);
            return self.begin(done);
        }
        let place = std::mem::replace(&mut self.f.place.span, span);
        if self.f.test.is_some() {
            self.check_half(Half {
                test: good,
                want: true,
                span,
                was: false,
            });
        } else {
            let (yes, no) = (self.block(), self.block());
            self.test_of(good, yes, no);
            self.begin(no);
            self.stop("A `check` was false");
            self.begin(yes);
        }
        self.f.place.span = place;
    }

    /// Goes on only when this is right. Of `a && b` each half is a check of its own. Of `a || b` the test needs one, so when it ends there it
    /// tells of all of them.
    fn check_half(&mut self, half: Half<'t>) {
        let half = half.plain();
        if let Some(halves) = half.halves(true) {
            halves.into_iter().for_each(|half| self.check_half(half));
            return;
        }
        let mut left = vec![half];
        let (mut failed, mut shown) = (vec![], vec![]);
        let yes = self.block();
        while let Some(half) = left.pop() {
            let half = half.plain();
            if let Some([first, second]) = half.halves(false) {
                left.extend([second, first]);
                continue;
            }
            let no = self.block();
            let more = self.half(&half, yes, no, &mut shown);
            self.begin(no);
            failed.push(more);
        }
        self.failed_test(CheckKind::Halves(failed), &shown);
        self.begin(yes);
    }

    /// Goes on with one of two blocks, and adds what a report shows of this half.
    fn half(
        &mut self,
        half: &Half<'t>,
        yes: BlockId,
        no: BlockId,
        shown: &mut Vec<Slot>,
    ) -> Failed {
        let (good, bad) = if half.want { (yes, no) } else { (no, yes) };
        let mut of = Of::Nothing;
        match &half.test.kind {
            TestKind::Is(
                value @ Expr {
                    kind: ExprKind::Sign(with, left, right),
                    ..
                },
            ) if with.compares() => {
                let (l, r) = (self.ty(&left.ty), self.ty(&right.ty));
                let both = self.operands(&[(left, &l), (right, &r)]);
                let (l, r) = (as_nil(left, l), as_nil(right, r));
                let same = self.sign(
                    *with,
                    (both[0].clone(), &l),
                    (both[1].clone(), &r),
                    &Type::Bool,
                );
                self.end(End::If {
                    test: same[0],
                    yes: good,
                    no: bad,
                });
                // One side being private makes the answer private, and then neither is shown.
                let private = super::views::is_private(self.app, self.f.place.file, value);
                let types = [left, right].map(|side| {
                    let ty = self.filled(&side.ty);
                    if private { Type::private(ty) } else { ty }
                });
                for (ty, slots) in types.iter().zip(both) {
                    if !matches!(ty, Type::Private(_)) {
                        shown.extend(slots);
                    }
                }
                of = Of::Sides(types.map(|ty| (ty, vec![])));
            }
            TestKind::Is(Expr {
                kind:
                    ExprKind::Call(Call {
                        to: Target::Decl(id),
                        inputs,
                        ..
                    }),
                ..
            }) if (self.is_language(*id, "shows") || self.is_language(*id, "visible"))
                && matches!(inputs[..], [Some(_)]) =>
            {
                let what = inputs[0].as_ref().expect("it was just there");
                let what = self.expr_as(what, &Type::Text);
                shown.extend(&what);
                let effect = if self.is_language(*id, "visible") {
                    "screen.visible"
                } else {
                    "screen.shows"
                };
                let test = self.ask(effect.into(), what, &Type::Bool)[0];
                self.end(End::If {
                    test,
                    yes: good,
                    no: bad,
                });
                of = Of::Shows(0);
            }
            _ => self.test_of(half.test, good, bad),
        }
        Failed {
            place: Place {
                span: half.span,
                ..self.f.place
            },
            was: half.was,
            of,
        }
    }

    /// `fail(why, message)`
    pub(super) fn fail(
        &mut self,
        why: &'t Expr,
        pass: Pass,
        message: Option<&'t Expr>,
        span: Span,
    ) {
        if self.f.sure
            && let ExprKind::Text(pieces) = &why.kind
            && let [Piece::Text(text)] = &pieces[..]
        {
            self.f.place.span = span;
            return self.stop(text.clone());
        }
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

    /// Lowers a compile-time `svg_path("...")` directly into its `[PathStep]` list, so an app
    /// with only written-out SVG paths ships no runtime parser.
    fn lower_svg_path(&mut self, words: &str) -> (Vec<Slot>, Type) {
        let path_step = self.names["PathStep"][0];
        let step_ty = Type::named(path_step, &[]);
        let list_ty = Type::List(Rc::new(step_ty));
        let types = self.slots(&list_ty);
        let list = self.fresh(What::Do(Op::NewL), types[0], vec![]);
        let Ok(steps) = crate::svg_path::parse(words) else {
            return (vec![list], list_ty);
        };
        let cases = self.types.cases(path_step, &[].into());
        self.report_type();
        for step in steps {
            let (case, values) = match step {
                crate::svg_path::Step::Move(x, y) => {
                    (0, vec![vec![self.num(x)], vec![self.num(y)]])
                }
                crate::svg_path::Step::Line(x, y) => {
                    (1, vec![vec![self.num(x)], vec![self.num(y)]])
                }
                crate::svg_path::Step::Curve(x1, y1, x2, y2, x, y) => (
                    2,
                    vec![
                        vec![self.num(x1)],
                        vec![self.num(y1)],
                        vec![self.num(x2)],
                        vec![self.num(y2)],
                        vec![self.num(x)],
                        vec![self.num(y)],
                    ],
                ),
                crate::svg_path::Step::Close => (3, vec![]),
            };
            let slots = self.case(&cases, case, values);
            let item = self.one_slot(slots);
            self.step(What::Change(Op::Push), Some(list), vec![list, item]);
        }
        (vec![list], list_ty)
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

/// A part of what a `check` got.
struct Half<'t> {
    test: &'t Test,
    /// What it has to be.
    want: bool,
    /// What a message shows, and what that was when the test failed. A `!` in front belongs to it.
    span: Span,
    was: bool,
}

impl<'t> Half<'t> {
    fn of(test: &'t Test, want: bool) -> Self {
        Half {
            test,
            want,
            span: test.span,
            was: !want,
        }
    }

    /// Without each `!` in front. The message still has it when there are no halves behind it.
    fn plain(mut self) -> Self {
        while let TestKind::Not(of) = &self.test.kind {
            self.test = of;
            self.want = !self.want;
        }
        self
    }

    /// The two halves of an `&&` or `||`, when all of them have to be right, or when one of them is enough.
    fn halves(&self, all: bool) -> Option<[Half<'t>; 2]> {
        let (left, right, and) = match &self.test.kind {
            TestKind::And(left, right) => (left, right, true),
            TestKind::Or(left, right) => (left, right, false),
            _ => return None,
        };
        ((and == self.want) == all).then(|| [left, right].map(|side| Half::of(side, self.want)))
    }
}
