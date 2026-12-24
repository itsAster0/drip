//! Random types and values, the module that a compiler would make of them, and a second, simple way to say what a release finds of
//! what another one saved.

use super::{func, ins};
use crate::saved::pretend::Rng;
use drip_code::border::{Interpreter, Row, Value};
use drip_code::{
    Case, Checked, Effect, Field, Func, Is, Module, Of, Op, Part, Place, Record, ScopeState, Shape,
    Start, Turn, Type, Was, check,
};
use std::collections::HashMap;

#[derive(Clone, PartialEq, Debug)]
pub enum Ty {
    Int,
    Num,
    Bool,
    Text,
    List(Box<Ty>),
    /// By texts
    Map(Box<Ty>),
    Maybe(Box<Ty>),
    Record(usize),
    Enum(usize),
}

#[derive(Clone, PartialEq, Debug)]
pub enum Val {
    Int(i32),
    Num(i32),
    Bool(bool),
    Text(&'static str),
    List(Vec<Val>),
    Map(Vec<(&'static str, Val)>),
    Maybe(Option<Box<Val>>),
    /// A place in the nodes, or the record that nobody may write
    Record(Option<usize>),
    Case(usize, Vec<Val>),
}

/// A value with its records. Several places can lead to the same one.
#[derive(Clone, Debug)]
pub struct Tree {
    pub root: Val,
    pub nodes: Vec<Node>,
}

#[derive(Clone, Debug)]
pub struct Node {
    record: usize,
    fields: Vec<Val>,
}

#[derive(Clone, Debug)]
struct OneField {
    name: &'static str,
    ty: Ty,
    default: Option<Tree>,
}

#[derive(Clone, Debug)]
struct OneEnum {
    name: &'static str,
    cases: Vec<(&'static str, Vec<Ty>)>,
    /// It has a slot for the text that the user sees.
    error: bool,
    /// Its slots are in a record that nobody sees. The language doesn't show that.
    held: bool,
}

/// The types of one release, and its first value.
#[derive(Clone, Debug)]
pub struct Program {
    records: Vec<(&'static str, Vec<OneField>)>,
    enums: Vec<OneEnum>,
    root: Ty,
    pub first: Tree,
    pub private: bool,
    pub place: Place,
    /// Its state has another name than in an older release.
    pub renamed: Renamed,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Renamed {
    No,
    Yes,
    /// A function makes the value from the old one. It gives back what it gets, so nothing else may be different.
    Turned,
}

const TEXTS: [&str; 5] = ["", "a", "ä", "two words", "0"];
const FIELDS: [&str; 6] = ["id", "name", "done", "tags", "next", "mood"];
const CASES: [&str; 5] = ["none", "some", "many", "few", "all"];

/// Only this one can have itself inside.
const DEEP: usize = 2;

fn any_type(rng: &mut Rng, enums: usize, deep: usize) -> Ty {
    let inner = |rng: &mut Rng| Box::new(any_type(rng, enums, deep + 1));
    match rng.below(if deep > 2 { 6 } else { 12 }) {
        0 => Ty::Int,
        1 => Ty::Num,
        2 => Ty::Bool,
        3 => Ty::Text,
        4 | 5 => Ty::Record(rng.below(3)),
        6 | 7 => Ty::List(inner(rng)),
        8 => Ty::Map(inner(rng)),
        9 => Ty::Maybe(inner(rng)),
        _ if enums > 0 => Ty::Enum(rng.below(enums)),
        _ => Ty::Text,
    }
}

impl Program {
    pub fn random(rng: &mut Rng) -> Self {
        let mut enums = Vec::new();
        for (at, name) in ["app.Mood", "app.Kind", "app.Tree"].into_iter().enumerate() {
            let known = if at == DEEP { at + 1 } else { at };
            let mut cases = vec![(CASES[0], Vec::new())];
            for name in &CASES[1..=1 + rng.below(2)] {
                let values = (0..rng.below(3)).map(|_| any_type(rng, known, 1));
                cases.push((name, values.collect()));
            }
            let held = at == DEEP || rng.percent(50);
            let error = rng.percent(30);
            enums.push(OneEnum {
                name,
                cases,
                error,
                held,
            });
        }
        let mut new = Program {
            records: ["app.Item", "app.Page", "app.Note"]
                .map(|name| (name, Vec::new()))
                .into(),
            enums,
            root: any_type(rng, 3, 0),
            private: rng.percent(50),
            place: Place::ALL[rng.below(3)],
            renamed: Renamed::No,
            first: Tree {
                root: Val::Int(0),
                nodes: Vec::new(),
            },
        };
        for record in 0..3 {
            for _ in 0..1 + rng.below(4) {
                new.add_field(record, rng);
            }
        }
        // They can lead to records that had no fields yet.
        for record in 0..3 {
            for field in 0..new.records[record].1.len() {
                let ty = new.records[record].1[field].ty.clone();
                let default = rng.percent(70).then(|| new.tree(&ty, rng));
                new.records[record].1[field].default = default;
            }
        }
        new.first = new.tree(&new.root.clone(), rng);
        new
    }

    fn add_field(&mut self, record: usize, rng: &mut Rng) {
        let name = FIELDS[rng.below(FIELDS.len())];
        let fields = &self.records[record].1;
        if fields.iter().any(|field| field.name == name) {
            return;
        }
        let ty = any_type(rng, 3, 0);
        let default = rng.percent(85).then(|| self.tree(&ty, rng));
        let fields = &mut self.records[record].1;
        let at = rng.below(fields.len() + 1);
        fields.insert(at, OneField { name, ty, default });
    }

    /// The type of its state as the language has it.
    pub fn means(&self) -> String {
        let records = self.records.iter().map(|(name, fields)| {
            let fields = fields.iter().map(|field| (field.name, &field.ty));
            (name, fields.collect::<Vec<_>>())
        });
        let enums = self.enums.iter();
        let enums = enums.map(|one| (one.name, one.error, &one.cases));
        let (records, enums): (Vec<_>, Vec<_>) = (records.collect(), enums.collect());
        format!("{:?} {records:?} {enums:?}", self.root)
    }

    /// The next release. Most changes are allowed.
    pub fn changed(&self, rng: &mut Rng) -> Self {
        let mut new = self.clone();
        new.private = rng.percent(50);
        new.place = Place::ALL[rng.below(3)];
        new.renamed = match rng.below(20) {
            _ if self.renamed != Renamed::No => self.renamed,
            0..2 => Renamed::Yes,
            2..5 => Renamed::Turned,
            _ => Renamed::No,
        };
        for _ in 0..1 + rng.below(3) {
            let record = rng.below(3);
            let fields = &mut new.records[record].1;
            let (a, b) = (
                rng.below(fields.len().max(1)),
                rng.below(fields.len().max(1)),
            );
            let one = &mut new.enums[rng.below(3)];
            match rng.below(40) {
                0..12 => new.add_field(record, rng),
                12..22 if !fields.is_empty() => drop(fields.remove(a)),
                22..30 if !fields.is_empty() => fields.swap(a, b),
                30..32 => one.held |= rng.percent(50),
                32..34 => one.error = !one.error,
                34 if !fields.is_empty() => {
                    fields[a].ty = any_type(rng, 3, 0);
                    fields[a].default = None;
                }
                35 => new.records[record].0 = "app.Other",
                36 => one.cases[1].0 = "other",
                37 if one.cases.last().is_some_and(|case| case.0 != "last") => {
                    one.cases.push(("last", Vec::new()));
                }
                38 => one.cases[1].1.push(Ty::Int),
                39 => one.name = "app.Other",
                _ => {}
            }
        }
        // What they hold has to be of the new types.
        for record in 0..3 {
            for field in 0..new.records[record].1.len() {
                let OneField { ty, default, .. } = new.records[record].1[field].clone();
                if default.is_some() {
                    new.records[record].1[field].default = Some(new.tree(&ty, rng));
                }
            }
        }
        new.first = new.tree(&new.root.clone(), rng);
        new
    }

    /// What its state is called
    pub fn name(&self) -> &'static str {
        match self.renamed {
            Renamed::No => "it",
            Renamed::Yes | Renamed::Turned => "that",
        }
    }

    /// A value of this type in which nothing is shared.
    fn tree(&self, ty: &Ty, rng: &mut Rng) -> Tree {
        let mut nodes = Vec::new();
        let root = self.value(ty, rng, 1, &mut nodes, false);
        Tree { root, nodes }
    }

    /// Records can be in it several times.
    pub fn random_value(&self, rng: &mut Rng) -> Tree {
        let mut nodes = Vec::new();
        let root = self.value(&self.root, rng, 0, &mut nodes, true);
        Tree { root, nodes }
    }

    /// A field of a record, and another value for it, which may lead back to the same record.
    pub fn random_change(&self, tree: &mut Tree, rng: &mut Rng) -> Option<(usize, usize)> {
        let node = rng.below(tree.nodes.len().max(1));
        let record = tree.nodes.get(node)?.record;
        let count = self.records[record].1.len();
        let field = (count > 0).then(|| rng.below(count))?;
        let before = tree.nodes.len();
        let ty = &self.records[record].1[field].ty;
        let value = self.value(ty, rng, 2, &mut tree.nodes, true);
        // Only what is there already can be in it, because the others are made before.
        if tree.nodes.len() > before {
            tree.nodes.truncate(before);
            return None;
        }
        tree.nodes[node].fields[field] = value;
        Some((node, field))
    }

    fn value(
        &self,
        ty: &Ty,
        rng: &mut Rng,
        deep: usize,
        nodes: &mut Vec<Node>,
        share: bool,
    ) -> Val {
        let count = if deep > 3 { 0 } else { rng.below(4) };
        match ty {
            Ty::Int => Val::Int(rng.below(1000) as i32 - 500),
            Ty::Num => Val::Num(rng.below(1000) as i32 - 500),
            Ty::Bool => Val::Bool(rng.percent(50)),
            Ty::Text => Val::Text(TEXTS[rng.below(TEXTS.len())]),
            Ty::List(of) => {
                let items = (0..count).map(|_| self.value(of, rng, deep + 1, nodes, share));
                Val::List(items.collect())
            }
            Ty::Map(of) => {
                let keys = TEXTS[..count].iter();
                let items = keys.map(|key| (*key, self.value(of, rng, deep + 1, nodes, share)));
                Val::Map(items.collect())
            }
            Ty::Maybe(of) => {
                let there = count > 0;
                let value = there.then(|| self.value(of, rng, deep + 1, nodes, share));
                // The language never puts the record that nobody may write there.
                let value = value.filter(|value| *value != Val::Record(None));
                Val::Maybe(value.map(Box::new))
            }
            Ty::Record(record) => {
                let known: Vec<usize> = (0..nodes.len())
                    .filter(|&at| nodes[at].record == *record)
                    .collect();
                if share && !known.is_empty() && rng.percent(40) {
                    return Val::Record(Some(known[rng.below(known.len())]));
                }
                if deep > 3 || nodes.len() > 12 {
                    return Val::Record(None);
                }
                let fields = &self.records[*record].1;
                let fields = fields.iter();
                let fields = fields
                    .map(|field| self.value(&field.ty, rng, deep + 1, nodes, share))
                    .collect();
                nodes.push(Node {
                    record: *record,
                    fields,
                });
                Val::Record(Some(nodes.len() - 1))
            }
            Ty::Enum(one) => {
                let cases = &self.enums[*one].cases;
                let case = count.min(cases.len() - 1);
                let values = cases[case].1.iter();
                let values = values.map(|ty| self.value(ty, rng, deep + 1, nodes, share));
                Val::Case(case, values.collect())
            }
        }
    }
}

/// What `new` finds of a value that `old` saved, or nothing when it doesn't fit.
pub fn convert(old: &Program, new: &Program, tree: &Tree) -> Option<Tree> {
    let mut judge = Judge {
        old,
        new,
        renamed: old.name() != new.name(),
        from: &tree.nodes,
        seen: Vec::new(),
        known: HashMap::new(),
        nodes: Vec::new(),
    };
    judge.fits(&old.root, &new.root).then_some(())?;
    let root = judge.value(&tree.root, &old.root, &new.root);
    Some(Tree {
        root,
        nodes: judge.nodes,
    })
}

struct Judge<'a> {
    old: &'a Program,
    new: &'a Program,
    /// Then only what is in the types counts, and not what they are called.
    renamed: bool,
    from: &'a [Node],
    seen: Vec<(Ty, Ty)>,
    known: HashMap<usize, usize>,
    nodes: Vec<Node>,
}

impl Judge<'_> {
    fn fits(&mut self, old: &Ty, new: &Ty) -> bool {
        let both = (old.clone(), new.clone());
        if self.seen.contains(&both) {
            return true;
        }
        self.seen.push(both);
        match (old, new) {
            (Ty::List(a), Ty::List(b))
            | (Ty::Map(a), Ty::Map(b))
            | (Ty::Maybe(a), Ty::Maybe(b)) => self.fits(a, b),
            (Ty::Record(a), Ty::Record(b)) => {
                let (old, new) = (&self.old.records[*a], &self.new.records[*b]);
                (self.renamed || old.0 == new.0)
                    && new.1.iter().all(|field| {
                        let before = old.1.iter().find(|f| f.name == field.name);
                        before.map_or(field.default.is_some(), |f| self.fits(&f.ty, &field.ty))
                    })
            }
            (Ty::Enum(a), Ty::Enum(b)) => {
                let (old, new) = (&self.old.enums[*a], &self.new.enums[*b]);
                let mut cases = old.cases.iter().zip(&new.cases);
                (self.renamed || old.name == new.name)
                    && old.cases.len() == new.cases.len()
                    && cases.all(|(a, b)| {
                        let mut values = a.1.iter().zip(&b.1);
                        a.0 == b.0 && a.1.len() == b.1.len() && values.all(|(a, b)| self.fits(a, b))
                    })
            }
            _ => old == new,
        }
    }

    fn value(&mut self, value: &Val, old: &Ty, new: &Ty) -> Val {
        match (value, old, new) {
            (Val::List(items), Ty::List(a), Ty::List(b)) => {
                Val::List(items.iter().map(|item| self.value(item, a, b)).collect())
            }
            (Val::Map(items), Ty::Map(a), Ty::Map(b)) => {
                let items = items.iter();
                Val::Map(
                    items
                        .map(|(k, item)| (*k, self.value(item, a, b)))
                        .collect(),
                )
            }
            (Val::Maybe(Some(value)), Ty::Maybe(a), Ty::Maybe(b)) => {
                Val::Maybe(Some(Box::new(self.value(value, a, b))))
            }
            (Val::Case(case, values), Ty::Enum(a), Ty::Enum(b)) => {
                let old = &self.old.enums[*a].cases[*case].1;
                let new = &self.new.enums[*b].cases[*case].1;
                let values = values.iter().zip(old.iter().zip(new));
                let values = values.map(|(value, (a, b))| self.value(value, a, b));
                Val::Case(*case, values.collect())
            }
            (Val::Record(Some(node)), Ty::Record(a), Ty::Record(b)) => {
                if let Some(known) = self.known.get(node) {
                    return Val::Record(Some(*known));
                }
                let at = self.nodes.len();
                self.known.insert(*node, at);
                self.nodes.push(Node {
                    record: *b,
                    fields: Vec::new(),
                });
                let old = &self.old.records[*a].1;
                let mut fields = Vec::new();
                for field in &self.new.records[*b].1 {
                    let before = old.iter().position(|f| f.name == field.name);
                    fields.push(if let Some(place) = before {
                        let value = &self.from[*node].fields[place];
                        self.value(value, &old[place].ty, &field.ty)
                    } else {
                        let default = field.default.as_ref().expect("it fits");
                        let first = self.nodes.len();
                        for node in &default.nodes {
                            let fields = node.fields.iter().map(|value| moved(value, first));
                            self.nodes.push(Node {
                                record: node.record,
                                fields: fields.collect(),
                            });
                        }
                        moved(&default.root, first)
                    });
                }
                self.nodes[at].fields = fields;
                Val::Record(Some(at))
            }
            _ => value.clone(),
        }
    }
}

/// The same value where its nodes start at another place.
fn moved(value: &Val, by: usize) -> Val {
    let all = |values: &[Val]| values.iter().map(|value| moved(value, by)).collect();
    match value {
        Val::List(items) => Val::List(all(items)),
        Val::Map(items) => Val::Map(items.iter().map(|(k, v)| (*k, moved(v, by))).collect()),
        Val::Maybe(Some(value)) => Val::Maybe(Some(Box::new(moved(value, by)))),
        Val::Record(Some(node)) => Val::Record(Some(node + by)),
        Val::Case(case, values) => Val::Case(*case, all(values)),
        _ => value.clone(),
    }
}

/// A value as text. A record that comes again is only its number, so this also says what is shared.
pub fn show(program: &Program, tree: &Tree) -> String {
    let mut out = String::new();
    let mut seen = Vec::new();
    show_value(
        program,
        tree,
        &tree.root,
        &program.root,
        &mut seen,
        &mut out,
    );
    out
}

/// How many records something leads to.
pub fn records(tree: &Tree) -> usize {
    fn find(tree: &Tree, value: &Val, seen: &mut Vec<usize>) {
        match value {
            Val::List(items) | Val::Case(_, items) => {
                items.iter().for_each(|item| find(tree, item, seen));
            }
            Val::Map(items) => items.iter().for_each(|(_, item)| find(tree, item, seen)),
            Val::Maybe(Some(value)) => find(tree, value, seen),
            Val::Record(Some(node)) if !seen.contains(node) => {
                seen.push(*node);
                let fields = tree.nodes[*node].fields.iter();
                fields.for_each(|value| find(tree, value, seen));
            }
            _ => {}
        }
    }
    let mut seen = Vec::new();
    find(tree, &tree.root, &mut seen);
    seen.len()
}

fn show_value(
    program: &Program,
    tree: &Tree,
    value: &Val,
    ty: &Ty,
    seen: &mut Vec<usize>,
    out: &mut String,
) {
    match (value, ty) {
        (Val::List(items), Ty::List(of)) => {
            for item in items {
                out.push_str(", ");
                show_value(program, tree, item, of, seen, out);
            }
            out.push(']');
        }
        (Val::Map(items), Ty::Map(of)) => {
            for (key, item) in items {
                *out += &format!(", {key:?}: ");
                show_value(program, tree, item, of, seen, out);
            }
            out.push(']');
        }
        (Val::Maybe(Some(value)), Ty::Maybe(of)) => {
            out.push('?');
            show_value(program, tree, value, of, seen, out);
        }
        (Val::Maybe(None), _) | (Val::Record(None), _) => out.push('-'),
        (Val::Record(Some(node)), Ty::Record(record)) => {
            let place = seen.iter().position(|known| known == node);
            *out += &format!("#{}", place.unwrap_or(seen.len()));
            if place.is_none() {
                seen.push(*node);
                for (field, value) in program.records[*record]
                    .1
                    .iter()
                    .zip(&tree.nodes[*node].fields)
                {
                    *out += &format!(" {}: ", field.name);
                    show_value(program, tree, value, &field.ty, seen, out);
                }
                out.push(';');
            }
        }
        (Val::Case(case, values), Ty::Enum(one)) => {
            *out += &format!("case {case}(");
            for (value, ty) in values.iter().zip(&program.enums[*one].cases[*case].1) {
                show_value(program, tree, value, ty, seen, out);
                out.push(' ');
            }
            out.push(')');
        }
        (Val::Int(n), _) => *out += &format!("{n}"),
        (Val::Num(n), _) => *out += &format!("{n}.0"),
        (Val::Bool(yes), _) => *out += &format!("{yes}"),
        (Val::Text(text), _) => *out += &format!("{text:?}"),
        _ => unreachable!("a value has its type"),
    }
}

const INT: u16 = 0;
const NUM: u16 = 1;
const BOOL: u16 = 2;
const TEXT: u16 = 3;

/// The slots of an enum, and for each of its cases where the slots of each value are.
type Layout = (Vec<u16>, Vec<Vec<Vec<u8>>>);

/// Makes the module of a program. The records of the program are the first ones of the module.
pub struct Maker<'a> {
    program: &'a Program,
    module: Module,
    shapes: Vec<(Ty, u16)>,
    enums: Vec<Option<Layout>>,
}

impl<'a> Maker<'a> {
    fn new(program: &'a Program) -> Self {
        let mut module = Module {
            types: vec![Type::Int, Type::Num, Type::Bool, Type::Text],
            ..Module::default()
        };
        for at in 0..4 {
            // The last one is of `DEEP`.
            module.types.push(Type::Record(at));
            module.records.push(Record {
                name: format!("record {at}"),
                fields: Vec::new(),
            });
        }
        let mut new = Maker {
            program,
            module,
            shapes: Vec::new(),
            enums: vec![None; 3],
        };
        for record in 0..3 {
            let fields = program.records[record].1.iter();
            let slots = fields.flat_map(|field| new.slots(&field.ty)).collect();
            new.module.records[record].fields = slots;
        }
        new.slots(&Ty::Enum(DEEP));
        new
    }

    fn ty(&mut self, ty: Type) -> u16 {
        let place = self.module.types.iter().position(|known| *known == ty);
        place.unwrap_or_else(|| {
            self.module.types.push(ty);
            self.module.types.len() - 1
        }) as u16
    }

    /// The type of one item with these slots.
    fn item(&mut self, slots: Vec<u16>) -> u16 {
        if let [one] = slots[..] {
            return one;
        }
        let known = self.module.records[4..]
            .iter()
            .position(|r| r.fields == slots);
        let record = known.map_or(self.module.records.len(), |at| at + 4);
        if known.is_none() {
            self.module.records.push(Record {
                name: format!("hidden {record}"),
                fields: slots,
            });
        }
        self.ty(Type::Record(record as u16))
    }

    fn slots(&mut self, ty: &Ty) -> Vec<u16> {
        match ty {
            Ty::Int => vec![INT],
            Ty::Num => vec![NUM],
            Ty::Bool => vec![BOOL],
            Ty::Text => vec![TEXT],
            Ty::Record(record) => vec![4 + *record as u16],
            Ty::List(of) => {
                let slots = self.slots(of);
                let item = self.item(slots);
                vec![self.ty(Type::List(item))]
            }
            Ty::Map(of) => {
                let slots = self.slots(of);
                let item = self.item(slots);
                vec![self.ty(Type::Map(TEXT, item))]
            }
            Ty::Maybe(of) => {
                let slots = self.slots(of);
                if let Some(one) = self.can_be_nil(&slots) {
                    vec![self.ty(Type::Opt(one))]
                } else {
                    [vec![BOOL], slots].concat()
                }
            }
            Ty::Enum(DEEP) if self.enums[DEEP].is_some() => vec![4 + 3],
            Ty::Enum(one) => {
                let (slots, _) = self.layout(*one);
                if *one == DEEP {
                    self.module.records[3].fields = slots;
                    vec![4 + 3]
                } else if self.program.enums[*one].held {
                    // A record of its own, also when it has one slot.
                    let record = self.module.records.len() as u16;
                    let name = format!("enum {one}");
                    let known = self.module.records.iter().position(|r| r.name == name);
                    let record = known.map_or(record, |at| at as u16);
                    if known.is_none() {
                        self.module.records.push(Record {
                            name,
                            fields: slots,
                        });
                    }
                    vec![self.ty(Type::Record(record))]
                } else {
                    slots
                }
            }
        }
    }

    fn can_be_nil(&self, slots: &[u16]) -> Option<u16> {
        match slots {
            [one] => matches!(
                self.module.types[usize::from(*one)],
                Type::Text | Type::List(_) | Type::Map(..) | Type::Record(_)
            )
            .then_some(*one),
            _ => None,
        }
    }

    /// Cases share slots of the same type, so the ones of a value can be apart.
    fn layout(&mut self, one: usize) -> Layout {
        if let Some(known) = &self.enums[one] {
            return known.clone();
        }
        if one == DEEP {
            self.enums[one] = Some((Vec::new(), Vec::new()));
        }
        let mut slots = vec![INT];
        if self.program.enums[one].error {
            slots.push(self.ty(Type::Opt(TEXT)));
        }
        let front = slots.len();
        let mut all = Vec::new();
        for (_, values) in &self.program.enums[one].cases {
            let mut taken: Vec<usize> = (0..front).collect();
            let mut places = Vec::new();
            for ty in values {
                let mut own = Vec::new();
                for slot in self.slots(ty) {
                    let free =
                        (0..slots.len()).find(|at| slots[*at] == slot && !taken.contains(at));
                    let at = free.unwrap_or(slots.len());
                    if free.is_none() {
                        slots.push(slot);
                    }
                    taken.push(at);
                    own.push(at as u8);
                }
                places.push(own);
            }
            all.push(places);
        }
        self.enums[one] = Some((slots.clone(), all.clone()));
        (slots, all)
    }

    fn shape(&mut self, ty: &Ty) -> u16 {
        if let Some((_, known)) = self.shapes.iter().find(|(known, _)| known == ty) {
            return *known;
        }
        let place = self.shapes.len() as u16;
        self.shapes.push((ty.clone(), place));
        let shape = Shape {
            slots: self.slots(ty),
            is: Is::Plain(format!("{ty:?}")),
        };
        self.module.shapes.push(shape);
        let program = self.program;
        let is = match ty {
            Ty::List(of) => Is::List(self.shape(of)),
            Ty::Map(of) => Is::Map(self.shape(&Ty::Text), self.shape(of)),
            Ty::Maybe(of) => Is::Maybe(self.shape(of)),
            Ty::Record(record) => {
                let (name, fields) = &program.records[*record];
                let mut all = Vec::new();
                for field in fields {
                    all.push(Field {
                        name: field.name.into(),
                        shape: self.shape(&field.ty),
                        default: (field.default.as_ref()).map(|value| self.gives(&field.ty, value)),
                    });
                }
                Is::Record {
                    name: (*name).into(),
                    fields: all,
                }
            }
            Ty::Enum(one) => {
                let (_, places) = self.layout(*one);
                let mut cases = Vec::new();
                for ((name, values), places) in program.enums[*one].cases.iter().zip(places) {
                    let parts = values.iter().zip(places);
                    let parts = parts.map(|(ty, slots)| Part {
                        shape: self.shape(ty),
                        slots,
                    });
                    cases.push(Case {
                        name: (*name).into(),
                        values: parts.collect(),
                    });
                }
                Is::Enum {
                    name: program.enums[*one].name.into(),
                    error: program.enums[*one].error,
                    cases,
                }
            }
            _ => return place,
        };
        self.module.shapes[usize::from(place)].is = is;
        place
    }

    /// A function that gives this value.
    fn gives(&mut self, ty: &Ty, tree: &Tree) -> u32 {
        let results = self.slots(ty);
        let mut writer = Writes::new(self);
        let out = writer.row(&results);
        writer.nodes(tree);
        writer.value(ty, &tree.root, &span(out, results.len()));
        writer.ends(Op::Ret, out, 0);
        let (regs, code) = (writer.regs, writer.code);
        self.module.funcs.push(func(0, &results, &regs, &code));
        self.module.funcs.len() as u32 - 1
    }
}

/// The release, with an event `set` that makes this value, waits for an answer, and then puts these fields in those nodes. Nothing
/// when it's too large for a module.
pub fn make(
    program: &Program,
    set: &Tree,
    after: &Tree,
    changes: &[(usize, usize)],
) -> Option<Checked> {
    let mut maker = Maker::new(program);
    let root = maker.shape(&program.root);
    let first = maker.gives(&program.root, &program.first);
    let slots = maker.slots(&program.root);
    let mut writer = Writes::new(&mut maker);
    writer.nodes(set);
    let row = writer.row(&slots);
    writer.value(&program.root, &set.root, &span(row, slots.len()));
    writer.op(Op::SetS, row, 0, 0);
    let last = writer.regs.len();
    writer.regs.push(INT);
    writer.op(Op::Ask, last, 0, 0);
    for &(node, field) in changes {
        let fields = &program.records[set.nodes[node].record].1;
        let before = fields[..field].iter();
        let before: usize = before.map(|f| writer.maker.slots(&f.ty).len()).sum();
        let own = writer.maker.slots(&fields[field].ty);
        let row = writer.row(&own);
        let value = &after.nodes[node].fields[field];
        writer.value(&fields[field].ty, value, &span(row, own.len()));
        for at in 0..own.len() {
            let place = (before + at) as i32;
            let node = writer.nodes[node];
            writer.op(Op::SetF, node, row + at, place);
        }
    }
    writer.ends(Op::Ret, 0, 0);
    let (regs, code) = (writer.regs, writer.code);
    let mut module = maker.module;
    module.starts = vec![Start {
        name: "set".into(),
        func: module.funcs.len() as u32,
        after: false,
        every: false,
    }];
    module.funcs.push(Func {
        pauses: true,
        ..func(0, &[], &regs, &code)
    });
    module.effects = vec![Effect {
        name: "wait".into(),
        tells: false,
        inputs: Vec::new(),
        results: Vec::new(),
    }];
    if program.renamed != Renamed::No {
        let turned = program.renamed == Renamed::Turned;
        let func = module.funcs.len() as u32;
        if turned {
            // The slots of the value are its inputs, and its results.
            let count = slots.len();
            let mut turn = super::func(count as u8, &slots, &slots, &[ins(Op::Ret, 0, 0, 0, 0)]);
            turn.sets = false;
            module.funcs.push(turn);
        }
        module.was = vec![Was {
            of: Of::State(0),
            name: "it".into(),
            turn: turned.then_some(Turn { shape: root, func }),
        }];
    }
    module.states = vec![ScopeState {
        scope: 0,
        name: program.name().into(),
        means: program.means(),
        saved: Some(root),
        private: program.private,
        place: program.place,
        first,
    }];
    let small = |f: &Func| f.results.len() <= 8 && f.regs.len() <= 250;
    let fits = module.funcs.iter().all(small);
    fits.then(|| check(module).expect("a good module"))
}

fn span(first: usize, count: usize) -> Vec<usize> {
    (first..first + count).collect()
}

/// Writes the code of one function.
struct Writes<'m, 'a> {
    maker: &'m mut Maker<'a>,
    regs: Vec<u16>,
    code: Vec<drip_code::Ins>,
    /// Rows of registers that nothing needs any more
    free: Vec<(Vec<u16>, usize)>,
    /// The register of each node
    nodes: Vec<usize>,
}

impl<'m, 'a> Writes<'m, 'a> {
    fn new(maker: &'m mut Maker<'a>) -> Self {
        Writes {
            maker,
            regs: Vec::new(),
            code: Vec::new(),
            free: Vec::new(),
            nodes: Vec::new(),
        }
    }

    fn op(&mut self, op: Op, a: usize, b: usize, k: i32) {
        // A function with too many registers is thrown away.
        self.code.push(ins(op, a as u8, b as u8, 0, k));
    }

    fn ends(&mut self, op: Op, a: usize, k: i32) {
        self.op(op, a, 0, k);
    }

    fn row(&mut self, slots: &[u16]) -> usize {
        if let Some(at) = self.free.iter().position(|(own, _)| own == slots) {
            return self.free.remove(at).1;
        }
        self.regs.extend(slots);
        self.regs.len() - slots.len()
    }

    fn nodes(&mut self, tree: &Tree) {
        for node in &tree.nodes {
            let slots = self.maker.module.records[node.record].fields.clone();
            let row = self.row(&slots);
            let mut at = row;
            let program = self.maker.program;
            for (field, value) in program.records[node.record].1.iter().zip(&node.fields) {
                let count = self.maker.slots(&field.ty).len();
                self.value(&field.ty, value, &span(at, count));
                at += count;
            }
            let to = self.regs.len();
            self.regs.push(4 + node.record as u16);
            self.op(Op::New, to, row, 0);
            self.free.push((slots, row));
            self.nodes.push(to);
        }
    }

    fn zero(&mut self, to: usize) {
        let ty = self.maker.module.types[usize::from(self.regs[to])];
        match ty {
            Type::Text => self.text(to, ""),
            _ => {
                let op = match ty {
                    Type::Int => Op::Int,
                    Type::Num => Op::Num,
                    Type::Bool => Op::Bool,
                    Type::List(_) => Op::NewL,
                    Type::Map(..) => Op::NewM,
                    Type::Record(_) => Op::NoRow,
                    _ => Op::Nil,
                };
                let k = if op == Op::Num { self.num(0) } else { 0 };
                self.op(op, to, 0, k);
            }
        }
    }

    fn num(&mut self, n: i32) -> i32 {
        self.maker.module.nums.push(n.into());
        self.maker.module.nums.len() as i32 - 1
    }

    fn text(&mut self, to: usize, text: &str) {
        self.maker.module.texts.push(text.into());
        let k = self.maker.module.texts.len() as i32 - 1;
        self.op(Op::Text, to, 0, k);
    }

    /// Puts one item in a new register, with its slots in a record when it has several.
    fn item(&mut self, ty: &Ty, value: &Val) -> (Vec<u16>, usize) {
        let slots = self.maker.slots(ty);
        let row = self.row(&slots);
        self.value(ty, value, &span(row, slots.len()));
        if slots.len() == 1 {
            return (slots, row);
        }
        let one = vec![self.maker.item(slots.clone())];
        let to = self.row(&one);
        self.op(Op::New, to, row, 0);
        self.free.push((slots, row));
        (one, to)
    }

    fn value(&mut self, ty: &Ty, value: &Val, to: &[usize]) {
        match (value, ty) {
            (Val::Int(n), _) => self.op(Op::Int, to[0], 0, *n),
            (Val::Num(n), _) => {
                let k = self.num(*n);
                self.op(Op::Num, to[0], 0, k);
            }
            (Val::Bool(yes), _) => self.op(Op::Bool, to[0], 0, (*yes).into()),
            (Val::Text(text), _) => self.text(to[0], text),
            (Val::List(items), Ty::List(of)) => {
                self.op(Op::NewL, to[0], 0, 0);
                for item in items {
                    let item = self.item(of, item);
                    self.op(Op::Push, to[0], item.1, 0);
                    self.free.push(item);
                }
            }
            (Val::Map(items), Ty::Map(of)) => {
                self.op(Op::NewM, to[0], 0, 0);
                for (key, item) in items {
                    let item = self.item(of, item);
                    let name = self.row(&[TEXT]);
                    self.text(name, key);
                    let set = ins(Op::SetM, to[0] as u8, name as u8, item.1 as u8, 0);
                    self.code.push(set);
                    self.free.push((vec![TEXT], name));
                    self.free.push(item);
                }
            }
            (Val::Maybe(None), _) => to.iter().for_each(|&to| self.zero(to)),
            (Val::Maybe(Some(value)), Ty::Maybe(of)) => {
                let slots = self.maker.slots(of);
                if self.maker.can_be_nil(&slots).is_some() {
                    let row = self.row(&slots);
                    self.value(of, value, &[row]);
                    self.op(Op::Some, to[0], row, 0);
                    self.free.push((slots, row));
                } else {
                    self.op(Op::Bool, to[0], 0, 1);
                    self.value(of, value, &to[1..]);
                }
            }
            (Val::Record(None), _) => self.op(Op::NoRow, to[0], 0, 0),
            (Val::Record(Some(node)), _) => {
                let node = self.nodes[*node];
                self.op(Op::Move, to[0], node, 0);
            }
            (Val::Case(case, values), Ty::Enum(one)) => {
                let (slots, places) = self.maker.layout(*one);
                let held = self.maker.program.enums[*one].held;
                let row = held.then(|| self.row(&slots));
                let own = row.map_or(to.to_vec(), |row| span(row, slots.len()));
                own.iter().for_each(|&to| self.zero(to));
                self.op(Op::Int, own[0], 0, *case as i32);
                // Only the model looks at it, because a release that has no text there loses it.
                if self.maker.program.enums[*one].error && case % 2 == 1 {
                    let said = self.row(&[TEXT]);
                    self.text(said, CASES[*case]);
                    self.op(Op::Some, own[1], said, 0);
                    self.free.push((vec![TEXT], said));
                }
                let types = &self.maker.program.enums[*one].cases[*case].1;
                for ((ty, value), places) in types.iter().zip(values).zip(&places[*case]) {
                    let to: Vec<usize> = places.iter().map(|&at| own[usize::from(at)]).collect();
                    self.value(ty, value, &to);
                }
                if let Some(row) = row {
                    self.op(Op::New, to[0], row, 0);
                    self.free.push((slots, row));
                }
            }
            _ => unreachable!("a value has its type"),
        }
    }
}

/// What the interpreter has, in the words of `show`.
pub fn read(program: &Program, vm: &impl Interpreter, values: &[Value]) -> String {
    let mut reads = Reads {
        maker: Maker::new(program),
        vm,
        seen: Vec::new(),
        out: String::new(),
    };
    reads.value(&program.root, values);
    reads.out
}

struct Reads<'a, I> {
    maker: Maker<'a>,
    vm: &'a I,
    seen: Vec<Row>,
    out: String,
}

impl<I: Interpreter> Reads<'_, I> {
    fn hidden(&self, value: &Value) -> Vec<Value> {
        match value {
            Value::Row(row) => self.vm.row_values(*row).expect("it's there"),
            other => panic!("a record, not {other:?}"),
        }
    }

    fn item(&mut self, ty: &Ty, value: &Value) {
        if self.maker.slots(ty).len() == 1 {
            self.value(ty, std::slice::from_ref(value));
        } else {
            self.value(ty, &self.hidden(value));
        }
    }

    fn value(&mut self, ty: &Ty, values: &[Value]) {
        match (ty, &values[0]) {
            (Ty::Int, Value::Int(n)) => self.out += &format!("{n}"),
            (Ty::Num, Value::Num(n)) => self.out += &format!("{n:.1}"),
            (Ty::Bool, Value::Bool(yes)) => self.out += &format!("{yes}"),
            (Ty::Text, Value::Text(text)) => self.out += &format!("{text:?}"),
            (Ty::List(of), Value::List(items)) => {
                for item in items {
                    self.out.push_str(", ");
                    self.item(of, item);
                }
                self.out.push(']');
            }
            (Ty::Map(of), Value::Map(items)) => {
                for (key, item) in items {
                    let Value::Text(key) = key else {
                        panic!("a key is a text");
                    };
                    self.out += &format!(", {key:?}: ");
                    self.item(of, item);
                }
                self.out.push(']');
            }
            (Ty::Maybe(_) | Ty::Record(_), Value::Nil) => self.out.push('-'),
            (Ty::Maybe(_), Value::Bool(false)) if values.len() > 1 => self.out.push('-'),
            (Ty::Maybe(of), _) => {
                self.out.push('?');
                self.value(
                    of,
                    if values.len() > 1 {
                        &values[1..]
                    } else {
                        values
                    },
                );
            }
            (Ty::Record(record), Value::Row(row)) => {
                let place = self.seen.iter().position(|known| known == row);
                self.out += &format!("#{}", place.unwrap_or(self.seen.len()));
                if place.is_none() {
                    self.seen.push(*row);
                    let values = self.vm.row_values(*row).expect("it's there");
                    let mut rest = &values[..];
                    for field in &self.maker.program.records[*record].1 {
                        self.out += &format!(" {}: ", field.name);
                        let own = self.maker.slots(&field.ty).len();
                        self.value(&field.ty, &rest[..own]);
                        rest = &rest[own..];
                    }
                    self.out.push(';');
                }
            }
            (Ty::Enum(one), first) => {
                let slots = if self.maker.program.enums[*one].held {
                    self.hidden(first)
                } else {
                    values.to_vec()
                };
                let Value::Int(case) = slots[0] else {
                    panic!("an enum starts with its case");
                };
                self.out += &format!("case {case}(");
                let (_, places) = self.maker.layout(*one);
                let types = &self.maker.program.enums[*one].cases[case as usize].1;
                for (ty, places) in types.iter().zip(&places[case as usize]) {
                    let own = places.iter().map(|&at| slots[usize::from(at)].clone());
                    self.value(ty, &own.collect::<Vec<_>>());
                    self.out.push(' ');
                }
                self.out.push(')');
            }
            (ty, value) => panic!("{ty:?} isn't {value:?}"),
        }
    }
}
