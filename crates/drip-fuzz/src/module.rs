use drip_code::host::Now;
use drip_code::{
    Effect, Func, FuncCase, Given, Input, Ins, Module, Op, Place, Record, Scope, ScopeState,
    Source, Start, State, Tell, To, Type, Values,
};

use crate::Rng;
use crate::shapes::Shapes;

// The first four entries of each table of types.
const INT: u16 = 0;
const NUM: u16 = 1;
const BOOL: u16 = 2;
const TEXT: u16 = 3;

/// The first of `Module::ints` that are so large that most sums with them overflow.
const LARGE: usize = 3;
/// The first of `Module::nums` that are too large for an Int, or not a number.
const ODD: usize = 5;
/// The registers for calls have these numbers until all the others are known. Then they come right after those.
const CALLS: u8 = 160;
/// How many of those there can be.
const MOST_CALLS: usize = 90;

/// A module that `check` accepts and that asks no engine. Function 0 has no inputs, and most of them end with a value: places in lists are
/// looked at first, numbers are kept small, and loops are short. Now and then one of these is left out, so each `Bug`
/// except `Memory` also happens. Lists, maps and texts stay short.
pub fn random_module(seed: u64) -> Module {
    let mut rng = Rng::new(seed);
    let mut m = constants();
    tables(&mut rng, &mut m);

    // A body needs the inputs and results of the others, so these come first.
    let any = m.types.len();
    let mut sigs: Vec<Sig> = (0..1 + rng.below(5))
        .map(|_| random_sig(&mut rng, &m))
        .collect();
    // A list, map or record shows more of what happened than a number does.
    let shown = if rng.percent(80) { 4 } else { 0 };
    let results = if rng.percent(3) { 0 } else { 1 + rng.below(3) };
    sigs[0] = Sig {
        inputs: vec![],
        lent: vec![],
        results: (0..results)
            .map(|_| (shown + rng.below(any - shown)) as u16)
            .collect(),
        inside: None,
        first: false,
    };
    cases(&mut rng, &mut m, &mut sigs, false);
    cases(&mut rng, &mut m, &mut sigs, true);
    for me in 0..sigs.len() {
        let func = Body::new(&mut rng, &m, &sigs, me, false).build();
        m.funcs.push(func);
    }
    m
}

/// A module with scopes, states, effects, starts and groups, which `check` accepts too. The two halves of the seed are apart: with
/// the same `tables`, everything but the code of the functions is the same, as in a new version of an app.
pub fn random_tasks(tables_seed: u64, code: u64) -> Module {
    let mut rng = Rng::new(tables_seed);
    let mut m = constants();
    tables(&mut rng, &mut m);
    m.types.extend([Type::Scope(ACCOUNT), Type::Scope(TERM)]);
    let scope = |name: &str, parent, key| Scope {
        name: name.into(),
        parent,
        key,
        many: false,
    };
    m.scopes = vec![
        scope("Account", 0, vec![TEXT]),
        scope("Term", ACCOUNT, vec![INT, TEXT]),
    ];
    let app = m.types.len() as u16 - 3;
    let scoped = |kind: u16| app + kind;
    let any = m.types.len();

    // Most of the time in Miri goes to making and checking the module.
    let more = if cfg!(miri) { 1 } else { 4 };
    let mut sigs = vec![];
    for at in 0..4 + rng.below(more) {
        let mut sig = random_sig(&mut rng, &m);
        // The last two can be parts, and nothing but those after them is called from one.
        if at < 2 {
            sig.inputs.truncate(2);
            sig.lent.truncate(2);
        }
        if rng.percent(40) {
            let kind = 1 + rng.below(2) as u16;
            sig.inputs.insert(0, scoped(kind));
            sig.lent.insert(0, false);
            sig.inside = Some(kind);
        }
        sigs.push(sig);
    }
    for sig in sigs.iter_mut().rev().take(2) {
        sig.results.truncate(2);
        sig.results.insert(0, BOOL);
    }
    let tasks = sigs.len();
    cases(&mut rng, &mut m, &mut sigs, false);
    cases(&mut rng, &mut m, &mut sigs, true);
    for at in 0..3 + rng.below(more) {
        let kind = if at < 3 { at } else { rng.below(3) } as u16;
        m.states.push(ScopeState {
            scope: kind,
            name: format!("state {at}"),
            means: String::new(),
            saved: None,
            private: false,
            place: Place::Files,
            first: sigs.len() as u32,
        });
        let inputs: Vec<u16> = (kind > 0).then(|| scoped(kind)).into_iter().collect();
        // Lists, maps and records say more than numbers.
        let mut results: Vec<u16> = (0..1 + rng.below(3))
            .map(|_| (4 + rng.below(any - 4)) as u16)
            .collect();
        if rng.percent(20) {
            // What `AddS` adds to
            results = vec![rng.pick(&[INT, NUM])];
        } else if rng.percent(40) {
            // As an `enum` or a `T?` has it
            results.insert(0, rng.pick(&[INT, BOOL]));
        }
        sigs.push(Sig {
            lent: vec![false; inputs.len()],
            inputs,
            results,
            inside: None,
            first: true,
        });
    }
    for at in 0..3 {
        let mut some = |most| {
            (0..rng.below(most))
                .map(|_| rng.below(any) as u16)
                .collect()
        };
        let (inputs, results) = (some(4), some(4));
        let tells = rng.percent(40);
        m.effects.push(Effect {
            name: format!("effect {at}"),
            tells,
            inputs: if tells { vec![] } else { inputs },
            results: if tells { vec![] } else { results },
        });
    }
    m.starts = (0..tasks)
        .map(|func| Start {
            name: format!("start {func}"),
            func: func as u32,
            after: false,
            every: false,
        })
        .collect();
    let mut changed = vec![];
    let alone =
        |sig: &Sig| sig.inputs.len() == usize::from(sig.inside.is_some()) && sig.results.is_empty();
    // This engine doesn't fetch, but the bytes and the check know sources.
    let fetch = &sigs[tasks - 1];
    if fetch.inputs.len() == usize::from(fetch.inside.is_some()) {
        let inside = fetch.inside;
        let inputs = fetch.inputs.clone();
        let first = m.states.len() as u32;
        let holds = [vec![BOOL, INT], vec![BOOL], vec![BOOL], vec![INT]];
        for (at, results) in holds.into_iter().enumerate() {
            m.states.push(ScopeState {
                scope: inside.unwrap_or(0),
                name: format!("source {at}"),
                means: String::new(),
                saved: None,
                private: false,
                place: Place::Files,
                first: sigs.len() as u32,
            });
            sigs.push(Sig {
                lent: vec![false; inputs.len()],
                inputs: inputs.clone(),
                results,
                inside: None,
                first: true,
            });
        }
        // In any kind of scope
        changed = (0..tasks as u32)
            .filter(|&at| alone(&sigs[at as usize]) && rng.percent(50))
            .collect();
        m.sources.push(Source {
            fetch: tasks as u32 - 1,
            // The first states are in the app, an account and a term.
            value: inside.unwrap_or(0).into(),
            updated: first,
            old: first + 1,
            loading: first + 2,
            // Of any type
            error: inside.unwrap_or(0).into(),
            fresh: rng.percent(50).then_some(first + 3),
            keep: rng.percent(50).then_some(first + 3),
            seen_updated: rng.percent(50).then_some(first),
            seen_loading: rng.percent(50).then_some(first + 2),
            changed: changed.clone(),
        });
    }
    // This engine starts them like all others.
    for (at, start) in m.starts.iter_mut().enumerate() {
        let sig = &sigs[at];
        if alone(sig) && !changed.contains(&(at as u32)) {
            let when = rng.below(3);
            (start.after, start.every) = (when == 0, when == 1);
        }
    }
    tells(&mut rng, &mut m, &sigs);
    let mut shapes = Shapes::new(&mut rng, &m.types, &m.records, sigs.len());
    for state in &mut m.states {
        state.saved = shapes.of(&sigs[state.first as usize].results);
        state.private = state.saved.is_some_and(|shape| shape % 3 == 0);
        state.place = Place::ALL[state.saved.map_or(0, |shape| usize::from(shape) % 3)];
    }
    let defaults = shapes.defaults;
    m.shapes = shapes.all;
    sigs.extend(defaults.into_iter().map(|results| Sig {
        inputs: vec![],
        lent: vec![],
        results,
        inside: None,
        first: true,
    }));
    m.scopes[1].many = rng.percent(30);
    let last = tasks as u32 - 1;
    m.groups = vec![vec![last, last - 1], vec![last - 1], vec![last, last, last]];

    let mut rng = Rng::new(code);
    for me in 0..sigs.len() {
        let func = Body::new(&mut rng, &m, &sigs, me, true).build();
        m.funcs.push(func);
    }
    m
}

/// Each effect that tells has one or two ways to tell it something, and so do some starts, as the views of an app.
fn tells(rng: &mut Rng, m: &mut Module, sigs: &[Sig]) {
    let effects = (0..).zip(&m.effects).filter(|it| it.1.tells);
    let mut whom: Vec<To> = effects.map(|it| To::Effect(it.0)).collect();
    whom.extend(
        (0..)
            .zip(&m.starts)
            .filter(|(_, start)| !start.after && !start.every && rng.percent(20))
            .map(|it| To::Start(it.0)),
    );
    for to in whom {
        for _ in 0..1 + rng.below(2) {
            let types: Vec<(u16, u16)> = match to {
                To::Effect(_) => {
                    // The engine can look at numbers and texts, and only keeps the rest.
                    let some = (0..rng.below(6)).map(|_| match rng.percent(50) {
                        true => rng.below(4),
                        false => rng.below(m.types.len()),
                    });
                    let some: Vec<usize> = some.collect();
                    let mut at = 0;
                    let some = some.into_iter().map(|ty| {
                        at += 1 + rng.below(300) as u16;
                        (at, ty as u16)
                    });
                    some.collect()
                }
                To::Start(at) => {
                    let sig = &sigs[m.starts[at as usize].func as usize];
                    let own = &sig.inputs[usize::from(sig.inside.is_some())..];
                    let site = rng.percent(50).then_some((0, INT));
                    let own = (1..).zip(own.iter().copied());
                    site.into_iter().chain(own).collect()
                }
            };
            let inputs = types.into_iter().map(|(at, ty)| {
                let given = match m.types[usize::from(ty)] {
                    Type::Int if rng.percent(20) => Given::Start(rng.below(m.starts.len()) as u32),
                    Type::Int => Given::Int(rng.below(9) as i64 - 4),
                    Type::Num => Given::Num(rng.below(9) as f64 / 2.0),
                    Type::Bool => Given::Bool(rng.percent(50)),
                    Type::Text => Given::Text(rng.below(m.texts.len()) as u32),
                    _ => Given::Zero,
                };
                let given = rng.percent(50).then_some(given);
                Input { at, ty, given }
            });
            let inputs = inputs.collect();
            m.tells.push(Tell { to, inputs });
        }
    }
}

/// The kinds of scopes.
const ACCOUNT: u16 = 1;
const TERM: u16 = 2;

/// The same module with other numbers for its types and records, as when a new version has more of them. Its first record is a new one.
pub fn moved(mut m: Module) -> Module {
    let by = 2;
    let ty = |t: &mut u16| *t += by;
    for entry in &mut m.types {
        match entry {
            Type::List(t) | Type::Opt(t) => ty(t),
            Type::Map(key, value) => {
                ty(key);
                ty(value);
            }
            Type::Record(record) => *record += 1,
            Type::Func(of) => *of += 1,
            _ => {}
        }
    }
    for of in &mut m.values {
        of.inputs.iter_mut().chain(&mut of.results).for_each(ty);
        let takes = of.cases.iter_mut().flat_map(|case| &mut case.takes);
        takes.for_each(|record| *record += 1);
    }
    m.values.insert(0, no_values("new".into()));
    for ins in m.funcs.iter_mut().flat_map(|func| &mut func.code) {
        ins.k += i32::from(ins.op == Op::CallF);
    }
    m.types.splice(0..0, [Type::Record(0), Type::List(0)]);
    let funcs = m.funcs.iter_mut();
    let funcs = funcs.flat_map(|func| func.regs.iter_mut().chain(&mut func.results));
    let effects = m.effects.iter_mut();
    let effects = effects.flat_map(|it| it.inputs.iter_mut().chain(&mut it.results));
    let tells = m.tells.iter_mut().flat_map(|it| &mut it.inputs);
    let tells = tells.map(|it| &mut it.ty);
    let records = m.records.iter_mut().flat_map(|it| &mut it.fields);
    let scopes = m.scopes.iter_mut().flat_map(|it| &mut it.key);
    let shapes = m.shapes.iter_mut().flat_map(|it| &mut it.slots);
    funcs
        .chain(effects)
        .chain(tells)
        .chain(records)
        .chain(scopes)
        .chain(shapes)
        .for_each(ty);
    let new = Record {
        name: "new".into(),
        fields: vec![1, 0],
    };
    m.records.insert(0, new);
    m
}

fn constants() -> Module {
    Module {
        ints: vec![0, -7, 1 << 40, i64::MAX, i64::MIN, 1 << 62],
        nums: vec![
            1.5,
            -0.0,
            0.1,
            -1234.75,
            1e6,
            1e300,
            f64::INFINITY,
            f64::NAN,
            -1e19,
        ],
        texts: ["", "a", "key", "é", "🙂 smile", "name"]
            .map(String::from)
            .to_vec(),
        ..Module::default()
    }
}

fn random_sig(rng: &mut Rng, m: &Module) -> Sig {
    let any = m.types.len();
    let inputs: Vec<u16> = (0..rng.below(5)).map(|_| rng.below(any) as u16).collect();
    let lent = inputs
        .iter()
        .map(|&t| can_lend(m, t) && rng.percent(60))
        .collect();
    let results = match rng.below(100) {
        0..15 => 0,
        15..65 => 1,
        65..95 => 2 + rng.below(2),
        _ => 8,
    };
    Sig {
        lent,
        inputs,
        results: (0..results).map(|_| rng.below(any) as u16).collect(),
        inside: None,
        first: false,
    }
}

/// Gives each type of functions one or two that something can make a value of. The `quiet` ones only work something out, like those for
/// first values. A run for a first value may only call these.
fn cases(rng: &mut Rng, m: &mut Module, sigs: &mut Vec<Sig>, quiet: bool) {
    for at in 0..m.values.len() {
        for _ in 0..1 + rng.below(2) {
            let record = rng.below(m.records.len());
            let fields = &m.records[record].fields;
            let takes = !fields.is_empty() && rng.percent(70);
            let mut inputs = if takes { fields.clone() } else { vec![] };
            let mut lent: Vec<bool> = inputs
                .iter()
                .map(|&t| can_lend(m, t) && rng.percent(60))
                .collect();
            let of = &mut m.values[at];
            inputs.extend(&of.inputs);
            // One that only reads an input fits, whatever its type says.
            lent.extend(&of.lent);
            of.cases.push(FuncCase {
                func: sigs.len() as u32,
                takes: takes.then_some(record as u16),
            });
            sigs.push(Sig {
                inputs,
                lent,
                results: of.results.clone(),
                inside: None,
                first: quiet,
            });
        }
    }
}

fn no_values(name: String) -> Values {
    Values {
        name,
        inputs: vec![],
        lent: vec![],
        results: vec![],
        cases: vec![],
    }
}

struct Sig {
    inputs: Vec<u16>,
    lent: Vec<bool>,
    results: Vec<u16>,
    /// The kind of scope that it's inside of.
    inside: Option<u16>,
    /// It gives a state its first values, so it only reads.
    first: bool,
}

fn can_lend(m: &Module, t: u16) -> bool {
    let inner = match m.types[usize::from(t)] {
        Type::Opt(t) => m.types[usize::from(t)],
        t => t,
    };
    matches!(inner, Type::List(_) | Type::Map(..))
}

/// At least one of each kind of type, a list of texts, one of numbers and one of records, and no entry twice.
fn tables(rng: &mut Rng, m: &mut Module) {
    let records = 1 + rng.below(3);
    m.types = vec![Type::Int, Type::Num, Type::Bool, Type::Text];
    m.types.extend((0..records).map(|r| Type::Record(r as u16)));
    let values = 1 + rng.below(2);
    m.types.extend((0..values).map(|at| Type::Func(at as u16)));
    // How many lists and maps are inside each other, which decides how long a value can get.
    let mut depth = vec![0; m.types.len()];
    m.types
        .extend([Type::List(TEXT), Type::List(INT), Type::List(4)]);
    depth.extend([1, 1, 1]);
    for at in 0..3 + rng.below(6) {
        let inner = rng.below(m.types.len());
        let kind = if at < 3 { at } else { rng.below(3) };
        let (t, deep) = match kind {
            0 => (Type::List(inner as u16), depth[inner] + 1),
            1 => {
                let key = rng.pick(&[INT, BOOL, TEXT, TEXT]);
                (Type::Map(key, inner as u16), depth[inner] + 1)
            }
            _ => match m.types[inner] {
                Type::Int | Type::Num | Type::Bool | Type::Opt(_) => (Type::Opt(TEXT), 0),
                _ => (Type::Opt(inner as u16), depth[inner]),
            },
        };
        if deep <= 3 && !m.types.contains(&t) {
            m.types.push(t);
            depth.push(deep);
        } else if at == 1 {
            // There is always a map, also when the type inside is too deep.
            let usual = Type::Map(TEXT, INT);
            if !m.types.contains(&usual) {
                m.types.push(usual);
                depth.push(1);
            }
        }
    }
    // Fields can be of any type, so records can hold themselves.
    let any = m.types.len();
    m.records = (0..records)
        .map(|_| {
            let len = if rng.percent(4) { 0 } else { 1 + rng.below(4) };
            Record {
                name: String::new(),
                fields: (0..len).map(|_| rng.below(any) as u16).collect(),
            }
        })
        .collect();
    m.values = (0..values)
        .map(|at| {
            let mut some = |most| -> Vec<u16> {
                let types = 0..rng.below(most);
                types.map(|_| rng.below(any) as u16).collect()
            };
            let (inputs, results) = (some(3), some(4));
            Values {
                lent: inputs
                    .iter()
                    .map(|&t| can_lend(m, t) && rng.percent(60))
                    .collect(),
                inputs,
                results,
                ..no_values(format!("values {at}"))
            }
        })
        .collect();
}

/// A jump that doesn't know yet where it goes, and the states of the registers there.
struct Way {
    from: usize,
    states: Vec<State>,
}

/// Writes one function.
struct Body<'a> {
    rng: &'a mut Rng,
    m: &'a Module,
    sigs: &'a [Sig],
    me: usize,
    /// It may ask the engine.
    asks: bool,
    regs: Vec<u16>,
    /// The registers for calls, from `CALLS`. A call unsets all registers after its first one, so they are the last.
    calls: Vec<u16>,
    /// Only the generator itself writes these: counters and what the guards use.
    kept: Vec<bool>,
    /// The states of all registers here, or `Unset` where the check may know more.
    states: Vec<State>,
    /// Nothing goes on from the last instruction to the next one.
    over: bool,
    code: Vec<Ins>,
    /// The first of the registers in a row for each list of types that `New` and `Ret` needed.
    rows: Vec<(Vec<u16>, u8)>,
    /// The same for each function that is called, and for all else that has a row like a call.
    frames: Vec<((Op, usize), u8)>,
    place: u8,
    /// Right after `place`, as `CutT` wants it.
    len: u8,
    most: u8,
    flag: u8,
    bound: u8,
    /// How many blocks and loops are around this place.
    blocks: u32,
    loops: u32,
    left: usize,
}

impl<'a> Body<'a> {
    fn new(rng: &'a mut Rng, m: &'a Module, sigs: &'a [Sig], me: usize, asks: bool) -> Self {
        let left = 6 + rng.below(if cfg!(miri) { 4 } else { 25 });
        let mut body = Body {
            rng,
            m,
            sigs,
            me,
            asks,
            regs: vec![],
            calls: vec![],
            kept: vec![],
            states: vec![State::Unset; 256],
            over: false,
            code: vec![],
            rows: vec![],
            frames: vec![],
            place: 0,
            len: 0,
            most: 0,
            flag: 0,
            bound: 0,
            blocks: 0,
            loops: 0,
            left,
        };
        for (&t, lent) in sigs[me].inputs.iter().zip(&sigs[me].lent) {
            let r = body.reg(t, false);
            body.states[usize::from(r)] = if *lent {
                State::LentInput
            } else {
                State::Owned
            };
        }
        if sigs[me].inside.is_some() {
            body.kept[0] = true;
        }
        body.place = body.reg(INT, true);
        body.len = body.reg(INT, true);
        body.most = body.reg(INT, true);
        body.flag = body.reg(BOOL, true);
        body.bound = body.reg(NUM, true);
        body
    }

    fn build(mut self) -> Func {
        // At least one register of each type that isn't an input, so there is always one to write.
        let first = self.regs.len() as u8;
        for t in 0..self.m.types.len() as u16 {
            for _ in 0..1 + self.rng.below(2) {
                self.reg(t, false);
            }
        }
        for r in first..self.regs.len() as u8 {
            // The rest aren't set yet.
            if self.rng.percent(85) {
                self.fill(r, 0);
            }
        }
        while self.left > 0 {
            self.statement();
        }
        if self.rng.percent(5) {
            // The end is a `Back` to the return.
            let over = self.jump(Op::Jump, 0, 0, 0);
            let ret = self.code.len();
            self.ret();
            self.land(over);
            self.emit(Op::Back, 0, 0, 0, ret as i32);
        } else {
            self.ret();
        }
        let sig = &self.sigs[self.me];
        let shift = CALLS - self.regs.len() as u8;
        for ins in &mut self.code {
            // Here c is a number.
            let c = ins.op != Op::JumpLtIK;
            for r in [Some(&mut ins.a), Some(&mut ins.b), c.then_some(&mut ins.c)] {
                if let Some(r) = r.filter(|r| **r >= CALLS) {
                    *r -= shift;
                }
            }
            let wide = match ins.op {
                Op::Move => Op::MoveW,
                Op::Take => Op::TakeW,
                Op::Lend => Op::LendW,
                _ => continue,
            };
            if self.rng.percent(30) {
                *ins = Ins::wide(wide, ins.a.into(), ins.b.into());
            }
        }
        self.regs.extend(self.calls);
        Func {
            inputs: sig.inputs.len() as u8,
            lent: sig.lent.clone(),
            results: sig.results.clone(),
            regs: self.regs,
            code: self.code,
            pauses: self.asks && !sig.first,
            sets: !sig.first,
            inside: sig.inside.is_some(),
        }
    }

    // Registers. There are at most 4 inputs, 5 kept, 34 of each type, 52 in rows, and those for loops. For calls at most 60.

    fn reg(&mut self, t: u16, kept: bool) -> u8 {
        self.regs.push(t);
        self.kept.push(kept);
        assert!(self.regs.len() < usize::from(CALLS), "too many registers");
        self.regs.len() as u8 - 1
    }

    fn ty(&self, r: u8) -> u16 {
        if r < CALLS {
            self.regs[usize::from(r)]
        } else {
            self.calls[usize::from(r - CALLS)]
        }
    }

    fn state(&self, r: u8) -> State {
        self.states[usize::from(r)]
    }

    /// All of this type, and with these states.
    fn all(&self, t: u16, ok: impl Fn(&Self, u8) -> bool) -> Vec<u8> {
        let calls = CALLS..CALLS + self.calls.len() as u8;
        let all = (0..self.regs.len() as u8).chain(calls);
        all.filter(|&r| self.ty(r) == t && ok(self, r)).collect()
    }

    fn is_kept(&self, r: u8) -> bool {
        r < CALLS && self.kept[usize::from(r)]
    }

    /// Whether this may be written. At the end of a loop all has to be as it was at its start, and nothing gives a lent input
    /// back.
    fn writable(&self, r: u8) -> bool {
        let input = usize::from(r) < self.sigs[self.me].inputs.len();
        let lent = input && self.state(r) == State::LentInput;
        !self.is_kept(r) && (self.loops == 0 || !lent)
    }

    /// One to write.
    fn dst(&mut self, t: u16) -> u8 {
        let all = self.all(t, Self::writable);
        self.rng.pick(&all)
    }

    /// One with these states. When there is none, it makes a new value, which isn't lost in the next call.
    fn some(&mut self, t: u16, ok: impl Fn(&Self, u8) -> bool) -> u8 {
        let all = self.all(t, ok);
        if all.is_empty() {
            let all = self.all(t, |me, r| r < CALLS && me.writable(r));
            let r = self.rng.pick(&all);
            self.zero(r);
            return r;
        }
        self.rng.pick(&all)
    }

    /// One to read.
    fn src(&mut self, t: u16) -> u8 {
        self.some(t, |me, r| me.state(r) != State::Unset)
    }

    /// One that can be changed or taken.
    fn own(&mut self, t: u16) -> u8 {
        self.some(t, |me, r| !me.is_kept(r) && me.state(r) == State::Owned)
    }

    fn a_lendable(&mut self) -> u16 {
        let m = self.m;
        let all: Vec<u16> = (0..m.types.len() as u16)
            .filter(|&t| can_lend(m, t))
            .collect();
        self.rng.pick(&all)
    }

    fn a_type(&mut self, ok: impl Fn(Type) -> bool) -> u16 {
        let all: Vec<u16> = (0..self.m.types.len())
            .filter(|&t| ok(self.m.types[t]))
            .map(|t| t as u16)
            .collect();
        self.rng.pick(&all)
    }

    fn a_list(&mut self) -> (u16, u16) {
        let t = self.a_type(|t| matches!(t, Type::List(_)));
        match self.m.types[usize::from(t)] {
            Type::List(item) => (t, item),
            _ => unreachable!(),
        }
    }

    fn a_map(&mut self) -> (u16, u16, u16) {
        let t = self.a_type(|t| matches!(t, Type::Map(..)));
        match self.m.types[usize::from(t)] {
            Type::Map(key, value) => (t, key, value),
            _ => unreachable!(),
        }
    }

    fn a_record(&mut self) -> (u16, &'a [u16]) {
        let t = self.a_type(|t| matches!(t, Type::Record(_)));
        match self.m.types[usize::from(t)] {
            Type::Record(r) => (t, &self.m.records[usize::from(r)].fields),
            _ => unreachable!(),
        }
    }

    fn an_opt(&mut self) -> (u16, u16) {
        let t = self.a_type(|t| matches!(t, Type::Opt(_)));
        match self.m.types[usize::from(t)] {
            Type::Opt(inner) => (t, inner),
            _ => unreachable!(),
        }
    }

    // Code

    fn emit(&mut self, op: Op, a: u8, b: u8, c: u8, k: i32) {
        self.code.push(Ins { op, a, b, c, k });
        match op {
            Op::Back | Op::Ret | Op::Stop | Op::Quit => self.over = true,
            Op::Loop
            | Op::Each
            | Op::SetF
            | Op::AddF
            | Op::MulAddN
            | Op::SetS
            | Op::AddS
            | Op::Close
            | Op::Undo => {}
            Op::Take => {
                self.set(b, State::Unset);
                self.set(a, State::Owned);
            }
            Op::Lend => {
                let state = match self.state(b) {
                    State::Owned => State::Lent(b.into()),
                    lent => lent,
                };
                self.set(a, state);
            }
            Op::Call
            | Op::CallF
            | Op::Ask
            | Op::Tell
            | Op::Single
            | Op::Together
            | Op::Open
            | Op::Forget => {
                let results = self.results(op, k as usize).len() as u8;
                for r in a..=255 {
                    self.set(r, State::Unset);
                }
                self.own_row(a, results);
            }
            Op::GetS => self.own_row(a, self.holds(k as usize).len() as u8),
            Op::Current => self.own_row(a, 2),
            // Also what changes a.
            _ => self.set(a, State::Owned),
        }
    }

    fn own_row(&mut self, first: u8, len: u8) {
        for r in first..first + len {
            self.set(r, State::Owned);
        }
    }

    fn set(&mut self, r: u8, new: State) {
        for state in &mut self.states {
            if *state == State::Lent(r.into()) {
                *state = State::Unset;
            }
        }
        self.states[usize::from(r)] = new;
    }

    /// A jump forward. `TryL`, `TryM` and `JumpNil` set a when they go on.
    fn jump(&mut self, op: Op, a: u8, b: u8, c: u8) -> Way {
        let way = Way {
            from: self.code.len(),
            states: self.states.clone(),
        };
        self.code.push(Ins { op, a, b, c, k: 0 });
        match op {
            Op::Jump => self.over = true,
            Op::TryL | Op::TryM | Op::JumpNil => self.set(a, State::Owned),
            _ => {}
        }
        way
    }

    /// The jump goes to the next instruction. There is always one, because a function ends with more code.
    fn land(&mut self, way: Way) {
        self.code[way.from].k = self.code.len() as i32;
        if std::mem::take(&mut self.over) {
            self.states = way.states;
            return;
        }
        for (state, other) in self.states.iter_mut().zip(way.states) {
            if *state != other {
                *state = State::Unset;
            }
        }
    }

    /// The start of a loop, which begins with these states each time. What is lent or in a register for calls counts as not
    /// set, so that `again` has less to do.
    fn top(&mut self) -> Vec<State> {
        for (r, state) in self.states.iter_mut().enumerate() {
            let input = r < self.sigs[self.me].inputs.len();
            let lent = matches!(state, State::Lent(_)) || *state == State::LentInput && !input;
            if lent || r >= usize::from(CALLS) {
                *state = State::Unset;
            }
        }
        self.states.clone()
    }

    /// Sets what was `Owned` at the start of a loop and isn't any more.
    fn again(&mut self, top: &[State]) {
        for r in 0..CALLS {
            match (top[usize::from(r)], self.state(r)) {
                (State::Owned, State::Owned) => {}
                (State::Owned, State::Lent(_) | State::LentInput) if self.rng.percent(50) => {
                    self.emit(Op::Move, r, r, 0, 0);
                }
                (State::Owned, _) => self.zero(r),
                _ => {}
            }
        }
    }

    /// Puts the zero of its type in `r`.
    fn zero(&mut self, r: u8) {
        let op = match self.m.types[usize::from(self.ty(r))] {
            Type::Int => Op::Int,
            // The first number isn't zero, which is as good.
            Type::Num => Op::Num,
            Type::Bool => Op::Bool,
            Type::Text => Op::Text,
            Type::List(_) => Op::NewL,
            Type::Map(..) => Op::NewM,
            Type::Record(_) => Op::NoRow,
            Type::Opt(_) => Op::Nil,
            Type::Scope(_) | Type::Func(_) => Op::NoRow,
        };
        self.emit(op, r, 0, 0, 0);
    }

    fn small(&mut self, most: usize) -> i32 {
        self.rng.below(2 * most + 1) as i32 - most as i32
    }

    /// Makes a new value in `r`.
    fn fill(&mut self, r: u8, depth: u32) {
        let t = self.ty(r);
        match self.m.types[usize::from(t)] {
            // One that nobody gave a value.
            Type::Func(_) if self.rng.percent(4) => self.emit(Op::NoRow, r, 0, 0, 0),
            Type::Func(of) => {
                let (m, sigs) = (self.m, self.sigs);
                let cases = &m.values[usize::from(of)].cases;
                // A first value needs one that does nothing. Now and then it gets another one, which ends it.
                let quiet = sigs[self.me].first && self.rng.percent(95);
                let fits = |case: &FuncCase| !quiet || sigs[case.func as usize].first;
                let all: Vec<_> = (0..cases.len()).filter(|&k| fits(&cases[k])).collect();
                let k = self.rng.pick(&all);
                let fields = |record| &m.records[usize::from(record)].fields;
                let b = cases[k]
                    .takes
                    .map_or(0, |it| self.row(fields(it), depth, false));
                self.emit(Op::NewF, r, b, 0, k as i32);
            }
            Type::Scope(_) if self.rng.percent(40) => self.emit(Op::NoRow, r, 0, 0, 0),
            Type::Scope(kind) => {
                let (found, skips) = self.current(kind);
                self.emit(Op::Move, r, found, 0, 0);
                // Where it's skipped, r has to be set too.
                if !skips.is_empty() {
                    let end = self.jump(Op::Jump, 0, 0, 0);
                    skips.into_iter().for_each(|skip| self.land(skip));
                    self.emit(Op::NoRow, r, 0, 0, 0);
                    self.land(end);
                }
            }
            Type::Int if self.rng.percent(20) => {
                let all = if self.rng.percent(4) {
                    self.m.ints.len()
                } else {
                    LARGE
                };
                let k = self.rng.below(all) as i32;
                self.emit(Op::IntK, r, 0, 0, k);
            }
            Type::Int => {
                let k = self.small(20);
                self.emit(Op::Int, r, 0, 0, k);
            }
            Type::Num => {
                let all = if self.rng.percent(10) {
                    self.m.nums.len()
                } else {
                    ODD
                };
                let k = self.rng.below(all) as i32;
                self.emit(Op::Num, r, 0, 0, k);
            }
            Type::Bool => {
                let k = self.rng.below(2) as i32;
                self.emit(Op::Bool, r, 0, 0, k);
            }
            Type::Text => {
                let k = self.rng.below(self.m.texts.len()) as i32;
                self.emit(Op::Text, r, 0, 0, k);
            }
            Type::List(item) => {
                self.emit(Op::NewL, r, 0, 0, 0);
                for _ in 0..self.rng.below(4) {
                    let b = self.src(item);
                    self.emit(Op::Push, r, b, 0, 0);
                }
            }
            Type::Map(key, value) => {
                self.emit(Op::NewM, r, 0, 0, 0);
                for _ in 0..self.rng.below(4) {
                    let (b, c) = (self.src(key), self.src(value));
                    self.emit(Op::SetM, r, b, c, 0);
                }
            }
            Type::Record(at) => {
                let b = self.row(&self.m.records[usize::from(at)].fields, depth, false);
                self.emit(Op::New, r, b, 0, 0);
            }
            Type::Opt(inner) => {
                if self.rng.percent(75) {
                    let b = self.src(inner);
                    self.emit(Op::Some, r, b, 0, 0);
                } else {
                    self.emit(Op::Nil, r, 0, 0, 0);
                }
            }
        }
    }

    /// Registers in a row with values of these types. All of them are `Owned` if they are for `Ret`.
    fn row(&mut self, types: &[u16], depth: u32, owned: bool) -> u8 {
        let known = self.rows.iter().find(|(row, _)| row == types);
        let first = match known {
            Some((_, first)) => *first,
            None => {
                let first = self.regs.len() as u8;
                for &t in types {
                    self.reg(t, false);
                }
                self.rows.push((types.to_vec(), first));
                first
            }
        };
        for (r, &t) in (first..).zip(types) {
            // A record in a record in a record would never end.
            if depth < 2 && self.rng.percent(40) {
                self.fill(r, depth + 1);
            } else {
                self.pass(r, t, !owned);
            }
        }
        self.complete(first, types.len(), |me, r| match me.state(r) {
            State::Unset => false,
            State::Owned => true,
            _ => !owned,
        });
        first
    }

    /// Puts a value that is in another register in `r`: a second place for it, or this one instead, or lent.
    fn pass(&mut self, r: u8, t: u16, may_lend: bool) {
        let how = self.rng.below(100);
        if how < 35 && may_lend && can_lend(self.m, t) {
            // Not from a register for calls, because the next call begins before those.
            let ok = |me: &Self, b: u8| {
                let from = match me.state(b) {
                    State::Unset => return false,
                    State::Lent(s) => u8::try_from(s).expect("it has few registers"),
                    _ => b,
                };
                b != r && b < CALLS && from != r && from < CALLS
            };
            let all = self.all(t, ok);
            if !all.is_empty() {
                let b = self.rng.pick(&all);
                self.emit(Op::Lend, r, b, 0, 0);
                return;
            }
        } else if how < 65 {
            let ok = |me: &Self, b| b != r && !me.is_kept(b) && me.state(b) == State::Owned;
            let all = self.all(t, ok);
            if !all.is_empty() {
                let b = self.rng.pick(&all);
                self.emit(Op::Take, r, b, 0, 0);
                return;
            }
        }
        // A list from a `Move` is shared, and a new one isn't.
        let b = self.src(t);
        self.emit(Op::Move, r, b, 0, 0);
    }

    /// Sets those of a row that aren't ready: a value for a later one may have been taken out of an earlier one.
    fn complete(&mut self, first: u8, len: usize, ok: impl Fn(&Self, u8) -> bool) {
        while let Some(r) = (first..).take(len).find(|&r| !ok(self, r)) {
            self.zero(r);
        }
    }

    fn block(&mut self) {
        self.blocks += 1;
        for _ in 0..1 + self.rng.below(4) {
            self.statement();
        }
        self.blocks -= 1;
    }

    /// Reads the clock or a random number.
    fn now(&mut self) {
        let k = self.rng.below(Now::ALL.len());
        let ty = if k == Now::Num as usize { NUM } else { INT };
        let (b, c) = (self.src(INT), self.src(INT));
        let a = self.dst(ty);
        self.emit(Op::Now, a, b, c, k as i32);
    }

    fn statement(&mut self) {
        self.left = self.left.saturating_sub(1);
        if self.asks && self.rng.percent(35) {
            return self.scoped();
        }
        if self.rng.percent(2) {
            return self.now();
        }
        match self.rng.below(48) {
            0..=5 => self.int(),
            6..=8 => self.num(),
            9..=11 => self.compare(),
            12..=13 => self.text(),
            14..=18 => self.list(),
            19..=22 => self.map(),
            23..=25 => self.record(),
            26..=27 => self.opt(),
            28..=29 => {
                let t = self.a_type(|_| true);
                let (a, b) = (self.dst(t), self.src(t));
                self.emit(Op::Move, a, b, 0, 0);
            }
            30..=31 => {
                let t = self.a_type(|_| true);
                let r = self.dst(t);
                self.fill(r, 0);
            }
            32..=33 => self.call(),
            34 => self.call_value(),
            35..=36 if self.blocks < 3 => self.choice(),
            37..=38 if self.blocks < 3 => self.repeat(),
            39 if self.blocks > 0 && self.rng.percent(15) => {
                if self.rng.percent(30) {
                    let k = self.rng.below(10) as i32;
                    self.emit(Op::Stop, 0, 0, 0, k);
                } else {
                    self.ret();
                }
            }
            40..=43 => {
                let t = self.a_lendable();
                let a = self.dst(t);
                self.pass(a, t, true);
            }
            45..=46 => self.call_value(),
            44 => {
                // One that is lent from a register for calls, until the next call.
                let t = self.a_lendable();
                let (a, b) = (self.dst(t), self.src(t));
                if a != b && self.state(b) != State::Lent(a.into()) {
                    self.emit(Op::Lend, a, b, 0, 0);
                }
            }
            _ => self.int(),
        }
    }

    fn ret(&mut self) {
        let sigs = self.sigs;
        let a = match sigs[self.me].results[..] {
            [] => 0,
            [t] if self.rng.percent(70) => self.own(t),
            ref results => self.row(results, 1, true),
        };
        self.emit(Op::Ret, a, 0, 0, 0);
    }

    fn int(&mut self) {
        let (a, b, mut c) = (self.dst(INT), self.src(INT), self.src(INT));
        let op = self.rng.pick(&[
            Op::AddI,
            Op::SubI,
            Op::MulI,
            Op::DivI,
            Op::RemI,
            Op::AddIK,
            Op::MulIK,
            Op::RemIK,
        ]);
        let mut k = 0;
        match op {
            Op::DivI | Op::RemI if self.rng.percent(95) => {
                let by = self.rng.pick(&[-10, -3, -1, 1, 2, 7]);
                c = self.place;
                self.emit(Op::Int, c, 0, 0, by);
            }
            Op::AddIK => k = self.small(100),
            Op::MulIK => k = self.small(10),
            Op::RemIK => k = 1 + self.rng.below(100) as i32,
            _ => {}
        }
        if matches!(op, Op::AddIK | Op::MulIK | Op::RemIK) {
            c = 0;
        }
        self.emit(op, a, b, c, k);
        let grows = matches!(op, Op::MulI | Op::MulIK);
        if self.rng.percent(if grows { 98 } else { 60 }) {
            self.emit(Op::RemIK, a, a, 0, 1000);
        }
    }

    fn num(&mut self) {
        let (b, c) = (self.src(NUM), self.src(NUM));
        // `MulAddN` also reads a.
        let a = self.own(NUM);
        let whole = self.src(INT);
        if self.rng.percent(20) {
            return self.floor(b);
        }
        match self.rng.below(8) {
            0 => self.emit(Op::AddN, a, b, c, 0),
            1 => self.emit(Op::SubN, a, b, c, 0),
            2 => self.emit(Op::MulN, a, b, c, 0),
            3 => self.emit(Op::DivN, a, b, c, 0),
            4 => self.emit(Op::MulAddN, a, b, c, 0),
            5 => self.emit(Op::ScaleN, a, whole, c, 0),
            6 => self.emit(Op::RemN, a, b, c, 0),
            _ => self.emit(Op::ToNum, a, whole, 0, 0),
        };
    }

    fn floor(&mut self, b: u8) {
        let a = self.dst(INT);
        let mut skips = vec![];
        if self.rng.percent(95) {
            // Not a number is below nothing, so it skips too. Number 4 is 1e6, and number 3 is below 0.
            for (k, op) in [(4, Op::LtN), (3, Op::LeN)] {
                self.emit(Op::Num, self.bound, 0, 0, k);
                let (x, y) = if k == 4 {
                    (b, self.bound)
                } else {
                    (self.bound, b)
                };
                self.emit(op, self.flag, x, y, 0);
                skips.push(self.jump(Op::JumpNot, self.flag, 0, 0));
            }
        }
        self.emit(Op::Floor, a, b, 0, 0);
        for skip in skips {
            self.land(skip);
        }
    }

    fn compare(&mut self) {
        let a = self.dst(BOOL);
        let (op, t) = self.rng.pick(&[
            (Op::EqI, INT),
            (Op::EqI, BOOL),
            (Op::LtI, INT),
            (Op::LeI, INT),
            (Op::EqN, NUM),
            (Op::LtN, NUM),
            (Op::LeN, NUM),
            (Op::EqT, TEXT),
            (Op::LtT, TEXT),
            (Op::EqR, TEXT),
            (Op::Not, BOOL),
        ]);
        let t = if op == Op::EqR { self.a_record().0 } else { t };
        let b = self.src(t);
        let c = if op == Op::Not { 0 } else { self.src(t) };
        self.emit(op, a, b, c, 0);
    }

    fn text(&mut self) {
        let (b, c) = (self.src(TEXT), self.src(TEXT));
        match self.rng.below(15) {
            0 => {
                let a = self.dst(INT);
                self.emit(Op::LenT, a, b, 0, 0);
            }
            1 => {
                let (a, b) = (self.dst(TEXT), self.src(INT));
                self.emit(Op::IntT, a, b, 0, 0);
            }
            2 => {
                let (a, b) = (self.dst(TEXT), self.src(NUM));
                self.emit(Op::NumT, a, b, 0, 0);
            }
            3 => {
                let a = self.dst(INT);
                self.emit(Op::FindT, a, b, c, 0);
            }
            4..=5 => {
                let (from, more) = (self.src(INT), self.rng.below(5) as i32);
                self.emit(Op::RemIK, self.place, from, 0, 4);
                self.emit(Op::AddIK, self.len, self.place, 0, more);
                self.emit(Op::LenT, self.most, b, 0, 0);
                let skip = self.rng.percent(98);
                let skip = skip.then(|| self.jump(Op::JumpLtI, self.most, self.len, 0));
                let a = self.dst(TEXT);
                self.emit(Op::CutT, a, b, self.place, 0);
                skip.into_iter().for_each(|skip| self.land(skip));
            }
            6..=7 => {
                let t = self.a_type(|t| t == Type::List(TEXT));
                let a = self.dst(t);
                self.emit(Op::SplitT, a, b, c, 0);
            }
            8 => {
                let t = self.a_type(|t| t == Type::List(TEXT));
                let (a, list) = (self.dst(TEXT), self.src(t));
                self.emit(Op::JoinL, a, list, c, 0);
                // A long one, which `SplitT` can make a long list of. But it doesn't get longer all the time.
                self.emit(Op::LenT, self.len, a, 0, 0);
                let fine = self.jump(Op::JumpLtIK, self.len, 0, 200);
                self.emit(Op::Text, a, 0, 0, 2);
                self.land(fine);
            }
            9 => {
                let mut code = self.src(INT);
                // Most numbers that come up have no character.
                if self.rng.percent(95) {
                    let most = self.rng.pick(&[128, 0x3000, 0xD800]);
                    self.emit(Op::RemIK, self.place, code, 0, most);
                    if self.rng.percent(20) {
                        self.emit(Op::AddIK, self.place, self.place, 0, 0xE000);
                    }
                    code = self.place;
                }
                let a = self.dst(TEXT);
                self.emit(Op::CharT, a, code, 0, 0);
            }
            10 => {
                let t = self.a_type(|t| t == Type::List(INT));
                let a = self.dst(t);
                self.emit(Op::CodesT, a, b, 0, 0);
            }
            11 => {
                let mut from = b;
                // Most texts that come up are no number.
                if self.rng.percent(80) {
                    let (text, num) = (self.dst(TEXT), self.src(NUM));
                    self.emit(Op::NumT, text, num, 0, 0);
                    from = text;
                    if self.rng.percent(60) {
                        // More digits, also behind a point.
                        let (last, int) = (self.dst(TEXT), self.src(INT));
                        self.emit(Op::IntT, last, int, 0, 0);
                        self.emit(Op::Join, last, from, last, 0);
                        from = last;
                    }
                }
                let a = self.dst(NUM);
                self.emit(Op::ReadN, a, from, 0, 0);
            }
            _ => {
                // Joining a text with itself in a loop would fill the memory.
                let skips = [b, c].map(|r| self.short(Op::LenT, r, 30));
                let a = self.dst(TEXT);
                self.emit(Op::Join, a, b, c, 0);
                for skip in skips {
                    self.land(skip);
                }
            }
        }
    }

    /// Goes on when the length of `r` is below `most`. Else the jump that it gives back skips what comes next.
    fn short(&mut self, len: Op, r: u8, most: u8) -> Way {
        self.emit(len, self.len, r, 0, 0);
        let on = self.jump(Op::JumpLtIK, self.len, 0, most);
        let skip = self.jump(Op::Jump, 0, 0, 0);
        self.land(on);
        skip
    }

    /// Puts a place into `self.place`. The jump that it gives back skips what comes next when `r` is too short for it.
    fn inside(&mut self, len: Op, r: u8) -> Option<Way> {
        let b = self.src(INT);
        self.emit(Op::RemIK, self.place, b, 0, 4);
        if self.rng.percent(2) {
            return None;
        }
        self.emit(len, self.len, r, 0, 0);
        Some(self.jump(Op::JumpLeI, self.len, self.place, 0))
    }

    fn list(&mut self) {
        let (t, item) = self.a_list();
        let (list, own) = (self.src(t), self.own(t));
        let (from, to) = (self.src(item), self.dst(item));
        match self.rng.below(15) {
            0 => {
                let a = self.dst(INT);
                self.emit(Op::LenL, a, list, 0, 0);
            }
            1 => {
                let c = self.src(INT);
                let miss = self.jump(Op::TryL, to, list, c);
                self.block();
                self.land(miss);
            }
            2..=3 => {
                let skip = self.short(Op::LenL, own, 5);
                self.emit(Op::Push, own, from, 0, 0);
                self.land(skip);
            }
            4..=5 => {
                let skip = self.inside(Op::LenL, list);
                self.emit(Op::GetL, to, list, self.place, 0);
                skip.into_iter().for_each(|skip| self.land(skip));
            }
            6 => {
                let skip = self.inside(Op::LenL, own);
                self.emit(Op::SetL, own, self.place, from, 0);
                skip.into_iter().for_each(|skip| self.land(skip));
            }
            7 => {
                let skip = self.inside(Op::LenL, own);
                self.emit(Op::RemoveL, own, self.place, 0, 0);
                skip.into_iter().for_each(|skip| self.land(skip));
            }
            8..=9 => {
                let short = self.short(Op::LenL, own, 100);
                let skip = self.inside(Op::LenL, own);
                self.emit(Op::Insert, own, self.place, from, 0);
                skip.into_iter().for_each(|skip| self.land(skip));
                self.land(short);
            }
            10..=11 => {
                let ok = |me: &Self, b| {
                    b != own && ![State::Unset, State::Lent(own.into())].contains(&me.state(b))
                };
                let all = self.all(t, ok);
                if !all.is_empty() {
                    let b = self.rng.pick(&all);
                    let skip = self.short(Op::LenL, own, 5);
                    self.emit(Op::Append, own, b, 0, 0);
                    self.land(skip);
                }
            }
            12 => {
                let m = self.m;
                let places = self.a_type(|t| t == Type::List(INT));
                let items = self.a_type(|t| match t {
                    Type::List(item) => {
                        matches!(
                            m.types[usize::from(item)],
                            Type::Int | Type::Num | Type::Text
                        )
                    }
                    _ => false,
                });
                let (a, b) = (self.dst(places), self.src(items));
                self.emit(Op::SortL, a, b, 0, 0);
            }
            _ => self.column(),
        }
    }

    /// Reads a field of the records in a list.
    fn column(&mut self) {
        let m = self.m;
        let t = self.a_type(|t| match t {
            Type::List(item) => matches!(m.types[usize::from(item)], Type::Record(_)),
            _ => false,
        });
        let Type::List(item) = self.m.types[usize::from(t)] else {
            unreachable!()
        };
        let Type::Record(record) = self.m.types[usize::from(item)] else {
            unreachable!()
        };
        let fields = &self.m.records[usize::from(record)].fields;
        if fields.is_empty() {
            return;
        }
        let k = self.rng.below(fields.len());
        let (a, list) = (self.dst(fields[k]), self.src(t));
        if [INT, NUM].contains(&fields[k]) && self.rng.percent(60) {
            self.emit(Op::SumF, a, list, 0, k as i32);
        } else {
            let skip = self.inside(Op::LenL, list);
            self.emit(Op::GetLF, a, list, self.place, k as i32);
            skip.into_iter().for_each(|skip| self.land(skip));
        }
    }

    fn map(&mut self) {
        let (t, key, value) = self.a_map();
        let (map, own, at) = (self.src(t), self.own(t), self.src(key));
        match self.rng.below(7) {
            0 => {
                let a = self.dst(INT);
                self.emit(Op::LenM, a, map, 0, 0);
            }
            1..=2 => {
                let to = self.dst(value);
                let miss = self.jump(Op::TryM, to, map, at);
                self.block();
                self.land(miss);
            }
            3..=4 => {
                let from = self.src(value);
                let skip = self.short(Op::LenM, own, 5);
                self.emit(Op::SetM, own, at, from, 0);
                self.land(skip);
            }
            5 => {
                self.emit(Op::RemoveM, own, at, 0, 0);
            }
            _ => {
                let to = self.dst(key);
                let skip = self.inside(Op::LenM, map);
                self.emit(Op::KeyM, to, map, self.place, 0);
                skip.into_iter().for_each(|skip| self.land(skip));
            }
        }
    }

    fn record(&mut self) {
        let (t, fields) = self.a_record();
        if fields.is_empty() {
            return;
        }
        let k = self.rng.below(fields.len());
        if self.sigs[self.me].first || self.rng.percent(50) {
            let (a, b) = (self.dst(fields[k]), self.src(t));
            self.emit(Op::GetF, a, b, 0, k as i32);
        } else {
            let b = self.src(fields[k]);
            let a = self.own(t);
            // A zero record can't be written, so most of the time there is a new one first.
            if self.rng.percent(85) {
                self.fill(a, 0);
            }
            // Making the new one may have taken it.
            let b = if self.state(b) == State::Unset {
                self.src(fields[k])
            } else {
                b
            };
            if matches!(fields[k], INT | NUM) && self.rng.percent(50) {
                let less = self.rng.below(2) as u8;
                self.emit(Op::AddF, a, b, less, k as i32);
            } else {
                self.emit(Op::SetF, a, b, 0, k as i32);
            }
        }
    }

    fn opt(&mut self) {
        let (t, inner) = self.an_opt();
        if self.rng.percent(30) {
            let r = self.dst(t);
            self.fill(r, 0);
        } else {
            let (a, b) = (self.dst(inner), self.src(t));
            let nil = self.jump(Op::JumpNil, a, b, 0);
            self.block();
            self.land(nil);
        }
    }

    fn call(&mut self) {
        // Calls go to later functions, so they end. Sometimes one goes anywhere, which can be `Bug::Depth`.
        let first = if self.rng.percent(1) { 0 } else { self.me + 1 };
        if first == self.sigs.len() || (self.loops > 1 && self.rng.percent(80)) {
            return;
        }
        // Those for first values are no use here, and are the last.
        let most = self.sigs.iter().filter(|sig| !sig.first).count();
        if self.sigs[self.me].first || first >= most {
            return;
        }
        let k = first + self.rng.below(most - first);
        self.ask(Op::Call, k);
    }

    fn call_value(&mut self) {
        // What a value calls has none itself, or few would end. Sometimes one does, which can be `Bug::Depth`.
        let mut cases = self.m.values.iter().flat_map(|of| &of.cases);
        let one = cases.any(|case| case.func as usize == self.me);
        let deep = self.loops > 1 && self.rng.percent(80);
        if !deep && (!one || self.rng.percent(1)) {
            let k = self.rng.below(self.m.values.len());
            self.ask(Op::CallF, k);
        }
    }

    /// The types of what a row like that of a call gives.
    fn results(&self, op: Op, k: usize) -> Vec<u16> {
        match op {
            Op::Call => self.sigs[k].results.clone(),
            Op::CallF => self.m.values[k].results.clone(),
            Op::Ask => self.m.effects[k].results.clone(),
            Op::Single => self.sigs[self.m.starts[k].func as usize].results.clone(),
            Op::Together => {
                let parts = self.m.groups[k].iter();
                parts
                    .flat_map(|&f| self.sigs[f as usize].results.clone())
                    .collect()
            }
            Op::Tell | Op::Forget => Vec::new(),
            _ => vec![self.scope_type(k as u16)],
        }
    }

    /// The types of what it takes, and which of them are lent.
    fn takes(&self, op: Op, k: usize) -> (Vec<u16>, Vec<bool>) {
        let inputs = match op {
            Op::CallF => {
                let of = &self.m.values[k];
                let own = self.a_type_of(Type::Func(k as u16));
                return (
                    [&[own], &of.inputs[..]].concat(),
                    [&[false], &of.lent[..]].concat(),
                );
            }
            Op::Call => return (self.sigs[k].inputs.clone(), self.sigs[k].lent.clone()),
            Op::Ask => self.m.effects[k].inputs.clone(),
            Op::Tell => {
                let own = self.m.tells[k].inputs.iter();
                own.filter(|it| it.given.is_none())
                    .map(|it| it.ty)
                    .collect()
            }
            Op::Single => self.sigs[self.m.starts[k].func as usize].inputs.clone(),
            Op::Together => {
                let parts = self.m.groups[k].iter();
                parts
                    .flat_map(|&f| self.sigs[f as usize].inputs.clone())
                    .collect()
            }
            _ => {
                let scope = &self.m.scopes[k - 1];
                let parent = (scope.parent != 0).then(|| self.scope_type(scope.parent));
                parent
                    .into_iter()
                    .chain(scope.key.iter().copied())
                    .collect()
            }
        };
        // The interpreter copies or marks them, so all can be lent.
        let lent = vec![true; inputs.len()];
        (inputs, lent)
    }

    /// `Call`, or something else with a row like it.
    fn ask(&mut self, op: Op, k: usize) {
        let results = self.results(op, k);
        let (takes, lends) = self.takes(op, k);
        let known = self.frames.iter().find(|(what, _)| *what == (op, k));
        let a = known.map_or(CALLS + self.calls.len() as u8, |(_, a)| *a);
        if known.is_none() {
            // Without results, there is still one register before the inputs.
            let before = if results.is_empty() {
                &[INT][..]
            } else {
                &results
            };
            if self.calls.len() + before.len() + takes.len() > MOST_CALLS {
                return;
            }
            self.frames.push(((op, k), a));
            self.calls.extend(before.iter().chain(&takes));
        }
        let inputs = a + results.len().max(1) as u8;
        // Lent to a row that isn't a call, it may also be lent from the row itself.
        for ((r, &t), &lent) in (inputs..).zip(&takes).zip(&lends) {
            let new = match self.m.types[usize::from(t)] {
                Type::Scope(_) => 0,
                Type::Func(_) => 60,
                _ => 20,
            };
            if self.rng.percent(new) {
                self.fill(r, 1);
            } else {
                self.pass(r, t, lent);
            }
        }
        self.complete(inputs, takes.len(), |me, r| match me.state(r) {
            State::Unset => false,
            State::Owned => true,
            State::Lent(s) => lends[usize::from(r - inputs)] && s < a.into(),
            State::LentInput => lends[usize::from(r - inputs)],
        });
        self.emit(op, a, 0, 0, k as i32);
        // The other results stay where they are, until the next call.
        for (r, &t) in (a..).zip(&results) {
            if self.rng.percent(60) {
                let to = self.dst(t);
                if to != r && self.state(r) == State::Owned {
                    let op = self.rng.pick(&[Op::Take, Op::Move]);
                    self.emit(op, to, r, 0, 0);
                }
            }
        }
    }

    // Scopes, states and asking the engine

    fn scope_type(&self, kind: u16) -> u16 {
        self.a_type_of(Type::Scope(kind))
    }

    fn a_type_of(&self, ty: Type) -> u16 {
        let at = self.m.types.iter().position(|t| *t == ty);
        at.expect("each kind has its type") as u16
    }

    /// The types of a state's values.
    fn holds(&self, state: usize) -> &'a [u16] {
        &self.sigs[self.m.states[state].first as usize].results
    }

    /// Registers in a row with these types, as they are.
    fn row_of(&mut self, types: &[u16]) -> u8 {
        if let Some((_, first)) = self.rows.iter().find(|(row, _)| row == types) {
            return *first;
        }
        let first = self.regs.len() as u8;
        for &t in types {
            self.reg(t, false);
        }
        self.rows.push((types.to_vec(), first));
        first
    }

    /// A register with a scope that was open a moment ago. The jumps skip what comes next when there is none.
    fn current(&mut self, kind: u16) -> (u8, Vec<Way>) {
        let own = self.scope_type(kind);
        let sig = &self.sigs[self.me];
        if sig.inside == Some(kind) && self.rng.percent(80) {
            return (0, vec![]);
        }
        let parent = self.m.scopes[usize::from(kind) - 1].parent;
        let (around, mut skips) = if parent == 0 {
            (0, vec![])
        } else {
            self.current(parent)
        };
        let row = self.row_of(&[BOOL, own]);
        self.emit(Op::Current, row, around, 0, kind.into());
        if self.rng.percent(97) {
            skips.push(self.jump(Op::JumpNot, row, 0, 0));
        }
        (row + 1, skips)
    }

    fn scoped(&mut self) {
        let first = self.sigs[self.me].first;
        let state = self.rng.below(self.m.states.len());
        let kind = self.m.states[state].scope;
        let some = ACCOUNT + self.rng.below(2) as u16;
        // Tasks only start those after them, so that all of them end.
        let tasks = self.m.starts.len();
        // It changes nothing, so the check takes it everywhere. For a first value it ends like a bug.
        if first && self.m.scopes[usize::from(TERM) - 1].many && self.rng.percent(1) {
            return self.ask(Op::Open, TERM.into());
        }
        // What only tells may be in a first value too.
        if first && self.rng.percent(10) {
            if !self.m.tells.is_empty() {
                let k = self.rng.below(self.m.tells.len());
                self.ask(Op::Tell, k);
            }
            return;
        }
        match self.rng.below(if first { 40 } else { 100 }) {
            0..22 => {
                let types = self.holds(state);
                let (scope, skips) = self.scope_of(kind);
                let row = self.row_of(types);
                self.emit(Op::GetS, row, scope, 0, state as i32);
                for (r, &t) in (row..).zip(types) {
                    if self.rng.percent(50) {
                        let to = self.dst(t);
                        self.emit(Op::Move, to, r, 0, 0);
                    }
                }
                skips.into_iter().for_each(|skip| self.land(skip));
            }
            22..30 => {
                let (scope, skips) = self.scope_of(some);
                let key = &self.m.scopes[usize::from(some) - 1].key;
                let k = self.rng.below(key.len());
                let a = self.dst(key[k]);
                self.emit(Op::KeyS, a, scope, 0, k as i32);
                skips.into_iter().for_each(|skip| self.land(skip));
            }
            30..34 => {
                let (scope, skips) = self.scope_of(TERM);
                let to = self.scope_type(ACCOUNT);
                let a = self.dst(to);
                self.emit(Op::Outer, a, scope, 0, 0);
                skips.into_iter().for_each(|skip| self.land(skip));
            }
            34..40 => {
                let t = self.scope_type(some);
                let a = self.dst(t);
                self.fill(a, 0);
            }
            40..64 => {
                let row = self.row(self.holds(state), 1, false);
                let (scope, skips) = self.scope_of(kind);
                // Finding the scope may have changed the row.
                self.complete(row, self.holds(state).len(), |me, r| {
                    me.state(r) != State::Unset
                });
                if matches!(self.holds(state), [INT | NUM]) && self.rng.percent(60) {
                    let less = self.rng.below(2) as u8;
                    self.emit(Op::AddS, row, scope, less, state as i32);
                } else {
                    self.emit(Op::SetS, row, scope, 0, state as i32);
                }
                skips.into_iter().for_each(|skip| self.land(skip));
            }
            64..73 => self.ask(Op::Open, some.into()),
            73 => self.ask(Op::Forget, some.into()),
            74..77 => {
                let (scope, skips) = self.scope_of(some);
                self.emit(Op::Close, scope, 0, 0, 0);
                skips.into_iter().for_each(|skip| self.land(skip));
            }
            77..86 => {
                let k = self.rng.below(self.m.effects.len());
                if !self.m.effects[k].tells {
                    self.ask(Op::Ask, k);
                } else {
                    let k = self.rng.below(self.m.tells.len());
                    self.ask(Op::Tell, k);
                }
            }
            86..92 if self.me + 1 < tasks => {
                let k = self.me + 1 + self.rng.below(tasks - self.me - 1);
                self.ask(Op::Single, k);
            }
            92..96 if self.me + 2 < tasks => {
                let k = self.rng.below(self.m.groups.len());
                self.ask(Op::Together, k);
            }
            96..98 => self.emit(Op::Undo, 0, 0, 0, 0),
            98 if self.blocks > 0 => self.emit(Op::Quit, 0, 0, 0, 0),
            _ => {}
        }
    }

    /// The same as `current` for a kind that may be the app, or now and then any scope at all.
    fn scope_of(&mut self, kind: u16) -> (u8, Vec<Way>) {
        if kind == 0 {
            return (0, vec![]);
        }
        if self.rng.percent(4) {
            let t = self.scope_type(kind);
            return (self.src(t), vec![]);
        }
        self.current(kind)
    }

    fn choice(&mut self) {
        let (flag, x, y) = (self.src(BOOL), self.src(INT), self.src(INT));
        let c = self.rng.below(256) as u8;
        let other = match self.rng.below(5) {
            0 => self.jump(Op::JumpIf, flag, 0, 0),
            1 => self.jump(Op::JumpNot, flag, 0, 0),
            2 => self.jump(Op::JumpLtI, x, y, 0),
            3 => self.jump(Op::JumpLeI, x, y, 0),
            _ => self.jump(Op::JumpLtIK, x, 0, c),
        };
        self.block();
        if self.rng.percent(50) {
            let end = self.jump(Op::Jump, 0, 0, 0);
            self.land(other);
            self.block();
            self.land(end);
        } else {
            self.land(other);
        }
    }

    fn repeat(&mut self) {
        // Two registers for each, so many loops would use them up.
        if self.loops > 1 || self.regs.len() > 130 {
            return;
        }
        self.loops += 1;
        let (i, end) = (self.reg(INT, true), self.reg(INT, true));
        self.emit(Op::Int, i, 0, 0, 0);
        match self.rng.below(6) {
            // Runs the block at least once.
            0..=1 => {
                // Some never end in time.
                let times = if self.rng.percent(1) {
                    1_000_000
                } else {
                    1 + self.rng.below(5) as i32
                };
                self.emit(Op::Int, end, 0, 0, times);
                let states = self.top();
                let top = self.code.len();
                self.block();
                self.again(&states);
                self.emit(Op::Loop, i, end, 0, top as i32);
            }
            // Over a list, which the block may change. It stays short, so this ends.
            2 => {
                let (t, item) = self.a_list();
                self.top();
                let (list, a) = (self.src(t), self.dst(item));
                let states = self.top();
                let top = self.code.len();
                let out = self.jump(Op::TryL, a, list, i);
                self.block();
                self.again(&states);
                self.emit(Op::AddIK, i, i, 0, 1);
                self.emit(Op::Back, 0, 0, 0, top as i32);
                self.land(out);
            }
            3..=4 => {
                let (t, item) = self.a_list();
                self.top();
                let list = self.src(t);
                let a = if item == INT && self.rng.percent(3) {
                    i
                } else {
                    self.dst(item)
                };
                self.emit(Op::Int, i, 0, 0, -1);
                let states = self.top();
                let start = self.jump(Op::Jump, 0, 0, 0);
                let top = self.code.len();
                self.over = false;
                self.set(a, State::Owned);
                self.block();
                self.again(&states);
                self.land(start);
                self.states = states;
                // When it goes on, a stays as it is.
                self.emit(Op::Each, a, list, i, top as i32);
            }
            _ => {
                let (t, key, _) = self.a_map();
                self.top();
                let (map, a) = (self.src(t), self.dst(key));
                let states = self.top();
                let top = self.code.len();
                self.emit(Op::LenM, end, map, 0, 0);
                let out = self.jump(Op::JumpLeI, end, i, 0);
                self.emit(Op::KeyM, a, map, i, 0);
                self.block();
                self.again(&states);
                self.emit(Op::AddIK, i, i, 0, 1);
                self.emit(Op::Back, 0, 0, 0, top as i32);
                self.land(out);
            }
        }
        self.loops -= 1;
    }
}
