use crate::heap::{Heap, Kind};
use crate::many::many;
use crate::run::END;
use crate::task::FIRST;
use crate::world::{Comes, Known, ScopeKind, StateAt, TellAt, ToldAt, ValueAt, Version, World};
use crate::{Limits, Slot, Vm};
use drip_code::border::{self, Code};
use drip_code::fits;
use drip_code::host::Now;
use drip_code::needs::is_for_a_plugin;
use drip_code::told::reads_nums;
use drip_code::{Checked, Func as Accepted, Given, Ins, Module, Op, To, Type};
use std::cell::Cell;
use std::collections;
use std::hash::{BuildHasherDefault, Hash, Hasher};

macro_rules! steps {
    ($($op:ident)*) => {
        /// What to do in one step of the interpreter: every instruction, and faster forms of some.
        #[repr(u8)]
        #[derive(Clone, Copy, PartialEq, Eq)]
        pub enum Do {
            $($op,)*
            /// `SumF` of Int and of Num.
            SumI,
            SumN,
            /// `SortL` of Int, of Num and of Text.
            SortI,
            SortN,
            SortT,
            /// `Ret` with one result.
            Ret1,
            /// `AddI`, and then `Ret1` of its sum.
            AddRet,
            /// `JumpLtIK` to a `Ret1`.
            LtRet,
            /// `Each`, and then the `GetF` of its item that it jumps to.
            EachF,
            /// `Each` of a body that can run for many rows at a time. The upper 8 bits of `k` say how far it jumps, and the others are its place
            /// in `Version::many`.
            EachMany,
            /// The same, and then the `GetF` of its item that the body begins with.
            EachManyF,
            /// The same for a `Loop`.
            LoopMany,
            /// `AddIK`, and then the `Call` after it.
            AddCall,
            /// `GetF` + list/map change + `SetF` on one record field, mutating in place when owned and noted.
            MutField,
            /// `GetS` + list/map change + `SetS` on one state slot, mutating in place when owned and noted.
            MutState,
            /// After the first function.
            End,
            /// The code of this function isn't there yet. The first call makes it.
            Unready,
        }

        impl From<Op> for Do {
            fn from(op: Op) -> Self {
                match op {
                    $(Op::$op => Do::$op,)*
                    Op::SumF => Do::SumI,
                    Op::SortL => Do::SortI,
                }
            }
        }
    };
}

// An instruction that is missing here doesn't compile.
steps! {
    Int IntK Num Bool Text Move Take Lend AddI SubI MulI DivI RemI AddIK MulIK RemIK AddN SubN MulN DivN
    RemN ToNum Floor ScaleN MulAddN EqI LtI LeI EqN LtN LeN EqT LtT EqR Not Jump Back JumpIf JumpNot
    JumpLtI JumpLeI JumpLtIK Loop Some Nil JumpNil Call Ret Stop New NoRow GetF SetF NewL LenL GetL TryL
    GetLF Each SetL Push Insert Append RemoveL NewM LenM TryM SetM RemoveM KeyM Join JoinL LenT IntT NumT
    FindT CutT SplitT CharT CodesT ReadN GetS SetS KeyS Outer Current Open Close Ask Single Together Undo Quit
    Forget NewF CallF AddF AddS MoveW TakeW LendW Tell Now
}

/// An instruction, with what `run` would have to look up in the types.
#[derive(Clone, Copy)]
pub struct Step {
    pub op: Do,
    pub a: u8,
    pub b: u8,
    pub c: u8,
    pub k: i32,
}

impl Step {
    /// `b + 256 c`, which is where a row starts.
    #[inline(always)]
    pub fn row(self) -> usize {
        u16::from_le_bytes([self.b, self.c]).into()
    }

    /// Where a `MoveW` and the like puts something, and where that comes from.
    #[inline(always)]
    pub fn wide(self) -> (usize, usize) {
        let k = self.k.cast_unsigned();
        ((k >> 16) as usize, (k & 0xffff) as usize)
    }
}

const _: () = assert!(size_of::<Step>() == 8);

pub struct Func {
    /// Place of the first instruction in `Vm::code`.
    pub start: u32,
}

/// What a `CallF` has to know about a case of its type. A function that is compiled ahead would have its place in here.
#[derive(Clone, Copy, Default)]
pub struct CaseAt {
    /// The place of the function's first instruction in `Version::code`.
    pub start: u32,
    /// The first column of what it takes along, and how many there are.
    pub first: u32,
    pub takes: u16,
    /// How many inputs the `CallF` gives it.
    pub inputs: u16,
    /// It may pause or change something.
    pub does: bool,
}

type HashMap<K, V> = collections::HashMap<K, V, BuildHasherDefault<Mixer>>;

/// For names and types of a module, eight bytes at a time. Whoever makes an app can only make its own start slow with these.
#[derive(Default)]
struct Mixer(u64);

impl Mixer {
    fn mix(&mut self, word: u64) {
        self.0 = (self.0.rotate_left(5) ^ word).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    }
}

impl Hasher for Mixer {
    fn write(&mut self, bytes: &[u8]) {
        let (words, rest) = bytes.as_chunks();
        for word in words {
            self.mix(u64::from_le_bytes(*word));
        }
        let mut last = [0; 8];
        last[..rest.len()].copy_from_slice(rest);
        self.mix(u64::from_le_bytes(last));
    }
    fn write_u8(&mut self, n: u8) {
        self.mix(n.into());
    }
    fn write_u16(&mut self, n: u16) {
        self.mix(n.into());
    }
    fn write_u32(&mut self, n: u32) {
        self.mix(n.into());
    }
    fn write_usize(&mut self, n: usize) {
        self.mix(n as u64);
    }
    fn finish(&self) -> u64 {
        // The map takes the last bits and the first 7, and the last ones of a product are mixed the least.
        self.0 ^ self.0 >> 32
    }
}

/// What all versions know under the same number.
#[derive(Default)]
pub struct Names {
    pub texts: Vec<String>,
    numbers: HashMap<String, u32>,
    types: HashMap<Type, u16>,
    /// The name of each record. `Heap` has the types of its fields.
    records: Vec<u32>,
    /// The name of each type of functions, and its inputs and results. `Heap::cases` has the rest.
    values: Vec<(u32, [Vec<u16>; 2])>,
    /// By the kind around it, its name, its key and `Scope::many`.
    kinds: HashMap<(u16, u32, Vec<Type>, bool), u32>,
    /// By the kind of its scope, its name, `ScopeState::means` and its types.
    states: HashMap<(u16, u32, u32, Vec<u16>), u32>,
    /// By the types of all inputs of a start.
    inputs: HashMap<Vec<u16>, u32>,
}

impl Names {
    pub fn name(&mut self, text: &str) -> u32 {
        if let Some(&name) = self.numbers.get(text) {
            return name;
        }
        self.texts.push(text.into());
        number(&mut self.numbers, text.into())
    }

    /// What a record is called in the module.
    pub fn record(&self, record: u16) -> &str {
        &self.texts[self.records[usize::from(record)] as usize]
    }
}

/// The number of this thing, which is the next one when it's new.
fn number<T: Hash + Eq>(numbers: &mut HashMap<T, u32>, thing: T) -> u32 {
    let next = fits!(numbers.len(), u32);
    *numbers.entry(thing).or_insert(next)
}

/// The numbers that the types, the records and the types of functions of a module have in every version.
struct Numbers {
    types: Vec<u16>,
    records: Vec<u16>,
    values: Vec<u16>,
}

/// Gives each type the number that it has in every version.
///
/// A record can hold itself, also through a function, so two are the same when nothing tells them apart. At first only their names do. Then
/// each round looks at what is in them, with what the last round found out about the records and functions in there, until a round finds
/// nothing more.
fn same_types(names: &mut Names, heap: &mut Heap, module: &Checked, scopes: &[u16]) -> Numbers {
    /// What a type is made of, by the numbers of this round.
    type Made = (u8, u32, u32);
    let (old_records, old_values) = (names.records.len(), names.values.len());
    // Those that are known, and then those of the module: first the records, and then the types of functions.
    let known = old_records + old_values;
    let mut looks: Vec<u32> = names.records.clone();
    looks.extend(names.values.iter().map(|(name, _)| name));
    looks.extend(module.records.iter().map(|record| names.name(&record.name)));
    looks.extend(module.values.iter().map(|of| names.name(&of.name)));
    let mut count = 0;
    loop {
        let mut made: HashMap<Made, u32> = HashMap::default();
        // Where the records and the types of functions of these types start in `looks`.
        let mut round = |types: &[Type], starts: [usize; 2], scope: &dyn Fn(u16) -> u16| {
            let mut all: Vec<u32> = Vec::new();
            for &ty in types {
                let at = |ty: u16| all[usize::from(ty)];
                let look = |start: usize, at: u16| looks[start + usize::from(at)];
                let one = match ty {
                    Type::Int => (0, 0, 0),
                    Type::Num => (1, 0, 0),
                    Type::Bool => (2, 0, 0),
                    Type::Text => (3, 0, 0),
                    Type::List(item) => (4, at(item), 0),
                    Type::Map(key, value) => (5, at(key), at(value)),
                    Type::Record(record) => (6, look(starts[0], record), 0),
                    Type::Opt(value) => (7, at(value), 0),
                    Type::Scope(kind) => (8, scope(kind).into(), 0),
                    Type::Func(of) => (9, look(starts[1], of), 0),
                };
                all.push(number(&mut made, one));
            }
            all
        };
        let new_starts = [known, known + module.records.len()];
        let old = round(&heap.types, [0, old_records], &|kind| kind);
        let new = round(&module.types, new_starts, &|kind| scopes[usize::from(kind)]);
        let row = |types: &[u32], row: &[u16]| -> Vec<u32> {
            row.iter().map(|&ty| types[usize::from(ty)]).collect()
        };
        // The lengths tell where one part ends and the next begins.
        let values = |types: &[u32],
                      [inputs, results]: [&[u16]; 2],
                      records: usize,
                      cases: &mut dyn Iterator<Item = Option<u16>>| {
            let mut all = vec![fits!(inputs.len(), u32), fits!(results.len(), u32)];
            all.extend(row(types, inputs));
            all.extend(row(types, results));
            let look = |record: u16| looks[records + usize::from(record)] + 1;
            all.extend(cases.map(|takes| takes.map_or(0, look)));
            all
        };
        let mut parts: Vec<Vec<u32>> = Vec::new();
        for table in &heap.tables {
            parts.push(row(&old, &heap.field_types[table.first..][..table.width]));
        }
        for ((_, [inputs, results]), cases) in names.values.iter().zip(&heap.cases) {
            let mut cases = cases.clone().map(|case| heap.takes(case as usize));
            parts.push(values(&old, [inputs, results], 0, &mut cases));
        }
        for record in &module.records {
            parts.push(row(&new, &record.fields));
        }
        for of in &module.values {
            let mut cases = of.cases.iter().map(|case| case.takes);
            parts.push(values(&new, [&of.inputs, &of.results], known, &mut cases));
        }
        let mut seen = HashMap::default();
        looks = (looks.iter().copied().zip(parts))
            .map(|all| number(&mut seen, all))
            .collect();
        if seen.len() == count {
            break;
        }
        count = seen.len();
    }
    // All of the known ones differ.
    let (old, new) = looks.split_at(known);
    let (records, first_records) = new_numbers(&old[..old_records], &new[..module.records.len()]);
    let (values, first_values) = new_numbers(&old[old_records..], &new[module.records.len()..]);
    for &record in &first_records {
        let name = names.name(&module.records[record].name);
        names.records.push(name);
    }
    let mut types: Vec<u16> = Vec::new();
    for &ty in &module.types {
        let at = |ty: u16| types[usize::from(ty)];
        let ty = match ty {
            Type::List(item) => Type::List(at(item)),
            Type::Map(key, value) => Type::Map(at(key), at(value)),
            Type::Opt(value) => Type::Opt(at(value)),
            Type::Record(record) => Type::Record(records[usize::from(record)]),
            Type::Scope(kind) => Type::Scope(scopes[usize::from(kind)]),
            Type::Func(of) => Type::Func(values[usize::from(of)]),
            plain => plain,
        };
        types.push(*(names.types.entry(ty)).or_insert_with(|| heap.add_type(ty)));
    }
    let all = |of: &[u16]| -> Vec<u16> { of.iter().map(|&ty| types[usize::from(ty)]).collect() };
    for record in first_records {
        heap.add_record(&all(&module.records[record].fields));
    }
    for of in first_values {
        let of = &module.values[of];
        let name = names.name(&of.name);
        names
            .values
            .push((name, [all(&of.inputs), all(&of.results)]));
        let takes = of.cases.iter().map(|case| case.takes);
        heap.add_values(takes.map(|takes| takes.map(|record| records[usize::from(record)])));
    }
    Numbers {
        types,
        records,
        values,
    }
}

/// The number in every version for each of `new`, by how it looks, and the places of those that are new.
fn new_numbers(old: &[u32], new: &[u32]) -> (Vec<u16>, Vec<usize>) {
    let mut known: HashMap<u32, u16> = old.iter().copied().zip(0..).collect();
    let (mut numbers, mut first) = (Vec::new(), Vec::new());
    for (at, look) in new.iter().enumerate() {
        let next =
            u16::try_from(old.len() + first.len()).expect("too many types since the app started");
        let number = *known.entry(*look).or_insert(next);
        numbers.push(number);
        if number == next {
            first.push(at);
        }
    }
    (numbers, first)
}

/// Loads one more version. The states of scopes that are open stay as they are, and new ones are zero.
pub fn load(vm: &mut Vm, number: u64, module: Checked) -> Code {
    let Vm {
        names, heap, world, ..
    } = vm;
    let loaded = world
        .versions
        .iter()
        .any(|version| version.number == number);
    assert!(!loaded, "this version is loaded already");
    let scopes = scope_kinds(names, world, &module);
    let Numbers {
        types,
        records,
        values,
    } = same_types(names, heap, &module, &scopes);
    let type_kinds: Vec<Kind> = types
        .iter()
        .map(|&ty| heap.kinds[usize::from(ty)])
        .collect();
    for (scope, &kind) in module.scopes.iter().zip(&scopes[1..]) {
        let key = scope.key.iter().map(|&ty| types[usize::from(ty)]);
        world.kinds[usize::from(kind)].key = key.collect();
    }
    for column in world.columns.len()..heap.columns.len() {
        let field = heap.kinds[usize::from(heap.field_types[column])];
        world
            .columns
            .push((Kind::Row(heap.record_of[column]), field));
    }
    world.type_kinds.clone_from(&heap.kinds);
    let (texts, text_bytes) = heap.module_texts(&module.texts);
    let states: Vec<StateAt> = (module.states.iter())
        .map(|state| {
            let holds = module.holds(state).iter();
            let holds: Vec<u16> = holds.map(|&ty| types[usize::from(ty)]).collect();
            let kind = scopes[usize::from(state.scope)];
            let what = (
                kind,
                names.name(&state.name),
                names.name(&state.means),
                holds.clone(),
            );
            let next = fits!(world.values.len(), u32);
            let first = *names.states.entry(what).or_insert(next);
            if first == next {
                add_state(world, heap, kind, &holds);
            }
            StateAt {
                kind,
                slot: world.values[first as usize].slot,
                count: fits!(holds.len(), u8),
                first,
                func: state.first,
            }
        })
        .collect();
    let effects = module.effects.iter();
    let effects: Vec<u32> = effects.map(|effect| names.name(&effect.name)).collect();
    let starts: Vec<u32> = (module.starts.iter())
        .map(|start| names.name(&start.name))
        .collect();
    let mut told = vec![];
    let mut tells = Vec::with_capacity(module.tells.len());
    for tell in &module.tells {
        let (to, name) = match tell.to {
            To::Effect(at) => (effects[at as usize], &module.effects[at as usize].name),
            To::Start(at) => (starts[at as usize], &module.starts[at as usize].name),
        };
        let first = told.len();
        told.extend(tell.inputs.iter().map(|input| ToldAt {
            at: input.at,
            ty: types[usize::from(input.ty)],
            from: match input.given {
                None => Comes::Row,
                Some(Given::Zero) => Comes::Given(0),
                Some(Given::Int(n)) => Comes::Given(n.cast_unsigned()),
                Some(Given::Num(n)) => Comes::Given(n.to_bits()),
                Some(Given::Bool(is)) => Comes::Given(is.into()),
                Some(Given::Text(at)) => Comes::Given(texts[at as usize]),
                Some(Given::Start(at)) => Comes::Start(starts[at as usize]),
            },
            nums: matches!(tell.to, To::Effect(_)) && reads_nums(name, &module.types, input),
        }));
        let regs = tell.inputs.iter().filter(|it| it.given.is_none()).count();
        tells.push(TellAt {
            to,
            first: fits!(first, u32),
            count: fits!(tell.inputs.len(), u16),
            regs: fits!(regs, u16),
            starts: matches!(tell.to, To::Start(_)),
            outside: is_for_a_plugin(name),
        });
    }
    let code = Code {
        kinds: (scopes[1..].iter().zip(&module.scopes))
            .map(|(&kind, scope)| border::Kind {
                kind: kind.into(),
                name: names.name(&scope.name),
                parent: world.kinds[usize::from(kind)].parent.into(),
                many: scope.many,
            })
            .collect(),
        states: (module.states.iter().zip(&states))
            .map(|(state, at)| border::State {
                kind: at.kind.into(),
                name: names.name(&state.name),
                first: at.first,
                count: at.count.into(),
            })
            .collect(),
        starts: (module.starts.iter().zip(&starts))
            .map(|(start, &name)| {
                let func = &module.funcs[start.func as usize];
                // Not its scope, or a screen would be another one as soon as it has a state.
                let inputs = func.regs[usize::from(func.inside)..usize::from(func.inputs)].iter();
                let inputs = inputs.map(|&ty| types[usize::from(ty)]).collect();
                let kind = match module.types.get(func.regs.first().map_or(0, |&t| t.into())) {
                    Some(&Type::Scope(kind)) if func.inside => scopes[usize::from(kind)],
                    _ => 0,
                };
                border::Start {
                    name,
                    kind: kind.into(),
                    inputs: self::number(&mut names.inputs, inputs),
                    after: start.after,
                    every: start.every,
                }
            })
            .collect(),
        sources: (module.sources.iter())
            .map(|source| {
                let first = |at: u32| states[at as usize].first;
                border::Source {
                    kind: states[source.value as usize].kind.into(),
                    fetch: starts[source.fetch as usize],
                    value: first(source.value),
                    updated: first(source.updated),
                    old: first(source.old),
                    loading: first(source.loading),
                    error: first(source.error),
                    fresh: source.fresh.map(first),
                    keep: source.keep.map(first),
                    seen_updated: source.seen_updated.map(first),
                    seen_loading: source.seen_loading.map(first),
                    changed: source
                        .changed
                        .iter()
                        .map(|&at| starts[at as usize])
                        .collect(),
                }
            })
            .collect(),
    };
    let mut version = Version {
        number,
        code: Vec::new(),
        funcs: Vec::new(),
        many: Vec::new(),
        stack: 0,
        types,
        type_kinds,
        records,
        values,
        cases: Vec::new(),
        scopes,
        states,
        effects,
        tells,
        told,
        starts,
        texts,
        text_bytes,
        known: Known::default(),
        module,
    };
    lay_out(&mut version, heap, vm.limits);
    heap.loaded();
    world.versions.push(version);
    code
}

/// The number of each kind of scope in every version. The first one is the app.
fn scope_kinds(names: &mut Names, world: &mut World, module: &Checked) -> Vec<u16> {
    if world.kinds.is_empty() {
        world.kinds.push(ScopeKind::default());
    }
    let mut scopes = vec![0];
    for scope in &module.scopes {
        let parent = scopes[usize::from(scope.parent)];
        let key = scope.key.iter().map(|&ty| module.types[usize::from(ty)]);
        let what = (parent, names.name(&scope.name), key.collect(), scope.many);
        // The app has no name, and is number 0.
        let kind = number(&mut names.kinds, what) + 1;
        if kind as usize == world.kinds.len() {
            world.kinds.push(ScopeKind {
                parent,
                many: scope.many,
                ..ScopeKind::default()
            });
        }
        scopes.push(u16::try_from(kind).expect("too many kinds of scopes since the app started"));
    }
    scopes
}

/// One that no version had until now. It's zero in the scopes that are open.
fn add_state(world: &mut World, heap: &Heap, kind: u16, holds: &[u16]) {
    let first = fits!(world.values.len(), u32);
    for &ty in holds {
        let zero = Slot {
            ty,
            kind: heap.kinds[usize::from(ty)],
            value: 0,
        };
        let all = &mut world.kinds[usize::from(kind)].values;
        world.values.push(ValueAt {
            kind,
            slot: fits!(all.len(), u32),
            first,
        });
        all.push(zero);
        let scopes = world.scopes.values_mut();
        for scope in scopes.filter(|scope| scope.open && scope.kind == kind) {
            scope.values.push(zero);
            scope.there.push(false);
        }
    }
}

/// Gives each function its place. Most of an app never runs in a start, so the code of a function is only made by [`ready`].
fn lay_out(version: &mut Version, heap: &Heap, limits: Limits) {
    let mut end = END.len();
    // Each new frame starts this many registers after that of its caller at most, and the last one needs all of its own.
    let (mut step, mut last) = (0, 0);
    for func in &version.module.funcs {
        version.funcs.push(Func {
            start: fits!(end, u32),
        });
        end += func.code.len();
        last = last.max(func.regs.len());
        let calls = func.code.iter().filter_map(|ins| {
            let before = match ins.op {
                Op::Call => version.module.funcs[ins.k as usize].before_inputs(),
                Op::CallF => version.module.values[ins.k as usize].before_inputs(),
                _ => return None,
            };
            Some(ins.row().expect("it has a row") + before)
        });
        step = calls.fold(step, usize::max);
    }
    // The way back of a call holds a place in bytes in 32 bits.
    assert!(
        u32::try_from(end * size_of::<Step>()).is_ok(),
        "the module is too large"
    );
    // At least one, because `run_alone` also hands the scope to a first value that takes nothing.
    version.stack = (limits.depth as usize)
        .saturating_mul(step)
        .saturating_add(FIRST + last.max(1));
    let unready = Step {
        op: Do::Unready,
        ..END[0]
    };
    version.code = vec![Cell::new(unready); end];
    for (step, end) in version.code.iter().zip(END) {
        step.set(end);
    }
    let cases = &mut version.cases;
    for (of, &number) in version.module.values.iter().zip(&version.values) {
        let known = &heap.cases[usize::from(number)];
        cases.resize(cases.len().max(known.end as usize), CaseAt::default());
        for (case, at) in of.cases.iter().zip(known.clone()) {
            let func = &version.module.funcs[case.func as usize];
            let table = heap
                .takes(at as usize)
                .map(|it| &heap.tables[usize::from(it)]);
            cases[at as usize] = CaseAt {
                start: version.funcs[case.func as usize].start,
                first: table.map_or(0, |it| fits!(it.first, u32)),
                takes: table.map_or(0, |it| fits!(it.width, u16)),
                inputs: fits!(of.inputs.len(), u16),
                does: func.does(),
            };
        }
    }
}

/// Makes the code of the function that starts here.
#[cold]
#[inline(never)]
pub fn ready(version: &mut Version, heap: &Heap, start: usize) {
    let own = version.place(start).func;
    let func = &version.module.funcs[own];
    let rewrite = |(at, ins)| rewrite(ins, at, func, version, heap);
    let all = (0..).zip(func.code.iter().copied()).map(rewrite);
    let mut code: Vec<Step> = all.collect();
    for (at, step) in code.iter_mut().enumerate() {
        if step.op == Do::Call {
            let to = version.funcs[step.k as usize].start;
            step.k = to as i32 - fits!(start + at, i32) - 1;
        }
    }
    let mut found = Vec::new();
    for at in 0..code.len() {
        let each = code[at];
        let first = at as i64 + i64::from(each.k) + 1;
        if !matches!(each.op, Do::Each | Do::Loop) || first < 0 {
            continue;
        }
        let first = fits!(first, usize);
        let is = |step: &Step| match step.op {
            Do::IntK => version.module.ints[step.k as usize].cast_unsigned(),
            Do::Num => version.module.nums[step.k as usize].to_bits(),
            Do::Int => i64::from(step.k).cast_unsigned(),
            _ => step.k as u64,
        };
        let place = version.many.len() + found.len();
        if place < 1 << 24
            && let Some(it) = many(&code[first..at], each, func.regs.len(), is)
        {
            found.push(it);
            code[at].op = match each.op {
                Do::Loop => Do::LoopMany,
                _ if code[first].op == Do::GetF
                    && code[first].c == 0
                    && code[first].b == each.a =>
                {
                    Do::EachManyF
                }
                _ => Do::EachMany,
            };
            code[at].k = each.k << 24 | fits!(place, i32);
        }
    }
    // Three in one: reading a field or state, changing its list or map, and putting it back.
    // The second and third stay where they are in case a jump leads to them or a record is zero.
    for at in 0..code.len().saturating_sub(2) {
        let (first, second, third) = (code[at], code[at + 1], code[at + 2]);
        if !is_cell_mut(second.op) || second.a != first.a || second.b == first.a {
            continue;
        }
        if matches!(second.op, Do::SetL | Do::Insert | Do::SetM) && second.c == first.a {
            continue;
        }
        let fuse = match (first.op, third.op) {
            (Do::GetF, Do::SetF)
                if first.b != first.a
                    && third.a == first.b
                    && third.b == first.a
                    && third.k == first.k =>
            {
                Some(Do::MutField)
            }
            (Do::GetS, Do::SetS)
                if version.states[first.k as usize].count == 1
                    && third.a == first.a
                    && third.c == first.c
                    && third.k == first.k
                    && (first.c == 1 || (first.b != first.a && third.b == first.b)) =>
            {
                Some(Do::MutState)
            }
            _ => None,
        };
        if let Some(op) = fuse
            && reg_dead(&version.module, func, at + 3, first.a)
        {
            code[at].op = op;
        }
    }
    // Two in one. The second one stays where it is, because something else may lead to it.
    for at in 0..code.len() - 1 {
        let (step, next) = (code[at], code[at + 1]);
        let target = || code[(fits!(at, i32) + step.k + 1) as usize];
        code[at].op = match step.op {
            Do::AddI if next.op == Do::Ret1 && next.a == step.a => Do::AddRet,
            Do::AddIK if next.op == Do::Call => Do::AddCall,
            Do::JumpLtIK if target().op == Do::Ret1 => Do::LtRet,
            Do::Each if target().op == Do::GetF && target().c == 0 && target().b == step.a => {
                Do::EachF
            }
            op => op,
        };
    }
    for (to, step) in version.code[start..].iter().zip(code) {
        to.set(step);
    }
    version.many.extend(found);
}

/// Lets `Step::row` be the last register before the inputs, which come `before` registers after the start of the row.
fn set_row(ins: &mut Ins, before: usize) {
    let row = ins.row().expect("it has a row") + before - 1;
    [ins.b, ins.c] = fits!(row, u16).to_le_bytes();
}

/// Puts what the types say into the parts that an instruction doesn't use, so that `run` needs no types.
fn rewrite(mut ins: Ins, at: i32, func: &Accepted, version: &Version, heap: &Heap) -> Step {
    let mut op = Do::from(ins.op);
    let module = &version.module;
    let types = &module.types;
    let ty = |reg: u8| usize::from(func.regs[usize::from(reg)]);
    let code = |reg: u8| version.type_kinds[ty(reg)].code();
    // A text never changes, and a record isn't copied, so they need no mark. Nobody can change what a function took along.
    let share_at = |reg: usize| match version.type_kinds[usize::from(func.regs[reg])] {
        Kind::Text | Kind::Row(_) | Kind::Func => 0,
        kind => kind.code(),
    };
    let share = |reg: u8| share_at(reg.into());
    let record = |reg: u8| match types[ty(reg)] {
        Type::Record(record) => usize::from(version.records[usize::from(record)]),
        _ => unreachable!("the check wants a record here"),
    };
    let item_record = |reg: u8| match types[ty(reg)] {
        Type::List(item) => match types[usize::from(item)] {
            Type::Record(record) => usize::from(version.records[usize::from(record)]),
            _ => unreachable!("the check wants a list of records here"),
        },
        _ => unreachable!("the check wants a list here"),
    };
    match ins.op {
        Op::Move | Op::Some => ins.c = share(ins.b),
        Op::JumpNil => {
            ins.c = share(ins.a);
            ins.k -= at + 1;
        }
        // Jumps go to the one before, because `run` goes on with the next one from there.
        Op::Jump
        | Op::Back
        | Op::JumpIf
        | Op::JumpNot
        | Op::JumpLtI
        | Op::JumpLeI
        | Op::JumpLtIK
        | Op::Loop
        | Op::TryL
        | Op::Each
        | Op::TryM => ins.k -= at + 1,
        // How far the new frame is after this one, less 1. It has a register before it, so that is never below 0.
        Op::Call => {
            let func = &module.funcs[ins.k as usize];
            set_row(&mut ins, func.before_inputs());
        }
        Op::CallF => {
            let of = &module.values[ins.k as usize];
            set_row(&mut ins, of.before_inputs());
        }
        // The number of the case among those of all versions.
        Op::NewF => {
            let Type::Func(of) = types[ty(ins.a)] else {
                unreachable!("the check wants a function here")
            };
            let of = version.values[usize::from(of)];
            ins.k += heap.cases[usize::from(of)].start.cast_signed();
        }
        Op::Ret if func.results.len() == 1 => op = Do::Ret1,
        Op::Ret => ins.b = fits!(func.results.len(), u8),
        Op::New => ins.k = fits!(record(ins.a), i32),
        // The number of the column among those of all records.
        Op::GetF => {
            ins.c = share(ins.a);
            ins.k += fits!(heap.tables[record(ins.b)].first, i32);
        }
        Op::GetLF => ins.k += fits!(heap.tables[item_record(ins.b)].first, i32),
        Op::SumF => {
            ins.k += fits!(heap.tables[item_record(ins.b)].first, i32);
            if types[ty(ins.a)] == Type::Num {
                op = Do::SumN;
            }
        }
        Op::SortL => {
            let Type::List(item) = types[ty(ins.b)] else {
                unreachable!("the check wants a list");
            };
            op = match types[usize::from(item)] {
                Type::Int => Do::SortI,
                Type::Num => Do::SortN,
                _ => Do::SortT,
            };
            ins.k = version.types[ty(ins.a)].into();
        }
        Op::SetF => {
            ins.c = code(ins.b);
            ins.k += fits!(heap.tables[record(ins.a)].first, i32);
        }
        // `added` in `run` gets the sign and the type.
        Op::AddF => {
            ins.c |= u8::from(types[ty(ins.b)] == Type::Num) << 1;
            ins.k += fits!(heap.tables[record(ins.a)].first, i32);
        }
        // The empty list and map have no type of their own, and these make a new one from it.
        Op::Push | Op::Insert | Op::Append | Op::SetM | Op::SplitT | Op::CodesT => {
            ins.k = version.types[ty(ins.a)].into();
        }
        Op::Text => {
            let place = version.texts[ins.k as usize];
            ins.k = i32::try_from(place).expect("too many texts");
        }
        // Whether it's in the app, so that b says nothing.
        Op::GetS | Op::SetS => {
            ins.c = u8::from(version.states[ins.k as usize].kind == 0);
        }
        // The same, and whether it's in the app.
        Op::AddS => {
            ins.c |= u8::from(types[ty(ins.a)] == Type::Num) << 1;
            ins.c |= u8::from(version.states[ins.k as usize].kind == 0) << 2;
        }
        // The same, for the inputs. It has no results, so one register is kept free for them.
        Op::Tell => set_row(&mut ins, 1),
        Op::MoveW => ins.c = share_at(ins.moves().expect("it moves something").1),
        Op::Current => {
            ins.c = u8::from(module.scopes[ins.k as usize - 1].parent == 0);
            ins.k = version.scopes[ins.k as usize].into();
        }
        _ => {}
    }
    Step {
        op,
        a: ins.a,
        b: ins.b,
        c: ins.c,
        k: ins.k,
    }
}

fn is_cell_mut(op: Do) -> bool {
    matches!(
        op,
        Do::Push | Do::SetL | Do::Insert | Do::Append | Do::RemoveL | Do::SetM | Do::RemoveM
    )
}

/// Whether `reg` is never read along any path from `start` before it is overwritten or the function ends.
fn reg_dead(module: &Module, func: &Accepted, start: usize, reg: u8) -> bool {
    let reg = usize::from(reg);
    let mut visited = vec![false; func.code.len()];
    let mut stack = vec![start];
    let in_range = |first: usize, len: usize| first <= reg && reg < first + len;
    while let Some(pc) = stack.pop() {
        if pc >= func.code.len() || visited[pc] {
            continue;
        }
        visited[pc] = true;
        let ins = func.code[pc];
        let Ins { op, a, b, c, k } = ins;
        let (au, bu, cu) = (usize::from(a), usize::from(b), usize::from(c));
        let row = ins.row().unwrap_or(0);
        let (to, from) = ins.moves().unwrap_or((0, 0));
        let reads = match op {
            Op::Jump | Op::Back | Op::Stop | Op::Undo | Op::Quit => false,
            Op::JumpIf | Op::JumpNot | Op::JumpLtIK | Op::Close => au == reg,
            Op::JumpLtI | Op::JumpLeI | Op::Loop | Op::SetF | Op::AddF => au == reg || bu == reg,
            Op::Int
            | Op::IntK
            | Op::Num
            | Op::Bool
            | Op::Text
            | Op::Nil
            | Op::NoRow
            | Op::NewL
            | Op::NewM => false,
            Op::Move | Op::MoveW | Op::Take | Op::TakeW | Op::Lend | Op::LendW => from == reg,
            Op::AddIK
            | Op::MulIK
            | Op::RemIK
            | Op::ToNum
            | Op::Floor
            | Op::Not
            | Op::Some
            | Op::GetF
            | Op::LenL
            | Op::SumF
            | Op::SortL
            | Op::LenM
            | Op::LenT
            | Op::IntT
            | Op::NumT
            | Op::CharT
            | Op::CodesT
            | Op::ReadN
            | Op::KeyS
            | Op::Outer
            | Op::JumpNil => bu == reg,
            Op::Now => Now::of(k) == Some(Now::Int) && (bu == reg || cu == reg),
            Op::AddI
            | Op::SubI
            | Op::MulI
            | Op::DivI
            | Op::RemI
            | Op::AddN
            | Op::SubN
            | Op::MulN
            | Op::DivN
            | Op::RemN
            | Op::ScaleN
            | Op::EqI
            | Op::LtI
            | Op::LeI
            | Op::EqN
            | Op::LtN
            | Op::LeN
            | Op::EqT
            | Op::LtT
            | Op::EqR
            | Op::GetL
            | Op::GetLF
            | Op::KeyM
            | Op::Join
            | Op::JoinL
            | Op::FindT
            | Op::SplitT
            | Op::TryL
            | Op::TryM
            | Op::Each => bu == reg || cu == reg,
            Op::MulAddN | Op::SetL | Op::SetM | Op::Insert => au == reg || bu == reg || cu == reg,
            Op::CutT => bu == reg || cu == reg || cu + 1 == reg,
            Op::Push | Op::RemoveL | Op::RemoveM | Op::Append => au == reg || bu == reg,
            Op::New => {
                let Type::Record(r) = module.types[usize::from(func.regs[au])] else {
                    return false;
                };
                in_range(row, module.records[usize::from(r)].fields.len())
            }
            Op::NewF => {
                let Type::Func(of) = module.types[usize::from(func.regs[au])] else {
                    return false;
                };
                let Some(case) = module.values[usize::from(of)].case(k) else {
                    return false;
                };
                let takes = case
                    .takes
                    .map_or(0, |r| module.records[usize::from(r)].fields.len());
                in_range(row, takes)
            }
            Op::GetS => module.states[k as usize].scope != 0 && bu == reg,
            Op::SetS | Op::AddS => {
                let state = &module.states[k as usize];
                (state.scope != 0 && bu == reg) || in_range(au, module.holds(state).len())
            }
            Op::Current => module.scopes[k as usize - 1].parent != 0 && bu == reg,
            Op::Call => {
                let f = &module.funcs[k as usize];
                in_range(row + f.before_inputs(), usize::from(f.inputs))
            }
            Op::CallF => {
                let of = &module.values[k as usize];
                in_range(row + of.before_inputs(), 1 + of.inputs.len())
            }
            Op::Ask | Op::Tell | Op::Single | Op::Together | Op::Open | Op::Forget => {
                let Some(of) = module.row(ins) else {
                    return false;
                };
                in_range(row + of.before_inputs(), of.inputs.len())
            }
            Op::Ret => in_range(au, func.results.len()),
        };
        if reads {
            return false;
        }
        // Conditional writes only kill `reg` on the edge where `a` is written.
        match op {
            Op::JumpNil | Op::TryL | Op::TryM => {
                stack.push(k as usize);
                if au != reg {
                    stack.push(pc + 1);
                }
                continue;
            }
            Op::Each => {
                if au != reg {
                    stack.push(k as usize);
                }
                stack.push(pc + 1);
                continue;
            }
            _ => {}
        }
        let kills = match op {
            Op::Int
            | Op::IntK
            | Op::Num
            | Op::Bool
            | Op::Text
            | Op::Nil
            | Op::NoRow
            | Op::NewL
            | Op::NewM
            | Op::AddIK
            | Op::MulIK
            | Op::RemIK
            | Op::ToNum
            | Op::Floor
            | Op::Not
            | Op::Some
            | Op::GetF
            | Op::LenL
            | Op::SumF
            | Op::SortL
            | Op::LenM
            | Op::LenT
            | Op::IntT
            | Op::NumT
            | Op::CharT
            | Op::CodesT
            | Op::ReadN
            | Op::KeyS
            | Op::Outer
            | Op::Now
            | Op::AddI
            | Op::SubI
            | Op::MulI
            | Op::DivI
            | Op::RemI
            | Op::AddN
            | Op::SubN
            | Op::MulN
            | Op::DivN
            | Op::RemN
            | Op::ScaleN
            | Op::EqI
            | Op::LtI
            | Op::LeI
            | Op::EqN
            | Op::LtN
            | Op::LeN
            | Op::EqT
            | Op::LtT
            | Op::EqR
            | Op::GetL
            | Op::GetLF
            | Op::KeyM
            | Op::Join
            | Op::JoinL
            | Op::FindT
            | Op::SplitT
            | Op::CutT
            | Op::New
            | Op::NewF => au == reg,
            Op::Move | Op::MoveW | Op::Take | Op::TakeW | Op::Lend | Op::LendW => to == reg,
            Op::GetS => in_range(au, module.holds(&module.states[k as usize]).len()),
            Op::Current => au == reg || au + 1 == reg,
            Op::Call
            | Op::CallF
            | Op::Ask
            | Op::Tell
            | Op::Single
            | Op::Together
            | Op::Open
            | Op::Forget => reg >= row,
            _ => false,
        };
        if kills {
            continue;
        }
        if matches!(
            op,
            Op::Jump
                | Op::Back
                | Op::JumpIf
                | Op::JumpNot
                | Op::JumpLtI
                | Op::JumpLeI
                | Op::JumpLtIK
                | Op::Loop
        ) {
            stack.push(k as usize);
        }
        if !matches!(op, Op::Jump | Op::Back | Op::Ret | Op::Stop | Op::Quit) {
            stack.push(pc + 1);
        }
    }
    true
}
