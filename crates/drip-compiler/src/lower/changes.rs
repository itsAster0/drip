//! `x = 1`, `x += 1` and what changes a list or a map.

use super::*;
use crate::tree::Binary;

/// Something that can be set, after what says where it is was worked out.
enum Spot {
    Var(Vec<Slot>),
    /// A state, and its scope.
    State(Hidden, Option<Slot>),
    Field {
        record: Slot,
        fields: Vec<u16>,
    },
    /// The item at a place of a list or for a key of a map, which is at a spot too.
    Item {
        of: Box<Spot>,
        at: Slot,
        map: bool,
    },
}

impl<'t> Lower<'t> {
    /// `later`: something is worked out before the spot is set.
    fn spot(&mut self, to: &'t Expr, later: bool) -> Option<Spot> {
        let keep = |lower: &mut Self, slots: Vec<Slot>| {
            if later { lower.fixed(slots) } else { slots }
        };
        Some(match &to.kind {
            ExprKind::Local(local) if let Some(state) = self.local_state(*local) => {
                Spot::State(state, self.f.code.scope.map(|(_, slot)| slot))
            }
            ExprKind::Local(local) if let Some((record, fields)) = self.saved_record(*local) => {
                Spot::Field { record, fields }
            }
            ExprKind::Local(local) => Spot::Var(self.f.code.slots.get(local)?.clone()),
            ExprKind::Field(of, field) => {
                let ty = self.ty(&of.ty);
                let Type::Named(id, types) = &ty else {
                    return None;
                };
                if self.names["Source"].contains(id) {
                    let (state, scope) = self.source_spot(of)?;
                    return Some(Spot::State(state, scope));
                }
                let slots = self.expr(of);
                let record = *keep(self, slots).first()?;
                let row = self.types.row(*id, types);
                Spot::Field {
                    record,
                    fields: row.fields.get(*field)?.1.clone(),
                }
            }
            ExprKind::Index(of, at) => {
                let ty = self.ty(&of.ty);
                let of = self.spot(of, later || self.sets(at))?;
                let (at, map) = match &ty {
                    Type::Map(key, _) => {
                        let slots = self.expr_as(at, key);
                        (self.key(&slots), true)
                    }
                    _ => (self.expr_as(at, &Type::Int)[0], false),
                };
                Spot::Item {
                    of: Box::new(of),
                    at: keep(self, vec![at])[0],
                    map,
                }
            }
            ExprKind::Decl(id, scope) => {
                let (state, scope) = self.state_spot(*id, scope.as_deref())?;
                Spot::State(state, scope)
            }
            _ => {
                self.own_mistake(to.span, "this can't be set");
                return None;
            }
        })
    }

    /// What is there now.
    fn at_spot(&mut self, spot: &Spot, ty: &Type) -> Vec<Slot> {
        match spot {
            Spot::Var(slots) => slots.clone(),
            Spot::State(state, scope) => self.state_in(state, *scope),
            Spot::Field { record, fields } => {
                let types = self.slots(ty);
                self.fields(*record, fields, &types)
            }
            Spot::Item { of, at, map } => {
                let raw = self.holder(*at, *map, ty);
                let list = self.whole(of, raw);
                if *map {
                    return self.find(Op::TryM, list, *at, ty, |lower| {
                        lower.stop("There is nothing at this key to change. Give it a value with `=` first");
                    });
                }
                let raw = self.item(ty);
                let one = self.fresh(What::Do(Op::GetL), raw, vec![list, *at]);
                self.all_slots(one, ty)
            }
        }
    }

    /// Changes the list or map at a spot, and puts it back where that isn't one of our own slots.
    fn change_at(&mut self, spot: &Spot, raw: u16, change: &mut dyn FnMut(&mut Self, Slot)) {
        match spot {
            Spot::Var(slots) => change(self, slots[0]),
            Spot::State(state, scope) => {
                let one = self.state_in(state, *scope)[0];
                change(self, one);
                self.write_state(state, *scope, vec![one]);
            }
            Spot::Field { record, fields } => {
                let one = self.fresh(What::Get(fields[0]), raw, vec![*record]);
                change(self, one);
                self.step(What::Set(fields[0]), None, vec![*record, one]);
            }
            Spot::Item { of, at, .. } => {
                let outer = self.raw(Raw::List(raw));
                self.change_at(of, outer, &mut |lower, list| {
                    let one = lower.fresh(What::Do(Op::GetL), raw, vec![list, *at]);
                    change(lower, one);
                    lower.step(What::Change(Op::SetL), Some(list), vec![list, *at, one]);
                });
            }
        }
    }

    /// The type of a list or a map with items of this type.
    fn holder(&mut self, at: Slot, map: bool, ty: &Type) -> u16 {
        let item = self.item(ty);
        let key = self.f.func.slots[at];
        self.raw(if map {
            Raw::Map(key, item)
        } else {
            Raw::List(item)
        })
    }

    fn put(&mut self, spot: &Spot, ty: &Type, slots: Vec<Slot>) {
        match spot {
            Spot::Var(to) => self.copy_all(&slots, to),
            Spot::State(state, scope) => self.write_state(state, *scope, slots),
            Spot::Field { record, fields } => {
                for (slot, at) in slots.into_iter().zip(fields) {
                    self.step(What::Set(*at), None, vec![*record, slot]);
                }
            }
            Spot::Item { of, at, map } => {
                let item = self.one_slot(slots);
                let op = if *map { Op::SetM } else { Op::SetL };
                let raw = self.holder(*at, *map, ty);
                self.change_at(of, raw, &mut |lower, list| {
                    lower.step(What::Change(op), Some(list), vec![list, *at, item]);
                });
            }
        }
    }

    pub(super) fn set(
        &mut self,
        to: &'t Expr,
        with: Option<Binary>,
        value: &'t Expr,
        handler: Option<&'t Handler>,
    ) {
        let ty = self.ty(&to.ty);
        let later = self.sets(value);
        let Some(spot) = self.spot(to, later) else {
            // It has its error already, and so may the value.
            self.expr(value);
            return;
        };
        let slots = match (with, handler) {
            (Some(with), _) => {
                // What is there is read last, so that nothing is lost that others changed while the value was worked out.
                let right = self.ty(&value.ty);
                let slots = self.expr(value);
                let slots = if slots.is_empty() {
                    self.zeros(&ty)
                } else {
                    slots
                };
                if self.added(&spot, with, &ty, &slots) {
                    return;
                }
                let before = self.at_spot(&spot, &ty);
                self.sign(with, (before, &ty), (slots, &right), &ty)
            }
            (None, Some(handler)) => {
                let (slots, got) = self.handled(value, handler);
                self.adapt(slots, &got, &ty)
            }
            (None, None) => self.expr_as(value, &ty),
        };
        self.put(&spot, &ty, slots);
    }

    /// `+=` or `-=` of a number that others can see. One instruction does it, so that `else undo` can take back just that.
    fn added(&mut self, spot: &Spot, with: Binary, ty: &Type, by: &[Slot]) -> bool {
        let less = with == Binary::Sub;
        let numbers = [self.raw(Raw::Int), self.raw(Raw::Num)];
        let is_number = matches!(*self.slots(ty), [raw] if numbers.contains(&raw));
        if !is_number || !less && with != Binary::Add {
            return false;
        }
        match spot {
            Spot::State(state, scope) => self.add_state(state, *scope, by[0], less),
            Spot::Field { record, fields } => {
                let at = fields[0];
                self.step(What::AddField { at, less }, None, vec![*record, by[0]]);
            }
            _ => return false,
        }
        true
    }

    /// `push`, `insert`, `remove` and `clear`.
    pub(super) fn change(&mut self, call: &'t Call, id: Id) {
        let mut inputs = call.inputs.iter().flatten();
        let Some(of) = inputs.next() else {
            return self.own_mistake(self.f.place.span, "a change of nothing");
        };
        let ty = self.ty(&of.ty);
        let types: Vec<Type> = match &ty {
            Type::List(of) => match &*self.app.decls[id].name {
                "push" => vec![(**of).clone()],
                _ => vec![Type::Int, (**of).clone()],
            },
            Type::Map(key, _) => vec![(**key).clone()],
            _ => return self.own_mistake(of.span, "a change of something without items"),
        };
        let rest = &call.inputs[1..];
        let later = rest.iter().flatten().any(|input| self.sets(input));
        let Some(spot) = self.spot(of, later) else {
            return;
        };
        let given = self.in_order(rest, &types);
        let raw = self.slots(&ty)[0];
        let name = &*self.app.decls[id].name;
        match (name, &ty) {
            ("push", _) => {
                let item = self.one_slot(given.concat());
                self.change_at(&spot, raw, &mut |lower, list| {
                    lower.step(What::Change(Op::Push), Some(list), vec![list, item]);
                });
            }
            ("remove", _) => {
                let (op, at) = match &ty {
                    Type::Map(..) => (Op::RemoveM, self.key(&given[0])),
                    _ => (Op::RemoveL, given[0][0]),
                };
                self.change_at(&spot, raw, &mut |lower, list| {
                    lower.step(What::Change(op), Some(list), vec![list, at]);
                });
            }
            ("insert", _) => {
                let mut given = given.into_iter();
                let at = given.next().expect("it says where")[0];
                let item = self.one_slot(given.next().unwrap_or_default());
                self.change_at(&spot, raw, &mut |lower, list| {
                    lower.step(What::Change(Op::Insert), Some(list), vec![list, at, item]);
                });
            }
            _ => {
                let empty = self.zero(raw);
                self.put_whole(&spot, raw, empty);
            }
        }
    }

    /// The list or map at a spot, with this type of the module.
    fn whole(&mut self, spot: &Spot, raw: u16) -> Slot {
        match spot {
            Spot::Var(slots) => slots[0],
            Spot::State(state, scope) => self.state_in(state, *scope)[0],
            Spot::Field { record, fields } => self.fresh(What::Get(fields[0]), raw, vec![*record]),
            Spot::Item { of, at, .. } => {
                let outer = self.raw(Raw::List(raw));
                let list = self.whole(of, outer);
                self.fresh(What::Do(Op::GetL), raw, vec![list, *at])
            }
        }
    }

    fn put_whole(&mut self, spot: &Spot, raw: u16, new: Slot) {
        match spot {
            Spot::Var(slots) => self.copy(new, slots[0]),
            Spot::State(state, scope) => self.write_state(state, *scope, vec![new]),
            Spot::Field { record, fields } => {
                self.step(What::Set(fields[0]), None, vec![*record, new]);
            }
            Spot::Item { of, at, .. } => {
                let outer = self.raw(Raw::List(raw));
                self.change_at(of, outer, &mut |lower, list| {
                    lower.step(What::Change(Op::SetL), Some(list), vec![list, *at, new]);
                });
            }
        }
    }
}
