use crate::Vm;
use crate::heap::{SOME_ZERO, func_parts};
use drip_code::Type;
use std::fmt::Write;

enum Part {
    /// With the number of records around it.
    Value(u64, u16, u32),
    Word(&'static str),
}

impl Vm {
    /// For tests: all states of the open scopes, by their numbers.
    #[doc(hidden)]
    pub fn show_states(&self) -> String {
        let scopes = self.world.scopes.iter().filter(|(_, scope)| scope.open);
        let mut scopes: Vec<_> = scopes.collect();
        scopes.sort_unstable_by_key(|(number, _)| **number);
        let mut out = String::new();
        for (number, scope) in scopes {
            _ = write!(out, "{number}:");
            for slot in &scope.values {
                _ = write!(out, " {}", self.show_as(slot.value, slot.ty));
            }
            out.push('\n');
        }
        out
    }

    /// Writes a value as `docs/module.md` says. `ty` is its type in the module of `Vm::new`.
    pub fn show(&self, value: u64, ty: u16) -> String {
        self.show_as(value, self.ty(ty))
    }

    fn show_as(&self, value: u64, ty: u16) -> String {
        let mut out = String::new();
        // What still has to be written, last part first. Values can be nested deeper than Rust's own stack allows.
        let mut parts = vec![Part::Value(value, ty, 0)];
        while let Some(part) = parts.pop() {
            match part {
                Part::Word(word) => out.push_str(word),
                Part::Value(value, ty, depth) => self.write(value, ty, depth, &mut out, &mut parts),
            }
        }
        out
    }

    /// A value that isn't in its table reads as zero, so a wrong `value` gives a wrong text and nothing worse.
    fn write(&self, value: u64, ty: u16, depth: u32, out: &mut String, parts: &mut Vec<Part>) {
        let at = usize::try_from(value).unwrap_or(usize::MAX);
        let start = parts.len();
        // Writing to a `String` can't fail.
        match self.heap.types[usize::from(ty)] {
            Type::Int | Type::Scope(_) => _ = write!(out, "{}", value.cast_signed()),
            Type::Bool => out.push_str(if value == 0 { "false" } else { "true" }),
            Type::Num if f64::from_bits(value).is_nan() => out.push_str("nan"),
            Type::Num => _ = write!(out, "0x{value:016x}"),
            Type::Text => {
                out.push('"');
                for byte in self.heap.texts.get(at).into_iter().flatten() {
                    _ = write!(out, "{byte:02x}");
                }
                out.push('"');
            }
            Type::List(item) => {
                out.push('[');
                let items = self.heap.lists.get(at).map_or(&[][..], |list| &list.items);
                for &value in items {
                    parts.push(Part::Value(value, item, depth));
                    parts.push(Part::Word(" "));
                }
                close(parts, start, "]");
            }
            Type::Map(key, item) => {
                out.push('{');
                if let Some(map) = self.heap.maps.get(at) {
                    for (&k, &v) in map.keys.iter().zip(&map.values) {
                        parts.push(Part::Value(k, key, depth));
                        parts.push(Part::Word(":"));
                        parts.push(Part::Value(v, item, depth));
                        parts.push(Part::Word(" "));
                    }
                }
                close(parts, start, "}");
            }
            Type::Record(record) => self.write_row(record, at, depth, out, parts),
            Type::Func(of) => {
                out.push('#');
                if let Some((case, _)) = func_parts(value) {
                    let first = self.heap.cases[usize::from(of)].start as usize;
                    _ = write!(out, "{}", case.wrapping_sub(first));
                }
                if let Some((record, row)) = self.heap.taken(value) {
                    self.write_row(record, row, depth, out, parts);
                }
            }
            Type::Opt(_) if value == 0 => out.push_str("nil"),
            Type::Opt(inner) => {
                let value = if value == SOME_ZERO { 0 } else { value };
                parts.push(Part::Value(value, inner, depth));
            }
        }
    }

    fn write_row(
        &self,
        record: u16,
        row: usize,
        depth: u32,
        out: &mut String,
        parts: &mut Vec<Part>,
    ) {
        if depth == 4 {
            return out.push_str("(..)");
        }
        out.push('(');
        let start = parts.len();
        let table = &self.heap.tables[usize::from(record)];
        let first = table.first;
        let fields = &self.heap.field_types[first..][..table.width];
        for (&ty, column) in fields.iter().zip(&self.heap.columns[first..]) {
            let value = column.get(row).copied().unwrap_or(0);
            parts.push(Part::Value(value, ty, depth + 1));
            parts.push(Part::Word(" "));
        }
        close(parts, start, ")");
    }
}

/// Ends what began at `start` with `end` instead of a space, and turns it around so that its first part comes next.
fn close(parts: &mut Vec<Part>, start: usize, end: &'static str) {
    if parts.len() > start {
        parts.pop();
    }
    parts.push(Part::Word(end));
    parts[start..].reverse();
}
