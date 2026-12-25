//! For screens: what a run tells the engine, and the values that the engine keeps.

use crate::Vm;
use crate::heap::{Heap, SOME_ZERO};
use crate::value::Records;
use crate::world::{Spot, World, frames};
use drip_code::border::{APP, Cell, Engine, Value};
use drip_code::views::{Draws, Held, Told};
use drip_code::{Bug, Type};

/// Gives the engine the inputs of an effect that tells. What it may keep moves out of the arena first. Without memory for that it
/// has heard nothing, and this can run again.
///
/// # Safety
/// The registers from `row` on hold good values of the types of the inputs, and nothing uses them after this. `spot` is as for `frames`.
#[inline(never)]
pub unsafe fn tell(
    heap: &mut Heap,
    world: &World,
    engine: &mut impl Engine,
    spot: Spot,
    effect: usize,
    row: *mut u64,
) -> Result<(), Bug> {
    let of = &world.versions[spot.version];
    if of.outside[effect] {
        let types = &of.module.effects[effect].inputs;
        // SAFETY: the caller promises that these are there.
        let row = unsafe { std::slice::from_raw_parts(row, types.len()) };
        let row = || {
            row.iter()
                .zip(types)
                .map(|(&value, &ty)| (value, of.types[usize::from(ty)]))
        };
        let mut left = heap.copies;
        for (value, ty) in row() {
            heap.measure(value, ty, Records::Copied, 0, &mut left)?;
        }
        heap.copies = left;
        let copied = row().map(|(value, ty)| heap.value(value, ty, Records::Copied));
        // SAFETY: the caller promises the same.
        let mut frames = unsafe { frames(spot) };
        let scoped = frames.find(|&(_, at, _)| of.module.funcs[of.place(at).func].inside);
        // SAFETY: the first register of a function inside a scope holds that scope.
        let scope = scoped.map_or(APP, |(base, ..)| unsafe { *spot.stack.add(base) });
        engine.tells_plugin(of.effects[effect], scope, copied.collect());
        return Ok(());
    }
    let (starts, types) = (of.starts_too[effect], &of.module.effects[effect].inputs);
    // SAFETY: the caller promises that these are there.
    let row = unsafe { std::slice::from_raw_parts_mut(row, types.len()) };
    for (value, &ty) in row.iter_mut().zip(types) {
        let ty = of.types[usize::from(ty)];
        if starts || is_kept(heap, ty) {
            *value = heap.store(heap.kinds[usize::from(ty)], *value)?;
        }
    }
    let heap = &*heap;
    let mut inputs = row.iter().zip(types).map(|(&value, &ty)| {
        let ty = of.types[usize::from(ty)];
        if starts {
            Told::Held(Held { ty, value })
        } else {
            told(heap, ty, value)
        }
    });
    engine.tells(of.effects[effect], &mut inputs);
    Ok(())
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
        for &value in &self.heap.lists[list.value as usize].items {
            each(Held { ty, value }, self.found_by(ty, value, 0));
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
        let (heap, at) = (&self.heap, value as usize);
        match heap.types[usize::from(ty)] {
            Type::Opt(_) if value == 0 => {}
            Type::Opt(inner) => {
                self.each_field(inner, if value == SOME_ZERO { 0 } else { value }, each);
            }
            Type::List(item) if self.has_fields(item) => {
                let items = heap.lists[at].items.iter();
                items.for_each(|&it| self.each_field(item, it, each));
            }
            // No key is a record.
            Type::Map(_, item) if self.has_fields(item) => {
                let items = heap.maps[at].values.iter();
                items.for_each(|&it| self.each_field(item, it, each));
            }
            Type::Record(record) if value != 0 => {
                let first = heap.tables[usize::from(record)].first as u32;
                for (column, (field, ty)) in (first..).zip(heap.fields(record, at)) {
                    each(Cell::Field {
                        column,
                        row: value as u32,
                    });
                    self.each_field(ty, field, each);
                }
            }
            _ => {}
        }
    }

    /// Whether a value of this type can lead to a record. Of numbers and texts nobody has to look at each.
    fn has_fields(&self, ty: u16) -> bool {
        !matches!(
            self.heap.types[usize::from(ty)],
            Type::Int | Type::Num | Type::Bool | Type::Text | Type::Scope(_)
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
                let items = |list: u64| &self.heap.lists[list as usize].items;
                let (one, other) = (items(one), items(other));
                let mut both = one.iter().zip(other);
                one.len() == other.len()
                    && one.len() <= MOST_ITEMS
                    && both.all(|(&a, &b)| self.same_parts(item, a, b, depth + 1))
            }
            // Nobody can change one that the compiler made, such as a function with what it took along.
            Type::Record(record) if self.is_hidden(record) => {
                let (a, b) = (one as usize, other as usize);
                let mut both = self.heap.fields(record, a).zip(self.heap.fields(record, b));
                a != 0
                    && b != 0
                    && both.all(|((a, ty), (b, _))| self.same_parts(ty, a, b, depth + 1))
            }
            _ => false,
        }
    }

    /// Whether no source has this record: it has no name, or that of a function.
    fn is_hidden(&self, record: u16) -> bool {
        let name = self.names.record(record);
        name.is_empty() || name.starts_with('(')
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
                if depth == DEEPEST {
                    return START;
                }
                let fields = self.heap.fields(record, value as usize);
                fields.fold(START, |hash, (value, ty)| {
                    mix(hash, &self.found_by(ty, value, depth + 1).to_le_bytes())
                })
            }
            _ => value,
        }
    }
}
