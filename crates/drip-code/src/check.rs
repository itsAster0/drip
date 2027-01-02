use crate::host::Now;
use crate::states::{Flow, Room, State, give_away};
use crate::{
    Effect, Exported, Func, Given, Ins, Is, Module, Of, Op, REGISTERS, Scope, ScopeState, Shape,
    Source, Start, Tell, To, Type, Values, Was,
};
use std::collections::HashSet;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, PoisonError};
use std::thread;

/// A module that `check` accepted. Only `check` makes one, so the interpreter can rely on it. Nobody can change it:
///
/// ```compile_fail,E0596
/// let mut checked = drip_code::check(drip_code::Module::default()).unwrap();
/// checked.funcs.clear();
/// ```
#[derive(Clone, Debug)]
pub struct Checked(Module);

impl std::ops::Deref for Checked {
    type Target = Module;
    fn deref(&self) -> &Module {
        &self.0
    }
}

/// Both of these go through the whole function again, so whoever asks keeps the answer.
impl Checked {
    /// Apply a phone's ceiling to a valid release, keeping its dependent bounds valid.
    pub fn for_phone(mut self, cap: u32) -> Self {
        let s = &mut self.0.settings;
        if s.lower {
            s.memory = s.memory.min(cap.max(32 * crate::settings::MB));
            s.pool = s.pool.min(s.memory);
            s.saved = s.saved.min(s.memory);
            s.trim = s.trim.min(s.saved - crate::settings::KB);
        }
        debug_assert!(s.valid());
        self
    }

    /// The state of each register before the instruction `at` of function `func`. `Unset` for all when no way leads there.
    pub fn states(&self, func: usize, at: usize) -> Vec<State> {
        let mut room = Room::default();
        let flow = Flow::new(&self.0, &self.0.funcs[func], &mut room);
        flow.expect("the function was accepted").before(at)
    }

    /// The states while function `func` waits for its `Call` or `CallF` at `at`. One that asks the engine there stands at its instruction, and
    /// [`states`](Self::states) tells its registers. Only of the registers before `a`: the rest belong to
    /// the called function, and what was lent from them is `Unset`.
    pub fn waiting(&self, func: usize, at: usize) -> Vec<State> {
        let ins = self.0.funcs[func].code[at];
        let calls = matches!(ins.op, Op::Call | Op::CallF);
        let row = ins.row().filter(|_| calls).expect("only a call waits");
        let mut regs = self.states(func, at);
        give_away(&mut regs, row);
        regs.truncate(row);
        regs
    }
}

/// Where a module breaks a rule, and which one. `at` is the instruction in `func`. For a mistake in the tables, `func`
/// is 0 and `at` is the place in the table. For one in the bytes, `func` is 0 and `at` is the byte.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Refused {
    pub func: usize,
    pub at: usize,
    pub why: &'static str,
}

pub(crate) type Rule<T = ()> = Result<T, &'static str>;

/// Accepts a module when it keeps every rule in the documentation of this crate.
///
/// Two types are the same when their entries in the table are equal. So two equal entries are one type, but a list of
/// the first and a list of the second are not.
pub fn check(module: Module) -> Result<Checked, Refused> {
    let refused = |func, at| move |why| Refused { func, at, why };
    need(module.settings.valid(), "invalid app limits").map_err(refused(0, 0))?;
    need(
        module.exports.windows(2).all(|w| w[0].name < w[1].name),
        "exports aren't in order",
    )
    .map_err(refused(0, 0))?;
    let most = usize::from(u16::MAX);
    need(module.types.len() <= most, "too many types").map_err(refused(0, module.types.len()))?;
    need(module.records.len() <= most, "too many records")
        .map_err(refused(0, module.records.len()))?;
    need(module.values.len() <= most, "too many types of functions")
        .map_err(refused(0, module.values.len()))?;
    need(module.scopes.len() <= most, "too many scopes")
        .map_err(refused(0, module.scopes.len()))?;
    need(module.shapes.len() <= most, "too many shapes")
        .map_err(refused(0, module.shapes.len()))?;
    for at in 0..module.types.len() {
        type_entry(&module, at).map_err(refused(0, at))?;
    }
    for (at, record) in module.records.iter().enumerate() {
        fields(&module, &record.fields).map_err(refused(0, at))?;
    }
    let mut names = HashSet::new();
    for (at, scope) in module.scopes.iter().enumerate() {
        kind(&module, at, scope).map_err(refused(0, at))?;
        let new = names.insert((scope.parent, &*scope.name));
        need(new, TWICE).map_err(refused(0, at))?;
    }
    // All of these come before any code, because a call relies on the inputs and results of another function.
    for (func, f) in module.funcs.iter().enumerate() {
        shape(&module, f).map_err(refused(func, 0))?;
    }
    names.clear();
    for (at, of) in module.values.iter().enumerate() {
        values(&module, of).map_err(refused(0, at))?;
        // The interpreter takes two that look the same for one type, and calls the functions of one of them.
        let new = of.cases.is_empty() || names.insert((0, &*of.name));
        need(new, TWICE).map_err(refused(0, at))?;
    }
    names.clear();
    for (at, state) in module.states.iter().enumerate() {
        first(&module, state).map_err(refused(0, at))?;
        let new = names.insert((state.scope, &*state.name));
        need(new, TWICE).map_err(refused(0, at))?;
    }
    let scopes = module.scopes.iter().map(|it| (it.parent, &*it.name));
    let mut kinds: HashSet<_> = scopes.collect();
    for (at, was) in module.was.iter().enumerate() {
        let new = match was.of {
            Of::Scope(kind) => {
                let scope = module.scope(kind);
                scope.map(|scope| kinds.insert((scope.parent, &*was.name)))
            }
            Of::State(of) => {
                let state = module.states.get(of as usize);
                let state = state.filter(|state| state.saved.is_some());
                state.map(|state| names.insert((state.scope, &*was.name)))
            }
        };
        let new = new.ok_or("a name from before is of nothing that is saved");
        new.and_then(|new| need(new, TWICE))
            .and_then(|()| turn(&module, was))
            .map_err(refused(0, at))?;
    }
    for (at, shape) in module.shapes.iter().enumerate() {
        saved(&module, shape).map_err(refused(0, at))?;
    }
    for (at, effect) in module.effects.iter().enumerate() {
        asked(&module, effect).map_err(refused(0, at))?;
    }
    for (at, it) in module.tells.iter().enumerate() {
        tell(&module, it).map_err(refused(0, at))?;
    }
    names.clear();
    for (at, it) in module.starts.iter().enumerate() {
        start(&module, it).map_err(refused(0, at))?;
        let new = names.insert((0, &*it.name));
        need(new, TWICE).map_err(refused(0, at))?;
    }
    for (at, it) in module.exports.iter().enumerate() {
        exported(&module, it).map_err(refused(0, at))?;
    }
    let mut fetches = HashSet::new();
    for (at, it) in module.sources.iter().enumerate() {
        source(&module, it).map_err(refused(0, at))?;
        need(fetches.insert(it.fetch), "two sources have the same fetch")
            .map_err(refused(0, at))?;
    }
    for (at, parts) in module.groups.iter().enumerate() {
        group(&module, parts).map_err(refused(0, at))?;
    }
    let all: usize = module.funcs.iter().map(|f| f.code.len()).sum();
    let cores = || thread::available_parallelism().map_or(1, usize::from);
    let threads = if all < LARGE { 1 } else { cores().min(4) };
    code(&module, threads)?;
    Ok(Checked(module))
}

/// So many instructions are worth more than one thread: they take about a millisecond.
const LARGE: usize = 20_000;

/// The code of all functions. No function depends on the code of another one, so threads share them, and an app starts sooner. The refusal is the
/// first one, however many there are.
fn code(module: &Module, threads: usize) -> Result<(), Refused> {
    /// How many functions a thread takes at a time.
    const SOME: usize = 64;
    let next = AtomicUsize::new(0);
    let first: Mutex<Option<Refused>> = Mutex::new(None);
    let work = || {
        let mut room = Room::default();
        loop {
            let from = next.fetch_add(SOME, Ordering::Relaxed);
            let Some(funcs) = module.funcs.get(from..) else {
                return;
            };
            for (func, f) in (from..).zip(funcs.iter().take(SOME)) {
                if let Err((at, why)) = body(module, f, &mut room) {
                    // All functions before this one are taken already, and whoever took them goes through them to the end.
                    next.store(module.funcs.len(), Ordering::Relaxed);
                    let mut first = first.lock().unwrap_or_else(PoisonError::into_inner);
                    if first.as_ref().is_none_or(|it| func < it.func) {
                        *first = Some(Refused { func, at, why });
                    }
                    return;
                }
            }
        }
    };
    thread::scope(|scope| {
        for _ in 1..threads {
            // Without one more thread the others do it all.
            let _ = thread::Builder::new().spawn_scoped(scope, work);
        }
        work();
    });
    let first = first.into_inner().unwrap_or_else(PoisonError::into_inner);
    first.map_or(Ok(()), Err)
}

/// The code of one function, or the instruction that breaks a rule, and which one.
fn body(module: &Module, f: &Func, room: &mut Room) -> Result<(), (usize, &'static str)> {
    for (at, ins) in f.code.iter().enumerate() {
        let place = Place { m: module, f, at };
        place.ins(*ins).map_err(|why| (at, why))?;
    }
    Flow::new(module, f, room).map(|_| ())
}

pub(crate) fn need(ok: bool, why: &'static str) -> Rule {
    if ok { Ok(()) } else { Err(why) }
}

fn type_entry(m: &Module, at: usize) -> Rule {
    let before = |t: u16| {
        let known = m.types[..at].get(usize::from(t)).copied();
        known.ok_or("a type names one that isn't before it")
    };
    match m.types[at] {
        Type::Int | Type::Num | Type::Bool | Type::Text => Ok(()),
        Type::List(item) => before(item).map(drop),
        Type::Map(key, value) => {
            before(value)?;
            let ok = matches!(before(key)?, Type::Int | Type::Bool | Type::Text);
            need(ok, "a map's key isn't Int, Bool or Text")
        }
        Type::Record(r) => need(
            usize::from(r) < m.records.len(),
            "a type names an unknown record",
        ),
        Type::Opt(t) => {
            let ok = matches!(
                before(t)?,
                Type::Text | Type::List(_) | Type::Map(..) | Type::Record(_) | Type::Func(_)
            );
            need(ok, "an Opt isn't of Text, List, Map, Record or Func")
        }
        Type::Scope(kind) => need(m.scope(kind).is_some(), "a type names an unknown scope"),
        Type::Func(of) => need(
            usize::from(of) < m.values.len(),
            "a type names an unknown type of functions",
        ),
    }
}

/// `CallF` believes all of this about whatever function is in a value.
fn values(m: &Module, of: &Values) -> Rule {
    let known = |t: &u16| usize::from(*t) < m.types.len();
    let all = of.inputs.iter().chain(&of.results);
    need(
        all.copied().all(|t| known(&t)),
        "a type of functions has an unknown type",
    )?;
    need(of.results.len() <= 8, "more than 8 results")?;
    need(
        of.lent.len() == of.inputs.len(),
        "lent isn't as long as the inputs",
    )?;
    let lendable = |(lent, t): (&bool, &u16)| !lent || m.can_lend(m.types[usize::from(*t)]);
    need(of.lent.iter().zip(&of.inputs).all(lendable), CANT_LEND)?;
    of.cases.iter().try_for_each(|case| {
        let f = func(m, case.func)?;
        let takes = match case.takes {
            None => &[][..],
            Some(record) => {
                let record = m.records.get(usize::from(record));
                let fields = &record.ok_or("a case takes an unknown record")?.fields;
                need(!fields.is_empty(), "a case takes a record without fields")?;
                fields
            }
        };
        let inputs = &f.regs[..usize::from(f.inputs)];
        let split = inputs.split_at_checked(takes.len());
        let (first, rest) = split.ok_or(OTHER_CASE)?;
        need(m.same(first, takes) && m.same(rest, &of.inputs), OTHER_CASE)?;
        need(m.same(&f.results, &of.results), OTHER_CASE)?;
        let lent = f.lent[takes.len()..].iter().zip(&of.lent);
        let reads = lent.into_iter().all(|(own, lent)| *own || !lent);
        need(reads, "a case changes what is lent to it")
    })
}

const OTHER_CASE: &str = "a case takes or gives something else than its type";

/// The app and another version know these by their names. Two with one name could have different types.
const TWICE: &str = "two of a kind have the same name";

fn fields(m: &Module, fields: &[u16]) -> Rule {
    need(fields.len() <= 256, "a record has more than 256 fields")?;
    let known = fields.iter().all(|&t| usize::from(t) < m.types.len());
    need(known, "a field has an unknown type")
}

fn kind(m: &Module, at: usize, scope: &Scope) -> Rule {
    // The kind before it has the number `at`.
    let outer = usize::from(scope.parent) <= at;
    need(outer, "a scope is inside one that isn't before it")?;
    let plain = |&t: &u16| {
        let t = m.types.get(usize::from(t));
        matches!(t, Some(Type::Int | Type::Bool | Type::Text))
    };
    need(
        scope.key.iter().all(plain),
        "a scope's key isn't Int, Bool or Text",
    )
}

fn tell(m: &Module, tell: &Tell) -> Rule {
    let order = tell.inputs.windows(2).all(|two| two[0].at < two[1].at);
    need(order, "what is told isn't in order")?;
    for input in &tell.inputs {
        let ty = m.types.get(usize::from(input.ty));
        let ty = *ty.ok_or("it tells something of an unknown type")?;
        let fits = input.given.is_none_or(|given| match given {
            Given::Zero => true,
            Given::Int(_) => ty == Type::Int,
            Given::Num(_) => ty == Type::Num,
            Given::Bool(_) => ty == Type::Bool,
            Given::Text(at) => ty == Type::Text && (at as usize) < m.texts.len(),
            Given::Start(at) => ty == Type::Int && (at as usize) < m.starts.len(),
        });
        need(fits, "an input that is the same each time has another type")?;
    }
    match tell.to {
        To::Effect(at) => {
            let effect = m.effects.get(at as usize);
            let effect = effect.ok_or("it tells an unknown effect something")?;
            need(effect.tells, "it tells something to an effect that answers")
        }
        To::Start(at) => {
            let start = m.starts.get(at as usize);
            let start = start.ok_or("it tells an unknown start something")?;
            let f = func(m, start.func)?;
            need(
                !start.after && !start.every,
                "a function that runs by itself is told something",
            )?;
            let own = &f.regs[usize::from(f.inside)..usize::from(f.inputs)];
            let site = usize::from(tell.inputs.first().is_some_and(|it| it.at == 0));
            let (site, told) = tell.inputs.split_at(site);
            need(
                site.iter()
                    .all(|it| m.types[usize::from(it.ty)] == Type::Int),
                "the number for the engine is no Int",
            )?;
            let fits = told.len() == own.len()
                && (told.iter().zip(own).zip(1..)).all(|((it, &ty), at)| {
                    it.at == at && m.types[usize::from(it.ty)] == m.types[usize::from(ty)]
                });
            need(fits, "a start is told other inputs than its function has")
        }
    }
}

fn func(m: &Module, k: u32) -> Rule<&Func> {
    let f = m.funcs.get(k as usize);
    f.ok_or("a table names an unknown function")
}

fn first(m: &Module, state: &ScopeState) -> Rule {
    let known = state.scope == 0 || m.scope(state.scope).is_some();
    need(known, "a state is in an unknown scope")?;
    let f = func(m, state.first)?;
    need(!f.pauses && !f.sets, "a first value pauses or sets state")?;
    need(!f.results.is_empty(), "a state holds nothing")?;
    let takes = match state.scope {
        0 => f.inputs == 0,
        kind => f.inputs == 1 && m.types[usize::from(f.regs[0])] == Type::Scope(kind),
    };
    need(takes, "a first value takes something else than its scope")?;
    if let Some(shape) = state.saved {
        need(m.same(m.shape(shape)?, &f.results), OTHER_SLOTS)?;
    }
    Ok(())
}

/// The engine gives it what is in a file, and takes what comes out for the state.
fn turn(m: &Module, was: &Was) -> Rule {
    let Some(turn) = was.turn else {
        return Ok(());
    };
    let Of::State(state) = was.of else {
        return Err("a scope has no value that could become another one");
    };
    let f = func(m, turn.func)?;
    need(!f.pauses && !f.sets, "a turn pauses or sets state")?;
    need(!f.inside, "a turn is in a scope")?;
    let takes = &f.regs[..usize::from(f.inputs)];
    need(m.same(m.shape(turn.shape)?, takes), OTHER_SLOTS)?;
    let holds = m.holds(&m.states[state as usize]);
    need(m.same(holds, &f.results), OTHER_SLOTS)
}

const OTHER_SLOTS: &str = "a value has other types than its shape";

impl Module {
    /// The slots of this shape.
    fn shape(&self, shape: u16) -> Rule<&[u16]> {
        let shape = self.shapes.get(usize::from(shape));
        Ok(&shape.ok_or("there is no such shape")?.slots)
    }

    /// Two rows of the same types.
    fn same(&self, a: &[u16], b: &[u16]) -> bool {
        let ty = |t: &u16| self.types.get(usize::from(*t));
        a.len() == b.len() && a.iter().zip(b).all(|(a, b)| ty(a) == ty(b))
    }

    /// An item of this type holds a value with these slots.
    fn is_item(&self, item: u16, slots: &[u16]) -> bool {
        match (slots, self.types[usize::from(item)]) {
            ([one], _) => self.same(&[item], &[*one]),
            ([_, _, ..], Type::Record(r)) => self.same(&self.records[usize::from(r)].fields, slots),
            _ => false,
        }
    }
}

/// The slots of a shape are what its parts make of them.
fn saved(m: &Module, shape: &Shape) -> Rule {
    let known = |t: &u16| usize::from(*t) < m.types.len();
    need(shape.slots.iter().all(known), "a shape has an unknown type")?;
    let ty = |t: u16| m.types[usize::from(t)];
    let only = match shape.slots[..] {
        [one] => Some(ty(one)),
        _ => None,
    };
    let fits = match (&shape.is, only) {
        (Is::Plain(name), Some(slot @ (Type::Int | Type::Num | Type::Bool | Type::Text))) => {
            // Rust uses the name to choose how to read a primitive. New types use their slot.
            m.exports.is_empty()
                || match name.as_str() {
                    "int" | "date" | "time" | "duration" => slot == Type::Int,
                    "num" => slot == Type::Num,
                    "bool" => slot == Type::Bool,
                    "text" => slot == Type::Text,
                    _ => true,
                }
        }
        (Is::List(of), Some(Type::List(item))) => m.is_item(item, m.shape(*of)?),
        (Is::Map(key, value), Some(Type::Map(k, v))) => {
            m.same(&[k], m.shape(*key)?) && m.is_item(v, m.shape(*value)?)
        }
        (Is::Maybe(of), _) => {
            let of = m.shape(*of)?;
            let opt = match of {
                [one] if m.can_be_nil(*one) => Some(*one),
                _ => None,
            };
            match (opt, only, &shape.slots[..]) {
                (Some(one), Some(Type::Opt(inner)), _) => m.same(&[inner], &[one]),
                (None, _, [there, rest @ ..]) => ty(*there) == Type::Bool && m.same(rest, of),
                _ => false,
            }
        }
        (Is::Record { fields, .. }, Some(Type::Record(r))) => {
            let mut names = HashSet::new();
            let mut slots = Vec::new();
            for field in fields {
                need(names.insert(&*field.name), TWICE)?;
                let of = m.shape(field.shape)?;
                need(
                    slots.len() + of.len() <= m.records[usize::from(r)].fields.len(),
                    "a shape has other slots than its parts",
                )?;
                slots.extend(of);
                if let Some(default) = field.default {
                    let f = func(m, default)?;
                    let plain = f.inputs == 0 && !f.pauses && !f.sets;
                    need(plain, "a default takes something, pauses or sets state")?;
                    need(m.same(&f.results, of), OTHER_SLOTS)?;
                }
            }
            m.same(&m.records[usize::from(r)].fields, &slots)
        }
        (Is::Enum { error, cases, .. }, _) => {
            let slots = match only {
                Some(Type::Record(r)) => &m.records[usize::from(r)].fields,
                _ => &shape.slots,
            };
            let text = |t: u16| matches!(ty(t), Type::Opt(t) if ty(t) == Type::Text);
            let front = match slots[..] {
                [case, message, ..] if *error => ty(case) == Type::Int && text(message),
                [case, ..] => ty(case) == Type::Int && !error,
                [] => false,
            };
            let mut names = HashSet::new();
            for case in cases {
                need(names.insert(&*case.name), TWICE)?;
                let mut taken: HashSet<u8> = (0..=u8::from(*error)).collect();
                for part in &case.values {
                    let places = part.slots.iter();
                    let of: Option<Vec<u16>> = places
                        .map(|&at| slots.get(usize::from(at)).copied())
                        .collect();
                    let of = of.ok_or("a case has a value outside of its enum")?;
                    need(m.same(&of, m.shape(part.shape)?), OTHER_SLOTS)?;
                    let free = part.slots.iter().all(|&at| taken.insert(at));
                    need(free, "a case has two values in one place")?;
                }
            }
            front
        }
        _ => false,
    };
    need(fits, "a shape has other slots than its parts")
}

fn asked(m: &Module, effect: &Effect) -> Rule {
    let all = effect.inputs.iter().chain(&effect.results);
    let known = all.copied().all(|t| usize::from(t) < m.types.len());
    need(known, "an effect has an unknown type")?;
    need(effect.results.len() <= 8, "more than 8 results")?;
    let quiet = !effect.tells || (effect.inputs.is_empty() && effect.results.is_empty());
    need(quiet, "an effect that only tells has inputs or results")
}

fn start(m: &Module, start: &Start) -> Rule {
    let f = func(m, start.func)?;
    let alone = f.inputs == u8::from(f.inside) && f.results.is_empty();
    need(
        !(start.after || start.every) || alone,
        "a function that runs by itself takes or gives something",
    )?;
    need(
        !(start.after && start.every),
        "a function runs after events and all the time",
    )
}

fn exported(m: &Module, exp: &Exported) -> Rule {
    need(!exp.name.is_empty(), "an export has no name")?;
    let start = m
        .starts
        .get(exp.start as usize)
        .ok_or("an export names an unknown start")?;
    need(
        !start.after && !start.every,
        "an export start runs by itself",
    )?;
    let f = func(m, start.func)?;
    need(
        !f.inside && f.results.is_empty(),
        "an export start is inside a scope or has direct results",
    )?;
    let mut param_names = HashSet::new();
    let mut input_slots = Vec::new();
    for (name, shape) in &exp.inputs {
        need(!name.is_empty(), "an export input has no name")?;
        need(param_names.insert(name.as_str()), TWICE)?;
        let slots = m.shape(*shape)?;
        need(
            input_slots.len() + slots.len() <= usize::from(f.inputs),
            OTHER_SLOTS,
        )?;
        input_slots.extend(slots);
    }
    need(
        m.same(&f.regs[..usize::from(f.inputs)], &input_slots),
        "an export's inputs don't match its start",
    )?;
    let res_slots = match exp.result {
        Some(shape) => m.shape(shape)?,
        None => &[],
    };
    let err_slots = match exp.error {
        Some(shape) => {
            let entry = m
                .shapes
                .get(usize::from(shape))
                .ok_or("a shape names an unknown shape")?;
            need(
                matches!(entry.is, Is::Enum { error: true, .. }),
                "an export's error shape isn't an error enum",
            )?;
            Some(entry.slots.as_slice())
        }
        None => None,
    };
    let mut gave = 0usize;
    for ins in &f.code {
        if ins.op != Op::Ask {
            continue;
        }
        let Some(effect) = usize::try_from(ins.k).ok().and_then(|k| m.effects.get(k)) else {
            continue;
        };
        if effect.name != crate::needs::WORKER_GAVE {
            continue;
        }
        gave += 1;
        need(
            !effect.tells && effect.results.is_empty(),
            "an export must wait for worker.gave without results",
        )?;
        match err_slots {
            Some(err) => {
                let want_len = 1 + err.len() + res_slots.len();
                need(
                    effect.inputs.len() == want_len
                        && m.types[usize::from(effect.inputs[0])] == Type::Bool
                        && m.same(&effect.inputs[1..1 + err.len()], err)
                        && m.same(&effect.inputs[1 + err.len()..], res_slots),
                    "an export's result doesn't match worker.gave",
                )?;
            }
            None => {
                need(
                    m.same(&effect.inputs, res_slots),
                    "an export's result doesn't match worker.gave",
                )?;
            }
        }
    }
    need(
        gave > 0 || !f.code.iter().any(|ins| ins.op == Op::Ret),
        "an export start returns without asking worker.gave",
    )
}

/// The engine sets these states itself, so they have to hold what it puts there.
fn source(m: &Module, source: &Source) -> Rule {
    let state = |at: u32| {
        let state = m.states.get(at as usize);
        state.ok_or("a source names an unknown state")
    };
    let kind = state(source.value)?.scope;
    need(state(source.error)?.scope == kind, APART)?;
    let holds = |at: u32, want: &[Type]| {
        let state = state(at)?;
        need(state.scope == kind, APART)?;
        let holds = m.holds(state).iter().map(|&t| m.types[usize::from(t)]);
        need(
            holds.eq(want.iter().copied()),
            "a state of a source has the wrong type",
        )
    };
    holds(source.updated, &[Type::Bool, Type::Int])?;
    holds(source.old, &[Type::Bool])?;
    holds(source.loading, &[Type::Bool])?;
    for at in [source.fresh, source.keep].into_iter().flatten() {
        holds(at, &[Type::Int])?;
    }
    for at in source.seen_updated.iter() {
        holds(*at, &[Type::Bool, Type::Int])?;
    }
    for at in source.seen_loading.iter() {
        holds(*at, &[Type::Bool])?;
    }
    let starts = |at: u32| {
        let start = m.starts.get(at as usize);
        let start = start.ok_or("a source names an unknown start")?;
        need(!start.after, "a start of a source runs after events")?;
        Ok(&m.funcs[start.func as usize])
    };
    let fetch = starts(source.fetch)?;
    let own = match kind {
        0 => fetch.inputs == 0,
        _ => {
            let scope = fetch.regs.first().map(|&t| m.types[usize::from(t)]);
            fetch.inside && fetch.inputs == 1 && scope == Some(Type::Scope(kind))
        }
    };
    need(own, APART)?;
    let failed = fetch.results.first();
    let says = failed.is_some_and(|&t| m.types[usize::from(t)] == Type::Bool);
    need(says, "a fetch doesn't say whether it failed")?;
    source.changed.iter().try_for_each(|&at| {
        let f = starts(at)?;
        let alone = f.inputs == u8::from(f.inside) && f.results.is_empty();
        need(
            alone,
            "what runs after a new answer takes or gives something",
        )
    })
}

const APART: &str = "the parts of a source aren't in one scope";

fn group(m: &Module, parts: &[u32]) -> Rule {
    need(!parts.is_empty(), "a group is empty")?;
    parts.iter().try_for_each(|&k| {
        let failed = func(m, k)?.results.first();
        let ok = failed.is_some_and(|&t| m.types[usize::from(t)] == Type::Bool);
        need(ok, "a part of a group doesn't say whether it failed")
    })
}

fn shape(m: &Module, f: &Func) -> Rule {
    let known = |t: &u16| usize::from(*t) < m.types.len();
    need(f.regs.len() <= REGISTERS, "more than 4096 registers")?;
    need(f.regs.iter().all(known), "a register has an unknown type")?;
    need(f.results.len() <= 8, "more than 8 results")?;
    need(f.results.iter().all(known), "a result has an unknown type")?;
    need(
        usize::from(f.inputs) <= f.regs.len(),
        "more inputs than registers",
    )?;
    need(
        f.lent.len() == usize::from(f.inputs),
        "lent isn't as long as the inputs",
    )?;
    let lendable = |(lent, t): (&bool, &u16)| !lent || m.can_lend(m.types[usize::from(*t)]);
    need(f.lent.iter().zip(&f.regs).all(lendable), CANT_LEND)?;
    let scoped = || f.inputs > 0 && matches!(m.types[usize::from(f.regs[0])], Type::Scope(_));
    need(
        !f.inside || scoped(),
        "a function is inside something else than a scope",
    )?;
    let last = f.code.last().map(|ins| ins.op);
    let ends = matches!(
        last,
        Some(Op::Ret | Op::Stop | Op::Quit | Op::Back | Op::Jump)
    );
    need(ends, "the code can run past its end")
}

const CANT_LEND: &str = "something else than a list, a map or an Opt of one is lent";

const OUTSIDE: &str = "k is outside its table";

/// `k` as a place in a table of `len` things.
fn index(k: i32, len: usize) -> Rule<usize> {
    let k = usize::try_from(k).ok().filter(|&k| k < len);
    k.ok_or(OUTSIDE)
}

const WRONG: &str = "a register has the wrong type";
const NO_NUMBER: &str = "something is added to what isn't a number";
const NO_SIGN: &str = "c is neither 0 for adding nor 1 for taking away";
const NO_SETS: &str = "a function changes state and doesn't say so";
const NO_PAUSES: &str = "a function pauses and doesn't say so";

struct Place<'a> {
    m: &'a Module,
    f: &'a Func,
    at: usize,
}

impl Place<'_> {
    /// `r` is wider than a register number, so that `b + 1` can't start again at 0.
    fn ty(&self, r: usize) -> Rule<Type> {
        let t = self.f.regs.get(r).ok_or("there is no such register")?;
        Ok(self.m.types[usize::from(*t)])
    }

    fn is(&self, r: u8, want: Type) -> Rule {
        need(self.ty(r.into())? == want, WRONG)
    }

    fn all(&self, regs: &[u8], want: Type) -> Rule {
        regs.iter().try_for_each(|&r| self.is(r, want))
    }

    /// What is added to a value of type `t`.
    fn number(&self, r: u8, t: u16) -> Rule {
        let is_number = matches!(self.m.types[usize::from(t)], Type::Int | Type::Num);
        need(is_number, NO_NUMBER)?;
        self.holds(r, t)
    }

    /// `r` has the type with this number.
    fn holds(&self, r: u8, t: u16) -> Rule {
        self.is(r, self.m.types[usize::from(t)])
    }

    /// `first`, `first + 1`, .. have these types.
    fn all_of(&self, first: usize, types: &[Type]) -> Rule {
        types
            .iter()
            .enumerate()
            .try_for_each(|(i, &t)| need(self.ty(first + i)? == t, WRONG))
    }

    /// The same for types by their numbers.
    fn row(&self, first: usize, types: &[u16]) -> Rule {
        types.iter().enumerate().try_for_each(|(i, &t)| {
            let same = self.ty(first + i)? == self.m.types[usize::from(t)];
            need(same, WRONG)
        })
    }

    /// The kind of the scope in `r`.
    fn scope(&self, r: u8) -> Rule<u16> {
        match self.ty(r.into())? {
            Type::Scope(kind) => Ok(kind),
            _ => Err("a register isn't a scope"),
        }
    }

    /// `r` is a scope of this kind. For the app, `r` says nothing.
    fn of_kind(&self, r: u8, kind: u16) -> Rule {
        need(kind == 0 || self.scope(r)? == kind, WRONG)
    }

    fn state(&self, k: i32) -> Rule<&ScopeState> {
        Ok(&self.m.states[index(k, self.m.states.len())?])
    }

    fn may(&self, pauses: bool, sets: bool) -> Rule {
        need(self.f.pauses || !pauses, NO_PAUSES)?;
        need(self.f.sets || !sets, NO_SETS)
    }

    /// The function here may do all that this one may.
    fn may_all(&self, f: &Func) -> Rule {
        self.may(f.pauses, f.sets)
    }

    fn list(&self, r: u8) -> Rule<u16> {
        match self.ty(r.into())? {
            Type::List(item) => Ok(item),
            _ => Err("a register isn't a list"),
        }
    }

    fn map(&self, r: u8) -> Rule<(u16, u16)> {
        match self.ty(r.into())? {
            Type::Map(key, value) => Ok((key, value)),
            _ => Err("a register isn't a map"),
        }
    }

    fn opt(&self, r: u8) -> Rule<u16> {
        match self.ty(r.into())? {
            Type::Opt(t) => Ok(t),
            _ => Err("a register isn't an Opt"),
        }
    }

    /// The type of the functions in `r`.
    fn values(&self, r: u8) -> Rule<&Values> {
        match self.ty(r.into())? {
            Type::Func(at) => Ok(&self.m.values[usize::from(at)]),
            _ => Err("a register isn't a function"),
        }
    }

    fn fields(&self, r: u8) -> Rule<&[u16]> {
        match self.ty(r.into())? {
            Type::Record(at) => Ok(&self.m.records[usize::from(at)].fields),
            _ => Err("a register isn't a record"),
        }
    }

    /// The type of field `k` of the records in the list `r`.
    fn item_field(&self, r: u8, k: i32) -> Rule<u16> {
        match self.m.types[usize::from(self.list(r)?)] {
            Type::Record(at) => {
                let fields = &self.m.records[usize::from(at)].fields;
                Ok(fields[index(k, fields.len())?])
            }
            _ => Err("a list isn't of records"),
        }
    }

    fn holds_texts(&self, r: u8) -> Rule {
        let item = self.m.types[usize::from(self.list(r)?)];
        need(item == Type::Text, "a list isn't of texts")
    }

    fn forward(&self, k: i32) -> Rule {
        let ok = index(k, self.f.code.len()).is_ok_and(|k| k > self.at);
        need(ok, "a jump doesn't go forward to an instruction")
    }

    fn back(&self, k: i32) -> Rule {
        let ok = usize::try_from(k).is_ok_and(|k| k <= self.at);
        need(ok, "a loop doesn't go back to an instruction")
    }

    fn ins(&self, ins: Ins) -> Rule {
        use Type::{Bool, Int, Num, Text};
        let Ins { op, a, b, c, k } = ins;
        let m = self.m;
        if let Some((to, from)) = ins.moves() {
            let t = self.ty(from)?;
            let lends = matches!(op, Op::Lend | Op::LendW);
            need(!lends || m.can_lend(t), CANT_LEND)?;
            return need(self.ty(to)? == t, WRONG);
        }
        let first = ins.row().unwrap_or(0);
        match op {
            Op::Int => self.is(a, Int),
            Op::IntK => {
                index(k, m.ints.len())?;
                self.is(a, Int)
            }
            Op::Num => {
                index(k, m.nums.len())?;
                self.is(a, Num)
            }
            Op::Bool => {
                need(k == 0 || k == 1, "a Bool isn't 0 or 1")?;
                self.is(a, Bool)
            }
            Op::Text => {
                index(k, m.texts.len())?;
                self.is(a, Text)
            }
            Op::Move | Op::Take | Op::Lend | Op::MoveW | Op::TakeW | Op::LendW => {
                unreachable!("it only moves something")
            }

            Op::AddI | Op::SubI | Op::MulI | Op::DivI | Op::RemI => self.all(&[a, b, c], Int),
            Op::AddIK | Op::MulIK => self.all(&[a, b], Int),
            Op::RemIK => {
                need(k > 0, "k of RemIK isn't above 0")?;
                self.all(&[a, b], Int)
            }

            Op::AddN | Op::SubN | Op::MulN | Op::DivN | Op::RemN | Op::MulAddN => {
                self.all(&[a, b, c], Num)
            }
            Op::ToNum => {
                self.is(a, Num)?;
                self.is(b, Int)
            }
            Op::Floor => {
                self.is(a, Int)?;
                self.is(b, Num)
            }
            Op::ScaleN => {
                self.all(&[a, c], Num)?;
                self.is(b, Int)
            }

            Op::EqI => {
                let t = self.ty(b.into())?;
                let plain = matches!(t, Int | Bool | Type::Scope(_));
                need(plain, "EqI isn't of Int, Bool or Scope")?;
                self.is(c, t)?;
                self.is(a, Bool)
            }
            Op::LtI | Op::LeI => {
                self.is(a, Bool)?;
                self.all(&[b, c], Int)
            }
            Op::EqN | Op::LtN | Op::LeN => {
                self.is(a, Bool)?;
                self.all(&[b, c], Num)
            }
            Op::EqT | Op::LtT => {
                self.is(a, Bool)?;
                self.all(&[b, c], Text)
            }
            Op::EqR => {
                self.fields(b)?;
                self.is(c, self.ty(b.into())?)?;
                self.is(a, Bool)
            }
            Op::Not => self.all(&[a, b], Bool),

            Op::Jump => self.forward(k),
            Op::Back => self.back(k),
            Op::JumpIf | Op::JumpNot => {
                self.forward(k)?;
                self.is(a, Bool)
            }
            Op::JumpLtI | Op::JumpLeI => {
                self.forward(k)?;
                self.all(&[a, b], Int)
            }
            Op::JumpLtIK => {
                self.forward(k)?;
                self.is(a, Int)
            }
            Op::Loop => {
                self.back(k)?;
                self.all(&[a, b], Int)
            }

            Op::Some => self.holds(b, self.opt(a)?),
            Op::Nil => self.opt(a).map(drop),
            Op::JumpNil => {
                self.forward(k)?;
                self.holds(a, self.opt(b)?)
            }

            Op::Call | Op::Ask | Op::Tell | Op::Single | Op::Together | Op::Open | Op::Forget => {
                let row = m.row(ins).ok_or(OUTSIDE)?;
                let k = k as usize;
                let answers = op != Op::Ask || !m.effects[k].tells;
                need(answers, "it waits for an effect that only tells")?;
                self.ty(first)?;
                self.all_of(first, &row.results)?;
                self.all_of(first + row.before_inputs(), &row.inputs)?;
                let pauses = !matches!(op, Op::Call | Op::Tell | Op::Open | Op::Forget);
                // Opening one of many closes nothing and changes no state, so what draws may do it.
                let opens = op == Op::Open && !m.scopes[k - 1].many;
                self.may(pauses, opens || op == Op::Forget)?;
                match op {
                    Op::Call => self.may_all(&m.funcs[k]),
                    Op::Single => self.may_all(&m.funcs[m.starts[k].func as usize]),
                    Op::Together => m.groups[k]
                        .iter()
                        .try_for_each(|&f| self.may_all(&m.funcs[f as usize])),
                    _ => Ok(()),
                }
            }
            Op::NewF => {
                let case = self.values(a)?.case(k).ok_or(OUTSIDE)?;
                case.takes.map_or(Ok(()), |record| {
                    self.row(first, &m.records[usize::from(record)].fields)
                })
            }
            Op::CallF => {
                let row = m.row(ins).ok_or(OUTSIDE)?;
                self.all_of(first, &row.results)?;
                self.all_of(first + row.before_inputs(), &row.inputs)
            }
            Op::Ret => self.row(a.into(), &self.f.results),
            Op::Stop => Ok(()),

            Op::GetS => {
                let state = self.state(k)?;
                self.of_kind(b, state.scope)?;
                self.row(a.into(), m.holds(state))
            }
            Op::SetS => {
                let state = self.state(k)?;
                self.may(false, true)?;
                self.of_kind(b, state.scope)?;
                self.row(a.into(), m.holds(state))
            }
            Op::AddS => {
                let state = self.state(k)?;
                self.may(false, true)?;
                self.of_kind(b, state.scope)?;
                need(c <= 1, NO_SIGN)?;
                let [ty] = *m.holds(state) else {
                    return Err(NO_NUMBER);
                };
                self.number(a, ty)
            }
            Op::KeyS => {
                let kind = self.scope(b)?;
                let key = &m.scope(kind).expect("the types are right").key;
                self.holds(a, key[index(k, key.len())?])
            }
            Op::Outer => {
                let kind = self.scope(b)?;
                let outer = m.scope(kind).expect("the types are right").parent;
                need(outer != 0, "a scope is right inside the app")?;
                self.is(a, Type::Scope(outer))
            }
            Op::Current => {
                let kind = u16::try_from(k).map_err(|_| OUTSIDE)?;
                self.of_kind(b, m.scope(kind).ok_or(OUTSIDE)?.parent)?;
                self.all_of(a.into(), &[Bool, Type::Scope(kind)])
            }
            Op::Now => match Now::of(k).ok_or(OUTSIDE)? {
                Now::Clock => self.is(a, Int),
                Now::Int => self.all(&[a, b, c], Int),
                Now::Num => self.is(a, Num),
            },
            Op::Close => {
                self.may(false, true)?;
                self.scope(a).map(drop)
            }
            Op::Undo | Op::Quit => self.may(false, true),

            Op::New => self.row(first, self.fields(a)?),
            Op::NoRow => {
                let ty = self.ty(a.into())?;
                let zero = matches!(ty, Type::Record(_) | Type::Scope(_) | Type::Func(_));
                need(zero, "a register isn't a record, a scope or a function")
            }
            Op::GetF => {
                let fields = self.fields(b)?;
                self.holds(a, fields[index(k, fields.len())?])
            }
            Op::SetF => {
                self.may(false, true)?;
                let fields = self.fields(a)?;
                self.holds(b, fields[index(k, fields.len())?])
            }
            Op::AddF => {
                self.may(false, true)?;
                let fields = self.fields(a)?;
                need(c <= 1, NO_SIGN)?;
                self.number(b, fields[index(k, fields.len())?])
            }

            Op::NewL => self.list(a).map(drop),
            Op::LenL => {
                self.list(b)?;
                self.is(a, Int)
            }
            Op::GetL => {
                self.holds(a, self.list(b)?)?;
                self.is(c, Int)
            }
            Op::TryL => {
                self.forward(k)?;
                self.holds(a, self.list(b)?)?;
                self.is(c, Int)
            }
            Op::GetLF => {
                self.holds(a, self.item_field(b, k)?)?;
                self.is(c, Int)
            }
            Op::Each => {
                self.back(k)?;
                self.holds(a, self.list(b)?)?;
                self.is(c, Int)
            }
            Op::SumF => {
                self.holds(a, self.item_field(b, k)?)?;
                let number = matches!(self.ty(a.into())?, Int | Num);
                need(number, "SumF isn't of Int or Num")
            }
            Op::SetL | Op::Insert => {
                self.holds(c, self.list(a)?)?;
                self.is(b, Int)
            }
            Op::Push => self.holds(b, self.list(a)?),
            Op::RemoveL => {
                self.list(a)?;
                self.is(b, Int)
            }

            Op::Append => {
                self.list(a)?;
                self.is(b, self.ty(a.into())?)
            }
            Op::SortL => {
                let places = self.m.types[usize::from(self.list(a)?)];
                need(places == Int, "SortL doesn't give a list of Int")?;
                let item = self.m.types[usize::from(self.list(b)?)];
                need(
                    matches!(item, Int | Num | Text),
                    "SortL isn't of Int, Num or Text",
                )
            }

            Op::NewM => self.map(a).map(drop),
            Op::LenM => {
                self.map(b)?;
                self.is(a, Int)
            }
            Op::TryM => {
                self.forward(k)?;
                let (key, value) = self.map(b)?;
                self.holds(a, value)?;
                self.holds(c, key)
            }
            Op::SetM => {
                let (key, value) = self.map(a)?;
                self.holds(b, key)?;
                self.holds(c, value)
            }
            Op::RemoveM => self.holds(b, self.map(a)?.0),
            Op::KeyM => {
                self.holds(a, self.map(b)?.0)?;
                self.is(c, Int)
            }

            Op::Join => self.all(&[a, b, c], Text),
            Op::JoinL => {
                self.holds_texts(b)?;
                self.all(&[a, c], Text)
            }
            Op::LenT => {
                self.is(a, Int)?;
                self.is(b, Text)
            }
            Op::IntT => {
                self.is(a, Text)?;
                self.is(b, Int)
            }
            Op::NumT => {
                self.is(a, Text)?;
                self.is(b, Num)
            }
            Op::FindT => {
                self.is(a, Int)?;
                self.all(&[b, c], Text)
            }
            Op::CutT => {
                self.all(&[a, b], Text)?;
                self.is(c, Int)?;
                need(self.ty(usize::from(c) + 1)? == Int, WRONG)
            }
            Op::SplitT => {
                self.holds_texts(a)?;
                self.all(&[b, c], Text)
            }
            Op::CharT => {
                self.is(a, Text)?;
                self.is(b, Int)
            }
            Op::CodesT => {
                need(self.m.types[usize::from(self.list(a)?)] == Int, WRONG)?;
                self.is(b, Text)
            }
            Op::ReadN => {
                self.is(a, Num)?;
                self.is(b, Text)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Place;
    use crate::states::NOT_SET;
    use crate::{Case, Field, FuncCase, Input, OPS, Part, Record, Row, Was};

    fn ins(op: Op, a: u8, b: u8, c: u8, k: i32) -> Ins {
        Ins { op, a, b, c, k }
    }

    // The registers of function 0 below.
    const LIST_IN: u8 = 0;
    const MAP_IN: u8 = 1;
    const INT: u8 = 2;
    const TEXT: u8 = 3;
    const NUM: u8 = 4;
    const BOOL: u8 = 5;
    const LIST: u8 = 6;
    const MAP: u8 = 7;
    const REC: u8 = 8;
    const REC2: u8 = 9;
    const OPT: u8 = 10;
    const INT2: u8 = 11;
    const RECS: u8 = 12;
    const OPT_LIST: u8 = 13;
    /// The result of a call of function 1. Its inputs, an Int and a Text, are the next two.
    const CALL: u8 = 14;
    const LIST2: u8 = 17;
    const ACCOUNT: u8 = 18;
    /// A scope inside an account.
    const TERM: u8 = 19;
    /// A Bool and a term.
    const FOUND: u8 = 20;
    /// A term, then the account and the Text that it's opened with.
    const OPENED: u8 = 22;
    /// A Bool and a Text, then the Text that the effect takes.
    const ASKED: u8 = 25;
    /// Two times a Bool, then two times an Int.
    const BOTH: u8 = 28;
    const INTS: u8 = 32;
    /// One of `values[0]`.
    const FN: u8 = 33;
    /// The result of a call of one, a Num. Then the function and its input, an Int.
    const CALLF: u8 = 34;
    /// Any register, then the Text and the list for `tells[0]`.
    const TELL: u8 = CALL + 1;
    const FROM: u8 = 37;
    /// The last one, an Int like `FROM`.
    const TO: u8 = 38;

    const JUMP: &str = "a jump doesn't go forward to an instruction";
    const LOOP: &str = "a loop doesn't go back to an instruction";
    const TABLE: &str = "k is outside its table";
    /// Sets every register that isn't an input.
    fn setup() -> Vec<Ins> {
        vec![
            ins(Op::Int, INT, 0, 0, 0),
            ins(Op::Text, TEXT, 0, 0, 0),
            ins(Op::Num, NUM, 0, 0, 0),
            ins(Op::Bool, BOOL, 0, 0, 0),
            ins(Op::NewL, LIST, 0, 0, 0),
            ins(Op::NewM, MAP, 0, 0, 0),
            ins(Op::NoRow, REC, 0, 0, 0),
            ins(Op::NoRow, REC2, 0, 0, 0),
            ins(Op::Nil, OPT, 0, 0, 0),
            ins(Op::Int, INT2, 0, 0, 0),
            ins(Op::NewL, RECS, 0, 0, 0),
            ins(Op::Nil, OPT_LIST, 0, 0, 0),
            ins(Op::Num, CALL, 0, 0, 0),
            ins(Op::Int, CALL + 1, 0, 0, 0),
            ins(Op::Text, CALL + 2, 0, 0, 0),
            ins(Op::NewL, LIST2, 0, 0, 0),
            ins(Op::NoRow, ACCOUNT, 0, 0, 0),
            ins(Op::NoRow, TERM, 0, 0, 0),
            ins(Op::Bool, FOUND, 0, 0, 0),
            ins(Op::NoRow, FOUND + 1, 0, 0, 0),
            ins(Op::NoRow, OPENED, 0, 0, 0),
            ins(Op::NoRow, OPENED + 1, 0, 0, 0),
            ins(Op::Text, OPENED + 2, 0, 0, 0),
            ins(Op::Bool, ASKED, 0, 0, 0),
            ins(Op::Text, ASKED + 1, 0, 0, 0),
            ins(Op::Text, ASKED + 2, 0, 0, 0),
            ins(Op::Bool, BOTH, 0, 0, 0),
            ins(Op::Bool, BOTH + 1, 0, 0, 0),
            ins(Op::Int, BOTH + 2, 0, 0, 0),
            ins(Op::Int, BOTH + 3, 0, 0, 0),
            ins(Op::NewL, INTS, 0, 0, 0),
            ins(Op::NoRow, FN, 0, 0, 0),
            ins(Op::Num, CALLF, 0, 0, 0),
            ins(Op::NoRow, CALLF + 1, 0, 0, 0),
            ins(Op::Int, CALLF + 2, 0, 0, 0),
            ins(Op::Int, FROM, 0, 0, 0),
            ins(Op::Int, TO, 0, 0, 0),
        ]
    }

    fn told(at: u16, ty: u16, given: Option<Given>) -> Input {
        Input { at, ty, given }
    }

    /// How many functions there are in `with`.
    const FUNCS: u32 = 8;

    /// The place of the instruction in `with`, and the one after it, which is the last.
    const AT: usize = 37;
    const HERE: i32 = AT as i32;
    const NEXT: i32 = HERE + 1;

    /// The instruction comes after `setup` in function 0.
    fn with(one: Ins) -> Module {
        let mut code = setup();
        code.extend([one, ins(Op::Stop, 0, 0, 0, 0)]);
        Module {
            settings: Default::default(),
            exports: Vec::new(),
            types: vec![
                Type::Int,
                Type::Num,
                Type::Bool,
                Type::Text,
                Type::List(3),
                Type::Map(3, 1),
                Type::Record(0),
                Type::Record(1),
                Type::Opt(3),
                Type::List(6),
                Type::Opt(4),
                Type::Scope(1),
                Type::Scope(2),
                Type::List(0),
                Type::Func(0),
            ],
            records: vec![record(vec![0, 3]), record(vec![3, 0]), record(vec![3])],
            // Both take an Int and give a Num. The second one takes a Text along.
            values: vec![Values {
                name: String::new(),
                inputs: vec![0],
                lent: vec![false],
                results: vec![1],
                cases: vec![case(6, None), case(7, Some(2))],
            }],
            scopes: vec![
                Scope {
                    name: "Account".into(),
                    parent: 0,
                    key: vec![3, 0],
                    many: false,
                },
                Scope {
                    name: "Term".into(),
                    parent: 1,
                    key: vec![3],
                    many: false,
                },
            ],
            // A Text and a Num of the account, and an Int of the app
            states: vec![state(1, "login", 4), state(0, "count", 5)],
            shapes: vec![],
            effects: vec![
                Effect {
                    name: "http.get".into(),
                    tells: false,
                    inputs: vec![3],
                    results: vec![2, 3],
                },
                Effect {
                    name: "draw.text".into(),
                    tells: true,
                    inputs: vec![],
                    results: vec![],
                },
            ],
            // Only the Text and the list are in registers.
            tells: vec![Tell {
                to: To::Effect(1),
                inputs: vec![
                    told(0, 0, Some(Given::Int(7))),
                    told(1, 3, None),
                    told(5, 2, Some(Given::Bool(true))),
                    told(300, 4, None),
                ],
            }],
            starts: vec![Start {
                name: "sign_in".into(),
                func: 1,
                after: false,
                every: false,
            }],
            sources: vec![],
            groups: vec![vec![3, 3]],
            was: vec![],
            ints: vec![1 << 40],
            nums: vec![0.5],
            texts: vec!["a".into()],
            funcs: vec![
                Func {
                    inputs: 2,
                    lent: vec![true, true],
                    results: vec![3],
                    regs: vec![
                        4, 5, 0, 3, 1, 2, 4, 5, 6, 7, 8, 0, 9, 10, 1, 0, 3, 4, 11, 12, 2, 12, 12,
                        11, 3, 2, 3, 3, 2, 2, 0, 0, 13, 14, 1, 14, 0, 0, 0,
                    ],
                    code,
                    pauses: true,
                    sets: true,
                    inside: false,
                },
                Func {
                    inputs: 2,
                    lent: vec![false, false],
                    results: vec![1],
                    regs: vec![0, 3, 1],
                    code: vec![ins(Op::Num, 2, 0, 0, 0), ins(Op::Ret, 2, 0, 0, 0)],
                    ..only(&[], &[])
                },
                only(&[], &[]),
                only(&[0], &[2]),
                only(&[11], &[3, 1]),
                only(&[], &[0]),
                only(&[0], &[1]),
                only(&[3, 0], &[1]),
            ],
        }
    }

    fn case(func: u32, takes: Option<u16>) -> FuncCase {
        FuncCase { func, takes }
    }

    fn record(fields: Vec<u16>) -> Record {
        let name = String::new();
        Record { name, fields }
    }

    fn state(scope: u16, name: &str, first: u32) -> ScopeState {
        ScopeState {
            scope,
            name: name.into(),
            means: String::new(),
            saved: None,
            private: false,
            place: Place::Files,
            first,
        }
    }

    /// A function that ends right away, with these inputs and results.
    fn only(inputs: &[u16], results: &[u16]) -> Func {
        Func {
            inputs: inputs.len() as u8,
            lent: vec![false; inputs.len()],
            results: results.to_vec(),
            regs: inputs.to_vec(),
            code: vec![ins(Op::Stop, 0, 0, 0, 0)],
            pauses: false,
            sets: false,
            inside: false,
        }
    }

    fn why(m: Module) -> &'static str {
        check(m).expect_err("it was accepted").why
    }

    /// One good instruction for each `Op`, and which of `a`, `b` and `c` are registers.
    fn good() -> Vec<(Ins, &'static str)> {
        vec![
            (ins(Op::Int, INT, 0, 0, -5), "a"),
            (ins(Op::IntK, INT, 0, 0, 0), "a"),
            (ins(Op::Num, NUM, 0, 0, 0), "a"),
            (ins(Op::Bool, BOOL, 0, 0, 1), "a"),
            (ins(Op::Text, TEXT, 0, 0, 0), "a"),
            (ins(Op::Move, LIST, LIST_IN, 0, 0), "ab"),
            (ins(Op::Take, LIST, LIST2, 0, 0), "ab"),
            (ins(Op::Lend, LIST, LIST_IN, 0, 0), "ab"),
            (Ins::wide(Op::MoveW, LIST.into(), LIST_IN.into()), ""),
            (Ins::wide(Op::TakeW, LIST.into(), LIST2.into()), ""),
            (Ins::wide(Op::LendW, LIST.into(), LIST_IN.into()), ""),
            (ins(Op::AddI, INT, INT, INT2, 0), "abc"),
            (ins(Op::SubI, INT, INT, INT2, 0), "abc"),
            (ins(Op::MulI, INT, INT, INT2, 0), "abc"),
            (ins(Op::DivI, INT, INT, INT2, 0), "abc"),
            (ins(Op::RemI, INT, INT, INT2, 0), "abc"),
            (ins(Op::AddIK, INT, INT2, 0, -1), "ab"),
            (ins(Op::MulIK, INT, INT2, 0, -1), "ab"),
            (ins(Op::RemIK, INT, INT2, 0, 1), "ab"),
            (ins(Op::AddN, NUM, NUM, NUM, 0), "abc"),
            (ins(Op::SubN, NUM, NUM, NUM, 0), "abc"),
            (ins(Op::MulN, NUM, NUM, NUM, 0), "abc"),
            (ins(Op::DivN, NUM, NUM, NUM, 0), "abc"),
            (ins(Op::RemN, NUM, NUM, NUM, 0), "abc"),
            (ins(Op::ToNum, NUM, INT, 0, 0), "ab"),
            (ins(Op::Floor, INT, NUM, 0, 0), "ab"),
            (ins(Op::ScaleN, NUM, INT, NUM, 0), "abc"),
            (ins(Op::MulAddN, NUM, NUM, NUM, 0), "abc"),
            (ins(Op::EqI, BOOL, INT, INT2, 0), "abc"),
            (ins(Op::LtI, BOOL, INT, INT2, 0), "abc"),
            (ins(Op::LeI, BOOL, INT, INT2, 0), "abc"),
            (ins(Op::EqN, BOOL, NUM, NUM, 0), "abc"),
            (ins(Op::LtN, BOOL, NUM, NUM, 0), "abc"),
            (ins(Op::LeN, BOOL, NUM, NUM, 0), "abc"),
            (ins(Op::EqT, BOOL, TEXT, TEXT, 0), "abc"),
            (ins(Op::LtT, BOOL, TEXT, TEXT, 0), "abc"),
            (ins(Op::EqR, BOOL, REC, REC, 0), "abc"),
            (ins(Op::Not, BOOL, BOOL, 0, 0), "ab"),
            (ins(Op::Jump, 0, 0, 0, NEXT), ""),
            (ins(Op::Back, 0, 0, 0, HERE), ""),
            (ins(Op::JumpIf, BOOL, 0, 0, NEXT), "a"),
            (ins(Op::JumpNot, BOOL, 0, 0, NEXT), "a"),
            (ins(Op::JumpLtI, INT, INT2, 0, NEXT), "ab"),
            (ins(Op::JumpLeI, INT, INT2, 0, NEXT), "ab"),
            // 255 is the number itself here, not a register.
            (ins(Op::JumpLtIK, INT, 0, 255, NEXT), "a"),
            (ins(Op::Loop, INT, INT2, 0, 0), "ab"),
            (ins(Op::Some, OPT, TEXT, 0, 0), "ab"),
            (ins(Op::Nil, OPT, 0, 0, 0), "a"),
            (ins(Op::JumpNil, TEXT, OPT, 0, NEXT), "ab"),
            (ins(Op::Call, CALL, 0, 0, 1), "a"),
            (ins(Op::Ret, TEXT, 0, 0, 0), "a"),
            (ins(Op::Stop, 0, 0, 0, -7), ""),
            (ins(Op::New, REC, INT, 0, 0), "ab"),
            (ins(Op::NoRow, REC, 0, 0, 0), "a"),
            (ins(Op::GetF, TEXT, REC, 0, 1), "ab"),
            (ins(Op::SetF, REC, INT, 0, 0), "ab"),
            (ins(Op::NewL, LIST_IN, 0, 0, 0), "a"),
            (ins(Op::LenL, INT, LIST_IN, 0, 0), "ab"),
            (ins(Op::GetL, TEXT, LIST_IN, INT, 0), "abc"),
            (ins(Op::TryL, TEXT, LIST_IN, INT, NEXT), "abc"),
            (ins(Op::GetLF, TEXT, RECS, INT, 1), "abc"),
            (ins(Op::Each, TEXT, LIST_IN, INT, HERE), "abc"),
            (ins(Op::SumF, INT, RECS, 0, 0), "ab"),
            (ins(Op::SetL, LIST, INT, TEXT, 0), "abc"),
            (ins(Op::Push, LIST, TEXT, 0, 0), "ab"),
            (ins(Op::Insert, LIST, INT, TEXT, 0), "abc"),
            (ins(Op::Append, LIST, LIST_IN, 0, 0), "ab"),
            (ins(Op::RemoveL, LIST, INT, 0, 0), "ab"),
            (ins(Op::SortL, INTS, LIST_IN, 0, 0), "ab"),
            (ins(Op::NewM, MAP_IN, 0, 0, 0), "a"),
            (ins(Op::LenM, INT, MAP_IN, 0, 0), "ab"),
            (ins(Op::TryM, NUM, MAP_IN, TEXT, NEXT), "abc"),
            (ins(Op::SetM, MAP, TEXT, NUM, 0), "abc"),
            (ins(Op::RemoveM, MAP, TEXT, 0, 0), "ab"),
            (ins(Op::KeyM, TEXT, MAP_IN, INT, 0), "abc"),
            (ins(Op::Join, TEXT, TEXT, TEXT, 0), "abc"),
            (ins(Op::JoinL, TEXT, LIST_IN, TEXT, 0), "abc"),
            (ins(Op::LenT, INT, TEXT, 0, 0), "ab"),
            (ins(Op::IntT, TEXT, INT, 0, 0), "ab"),
            (ins(Op::NumT, TEXT, NUM, 0, 0), "ab"),
            (ins(Op::FindT, INT, TEXT, TEXT, 0), "abc"),
            (ins(Op::CutT, TEXT, TEXT, FROM, 0), "abc"),
            (ins(Op::SplitT, LIST, TEXT, TEXT, 0), "abc"),
            (ins(Op::CharT, TEXT, INT, 0, 0), "ab"),
            (ins(Op::CodesT, INTS, TEXT, 0, 0), "ab"),
            (ins(Op::ReadN, NUM, TEXT, 0, 0), "ab"),
            (ins(Op::GetS, TEXT, ACCOUNT, 0, 0), "ab"),
            (ins(Op::SetS, TEXT, ACCOUNT, 0, 0), "ab"),
            (ins(Op::KeyS, INT, ACCOUNT, 0, 1), "ab"),
            (ins(Op::Outer, ACCOUNT, TERM, 0, 0), "ab"),
            (ins(Op::Current, FOUND, ACCOUNT, 0, 2), "ab"),
            (ins(Op::Open, OPENED, 0, 0, 2), "a"),
            (ins(Op::Close, TERM, 0, 0, 0), "a"),
            (ins(Op::Ask, ASKED, 0, 0, 0), "a"),
            (ins(Op::Single, CALL, 0, 0, 0), "a"),
            (ins(Op::Together, BOTH, 0, 0, 0), "a"),
            (ins(Op::Undo, 0, 0, 0, 0), ""),
            (ins(Op::Quit, 0, 0, 0, 0), ""),
            (ins(Op::Forget, OPENED, 0, 0, 2), "a"),
            (ins(Op::NewF, FN, TEXT, 0, 1), "ab"),
            (ins(Op::CallF, CALLF, 0, 0, 0), "a"),
            (ins(Op::AddF, REC, INT, 1, 0), "ab"),
            (ins(Op::AddS, INT, 0, 0, 1), "a"),
            (ins(Op::Tell, TELL, 0, 0, 0), "a"),
            (ins(Op::Now, INT, 0, 0, 0), "a"),
            (ins(Op::Now, INT, INT, INT2, 1), "abc"),
            (ins(Op::Now, NUM, 0, 0, 2), "a"),
        ]
    }

    #[test]
    fn accepts_every_op() {
        let good = good();
        for (one, _) in &good {
            assert!(check(with(*one)).is_ok(), "{one:?}");
        }
        let mut found: Vec<_> = good.iter().map(|(one, _)| one.op as u8).collect();
        found.sort();
        // `Now` is there once for each thing that it reads.
        found.dedup();
        assert_eq!(found, Vec::from_iter(0..OPS.len() as u8));
    }

    /// The same instruction with other numbers, for registers after the first 256.
    #[test]
    fn reaches_all_registers() {
        // A list and an Int after 300 others, and a row for a function that takes and gives an Int.
        let module = |code: &[Ins]| {
            let regs = [vec![0; 300], vec![1, 0, 0, 0, 2]].concat();
            let mut code = code.to_vec();
            code.push(ins(Op::Ret, 0, 0, 0, 0));
            let main = Func {
                regs,
                code,
                ..only(&[], &[])
            };
            let mut called = only(&[0], &[0]);
            called.code = vec![ins(Op::Ret, 0, 0, 0, 0)];
            Module {
                types: vec![Type::Int, Type::List(0), Type::Record(0)],
                records: vec![record(vec![0, 0])],
                funcs: vec![main, called],
                ..Module::default()
            }
        };
        let one = ins(Op::Int, 7, 0, 0, 1);
        let row = |op, low: [u8; 3]| ins(op, low[0], low[1], low[2], i32::from(op == Op::Call));
        let call = row(Op::Call, [301u16.to_le_bytes()[0], 1, 0]);
        let there = Ins::wide(Op::MoveW, 302, 7);
        let back = Ins::wide(Op::MoveW, 8, 301);
        assert!(check(module(&[one, there, call, back])).is_ok());
        // The call takes its row and all after it.
        let gone = Ins::wide(Op::MoveW, 8, 302);
        assert_eq!(why(module(&[one, there, call, gone])), NOT_SET);
        assert_eq!(why(module(&[one, call])), NOT_SET);
        let far = row(Op::Call, [0, 255, 0]);
        assert_eq!(why(module(&[one, there, far])), "there is no such register");
        // Another type, and registers that aren't there.
        assert_eq!(why(module(&[one, Ins::wide(Op::MoveW, 300, 7)])), WRONG);
        for (to, from) in [(305, 7), (7, 305), (u16::MAX, 7), (7, u16::MAX)] {
            let wrong = why(module(&[one, Ins::wide(Op::MoveW, to, from)]));
            assert_eq!(wrong, "there is no such register");
        }
        assert_eq!(why(module(&[one, Ins::wide(Op::LendW, 8, 7)])), CANT_LEND);
        assert_eq!(why(module(&[Ins::wide(Op::TakeW, 8, 7)])), NOT_SET);
        // A record from far fields. Its own register is near, so there is none for it here.
        let mut m = module(&[
            one,
            Ins::wide(Op::MoveW, 302, 7),
            Ins::wide(Op::MoveW, 303, 7),
            ins(Op::New, 9, 302u16.to_le_bytes()[0], 1, 0),
        ]);
        assert_eq!(why(m.clone()), "a register isn't a record");
        m.funcs[0].regs[9] = 2;
        assert!(check(m).is_ok());
    }

    /// Puts each register of another type, and one that doesn't exist, in the place of each operand.
    #[test]
    fn refuses_every_wrong_register() {
        for (one, operands) in good() {
            for operand in operands.chars() {
                let mut bad = one;
                let place = match operand {
                    'a' => &mut bad.a,
                    'b' => &mut bad.b,
                    _ => &mut bad.c,
                };
                let regs = &with(one).funcs[0].regs;
                let was = regs[usize::from(*place)];
                let types = with(one).types;
                let kind = |t: u16| std::mem::discriminant(&types[usize::from(t)]);
                let any = matches!(
                    one.op,
                    Op::Nil
                        | Op::NoRow
                        | Op::NewL
                        | Op::LenL
                        | Op::RemoveL
                        // Another test looks at what the lists hold.
                        | Op::SortL
                        | Op::NewM
                        | Op::LenM
                        | Op::Close
                );
                let others = (0..=255).filter(|r| match regs.get(usize::from(*r)) {
                    // These take every type of the same kind.
                    Some(&t) if any => {
                        let zero = matches!(types[usize::from(t)], Type::Scope(_) | Type::Func(_));
                        kind(t) != kind(was) && !(one.op == Op::NoRow && zero)
                    }
                    t => t != Some(&was),
                });
                for r in others {
                    match operand {
                        'a' => bad.a = r,
                        'b' => bad.b = r,
                        _ => bad.c = r,
                    }
                    assert!(check(with(bad)).is_err(), "{bad:?}");
                }
            }
        }
    }

    #[test]
    fn refuses_wrong_constants() {
        for (op, a, bad, reason) in [
            (Op::IntK, INT, [-1, 1], TABLE),
            (Op::Num, NUM, [-1, 1], TABLE),
            (Op::Text, TEXT, [-1, 1], TABLE),
            (Op::Bool, BOOL, [-1, 2], "a Bool isn't 0 or 1"),
        ] {
            for k in bad {
                assert_eq!(why(with(ins(op, a, 0, 0, k))), reason);
            }
        }
        for k in [0, -1] {
            let rem = ins(Op::RemIK, INT, INT, 0, k);
            assert_eq!(why(with(rem)), "k of RemIK isn't above 0");
        }
        for k in [-1, 2] {
            assert_eq!(why(with(ins(Op::GetF, TEXT, REC, 0, k))), TABLE);
            assert_eq!(why(with(ins(Op::SetF, REC, TEXT, 0, k))), TABLE);
            assert_eq!(why(with(ins(Op::AddF, REC, INT, 0, k))), TABLE);
        }
        for k in [-1, 2] {
            assert_eq!(why(with(ins(Op::GetLF, TEXT, RECS, INT, k))), TABLE);
            assert_eq!(why(with(ins(Op::SumF, INT, RECS, 0, k))), TABLE);
        }
        for (op, a, b, bad) in [
            (Op::Call, 0, 0, [-1, 8]),
            (Op::CallF, CALLF, 0, [-1, 1]),
            (Op::NewF, FN, TEXT, [-1, 2]),
            (Op::GetS, TEXT, ACCOUNT, [-1, 2]),
            (Op::SetS, TEXT, ACCOUNT, [-1, 2]),
            (Op::AddS, INT, ACCOUNT, [-1, 2]),
            (Op::KeyS, TEXT, ACCOUNT, [-1, 2]),
            (Op::Now, INT, INT, [-1, 3]),
            (Op::Current, FOUND, ACCOUNT, [0, 3]),
            (Op::Current, FOUND, ACCOUNT, [-1, 1 << 16 | 2]),
            (Op::Open, OPENED, 0, [0, 3]),
            (Op::Open, OPENED, 0, [-1, 1 << 16 | 2]),
            (Op::Ask, ASKED, 0, [-1, 2]),
            (Op::Tell, TELL, 0, [-1, 1]),
            (Op::Single, CALL, 0, [-1, 1]),
            (Op::Together, BOTH, 0, [-1, 1]),
        ] {
            for k in bad {
                assert_eq!(why(with(ins(op, a, b, 0, k))), TABLE, "{op:?} {k}");
            }
        }
    }

    #[test]
    fn only_a_number_is_added_to_a_number() {
        for c in [2, 255] {
            assert_eq!(why(with(ins(Op::AddF, REC, INT, c, 0))), NO_SIGN);
            assert_eq!(why(with(ins(Op::AddS, INT, 0, c, 1))), NO_SIGN);
        }
        // A text, and what has two values
        assert_eq!(why(with(ins(Op::AddF, REC, TEXT, 0, 1))), NO_NUMBER);
        assert_eq!(why(with(ins(Op::AddS, TEXT, ACCOUNT, 0, 0))), NO_NUMBER);
        for (results, right) in [
            (&[0][..], true),
            (&[1], false),
            (&[0, 0], false),
            (&[], false),
        ] {
            let mut m = with(ins(Op::AddS, INT, 0, 0, 1));
            let first = m.states[1].first as usize;
            m.funcs[first].results = results.to_vec();
            assert_eq!(check(m).is_ok(), right, "{results:?}");
        }
        // The scope of a state has to be one of its kind.
        let mut m = with(ins(Op::AddS, INT, ACCOUNT, 0, 0));
        let first = m.states[0].first as usize;
        m.funcs[first].results = vec![0];
        assert!(check(m.clone()).is_ok());
        for b in [INT, TERM, 255] {
            m.funcs[0].code = with(ins(Op::AddS, INT, b, 0, 0)).funcs[0].code.clone();
            assert!(check(m.clone()).is_err(), "{b}");
        }
    }

    #[test]
    fn jumps_only_go_forward_to_an_instruction() {
        let mut seen = 0;
        for (one, _) in good() {
            let bad: &[i32] = match one.op {
                Op::Jump
                | Op::JumpIf
                | Op::JumpNot
                | Op::JumpLtI
                | Op::JumpLeI
                | Op::JumpLtIK
                | Op::JumpNil
                | Op::TryL
                | Op::TryM => &[i32::MIN, -1, 0, HERE, NEXT + 1, i32::MAX],
                _ => continue,
            };
            seen += 1;
            for &k in bad {
                assert_eq!(why(with(Ins { k, ..one })), JUMP, "{one:?}");
            }
        }
        assert_eq!(seen, 9);
    }

    #[test]
    fn loops_only_go_back() {
        for one in [
            ins(Op::Back, 0, 0, 0, 0),
            ins(Op::Loop, INT, INT2, 0, 0),
            ins(Op::Each, TEXT, LIST, INT, 0),
        ] {
            for k in [0, HERE] {
                assert!(check(with(Ins { k, ..one })).is_ok());
            }
            for k in [i32::MIN, -1, NEXT, NEXT + 1] {
                assert_eq!(why(with(Ins { k, ..one })), LOOP);
            }
        }
    }

    #[test]
    fn some_ops_need_a_kind_of_item() {
        assert_eq!(
            why(with(ins(Op::GetLF, TEXT, LIST, INT, 0))),
            "a list isn't of records"
        );
        assert_eq!(
            why(with(ins(Op::SumF, INT, LIST, 0, 0))),
            "a list isn't of records"
        );
        assert_eq!(
            why(with(ins(Op::SumF, TEXT, RECS, 0, 1))),
            "SumF isn't of Int or Num"
        );
        assert_eq!(
            why(with(ins(Op::JoinL, TEXT, RECS, TEXT, 0))),
            "a list isn't of texts"
        );
        assert_eq!(
            why(with(ins(Op::SplitT, RECS, TEXT, TEXT, 0))),
            "a list isn't of texts"
        );
        assert_eq!(why(with(ins(Op::CodesT, LIST, TEXT, 0, 0))), WRONG);
        assert_eq!(
            why(with(ins(Op::SortL, LIST, LIST_IN, 0, 0))),
            "SortL doesn't give a list of Int"
        );
        assert_eq!(
            why(with(ins(Op::SortL, INTS, RECS, 0, 0))),
            "SortL isn't of Int, Num or Text"
        );
        // The end of a cut is in the register after c.
        assert_eq!(why(with(ins(Op::CutT, TEXT, TEXT, INT, 0))), WRONG);
        assert_eq!(
            why(with(ins(Op::CutT, TEXT, TEXT, TO, 0))),
            "there is no such register"
        );
    }

    #[test]
    fn only_lists_maps_and_opts_of_them_are_lent() {
        assert!(check(with(ins(Op::Lend, MAP, MAP_IN, 0, 0))).is_ok());
        let mut m = with(ins(Op::Lend, OPT_LIST, TO + 1, 0, 0));
        m.funcs[0].regs.push(10);
        m.funcs[0].code.insert(0, ins(Op::Nil, TO + 1, 0, 0, 0));
        assert!(check(m).is_ok());
        for r in [INT, TEXT, NUM, BOOL, REC, OPT] {
            assert_eq!(why(with(ins(Op::Lend, r, r, 0, 0))), CANT_LEND);
        }
        for (t, good) in [
            (0, false),
            (3, false),
            (6, false),
            (8, false),
            (4, true),
            (5, true),
            (10, true),
        ] {
            let mut m = with(ins(Op::Stop, 0, 0, 0, 0));
            m.funcs[2] = Func {
                inputs: 1,
                lent: vec![true],
                results: vec![],
                regs: vec![t],
                code: vec![ins(Op::Stop, 0, 0, 0, 0)],
                ..only(&[], &[])
            };
            assert_eq!(check(m).err().map(|r| r.why), (!good).then_some(CANT_LEND));
        }
    }

    #[test]
    fn results_fit_the_function() {
        assert_eq!(
            why(with(ins(Op::Ret, TO + 1, 0, 0, 0))),
            "there is no such register"
        );
        // Without results a says nothing.
        let mut m = with(ins(Op::Ret, 255, 0, 0, 0));
        m.funcs[0].results.clear();
        assert!(check(m).is_ok());
        // Two results: an Int and a Text.
        let mut m = with(ins(Op::Ret, INT, 0, 0, 0));
        m.funcs[0].results = vec![0, 3];
        assert!(check(m.clone()).is_ok());
        m.funcs[0].results = vec![0, 0];
        assert_eq!(why(m), WRONG);

        // A call without inputs and results can have its a in the last register, but not after it.
        assert!(check(with(ins(Op::Call, TO, 0, 0, 2))).is_ok());
        assert_eq!(
            why(with(ins(Op::Call, TO + 1, 0, 0, 2))),
            "there is no such register"
        );
    }

    #[test]
    fn inputs_come_after_the_results() {
        // INT to NUM are an Int, a Text and a Num. So two results leave the Num as the first input.
        let mut m = with(ins(Op::Call, INT, 0, 0, 1));
        m.funcs[1] = Func {
            inputs: 1,
            lent: vec![false],
            results: vec![0, 3],
            regs: vec![1],
            ..only(&[], &[])
        };
        assert!(check(m.clone()).is_ok());
        m.funcs[1].regs = vec![3];
        assert_eq!(why(m), WRONG);
    }

    #[test]
    fn rows_of_inputs_and_fields_stay_inside_the_registers() {
        // The last register is an Int, like the first field. The second one would be after it.
        for op in [ins(Op::New, REC, TO, 0, 0), ins(Op::New, REC, TO + 1, 0, 0)] {
            assert_eq!(why(with(op)), "there is no such register");
        }
        // The one after 255 isn't register 0.
        let mut m = with(ins(Op::New, REC, 255, 0, 0));
        m.funcs[0].regs.resize(256, 0);
        m.records[0].fields = vec![0, 4];
        let last = m.funcs[0].code.len() - 2;
        m.funcs[0].code.insert(last, ins(Op::Int, 255, 0, 0, 0));
        assert_eq!(why(m), "there is no such register");
        // The second one has another type.
        let mut m = with(ins(Op::New, REC, INT, 0, 0));
        m.records[0].fields[1] = 1;
        assert_eq!(why(m), WRONG);
    }

    /// Damaged modules found this one: the register of the first field was read although there is none.
    #[test]
    fn a_record_without_fields_can_name_any_register() {
        let m = Module {
            types: vec![Type::Record(0)],
            records: vec![record(vec![])],
            funcs: vec![Func {
                inputs: 0,
                lent: vec![],
                results: vec![],
                regs: vec![0],
                code: vec![ins(Op::New, 0, 255, 0, 0), ins(Op::Ret, 0, 0, 0, 0)],
                pauses: false,
                sets: false,
                inside: false,
            }],
            ..Module::default()
        };
        assert!(check(m).is_ok());
    }

    #[test]
    fn comparing_needs_two_of_one_type() {
        assert!(check(with(ins(Op::EqI, BOOL, BOOL, BOOL, 0))).is_ok());
        assert!(check(with(ins(Op::EqI, BOOL, TERM, TERM, 0))).is_ok());
        assert!(check(with(ins(Op::EqI, BOOL, TERM, ACCOUNT, 0))).is_err());
        assert!(check(with(ins(Op::EqI, BOOL, BOOL, INT, 0))).is_err());
        assert!(check(with(ins(Op::EqI, BOOL, NUM, NUM, 0))).is_err());
        assert!(check(with(ins(Op::EqR, BOOL, REC2, REC2, 0))).is_ok());
        assert!(check(with(ins(Op::EqR, BOOL, REC, REC2, 0))).is_err());
        assert!(check(with(ins(Op::EqR, BOOL, INT, INT, 0))).is_err());
    }

    #[test]
    fn types_only_name_ones_before_them() {
        let table = |types: &[Type]| Module {
            types: types.to_vec(),
            records: vec![record(vec![0])],
            values: vec![nobody()],
            ..Module::default()
        };
        for good in [
            &[Type::Int, Type::List(0), Type::List(1)][..],
            &[Type::Int, Type::Map(0, 0)],
            &[Type::Bool, Type::Map(0, 0)],
            &[Type::Text, Type::Map(0, 0), Type::Map(0, 1)],
            &[Type::Text, Type::Opt(0)],
            &[Type::Int, Type::List(0), Type::Opt(1)],
            &[Type::Int, Type::Map(0, 0), Type::Opt(1)],
            &[Type::Record(0), Type::Opt(0)],
            &[Type::Func(0), Type::Opt(0)],
        ] {
            assert!(check(table(good)).is_ok(), "{good:?}");
        }
        // A record can hold itself, and types after it.
        let mut own = table(&[Type::Record(0), Type::List(0)]);
        own.records[0].fields = vec![0, 1];
        assert!(check(own).is_ok());

        let before = "a type names one that isn't before it";
        let key = "a map's key isn't Int, Bool or Text";
        let opt = "an Opt isn't of Text, List, Map, Record or Func";
        for (bad, reason) in [
            (&[Type::List(0)][..], before),
            (&[Type::List(1), Type::Int], before),
            (&[Type::Int, Type::Map(0, 1)], before),
            (&[Type::Int, Type::Map(1, 0)], before),
            (&[Type::Text, Type::Opt(2)], before),
            (&[Type::Num, Type::Map(0, 0)], key),
            (&[Type::Int, Type::List(0), Type::Map(1, 0)], key),
            (&[Type::Record(0), Type::Map(0, 0)], key),
            (&[Type::Int, Type::Opt(0)], opt),
            (&[Type::Num, Type::Opt(0)], opt),
            (&[Type::Bool, Type::Opt(0)], opt),
            (&[Type::Text, Type::Opt(0), Type::Opt(1)], opt),
            (&[Type::Record(1)], "a type names an unknown record"),
            (
                &[Type::Func(1)],
                "a type names an unknown type of functions",
            ),
            (&[Type::Func(0), Type::Map(0, 0)], key),
            // The app is kind 0, and never a value.
            (&[Type::Scope(0)], "a type names an unknown scope"),
            (&[Type::Scope(1)], "a type names an unknown scope"),
        ] {
            assert_eq!(why(table(bad)), reason, "{bad:?}");
        }
    }

    #[test]
    fn records_have_known_fields_and_at_most_256() {
        let with = |fields| Module {
            types: vec![Type::Int],
            records: vec![record(fields)],
            ..Module::default()
        };
        assert!(check(with(vec![0; 256])).is_ok());
        assert_eq!(why(with(vec![0; 257])), "a record has more than 256 fields");
        assert_eq!(why(with(vec![0, 1])), "a field has an unknown type");
    }

    /// Whoever finds it, the answer is the first one. So a phone and a computer say the same.
    #[test]
    fn threads_refuse_the_same_as_one() {
        let one = |k| Func {
            code: vec![ins(Op::Int, 0, 0, 0, 0), ins(Op::Ret, 0, 0, 0, k)],
            ..only(&[], &[])
        };
        let mut m = Module {
            types: vec![Type::Int],
            ..Module::default()
        };
        m.funcs = (0..if cfg!(miri) { 200 } else { 2_000 })
            .map(|_| Func {
                regs: vec![0],
                ..one(0)
            })
            .collect();
        for threads in [1, 2, 4, 9] {
            assert_eq!(code(&m, threads), Ok(()));
        }
        // Each of these reads what isn't set.
        for func in [70, 71, 130, m.funcs.len() - 1] {
            m.funcs[func].code[0] = ins(Op::AddI, 0, 0, 0, 0);
        }
        for threads in [1, 2, 4, 9] {
            let refused = code(&m, threads).unwrap_err();
            assert_eq!((refused.func, refused.at), (70, 0));
        }
    }

    #[test]
    fn functions_have_a_good_shape() {
        let func = |inputs: u8, results, regs, code: &[Op]| Module {
            types: vec![Type::Int],
            funcs: vec![Func {
                inputs,
                lent: vec![false; inputs.into()],
                results,
                regs,
                code: code.iter().map(|&op| ins(op, 0, 0, 0, 0)).collect(),
                ..only(&[], &[])
            }],
            ..Module::default()
        };
        assert!(check(func(255, vec![], vec![0; 256], &[Op::Ret])).is_ok());
        assert_eq!(
            why(func(0, vec![], vec![0; REGISTERS + 1], &[Op::Ret])),
            "more than 4096 registers"
        );
        assert_eq!(
            why(func(0, vec![], vec![1], &[Op::Ret])),
            "a register has an unknown type"
        );
        assert_eq!(
            why(func(0, vec![1], vec![0], &[Op::Ret])),
            "a result has an unknown type"
        );
        assert_eq!(
            why(func(2, vec![], vec![0], &[Op::Ret])),
            "more inputs than registers"
        );
        assert!(check(func(8, vec![0; 8], vec![0; 8], &[Op::Ret])).is_ok());
        assert_eq!(
            why(func(9, vec![0; 9], vec![0; 9], &[Op::Ret])),
            "more than 8 results"
        );
        for lent in [vec![], vec![false; 2]] {
            let mut m = func(1, vec![], vec![0], &[Op::Ret]);
            m.funcs[0].lent = lent;
            assert_eq!(why(m), "lent isn't as long as the inputs");
        }

        let end = "the code can run past its end";
        assert!(check(func(1, vec![0], vec![0], &[Op::Ret])).is_ok());
        assert!(check(func(0, vec![], vec![0], &[Op::Stop])).is_ok());
        let mut ends = func(0, vec![], vec![0], &[Op::Quit]);
        ends.funcs[0].sets = true;
        assert!(check(ends).is_ok());
        assert_eq!(why(func(0, vec![], vec![0], &[Op::Undo])), end);
        assert!(check(func(0, vec![], vec![0], &[Op::Back])).is_ok());
        assert_eq!(why(func(0, vec![], vec![0], &[])), end);
        assert_eq!(why(func(0, vec![], vec![0], &[Op::Int])), end);
        assert_eq!(why(func(0, vec![], vec![0], &[Op::Stop, Op::Loop])), end);
        // A `Jump` may be last by its name, but it has nowhere to go.
        assert_eq!(why(func(0, vec![], vec![0], &[Op::Jump])), JUMP);
    }

    #[test]
    fn equal_entries_are_one_type() {
        let twice = |a, b| Module {
            types: vec![Type::Int, Type::Int, Type::List(0), Type::List(1)],
            funcs: vec![Func {
                inputs: 2,
                lent: vec![false; 2],
                results: vec![],
                regs: vec![a, b],
                code: vec![ins(Op::Move, 0, 1, 0, 0), ins(Op::Ret, 0, 0, 0, 0)],
                ..only(&[], &[])
            }],
            ..Module::default()
        };
        assert!(check(twice(0, 1)).is_ok());
        assert_eq!(why(twice(2, 3)), WRONG);
    }

    /// A type that no function has yet.
    fn nobody() -> Values {
        Values {
            name: String::new(),
            inputs: vec![],
            lent: vec![],
            results: vec![],
            cases: vec![],
        }
    }

    /// `CallF` calls any of the cases, so each of them has to fit.
    #[test]
    fn every_function_of_a_type_takes_and_gives_the_same() {
        let none = |m: &mut Module| m.values.extend([nobody(), nobody()]);
        assert_eq!(wrong(none), None);
        let twice = |m: &mut Module| m.values.push(m.values[0].clone());
        assert_eq!(wrong(twice), Some(TWICE));
        // What a case takes along comes before what the call gives it.
        assert_eq!(wrong(|m| m.values[0].cases.reverse()), None);
        assert_eq!(
            wrong(|m| m.values[0].inputs = vec![20]),
            Some("a type of functions has an unknown type")
        );
        assert_eq!(
            wrong(|m| m.values[0].results = vec![20]),
            Some("a type of functions has an unknown type")
        );
        assert_eq!(
            wrong(|m| m.values[0].results = vec![1; 9]),
            Some("more than 8 results")
        );
        assert_eq!(
            wrong(|m| m.values[0].lent = vec![]),
            Some("lent isn't as long as the inputs")
        );
        assert_eq!(
            wrong(|m| m.values[0].cases[0].func = FUNCS),
            Some("a table names an unknown function")
        );
        assert_eq!(
            wrong(|m| m.values[0].cases[1].takes = Some(3)),
            Some("a case takes an unknown record")
        );
        assert_eq!(
            wrong(|m| {
                m.records[2].fields.clear();
                m.values[0].cases[0].takes = Some(2);
            }),
            Some("a case takes a record without fields")
        );
        let changes: [fn(&mut Module); 8] = [
            // Nothing of what it needs is taken, something that it doesn't want, too much, or in another order.
            |m| m.values[0].cases[1].takes = None,
            |m| m.values[0].cases[0].takes = Some(2),
            |m| m.values[0].cases[1].takes = Some(1),
            |m| m.funcs[7] = only(&[0, 3], &[1]),
            // Another input or result.
            |m| m.values[0].inputs = vec![3],
            |m| m.funcs[6] = only(&[], &[1]),
            |m| m.funcs[6] = only(&[0], &[0]),
            |m| m.funcs[6] = only(&[0], &[]),
        ];
        for (at, change) in changes.into_iter().enumerate() {
            assert_eq!(wrong(change), Some(OTHER_CASE), "{at}");
        }
    }

    #[test]
    fn a_call_of_a_value_lends_only_what_every_function_reads() {
        // Both take a List of Text, and the caller gives one that is lent to it.
        let lists = |lent: [bool; 2], of: bool| {
            wrong(move |m| {
                let gives = [ins(Op::Lend, CALLF + 2, LIST_IN, 0, 0)];
                let call = ins(Op::CallF, CALLF, 0, 0, 0);
                m.funcs[0].regs[usize::from(CALLF) + 2] = 4;
                m.funcs[0].code[usize::from(CALLF)] = ins(Op::NewL, CALLF + 2, 0, 0, 0);
                m.funcs[0]
                    .code
                    .splice(AT..AT, gives.into_iter().chain([call]));
                for (func, lent) in [6, 7].into_iter().zip(lent) {
                    let f = &mut m.funcs[func];
                    *f.regs.last_mut().unwrap() = 4;
                    *f.lent.last_mut().unwrap() = lent;
                }
                m.values[0].inputs = vec![4];
                m.values[0].lent = vec![of];
            })
        };
        assert_eq!(lists([true, true], true), None);
        let changes = Some("a case changes what is lent to it");
        assert_eq!(lists([true, false], true), changes);
        assert_eq!(lists([false, true], true), changes);
        let own = lists([true, true], false);
        assert_eq!(own, Some(crate::states::NOT_OWNED));
        assert_eq!(wrong(|m| m.values[0].lent = vec![true]), Some(CANT_LEND));
    }

    #[test]
    fn a_function_that_is_nil_or_unset_isnt_called() {
        // A register that nothing set.
        assert_eq!(
            wrong(|m| {
                m.funcs[0].code[usize::from(CALLF) - 1] = ins(Op::Jump, 0, 0, 0, i32::from(CALLF));
                m.funcs[0].code[AT] = ins(Op::CallF, CALLF, 0, 0, 0);
            }),
            Some(crate::states::NOT_SET)
        );
        // An Opt of one is another type.
        assert_eq!(
            wrong(|m| {
                m.types.push(Type::Opt(14));
                m.funcs[0].regs[usize::from(CALLF) + 1] = 15;
                m.funcs[0].code[usize::from(CALLF) - 1] = ins(Op::Nil, CALLF + 1, 0, 0, 0);
                m.funcs[0].code[AT] = ins(Op::CallF, CALLF, 0, 0, 0);
            }),
            Some(WRONG)
        );
    }

    /// Changes one thing in a good module, and says why it's refused then.
    fn wrong(change: impl FnOnce(&mut Module)) -> Option<&'static str> {
        let mut m = with(ins(Op::Stop, 0, 0, 0, 0));
        change(&mut m);
        check(m).err().map(|refused| refused.why)
    }

    #[test]
    fn scopes_are_inside_ones_before_them_and_have_plain_keys() {
        assert_eq!(wrong(|m| m.scopes[1].parent = 0), None);
        let outer = Some("a scope is inside one that isn't before it");
        for parent in [2, 3] {
            assert_eq!(wrong(|m| m.scopes[1].parent = parent), outer);
        }
        assert_eq!(wrong(|m| m.scopes[1].key = vec![]), None);
        assert_eq!(wrong(|m| m.scopes[1].key = vec![0, 2, 3]), None);
        let key = Some("a scope's key isn't Int, Bool or Text");
        for t in [1, 4, 6, 11, 99] {
            assert_eq!(wrong(|m| m.scopes[1].key = vec![0, t]), key, "{t}");
        }
        let map = wrong(|m| m.types.push(Type::Map(11, 0)));
        assert_eq!(map, Some("a map's key isn't Int, Bool or Text"));
        let opt = wrong(|m| m.types.push(Type::Opt(11)));
        assert_eq!(opt, Some("an Opt isn't of Text, List, Map, Record or Func"));
    }

    /// Two states with one name could have two types, and the interpreter finds them by their names.
    #[test]
    fn names_are_there_once() {
        let one = |parent| Scope {
            name: "Account".into(),
            parent,
            key: vec![],
            many: false,
        };
        assert_eq!(wrong(|m| m.scopes.push(one(1))), None);
        assert_eq!(wrong(|m| m.scopes.push(one(0))), Some(TWICE));
        assert_eq!(wrong(|m| m.states.push(state(0, "login", 5))), None);
        assert_eq!(wrong(|m| m.states.push(state(0, "count", 5))), Some(TWICE));
        let start = |name: &str| Start {
            name: name.into(),
            func: 2,
            after: false,
            every: false,
        };
        assert_eq!(wrong(|m| m.starts.push(start("login"))), None);
        assert_eq!(wrong(|m| m.starts.push(start("sign_in"))), Some(TWICE));
        // And no old name is one of them, or that of two.
        let was = |all: &[(Of, &str)]| {
            let all = all.iter().map(|&(of, name)| Was {
                of,
                name: name.into(),
                turn: None,
            });
            let mut m = shaped();
            m.scopes.push(one(0));
            m.was = all.collect();
            check(m).err().map(|refused| refused.why)
        };
        let (scope, state) = (Of::Scope(1), Of::State(0));
        assert_eq!(was(&[(scope, "a"), (scope, "b"), (state, "a")]), None);
        assert_eq!(was(&[(state, "a"), (state, "a")]), Some(TWICE));
        assert_eq!(was(&[(scope, "a"), (scope, "a")]), Some(TWICE));
        assert_eq!(was(&[(scope, "Account")]), Some(TWICE));
        assert_eq!(was(&[(state, "card")]), Some(TWICE));
        let nothing = Some("a name from before is of nothing that is saved");
        assert_eq!(was(&[(Of::Scope(9), "a")]), nothing);
        assert_eq!(was(&[(Of::State(99), "a")]), nothing);
        let mut m = shaped();
        m.states[0].saved = None;
        m.was = vec![Was {
            of: state,
            name: "a".into(),
            turn: None,
        }];
        assert_eq!(check(m).err().map(|it| it.why), nothing);
    }

    #[test]
    fn a_turn_makes_the_value_of_now_from_the_old_one() {
        use crate::Turn;
        let wrong = |of, change: fn(&mut Module)| {
            let mut m = shaped();
            m.scopes.push(Scope {
                name: "Account".into(),
                parent: 0,
                key: vec![],
                many: false,
            });
            // From an `int?` to a card
            m.was = vec![Was {
                of,
                name: "a".into(),
                turn: Some(Turn { shape: 3, func: 2 }),
            }];
            m.funcs.push(only(&[2, 0], &[4]));
            change(&mut m);
            check(m).err().map(|refused| refused.why)
        };
        let state = Of::State(0);
        assert_eq!(wrong(state, |_| ()), None);
        let scope = Some("a scope has no value that could become another one");
        assert_eq!(wrong(Of::Scope(1), |_| ()), scope);
        let does = Some("a turn pauses or sets state");
        assert_eq!(wrong(state, |m| m.funcs[2].pauses = true), does);
        assert_eq!(wrong(state, |m| m.funcs[2].sets = true), does);
        let inside = |m: &mut Module| {
            m.types.push(Type::Scope(1));
            m.funcs[2] = only(&[7, 2, 0], &[4]);
            m.funcs[2].inside = true;
        };
        assert_eq!(wrong(state, inside), Some("a turn is in a scope"));
        let other = Some(OTHER_SLOTS);
        assert_eq!(wrong(state, |m| m.funcs[2] = only(&[2], &[4])), other);
        assert_eq!(wrong(state, |m| m.funcs[2] = only(&[0, 2], &[4])), other);
        assert_eq!(wrong(state, |m| m.funcs[2] = only(&[2, 0], &[0])), other);
        assert_eq!(wrong(state, |m| m.funcs[2] = only(&[2, 0], &[4, 0])), other);
        assert_eq!(
            wrong(state, |m| m.was[0].turn = Some(Turn { shape: 7, func: 2 })),
            Some("there is no such shape")
        );
        assert_eq!(
            wrong(state, |m| m.was[0].turn = Some(Turn { shape: 3, func: 3 })),
            Some("a table names an unknown function")
        );
    }

    #[test]
    fn a_first_value_only_works_something_out() {
        let kind = Some("a state is in an unknown scope");
        assert_eq!(wrong(|m| m.states[0].scope = 3), kind);
        let func = Some("a table names an unknown function");
        assert_eq!(wrong(|m| m.states[0].first = FUNCS), func);
        let does = Some("a first value pauses or sets state");
        assert_eq!(wrong(|m| m.funcs[5].pauses = true), does);
        assert_eq!(wrong(|m| m.funcs[5].sets = true), does);
        assert_eq!(wrong(|m| m.funcs[4].inside = true), None);
        assert_eq!(
            wrong(|m| m.funcs[5] = only(&[], &[])),
            Some("a state holds nothing")
        );

        let takes = Some("a first value takes something else than its scope");
        assert_eq!(wrong(|m| m.funcs[4] = only(&[], &[3, 1])), takes);
        assert_eq!(wrong(|m| m.funcs[4] = only(&[12], &[3, 1])), takes);
        assert_eq!(wrong(|m| m.funcs[4] = only(&[11, 0], &[3, 1])), takes);
        assert_eq!(wrong(|m| m.funcs[5] = only(&[11], &[0])), takes);
    }

    #[test]
    fn effects_have_known_types_and_at_most_8_results() {
        let unknown = Some("an effect has an unknown type");
        assert_eq!(wrong(|m| m.effects[0].inputs = vec![0, 99]), unknown);
        assert_eq!(wrong(|m| m.effects[0].results = vec![99]), unknown);
        assert_eq!(wrong(|m| m.effects[0].results = vec![0; 8]), None);
        assert_eq!(
            wrong(|m| m.effects[0].results = vec![0; 9]),
            Some("more than 8 results")
        );
    }

    #[test]
    fn what_runs_by_itself_takes_only_its_scope() {
        let start = |f: Func, (after, every)| {
            wrong(|m| {
                m.funcs.push(f);
                m.starts.push(Start {
                    name: "change".into(),
                    func: FUNCS,
                    after,
                    every,
                });
            })
        };
        let inside = |inputs, results| Func {
            inside: true,
            ..only(inputs, results)
        };
        let itself = [(true, false), (false, true)];
        for when in itself {
            assert_eq!(start(only(&[], &[]), when), None);
            assert_eq!(start(inside(&[11], &[]), when), None);
        }
        assert_eq!(
            start(only(&[], &[]), (true, true)),
            Some("a function runs after events and all the time")
        );
        let why = Some("a function that runs by itself takes or gives something");
        for f in [
            only(&[0], &[]),
            only(&[11], &[]),
            only(&[], &[0]),
            inside(&[11, 0], &[]),
        ] {
            for when in itself {
                assert_eq!(start(f.clone(), when), why);
            }
            assert_eq!(start(f, (false, false)), None);
        }
        let func = Some("a table names an unknown function");
        assert_eq!(wrong(|m| m.starts[0].func = FUNCS), func);
    }

    /// A source of the account. Its states and functions come after those of `with`.
    fn with_source() -> Module {
        let mut m = with(ins(Op::Int, 2, 0, 0, 0));
        let (funcs, states) = (m.funcs.len() as u32, m.states.len() as u32);
        let scoped = |results: &[u16]| Func {
            inside: true,
            ..only(&[11], results)
        };
        // The value, when, old, loading and fresh, then a fetch, and what runs after it
        let all: [&[u16]; 7] = [&[4], &[2, 0], &[2], &[2], &[0], &[2, 3], &[]];
        m.funcs.extend(all.map(scoped));
        for at in 0..5 {
            m.states.push(state(1, &format!("source {at}"), funcs + at));
        }
        for at in 0..2 {
            m.starts.push(Start {
                name: format!("source {at}"),
                func: funcs + 5 + at,
                after: false,
                every: false,
            });
        }
        m.sources = vec![Source {
            fetch: 1,
            value: states,
            updated: states + 1,
            old: states + 2,
            loading: states + 3,
            error: states,
            fresh: Some(states + 4),
            keep: Some(states + 4),
            seen_updated: Some(states + 1),
            seen_loading: Some(states + 3),
            changed: vec![2],
        }];
        m
    }

    #[test]
    fn the_parts_of_a_source_fit() {
        assert!(check(with_source()).is_ok());
        // Fields may share a state with the same type and scope, as `fresh` and `keep` do.
        let mut shared = with_source();
        let updated = shared.sources[0].updated;
        shared.sources[0].seen_updated = Some(updated);
        assert!(check(shared).is_ok());
        // What runs after an answer can be in another kind of scope, such as the app.
        let mut m = with_source();
        let func = m.funcs.len() as u32;
        m.funcs.push(only(&[], &[]));
        m.starts[2].func = func;
        assert!(check(m).is_ok());
        let wrong = |change: fn(&mut Module)| {
            let mut m = with_source();
            change(&mut m);
            why(m)
        };
        let unknown = "a source names an unknown state";
        assert_eq!(wrong(|m| m.sources[0].value = 99), unknown);
        assert_eq!(wrong(|m| m.sources[0].keep = Some(99)), unknown);
        let ty = "a state of a source has the wrong type";
        assert_eq!(wrong(|m| m.sources[0].updated -= 1), ty);
        assert_eq!(wrong(|m| m.sources[0].old += 2), ty);
        assert_eq!(wrong(|m| m.sources[0].loading += 1), ty);
        assert_eq!(wrong(|m| m.sources[0].fresh = Some(m.sources[0].old)), ty);
        assert_eq!(
            wrong(|m| m.sources[0].seen_updated = Some(m.sources[0].old)),
            ty
        );
        assert_eq!(
            wrong(|m| m.sources[0].seen_loading = Some(m.sources[0].fresh.unwrap())),
            ty
        );
        assert_eq!(wrong(|m| m.sources[0].seen_updated = Some(99)), unknown);
        assert_eq!(wrong(|m| m.sources[0].seen_loading = Some(99)), unknown);
        // `count`, of the app
        assert_eq!(wrong(|m| m.sources[0].old = 1), APART);
        assert_eq!(wrong(|m| m.sources[0].seen_updated = Some(1)), APART);
        assert_eq!(wrong(|m| m.sources[0].seen_loading = Some(1)), APART);
        assert_eq!(wrong(|m| m.sources[0].error = 1), APART);
        assert_eq!(wrong(|m| m.sources[0].error = 99), unknown);
        assert_eq!(
            wrong(|m| m.sources[0].fetch = 99),
            "a source names an unknown start"
        );
        let says = "a fetch doesn't say whether it failed";
        assert_eq!(wrong(|m| m.sources[0].fetch = 2), says);
        let gives = "what runs after a new answer takes or gives something";
        assert_eq!(wrong(|m| m.sources[0].changed.push(1)), gives);
        assert_eq!(wrong(|m| m.funcs.last_mut().unwrap().inside = false), gives);
        let after = "a start of a source runs after events";
        assert_eq!(wrong(|m| m.starts[2].after = true), after);
        let fetch = |m: &mut Module| {
            let at = m.starts[1].func as usize;
            m.funcs[at].inside = false;
        };
        assert_eq!(wrong(fetch), APART);
        let twice = "two sources have the same fetch";
        assert_eq!(wrong(|m| m.sources.push(m.sources[0].clone())), twice);
    }

    #[test]
    fn every_part_of_a_group_says_whether_it_failed() {
        assert_eq!(wrong(|m| m.groups.push(vec![])), Some("a group is empty"));
        let func = Some("a table names an unknown function");
        assert_eq!(wrong(|m| m.groups[0] = vec![3, FUNCS]), func);
        let failed = Some("a part of a group doesn't say whether it failed");
        for k in [1, 2, 4] {
            assert_eq!(wrong(|m| m.groups[0] = vec![3, k]), failed);
        }
    }

    #[test]
    fn an_effect_that_tells_is_no_pause() {
        let mut m = with(ins(Op::Tell, TELL, 0, 0, 0));
        m.funcs[0].pauses = false;
        assert!(check(m.clone()).is_ok());
        let quiet = "an effect that only tells has inputs or results";
        let mut gives = m.clone();
        gives.effects[1].results = vec![0];
        assert_eq!(why(gives), quiet);
        m.effects[1].inputs = vec![0];
        assert_eq!(why(m), quiet);
        let m = with(ins(Op::Ask, TELL, 0, 0, 1));
        assert_eq!(why(m), "it waits for an effect that only tells");
    }

    /// Why a module with this `Tell` isn't good, when nothing uses it.
    fn telling(to: To, inputs: &[Input]) -> Option<&'static str> {
        let mut m = with(ins(Op::Jump, 0, 0, 0, NEXT));
        let inputs = inputs.to_vec();
        m.tells[0] = Tell { to, inputs };
        check(m).err().map(|refused| refused.why)
    }

    #[test]
    fn what_is_told_has_a_number_and_a_type() {
        let of = |inputs: &[Input]| telling(To::Effect(1), inputs);
        assert_eq!(of(&[]), None);
        assert_eq!(of(&[told(0, 3, None), told(u16::MAX, 4, None)]), None);
        let order = Some("what is told isn't in order");
        assert_eq!(of(&[told(1, 0, None), told(1, 0, None)]), order);
        assert_eq!(of(&[told(1, 0, None), told(0, 0, None)]), order);
        let unknown = Some("it tells something of an unknown type");
        assert_eq!(of(&[told(1, 99, None)]), unknown);
        assert_eq!(of(&[told(1, 99, Some(Given::Zero))]), unknown);
        // By the types of the module: Int, Num, Bool, Text, and a list.
        let good = [
            (0, Given::Int(1)),
            (1, Given::Num(1.0)),
            (2, Given::Bool(true)),
            (3, Given::Text(0)),
            (0, Given::Start(0)),
        ];
        let other = Some("an input that is the same each time has another type");
        for (own, given) in good {
            for ty in 0..5 {
                let fits = if ty == own { None } else { other };
                assert_eq!(of(&[told(0, ty, Some(given))]), fits, "{given:?} as {ty}");
                assert_eq!(of(&[told(0, ty, Some(Given::Zero))]), None);
            }
        }
        assert_eq!(of(&[told(0, 3, Some(Given::Text(1)))]), other);
        assert_eq!(of(&[told(0, 0, Some(Given::Start(1)))]), other);
    }

    #[test]
    fn it_tells_somebody_who_listens() {
        let to = |to| telling(to, &[]);
        let answers = Some("it tells something to an effect that answers");
        assert_eq!(to(To::Effect(0)), answers);
        let unknown = Some("it tells an unknown effect something");
        assert_eq!(to(To::Effect(2)), unknown);
        let unknown = Some("it tells an unknown start something");
        assert_eq!(to(To::Start(1)), unknown);
    }

    #[test]
    fn a_start_is_told_what_its_function_takes() {
        // Inside a scope, with an Int and a Text.
        let of = |inputs: &[Input]| {
            let mut m = with(ins(Op::Jump, 0, 0, 0, NEXT));
            m.starts[0].func = m.funcs.len() as u32;
            m.funcs.push(Func {
                inputs: 3,
                lent: vec![false; 3],
                results: vec![],
                regs: vec![11, 0, 3],
                code: vec![ins(Op::Ret, 0, 0, 0, 0)],
                pauses: false,
                sets: false,
                inside: true,
            });
            let inputs = inputs.to_vec();
            let to = To::Start(0);
            m.tells[0] = Tell { to, inputs };
            check(m).err().map(|refused| refused.why)
        };
        let (int, text) = (told(1, 0, None), told(2, 3, Some(Given::Text(0))));
        assert_eq!(of(&[int, text]), None);
        assert_eq!(of(&[told(0, 0, Some(Given::Int(4))), int, text]), None);
        let site = Some("the number for the engine is no Int");
        assert_eq!(of(&[told(0, 3, None), int, text]), site);
        let other = Some("a start is told other inputs than its function has");
        for bad in [
            &[][..],
            &[int],
            &[text],
            &[int, text, told(3, 0, None)],
            &[int, told(2, 0, None)],
            &[int, told(3, 3, None)],
        ] {
            assert_eq!(of(bad), other, "{bad:?}");
        }
    }

    #[test]
    fn a_function_says_what_it_does() {
        for (one, _) in good() {
            let pauses = matches!(one.op, Op::Ask | Op::Single | Op::Together);
            let sets = matches!(
                one.op,
                Op::SetF
                    | Op::SetS
                    | Op::AddF
                    | Op::AddS
                    | Op::Open
                    | Op::Close
                    | Op::Forget
                    | Op::Undo
                    | Op::Quit
            );
            let mut m = with(one);
            m.funcs[0].pauses = false;
            assert_eq!(
                check(m).err().map(|r| r.why),
                pauses.then_some(NO_PAUSES),
                "{one:?}"
            );
            let mut m = with(one);
            m.funcs[0].sets = false;
            assert_eq!(
                check(m).err().map(|r| r.why),
                sets.then_some(NO_SETS),
                "{one:?}"
            );
        }
        let mut many = with(ins(Op::Open, OPENED, 0, 0, 2));
        many.scopes[1].many = true;
        many.funcs[0].sets = false;
        assert!(check(many).is_ok());
        // Also through others. Function 1 is the one that `Call` and `Single` reach, and 3 both parts of the group.
        for (one, func) in [
            (ins(Op::Call, CALL, 0, 0, 1), 1),
            (ins(Op::Single, CALL, 0, 0, 0), 1),
            (ins(Op::Together, BOTH, 0, 0, 0), 3),
        ] {
            let mut m = with(one);
            (m.funcs[func].pauses, m.funcs[func].sets) = (true, true);
            assert!(check(m.clone()).is_ok());
            m.funcs[0].sets = false;
            assert_eq!(why(m.clone()), NO_SETS);
            (m.funcs[0].sets, m.funcs[0].pauses) = (true, false);
            assert_eq!(why(m), NO_PAUSES);
        }
    }

    /// `Card { id: int, note: text?, stars: int?, mood: Mood }` with `enum Mood { calm, loud(why: text, at: int), odd(at: int) }`, and
    /// a list of `int?`.
    fn shaped() -> Module {
        const INT: u16 = 0;
        const TEXT: u16 = 1;
        const BOOL: u16 = 2;
        const NOTE: u16 = 3;
        let shape = |slots: &[u16], is| Shape {
            slots: slots.to_vec(),
            is,
        };
        let field = |name: &str, shape, default| Field {
            name: name.into(),
            shape,
            default,
        };
        let part = |shape, slots: &[u8]| Part {
            shape,
            slots: slots.to_vec(),
        };
        let case = |name: &str, values| Case {
            name: name.into(),
            values,
        };
        let mood = Is::Enum {
            name: "Mood".into(),
            error: false,
            cases: vec![
                case("calm", vec![]),
                case("loud", vec![part(1, &[2]), part(0, &[1])]),
                case("odd", vec![part(0, &[1])]),
            ],
        };
        let card = Is::Record {
            name: "Card".into(),
            fields: vec![
                field("id", 0, None),
                field("note", 2, None),
                field("stars", 3, Some(1)),
                field("mood", 4, None),
            ],
        };
        Module {
            types: vec![
                Type::Int,
                Type::Text,
                Type::Bool,
                Type::Opt(TEXT),
                Type::Record(0),
                Type::Record(1),
                Type::List(5),
            ],
            records: vec![
                record(vec![INT, NOTE, BOOL, INT, INT, INT, TEXT]),
                record(vec![BOOL, INT]),
            ],
            shapes: vec![
                shape(&[INT], Is::Plain("int".into())),
                shape(&[TEXT], Is::Plain("text".into())),
                shape(&[NOTE], Is::Maybe(1)),
                shape(&[BOOL, INT], Is::Maybe(0)),
                shape(&[INT, INT, TEXT], mood),
                shape(&[4], card),
                shape(&[6], Is::List(3)),
            ],
            states: vec![ScopeState {
                saved: Some(5),
                ..state(0, "card", 0)
            }],
            funcs: vec![only(&[], &[4]), only(&[], &[BOOL, INT])],
            ..Module::default()
        }
    }

    #[test]
    fn a_shape_has_the_slots_of_its_parts() {
        fn wrong(change: impl FnOnce(&mut Module)) -> Option<&'static str> {
            let mut m = shaped();
            change(&mut m);
            check(m).err().map(|r| r.why)
        }
        fn fields(m: &mut Module) -> &mut Vec<Field> {
            match &mut m.shapes[5].is {
                Is::Record { fields, .. } => fields,
                _ => unreachable!(),
            }
        }
        fn loud(m: &mut Module) -> &mut Vec<Part> {
            match &mut m.shapes[4].is {
                Is::Enum { cases, .. } => &mut cases[1].values,
                _ => unreachable!(),
            }
        }
        assert_eq!(wrong(|_| ()), None);
        let parts = Some("a shape has other slots than its parts");
        for (shape, slots) in [
            (0, vec![3]),
            (0, vec![0, 0]),
            (2, vec![1]),
            (2, vec![2, 1]),
            (3, vec![0, 0]),
            (3, vec![2]),
            (4, vec![2, 0, 1]),
            (5, vec![5]),
            (6, vec![4]),
        ] {
            let change = |m: &mut Module| {
                m.states.clear();
                m.shapes[shape].slots = slots;
            };
            assert_eq!(wrong(change), parts, "{shape}");
        }
        assert_eq!(wrong(|m| m.shapes[6].is = Is::List(0)), parts);
        assert_eq!(wrong(|m| m.shapes[2].is = Is::Maybe(2)), parts);
        assert_eq!(wrong(|m| fields(m).swap(0, 1)), parts);
        let unknown = Some("a shape has an unknown type");
        assert_eq!(wrong(|m| m.shapes[0].slots[0] = 7), unknown);
        // Before the check comes to the shape inside
        let inside = |m: &mut Module| {
            m.states.clear();
            m.shapes[0] = Shape {
                slots: vec![2, 0],
                is: Is::Maybe(1),
            };
            m.shapes[1].slots[0] = 7;
        };
        assert_eq!(wrong(inside), parts);
        let none = Some("there is no such shape");
        assert_eq!(wrong(|m| m.shapes[6].is = Is::List(7)), none);
        assert_eq!(wrong(|m| fields(m)[0].shape = 7), none);
        assert_eq!(wrong(|m| m.states[0].saved = Some(7)), none);
        let other = Some(OTHER_SLOTS);
        assert_eq!(wrong(|m| m.states[0].saved = Some(6)), other);
        assert_eq!(wrong(|m| loud(m).swap(0, 1)), None);
        assert_eq!(wrong(|m| loud(m)[0].slots[0] = 1), other);
        assert_eq!(wrong(|m| fields(m)[2].default = Some(0)), other);
        let place = Some("a case has two values in one place");
        assert_eq!(wrong(|m| loud(m)[1].slots[0] = 0), place);
        assert_eq!(
            wrong(|m| {
                let again = loud(m)[1].clone();
                loud(m).push(again);
            }),
            place
        );
        let outside = Some("a case has a value outside of its enum");
        assert_eq!(wrong(|m| loud(m)[1].slots[0] = 3), outside);
        assert_eq!(wrong(|m| fields(m)[0].name = "note".into()), Some(TWICE));
        // `Box<date>` and `Box<int>` are one record of the module, and two types.
        let mut two = shaped();
        two.shapes.push(two.shapes[5].clone());
        assert!(check(two).is_ok());
        let does = Some("a default takes something, pauses or sets state");
        assert_eq!(wrong(|m| m.funcs[1].sets = true), does);
        assert_eq!(wrong(|m| m.funcs[1].pauses = true), does);
        assert_eq!(wrong(|m| m.funcs[1] = only(&[0], &[2, 0])), does);
    }

    /// An enum can be in a record that nobody sees, and one that can be an error has a text.
    #[test]
    fn a_shape_of_an_enum_in_a_record() {
        let shape = |slots: &[u16], error| Module {
            types: vec![Type::Int, Type::Text, Type::Opt(1), Type::Record(0)],
            records: vec![record(vec![0, 2])],
            shapes: vec![Shape {
                slots: slots.to_vec(),
                is: Is::Enum {
                    name: "Problem".into(),
                    error,
                    cases: vec![],
                },
            }],
            ..Module::default()
        };
        assert!(check(shape(&[3], true)).is_ok());
        assert!(check(shape(&[0, 2], true)).is_ok());
        assert!(check(shape(&[0], false)).is_ok());
        for (slots, error) in [
            (&[0][..], true),
            (&[0, 1], true),
            (&[], false),
            (&[2], false),
        ] {
            assert!(check(shape(slots, error)).is_err());
        }
    }

    #[test]
    fn a_function_is_only_inside_a_scope() {
        let inside = |inputs: &[u16]| {
            let f = Func {
                inside: true,
                ..only(inputs, &[])
            };
            wrong(|m| m.funcs.push(f))
        };
        assert_eq!(inside(&[11]), None);
        assert_eq!(inside(&[12, 0]), None);
        let why = Some("a function is inside something else than a scope");
        for inputs in [&[][..], &[0], &[0, 11]] {
            assert_eq!(inside(inputs), why);
        }
    }

    #[test]
    fn b_says_nothing_for_the_app() {
        for (op, a, k) in [(Op::GetS, INT, 1), (Op::SetS, INT, 1), (Op::AddS, INT, 1)] {
            for b in [INT, TEXT, 255] {
                assert!(check(with(ins(op, a, b, 0, k))).is_ok());
            }
        }
        // An account is right inside the app.
        let mut m = with(ins(Op::Current, FOUND, 255, 0, 1));
        m.funcs[0].regs[usize::from(FOUND) + 1] = 11;
        assert!(check(m).is_ok());
        let outer = ins(Op::Outer, ACCOUNT, ACCOUNT, 0, 0);
        assert_eq!(why(with(outer)), "a scope is right inside the app");
    }

    #[test]
    fn rows_have_the_results_first() {
        use Type::{Bool, Int, Num, Text};
        let m = with(ins(Op::Stop, 0, 0, 0, 0));
        let row = |op, k| {
            m.row(ins(op, 0, 0, 0, k))
                .map(|row| (row.results, row.inputs))
        };
        let some = |results: &[Type], inputs: &[Type]| Some((results.to_vec(), inputs.to_vec()));
        assert_eq!(row(Op::Call, 1), some(&[Num], &[Int, Text]));
        assert_eq!(row(Op::Single, 0), some(&[Num], &[Int, Text]));
        assert_eq!(row(Op::Ask, 0), some(&[Bool, Text], &[Text]));
        assert_eq!(row(Op::Together, 0), some(&[Bool, Bool], &[Int, Int]));
        // The app isn't an input.
        assert_eq!(row(Op::Open, 1), some(&[Type::Scope(1)], &[Text, Int]));
        let term = [Type::Scope(1), Text];
        assert_eq!(row(Op::Open, 2), some(&[Type::Scope(2)], &term));
        assert_eq!(row(Op::Open, 0), None);
        assert_eq!(row(Op::Move, 0), None);
        for results in [0, 1, 2] {
            let row = Row {
                results: vec![Int; results],
                inputs: vec![],
            };
            assert_eq!(row.before_inputs(), results.max(1));
        }
    }

    #[test]
    fn says_where() {
        let refused = check(with(ins(Op::Move, INT, NUM, 0, 0))).unwrap_err();
        assert_eq!(
            refused,
            Refused {
                func: 0,
                at: AT,
                why: WRONG
            }
        );
    }

    #[test]
    fn tables_indexed_by_u16_have_room() {
        let over = usize::from(u16::MAX) + 1;
        let types = Module {
            types: vec![Type::Int; over],
            ..Module::default()
        };
        assert_eq!(check(types).unwrap_err().why, "too many types");
        let records = Module {
            records: vec![
                Record {
                    name: String::new(),
                    fields: vec![],
                };
                over
            ],
            ..Module::default()
        };
        assert_eq!(check(records).unwrap_err().why, "too many records");
        let scopes = Module {
            scopes: (0..over)
                .map(|at| Scope {
                    name: format!("S{at}"),
                    parent: 0,
                    key: vec![],
                    many: false,
                })
                .collect(),
            ..Module::default()
        };
        assert_eq!(check(scopes).unwrap_err().why, "too many scopes");
        let shapes = Module {
            types: vec![Type::Int],
            shapes: vec![
                Shape {
                    slots: vec![0],
                    is: Is::Plain("int".into()),
                };
                over
            ],
            ..Module::default()
        };
        assert_eq!(check(shapes).unwrap_err().why, "too many shapes");
    }

    #[test]
    fn checks_exported_functions() {
        use crate::needs::WORKER_GAVE;
        let i = |op, a, b, k| Ins { op, a, b, c: 0, k };
        // Function 0: takes Int (reg 0), calls worker.gave(Int) (effect 0) with arg in reg 1.
        let ok_module = || Module {
            types: vec![Type::Int, Type::Bool, Type::Text, Type::Opt(2)],
            shapes: vec![
                Shape {
                    slots: vec![0],
                    is: Is::Plain("int".into()),
                },
                Shape {
                    slots: vec![0, 3],
                    is: Is::Enum {
                        name: "Error".into(),
                        error: true,
                        cases: vec![crate::Case {
                            name: "Failed".into(),
                            values: vec![],
                        }],
                    },
                },
            ],
            effects: vec![Effect {
                name: WORKER_GAVE.into(),
                tells: false,
                inputs: vec![0],
                results: vec![],
            }],
            starts: vec![Start {
                name: "export:math.inc".into(),
                func: 0,
                after: false,
                every: false,
            }],
            funcs: vec![Func {
                inputs: 1,
                lent: vec![false],
                results: vec![],
                regs: vec![0, 0],
                code: vec![
                    i(Op::Move, 1, 0, 0),
                    i(Op::Ask, 0, 0, 0),
                    i(Op::Ret, 0, 0, 0),
                ],
                pauses: true,
                sets: false,
                inside: false,
            }],
            exports: vec![Exported {
                name: "math.inc".into(),
                start: 0,
                inputs: vec![("x".into(), 0)],
                result: Some(0),
                error: None,
            }],
            ..Module::default()
        };
        assert!(check(ok_module()).is_ok());

        // Out-of-order exports refused.
        let mut bad = ok_module();
        bad.exports.push(Exported {
            name: "a.first".into(),
            start: 0,
            inputs: vec![("x".into(), 0)],
            result: Some(0),
            error: None,
        });
        assert_eq!(check(bad).unwrap_err().why, "exports aren't in order");

        // Unknown start refused.
        let mut bad = ok_module();
        bad.exports[0].start = 9;
        assert!(check(bad).is_err());

        // Input shape mismatch refused.
        let mut bad = ok_module();
        bad.exports[0].inputs.clear();
        assert!(check(bad).is_err());

        // Result shape mismatch refused.
        let mut bad = ok_module();
        bad.exports[0].result = None;
        assert!(check(bad).is_err());

        // A primitive name must describe the slot Rust will actually read.
        let mut bad = ok_module();
        bad.shapes[0].is = Is::Plain("text".into());
        assert!(check(bad).is_err());

        let mut bad = ok_module();
        bad.effects[0].tells = true;
        assert!(check(bad).is_err());

        // Non-enum error shape refused.
        let mut bad = ok_module();
        bad.exports[0].error = Some(0);
        assert!(check(bad).is_err());
    }
}
