//! Values: constants, signs, texts, records and what one type becomes as another.

use super::blocks::is_nil;
use super::*;
use crate::check::walk::{Part, in_block, in_expr};
use crate::tree::{Binary, Unary};
use drip_code::border::Value;

impl<'t> Lower<'t> {
    pub(super) fn own_mistake(&mut self, span: Span, what: &str) {
        self.error(
            OWN_MISTAKE,
            span,
            format!("The compiler made a mistake here: {what}"),
            "please report this, with the code",
        );
    }

    /// Works out a value, and gives the slots of its type.
    pub(super) fn expr(&mut self, value: &'t Expr) -> Vec<Slot> {
        if let Some((_, slots)) = self.f.given.iter().find(|it| std::ptr::eq(it.0, value)) {
            return slots.clone();
        }
        let outer = std::mem::replace(&mut self.f.place.span, value.span);
        let slots = match self.kept(value) {
            Some(slots) => slots,
            None => self.value(value),
        };
        self.f.place.span = outer;
        slots
    }

    pub(super) fn expr_as(&mut self, value: &'t Expr, want: &Type) -> Vec<Slot> {
        let slots = self.expr(value);
        let ty = self.ty(&value.ty);
        self.adapt(slots, &ty, want)
    }

    /// Several values, from left to right. A later one can't change what an earlier one gave.
    pub(super) fn operands(&mut self, values: &[(&'t Expr, &Type)]) -> Vec<Vec<Slot>> {
        let mut all = vec![];
        for (at, (value, want)) in values.iter().enumerate() {
            let slots = self.expr_as(value, want);
            let changes = slots.iter().any(|slot| self.f.changing.contains(slot))
                && values[at + 1..].iter().any(|(later, _)| self.sets(later));
            all.push(if changes { self.fixed(slots) } else { slots });
        }
        all
    }

    /// The same slots, but none that something can change later.
    pub(super) fn fixed(&mut self, slots: Vec<Slot>) -> Vec<Slot> {
        slots
            .into_iter()
            .map(|slot| {
                if self.f.changing.contains(&slot) {
                    let ty = self.f.func.slots[slot];
                    self.fresh(What::Copy, ty, vec![slot])
                } else {
                    slot
                }
            })
            .collect()
    }

    /// Whether working out this value can set a `var`: only a statement in a branch or a call such as `push` does.
    pub(super) fn sets(&self, value: &'t Expr) -> bool {
        if matches!(value.kind, ExprKind::Small { .. }) {
            return false;
        }
        if let ExprKind::Call(Call {
            to: Target::Decl(id),
            ..
        }) = &value.kind
            && self.is_change(*id)
        {
            return true;
        }
        let mut found = false;
        in_expr(value, &mut |part| {
            found = found
                || match part {
                    Part::Expr(value) => self.sets(value),
                    Part::Block(block) => {
                        let mut inside = !block.statements.is_empty();
                        in_block(block, &mut |part| {
                            if let Part::Expr(value) = part {
                                inside = inside || self.sets(value);
                            }
                        });
                        inside
                    }
                };
        });
        found
    }

    /// The value as one of the type `to`. The checker wrote most of these steps down, but not all.
    pub(super) fn adapt(&mut self, slots: Vec<Slot>, from: &Type, to: &Type) -> Vec<Slot> {
        if from == to {
            return slots;
        }
        match (from, to) {
            (_, Type::Nil | Type::Never) => vec![],
            // It never gets here, or it is `nil`.
            (Type::Never, _) | (Type::Nil, Type::Maybe(_)) => self.zeros(to),
            (Type::Int, Type::Num) => vec![self.act(Op::ToNum, Raw::Num, &slots)],
            (Type::OrError(of, kind), Type::OrError(want, other)) if kind == other => {
                let (failed, mut all, value) = self.parts(slots, *kind);
                all.insert(0, failed);
                all.extend(self.adapt(value, of, want));
                all
            }
            (_, Type::OrError(of, kind)) => {
                let mut all = vec![self.bool(false)];
                all.extend(self.zeros(&Type::named(*kind, &[])));
                all.extend(self.adapt(slots, from, of));
                all
            }
            (Type::Maybe(of), Type::Maybe(want)) if **of == Type::Int && **want == Type::Num => {
                vec![slots[0], self.act(Op::ToNum, Raw::Num, &slots[1..])]
            }
            (from, Type::Maybe(of)) if !matches!(from, Type::Maybe(_)) => {
                let slots = self.adapt(slots, from, of);
                self.some(slots, to)
            }
            _ => {
                if self.slots(from) == self.slots(to) {
                    return slots;
                }
                self.own_mistake(self.f.place.span, "a value has another type than its place");
                self.zeros(to)
            }
        }
    }

    /// A value as the `T?` of the type `ty`.
    pub(super) fn some(&mut self, slots: Vec<Slot>, ty: &Type) -> Vec<Slot> {
        let types = self.slots(ty);
        if matches!(self.types.raw[usize::from(types[0])], Raw::Opt(_)) {
            return vec![self.fresh(What::Do(Op::Some), types[0], slots)];
        }
        let mut all = vec![self.bool(true)];
        all.extend(slots);
        all
    }

    /// A value that a choice makes. `make` sets it in each branch and ends in the block that it gets.
    pub(super) fn joined(
        &mut self,
        ty: &Type,
        make: impl FnOnce(&mut Self, &[Slot], BlockId),
    ) -> Vec<Slot> {
        let slots = self.new_slots(ty);
        let done = self.block();
        make(self, &slots, done);
        self.begin(done);
        slots
    }

    pub(super) fn value(&mut self, value: &'t Expr) -> Vec<Slot> {
        let ty = self.ty(&value.ty);
        match &value.kind {
            ExprKind::Wrong => {
                self.cannot(
                    value.span,
                    "A `fail` inside of a larger value can't run yet",
                    "put it into an `if` of its own",
                );
                self.zeros(&ty)
            }
            ExprKind::Nil => self.zeros(&ty),
            ExprKind::Bool(value) => vec![self.bool(*value)],
            ExprKind::Int(value) | ExprKind::Duration(value) => vec![self.int(*value)],
            ExprKind::Num(value) => vec![self.num(*value)],
            ExprKind::Color(value) => vec![self.int(i64::from(*value))],
            ExprKind::Text(pieces) => vec![self.text(pieces)],
            ExprKind::Local(local) if let Some(state) = self.local_state(*local) => {
                self.read_state(&state, None)
            }
            ExprKind::Local(local) if let Some((record, fields)) = self.saved_record(*local) => {
                let types = self.slots(&ty);
                self.fields(record, &fields, &types)
            }
            ExprKind::Local(local) if self.f.code.sources.contains_key(local) => {
                self.later("A source as a value", value.span, &ty)
            }
            ExprKind::Local(local) => match self.f.code.slots.get(local) {
                Some(slots) => slots.clone(),
                None if matches!(&value.ty, Type::Named(id, _) if self.is_language(*id, "Drag")) => {
                    self.cannot(
                        value.span,
                        "What a finger does isn't known while drawing",
                        "write `move: drag.x` or `drag.follow([0: 1, 100: 0])` in a look",
                    );
                    self.zeros(&ty)
                }
                None => {
                    // Something that can't run yet should have set it, and that has its own error.
                    if !self.errors.contains_key(&self.f.id) {
                        self.own_mistake(value.span, "a name without a value");
                    }
                    self.zeros(&ty)
                }
            },
            ExprKind::Decl(id, scope) => self.decl(*id, scope.as_deref(), value.span, &ty),
            ExprKind::Fn(target) => match target {
                Target::Decl(id) => vec![self.function_value(*id, &value.ty, value.span)],
                Target::Value(value) => self.expr(value),
                // `Permission.state(Camera.scan)`. A test shows it as it's written.
                Target::Effect(id, at) if ty == Type::Text => {
                    let phone = self.app.asks_user.get(&(*id, *at)).cloned();
                    let text = if self.test {
                        crate::native::shown_part(self.app, *id, *at)
                    } else {
                        phone.unwrap_or_default()
                    };
                    vec![self.text_of(&text)]
                }
                _ => {
                    self.cannot(value.span, "This can't be used as a value yet", "");
                    self.zeros(&ty)
                }
            },
            ExprKind::Field(of, field) => self.field(of, *field),
            ExprKind::Raw(of) | ExprKind::New(of) => self.expr(of),
            ExprKind::Message(of) => {
                let Type::Named(kind, _) = self.ty(&of.ty) else {
                    return vec![self.text_of("")];
                };
                let slots = self.expr(of);
                vec![self.message(slots, kind)]
            }
            ExprKind::Index(of, at) => self.index(of, at, &ty),
            ExprKind::Call(call) if value.ty == Type::View => {
                self.draws(call, value.span);
                vec![]
            }
            ExprKind::Call(call) => {
                let (slots, given) = self.call(call, value.span);
                self.adapt(slots, &given, &ty)
            }
            ExprKind::Record { of, from, fields } => {
                if self.is_language(*of, "Font")
                    && let Some((_, family)) = fields.iter().find(|(at, _)| *at == 0)
                {
                    self.note_asset(AssetKind::Font, Some(family), value.span);
                }
                self.record(&ty, from.as_deref(), fields)
            }
            ExprKind::Case { case, values } => {
                let Type::Named(id, of) = &ty else {
                    return self.zeros(&ty);
                };
                let cases = self.types.cases(*id, of);
                self.report_type();
                let of: Vec<_> = values
                    .iter()
                    .zip(cases.values[*case].iter().map(|(ty, _)| ty))
                    .collect();
                let values = self.operands(&of);
                self.case(&cases, *case, values)
            }
            ExprKind::List(values) => {
                let types = self.slots(&ty);
                let list = self.fresh(What::Do(Op::NewL), types[0], vec![]);
                let Type::List(of) = &ty else {
                    return vec![list];
                };
                for value in values {
                    let slots = self.expr_as(value, of);
                    let item = self.one_slot(slots);
                    self.step(What::Change(Op::Push), Some(list), vec![list, item]);
                }
                vec![list]
            }
            ExprKind::Map(entries) => {
                let types = self.slots(&ty);
                let map = self.fresh(What::Do(Op::NewM), types[0], vec![]);
                let Type::Map(key, of) = &ty else {
                    return vec![map];
                };
                for (name, value) in entries {
                    let both = self.operands(&[(name, key), (value, of)]);
                    let [name, value] = <[_; 2]>::try_from(both).expect("two went in");
                    let item = self.one_slot(value);
                    let name = self.key(&name);
                    self.step(What::Change(Op::SetM), Some(map), vec![map, name, item]);
                }
                vec![map]
            }
            ExprKind::Unary(Unary::Not, of) => {
                let slots = self.expr_as(of, &Type::Bool);
                vec![self.act(Op::Not, Raw::Bool, &slots)]
            }
            ExprKind::Unary(Unary::Minus, of) => {
                let slots = self.expr_as(of, &ty);
                if ty == Type::Num {
                    let zero = self.num(-0.0);
                    vec![self.act(Op::SubN, Raw::Num, &[zero, slots[0]])]
                } else {
                    let zero = self.int(0);
                    vec![self.act(Op::SubI, Raw::Int, &[zero, slots[0]])]
                }
            }
            ExprKind::Binary(with, left, right) => self.binary(value, *with, left, right, &ty),
            ExprKind::Small { inputs, body } => vec![self.small(inputs.to_vec(), body, &ty)],
            ExprKind::If {
                branches,
                otherwise,
            } => self.joined(&ty, |lower, slots, done| {
                lower.if_(branches, otherwise.as_ref(), Some((slots, &ty)));
                lower.jump(done);
            }),
            ExprKind::Match { value, arms } => self.joined(&ty, |lower, slots, done| {
                lower.arms(value, arms, &mut |lower, body| {
                    lower.branch_body(body, Some((slots, &ty)));
                    lower.jump(done);
                });
            }),
            ExprKind::Fail { why, pass, message } => {
                self.fail(why, *pass, message.as_deref(), value.span);
                vec![]
            }
            ExprKind::ToNum(of) | ExprKind::Some(of) => self.expr_as(of, &ty),
            ExprKind::Open(of) => {
                let from = self.ty(&of.ty);
                let slots = self.expr(of);
                let (there, missing) = (self.block(), self.block());
                let inner = self.is_there(&slots, &from, there, missing);
                self.begin(missing);
                self.stop("A value that was there is `nil`");
                self.begin(there);
                self.inside(slots, &from, &ty, inner)
            }
            ExprKind::Source { .. } => self.later("A source as a value", value.span, &ty),
            ExprKind::LocalSource { .. } => self.later("Sources in a view", value.span, &ty),
            ExprKind::Has(effect, part) => vec![self.bool(self.has(*effect, *part))],
            ExprKind::HasAsset(kind, name) => vec![self.bool(self.has_asset(*kind, name))],
            ExprKind::HasCap(name) => vec![self.bool(self.has_cap(name))],
            ExprKind::Look(part, name) => vec![self.look_name(*part, name)],
            ExprKind::ThemeValue(group, name) => self.theme_value(group, name, &ty),
            ExprKind::Current(id) => self.current(*id),
            ExprKind::ScopeInput(id, at, scope) => {
                self.scope_input(*id, *at, scope.as_deref(), &ty)
            }
            ExprKind::Shader(shader) => self.lower_shader(shader, &ty),
        }
    }

    /// Something that a later step of the plan brings.
    pub(super) fn later(&mut self, what: &str, span: Span, ty: &Type) -> Vec<Slot> {
        self.cannot(span, format!("{what} can't run yet"), "");
        self.zeros(ty)
    }

    /// A `let` outside of functions, or a state.
    fn decl(&mut self, id: Id, scope: Option<&'t Expr>, span: Span, ty: &Type) -> Vec<Slot> {
        let decl = &self.app.decls[id];
        if matches!(decl.kind, DeclKind::State { .. } | DeclKind::Word(_)) {
            return self.read_state(&Hidden::Own(id), scope);
        }
        if matches!(decl.kind, DeclKind::Theme { .. }) {
            let path = self.types.path(id);
            return vec![self.text_of(&path)];
        }
        let DeclKind::Let(value) = &decl.kind else {
            return self.later("This", span, ty);
        };
        if let (true, Some(literal)) = (
            value.body.block.statements.is_empty(),
            &value.body.block.value,
        ) && match &literal.kind {
            ExprKind::Text(pieces) => pieces.iter().all(|it| matches!(it, Piece::Text(_))),
            kind => matches!(
                kind,
                ExprKind::Int(_)
                    | ExprKind::Num(_)
                    | ExprKind::Bool(_)
                    | ExprKind::Duration(_)
                    | ExprKind::Color(_)
            ),
        } {
            // The literal's span belongs to its declaration, even in a generated caller.
            let caller = std::mem::replace(&mut self.f.place.file, decl.file);
            let slots = self.expr_as(literal, ty);
            self.f.place.file = caller;
            return slots;
        }
        self.lets.insert(id);
        if let Some(plain) = self.app.lets.get(&id).and_then(|it| it.plain.as_ref()) {
            return plain.iter().map(|value| self.constant(value)).collect();
        }
        if self.slots(ty).is_empty() {
            let function = self.function(Key::Let(id));
            return self.call_function(function, vec![], ty);
        }
        self.read_state(&Hidden::Own(id), None)
    }

    fn constant(&mut self, value: &Value) -> Slot {
        let (what, raw) = match value {
            Value::Int(value) => (What::Int(*value), Raw::Int),
            Value::Num(value) => (What::Num(*value), Raw::Num),
            Value::Bool(value) => (What::Bool(*value), Raw::Bool),
            Value::Text(value) => (What::Text((&**value).into()), Raw::Text),
            _ => unreachable!("only plain values are kept"),
        };
        let raw = self.raw(raw);
        self.fresh(what, raw, vec![])
    }

    /// Whether a value of this type is a few slots without a list, a record or a function.
    pub(super) fn is_plain(&mut self, ty: &Type) -> bool {
        let ty = self.types.stored(ty);
        let slots = self.slots(&ty);
        let plain = |at: &u16| {
            matches!(
                self.types.raw[usize::from(*at)],
                Raw::Int | Raw::Num | Raw::Bool | Raw::Text
            )
        };
        (1..=MOST_RESULTS).contains(&slots.len())
            && slots.iter().all(plain)
            && !self.holds_function(&ty, &mut vec![])
    }

    /// A function is a number too, but another module has another one for it.
    fn holds_function(&self, ty: &Type, seen: &mut Vec<Type>) -> bool {
        if seen.contains(ty) {
            return false;
        }
        seen.push(ty.clone());
        match ty {
            Type::Fn(..) => true,
            Type::Maybe(of) | Type::OrError(of, _) => self.holds_function(of, seen),
            Type::Named(id, types) => match &self.app.decls[*id].kind {
                DeclKind::Enum { cases, .. } => {
                    cases.iter().flat_map(|case| &case.values).any(|(_, ty)| {
                        self.holds_function(&self.types.stored(&ty.fill(*id, types)), seen)
                    })
                }
                _ => false,
            },
            _ => false,
        }
    }

    fn text(&mut self, pieces: &'t [Piece]) -> Slot {
        let mut values = self.shown_values(pieces).into_iter();
        let mut all = None;
        for piece in pieces {
            let next = match piece {
                Piece::Text(text) if text.is_empty() => continue,
                Piece::Text(text) => self.text_of(text),
                Piece::Value(_) => values.next().expect("one for each value").1,
            };
            all = Some(match all {
                Some(before) => self.act(Op::Join, Raw::Text, &[before, next]),
                None => next,
            });
        }
        match all {
            Some(all) => all,
            None => self.text_of(""),
        }
    }

    /// The first slot of each value in a text, and the value as a text.
    pub(super) fn shown_values(&mut self, pieces: &'t [Piece]) -> Vec<(Slot, Slot)> {
        let values: Vec<&Expr> = pieces
            .iter()
            .filter_map(|piece| match piece {
                Piece::Value(value) => Some(value),
                Piece::Text(_) => None,
            })
            .collect();
        // For `n.show()` the value is still `n`, which can say how many there are.
        let shows: Vec<Option<(Id, &Expr)>> = values.iter().map(|it| self.shows_int(it)).collect();
        let values: Vec<&Expr> = values
            .iter()
            .zip(&shows)
            .map(|(value, of)| of.map_or(*value, |it| it.1))
            .collect();
        let types: Vec<Type> = values.iter().map(|value| self.ty(&value.ty)).collect();
        let given: Vec<_> = values.iter().copied().zip(&types).collect();
        let given = self.operands(&given).into_iter().zip(values).zip(shows);
        given
            .map(|((slots, value), of)| {
                let text = match of {
                    Some((show, _)) => {
                        let show = self.function(Key::Decl(show, [].into()));
                        self.call_function(show, slots.clone(), &Type::Text)[0]
                    }
                    None => self.shown(&slots, value),
                };
                (slots.first().copied().unwrap_or(text), text)
            })
            .collect()
    }

    /// The function and the number of a `n.show()`.
    fn shows_int(&self, value: &'t Expr) -> Option<(Id, &'t Expr)> {
        let (id, n) = crate::check::shows_int(value)?;
        self.is_language(id, "show").then_some((id, n))
    }

    /// A value inside of a text.
    fn shown(&mut self, slots: &[Slot], value: &Expr) -> Slot {
        let ty = self.filled(&value.ty);
        match (self.types.core(&ty), slots) {
            (Type::Text, [slot]) => *slot,
            (Type::Int, [slot]) => self.act(Op::IntT, Raw::Text, &[*slot]),
            (Type::Num, [slot]) => self.act(Op::NumT, Raw::Text, &[*slot]),
            (ty @ (Type::Duration | Type::Time | Type::Date), _) => {
                let how = match ty {
                    Type::Duration => "duration_text",
                    Type::Time => "time_plain",
                    _ => "date_plain",
                };
                self.call_language(how, &[], slots.to_vec(), &Type::Text)[0]
            }
            (Type::Bool, [slot]) => self.joined(&Type::Text, |lower, out, done| {
                let (yes, no) = (lower.block(), lower.block());
                lower.end(End::If {
                    test: *slot,
                    yes,
                    no,
                });
                for (block, text) in [(yes, "true"), (no, "false")] {
                    lower.begin(block);
                    let text = lower.text_of(text);
                    lower.copy(text, out[0]);
                    lower.jump(done);
                }
            })[0],
            (Type::Never, _) => self.text_of(""),
            _ => {
                self.cannot(value.span, "This in a text can't run yet", "");
                self.text_of("")
            }
        }
    }

    fn field(&mut self, of: &'t Expr, field: usize) -> Vec<Slot> {
        let ty = self.ty(&of.ty);
        if matches!(&ty, Type::Named(id, _) if self.names["Source"].contains(id)) {
            return self.source_field(of, field).unwrap_or_default();
        }
        let slots = self.expr(of);
        let op = match &ty {
            Type::List(_) => Op::LenL,
            Type::Map(..) => Op::LenM,
            Type::Text => Op::LenT,
            Type::Num => return self.call_language("whole", &[], slots, &Type::Bool),
            Type::Named(id, types)
                if matches!(self.app.decls[*id].kind, DeclKind::Record { .. }) =>
            {
                let row = self.types.row(*id, types);
                self.report_type();
                let (ty, fields) = &row.fields[field];
                let types = self.slots(ty);
                return self.fields(slots[0], fields, &types);
            }
            Type::Never => return vec![],
            _ => {
                self.own_mistake(of.span, "a field of something without fields");
                return vec![];
            }
        };
        vec![self.act(op, Raw::Int, &slots)]
    }

    fn index(&mut self, of: &'t Expr, at: &'t Expr, want: &Type) -> Vec<Slot> {
        let ty = self.ty(&of.ty);
        match &ty {
            Type::List(item) => {
                let both = self.operands(&[(of, &ty), (at, &Type::Int)]);
                let raw = self.item(item);
                let one = self.fresh(What::Do(Op::GetL), raw, vec![both[0][0], both[1][0]]);
                self.all_slots(one, item)
            }
            Type::Map(key, item) => {
                let both = self.operands(&[(of, &ty), (at, key)]);
                let name = self.key(&both[1]);
                self.found(Op::TryM, both[0][0], name, item, want)
            }
            _ => {
                self.own_mistake(of.span, "a place in something without items");
                self.zeros(want)
            }
        }
    }

    /// An item that may be missing, as a `T?`.
    pub(super) fn found(
        &mut self,
        op: Op,
        of: Slot,
        at: Slot,
        item: &Type,
        want: &Type,
    ) -> Vec<Slot> {
        self.joined(want, |lower, out, done| {
            let slots = lower.find(op, of, at, item, |lower| {
                let nothing = lower.zeros(want);
                lower.copy_all(&nothing, out);
                lower.jump(done);
            });
            let slots = lower.adapt(slots, item, want);
            lower.copy_all(&slots, out);
            lower.jump(done);
        })
    }

    fn record(
        &mut self,
        ty: &Type,
        from: Option<&'t Expr>,
        given: &'t [(usize, Expr)],
    ) -> Vec<Slot> {
        let Type::Named(id, of) = ty else {
            return self.zeros(ty);
        };
        let row = self.types.row(*id, of);
        self.report_type();
        let DeclKind::Record { fields: inputs, .. } = &self.app.decls[*id].kind else {
            self.own_mistake(self.f.place.span, "a record of something without fields");
            return self.zeros(ty);
        };
        let from = from.map(|from| self.expr(from)[0]);
        let mut order: Vec<_> = given.iter().collect();
        order.sort_by_key(|(_, value)| value.span.start);
        let values: Vec<_> = order
            .iter()
            .map(|(at, value)| (value, &row.fields[*at].0))
            .collect();
        let values = self.operands(&values);
        let mut all: Vec<Option<Vec<Slot>>> = vec![None; row.fields.len()];
        for ((at, _), slots) in order.iter().zip(values) {
            all[*at] = Some(slots);
        }
        let mut slots = vec![];
        for (at, one) in all.into_iter().enumerate() {
            let (ty, places) = &row.fields[at];
            slots.extend(match (one, from, inputs[at].default.get()) {
                (Some(slots), ..) => slots,
                (None, Some(from), _) => {
                    let types = self.slots(ty);
                    self.fields(from, places, &types)
                }
                (None, None, Some(body)) => self.default(body, *id, of, ty),
                // A field that can be `nil` can be left out.
                (None, None, None) => self.zeros(ty),
            });
        }
        let raw = self.raw(Raw::Record(row.record));
        let fields = (0..slots.len() as u16).collect();
        vec![self.fresh(What::New(fields), raw, slots)]
    }

    /// The default of an input or a field, which knows only the names outside of functions.
    pub(super) fn default(
        &mut self,
        body: &'t Body,
        owner: Id,
        of: &Rc<[Type]>,
        want: &Type,
    ) -> Vec<Slot> {
        let Some(value) = &body.block.value else {
            return self.zeros(want);
        };
        let code = Code {
            file: self.app.decls[owner].file,
            owner,
            of: of.clone(),
            locals: &body.locals,
            slots: HashMap::new(),
            sources: HashMap::new(),
            scope: self.f.code.scope,
        };
        let place = self.f.place;
        self.f.place.file = code.file;
        let code = std::mem::replace(&mut self.f.code, code);
        let slots = self.expr_as(value, want);
        self.f.code = code;
        self.f.place = place;
        slots
    }

    // Signs.

    fn binary(
        &mut self,
        whole: &'t Expr,
        with: Binary,
        left: &'t Expr,
        right: &'t Expr,
        ty: &Type,
    ) -> Vec<Slot> {
        match with {
            Binary::And | Binary::Or => self.truth(|lower, yes, no| lower.test_of(whole, yes, no)),
            Binary::Equal | Binary::NotEqual if is_nil(left) || is_nil(right) => {
                self.truth(|lower, yes, no| lower.test_of(whole, yes, no))
            }
            Binary::OrElse => {
                let from = self.ty(&left.ty);
                self.joined(ty, |lower, out, done| {
                    let slots = lower.expr(left);
                    let (there, missing) = (lower.block(), lower.block());
                    let inner = lower.is_there(&slots, &from, there, missing);
                    lower.begin(there);
                    let slots = lower.inside(slots, &from, ty, inner);
                    lower.copy_all(&slots, out);
                    lower.jump(done);
                    lower.begin(missing);
                    let slots = lower.expr_as(right, ty);
                    lower.copy_all(&slots, out);
                    lower.jump(done);
                })
            }
            _ => {
                let (l, r) = (self.ty(&left.ty), self.ty(&right.ty));
                let both = self.operands(&[(left, &l), (right, &r)]);
                let [a, b] = <[_; 2]>::try_from(both).expect("two went in");
                self.sign(with, (a, &l), (b, &r), ty)
            }
        }
    }

    /// The `bool` for which of two blocks a test goes to.
    fn truth(&mut self, test: impl FnOnce(&mut Self, BlockId, BlockId)) -> Vec<Slot> {
        self.joined(&Type::Bool, |lower, out, done| {
            let (yes, no) = (lower.block(), lower.block());
            test(lower, yes, no);
            for (block, value) in [(yes, true), (no, false)] {
                lower.begin(block);
                let value = lower.bool(value);
                lower.copy(value, out[0]);
                lower.jump(done);
            }
        })
    }

    /// What a sign gives for two values that are worked out already.
    pub(super) fn sign(
        &mut self,
        with: Binary,
        (left, l): (Vec<Slot>, &Type),
        (right, r): (Vec<Slot>, &Type),
        ty: &Type,
    ) -> Vec<Slot> {
        if matches!(with, Binary::Equal | Binary::NotEqual) {
            let same = self.same(&left, l, &right, r);
            return vec![if with == Binary::Equal {
                same
            } else {
                self.act(Op::Not, Raw::Bool, &[same])
            }];
        }
        let ([a], [b]) = (&*left, &*right) else {
            // One of them never gives a value.
            return self.zeros(ty);
        };
        let (a, b) = (*a, *b);
        if let Some((less, first, second)) = match with {
            Binary::Less => Some((true, a, b)),
            Binary::LessEqual => Some((false, a, b)),
            Binary::More => Some((true, b, a)),
            Binary::MoreEqual => Some((false, b, a)),
            _ => None,
        } {
            let op = match (l, less) {
                (Type::Text, true) => Op::LtT,
                (Type::Text, false) => {
                    let after = self.act(Op::LtT, Raw::Bool, &[second, first]);
                    return vec![self.act(Op::Not, Raw::Bool, &[after])];
                }
                (Type::Num, true) => Op::LtN,
                (Type::Num, false) => Op::LeN,
                (_, true) => Op::LtI,
                (_, false) => Op::LeI,
            };
            return vec![self.act(op, Raw::Bool, &[first, second])];
        }
        let op = match (with, l, r) {
            (Binary::Range, ..) => return self.call_language("range", &[], vec![a, b], ty),
            (Binary::Rem, Type::Num, _) => Op::RemN,
            (Binary::Add, Type::Num, Type::Num) => Op::AddN,
            (Binary::Sub, Type::Num, Type::Num) => Op::SubN,
            (Binary::Mul, Type::Num, Type::Num) => Op::MulN,
            (Binary::Div, Type::Num, Type::Num) => Op::DivN,
            (Binary::Add, ..) => Op::AddI,
            (Binary::Sub, ..) => Op::SubI,
            (Binary::Rem, ..) => Op::RemI,
            (Binary::Mul, Type::Int, Type::Int) => Op::MulI,
            // A `duration` by a number, or by another one.
            (Binary::Mul | Binary::Div, ..) => {
                let (a, b) = (
                    self.adapt(left, l, &Type::Num)[0],
                    self.adapt(right, r, &Type::Num)[0],
                );
                let op = if with == Binary::Mul {
                    Op::MulN
                } else {
                    Op::DivN
                };
                let number = self.act(op, Raw::Num, &[a, b]);
                if *ty == Type::Num {
                    return vec![number];
                }
                return self.call_language("round", &[], vec![number], &Type::Int);
            }
            _ => {
                self.own_mistake(self.f.place.span, "a sign that isn't one for numbers");
                return self.zeros(ty);
            }
        };
        let raw = if *ty == Type::Num { Raw::Num } else { Raw::Int };
        vec![self.act(op, raw, &[a, b])]
    }

    /// `==`
    pub(super) fn same(&mut self, left: &[Slot], l: &Type, right: &[Slot], r: &Type) -> Slot {
        if (*l == Type::Nil) != (*r == Type::Nil) {
            let (of, ty) = if *l == Type::Nil {
                (right, r)
            } else {
                (left, l)
            };
            return self.truth(|lower, yes, no| {
                lower.is_there(of, ty, no, yes);
            })[0];
        }
        let op = match l {
            Type::Nil | Type::Never => return self.bool(true),
            Type::Int | Type::Bool => Op::EqI,
            Type::Num => Op::EqN,
            Type::Text => Op::EqT,
            Type::List(of) => {
                let slots = [left, right].concat();
                return self.call_language("same_list", &[(**of).clone()], slots, &Type::Bool)[0];
            }
            Type::Map(key, of) => {
                let (slots, of) = ([left, right].concat(), [(**key).clone(), (**of).clone()]);
                return self.call_language("same_map", &of, slots, &Type::Bool)[0];
            }
            Type::Named(id, of) => match &self.app.decls[*id].kind {
                DeclKind::Enum { cases, .. } => {
                    if cases.iter().any(|case| !case.values.is_empty()) {
                        return self.same_function(l, left, right);
                    }
                    let cases = self.types.cases(*id, of);
                    let (a, b) = (self.case_of(left, &cases), self.case_of(right, &cases));
                    return self.act(Op::EqI, Raw::Bool, &[a, b]);
                }
                _ if self.types.is_image(*id) => Op::EqT,
                DeclKind::Scope { .. } | DeclKind::Handle(_) => Op::EqI,
                DeclKind::Record { is_value: true, .. } => {
                    return self.same_function(l, left, right);
                }
                _ => Op::EqR,
            },
            _ => return self.same_function(l, left, right),
        };
        self.act(op, Raw::Bool, &[left[0], right[0]])
    }

    fn same_function(&mut self, ty: &Type, left: &[Slot], right: &[Slot]) -> Slot {
        let id = self.function(Key::Same(ty.clone()));
        self.call_function(id, [left, right].concat(), &Type::Bool)[0]
    }

    // The cases of an `enum`.

    /// The slots of an `enum` out of the record that may hold them.
    pub(super) fn opened(&mut self, slots: &[Slot], cases: &types::Cases) -> Vec<Slot> {
        if cases.record.is_none() {
            return slots.to_vec();
        }
        let all: Vec<u16> = (0..cases.slots.len() as u16).collect();
        self.fields(slots[0], &all, &cases.slots)
    }

    fn closed(&mut self, slots: Vec<Slot>, cases: &types::Cases) -> Vec<Slot> {
        let Some(record) = cases.record else {
            return slots;
        };
        let ty = self.raw(Raw::Record(record));
        let all = (0..slots.len() as u16).collect();
        vec![self.fresh(What::New(all), ty, slots)]
    }

    /// Which case it is.
    pub(super) fn case_of(&mut self, slots: &[Slot], cases: &types::Cases) -> Slot {
        self.part(slots, cases, &[0])[0]
    }

    /// One of the values of a case.
    pub(super) fn case_value(
        &mut self,
        slots: &[Slot],
        cases: &types::Cases,
        case: usize,
        at: usize,
    ) -> Vec<Slot> {
        self.part(slots, cases, &cases.values[case][at].1)
    }

    pub(super) fn part(
        &mut self,
        slots: &[Slot],
        cases: &types::Cases,
        places: &[u16],
    ) -> Vec<Slot> {
        if cases.record.is_none() {
            return places.iter().map(|&at| slots[usize::from(at)]).collect();
        }
        let types: Vec<u16> = places
            .iter()
            .map(|&at| cases.slots[usize::from(at)])
            .collect();
        self.fields(slots[0], places, &types)
    }

    /// An `enum` with this case and these values.
    pub(super) fn case(
        &mut self,
        cases: &types::Cases,
        case: usize,
        values: Vec<Vec<Slot>>,
    ) -> Vec<Slot> {
        let number = self.int(case as i64);
        let mut slots: Vec<Slot> = cases.slots.iter().map(|&ty| self.zero(ty)).collect();
        slots[0] = number;
        for (value, (_, places)) in values.iter().zip(&cases.values[case]) {
            for (slot, at) in value.iter().zip(places) {
                slots[usize::from(*at)] = *slot;
            }
        }
        self.closed(slots, cases)
    }

    /// The error with another text for its message.
    pub(super) fn with_message(&mut self, slots: Vec<Slot>, kind: Id, message: Slot) -> Vec<Slot> {
        let cases = self.types.cases(kind, &[].into());
        let mut slots = self.opened(&slots, &cases);
        slots[1] = self.fresh(What::Do(Op::Some), cases.slots[1], vec![message]);
        self.closed(slots, &cases)
    }

    /// The slot that a map takes for this key.
    pub(super) fn key(&mut self, slots: &[Slot]) -> Slot {
        match slots {
            [first, ..] => *first,
            [] => self.int(0),
        }
    }

    pub(super) fn key_slots(&mut self, slot: Slot, key: &Type) -> Vec<Slot> {
        let mut slots = self.zeros(key);
        if let Some(first) = slots.first_mut() {
            *first = slot;
        }
        slots
    }
}
