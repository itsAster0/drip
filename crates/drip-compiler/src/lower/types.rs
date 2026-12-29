//! Which slots a type takes, as the table in the spec says.
//!
//! A `T?` that isn't one reference and an `enum` with values take several slots. A list, a map and the result of a function hold
//! only one value, so there these go into a record that nobody sees.

use crate::growth;
use crate::ir::FuncId;
use crate::typed::*;
use drip_code::Type as Raw;
use std::collections::{HashMap, HashSet};
use std::iter::successors;
use std::rc::Rc;

/// An `enum` with more slots than this is kept in a record. So a `T?` of one still fits into the 8 results of a function.
const WIDEST: usize = 7;
/// So many types can be inside each other before an `enum` is kept in a record.
const DEEPEST: usize = 32;

type Key = (Id, Rc<[Type]>);

/// Where the fields of a record are.
pub struct Row {
    pub record: u16,
    /// The type of each field, and its fields in the module.
    pub fields: Vec<(Type, Vec<u16>)>,
}

/// Slots that several cases share, because only one case is there at a time.
#[derive(Default, Clone)]
pub struct Shared {
    pub slots: Vec<u16>,
}

impl Shared {
    /// Places for these types, apart from each other. `used` has the ones that are taken.
    pub fn place(&mut self, types: &[u16], used: &mut Vec<u16>) -> Vec<u16> {
        let mut places = vec![];
        for ty in types {
            let free = (0..self.slots.len())
                .find(|&at| self.slots[at] == *ty && !used.contains(&(at as u16)));
            let at = free.unwrap_or_else(|| {
                self.slots.push(*ty);
                self.slots.len() - 1
            });
            used.push(at as u16);
            places.push(at as u16);
        }
        places
    }
}

/// How an `enum` is kept: first which case, then the text that `fail(err, "why")` gave it if it can be an error, then values.
pub struct Cases {
    pub slots: Vec<u16>,
    /// The record that holds the slots, when they aren't on their own.
    pub record: Option<u16>,
    /// For each case its values: their types and slots.
    pub values: Vec<Vec<(Type, Vec<u16>)>>,
}

/// Every small function of one type, and every other one that is used as a value.
pub struct Functions {
    pub inputs: Vec<Type>,
    pub result: Type,
    pub cases: Vec<FuncCase>,
    /// What the type is called, and the types of the inputs and results in the module. There after `finish`.
    pub name: String,
    pub takes: Vec<u16>,
    pub gives: Vec<u16>,
}

pub struct FuncCase {
    pub func: FuncId,
    /// The record with what it uses from outside, when there is something. These are its first inputs.
    pub takes: Option<u16>,
    /// What tells it apart, also in another version.
    pub called: String,
}

impl Functions {
    pub fn case(&self, id: FuncId) -> Option<usize> {
        self.cases.iter().position(|case| case.func == id)
    }
}

/// Slots that a function gives as one result or as one each.
pub struct Part {
    pub slots: Vec<u16>,
    /// They are in a record, which is this type.
    pub record: Option<u16>,
}

/// The numbers of the two types that are always there.
pub const INT: u16 = 0;
pub const BOOL: u16 = 1;

pub struct Types<'t> {
    pub app: &'t App,
    pub error: Id,
    /// `Screen`, which is kept as a function that tells its view.
    screen: Option<Id>,
    /// `Connected<T>`, which is kept as a function that takes a `T`.
    connected: Option<Id>,
    pub raw: Vec<Raw>,
    numbers: HashMap<Raw, u16>,
    pub records: Vec<Vec<u16>>,
    /// What each record is called, with all that a value of an older version depends on. There after `finish`.
    pub names: Vec<String>,
    /// The kinds of scopes that are used, each after the one around it. The number of the first is 1.
    pub scopes: Vec<Id>,
    scope_at: HashMap<Id, u16>,
    /// Each view for any type that keeps something, with the types it's used for. As a kind of scope, their numbers come after those of
    /// the declarations.
    views: Vec<Key>,
    /// The types of the key of each. There after `finish`.
    pub keys: Vec<Vec<u16>>,
    tuples: HashMap<Rc<[u16]>, u16>,
    /// The number of each record, whose fields may not be known yet.
    named: HashMap<Key, u16>,
    rows: HashMap<Key, Rc<Row>>,
    cases: HashMap<Key, Rc<Cases>>,
    /// What still has to get its fields.
    waiting: Vec<Key>,
    busy: Vec<Key>,
    /// What gets its fields right now.
    filling: Vec<Key>,
    /// Who had each type for any type first.
    asked: HashMap<Key, Option<Key>>,
    /// Those that would go on forever. Only while no code is made any more, because that could still name one of their types.
    ended: Option<HashSet<Id>>,
    slots: HashMap<Type, Rc<[u16]>>,
    pub functions: Vec<Functions>,
    by_type: HashMap<Type, usize>,
    /// Why a type can't be kept, until somebody reports it.
    pub cannot: Option<String>,
}

impl<'t> Types<'t> {
    pub fn new(app: &'t App, error: Id, screen: Option<Id>, connected: Option<Id>) -> Self {
        Types {
            app,
            error,
            screen,
            connected,
            // A call may need a register for nothing, and that is an `Int`. A `Bool` is what a comparison gives.
            raw: vec![Raw::Int, Raw::Bool],
            numbers: HashMap::from([(Raw::Int, INT), (Raw::Bool, BOOL)]),
            records: vec![],
            names: vec![],
            scopes: vec![],
            scope_at: HashMap::new(),
            views: vec![],
            keys: vec![],
            tuples: HashMap::new(),
            named: HashMap::new(),
            rows: HashMap::new(),
            cases: HashMap::new(),
            waiting: vec![],
            busy: vec![],
            filling: vec![],
            asked: HashMap::new(),
            ended: None,
            slots: HashMap::new(),
            functions: vec![],
            by_type: HashMap::new(),
            cannot: None,
        }
    }

    pub fn number(&mut self, raw: Raw) -> u16 {
        if let Some(&number) = self.numbers.get(&raw) {
            return number;
        }
        let Ok(number) = u16::try_from(self.raw.len()) else {
            self.cannot = Some("The app has too many types".into());
            return 0;
        };
        self.raw.push(raw);
        self.numbers.insert(raw, number);
        number
    }

    /// A record that gets its fields later.
    pub fn new_record(&mut self) -> u16 {
        let Ok(number) = u16::try_from(self.records.len()) else {
            self.cannot = Some("The app has too many types".into());
            return 0;
        };
        self.records.push(vec![]);
        number
    }

    /// A record that nobody sees, for several slots in one.
    pub fn tuple(&mut self, slots: &[u16]) -> u16 {
        if let Some(&record) = self.tuples.get(slots) {
            return record;
        }
        let record = self.new_record();
        if let Some(fields) = self.records.get_mut(usize::from(record)) {
            *fields = slots.to_vec();
        }
        self.tuples.insert(slots.into(), record);
        record
    }

    /// The type inside of `private` and `new`.
    pub fn core<'a>(&self, mut ty: &'a Type) -> &'a Type
    where
        't: 'a,
    {
        loop {
            match ty {
                Type::Private(of) => ty = of,
                Type::Named(id, _) => match &self.app.decls[*id].kind {
                    DeclKind::New(of) => ty = of,
                    _ => return ty,
                },
                _ => return ty,
            }
        }
    }

    /// The type without what makes no difference while running.
    pub fn stored(&self, ty: &Type) -> Type {
        match self.core(ty) {
            Type::Duration | Type::Time | Type::Date => Type::Int,
            Type::List(of) => Type::list(self.stored(of)),
            Type::Map(key, of) => Type::Map(self.stored(key).into(), self.stored(of).into()),
            Type::Maybe(of) => Type::maybe(self.stored(of)),
            Type::OrError(of, kind) => Type::OrError(self.stored(of).into(), *kind),
            // What a view gives is told to the engine, so there is nothing left of it.
            Type::Fn(inputs, result) if **result == Type::View => Type::Fn(
                inputs.iter().map(|ty| self.stored(ty)).collect(),
                Type::Nil.into(),
            ),
            Type::Fn(inputs, result) => Type::Fn(
                inputs.iter().map(|ty| self.stored(ty)).collect(),
                self.stored(result).into(),
            ),
            Type::View => Type::Fn([].into(), Type::Nil.into()),
            Type::Named(id, _) if Some(*id) == self.screen => Type::Fn([].into(), Type::Nil.into()),
            Type::Named(id, of) if Some(*id) == self.connected => {
                let takes = of.iter().map(|ty| self.stored(ty)).collect();
                Type::Fn(takes, Type::Nil.into())
            }
            Type::Named(id, of) => Type::Named(*id, of.iter().map(|ty| self.stored(ty)).collect()),
            Type::Wrong => Type::Never,
            ty => ty.clone(),
        }
    }

    /// The slots of a type that went through `stored`.
    pub fn slots(&mut self, ty: &Type) -> Rc<[u16]> {
        if let Some(slots) = self.slots.get(ty) {
            return slots.clone();
        }
        let slots: Rc<[u16]> = match ty {
            Type::Nil | Type::Never | Type::Wrong => [].into(),
            Type::Private(of) => self.slots(of),
            Type::Int | Type::Duration | Type::Time | Type::Date => [self.number(Raw::Int)].into(),
            Type::Num => [self.number(Raw::Num)].into(),
            Type::Bool => [self.number(Raw::Bool)].into(),
            Type::Text => [self.number(Raw::Text)].into(),
            Type::List(of) => {
                let item = self.item(of);
                [self.number(Raw::List(item))].into()
            }
            Type::Map(key, of) => {
                let key = self.slots(key).first().copied();
                let key = key.unwrap_or_else(|| self.number(Raw::Int));
                let item = self.item(of);
                [self.number(Raw::Map(key, item))].into()
            }
            Type::Maybe(of) => {
                let inside = self.slots(of);
                match *inside {
                    [one] if self.is_reference(one) => [self.number(Raw::Opt(one))].into(),
                    _ => [&[self.number(Raw::Bool)], &*inside].concat().into(),
                }
            }
            Type::OrError(of, kind) => {
                let mut slots = vec![self.number(Raw::Bool)];
                slots.extend(&*self.slots(&Type::named(*kind, &[])));
                slots.extend(&*self.slots(of));
                slots.into()
            }
            Type::Fn(..) => {
                let at = self.function(ty);
                [self.number(Raw::Func(at as u16))].into()
            }
            Type::Named(id, _) if *id >= self.app.decls.len() => {
                let kind = self.scope(*id);
                [self.number(Raw::Scope(kind))].into()
            }
            Type::Named(id, of) => match &self.app.decls[*id].kind {
                DeclKind::Record { .. } => {
                    let record = self.record(*id, of);
                    [self.number(Raw::Record(record))].into()
                }
                // What it takes can still change while it's being worked out.
                DeclKind::Enum { .. } => return self.enum_slots(*id, of),
                DeclKind::Scope { .. }
                | DeclKind::Source { .. }
                | DeclKind::View(_)
                | DeclKind::Behavior(_)
                | DeclKind::Screen(_) => {
                    let kind = self.scope(*id);
                    [self.number(Raw::Scope(kind))].into()
                }
                // The name of its file.
                _ if self.is_image(*id) => [self.number(Raw::Text)].into(),
                // Something that a plugin holds. Its number says which.
                DeclKind::Handle(_)
                    if self.is_held(*id)
                        || (self.app.sim
                            && self.app.decls[*id].name == "Sim"
                            && self.app.files[self.app.decls[*id].file].from == From::Language) =>
                {
                    [self.number(Raw::Int)].into()
                }
                _ => {
                    let name = &self.app.decls[*id].name;
                    self.cannot = Some(format!("A `{name}` comes from the engine"));
                    [].into()
                }
            },
            // The number of its name.
            Type::Look(_) => [self.number(Raw::Int)].into(),
            Type::View => {
                self.cannot = Some("This draws something".into());
                [].into()
            }
            Type::Generic(..) | Type::Open(_) => {
                self.cannot = Some("Nothing says which type this is".into());
                [].into()
            }
        };
        if self.busy.is_empty() {
            self.slots.insert(ty.clone(), slots.clone());
        }
        slots
    }

    /// The number of a kind of scope. Those around it get theirs first.
    pub fn scope(&mut self, id: Id) -> u16 {
        if let Some(&at) = self.scope_at.get(&id) {
            return at;
        }
        if let Some(outer) = self.outer(id) {
            self.scope(outer);
        }
        self.scopes.push(id);
        let at = self.scopes.len() as u16;
        self.scope_at.insert(id, at);
        at
    }

    /// The number of a kind that has one.
    pub fn kind(&self, id: Id) -> u16 {
        self.scope_at[&id]
    }

    /// The kind of scope that a view keeps its state in. One for any type has a kind for each, because the state has another type too.
    pub fn view(&mut self, id: Id, of: &Rc<[Type]>) -> Id {
        if of.is_empty() {
            return id;
        }
        let known = self.views.iter().position(|it| it.0 == id && it.1 == *of);
        let at = known.unwrap_or_else(|| {
            self.views.push((id, of.clone()));
            self.views.len() - 1
        });
        self.app.decls.len() + at
    }

    /// What a kind of scope was declared as, and the types that are filled in there.
    pub fn declared(&self, id: Id) -> (Id, &[Type]) {
        match id.checked_sub(self.app.decls.len()) {
            Some(at) => (self.views[at].0, &self.views[at].1),
            None => (id, &[]),
        }
    }

    /// The scope around a scope. Nothing for one that is right inside the app.
    pub fn outer(&self, id: Id) -> Option<Id> {
        let (id, _) = self.declared(id);
        match self.app.decls[id].kind {
            DeclKind::Scope { within, .. } => within,
            // The scope of one set of inputs is inside the one of the source, and that of a view inside the one that it's `in`.
            _ => self.app.decls[id].scope,
        }
    }

    /// A source has one for each set of its inputs, and a view with a `saved` in it for each of its keys.
    pub fn is_many(&self, id: Id) -> bool {
        matches!(
            self.app.decls[self.declared(id).0].kind,
            DeclKind::Source { .. }
        ) || self.app.in_views.values().any(|it| it.place == id)
    }

    pub fn is_image(&self, id: Id) -> bool {
        let decl = &self.app.decls[id];
        self.app.files[decl.file].from == From::Language && decl.name == "Image"
    }

    /// Whether this handle can be in a register. The others of the language belong to screens and events.
    fn is_held(&self, id: Id) -> bool {
        let decl = &self.app.decls[id];
        self.app.files[decl.file].from != From::Language
    }

    /// How a function gives a value: one result for each slot. When these are too many, the value goes into a record. A `T!` still
    /// says on its own whether it failed, and its error only goes into a record when that isn't enough.
    pub fn parts(&mut self, ty: &Type) -> Vec<Part> {
        let slots = self.slots(ty);
        if slots.len() <= super::MOST_RESULTS {
            let slots = slots.to_vec();
            return vec![Part {
                slots,
                record: None,
            }];
        }
        let Type::OrError(of, kind) = ty else {
            let record = Some(self.item(ty));
            let slots = slots.to_vec();
            return vec![Part { slots, record }];
        };
        let (error, of) = (Type::named(*kind, &[]), (**of).clone());
        let errors = self.slots(&error).to_vec();
        let values = self.slots(&of).to_vec();
        let value = (values.len() > 1).then(|| self.item(&of));
        let many = 1 + errors.len() + values.len().min(1) > super::MOST_RESULTS;
        let error = many.then(|| self.item(&error));
        let failed = Part {
            slots: vec![self.number(Raw::Bool)],
            record: None,
        };
        let part = |slots, record| Part { slots, record };
        vec![failed, part(errors, error), part(values, value)]
    }

    /// The types of the results of a function that gives this.
    pub fn results(&mut self, ty: &Type) -> Vec<u16> {
        let parts = self.parts(ty).into_iter();
        parts
            .flat_map(|part| part.record.map_or(part.slots, |record| vec![record]))
            .collect()
    }

    /// A name that no other file has.
    pub fn path(&self, id: Id) -> String {
        let (id, of) = self.declared(id);
        let name = self.app.path(id);
        if of.is_empty() {
            return name;
        }
        let of = of.iter().map(|ty| self.means(ty, &mut vec![]));
        format!("{name}<{}>", of.collect::<Vec<_>>().join(", "))
    }

    /// Whether a value of this type can be told to someone outside: no function, no scope, and `records` or none. What is private stays here.
    pub fn is_plain(&self, ty: &Type, records: bool) -> bool {
        let (mut left, mut seen) = (vec![ty.clone()], vec![]);
        while let Some(ty) = left.pop() {
            match ty {
                Type::Nil | Type::Int | Type::Num | Type::Bool | Type::Text => {}
                Type::Duration | Type::Time | Type::Date => {}
                Type::List(of) | Type::Maybe(of) => left.push((*of).clone()),
                Type::Map(key, of) => left.extend([(*key).clone(), (*of).clone()]),
                Type::Named(id, _) if seen.contains(&id) => {}
                Type::Named(id, of) => {
                    seen.push(id);
                    match &self.app.decls[id].kind {
                        DeclKind::New(inside) => left.push(inside.fill(id, &of)),
                        DeclKind::Record { fields, .. } if records => {
                            left.extend(fields.iter().map(|it| it.ty.fill(id, &of)));
                        }
                        DeclKind::Enum { cases, .. } => {
                            let values = cases.iter().flat_map(|case| &case.values);
                            left.extend(values.map(|(_, ty)| ty.fill(id, &of)));
                        }
                        _ => return false,
                    }
                }
                _ => return false,
            }
        }
        true
    }

    /// Whether a value of this type can be copied as a whole for the one who runs a test: no function, nothing of the engine, and no record
    /// that can lead back to itself.
    pub fn is_whole(&self, ty: &Type) -> bool {
        self.has_end(ty, &mut vec![])
    }

    fn has_end(&self, ty: &Type, inside: &mut Vec<Id>) -> bool {
        match ty {
            Type::Nil | Type::Int | Type::Num | Type::Bool | Type::Text => true,
            Type::Duration | Type::Time | Type::Date => true,
            Type::List(of) | Type::Maybe(of) | Type::Private(of) => self.has_end(of, inside),
            Type::Map(key, of) => self.has_end(key, inside) && self.has_end(of, inside),
            Type::OrError(of, kind) => {
                self.has_end(of, inside) && self.has_end(&Type::named(*kind, &[]), inside)
            }
            Type::Named(id, of) if !inside.contains(id) => {
                let held: Vec<Type> = match &self.app.decls[*id].kind {
                    DeclKind::New(inside) => vec![inside.fill(*id, of)],
                    DeclKind::Record { fields, .. } => {
                        fields.iter().map(|it| it.ty.fill(*id, of)).collect()
                    }
                    DeclKind::Enum { cases, .. } => {
                        let values = cases.iter().flat_map(|case| &case.values);
                        values.map(|(_, ty)| ty.fill(*id, of)).collect()
                    }
                    _ => return false,
                };
                inside.push(*id);
                let good = held.iter().all(|ty| self.has_end(ty, inside));
                inside.pop();
                good
            }
            _ => false,
        }
    }

    /// Whether something in a value of this type is private.
    pub fn holds_private(&self, ty: &Type) -> bool {
        let mut left = vec![ty.clone()];
        let mut seen = vec![];
        while let Some(ty) = left.pop() {
            match ty {
                Type::Private(_) => return true,
                Type::List(of) | Type::Maybe(of) => left.push((*of).clone()),
                Type::Map(key, of) => left.extend([(*key).clone(), (*of).clone()]),
                Type::OrError(of, kind) => left.extend([(*of).clone(), Type::named(kind, &[])]),
                Type::Named(id, of) => {
                    if !seen.contains(&id) {
                        seen.push(id);
                        match &self.app.decls[id].kind {
                            DeclKind::New(inside) => left.push(inside.fill(id, &of)),
                            DeclKind::Record { fields, .. } => {
                                left.extend(fields.iter().map(|it| it.ty.fill(id, &of)));
                            }
                            DeclKind::Enum { cases, .. } => {
                                let values = cases.iter().flat_map(|case| &case.values);
                                left.extend(values.map(|(_, ty)| ty.fill(id, &of)));
                            }
                            _ => {}
                        }
                    }
                    // Also those of a type that was there before with others.
                    left.extend(of.iter().cloned());
                }
                _ => {}
            }
        }
        false
    }

    /// Which slots of a value hold something private, for a recording of what a user did: see docs/replay.md. Whether there is a value at all
    /// is no secret. `ty` still says what is private. `inside` are the enums that this is a part of.
    fn hides(&mut self, ty: &Type, inside: &mut Vec<Id>) -> Vec<bool> {
        let app = self.app;
        let any = |all: Vec<bool>| all.contains(&true);
        match ty {
            Type::Private(of) => {
                let mut all = vec![true; self.count(of)];
                if all.len() > 1 && matches!(self.core(of), Type::Maybe(_)) {
                    all[0] = false;
                }
                all
            }
            Type::Maybe(of) => {
                let mut all = self.hides(of, inside);
                if self.count(ty) > all.len() {
                    all.insert(0, false);
                }
                all
            }
            Type::OrError(of, kind) => {
                let error = self.hides(&Type::named(*kind, &[]), inside);
                let value = self.hides(of, inside);
                [vec![false], error, value].concat()
            }
            // An item with several slots is a record that has no name of its own to say which.
            Type::List(of) => vec![any(self.hides(of, inside))],
            Type::Map(key, of) => {
                let key = any(self.hides(key, inside));
                vec![key || any(self.hides(of, inside))]
            }
            Type::Named(id, of) => match &app.decls[*id].kind {
                DeclKind::New(core) => self.hides(&core.fill(*id, of), inside),
                // Its own name says the rest. What is filled in isn't in that name, because a `Box<private text>` runs as a `Box<text>`.
                DeclKind::Record { .. } => vec![of.iter().any(|ty| self.holds_private(ty))],
                DeclKind::Enum { .. } => {
                    let count = self.count(ty);
                    let stored = of.iter().map(|ty| self.stored(ty)).collect();
                    if self.cases(*id, &stored).record.is_some() {
                        // As for a record.
                        return vec![of.iter().any(|ty| self.holds_private(ty)); count];
                    }
                    if inside.contains(id) {
                        return vec![self.holds_private(ty); count];
                    }
                    inside.push(*id);
                    let mut all = vec![false; count];
                    for case in self.hides_in_cases(*id, of, inside) {
                        for (all, hides) in all.iter_mut().zip(case) {
                            *all |= hides;
                        }
                    }
                    inside.pop();
                    all
                }
                _ => vec![false; self.count(ty)],
            },
            _ => vec![false; self.count(ty)],
        }
    }

    /// The same for the slots of an `enum`, for each of its cases.
    fn hides_in_cases(&mut self, id: Id, of: &Rc<[Type]>, inside: &mut Vec<Id>) -> Vec<Vec<bool>> {
        let app = self.app;
        let DeclKind::Enum { cases: own, .. } = &app.decls[id].kind else {
            return vec![];
        };
        let stored = of.iter().map(|ty| self.stored(ty)).collect();
        let cases = self.cases(id, &stored);
        let mut all = vec![vec![false; cases.slots.len()]; own.len()];
        for ((case, values), all) in own.iter().zip(&cases.values).zip(&mut all) {
            for ((_, ty), (_, places)) in case.values.iter().zip(values) {
                let hides = self.hides(&ty.fill(id, of), inside);
                for (&at, hides) in places.iter().zip(hides) {
                    all[usize::from(at)] |= hides;
                }
            }
        }
        all
    }

    fn count(&mut self, ty: &Type) -> usize {
        let ty = self.stored(ty);
        self.slots(&ty).len()
    }

    /// What comes after the name of whatever gives this, as in [`drip_code::needs::hidden`]. Nothing when nothing in it is private.
    pub fn marks(&mut self, ty: &Type) -> String {
        if !self.holds_private(ty) {
            return String::new();
        }
        let mut hides = self.hides(ty, &mut vec![]).into_iter();
        let stored = self.stored(ty);
        let mut all = vec![];
        for part in self.parts(&stored) {
            let own: Vec<bool> = hides.by_ref().take(part.slots.len()).collect();
            match part.record {
                Some(_) => all.push(own.contains(&true)),
                None => all.extend(own),
            }
        }
        drip_code::needs::marks(&all)
    }

    /// The same for the inputs of a function, which are one value each.
    pub fn input_marks(&mut self, ty: &Type) -> String {
        let Type::Fn(inputs, _) = ty else {
            return String::new();
        };
        if !inputs.iter().any(|ty| self.holds_private(ty)) {
            return String::new();
        }
        let hides = |ty| self.hides(ty, &mut vec![]).contains(&true);
        let all: Vec<bool> = inputs.iter().map(hides).collect();
        drip_code::needs::marks(&all)
    }

    /// A type with everything in it that an old value depends on: also the cases of each `enum`. A record is only named, because
    /// its own entry says the rest. `inside` are the ones that this is a part of.
    pub fn means(&self, ty: &Type, inside: &mut Vec<Id>) -> String {
        let all = |types: &[Type], inside: &mut Vec<Id>| {
            let all: Vec<String> = types.iter().map(|ty| self.means(ty, inside)).collect();
            all.join(", ")
        };
        match ty {
            Type::Nil => "nil".into(),
            Type::Int => "int".into(),
            Type::Num => "num".into(),
            Type::Bool => "bool".into(),
            Type::Text => "text".into(),
            Type::Duration => "duration".into(),
            Type::Time => "time".into(),
            Type::Date => "date".into(),
            Type::List(of) => format!("[{}]", self.means(of, inside)),
            Type::Map(key, of) => {
                format!("[{}: {}]", self.means(key, inside), self.means(of, inside))
            }
            Type::Maybe(of) => format!("{}?", self.means(of, inside)),
            Type::OrError(of, kind) => {
                let kind = self.means(&Type::named(*kind, &[]), inside);
                format!("{}!{kind}", self.means(of, inside))
            }
            Type::Private(of) => format!("private {}", self.means(of, inside)),
            Type::Fn(inputs, result) => {
                format!(
                    "({}) -> {}",
                    all(inputs, inside),
                    self.means(result, inside)
                )
            }
            Type::Named(id, of) => {
                let mut name = self.path(*id);
                if !of.is_empty() {
                    name += &format!("<{}>", all(of, inside));
                }
                if inside.contains(id) {
                    return name;
                }
                inside.push(*id);
                match &self.app.decls[*id].kind {
                    DeclKind::New(of) => name += &format!(" = {}", self.means(of, inside)),
                    DeclKind::Enum { cases, .. } => {
                        let cases: Vec<String> = cases
                            .iter()
                            .map(|case| {
                                let values = case.values.iter().map(|(_, ty)| ty.fill(*id, of));
                                let values: Vec<Type> = values.collect();
                                match &*values {
                                    [] => case.name.clone(),
                                    values => format!("{}({})", case.name, all(values, inside)),
                                }
                            })
                            .collect();
                        name += &format!(" {{ {} }}", cases.join(", "));
                    }
                    _ => {}
                }
                inside.pop();
                name
            }
            Type::View
            | Type::Look(_)
            | Type::Generic(..)
            | Type::Open(_)
            | Type::Wrong
            | Type::Never => "nothing".into(),
        }
    }

    /// What a record of the source is called in the module.
    pub fn name_of(&self, id: Id, of: &Rc<[Type]>) -> String {
        let DeclKind::Record { fields, .. } = &self.app.decls[id].kind else {
            return self.means(&Type::Named(id, of.clone()), &mut vec![]);
        };
        let fields: Vec<String> = fields
            .iter()
            .map(|field| {
                let ty = self.means(&field.ty.fill(id, of), &mut vec![]);
                format!("{}: {ty}", field.name)
            })
            .collect();
        // Not `means`, which only names it.
        let own = self.means(&Type::Named(id, of.clone()), &mut vec![id]);
        format!("{own} {{ {} }}", fields.join(", "))
    }

    fn is_reference(&self, ty: u16) -> bool {
        matches!(
            self.raw[usize::from(ty)],
            Raw::Text | Raw::List(_) | Raw::Map(..) | Raw::Record(_) | Raw::Func(_)
        )
    }

    /// The one slot that a value takes in a list or a map.
    pub fn item(&mut self, ty: &Type) -> u16 {
        let slots = self.slots(ty);
        match *slots {
            [] => self.number(Raw::Int),
            [one] => one,
            _ => {
                let record = self.tuple(&slots);
                self.number(Raw::Record(record))
            }
        }
    }

    fn record(&mut self, id: Id, of: &Rc<[Type]>) -> u16 {
        let key = (id, of.clone());
        if let Some(&record) = self.named.get(&key) {
            return record;
        }
        self.ask(&key);
        if self.ends_here(&key) {
            // Nothing makes one or looks into it.
            return self.tuple(&[0]);
        }
        if self.records.len() > usize::from(u16::MAX) {
            self.cannot = Some("The app has too many types".into());
            return 0;
        }
        let record = self.new_record();
        self.named.insert(key.clone(), record);
        self.waiting.push(key);
        record
    }

    /// Notes who has this type first. That one was noted before, so nobody leads back to itself.
    fn ask(&mut self, key: &Key) {
        if !key.1.is_empty() && !self.asked.contains_key(key) {
            self.asked.insert(key.clone(), self.filling.last().cloned());
        }
    }

    /// How the types grow when this is one that never ends.
    fn endless<'a>(&'a self, key: &'a Key) -> Option<Vec<&'a [Type]>> {
        let chain = successors(Some(key), |key| self.asked.get(*key)?.as_ref());
        let chain = chain.filter(|(id, _)| *id == key.0).map(|(_, of)| &**of);
        growth::endless(chain, false)
    }

    /// Whether the fields of this type are left out. `type Box<T> { next: Box<[T]>? }` is fine, because code only gets as far as the types
    /// that it names. It's only reported when code names one that far.
    fn ends_here(&mut self, key: &Key) -> bool {
        let ended = self.ended.as_ref();
        if ended.is_some_and(|ended| ended.contains(&key.0)) {
            return true;
        }
        let Some(grown) = self.endless(key) else {
            return false;
        };
        let told = growth::told(self.app, key.0, &grown);
        if let Some(ended) = &mut self.ended {
            ended.insert(key.0);
        } else if self.filling.is_empty() {
            self.cannot = Some(told);
        }
        true
    }

    /// The fields of a record type.
    pub fn row(&mut self, id: Id, of: &Rc<[Type]>) -> Rc<Row> {
        let key = (id, of.clone());
        if let Some(row) = self.rows.get(&key) {
            return row.clone();
        }
        let record = self.record(id, of);
        self.filling.push(key.clone());
        let app = self.app;
        let (mut fields, mut all) = (vec![], vec![]);
        if let DeclKind::Record { fields: inputs, .. } = &app.decls[id].kind {
            for input in inputs.iter() {
                let ty = self.stored(&input.ty.fill(id, of));
                let start = all.len();
                all.extend(&*self.slots(&ty));
                fields.push((ty, (start as u16..all.len() as u16).collect()));
            }
        }
        if let Some(own) = self.records.get_mut(usize::from(record)) {
            *own = all;
        }
        self.filling.pop();
        let row = Rc::new(Row { record, fields });
        self.rows.insert(key, row.clone());
        row
    }

    fn enum_slots(&mut self, id: Id, of: &Rc<[Type]>) -> Rc<[u16]> {
        let key = (id, of.clone());
        let known = self.cases.contains_key(&key) || self.named.contains_key(&key);
        if !known && (self.busy.contains(&key) || self.busy.len() > DEEPEST) {
            self.record(id, of);
        }
        if !self.named.contains_key(&key) {
            let cases = self.cases(id, of);
            if cases.record.is_none() {
                return cases.slots.clone().into();
            }
        }
        let record = self.named[&key];
        [self.number(Raw::Record(record))].into()
    }

    /// How an `enum` is kept.
    pub fn cases(&mut self, id: Id, of: &Rc<[Type]>) -> Rc<Cases> {
        let key = (id, of.clone());
        if let Some(cases) = self.cases.get(&key) {
            return cases.clone();
        }
        let app = self.app;
        let DeclKind::Enum { cases, .. } = &app.decls[id].kind else {
            unreachable!("only an `enum` has cases");
        };
        self.busy.push(key.clone());
        self.filling.push(key.clone());
        let mut shared = Shared::default();
        shared.slots.push(self.number(Raw::Int));
        if self.can_fail(id) {
            let text = self.number(Raw::Text);
            shared.slots.push(self.number(Raw::Opt(text)));
        }
        let first: Vec<u16> = (0..shared.slots.len() as u16).collect();
        let mut values = vec![];
        for case in cases.iter() {
            let mut used = first.clone();
            let mut own = vec![];
            for (_, ty) in &case.values {
                let ty = self.stored(&ty.fill(id, of));
                let slots = self.slots(&ty);
                own.push((ty, shared.place(&slots, &mut used)));
            }
            values.push(own);
        }
        self.busy.pop();
        self.filling.pop();
        if shared.slots.len() > WIDEST {
            self.record(id, of);
        }
        let record = self.named.get(&key).copied();
        if let Some(record) = record
            && let Some(own) = self.records.get_mut(usize::from(record))
        {
            own.clone_from(&shared.slots);
        }
        let cases = Rc::new(Cases {
            slots: shared.slots,
            record,
            values,
        });
        self.cases.insert(key, cases.clone());
        cases
    }

    /// Whether an `enum` can be an error, because each case has a message.
    pub fn can_fail(&self, id: Id) -> bool {
        match &self.app.decls[id].kind {
            DeclKind::Enum { cases, .. } => {
                !cases.is_empty() && cases.iter().all(|case| self.says(case).is_some())
            }
            _ => false,
        }
    }

    /// Where the message of a case comes from: a text of its own, or one of its values.
    pub fn says<'c>(&self, case: &'c Case) -> Option<Says<'c>> {
        if let Some(text) = &case.message {
            return Some(Says::Text(text));
        }
        case.values
            .iter()
            .enumerate()
            .find_map(|(at, (name, ty))| match ty {
                Type::Named(id, _) if *id == self.error => Some(Says::Error(at)),
                Type::Text if name == "message" => Some(Says::Value(at)),
                _ => None,
            })
    }

    /// How many slots this one takes along.
    pub fn taken(&self, case: &FuncCase) -> usize {
        case.takes
            .map_or(0, |record| self.records[usize::from(record)].len())
    }

    /// The place of a function type in `functions`.
    pub fn function(&mut self, ty: &Type) -> usize {
        if let Some(&at) = self.by_type.get(ty) {
            return at;
        }
        let Type::Fn(inputs, result) = ty else {
            unreachable!("only for the types of functions");
        };
        if self.functions.len() > usize::from(u16::MAX) {
            self.cannot = Some("The app has too many types".into());
            return 0;
        }
        self.functions.push(Functions {
            inputs: inputs.to_vec(),
            result: (**result).clone(),
            cases: vec![],
            name: String::new(),
            takes: vec![],
            gives: vec![],
        });
        self.by_type.insert(ty.clone(), self.functions.len() - 1);
        self.functions.len() - 1
    }

    /// Fills in the records that were only named so far. After this no type is new.
    pub fn finish(&mut self) {
        self.ended = Some(HashSet::new());
        let mut functions = 0;
        loop {
            while let Some((id, of)) = self.waiting.pop() {
                match self.app.decls[id].kind {
                    DeclKind::Enum { .. } => drop(self.cases(id, &of)),
                    _ => drop(self.row(id, &of)),
                }
            }
            let Some(of) = self.functions.get(functions) else {
                break;
            };
            let (inputs, result) = (of.inputs.clone(), of.result.clone());
            let name = Type::Fn(inputs.clone().into(), result.clone().into());
            let name = self.means(&name, &mut vec![]);
            let takes = inputs.iter().flat_map(|ty| self.slots(ty).to_vec());
            let takes = takes.collect();
            let gives = self.results(&result);
            let of = &mut self.functions[functions];
            (of.name, of.takes, of.gives) = (name, takes, gives);
            functions += 1;
        }
        for scope in self.scopes.clone() {
            let app = self.app;
            let (DeclKind::Scope { inputs, .. } | DeclKind::Source { inputs, .. }) =
                &app.decls[self.declared(scope).0].kind
            else {
                // That of a view has no key.
                self.keys.push(vec![]);
                continue;
            };
            let key = inputs.iter().map(|input| {
                let ty = self.stored(&input.ty);
                // `Open` says so when it isn't good as a key.
                self.slots(&ty).first().copied().unwrap_or(0)
            });
            let key = key.collect();
            self.keys.push(key);
        }
        self.names = vec![String::new(); self.records.len()];
        let named: Vec<(Key, u16)> = self.named.iter().map(|it| (it.0.clone(), *it.1)).collect();
        for ((id, of), record) in named {
            let mut name = self.name_of(id, &of);
            match &self.app.decls[id].kind {
                DeclKind::Record { fields, .. } => {
                    let types: Vec<Type> = fields.iter().map(|it| it.ty.fill(id, &of)).collect();
                    if types.iter().any(|ty| self.holds_private(ty)) {
                        let all = types.iter().flat_map(|ty| self.hides(ty, &mut vec![]));
                        name += &drip_code::needs::marks(&all.collect::<Vec<_>>());
                    }
                }
                DeclKind::Enum { .. } if self.holds_private(&Type::Named(id, of.clone())) => {
                    let all = self.hides_in_cases(id, &of, &mut vec![id]);
                    name += &drip_code::needs::case_marks(&all);
                }
                _ => {}
            }
            if let Some(own) = self.names.get_mut(usize::from(record)) {
                *own = name;
            }
        }
    }
}

pub enum Says<'c> {
    Text(&'c str),
    /// The value of the case with this number is an `Error`.
    Error(usize),
    /// The value with this number is the text.
    Value(usize),
}
