//! For screens: what a run tells the engine, and the values that the engine keeps.

use crate::Vm;
use crate::heap::{Heap, SOME_ZERO, func_parts};
use crate::place;
use crate::value::Records;
use crate::world::{Comes, Spot, ToldAt, World, frames};
use drip_code::border::{APP, Cell, Engine, Value};
use drip_code::fits;
use drip_code::views::{Draws, Held, Told};
use drip_code::{Bug, Type};

/// Gives the engine the inputs of a `Tell`. What it may keep moves out of the arena first. Without memory for that it has heard nothing,
/// and this can run again.
///
/// The registers from `row` on hold the inputs that the `Tell` doesn't have itself. Nothing uses them after this.
#[inline(never)]
pub fn tell(
    heap: &mut Heap,
    world: &World,
    engine: &mut impl Engine,
    stack: &mut [u64],
    spot: Spot,
    tell: usize,
    row: usize,
) -> Result<(), Bug> {
    let of = &world.versions[spot.version];
    let tell = of.tells[tell];
    let inputs = &of.told[tell.first as usize..][..tell.count.into()];
    let row = row..row + usize::from(tell.regs);
    if tell.outside {
        let row = &stack[row];
        // At 0 a start has the number that is for the engine alone.
        let inputs = || all(inputs, row).filter(|(it, _)| !tell.starts || it.at != 0);
        let mut left = heap.copies;
        for (it, value) in inputs() {
            heap.measure(value, it.ty, Records::Copied, 0, &mut left)?;
        }
        heap.copies = left;
        let copied = inputs().map(|(it, value)| heap.value(value, it.ty, Records::Copied));
        let mut frames = frames(stack, spot);
        let scoped = frames.find(|&(_, at, _)| of.module.funcs[of.place(at).func].inside);
        // The first register of a function inside a scope holds that scope.
        let scope = scoped.map_or(APP, |(base, ..)| stack[base]);
        engine.tells_plugin(tell.to, scope, copied.collect());
        return Ok(());
    }
    let row = &mut stack[row];
    // What is the same each time is never in the arena.
    let own = inputs.iter().filter(|it| matches!(it.from, Comes::Row));
    for (value, &ToldAt { ty, nums, .. }) in row.iter_mut().zip(own) {
        if tell.starts || !nums && is_kept(heap, ty) {
            *value = heap.store(heap.kinds[usize::from(ty)], *value)?;
        }
    }
    let heap = &*heap;
    let mut told = all(inputs, row).map(|(it, value)| {
        let told = match it.from {
            Comes::Start(name) => Told::Start(name),
            _ if tell.starts => Told::Held(Held { ty: it.ty, value }),
            _ if it.nums => Told::Nums(&heap.lists[place(value)].items),
            _ => told(heap, it.ty, value),
        };
        (it.at, told)
    });
    engine.tells(tell.to, &mut told);
    Ok(())
}

/// Every input and its value: what the `Tell` has itself, and between that the registers of the row.
fn all<'r>(inputs: &'r [ToldAt], row: &'r [u64]) -> impl Iterator<Item = (&'r ToldAt, u64)> + 'r {
    let mut row = row.iter();
    inputs.iter().map(move |it| {
        let value = match it.from {
            Comes::Row => *row.next().expect("the row has all others"),
            Comes::Given(value) => value,
            Comes::Start(name) => name.into(),
        };
        (it, value)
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

    fn list_key(&self, list: Held, key_slot: i32, row: usize) -> Option<String> {
        if key_slot < -1 {
            return None;
        }
        let Type::List(ty) = self.heap.types[usize::from(list.ty)] else {
            return None;
        };
        let &value = self.heap.lists[place(list.value)].items.get(row)?;
        let (val, val_ty) = if key_slot == -1 {
            (value, ty)
        } else {
            let Type::Record(record) = self.heap.types[usize::from(ty)] else {
                return None;
            };
            if value == 0 {
                return None;
            }
            self.heap
                .fields(record, place(value))
                .nth(key_slot as usize)?
        };
        match self.heap.types[usize::from(val_ty)] {
            Type::Int => Some(format!("i:{}", val.cast_signed())),
            Type::Text => Some(format!("t:{}", self.heap.str(val))),
            _ => None,
        }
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
    use drip_code::{Effect, Func, Given, Input, Ins, Module, Op, Scope, Start, Tell, To, check};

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
        fn tells(&mut self, _: u32, inputs: &mut dyn Iterator<Item = (u16, Told<'_>)>) {
            for (at, input) in inputs {
                match input {
                    Told::Held(held) if at == 0 && held.value == 77 => {
                        self.told.push("the site".into());
                    }
                    Told::Held(held) => self.kept.push(held),
                    input => self.told.push(format!("{at}: {input:?}")),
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
        fn noted(&self, _: Cell) -> bool {
            true
        }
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
    /// what it made, tells a plugin and a start that works for one, and names a start.
    fn module() -> Module {
        let i = |op, a, b, c, k| Ins { op, a, b, c, k };
        // The inputs come right after this register.
        let ask = |row, tell| i(Op::Tell, row, 0, 0, tell);
        let effect = |name: &str| Effect {
            name: name.into(),
            tells: true,
            inputs: vec![],
            results: vec![],
        };
        let tell = |to, inputs: &[(u16, u16, Option<Given>)]| Tell {
            to,
            inputs: (inputs.iter())
                .map(|&(at, ty, given)| Input { at, ty, given })
                .collect(),
        };
        let text = |to, first, second| tell(to, &[(1, TEXT, first), (300, MAYBE, second)]);
        let zero = Some(Given::Zero);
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
            i(Op::Nil, 2, 0, 0, 0),
            ask(1, 5),
            ask(0, 6),
            i(Op::Text, 3, 0, 0, 0),
            i(Op::Text, 4, 0, 0, 1),
            i(Op::Join, 3, 3, 4, 0),
            i(Op::NewL, 5, 0, 0, 0),
            i(Op::Push, 5, 3, 0, 0),
            ask(4, 1),
            i(Op::Int, 6, 0, 0, 77),
            i(Op::NewL, 7, 0, 0, 0),
            i(Op::Push, 7, 3, 0, 0),
            ask(5, 2),
            i(Op::NewL, 5, 0, 0, 0),
            i(Op::Push, 5, 3, 0, 0),
            ask(4, 3),
            i(Op::Int, 6, 0, 0, 77),
            i(Op::NewL, 7, 0, 0, 0),
            i(Op::Push, 7, 3, 0, 0),
            ask(5, 8),
            ask(0, 7),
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
                effect("draw.text"),
                effect("list"),
                effect(&format!("{}Log.say", drip_code::needs::TELL)),
            ],
            tells: vec![
                text(To::Effect(0), None, None),
                tell(To::Effect(1), &[(0, TEXTS, None)]),
                // The number at 0 is in the register before the list.
                tell(To::Start(1), &[(0, INT, None), (1, TEXTS, None)]),
                tell(To::Effect(2), &[(0, TEXTS, None)]),
                text(To::Effect(0), None, zero),
                text(To::Effect(0), Some(Given::Text(1)), None),
                text(To::Effect(0), Some(Given::Text(0)), zero),
                tell(To::Effect(0), &[(5, INT, Some(Given::Start(1)))]),
                tell(To::Start(2), &[(0, INT, None), (1, TEXTS, None)]),
            ],
            starts: vec![
                start("page", 0),
                start("more", 2),
                start(&format!("{}Log.keep", drip_code::needs::ANSWER), 2),
            ],
            texts: vec!["a longer text, ".into(), "and its end".into()],
            funcs: vec![
                func(&[ACCOUNT], &[INT], &[i(Op::Call, 1, 0, 0, 1), ret]),
                func(
                    &[],
                    &[INT, TEXT, MAYBE, TEXT, TEXT, TEXTS, INT, TEXTS],
                    &tells,
                ),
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
            let outside = "in 9: [List([Text(\"a longer text, and its end\")])]";
            let first = [
                "1: Text(\"a longer text, and its end\")",
                "300: Nil",
                "1: Text(\"a longer text, \")",
                "300: Nil",
                "1: Text(\"and its end\")",
                "300: Nil",
                "1: Text(\"a longer text, \")",
                "300: Nil",
                "the site",
                outside,
                outside,
                &format!("5: Start({})", vm.name("more")),
            ];
            assert_eq!(screen.told[..first.len()], first);
            assert_eq!((screen.told.len(), screen.kept.len()), (3 * 12, 6));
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
