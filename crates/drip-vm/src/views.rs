//! For screens: what a run tells the engine, and the values that the engine keeps.

use crate::Vm;
use crate::heap::{Heap, SOME_ZERO, func_parts};
use crate::place;
use crate::value::Records;
use crate::world::{Spot, ToldAt, World, frames};
use drip_code::border::{APP, Cell, Engine, Value};
use drip_code::fits;
use drip_code::views::{Draws, Held, Told};
use drip_code::{Bug, Type};

/// Gives the engine the inputs of a `Tell`. What it may keep moves out of the arena first. Without memory for that it has heard nothing,
/// and this can run again.
///
/// # Safety
/// The registers from `row` on hold good values of the types of the inputs that the `Tell` doesn't have itself, and nothing uses them after
/// this. `spot` is as for `frames`.
#[inline(never)]
pub unsafe fn tell(
    heap: &mut Heap,
    world: &World,
    engine: &mut impl Engine,
    spot: Spot,
    tell: usize,
    row: *mut u64,
) -> Result<(), Bug> {
    let of = &world.versions[spot.version];
    let tell = of.tells[tell];
    let inputs = &of.told[tell.first as usize..][..tell.count.into()];
    // SAFETY: the caller promises that these are there, and `load` counted them.
    let row = unsafe { std::slice::from_raw_parts_mut(row, tell.regs.into()) };
    if tell.outside {
        let mut left = heap.copies;
        for (value, ty) in all(inputs, row) {
            heap.measure(value, ty, Records::Copied, 0, &mut left)?;
        }
        heap.copies = left;
        let copied = all(inputs, row).map(|(value, ty)| heap.value(value, ty, Records::Copied));
        // SAFETY: the caller promises the same.
        let mut frames = unsafe { frames(spot) };
        let scoped = frames.find(|&(_, at, _)| of.module.funcs[of.place(at).func].inside);
        // SAFETY: the first register of a function inside a scope holds that scope.
        let scope = scoped.map_or(APP, |(base, ..)| unsafe { *spot.stack.add(base) });
        engine.tells_plugin(tell.effect, scope, copied.collect());
        return Ok(());
    }
    // What is the same each time is never in the arena.
    let own = inputs.iter().filter(|it| it.given.is_none());
    for (value, &ToldAt { ty, .. }) in row.iter_mut().zip(own) {
        if tell.starts || is_kept(heap, ty) {
            *value = heap.store(heap.kinds[usize::from(ty)], *value)?;
        }
    }
    let heap = &*heap;
    let mut told = all(inputs, row).map(|(value, ty)| {
        if tell.starts {
            Told::Held(Held { ty, value })
        } else {
            told(heap, ty, value)
        }
    });
    engine.tells(tell.effect, &mut told);
    Ok(())
}

/// Every input with its type: what the `Tell` has itself, and between that the registers of the row.
fn all<'r>(inputs: &'r [ToldAt], row: &'r [u64]) -> impl Iterator<Item = (u64, u16)> + 'r {
    let mut row = row.iter();
    inputs.iter().map(move |input| {
        let value = input.given.or_else(|| row.next().copied());
        (value.expect("the row has all others"), input.ty)
    })
}

/// Whether the engine can only keep a value of this type, and not look at it.
fn is_kept(heap: &Heap, ty: u16) -> bool {
    match heap.types[usize::from(ty)] {
        Type::Int | Type::Num | Type::Bool | Type::Text => false,
        Type::Opt(inner) => heap.types[usize::from(inner)] != Type::Text,
        _ => true,
    }
}

fn told(heap: &Heap, ty: u16, value: u64) -> Told<'_> {
    match heap.types[usize::from(ty)] {
        Type::Int => Told::Int(value.cast_signed()),
        Type::Num => Told::Num(f64::from_bits(value)),
        Type::Bool => Told::Bool(value != 0),
        Type::Text => Told::Text(heap.str(value)),
        _ if is_kept(heap, ty) => Told::Held(Held { ty, value }),
        _ if value == 0 => Told::Nil,
        _ if value == SOME_ZERO => Told::Text(""),
        _ => Told::Text(heap.str(value)),
    }
}

impl Draws for Vm {
    fn begin_held(
        &mut self,
        task: u64,
        version: u64,
        start: u32,
        scope: u64,
        held: &[Held],
        inputs: Vec<Value>,
    ) -> bool {
        // A value of the engine is good, because `held` gives it to cleanup. This finds a mistake there.
        let good = |it: &Held| self.world.has(&self.heap, it.value, it.ty);
        assert!(held.iter().all(good), "not a value that was kept");
        self.begin_with(task, version, start, scope, held, inputs)
    }

    fn alike(&self, one: Held, other: Held) -> bool {
        one.ty == other.ty && self.same_parts(one.ty, one.value, other.value, 0)
    }

    fn items(&self, list: Held, each: &mut dyn FnMut(Held, u64)) {
        let Type::List(ty) = self.heap.types[usize::from(list.ty)] else {
            return;
        };
        for &value in &self.heap.lists[place(list.value)].items {
            each(Held { ty, value }, self.found_by(ty, value, 0));
        }
    }

    fn find_item(&self, list: Held, key_slot: i32, key: &str) -> Option<usize> {
        if key_slot < -1 {
            return None;
        }
        let Type::List(ty) = self.heap.types[usize::from(list.ty)] else {
            return None;
        };
        let want_int = key.strip_prefix("i:").and_then(|s| s.parse::<i64>().ok());
        let want_text = key.strip_prefix("t:");
        for (idx, &value) in self.heap.lists[place(list.value)].items.iter().enumerate() {
            let (val, val_ty) = if key_slot == -1 {
                (value, ty)
            } else {
                let Type::Record(record) = self.heap.types[usize::from(ty)] else {
                    return None;
                };
                if value == 0 {
                    continue;
                }
                self.heap
                    .fields(record, place(value))
                    .nth(key_slot as usize)?
            };
            let matched = match self.heap.types[usize::from(val_ty)] {
                Type::Int => want_int == Some(val.cast_signed()),
                Type::Text => want_text == Some(self.heap.str(val)),
                _ => false,
            };
            if matched {
                return Some(idx);
            }
        }
        None
    }

    fn copied(&self, held: Held, reads: &mut dyn FnMut(Cell)) -> Option<Value> {
        let Held { ty, value } = held;
        let mut left = self.limits.copies;
        let fits = (self.heap).measure(value, ty, Records::Copied, 0, &mut left);
        fits.ok()?;
        self.each_field(ty, value, reads);
        Some(self.heap.value(value, ty, Records::Copied))
    }
}

/// Values inside each other that `alike` and `found_by` look at. For `alike` others count as different, and then a view is drawn once more.
const DEEPEST: usize = 4;
/// Items of a list that it looks at.
const MOST_ITEMS: usize = 64;

impl Vm {
    /// The cells of all records in a value that went through `measure`.
    fn each_field(&self, ty: u16, value: u64, each: &mut dyn FnMut(Cell)) {
        let (heap, at) = (&self.heap, || place(value));
        match heap.types[usize::from(ty)] {
            Type::Opt(_) if value == 0 => {}
            Type::Opt(inner) => {
                self.each_field(inner, if value == SOME_ZERO { 0 } else { value }, each);
            }
            Type::List(item) if self.has_fields(item) => {
                let items = heap.lists[at()].items.iter();
                items.for_each(|&it| self.each_field(item, it, each));
            }
            // No key is a record.
            Type::Map(_, item) if self.has_fields(item) => {
                let items = heap.maps[at()].values.iter();
                items.for_each(|&it| self.each_field(item, it, each));
            }
            Type::Record(record) if value != 0 => {
                let first = fits!(heap.tables[usize::from(record)].first, u32);
                for (column, (field, ty)) in (first..).zip(heap.fields(record, at())) {
                    each(Cell::Field {
                        column,
                        row: fits!(value, u32),
                    });
                    self.each_field(ty, field, each);
                }
            }
            _ => {}
        }
    }

    /// Whether a value of this type can lead to a record that `Heap::value` shows. Of numbers and texts nobody has to look at each.
    fn has_fields(&self, ty: u16) -> bool {
        !matches!(
            self.heap.types[usize::from(ty)],
            Type::Int | Type::Num | Type::Bool | Type::Text | Type::Scope(_) | Type::Func(_)
        )
    }

    fn same_parts(&self, ty: u16, one: u64, other: u64, depth: usize) -> bool {
        if one == other {
            return true;
        }
        if depth == DEEPEST {
            return false;
        }
        match self.heap.types[usize::from(ty)] {
            Type::Text => self.heap.same_text(one, other),
            Type::Opt(_) if one == 0 || other == 0 => false,
            Type::Opt(inner) => {
                let of = |value| if value == SOME_ZERO { 0 } else { value };
                self.same_parts(inner, of(one), of(other), depth)
            }
            Type::List(item) => {
                let items = |list: u64| &self.heap.lists[place(list)].items;
                let (one, other) = (items(one), items(other));
                let mut both = one.iter().zip(other);
                one.len() == other.len()
                    && one.len() <= MOST_ITEMS
                    && both.all(|(&a, &b)| self.same_parts(item, a, b, depth + 1))
            }
            // Nobody can change one that the compiler made.
            Type::Record(record) if self.is_hidden(record) => {
                one != 0 && other != 0 && self.same_rows(record, [one, other], depth)
            }
            // The same function, and it took the same along.
            Type::Func(_) => {
                let (Some((case, a)), Some((of, b))) = (func_parts(one), func_parts(other)) else {
                    return false;
                };
                let takes = self.heap.takes(case).filter(|_| case == of);
                takes.is_some_and(|record| self.same_rows(record, [a, b], depth))
            }
            _ => false,
        }
    }

    fn same_rows(&self, record: u16, rows: [u64; 2], depth: usize) -> bool {
        let [one, other] = rows.map(|row| self.heap.fields(record, place(row)));
        let mut both = one.zip(other);
        both.all(|((a, ty), (b, _))| self.same_parts(ty, a, b, depth + 1))
    }

    /// Whether no source has this record.
    fn is_hidden(&self, record: u16) -> bool {
        self.names.record(record).is_empty()
    }

    fn found_by_fields(
        &self,
        start: u64,
        record: u16,
        row: usize,
        depth: usize,
        mix: impl Fn(u64, &[u8]) -> u64,
    ) -> u64 {
        if depth == DEEPEST {
            return start;
        }
        let fields = self.heap.fields(record, row);
        fields.fold(start, |hash, (value, ty)| {
            mix(hash, &self.found_by(ty, value, depth + 1).to_le_bytes())
        })
    }

    /// A number for a value, the same for equal ones. Two others can have the same by chance, or because they only differ far inside, and
    /// then their rows go by order. A record that the compiler made can lead to itself, so this has an end.
    fn found_by(&self, ty: u16, value: u64, depth: usize) -> u64 {
        // FNV-1a
        let mix = |hash: u64, bytes: &[u8]| {
            let mix =
                |hash: u64, byte: &u8| (hash ^ u64::from(*byte)).wrapping_mul(0x100_0000_01b3);
            bytes.iter().fold(hash, mix)
        };
        const START: u64 = 0xcbf2_9ce4_8422_2325;
        match self.heap.types[usize::from(ty)] {
            Type::Text => mix(START, self.heap.str(value).as_bytes()),
            Type::Record(record) if value != 0 && self.is_hidden(record) => {
                self.found_by_fields(START, record, place(value), depth, mix)
            }
            Type::Func(_) => match (func_parts(value), self.heap.taken(value)) {
                (Some((case, _)), Some((record, row))) => {
                    let start = mix(START, &(case as u64).to_le_bytes());
                    self.found_by_fields(start, record, row, depth, mix)
                }
                _ => value,
            },
            _ => value,
        }
    }
}

/// For Miri: everything here that reads registers. What it says is in `tests/views.rs` too.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::Limits;
    use drip_code::border::{Interpreter, Kept, More, Rest, Row};
    use drip_code::views::Hears;
    use drip_code::{Effect, Func, Given, Ins, Module, Op, Scope, Start, Tell, check};

    const INT: u16 = 0;
    const TEXT: u16 = 1;
    const TEXTS: u16 = 2;
    const ACCOUNT: u16 = 3;
    const MAYBE: u16 = 4;

    #[derive(Default)]
    struct Screen {
        told: Vec<String>,
        kept: Vec<Held>,
    }

    impl Hears for Screen {
        fn tells(&mut self, _: u32, inputs: &mut dyn Iterator<Item = Told<'_>>) {
            for input in inputs {
                match input {
                    Told::Held(held) => self.kept.push(held),
                    input => self.told.push(format!("{input:?}")),
                }
            }
        }
        fn tells_plugin(&mut self, _: u32, scope: u64, inputs: Vec<Value>) {
            self.told.push(format!("in {scope}: {inputs:?}"));
        }
        fn held(&self, each: &mut dyn FnMut(Held)) {
            self.kept.iter().copied().for_each(each);
        }
    }

    impl Engine for Screen {
        fn changes(&mut self, _: Cell, _: u64, _: Option<More>) {}
        fn current(&self, _: u64, _: u32) -> Option<u64> {
            None
        }
        fn saved(&self, _: u64, _: u32) -> Option<&Kept> {
            None
        }
        fn rows(&self, _: &mut dyn FnMut(Row)) {}
        fn notes(&self, _: &mut dyn FnMut(Cell, u64)) {}
    }

    /// A function inside of a scope calls one that isn't. That one tells a text and nothing, keeps a list, begins the start `more` with
    /// what it made, and tells a plugin.
    fn module() -> Module {
        let i = |op, a, b, c, k| Ins { op, a, b, c, k };
        // The inputs come right after this register.
        let ask = |row, tell| i(Op::Tell, row, 0, 0, tell);
        let effect = |name: &str, inputs: &[u16]| Effect {
            name: name.into(),
            tells: true,
            inputs: inputs.into(),
            results: vec![],
        };
        let start = |name: &str, func| Start {
            name: name.into(),
            func,
            after: false,
            every: false,
        };
        let func = |inputs: &[u16], regs: &[u16], code: &[Ins]| Func {
            inputs: inputs.len() as u8,
            lent: vec![false; inputs.len()],
            results: vec![],
            regs: [inputs, regs].concat(),
            code: code.into(),
            pauses: false,
            sets: false,
            inside: inputs.first() == Some(&ACCOUNT),
        };
        let ret = i(Op::Ret, 0, 0, 0, 0);
        let tells = [
            i(Op::Text, 3, 0, 0, 0),
            i(Op::Text, 4, 0, 0, 1),
            i(Op::Join, 1, 3, 4, 0),
            i(Op::Nil, 2, 0, 0, 0),
            ask(0, 0),
            // The same with what is always so: only the first input, only the second one, and none.
            i(Op::Text, 1, 0, 0, 0),
            ask(0, 4),
            i(Op::Nil, 1, 0, 0, 0),
            ask(0, 5),
            ask(0, 6),
            i(Op::Text, 3, 0, 0, 0),
            i(Op::Text, 4, 0, 0, 1),
            i(Op::Join, 3, 3, 4, 0),
            i(Op::NewL, 5, 0, 0, 0),
            i(Op::Push, 5, 3, 0, 0),
            ask(4, 1),
            i(Op::NewL, 5, 0, 0, 0),
            i(Op::Push, 5, 3, 0, 0),
            ask(4, 2),
            i(Op::NewL, 5, 0, 0, 0),
            i(Op::Push, 5, 3, 0, 0),
            ask(4, 3),
            ret,
        ];
        Module {
            types: vec![
                Type::Int,
                Type::Text,
                Type::List(TEXT),
                Type::Scope(1),
                Type::Opt(TEXT),
            ],
            scopes: vec![Scope {
                name: "Account".into(),
                parent: 0,
                key: vec![],
                many: false,
            }],
            effects: vec![
                effect("draw.text", &[TEXT, MAYBE]),
                effect("list", &[TEXTS]),
                effect("more", &[TEXTS]),
                effect(&format!("{}Log.say", drip_code::needs::TELL), &[TEXTS]),
                effect("draw.link", &[TEXT, MAYBE]),
            ],
            tells: [0, 1, 2, 3]
                .map(|effect| (effect, vec![]))
                .into_iter()
                .chain([
                    (4, vec![(1, Given::Zero)]),
                    (4, vec![(0, Given::Text(1))]),
                    (4, vec![(0, Given::Text(0)), (1, Given::Zero)]),
                ])
                .map(|(effect, given)| Tell { effect, given })
                .collect(),
            starts: vec![start("page", 0), start("more", 2)],
            texts: vec!["a longer text, ".into(), "and its end".into()],
            funcs: vec![
                func(&[ACCOUNT], &[INT], &[i(Op::Call, 1, 0, 0, 1), ret]),
                func(&[], &[INT, TEXT, MAYBE, TEXT, TEXT, TEXTS], &tells),
                func(&[TEXTS], &[], &[ret]),
            ],
            ..Module::default()
        }
    }

    #[test]
    fn tells_what_is_in_the_registers() {
        // The second time the arena is full, so what is told moves out of it.
        for event in [1 << 14, 0] {
            let limits = Limits {
                steps: 1000,
                depth: 10,
                copies: 1000,
                bytes: 1 << 20,
                event,
            };
            let (mut vm, mut screen) = (Vm::empty(limits), Screen::default());
            vm.always_clean(Some(1));
            vm.load(1, check(module()).unwrap());
            assert!(vm.open(APP, 0, 0, 0, &mut screen));
            assert!(vm.open(9, APP, 1, 0, &mut screen));
            for task in 20..23 {
                let page = vm.name("page");
                assert!(vm.begin(task, 1, page, 9, vec![]));
                assert_eq!(
                    Interpreter::run(&mut vm, task, &mut 0, &mut screen),
                    Rest::Done
                );
                vm.free(task);
                while Interpreter::clean(&mut vm, 100, &screen) {}
            }
            let text = "a longer text, and its end";
            assert_eq!(screen.told[0], format!("Text({text:?})"));
            assert_eq!(screen.told[1], "Nil");
            let begin = "a longer text, ";
            assert_eq!(screen.told[2], format!("Text({begin:?})"));
            assert_eq!(screen.told[3], "Nil");
            assert_eq!(screen.told[4..6], ["Text(\"and its end\")", "Nil"]);
            assert_eq!(
                screen.told[6..8],
                [format!("Text({begin:?})"), "Nil".into()]
            );
            assert_eq!(screen.told[8], format!("in 9: [List([Text({text:?})])]"));
            assert_eq!((screen.told.len(), screen.kept.len()), (27, 6));
            // All of them are still good, and those that say the same are alike.
            let more = vm.name("more");
            for held in screen.kept.clone() {
                assert!(vm.alike(held, screen.kept[0]));
                assert!(vm.begin_held(50, 1, more, APP, &[held], vec![]));
                assert_eq!(
                    Interpreter::run(&mut vm, 50, &mut 0, &mut screen),
                    Rest::Done
                );
                vm.free(50);
            }
        }
    }
}
