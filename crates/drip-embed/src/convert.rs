//! Converts between [`Value`] trees and [`Packed`] blocks using the module's [`Shape`] metadata.

use crate::error::{CallError, DripError};
use crate::value::Value;
use drip_code::border::Value as BorderValue;
use drip_code::pack::{ListSpan, MapSpan, Packed, PackedType, SOME_ZERO, TableSpan};
use drip_code::{Bug, Checked, Exported, Is, Shape, Type};
use drip_vm::Failure;
use std::collections::{BTreeMap, HashSet};

/// Human-readable description of a module shape (for [`FunctionInfo`](crate::FunctionInfo)).
pub(crate) fn describe_shape(module: &Checked, shape_idx: u16) -> String {
    describe(module, shape_idx, 0)
}

fn describe(module: &Checked, shape_idx: u16, depth: usize) -> String {
    if depth > BorderValue::DEEPEST {
        return "…".into();
    }
    let shape = &module.shapes[usize::from(shape_idx)];
    match &shape.is {
        Is::Plain(name) => name.clone(),
        Is::List(inner) => format!("[{}]", describe(module, *inner, depth + 1)),
        Is::Map(k, v) => format!(
            "[{}: {}]",
            describe(module, *k, depth + 1),
            describe(module, *v, depth + 1)
        ),
        Is::Maybe(inner) => format!("{}?", describe(module, *inner, depth + 1)),
        Is::Record { name, .. } => name.clone(),
        Is::Enum { name, .. } => name.clone(),
    }
}

fn mem_err() -> CallError {
    CallError::MemoryLimit(Failure {
        bug: Bug::Memory,
        places: Vec::new(),
    })
}

fn shape_err(path: &str, expected: impl Into<String>, got: impl Into<String>) -> CallError {
    CallError::Shape {
        path: path.to_owned(),
        expected: expected.into(),
        got: got.into(),
    }
}

// ============================================================================
// Packing: Rust &[Value] -> Packed
// ============================================================================

struct TableBuf {
    cols: Vec<Vec<u64>>,
    rows: u32,
}

struct Builder<'a> {
    module: &'a Checked,
    limit: usize,
    bytes: usize,
    words: Vec<u64>,
    texts: Vec<u8>,
    text_ends: Vec<u32>,
    lists: Vec<ListSpan>,
    maps: Vec<MapSpan>,
    tables: Vec<TableBuf>,
    types: Vec<PackedType>,
    field_types: Vec<u16>,
    roots: Vec<u16>,
    type_map: Vec<u16>,
    rec_map: Vec<u16>,
}

const UNMAPPED: u16 = u16::MAX;

impl<'a> Builder<'a> {
    fn new(module: &'a Checked, limit: usize) -> Self {
        Self {
            module,
            limit,
            bytes: size_of::<u32>(),
            words: Vec::new(),
            texts: Vec::new(),
            text_ends: vec![0],
            lists: Vec::new(),
            maps: Vec::new(),
            tables: Vec::new(),
            types: Vec::new(),
            field_types: Vec::new(),
            roots: Vec::new(),
            type_map: vec![UNMAPPED; module.types.len()],
            rec_map: vec![UNMAPPED; module.records.len()],
        }
    }

    fn charge(&mut self, more: usize) -> Result<(), CallError> {
        self.bytes = self
            .bytes
            .checked_add(more)
            .filter(|&b| b <= self.limit)
            .ok_or_else(mem_err)?;
        Ok(())
    }

    fn register_type(&mut self, vm_ty: u16, depth: usize) -> Result<u16, CallError> {
        if depth > BorderValue::DEEPEST + 16 {
            return Err(CallError::DepthLimit(Failure {
                bug: Bug::Depth,
                places: Vec::new(),
            }));
        }
        let mapped = self.type_map[usize::from(vm_ty)];
        if mapped != UNMAPPED {
            return Ok(mapped);
        }
        let local = u16::try_from(self.types.len()).map_err(|_| mem_err())?;
        self.charge(size_of::<PackedType>())?;
        self.type_map[usize::from(vm_ty)] = local;
        self.types.push(PackedType::Int);
        let pty = match self.module.types[usize::from(vm_ty)] {
            Type::Int => PackedType::Int,
            Type::Num => PackedType::Num,
            Type::Bool => PackedType::Bool,
            Type::Text => PackedType::Text,
            Type::Scope(_) => PackedType::Scope,
            Type::Func(_) => PackedType::Func,
            Type::Opt(inner) => PackedType::Opt(self.register_type(inner, depth + 1)?),
            Type::List(item) => PackedType::List(self.register_type(item, depth + 1)?),
            Type::Map(k, v) => PackedType::Map(
                self.register_type(k, depth + 1)?,
                self.register_type(v, depth + 1)?,
            ),
            Type::Record(rec) => PackedType::Record(self.register_record(rec, depth)?),
        };
        self.types[usize::from(local)] = pty;
        Ok(local)
    }

    fn register_record(&mut self, vm_rec: u16, depth: usize) -> Result<u16, CallError> {
        let mapped = self.rec_map[usize::from(vm_rec)];
        if mapped != UNMAPPED {
            return Ok(mapped);
        }
        let local = u16::try_from(self.tables.len()).map_err(|_| mem_err())?;
        let fields = &self.module.records[usize::from(vm_rec)].fields;
        let width = fields.len();
        self.charge(size_of::<TableSpan>() + width * size_of::<u16>())?;
        self.rec_map[usize::from(vm_rec)] = local;
        self.tables.push(TableBuf {
            cols: (0..width).map(|_| Vec::new()).collect(),
            rows: 0,
        });
        let ft_start = self.field_types.len();
        self.field_types.resize(ft_start + width, 0);
        for (f, &fty) in fields.iter().enumerate() {
            let local_fty = self.register_type(fty, depth + 1)?;
            self.field_types[ft_start + f] = local_fty;
        }
        Ok(local)
    }

    fn pack_text(&mut self, s: &str) -> Result<u64, CallError> {
        if s.is_empty() {
            return Ok(0);
        }
        self.charge(s.len() + size_of::<u32>())?;
        let new_end = self
            .texts
            .len()
            .checked_add(s.len())
            .and_then(|n| u32::try_from(n).ok())
            .ok_or_else(mem_err)?;
        self.texts.extend_from_slice(s.as_bytes());
        self.text_ends.push(new_end);
        Ok((self.text_ends.len() - 1) as u64)
    }

    fn push_row(&mut self, vm_rec: u16, slot_words: &[u64]) -> Result<u64, CallError> {
        let local_rec = usize::from(self.register_record(vm_rec, 0)?);
        self.charge(size_of_val(slot_words))?;
        let table = &mut self.tables[local_rec];
        let row_id = table.rows.checked_add(1).ok_or_else(mem_err)?;
        table.rows = row_id;
        for (col, &w) in table.cols.iter_mut().zip(slot_words) {
            col.push(w);
        }
        Ok(u64::from(row_id))
    }

    fn pack_shape(
        &mut self,
        shape_idx: u16,
        value: &Value,
        path: &str,
        depth: usize,
    ) -> Result<Vec<u64>, CallError> {
        if depth > BorderValue::DEEPEST {
            return Err(shape_err(
                path,
                format!("nesting depth at most {}", BorderValue::DEEPEST),
                "value nested too deeply",
            ));
        }
        let shape = &self.module.shapes[usize::from(shape_idx)];
        match &shape.is {
            Is::Plain(name) => {
                let word = self.pack_plain(name, shape.slots[0], value, path)?;
                Ok(vec![word])
            }
            Is::Maybe(inner) => self.pack_maybe(shape, *inner, value, path, depth),
            Is::List(item_shape) => {
                let word = self.pack_list(shape.slots[0], *item_shape, value, path, depth)?;
                Ok(vec![word])
            }
            Is::Map(key_shape, val_shape) => {
                let word =
                    self.pack_map(shape.slots[0], *key_shape, *val_shape, value, path, depth)?;
                Ok(vec![word])
            }
            Is::Record { name, fields } => {
                let Type::Record(vm_rec) = self.module.types[usize::from(shape.slots[0])] else {
                    unreachable!("checked shape guarantees Record slot");
                };
                let Value::Record(map) = value else {
                    return Err(shape_err(
                        path,
                        format!("record `{name}`"),
                        value.kind_name(),
                    ));
                };
                for key in map.keys() {
                    if !fields.iter().any(|f| f.name == *key) {
                        return Err(shape_err(
                            &format!("{path}.{key}"),
                            format!("known field of `{name}`"),
                            format!("unknown field `{key}`"),
                        ));
                    }
                }
                let mut row_words = Vec::new();
                for field in fields {
                    let field_path = format!("{path}.{}", field.name);
                    let Some(field_val) = map.get(&field.name) else {
                        return Err(shape_err(
                            &field_path,
                            format!("field `{}` of `{name}`", field.name),
                            "missing field",
                        ));
                    };
                    let words = self.pack_shape(field.shape, field_val, &field_path, depth + 1)?;
                    row_words.extend(words);
                }
                let row_id = self.push_row(vm_rec, &row_words)?;
                Ok(vec![row_id])
            }
            Is::Enum { name, cases, .. } => {
                let Value::Enum { case, values } = value else {
                    return Err(shape_err(path, format!("enum `{name}`"), value.kind_name()));
                };
                let Some((case_idx, case_def)) =
                    cases.iter().enumerate().find(|(_, c)| c.name == *case)
                else {
                    let valid: Vec<&str> = cases.iter().map(|c| c.name.as_str()).collect();
                    return Err(shape_err(
                        path,
                        format!("case of `{name}` ({})", valid.join(", ")),
                        format!("unknown case `{case}`"),
                    ));
                };
                if values.len() != case_def.values.len() {
                    return Err(shape_err(
                        &format!("{path}.{case}"),
                        format!("{} value(s)", case_def.values.len()),
                        format!("{} value(s)", values.len()),
                    ));
                }
                let boxed_rec = match shape.slots.as_slice() {
                    [only] => match self.module.types[usize::from(*only)] {
                        Type::Record(rec) => Some(rec),
                        _ => None,
                    },
                    _ => None,
                };
                let total_slots = match boxed_rec {
                    Some(rec) => self.module.records[usize::from(rec)].fields.len(),
                    None => shape.slots.len(),
                };
                let inner_depth = depth + 1;
                if inner_depth > BorderValue::DEEPEST {
                    return Err(shape_err(
                        path,
                        format!("nesting depth at most {}", BorderValue::DEEPEST),
                        "value nested too deeply",
                    ));
                }
                let mut slot_words = vec![0u64; total_slots];
                slot_words[0] = case_idx as u64;
                for (i, (part, val)) in case_def.values.iter().zip(values).enumerate() {
                    let part_path = format!("{path}.{case}[{i}]");
                    let part_words = self.pack_shape(part.shape, val, &part_path, inner_depth)?;
                    for (&dst_slot, &word) in part.slots.iter().zip(&part_words) {
                        slot_words[usize::from(dst_slot)] = word;
                    }
                }
                if let Some(rec) = boxed_rec {
                    let row_id = self.push_row(rec, &slot_words)?;
                    Ok(vec![row_id])
                } else {
                    Ok(slot_words)
                }
            }
        }
    }

    fn pack_plain(
        &mut self,
        name: &str,
        vm_ty: u16,
        value: &Value,
        path: &str,
    ) -> Result<u64, CallError> {
        match name {
            "int" => match *value {
                Value::Int(n) => Ok(n.cast_unsigned()),
                _ => Err(shape_err(path, "int", value.kind_name())),
            },
            "num" => match *value {
                Value::Num(x) => Ok(x.to_bits()),
                _ => Err(shape_err(path, "num", value.kind_name())),
            },
            "bool" => match *value {
                Value::Bool(b) => Ok(u64::from(b)),
                _ => Err(shape_err(path, "bool", value.kind_name())),
            },
            "text" => match value {
                Value::Text(s) => self.pack_text(s),
                _ => Err(shape_err(path, "text", value.kind_name())),
            },
            "date" => match *value {
                Value::Date(days) => Ok(days.cast_unsigned()),
                _ => Err(shape_err(path, "date", value.kind_name())),
            },
            "time" => match *value {
                Value::Time(ms) => Ok(ms.cast_unsigned()),
                _ => Err(shape_err(path, "time", value.kind_name())),
            },
            "duration" => match *value {
                Value::Duration(ms) => Ok(ms.cast_unsigned()),
                _ => Err(shape_err(path, "duration", value.kind_name())),
            },
            // `new` types use their underlying primitive slot type.
            other => match self.module.types[usize::from(vm_ty)] {
                Type::Int => match *value {
                    Value::Int(n) => Ok(n.cast_unsigned()),
                    _ => Err(shape_err(path, format!("int ({other})"), value.kind_name())),
                },
                Type::Num => match *value {
                    Value::Num(x) => Ok(x.to_bits()),
                    _ => Err(shape_err(path, format!("num ({other})"), value.kind_name())),
                },
                Type::Bool => match *value {
                    Value::Bool(b) => Ok(u64::from(b)),
                    _ => Err(shape_err(
                        path,
                        format!("bool ({other})"),
                        value.kind_name(),
                    )),
                },
                Type::Text => match value {
                    Value::Text(s) => self.pack_text(s),
                    _ => Err(shape_err(
                        path,
                        format!("text ({other})"),
                        value.kind_name(),
                    )),
                },
                _ => unreachable!("checked Plain shape only has primitive slot"),
            },
        }
    }

    fn pack_maybe(
        &mut self,
        shape: &Shape,
        inner: u16,
        value: &Value,
        path: &str,
        depth: usize,
    ) -> Result<Vec<u64>, CallError> {
        if shape.slots.len() == 1 {
            // Single `Opt(T)` slot.
            if matches!(value, Value::Nil) {
                return Ok(vec![0]);
            }
            let inner_words = self.pack_shape(inner, value, path, depth)?;
            let w = inner_words[0];
            Ok(vec![if w == 0 { SOME_ZERO } else { w }])
        } else {
            // Multi-slot `[Bool, ...inner_slots]`.
            if matches!(value, Value::Nil) {
                return Ok(vec![0; shape.slots.len()]);
            }
            let mut out = Vec::with_capacity(shape.slots.len());
            out.push(1);
            out.extend(self.pack_shape(inner, value, path, depth + 1)?);
            Ok(out)
        }
    }

    fn pack_item(
        &mut self,
        vm_item_ty: u16,
        item_shape: u16,
        value: &Value,
        path: &str,
        depth: usize,
    ) -> Result<u64, CallError> {
        let slots = &self.module.shapes[usize::from(item_shape)].slots;
        if slots.len() == 1 {
            let words = self.pack_shape(item_shape, value, path, depth)?;
            Ok(words[0])
        } else {
            let Type::Record(tuple_rec) = self.module.types[usize::from(vm_item_ty)] else {
                unreachable!("checked multi-slot container item is a tuple Record");
            };
            let words = self.pack_shape(item_shape, value, path, depth + 1)?;
            self.push_row(tuple_rec, &words)
        }
    }

    fn pack_list(
        &mut self,
        vm_list_ty: u16,
        item_shape: u16,
        value: &Value,
        path: &str,
        depth: usize,
    ) -> Result<u64, CallError> {
        let Value::List(items) = value else {
            return Err(shape_err(path, "list", value.kind_name()));
        };
        if items.is_empty() {
            return Ok(0);
        }
        if depth + 1 > BorderValue::DEEPEST {
            return Err(shape_err(
                path,
                format!("nesting depth at most {}", BorderValue::DEEPEST),
                "list nested too deeply",
            ));
        }
        let Type::List(vm_item_ty) = self.module.types[usize::from(vm_list_ty)] else {
            unreachable!("checked List shape has Type::List slot");
        };
        let len = items.len();
        let len_u32 = u32::try_from(len).map_err(|_| mem_err())?;
        self.charge(size_of::<ListSpan>() + len * size_of::<u64>())?;
        let start = u32::try_from(self.words.len()).map_err(|_| mem_err())?;
        let list_id = (self.lists.len() + 1) as u64;
        self.lists.push(ListSpan {
            start,
            len: len_u32,
        });
        let start_idx = self.words.len();
        self.words.resize(start_idx + len, 0);
        for (i, item) in items.iter().enumerate() {
            let item_path = format!("{path}[{i}]");
            let w = self.pack_item(vm_item_ty, item_shape, item, &item_path, depth + 1)?;
            self.words[start_idx + i] = w;
        }
        Ok(list_id)
    }

    fn pack_map(
        &mut self,
        vm_map_ty: u16,
        key_shape: u16,
        val_shape: u16,
        value: &Value,
        path: &str,
        depth: usize,
    ) -> Result<u64, CallError> {
        let Value::Map(entries) = value else {
            return Err(shape_err(path, "map", value.kind_name()));
        };
        if entries.is_empty() {
            return Ok(0);
        }
        if depth + 1 > BorderValue::DEEPEST {
            return Err(shape_err(
                path,
                format!("nesting depth at most {}", BorderValue::DEEPEST),
                "map nested too deeply",
            ));
        }
        let Type::Map(vm_key_ty, vm_val_ty) = self.module.types[usize::from(vm_map_ty)] else {
            unreachable!("checked Map shape has Type::Map slot");
        };
        let len = entries.len();
        let len_u32 = u32::try_from(len).map_err(|_| mem_err())?;
        self.charge(size_of::<MapSpan>() + len * 2 * size_of::<u64>())?;
        let keys_start = u32::try_from(self.words.len()).map_err(|_| mem_err())?;
        let values_start = keys_start.checked_add(len_u32).ok_or_else(mem_err)?;
        let map_id = (self.maps.len() + 1) as u64;
        self.maps.push(MapSpan {
            keys: keys_start,
            values: values_start,
            len: len_u32,
        });
        let k_idx = self.words.len();
        self.words.resize(k_idx + len * 2, 0);
        let v_idx = k_idx + len;

        let is_text_key = self.module.types[usize::from(vm_key_ty)] == Type::Text;
        let mut seen_ints: HashSet<u64> = HashSet::new();
        let mut seen_texts: HashSet<&str> = HashSet::new();

        for (i, (k, v)) in entries.iter().enumerate() {
            let key_path = format!("{path}<key {i}>");
            let kw = self.pack_shape(key_shape, k, &key_path, depth + 1)?[0];
            if is_text_key {
                let Value::Text(s) = k else {
                    unreachable!("pack_shape already validated text key");
                };
                if !seen_texts.insert(s.as_str()) {
                    return Err(shape_err(
                        &key_path,
                        "unique map keys",
                        format!("duplicate key `{s}`"),
                    ));
                }
            } else if !seen_ints.insert(kw) {
                return Err(shape_err(&key_path, "unique map keys", "duplicate key"));
            }
            let val_path = format!("{path}[{i}]");
            let vw = self.pack_item(vm_val_ty, val_shape, v, &val_path, depth + 1)?;
            self.words[k_idx + i] = kw;
            self.words[v_idx + i] = vw;
        }
        Ok(map_id)
    }

    fn finish(mut self) -> Result<Packed, CallError> {
        let mut table_spans = Vec::with_capacity(self.tables.len());
        let extra_words: usize = self
            .tables
            .iter()
            .map(|t| t.cols.iter().map(Vec::len).sum::<usize>())
            .sum();
        self.words.reserve(extra_words);
        for t in self.tables {
            let start = u32::try_from(self.words.len()).map_err(|_| mem_err())?;
            let width = u16::try_from(t.cols.len()).map_err(|_| mem_err())?;
            for col in t.cols {
                self.words.extend_from_slice(&col);
            }
            table_spans.push(TableSpan {
                start,
                rows: t.rows,
                width,
            });
        }
        Ok(Packed {
            words: self.words,
            texts: self.texts,
            text_ends: self.text_ends,
            lists: self.lists,
            maps: self.maps,
            tables: table_spans,
            types: self.types,
            field_types: self.field_types,
            roots: self.roots,
        })
    }
}

/// Validates and packs Rust arguments for `export` into a [`Packed`] block.
pub(crate) fn pack_args(
    module: &Checked,
    export: &Exported,
    args: &[Value],
    memory_limit: usize,
) -> Result<Packed, CallError> {
    if args.len() != export.inputs.len() {
        return Err(CallError::WrongArity {
            function: export.name.clone(),
            expected: export.inputs.len(),
            got: args.len(),
        });
    }
    let start = &module.starts[export.start as usize];
    let func = &module.funcs[start.func as usize];
    let input_types = &func.regs[..usize::from(func.inputs)];

    let mut builder = Builder::new(module, memory_limit);
    builder.charge(input_types.len() * (size_of::<u64>() + size_of::<u16>()))?;
    builder.roots.reserve(input_types.len());
    for &ty in input_types {
        let local = builder.register_type(ty, 0)?;
        builder.roots.push(local);
    }
    builder.words.resize(input_types.len(), 0);

    let mut cursor = 0usize;
    for ((param_name, shape_idx), arg) in export.inputs.iter().zip(args) {
        let words = builder.pack_shape(*shape_idx, arg, param_name, 0)?;
        for w in words {
            builder.words[cursor] = w;
            cursor += 1;
        }
    }
    builder.finish()
}

// ============================================================================
// Unpacking: Packed -> Result<Value, CallError>
// ============================================================================

struct Unpacker<'a> {
    module: &'a Checked,
    packed: &'a Packed,
    /// Maps VM record index -> packed table index (if present in this `Packed` block).
    rec_to_table: Vec<Option<u16>>,
    left: usize,
}

impl<'a> Unpacker<'a> {
    fn new(
        module: &'a Checked,
        packed: &'a Packed,
        out_types: &[u16],
        memory: usize,
    ) -> Result<Self, CallError> {
        if packed.roots.len() != out_types.len() || packed.roots.len() > packed.words.len() {
            return Err(internal_bug());
        }
        // Build mapping from VM record indices to `packed.tables` indices by walking root types.
        let mut rec_to_table: Vec<Option<u16>> = vec![None; module.records.len()];
        let mut field_starts = Vec::with_capacity(packed.tables.len());
        let mut cur = 0usize;
        for t in &packed.tables {
            field_starts.push(cur);
            cur = cur
                .checked_add(usize::from(t.width))
                .ok_or_else(internal_bug)?;
        }
        let mut stack: Vec<(u16, u16)> = out_types
            .iter()
            .copied()
            .zip(packed.roots.iter().copied())
            .collect();
        let mut visited: HashSet<(u16, u16)> = HashSet::new();
        while let Some((vm_ty, p_ty)) = stack.pop() {
            if !visited.insert((vm_ty, p_ty)) {
                continue;
            }
            let Some(&p_kind) = packed.types.get(usize::from(p_ty)) else {
                return Err(internal_bug());
            };
            match (module.types[usize::from(vm_ty)], p_kind) {
                (Type::Opt(vi), PackedType::Opt(pi)) | (Type::List(vi), PackedType::List(pi)) => {
                    stack.push((vi, pi));
                }
                (Type::Map(vk, vv), PackedType::Map(pk, pv)) => {
                    stack.push((vk, pk));
                    stack.push((vv, pv));
                }
                (Type::Record(vrec), PackedType::Record(ptab)) => {
                    rec_to_table[usize::from(vrec)] = Some(ptab);
                    let fields = &module.records[usize::from(vrec)].fields;
                    let start = *field_starts
                        .get(usize::from(ptab))
                        .ok_or_else(internal_bug)?;
                    for (f, &vf) in fields.iter().enumerate() {
                        let pf = *packed.field_types.get(start + f).ok_or_else(internal_bug)?;
                        stack.push((vf, pf));
                    }
                }
                _ => {}
            }
        }
        Ok(Self {
            module,
            packed,
            rec_to_table,
            left: memory.checked_sub(packed.bytes()).ok_or_else(mem_err)?,
        })
    }

    // Names come from the module, so a short packed list can become many large Rust strings.
    fn charge(&mut self, bytes: usize) -> Result<(), CallError> {
        self.left = self.left.checked_sub(bytes).ok_or_else(mem_err)?;
        Ok(())
    }

    fn read_text(&mut self, handle: u64) -> Result<String, CallError> {
        if handle == 0 {
            return Ok(String::new());
        }
        let idx = usize::try_from(handle).map_err(|_| internal_bug())?;
        let start = *self
            .packed
            .text_ends
            .get(idx - 1)
            .ok_or_else(internal_bug)? as usize;
        let end = *self.packed.text_ends.get(idx).ok_or_else(internal_bug)? as usize;
        let slice = self.packed.texts.get(start..end).ok_or_else(internal_bug)?;
        let text = std::str::from_utf8(slice).map_err(|_| internal_bug())?;
        self.charge(text.len())?;
        Ok(text.to_owned())
    }

    fn read_row(&self, vm_rec: u16, handle: u64) -> Result<Vec<u64>, CallError> {
        let width = self.module.records[usize::from(vm_rec)].fields.len();
        if handle == 0 {
            return Err(internal_bug());
        }
        let ptab = self.rec_to_table[usize::from(vm_rec)].ok_or_else(internal_bug)?;
        let span = self
            .packed
            .tables
            .get(usize::from(ptab))
            .ok_or_else(internal_bug)?;
        let row = usize::try_from(handle - 1).map_err(|_| internal_bug())?;
        if row >= span.rows as usize || usize::from(span.width) != width {
            return Err(internal_bug());
        }
        let rows = span.rows as usize;
        let base = span.start as usize;
        let mut out = Vec::with_capacity(width);
        for col in 0..width {
            let word = *self
                .packed
                .words
                .get(base + col * rows + row)
                .ok_or_else(internal_bug)?;
            out.push(word);
        }
        Ok(out)
    }

    fn unpack_shape(
        &mut self,
        shape_idx: u16,
        slots: &[u64],
        depth: usize,
    ) -> Result<Value, CallError> {
        if depth > BorderValue::DEEPEST {
            return Err(CallError::DepthLimit(Failure {
                bug: Bug::Depth,
                places: Vec::new(),
            }));
        }
        let shape = &self.module.shapes[usize::from(shape_idx)];
        match &shape.is {
            Is::Plain(name) => self.unpack_plain(name, shape.slots[0], slots[0]),
            Is::Maybe(inner) => {
                if shape.slots.len() == 1 {
                    let w = slots[0];
                    if w == 0 {
                        Ok(Value::Nil)
                    } else {
                        let raw = if w == SOME_ZERO { 0 } else { w };
                        self.unpack_shape(*inner, &[raw], depth)
                    }
                } else if slots[0] == 0 {
                    Ok(Value::Nil)
                } else {
                    self.unpack_shape(*inner, &slots[1..], depth + 1)
                }
            }
            Is::List(item_shape) => {
                let handle = slots[0];
                if handle == 0 {
                    return Ok(Value::List(Vec::new()));
                }
                let idx = usize::try_from(handle - 1).map_err(|_| internal_bug())?;
                let span = self.packed.lists.get(idx).ok_or_else(internal_bug)?;
                let Type::List(vm_item_ty) = self.module.types[usize::from(shape.slots[0])] else {
                    return Err(internal_bug());
                };
                let start = span.start as usize;
                let end = start
                    .checked_add(span.len as usize)
                    .ok_or_else(internal_bug)?;
                let slice = self.packed.words.get(start..end).ok_or_else(internal_bug)?;
                self.charge(slice.len().saturating_mul(size_of::<Value>()))?;
                let mut items = Vec::with_capacity(slice.len());
                for &w in slice {
                    items.push(self.unpack_item(vm_item_ty, *item_shape, w, depth + 1)?);
                }
                Ok(Value::List(items))
            }
            Is::Map(key_shape, val_shape) => {
                let handle = slots[0];
                if handle == 0 {
                    return Ok(Value::Map(Vec::new()));
                }
                let idx = usize::try_from(handle - 1).map_err(|_| internal_bug())?;
                let span = self.packed.maps.get(idx).ok_or_else(internal_bug)?;
                let Type::Map(_, vm_val_ty) = self.module.types[usize::from(shape.slots[0])] else {
                    return Err(internal_bug());
                };
                let len = span.len as usize;
                let ks = self
                    .packed
                    .words
                    .get(span.keys as usize..span.keys as usize + len)
                    .ok_or_else(internal_bug)?;
                let vs = self
                    .packed
                    .words
                    .get(span.values as usize..span.values as usize + len)
                    .ok_or_else(internal_bug)?;
                self.charge(len.saturating_mul(size_of::<(Value, Value)>()))?;
                let mut entries = Vec::with_capacity(len);
                for (&kw, &vw) in ks.iter().zip(vs) {
                    let k = self.unpack_shape(*key_shape, &[kw], depth + 1)?;
                    let v = self.unpack_item(vm_val_ty, *val_shape, vw, depth + 1)?;
                    entries.push((k, v));
                }
                Ok(Value::Map(entries))
            }
            Is::Record { fields, .. } => {
                let Type::Record(vm_rec) = self.module.types[usize::from(shape.slots[0])] else {
                    return Err(internal_bug());
                };
                let row = self.read_row(vm_rec, slots[0])?;
                let mut map = BTreeMap::new();
                let mut cursor = 0usize;
                for field in fields {
                    let width = self.module.shapes[usize::from(field.shape)].slots.len();
                    let val =
                        self.unpack_shape(field.shape, &row[cursor..cursor + width], depth + 1)?;
                    self.charge(field.name.len() + size_of::<(String, Value)>())?;
                    map.insert(field.name.clone(), val);
                    cursor += width;
                }
                Ok(Value::Record(map))
            }
            Is::Enum { cases, .. } => {
                let (case, values, _) = self.unpack_enum(shape, cases, false, slots, depth)?;
                Ok(Value::Enum { case, values })
            }
        }
    }

    fn unpack_enum(
        &mut self,
        shape: &Shape,
        cases: &[drip_code::Case],
        read_error_msg: bool,
        slots: &[u64],
        depth: usize,
    ) -> Result<(String, Vec<Value>, Option<String>), CallError> {
        let owned_row;
        let enum_slots = match shape.slots.as_slice() {
            [only] => match self.module.types[usize::from(*only)] {
                Type::Record(vm_rec) => {
                    owned_row = self.read_row(vm_rec, slots[0])?;
                    owned_row.as_slice()
                }
                _ => slots,
            },
            _ => slots,
        };
        let inner_depth = depth + 1;
        if inner_depth > BorderValue::DEEPEST {
            return Err(CallError::DepthLimit(Failure {
                bug: Bug::Depth,
                places: Vec::new(),
            }));
        }
        let case_idx = usize::try_from(enum_slots[0]).map_err(|_| internal_bug())?;
        let case_def = cases.get(case_idx).ok_or_else(internal_bug)?;
        let message = if read_error_msg {
            let msg_word = *enum_slots.get(1).ok_or_else(internal_bug)?;
            if msg_word == 0 {
                None
            } else {
                let raw = if msg_word == SOME_ZERO { 0 } else { msg_word };
                Some(self.read_text(raw)?)
            }
        } else {
            None
        };
        self.charge(case_def.name.len() + case_def.values.len() * size_of::<Value>())?;
        let mut values = Vec::with_capacity(case_def.values.len());
        let mut scratch = Vec::new();
        for part in &case_def.values {
            scratch.clear();
            for &slot in &part.slots {
                scratch.push(*enum_slots.get(usize::from(slot)).ok_or_else(internal_bug)?);
            }
            values.push(self.unpack_shape(part.shape, &scratch, inner_depth)?);
        }
        Ok((case_def.name.clone(), values, message))
    }

    fn unpack_plain(&mut self, name: &str, vm_ty: u16, word: u64) -> Result<Value, CallError> {
        match name {
            "int" => Ok(Value::Int(word.cast_signed())),
            "num" => Ok(Value::Num(f64::from_bits(word))),
            "bool" => Ok(Value::Bool(word != 0)),
            "text" => Ok(Value::Text(self.read_text(word)?)),
            "date" => Ok(Value::Date(word.cast_signed())),
            "time" => Ok(Value::Time(word.cast_signed())),
            "duration" => Ok(Value::Duration(word.cast_signed())),
            _ => match self.module.types[usize::from(vm_ty)] {
                Type::Int => Ok(Value::Int(word.cast_signed())),
                Type::Num => Ok(Value::Num(f64::from_bits(word))),
                Type::Bool => Ok(Value::Bool(word != 0)),
                Type::Text => Ok(Value::Text(self.read_text(word)?)),
                _ => Err(internal_bug()),
            },
        }
    }

    fn unpack_item(
        &mut self,
        vm_item_ty: u16,
        item_shape: u16,
        word: u64,
        depth: usize,
    ) -> Result<Value, CallError> {
        let slots = &self.module.shapes[usize::from(item_shape)].slots;
        if slots.len() == 1 {
            self.unpack_shape(item_shape, &[word], depth)
        } else {
            let Type::Record(tuple_rec) = self.module.types[usize::from(vm_item_ty)] else {
                return Err(internal_bug());
            };
            let row = self.read_row(tuple_rec, word)?;
            self.unpack_shape(item_shape, &row, depth + 1)
        }
    }
}

fn internal_bug() -> CallError {
    CallError::Bug(Failure {
        bug: Bug::Stop(0),
        places: Vec::new(),
    })
}

/// Unpacks the `worker.gave` [`Packed`] block of `export` into a Rust [`Value`] or [`CallError::Failed`].
pub(crate) fn unpack_result(
    module: &Checked,
    export: &Exported,
    packed: &Packed,
    memory: usize,
) -> Result<Value, CallError> {
    let start = &module.starts[export.start as usize];
    let func = &module.funcs[start.func as usize];
    let gave_effect = func
        .code
        .iter()
        .filter(|ins| ins.op == drip_code::Op::Ask)
        .find_map(|ins| {
            let eff = module.effects.get(ins.k as usize)?;
            (eff.name == drip_code::needs::WORKER_GAVE).then_some(eff)
        })
        .ok_or_else(internal_bug)?;

    let mut unpacker = Unpacker::new(module, packed, &gave_effect.inputs, memory)?;
    let root_words = &packed.words[..packed.roots.len()];

    match export.error {
        None => match export.result {
            None => Ok(Value::Nil),
            Some(res_shape) => unpacker.unpack_shape(res_shape, root_words, 0),
        },
        Some(err_shape_idx) => {
            let err_shape = &module.shapes[usize::from(err_shape_idx)];
            let err_width = err_shape.slots.len();
            let failed = *root_words.first().ok_or_else(internal_bug)? != 0;
            if failed {
                let Is::Enum { name, error, cases } = &err_shape.is else {
                    return Err(internal_bug());
                };
                let (case, values, message) = unpacker.unpack_enum(
                    err_shape,
                    cases,
                    *error,
                    &root_words[1..1 + err_width],
                    0,
                )?;
                Err(CallError::Failed(DripError {
                    kind: name.clone(),
                    case,
                    values,
                    message,
                }))
            } else {
                match export.result {
                    None => Ok(Value::Nil),
                    Some(res_shape) => {
                        unpacker.unpack_shape(res_shape, &root_words[1 + err_width..], 0)
                    }
                }
            }
        }
    }
}
