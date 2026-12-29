//! Packs and unpacks values for workers in column-oriented [`Packed`] blocks instead of a `Value` tree.
//! Numbers, handles and record columns go into one `Vec<u64>` and all texts into a second `Vec<u8>`.
#![forbid(unsafe_code)]

use crate::Vm;
use crate::heap::{HandleMap, Heap, Kind, SOME_ZERO};
use crate::place;
use drip_code::border::Value;
use drip_code::pack::{ListSpan, MapSpan, Packed, PackedType, TableSpan};
use drip_code::{Bug, Type, fits};
use std::collections::HashSet;

impl Vm {
    /// Packs `values` (matching `types`) into a [`Packed`] block whose size stays within `limit` bytes.
    /// Fails with [`Bug::Depth`] if nesting exceeds [`Value::DEEPEST`] or [`Bug::Memory`] if it exceeds `limit`.
    pub(crate) fn pack_values(
        &self,
        values: &[u64],
        types: &[u16],
        limit: usize,
    ) -> Result<Packed, Bug> {
        let mut packer = Packer::new(&self.heap, limit);
        packer.pack_roots(values, types)?;
        packer.finish()
    }

    /// Validates `packed` against `types` without modifying the heap, then unpacks it in bulk.
    /// Returns `None` (leaving the heap unchanged) if `packed` is damaged or doesn't fit `types`.
    pub(crate) fn unpack_values(&mut self, packed: &Packed, types: &[u16]) -> Option<Vec<u64>> {
        self.unpack_inputs(packed, types).ok()
    }

    /// On allocation failure a bounded worker discards the VM, including any incomplete rows.
    pub(crate) fn unpack_inputs(
        &mut self,
        packed: &Packed,
        types: &[u16],
    ) -> Result<Vec<u64>, Bug> {
        let plan = self.validate_packed(packed, types).ok_or(Bug::Stop(0))?;
        self.heap.epoch = 0;
        self.unpack_plan(packed, &plan)
    }
}

// ============================================================================
// Packing (Heap -> Packed)
// ============================================================================

struct TableBuf {
    /// One `Vec<u64>` per field column, flattened into `Packed::words` on `finish`.
    cols: Vec<Vec<u64>>,
    rows: u32,
}

struct Packer<'a> {
    heap: &'a Heap,
    limit: usize,
    /// Running byte count of everything committed so far (checked against `limit`).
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
    /// Maps VM type index -> local `Packed::types` index.
    type_map: Vec<u16>,
    /// Maps VM record index -> local `Packed::tables` index.
    rec_map: Vec<u16>,
    /// Cached per VM record: whether every field is a leaf (no nested list/map/record/opt-of-container).
    rec_flat: Vec<Option<bool>>,
}

const UNMAPPED: u16 = u16::MAX;

impl<'a> Packer<'a> {
    fn new(heap: &'a Heap, limit: usize) -> Self {
        Self {
            heap,
            limit,
            bytes: size_of::<u32>(), // text_ends[0]
            words: Vec::new(),
            texts: Vec::new(),
            text_ends: vec![0],
            lists: Vec::new(),
            maps: Vec::new(),
            tables: Vec::new(),
            types: Vec::new(),
            field_types: Vec::new(),
            roots: Vec::new(),
            type_map: vec![UNMAPPED; heap.types.len()],
            rec_map: vec![UNMAPPED; heap.tables.len()],
            rec_flat: vec![None; heap.tables.len()],
        }
    }

    #[inline]
    fn charge(&mut self, more: usize) -> Result<(), Bug> {
        self.bytes = self
            .bytes
            .checked_add(more)
            .filter(|&b| b <= self.limit)
            .ok_or(Bug::Memory)?;
        Ok(())
    }

    /// Registers `vm_ty` (and any nested types/records) in `self.types` and returns its local index.
    fn register_type(&mut self, vm_ty: u16, depth: usize) -> Result<u16, Bug> {
        if depth > Value::DEEPEST + 16 {
            return Err(Bug::Depth);
        }
        let mapped = self.type_map[usize::from(vm_ty)];
        if mapped != UNMAPPED {
            return Ok(mapped);
        }
        let local = u16::try_from(self.types.len()).map_err(|_| Bug::Memory)?;
        self.charge(size_of::<PackedType>())?;
        // Reserve the slot before recursing so self-referential record types terminate.
        self.type_map[usize::from(vm_ty)] = local;
        self.types.push(PackedType::Int);
        let pty = match self.heap.types[usize::from(vm_ty)] {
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

    fn register_record(&mut self, vm_rec: u16, depth: usize) -> Result<u16, Bug> {
        let mapped = self.rec_map[usize::from(vm_rec)];
        if mapped != UNMAPPED {
            return Ok(mapped);
        }
        let local = u16::try_from(self.tables.len()).map_err(|_| Bug::Memory)?;
        let table = &self.heap.tables[usize::from(vm_rec)];
        let width = table.width;
        self.charge(size_of::<TableSpan>() + width * size_of::<u16>())?;
        self.rec_map[usize::from(vm_rec)] = local;
        self.tables.push(TableBuf {
            cols: (0..width).map(|_| Vec::new()).collect(),
            rows: 0,
        });
        // Reserve field_types slots in table order before recursing so tables stay contiguous in `field_types`.
        let ft_start = self.field_types.len();
        self.field_types.resize(ft_start + width, 0);
        for f in 0..width {
            let fty = self.heap.field_types[table.first + f];
            let local_fty = self.register_type(fty, depth + 1)?;
            self.field_types[ft_start + f] = local_fty;
        }
        Ok(local)
    }

    fn is_flat_record(&mut self, vm_rec: u16) -> bool {
        if let Some(flat) = self.rec_flat[usize::from(vm_rec)] {
            return flat;
        }
        let table = &self.heap.tables[usize::from(vm_rec)];
        let flat = (0..table.width).all(|f| {
            let mut ty = self.heap.field_types[table.first + f];
            loop {
                match self.heap.types[usize::from(ty)] {
                    Type::Int | Type::Num | Type::Bool | Type::Text | Type::Scope(_) => break true,
                    Type::Opt(inner) => ty = inner,
                    Type::List(_) | Type::Map(..) | Type::Record(_) | Type::Func(_) => break false,
                }
            }
        });
        self.rec_flat[usize::from(vm_rec)] = Some(flat);
        flat
    }

    fn pack_roots(&mut self, values: &[u64], types: &[u16]) -> Result<(), Bug> {
        debug_assert_eq!(values.len(), types.len());
        self.charge(values.len() * (size_of::<u64>() + size_of::<u16>()))?;
        self.roots.reserve(types.len());
        for &ty in types {
            let local = self.register_type(ty, 0)?;
            self.roots.push(local);
        }
        // Reserve root slots at the start of `words`.
        self.words.resize(values.len(), 0);
        for (i, (&val, &ty)) in values.iter().zip(types).enumerate() {
            self.words[i] = self.pack_one(val, ty, 0)?;
        }
        Ok(())
    }

    #[inline]
    fn pack_text(&mut self, handle: u64) -> Result<u64, Bug> {
        if handle == 0 {
            return Ok(0);
        }
        let bytes = &self.heap.texts[place(handle)];
        if bytes.is_empty() {
            return Ok(0);
        }
        self.charge(bytes.len() + size_of::<u32>())?;
        let new_end = self
            .texts
            .len()
            .checked_add(bytes.len())
            .and_then(|n| u32::try_from(n).ok())
            .ok_or(Bug::Memory)?;
        self.texts.extend_from_slice(bytes);
        self.text_ends.push(new_end);
        Ok((self.text_ends.len() - 1) as u64)
    }

    fn pack_one(&mut self, value: u64, ty: u16, depth: usize) -> Result<u64, Bug> {
        if depth > Value::DEEPEST {
            return Err(Bug::Depth);
        }
        match self.heap.types[usize::from(ty)] {
            Type::Int | Type::Num | Type::Bool | Type::Scope(_) => Ok(value),
            Type::Func(_) => {
                // `0` is `nil`; a non-zero function encodes as `1`, which unpack refuses (matching `Value::Record([])`).
                Ok(u64::from(value != 0))
            }
            Type::Text => self.pack_text(value),
            Type::Opt(_) if value == 0 => Ok(0),
            Type::Opt(inner) => {
                let raw = some(value);
                // Match `value.rs`: `SOME_ZERO` of `Record`, `Func`, or nested `Opt` converts to `Value::Nil` -> `0`.
                if raw == 0
                    && matches!(
                        self.heap.types[usize::from(inner)],
                        Type::Record(_) | Type::Func(_) | Type::Opt(_)
                    )
                {
                    return Ok(0);
                }
                let packed = self.pack_one(raw, inner, depth)?;
                Ok(if packed == 0 { SOME_ZERO } else { packed })
            }
            Type::List(item_ty) => self.pack_list(value, item_ty, depth),
            Type::Map(k_ty, v_ty) => self.pack_map(value, k_ty, v_ty, depth),
            Type::Record(_) if value == 0 => Ok(0),
            Type::Record(rec) => self.pack_single_row(rec, value, depth),
        }
    }

    fn pack_list(&mut self, handle: u64, item_ty: u16, depth: usize) -> Result<u64, Bug> {
        if handle == 0 {
            return Ok(0);
        }
        let items = &self.heap.lists[place(handle)].items;
        let len = items.len();
        if len == 0 {
            return Ok(0);
        }
        if depth + 1 > Value::DEEPEST {
            return Err(Bug::Depth);
        }
        let len_u32 = u32::try_from(len).map_err(|_| Bug::Memory)?;
        self.charge(size_of::<ListSpan>() + len * size_of::<u64>())?;
        let start = u32::try_from(self.words.len()).map_err(|_| Bug::Memory)?;
        let list_id = (self.lists.len() + 1) as u64;
        self.lists.push(ListSpan {
            start,
            len: len_u32,
        });

        match self.heap.types[usize::from(item_ty)] {
            // Fast path: plain scalar list -> single bulk copy.
            Type::Int | Type::Num | Type::Bool | Type::Scope(_) => {
                self.words.extend_from_slice(items);
            }
            // Fast path: list of texts -> pre-check budget & 32-bit end offset, then pack tightly.
            Type::Text => {
                let mut total_text_bytes = 0usize;
                let mut non_empty = 0usize;
                for &h in items {
                    if h != 0 {
                        let l = self.heap.texts[place(h)].len();
                        if l > 0 {
                            total_text_bytes =
                                total_text_bytes.checked_add(l).ok_or(Bug::Memory)?;
                            non_empty += 1;
                        }
                    }
                }
                self.charge(
                    non_empty
                        .checked_mul(size_of::<u32>())
                        .and_then(|n| n.checked_add(total_text_bytes))
                        .ok_or(Bug::Memory)?,
                )?;
                self.texts
                    .len()
                    .checked_add(total_text_bytes)
                    .and_then(|n| u32::try_from(n).ok())
                    .ok_or(Bug::Memory)?;
                self.texts.reserve(total_text_bytes);
                self.text_ends.reserve(non_empty);
                self.words.reserve(len);
                for &h in items {
                    self.words.push(append_text_unchecked(
                        self.heap,
                        h,
                        &mut self.texts,
                        &mut self.text_ends,
                    ));
                }
            }
            // Fast path: list of records -> pack whole columns
            Type::Record(rec) => {
                let start_idx = self.words.len();
                self.words.resize(start_idx + len, 0);
                self.pack_rows_batch(rec, items, start_idx, depth + 1)?;
            }
            // General path (nested lists, maps, opts, funcs).
            _ => {
                let start_idx = self.words.len();
                self.words.resize(start_idx + len, 0);
                for i in 0..len {
                    let v = self.heap.lists[place(handle)].items[i];
                    self.words[start_idx + i] = self.pack_one(v, item_ty, depth + 1)?;
                }
            }
        }
        Ok(list_id)
    }

    fn pack_map(&mut self, handle: u64, k_ty: u16, v_ty: u16, depth: usize) -> Result<u64, Bug> {
        if handle == 0 {
            return Ok(0);
        }
        let map = &self.heap.maps[place(handle)];
        let len = map.keys.len();
        if len == 0 {
            return Ok(0);
        }
        if depth + 1 > Value::DEEPEST {
            return Err(Bug::Depth);
        }
        let len_u32 = u32::try_from(len).map_err(|_| Bug::Memory)?;
        self.charge(size_of::<MapSpan>() + len * 2 * size_of::<u64>())?;
        let keys_start = u32::try_from(self.words.len()).map_err(|_| Bug::Memory)?;
        let values_start = keys_start.checked_add(len_u32).ok_or(Bug::Memory)?;
        let map_id = (self.maps.len() + 1) as u64;
        self.maps.push(MapSpan {
            keys: keys_start,
            values: values_start,
            len: len_u32,
        });
        let k_idx = self.words.len();
        self.words.resize(k_idx + len * 2, 0);
        let v_idx = k_idx + len;

        // Pack keys
        match self.heap.types[usize::from(k_ty)] {
            Type::Int | Type::Bool => {
                self.words[k_idx..v_idx].copy_from_slice(&self.heap.maps[place(handle)].keys);
            }
            Type::Text => {
                for i in 0..len {
                    let k = self.heap.maps[place(handle)].keys[i];
                    self.words[k_idx + i] = self.pack_text(k)?;
                }
            }
            _ => {
                for i in 0..len {
                    let k = self.heap.maps[place(handle)].keys[i];
                    self.words[k_idx + i] = self.pack_one(k, k_ty, depth + 1)?;
                }
            }
        }
        // Pack values
        match self.heap.types[usize::from(v_ty)] {
            Type::Int | Type::Num | Type::Bool | Type::Scope(_) => {
                self.words[v_idx..v_idx + len]
                    .copy_from_slice(&self.heap.maps[place(handle)].values);
            }
            Type::Record(rec) => {
                let vals = &self.heap.maps[place(handle)].values;
                self.pack_rows_batch(rec, vals, v_idx, depth + 1)?;
            }
            _ => {
                for i in 0..len {
                    let v = self.heap.maps[place(handle)].values[i];
                    self.words[v_idx + i] = self.pack_one(v, v_ty, depth + 1)?;
                }
            }
        }
        Ok(map_id)
    }

    fn pack_single_row(&mut self, rec: u16, row: u64, depth: usize) -> Result<u64, Bug> {
        if depth + 1 > Value::DEEPEST && self.heap.tables[usize::from(rec)].width > 0 {
            return Err(Bug::Depth);
        }
        let packed_rec = self.rec_map[usize::from(rec)] as usize;
        let table = &self.heap.tables[usize::from(rec)];
        let (first, width) = (table.first, table.width);
        self.charge(width * size_of::<u64>())?;
        let row_at = place(row);
        let packed_row = self.tables[packed_rec]
            .rows
            .checked_add(1)
            .ok_or(Bug::Memory)?;
        self.tables[packed_rec].rows = packed_row;
        // Reserve one slot in each column so nested recursion on the same record type stays aligned.
        let slot = (packed_row - 1) as usize;
        for col in self.tables[packed_rec].cols.iter_mut().take(width) {
            col.push(0);
        }
        for f in 0..width {
            let fty = self.heap.field_types[first + f];
            let fval = self.heap.columns[first + f][row_at];
            let packed = self.pack_one(fval, fty, depth + 1)?;
            self.tables[packed_rec].cols[f][slot] = packed;
        }
        Ok(u64::from(packed_row))
    }

    /// Packs a batch of record handles (`src_rows`, which may include `0` for `NoRow`) column by column,
    /// writing the resulting packed row handles into `self.words[dst_start..dst_start + src_rows.len()]`.
    fn pack_rows_batch(
        &mut self,
        rec: u16,
        src_rows: &[u64],
        dst_start: usize,
        depth: usize,
    ) -> Result<(), Bug> {
        let table = &self.heap.tables[usize::from(rec)];
        let (first, width) = (table.first, table.width);
        let packed_rec = self.rec_map[usize::from(rec)] as usize;

        // Check whether any row is `0` (`NoRow`) and whether non-zero rows are strictly contiguous.
        let mut non_zero = 0usize;
        let mut contiguous = !src_rows.is_empty() && src_rows[0] != 0;
        let first_row = if contiguous { place(src_rows[0]) } else { 0 };
        for (i, &r) in src_rows.iter().enumerate() {
            if r != 0 {
                non_zero += 1;
                if contiguous && place(r) != first_row + i {
                    contiguous = false;
                }
            } else {
                contiguous = false;
            }
        }
        if non_zero == 0 {
            return Ok(());
        }
        if depth + 1 > Value::DEEPEST && width > 0 {
            return Err(Bug::Depth);
        }

        self.charge(
            non_zero
                .checked_mul(width * size_of::<u64>())
                .ok_or(Bug::Memory)?,
        )?;
        let base_row = self.tables[packed_rec].rows;
        let new_rows = base_row
            .checked_add(u32::try_from(non_zero).map_err(|_| Bug::Memory)?)
            .ok_or(Bug::Memory)?;
        self.tables[packed_rec].rows = new_rows;
        let col_start = base_row as usize;

        // Write packed row handles into `self.words[dst_start..]` and gather non-zero row indices if needed.
        let gathered: Vec<usize>;
        let rows_slice: Option<&[usize]> = if non_zero == src_rows.len() {
            for i in 0..non_zero {
                self.words[dst_start + i] = u64::from(base_row) + 1 + i as u64;
            }
            if contiguous {
                None
            } else {
                gathered = src_rows.iter().map(|&r| place(r)).collect();
                Some(&gathered)
            }
        } else {
            let mut next = u64::from(base_row) + 1;
            let mut idx = Vec::with_capacity(non_zero);
            for (i, &r) in src_rows.iter().enumerate() {
                if r != 0 {
                    self.words[dst_start + i] = next;
                    next += 1;
                    idx.push(place(r));
                }
            }
            gathered = idx;
            Some(&gathered)
        };

        // Pre-size all columns for this batch (needed before recursing if `rec` is self-referential).
        let is_flat = self.is_flat_record(rec);
        if !is_flat {
            for col in self.tables[packed_rec].cols.iter_mut().take(width) {
                col.resize(col_start + non_zero, 0);
            }
        }

        for f in 0..width {
            let fty = self.heap.field_types[first + f];
            let src_col = &self.heap.columns[first + f];
            match self.heap.types[usize::from(fty)] {
                Type::Int | Type::Num | Type::Bool | Type::Scope(_) => {
                    let dst = &mut self.tables[packed_rec].cols[f];
                    if is_flat {
                        dst.reserve(non_zero);
                        match rows_slice {
                            None => {
                                dst.extend_from_slice(&src_col[first_row..first_row + non_zero])
                            }
                            Some(rows) => dst.extend(rows.iter().map(|&r| src_col[r])),
                        }
                    } else {
                        match rows_slice {
                            None => dst[col_start..col_start + non_zero]
                                .copy_from_slice(&src_col[first_row..first_row + non_zero]),
                            Some(rows) => {
                                for (i, &r) in rows.iter().enumerate() {
                                    dst[col_start + i] = src_col[r];
                                }
                            }
                        }
                    }
                }
                Type::Text => {
                    // Pre-size `texts` and `text_ends` in one pass to avoid repeated reallocs.
                    let mut total_bytes = 0usize;
                    let mut non_empty = 0usize;
                    match rows_slice {
                        None => {
                            for &t in &src_col[first_row..first_row + non_zero] {
                                if t != 0 {
                                    let l = self.heap.texts[place(t)].len();
                                    if l > 0 {
                                        total_bytes =
                                            total_bytes.checked_add(l).ok_or(Bug::Memory)?;
                                        non_empty += 1;
                                    }
                                }
                            }
                        }
                        Some(rows) => {
                            for &r in rows {
                                let t = src_col[r];
                                if t != 0 {
                                    let l = self.heap.texts[place(t)].len();
                                    if l > 0 {
                                        total_bytes =
                                            total_bytes.checked_add(l).ok_or(Bug::Memory)?;
                                        non_empty += 1;
                                    }
                                }
                            }
                        }
                    }
                    self.charge(
                        non_empty
                            .checked_mul(size_of::<u32>())
                            .and_then(|n| n.checked_add(total_bytes))
                            .ok_or(Bug::Memory)?,
                    )?;
                    let final_end = self
                        .texts
                        .len()
                        .checked_add(total_bytes)
                        .and_then(|n| u32::try_from(n).ok())
                        .ok_or(Bug::Memory)?;
                    let _ = final_end;
                    self.texts.reserve(total_bytes);
                    self.text_ends.reserve(non_empty);
                    let dst = &mut self.tables[packed_rec].cols[f];
                    if is_flat {
                        dst.reserve(non_zero);
                        match rows_slice {
                            None => {
                                for &t in &src_col[first_row..first_row + non_zero] {
                                    dst.push(append_text_unchecked(
                                        self.heap,
                                        t,
                                        &mut self.texts,
                                        &mut self.text_ends,
                                    ));
                                }
                            }
                            Some(rows) => {
                                for &r in rows {
                                    dst.push(append_text_unchecked(
                                        self.heap,
                                        src_col[r],
                                        &mut self.texts,
                                        &mut self.text_ends,
                                    ));
                                }
                            }
                        }
                    } else {
                        match rows_slice {
                            None => {
                                for (i, &t) in
                                    src_col[first_row..first_row + non_zero].iter().enumerate()
                                {
                                    dst[col_start + i] = append_text_unchecked(
                                        self.heap,
                                        t,
                                        &mut self.texts,
                                        &mut self.text_ends,
                                    );
                                }
                            }
                            Some(rows) => {
                                for (i, &r) in rows.iter().enumerate() {
                                    dst[col_start + i] = append_text_unchecked(
                                        self.heap,
                                        src_col[r],
                                        &mut self.texts,
                                        &mut self.text_ends,
                                    );
                                }
                            }
                        }
                    }
                }
                _ => {
                    if is_flat {
                        // Opt of scalar/text
                        self.tables[packed_rec].cols[f].reserve(non_zero);
                        match rows_slice {
                            None => {
                                for i in 0..non_zero {
                                    let v = self.heap.columns[first + f][first_row + i];
                                    let p = self.pack_one(v, fty, depth + 1)?;
                                    self.tables[packed_rec].cols[f].push(p);
                                }
                            }
                            Some(rows) => {
                                for &r in rows {
                                    let v = self.heap.columns[first + f][r];
                                    let p = self.pack_one(v, fty, depth + 1)?;
                                    self.tables[packed_rec].cols[f].push(p);
                                }
                            }
                        }
                    } else {
                        match rows_slice {
                            None => {
                                for i in 0..non_zero {
                                    let v = self.heap.columns[first + f][first_row + i];
                                    let p = self.pack_one(v, fty, depth + 1)?;
                                    self.tables[packed_rec].cols[f][col_start + i] = p;
                                }
                            }
                            Some(rows) => {
                                for (i, &r) in rows.iter().enumerate() {
                                    let v = self.heap.columns[first + f][r];
                                    let p = self.pack_one(v, fty, depth + 1)?;
                                    self.tables[packed_rec].cols[f][col_start + i] = p;
                                }
                            }
                        }
                    }
                }
            }
        }
        Ok(())
    }

    fn finish(mut self) -> Result<Packed, Bug> {
        let mut table_spans = Vec::with_capacity(self.tables.len());
        let extra_words: usize = self
            .tables
            .iter()
            .map(|t| t.cols.iter().map(Vec::len).sum::<usize>())
            .sum();
        self.words.reserve(extra_words);
        for t in self.tables {
            let start = u32::try_from(self.words.len()).map_err(|_| Bug::Memory)?;
            let width = u16::try_from(t.cols.len()).map_err(|_| Bug::Memory)?;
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

#[inline]
fn append_text_unchecked(
    heap: &Heap,
    handle: u64,
    texts: &mut Vec<u8>,
    text_ends: &mut Vec<u32>,
) -> u64 {
    if handle == 0 {
        return 0;
    }
    let bytes = &heap.texts[place(handle)];
    if bytes.is_empty() {
        return 0;
    }
    texts.extend_from_slice(bytes);
    text_ends.push(fits!(texts.len(), u32));
    (text_ends.len() - 1) as u64
}

// ============================================================================
// Validation & Unpacking (Packed -> Heap)
// ============================================================================

struct UnpackPlan {
    /// VM type index for each root.
    root_types: Vec<u16>,
    /// VM record index for each packed table (`None` if unreachable from roots).
    table_rec: Vec<Option<u16>>,
    /// VM type index for each packed list (`None` if unreachable).
    list_ty: Vec<Option<u16>>,
    /// Whether each packed list must be marked `shared` in the receiver heap.
    list_shared: Vec<bool>,
    /// VM type index for each packed map (`None` if unreachable).
    map_ty: Vec<Option<u16>>,
    /// Whether each packed map must be marked `shared` in the receiver heap.
    map_shared: Vec<bool>,
    /// Packed table -> VM table index mapping for `PackedType::Record(t)`.
    /// Also for each VM record type used, its packed table index.
    rec_to_table: Vec<Option<u16>>,
}

impl Vm {
    /// Validates every invariant of `packed` against `types` before touching `self.heap`.
    fn validate_packed(&self, packed: &Packed, types: &[u16]) -> Option<UnpackPlan> {
        if packed.roots.len() != types.len() || packed.roots.len() > packed.words.len() {
            return None;
        }
        // Validate texts: `text_ends` starts with 0, strictly increasing (non-empty texts), ends at `texts.len()`, valid UTF-8 on boundaries.
        if packed.text_ends.first().copied() != Some(0) {
            return None;
        }
        if *packed.text_ends.last()? as usize != packed.texts.len() {
            return None;
        }
        if !packed.texts.is_empty() {
            let all_str = std::str::from_utf8(&packed.texts).ok()?;
            for w in packed.text_ends.windows(2) {
                if w[0] >= w[1] || !all_str.is_char_boundary(w[1] as usize) {
                    return None;
                }
            }
        } else if packed.text_ends.len() != 1 {
            return None;
        }
        let text_count = (packed.text_ends.len() - 1) as u64;

        // Validate table `field_types` layout and `words` spans.
        let mut field_starts = Vec::with_capacity(packed.tables.len());
        let mut ft_cursor = 0usize;
        for t in &packed.tables {
            field_starts.push(ft_cursor);
            ft_cursor = ft_cursor.checked_add(usize::from(t.width))?;
            let cells = (t.rows as usize).checked_mul(usize::from(t.width))?;
            let end = (t.start as usize).checked_add(cells)?;
            if end > packed.words.len() {
                return None;
            }
        }
        if ft_cursor != packed.field_types.len() {
            return None;
        }
        for l in &packed.lists {
            if l.len == 0 {
                return None;
            }
            let end = (l.start as usize).checked_add(l.len as usize)?;
            if end > packed.words.len() {
                return None;
            }
        }
        for m in &packed.maps {
            if m.len == 0 {
                return None;
            }
            let kend = (m.keys as usize).checked_add(m.len as usize)?;
            let vend = (m.values as usize).checked_add(m.len as usize)?;
            if kend > packed.words.len() || vend > packed.words.len() {
                return None;
            }
        }

        // Validate schema compatibility between `packed.types` and `self.heap.types`.
        let mut table_rec: Vec<Option<u16>> = vec![None; packed.tables.len()];
        let mut rec_to_table: Vec<Option<u16>> = vec![None; self.heap.tables.len()];
        let mut checked_types: Vec<Option<u16>> = vec![None; packed.types.len()];
        for (&p_ty, &v_ty) in packed.roots.iter().zip(types) {
            self.match_type(
                packed,
                &field_starts,
                p_ty,
                v_ty,
                0,
                &mut table_rec,
                &mut rec_to_table,
                &mut checked_types,
            )?;
        }

        let mut list_ty = vec![None; packed.lists.len()];
        let mut list_shared = vec![false; packed.lists.len()];
        let mut map_ty = vec![None; packed.maps.len()];
        let mut map_shared = vec![false; packed.maps.len()];

        // Validate values, handles, bools, scopes, funcs, map key uniqueness, and depth <= DEEPEST.
        let mut ctx = ValidateCtx {
            vm: self,
            packed,
            text_count,
            rec_to_table: &rec_to_table,
            list_ty: &mut list_ty,
            list_shared: &mut list_shared,
            map_ty: &mut map_ty,
            map_shared: &mut map_shared,
            flat_tables: vec![false; packed.tables.len()],
            seen_rows: vec![Vec::new(); packed.tables.len()],
        };
        for (i, &v_ty) in types.iter().enumerate() {
            let word = packed.words[i];
            ctx.check_value(word, v_ty, 0, false)?;
        }

        // Also ensure every table with rows has valid leaf values even if an unreachable row existed in a damaged block.
        for (t_idx, &v_rec) in table_rec.iter().enumerate() {
            let Some(v_rec) = v_rec else {
                continue;
            };
            if !ctx.flat_tables[t_idx] && packed.tables[t_idx].rows > 0 {
                ctx.check_table_columns_bounds(t_idx, v_rec)?;
            }
        }

        Some(UnpackPlan {
            root_types: types.to_vec(),
            table_rec,
            list_ty,
            list_shared,
            map_ty,
            map_shared,
            rec_to_table,
        })
    }

    #[expect(clippy::too_many_arguments)]
    fn match_type(
        &self,
        packed: &Packed,
        field_starts: &[usize],
        p_ty: u16,
        v_ty: u16,
        depth: usize,
        table_rec: &mut [Option<u16>],
        rec_to_table: &mut [Option<u16>],
        checked_types: &mut [Option<u16>],
    ) -> Option<()> {
        if depth > Value::DEEPEST + 16 {
            return None;
        }
        let p_idx = usize::from(p_ty);
        let ptype = *packed.types.get(p_idx)?;
        if let Some(prev) = checked_types[p_idx] {
            return (prev == v_ty).then_some(());
        }
        checked_types[p_idx] = Some(v_ty);
        let vtype = self.heap.types[usize::from(v_ty)];
        match (ptype, vtype) {
            (PackedType::Int, Type::Int)
            | (PackedType::Num, Type::Num)
            | (PackedType::Bool, Type::Bool)
            | (PackedType::Text, Type::Text)
            | (PackedType::Scope, Type::Scope(_))
            | (PackedType::Func, Type::Func(_)) => Some(()),
            (PackedType::Opt(pi), Type::Opt(vi)) => self.match_type(
                packed,
                field_starts,
                pi,
                vi,
                depth + 1,
                table_rec,
                rec_to_table,
                checked_types,
            ),
            (PackedType::List(pi), Type::List(vi)) => self.match_type(
                packed,
                field_starts,
                pi,
                vi,
                depth + 1,
                table_rec,
                rec_to_table,
                checked_types,
            ),
            (PackedType::Map(pk, pv), Type::Map(vk, vv)) => {
                self.match_type(
                    packed,
                    field_starts,
                    pk,
                    vk,
                    depth + 1,
                    table_rec,
                    rec_to_table,
                    checked_types,
                )?;
                self.match_type(
                    packed,
                    field_starts,
                    pv,
                    vv,
                    depth + 1,
                    table_rec,
                    rec_to_table,
                    checked_types,
                )
            }
            (PackedType::Record(pr), Type::Record(vr)) => {
                let pr_idx = usize::from(pr);
                let table = packed.tables.get(pr_idx)?;
                let vtable = &self.heap.tables[usize::from(vr)];
                if usize::from(table.width) != vtable.width {
                    return None;
                }
                if let Some(prev) = table_rec[pr_idx] {
                    return (prev == vr).then_some(());
                }
                if let Some(prev_t) = rec_to_table[usize::from(vr)]
                    && prev_t != pr
                {
                    return None;
                }
                table_rec[pr_idx] = Some(vr);
                rec_to_table[usize::from(vr)] = Some(pr);
                let fstart = field_starts[pr_idx];
                for f in 0..vtable.width {
                    let p_fty = packed.field_types[fstart + f];
                    let v_fty = self.heap.field_types[vtable.first + f];
                    self.match_type(
                        packed,
                        field_starts,
                        p_fty,
                        v_fty,
                        depth + 1,
                        table_rec,
                        rec_to_table,
                        checked_types,
                    )?;
                }
                Some(())
            }
            _ => None,
        }
    }

    fn unpack_plan(&mut self, packed: &Packed, plan: &UnpackPlan) -> Result<Vec<u64>, Bug> {
        // 1. Bulk-allocate all texts.
        let text_map = self
            .heap
            .incoming(|heap| heap.alloc_texts(&packed.texts, &packed.text_ends))?;

        // 2. Bulk-allocate all rows for every used record table (before filling columns, so cyclic/nested references resolve cleanly).
        let mut row_maps: Vec<Option<HandleMap>> = Vec::with_capacity(packed.tables.len());
        for (t_idx, span) in packed.tables.iter().enumerate() {
            if let Some(v_rec) = plan.table_rec[t_idx]
                && span.rows > 0
            {
                let map = self
                    .heap
                    .incoming(|heap| heap.alloc_rows(usize::from(v_rec), span.rows as usize))?;
                row_maps.push(Some(map));
            } else {
                row_maps.push(None);
            }
        }

        // 3. Lists and maps can hold each other and rows, so each is built when it's first needed and remembered.
        let mut list_handles = vec![0u64; packed.lists.len()];
        let mut map_handles = vec![0u64; packed.maps.len()];

        // The depth is within `Value::DEEPEST`, as `validate_packed` has checked.
        for (l_idx, &opt_ty) in plan.list_ty.iter().enumerate() {
            if let Some(v_ty) = opt_ty {
                self.build_list(
                    packed,
                    plan,
                    l_idx,
                    v_ty,
                    &text_map,
                    &row_maps,
                    &mut list_handles,
                    &mut map_handles,
                )?;
            }
        }
        for (m_idx, &opt_ty) in plan.map_ty.iter().enumerate() {
            if let Some(v_ty) = opt_ty {
                self.build_map(
                    packed,
                    plan,
                    m_idx,
                    v_ty,
                    &text_map,
                    &row_maps,
                    &mut list_handles,
                    &mut map_handles,
                )?;
            }
        }

        // 4. Fill whole record columns in bulk
        for (t_idx, span) in packed.tables.iter().enumerate() {
            let Some(v_rec) = plan.table_rec[t_idx] else {
                continue;
            };
            let rows = span.rows as usize;
            if rows == 0 {
                continue;
            }
            let rmap = row_maps[t_idx].as_ref().expect("allocated above");
            let first = self.heap.tables[usize::from(v_rec)].first;
            let width = usize::from(span.width);
            let start = span.start as usize;

            for f in 0..width {
                let col_idx = first + f;
                let fty = self.heap.field_types[col_idx];
                let src = &packed.words[start + f * rows..start + (f + 1) * rows];
                let kind = self.heap.kinds[usize::from(fty)];
                match rmap {
                    HandleMap::Contiguous(base) => {
                        let dst = &mut self.heap.columns[col_idx];
                        let base = place(*base);
                        if base == dst.len() {
                            match kind {
                                Kind::Plain | Kind::Func => dst.extend_from_slice(src),
                                Kind::Text => match &text_map {
                                    HandleMap::Contiguous(0) => dst.extend_from_slice(src),
                                    HandleMap::Contiguous(tbase) => {
                                        let off = tbase - 1;
                                        dst.extend(src.iter().map(|&h| {
                                            if h == 0 || h == SOME_ZERO { h } else { h + off }
                                        }));
                                    }
                                    HandleMap::Scatter(all) => {
                                        dst.extend(src.iter().map(|&h| {
                                            if h == 0 || h == SOME_ZERO {
                                                h
                                            } else {
                                                all[place(h) - 1]
                                            }
                                        }));
                                    }
                                },
                                Kind::Row(child_rec) => {
                                    let child_t =
                                        plan.rec_to_table[usize::from(child_rec)].expect("matched");
                                    match &row_maps[usize::from(child_t)] {
                                        Some(HandleMap::Contiguous(0)) | None => {
                                            dst.extend_from_slice(src);
                                        }
                                        Some(HandleMap::Contiguous(rbase)) => {
                                            let off = rbase - 1;
                                            dst.extend(src.iter().map(|&h| {
                                                if h == 0 || h == SOME_ZERO { h } else { h + off }
                                            }));
                                        }
                                        Some(HandleMap::Scatter(all)) => {
                                            dst.extend(src.iter().map(|&h| {
                                                if h == 0 || h == SOME_ZERO {
                                                    h
                                                } else {
                                                    all[place(h) - 1]
                                                }
                                            }));
                                        }
                                    }
                                }
                                Kind::List => {
                                    dst.extend(src.iter().map(|&h| {
                                        if h == 0 || h == SOME_ZERO {
                                            h
                                        } else {
                                            list_handles[place(h) - 1]
                                        }
                                    }));
                                }
                                Kind::Map => {
                                    dst.extend(src.iter().map(|&h| {
                                        if h == 0 || h == SOME_ZERO {
                                            h
                                        } else {
                                            map_handles[place(h) - 1]
                                        }
                                    }));
                                }
                            }
                        } else {
                            let target = &mut dst[base..base + rows];
                            match kind {
                                Kind::Plain | Kind::Func => target.copy_from_slice(src),
                                Kind::Text => match &text_map {
                                    HandleMap::Contiguous(0) => target.copy_from_slice(src),
                                    HandleMap::Contiguous(tbase) => {
                                        let off = tbase - 1;
                                        for (slot, &h) in target.iter_mut().zip(src) {
                                            *slot =
                                                if h == 0 || h == SOME_ZERO { h } else { h + off };
                                        }
                                    }
                                    HandleMap::Scatter(all) => {
                                        for (slot, &h) in target.iter_mut().zip(src) {
                                            *slot = if h == 0 || h == SOME_ZERO {
                                                h
                                            } else {
                                                all[place(h) - 1]
                                            };
                                        }
                                    }
                                },
                                Kind::Row(child_rec) => {
                                    let child_t =
                                        plan.rec_to_table[usize::from(child_rec)].expect("matched");
                                    match &row_maps[usize::from(child_t)] {
                                        Some(HandleMap::Contiguous(0)) | None => {
                                            target.copy_from_slice(src);
                                        }
                                        Some(HandleMap::Contiguous(rbase)) => {
                                            let off = rbase - 1;
                                            for (slot, &h) in target.iter_mut().zip(src) {
                                                *slot = if h == 0 || h == SOME_ZERO {
                                                    h
                                                } else {
                                                    h + off
                                                };
                                            }
                                        }
                                        Some(HandleMap::Scatter(all)) => {
                                            for (slot, &h) in target.iter_mut().zip(src) {
                                                *slot = if h == 0 || h == SOME_ZERO {
                                                    h
                                                } else {
                                                    all[place(h) - 1]
                                                };
                                            }
                                        }
                                    }
                                }
                                Kind::List => {
                                    for (slot, &h) in target.iter_mut().zip(src) {
                                        *slot = if h == 0 || h == SOME_ZERO {
                                            h
                                        } else {
                                            list_handles[place(h) - 1]
                                        };
                                    }
                                }
                                Kind::Map => {
                                    for (slot, &h) in target.iter_mut().zip(src) {
                                        *slot = if h == 0 || h == SOME_ZERO {
                                            h
                                        } else {
                                            map_handles[place(h) - 1]
                                        };
                                    }
                                }
                            }
                        }
                    }
                    HandleMap::Scatter(dst_rows) => {
                        let dst = &mut self.heap.columns[col_idx];
                        match kind {
                            Kind::Plain | Kind::Func => {
                                for (&row, &val) in dst_rows.iter().zip(src) {
                                    dst[place(row)] = val;
                                }
                            }
                            Kind::Text => {
                                for (&row, &h) in dst_rows.iter().zip(src) {
                                    dst[place(row)] = text_map.map(h);
                                }
                            }
                            Kind::Row(child_rec) => {
                                let child_t =
                                    plan.rec_to_table[usize::from(child_rec)].expect("matched");
                                let cmap = row_maps[usize::from(child_t)].as_ref();
                                for (&row, &h) in dst_rows.iter().zip(src) {
                                    dst[place(row)] = cmap.map_or(h, |m| m.map(h));
                                }
                            }
                            Kind::List => {
                                for (&row, &h) in dst_rows.iter().zip(src) {
                                    dst[place(row)] = if h == 0 || h == SOME_ZERO {
                                        h
                                    } else {
                                        list_handles[place(h) - 1]
                                    };
                                }
                            }
                            Kind::Map => {
                                for (&row, &h) in dst_rows.iter().zip(src) {
                                    dst[place(row)] = if h == 0 || h == SOME_ZERO {
                                        h
                                    } else {
                                        map_handles[place(h) - 1]
                                    };
                                }
                            }
                        }
                    }
                }
            }
            self.heap.finish_rows(usize::from(v_rec));
        }

        // 5. Remap roots.
        let mut roots = Vec::with_capacity(plan.root_types.len());
        for (i, &v_ty) in plan.root_types.iter().enumerate() {
            let word = packed.words[i];
            roots.push(remap_word(
                &self.heap,
                plan,
                word,
                v_ty,
                &text_map,
                &row_maps,
                &list_handles,
                &map_handles,
            ));
        }
        Ok(roots)
    }

    #[expect(clippy::too_many_arguments)]
    fn build_list(
        &mut self,
        packed: &Packed,
        plan: &UnpackPlan,
        l_idx: usize,
        v_ty: u16,
        text_map: &HandleMap,
        row_maps: &[Option<HandleMap>],
        list_handles: &mut [u64],
        map_handles: &mut [u64],
    ) -> Result<u64, Bug> {
        if list_handles[l_idx] != 0 {
            return Ok(list_handles[l_idx]);
        }
        let span = packed.lists[l_idx];
        let src = &packed.words[span.start as usize..span.start as usize + span.len as usize];
        let Type::List(item_ty) = self.heap.types[usize::from(v_ty)] else {
            unreachable!("validated as list");
        };
        let item_kind = self.heap.kinds[usize::from(item_ty)];
        let shared = plan.list_shared[l_idx];

        let handle = match item_kind {
            Kind::Plain | Kind::Func => self
                .heap
                .incoming(|heap| heap.alloc_list_raw(v_ty, src, shared))?,
            Kind::Text => {
                let mapped: Vec<u64> = src.iter().map(|&h| text_map.map(h)).collect();
                self.heap
                    .incoming(|heap| heap.alloc_list_raw(v_ty, &mapped, shared))?
            }
            Kind::Row(rec) => {
                let child_t = plan.rec_to_table[usize::from(rec)].expect("matched");
                let rmap = row_maps[usize::from(child_t)].as_ref();
                let mapped: Vec<u64> = match rmap {
                    Some(HandleMap::Contiguous(0)) | None => src.to_vec(),
                    Some(HandleMap::Contiguous(base)) => {
                        let off = base - 1;
                        src.iter()
                            .map(|&h| if h == 0 || h == SOME_ZERO { h } else { h + off })
                            .collect()
                    }
                    Some(HandleMap::Scatter(all)) => src
                        .iter()
                        .map(|&h| {
                            if h == 0 || h == SOME_ZERO {
                                h
                            } else {
                                all[place(h) - 1]
                            }
                        })
                        .collect(),
                };
                self.heap
                    .incoming(|heap| heap.alloc_list_raw(v_ty, &mapped, shared))?
            }
            Kind::List => {
                let mut mapped = Vec::with_capacity(src.len());
                for &h in src {
                    if h == 0 || h == SOME_ZERO {
                        mapped.push(h);
                    } else {
                        let child_idx = place(h) - 1;
                        let child_ty = plan.list_ty[child_idx].expect("validated");
                        let child = self.build_list(
                            packed,
                            plan,
                            child_idx,
                            child_ty,
                            text_map,
                            row_maps,
                            list_handles,
                            map_handles,
                        )?;
                        mapped.push(child);
                    }
                }
                self.heap
                    .incoming(|heap| heap.alloc_list_raw(v_ty, &mapped, shared))?
            }
            Kind::Map => {
                let mut mapped = Vec::with_capacity(src.len());
                for &h in src {
                    if h == 0 || h == SOME_ZERO {
                        mapped.push(h);
                    } else {
                        let child_idx = place(h) - 1;
                        let child_ty = plan.map_ty[child_idx].expect("validated");
                        let child = self.build_map(
                            packed,
                            plan,
                            child_idx,
                            child_ty,
                            text_map,
                            row_maps,
                            list_handles,
                            map_handles,
                        )?;
                        mapped.push(child);
                    }
                }
                self.heap
                    .incoming(|heap| heap.alloc_list_raw(v_ty, &mapped, shared))?
            }
        };
        list_handles[l_idx] = handle;
        Ok(handle)
    }

    #[expect(clippy::too_many_arguments)]
    fn build_map(
        &mut self,
        packed: &Packed,
        plan: &UnpackPlan,
        m_idx: usize,
        v_ty: u16,
        text_map: &HandleMap,
        row_maps: &[Option<HandleMap>],
        list_handles: &mut [u64],
        map_handles: &mut [u64],
    ) -> Result<u64, Bug> {
        if map_handles[m_idx] != 0 {
            return Ok(map_handles[m_idx]);
        }
        let span = packed.maps[m_idx];
        let len = span.len as usize;
        let src_k = &packed.words[span.keys as usize..span.keys as usize + len];
        let src_v = &packed.words[span.values as usize..span.values as usize + len];
        let Type::Map(k_ty, val_ty) = self.heap.types[usize::from(v_ty)] else {
            unreachable!("validated as map");
        };
        let keys: Vec<u64> = match self.heap.kinds[usize::from(k_ty)] {
            Kind::Text => src_k.iter().map(|&h| text_map.map(h)).collect(),
            _ => src_k.to_vec(),
        };
        let val_kind = self.heap.kinds[usize::from(val_ty)];
        let values: Vec<u64> = match val_kind {
            Kind::Plain | Kind::Func => src_v.to_vec(),
            Kind::Text => src_v.iter().map(|&h| text_map.map(h)).collect(),
            Kind::Row(rec) => {
                let child_t = plan.rec_to_table[usize::from(rec)].expect("matched");
                let rmap = row_maps[usize::from(child_t)].as_ref();
                src_v
                    .iter()
                    .map(|&h| rmap.map_or(h, |m| m.map(h)))
                    .collect()
            }
            Kind::List => {
                let mut out = Vec::with_capacity(len);
                for &h in src_v {
                    if h == 0 || h == SOME_ZERO {
                        out.push(h);
                    } else {
                        let child_idx = place(h) - 1;
                        let child_ty = plan.list_ty[child_idx].expect("validated");
                        out.push(self.build_list(
                            packed,
                            plan,
                            child_idx,
                            child_ty,
                            text_map,
                            row_maps,
                            list_handles,
                            map_handles,
                        )?);
                    }
                }
                out
            }
            Kind::Map => {
                let mut out = Vec::with_capacity(len);
                for &h in src_v {
                    if h == 0 || h == SOME_ZERO {
                        out.push(h);
                    } else {
                        let child_idx = place(h) - 1;
                        let child_ty = plan.map_ty[child_idx].expect("validated");
                        out.push(self.build_map(
                            packed,
                            plan,
                            child_idx,
                            child_ty,
                            text_map,
                            row_maps,
                            list_handles,
                            map_handles,
                        )?);
                    }
                }
                out
            }
        };
        let shared = plan.map_shared[m_idx];
        let handle = self
            .heap
            .incoming(|heap| heap.alloc_map_raw(v_ty, &keys, &values, shared))?;
        map_handles[m_idx] = handle;
        Ok(handle)
    }
}

#[expect(clippy::too_many_arguments)]
fn remap_word(
    heap: &Heap,
    plan: &UnpackPlan,
    word: u64,
    v_ty: u16,
    text_map: &HandleMap,
    row_maps: &[Option<HandleMap>],
    list_handles: &[u64],
    map_handles: &[u64],
) -> u64 {
    if word == 0 || word == SOME_ZERO {
        return word;
    }
    match heap.kinds[usize::from(v_ty)] {
        Kind::Plain | Kind::Func => word,
        Kind::Text => text_map.map(word),
        Kind::Row(rec) => {
            let child_t = plan.rec_to_table[usize::from(rec)].expect("matched");
            row_maps[usize::from(child_t)]
                .as_ref()
                .map_or(word, |m| m.map(word))
        }
        Kind::List => list_handles[place(word) - 1],
        Kind::Map => map_handles[place(word) - 1],
    }
}

struct ValidateCtx<'a> {
    vm: &'a Vm,
    packed: &'a Packed,
    text_count: u64,
    rec_to_table: &'a [Option<u16>],
    list_ty: &'a mut [Option<u16>],
    list_shared: &'a mut [bool],
    map_ty: &'a mut [Option<u16>],
    map_shared: &'a mut [bool],
    /// Tables that are flat (only leaf fields) and whose columns have already been validated as a whole.
    flat_tables: Vec<bool>,
    /// Tracks visited rows in non-flat tables so cyclic or DAG-duplicated damaged blocks cannot blow up validation.
    seen_rows: Vec<Vec<bool>>,
}

impl<'a> ValidateCtx<'a> {
    fn is_flat_record(&self, v_rec: u16) -> bool {
        let table = &self.vm.heap.tables[usize::from(v_rec)];
        (0..table.width).all(|f| {
            let mut ty = self.vm.heap.field_types[table.first + f];
            loop {
                match self.vm.heap.types[usize::from(ty)] {
                    Type::Int | Type::Num | Type::Bool | Type::Text | Type::Scope(_) => break true,
                    Type::Opt(inner) => ty = inner,
                    Type::List(_) | Type::Map(..) | Type::Record(_) | Type::Func(_) => break false,
                }
            }
        })
    }

    fn check_leaf_slice(&self, slice: &[u64], v_ty: u16, allow_some_zero: bool) -> Option<()> {
        match self.vm.heap.types[usize::from(v_ty)] {
            Type::Int | Type::Num => Some(()),
            Type::Bool => slice
                .iter()
                .all(|&v| v <= 1 || allow_some_zero && v == SOME_ZERO)
                .then_some(()),
            Type::Text => slice
                .iter()
                .all(|&v| v <= self.text_count || allow_some_zero && v == SOME_ZERO)
                .then_some(()),
            Type::Scope(kind) => slice
                .iter()
                .all(|&v| {
                    v == 0 || allow_some_zero && v == SOME_ZERO || self.vm.world.is_scope(v, kind)
                })
                .then_some(()),
            Type::Func(_) => slice.iter().all(|&v| v == 0).then_some(()),
            Type::Opt(inner) => {
                // For `Opt(Record|Func|Opt)`, `SOME_ZERO` is never valid (it would be `nil` = 0).
                let ok_some_zero = !matches!(
                    self.vm.heap.types[usize::from(inner)],
                    Type::Record(_) | Type::Func(_) | Type::Opt(_)
                );
                self.check_leaf_slice(slice, inner, ok_some_zero)
            }
            _ => None,
        }
    }

    fn check_flat_table(&mut self, t_idx: usize, v_rec: u16) -> Option<()> {
        if self.flat_tables[t_idx] {
            return Some(());
        }
        let span = self.packed.tables[t_idx];
        let rows = span.rows as usize;
        let first = self.vm.heap.tables[usize::from(v_rec)].first;
        let start = span.start as usize;
        for f in 0..usize::from(span.width) {
            let fty = self.vm.heap.field_types[first + f];
            let col = &self.packed.words[start + f * rows..start + (f + 1) * rows];
            self.check_leaf_slice(col, fty, false)?;
        }
        self.flat_tables[t_idx] = true;
        Some(())
    }

    /// Ensures every column of a non-flat table has in-bounds handles (protects against damaged unreachable rows).
    fn check_table_columns_bounds(&self, t_idx: usize, v_rec: u16) -> Option<()> {
        let span = self.packed.tables[t_idx];
        let rows = span.rows as usize;
        let first = self.vm.heap.tables[usize::from(v_rec)].first;
        let start = span.start as usize;
        for f in 0..usize::from(span.width) {
            let fty = self.vm.heap.field_types[first + f];
            let col = &self.packed.words[start + f * rows..start + (f + 1) * rows];
            let mut ty = fty;
            let mut allow_sz = false;
            while let Type::Opt(inner) = self.vm.heap.types[usize::from(ty)] {
                allow_sz = !matches!(
                    self.vm.heap.types[usize::from(inner)],
                    Type::Record(_) | Type::Func(_) | Type::Opt(_)
                );
                ty = inner;
            }
            match self.vm.heap.types[usize::from(ty)] {
                Type::Int | Type::Num => {}
                Type::Bool => {
                    if !col.iter().all(|&v| v <= 1 || allow_sz && v == SOME_ZERO) {
                        return None;
                    }
                }
                Type::Text => {
                    if !col
                        .iter()
                        .all(|&v| v <= self.text_count || allow_sz && v == SOME_ZERO)
                    {
                        return None;
                    }
                }
                Type::Scope(kind) => {
                    if !col.iter().all(|&v| {
                        v == 0 || allow_sz && v == SOME_ZERO || self.vm.world.is_scope(v, kind)
                    }) {
                        return None;
                    }
                }
                Type::Func(_) => {
                    if !col.iter().all(|&v| v == 0) {
                        return None;
                    }
                }
                Type::List(_) => {
                    let max = self.packed.lists.len() as u64;
                    if !col.iter().all(|&v| v <= max || allow_sz && v == SOME_ZERO) {
                        return None;
                    }
                    // Every non-zero list handle in a table column must have been validated (so its type is known).
                    for &v in col {
                        if v != 0 && v != SOME_ZERO && self.list_ty[place(v) - 1].is_none() {
                            return None;
                        }
                    }
                }
                Type::Map(..) => {
                    let max = self.packed.maps.len() as u64;
                    if !col.iter().all(|&v| v <= max || allow_sz && v == SOME_ZERO) {
                        return None;
                    }
                    for &v in col {
                        if v != 0 && v != SOME_ZERO && self.map_ty[place(v) - 1].is_none() {
                            return None;
                        }
                    }
                }
                Type::Record(child) => {
                    let child_t = self.rec_to_table[usize::from(child)]?;
                    let max = u64::from(self.packed.tables[usize::from(child_t)].rows);
                    if !col.iter().all(|&v| v <= max) {
                        return None;
                    }
                }
                Type::Opt(_) => unreachable!("unwrapped"),
            }
        }
        Some(())
    }

    fn check_value(
        &mut self,
        word: u64,
        v_ty: u16,
        depth: usize,
        in_container: bool,
    ) -> Option<()> {
        if depth > Value::DEEPEST {
            return None;
        }
        match self.vm.heap.types[usize::from(v_ty)] {
            Type::Int | Type::Num => Some(()),
            Type::Bool => (word <= 1).then_some(()),
            Type::Text => (word <= self.text_count).then_some(()),
            Type::Scope(kind) => (word == 0 || self.vm.world.is_scope(word, kind)).then_some(()),
            Type::Func(_) => (word == 0).then_some(()),
            Type::Opt(_) if word == 0 => Some(()),
            Type::Opt(inner) => {
                if word == SOME_ZERO {
                    // `SOME_ZERO` wraps `0` (empty text/list/map or 0 scalar), never `Record`/`Func`/`Opt`.
                    if matches!(
                        self.vm.heap.types[usize::from(inner)],
                        Type::Record(_) | Type::Func(_) | Type::Opt(_)
                    ) {
                        return None;
                    }
                    return Some(());
                }
                self.check_value(word, inner, depth, in_container)
            }
            Type::List(_) if word == 0 => Some(()),
            Type::List(item_ty) => {
                let idx = usize::try_from(word).ok()?.checked_sub(1)?;
                let span = *self.packed.lists.get(idx)?;
                if depth + 1 > Value::DEEPEST {
                    return None;
                }
                if self.list_ty[idx].is_some() {
                    // A valid packed block references each list span once; rejecting duplicates prevents cycles and DAG blowup.
                    return None;
                }
                self.list_ty[idx] = Some(v_ty);
                self.list_shared[idx] = in_container;
                let items = &self.packed.words
                    [span.start as usize..span.start as usize + span.len as usize];
                match self.vm.heap.types[usize::from(item_ty)] {
                    Type::Int | Type::Num => Some(()),
                    Type::Bool | Type::Text | Type::Scope(_) | Type::Func(_) => {
                        self.check_leaf_slice(items, item_ty, false)
                    }
                    Type::Record(v_rec) if self.is_flat_record(v_rec) => {
                        let t_idx = usize::from(self.rec_to_table[usize::from(v_rec)]?);
                        let max_row = u64::from(self.packed.tables[t_idx].rows);
                        if !items.iter().all(|&h| h <= max_row) {
                            return None;
                        }
                        if depth + 2 > Value::DEEPEST
                            && self.packed.tables[t_idx].width > 0
                            && items.iter().any(|&h| h != 0)
                        {
                            return None;
                        }
                        self.check_flat_table(t_idx, v_rec)
                    }
                    _ => {
                        for &item in items {
                            self.check_value(item, item_ty, depth + 1, true)?;
                        }
                        Some(())
                    }
                }
            }
            Type::Map(..) if word == 0 => Some(()),
            Type::Map(k_ty, val_ty) => {
                let idx = usize::try_from(word).ok()?.checked_sub(1)?;
                let span = *self.packed.maps.get(idx)?;
                if depth + 1 > Value::DEEPEST {
                    return None;
                }
                if self.map_ty[idx].is_some() {
                    // A valid packed block references each map span once; rejecting duplicates prevents cycles and DAG blowup.
                    return None;
                }
                self.map_ty[idx] = Some(v_ty);
                self.map_shared[idx] = in_container;
                let len = span.len as usize;
                let keys = &self.packed.words[span.keys as usize..span.keys as usize + len];
                let values = &self.packed.words[span.values as usize..span.values as usize + len];
                // Validate keys and uniqueness (matches `no_key_twice` in `value.rs`).
                match self.vm.heap.types[usize::from(k_ty)] {
                    Type::Int => {
                        if !unique_u64(keys) {
                            return None;
                        }
                    }
                    Type::Bool => {
                        if !keys.iter().all(|&k| k <= 1) || !unique_u64(keys) {
                            return None;
                        }
                    }
                    Type::Text => {
                        if !keys.iter().all(|&k| k <= self.text_count) {
                            return None;
                        }
                        if !unique_texts(keys, &self.packed.texts, &self.packed.text_ends) {
                            return None;
                        }
                    }
                    _ => return None,
                }
                // Validate values
                match self.vm.heap.types[usize::from(val_ty)] {
                    Type::Int | Type::Num => Some(()),
                    Type::Bool | Type::Text | Type::Scope(_) | Type::Func(_) => {
                        self.check_leaf_slice(values, val_ty, false)
                    }
                    Type::Record(v_rec) if self.is_flat_record(v_rec) => {
                        let t_idx = usize::from(self.rec_to_table[usize::from(v_rec)]?);
                        let max_row = u64::from(self.packed.tables[t_idx].rows);
                        if !values.iter().all(|&h| h <= max_row) {
                            return None;
                        }
                        if depth + 2 > Value::DEEPEST
                            && self.packed.tables[t_idx].width > 0
                            && values.iter().any(|&h| h != 0)
                        {
                            return None;
                        }
                        self.check_flat_table(t_idx, v_rec)
                    }
                    _ => {
                        for &val in values {
                            self.check_value(val, val_ty, depth + 1, true)?;
                        }
                        Some(())
                    }
                }
            }
            Type::Record(_) if word == 0 => Some(()),
            Type::Record(v_rec) => {
                let t_idx = usize::from(self.rec_to_table[usize::from(v_rec)]?);
                let span = self.packed.tables[t_idx];
                let row = usize::try_from(word).ok()?.checked_sub(1)?;
                if row >= span.rows as usize {
                    return None;
                }
                let width = usize::from(span.width);
                if width == 0 {
                    return Some(());
                }
                if depth + 1 > Value::DEEPEST {
                    return None;
                }
                if self.is_flat_record(v_rec) {
                    return self.check_flat_table(t_idx, v_rec);
                }
                if self.seen_rows[t_idx].is_empty() {
                    self.seen_rows[t_idx].resize(span.rows as usize, false);
                }
                if std::mem::replace(&mut self.seen_rows[t_idx][row], true) {
                    // Reject cyclic or duplicated rows in non-flat tables so validation is strictly linear.
                    return None;
                }
                let first = self.vm.heap.tables[usize::from(v_rec)].first;
                let start = span.start as usize;
                let rows = span.rows as usize;
                for f in 0..width {
                    let fty = self.vm.heap.field_types[first + f];
                    let fval = self.packed.words[start + f * rows + row];
                    self.check_value(fval, fty, depth + 1, true)?;
                }
                Some(())
            }
        }
    }
}

fn some(value: u64) -> u64 {
    if value == SOME_ZERO { 0 } else { value }
}

fn unique_u64(keys: &[u64]) -> bool {
    if keys.len() <= 8 {
        for (i, &k) in keys.iter().enumerate() {
            if keys[..i].contains(&k) {
                return false;
            }
        }
        return true;
    }
    let mut seen = HashSet::with_capacity(keys.len());
    keys.iter().all(|&k| seen.insert(k))
}

fn unique_texts(keys: &[u64], texts: &[u8], ends: &[u32]) -> bool {
    let slice = |h: u64| -> &[u8] {
        if h == 0 {
            &[]
        } else {
            let i = place(h);
            &texts[ends[i - 1] as usize..ends[i] as usize]
        }
    };
    if keys.len() <= 8 {
        for (i, &k) in keys.iter().enumerate() {
            let s = slice(k);
            if keys[..i].iter().any(|&other| slice(other) == s) {
                return false;
            }
        }
        return true;
    }
    let mut seen: HashSet<&[u8]> = HashSet::with_capacity(keys.len());
    keys.iter().all(|&k| seen.insert(slice(k)))
}

#[cfg(test)]
mod tests;
