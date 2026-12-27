//! Random comparison tests between the old `Value` tree path and the new `Packed` block path,
//! plus damaged-block, GC-phase, memory-limit, and cross-version tests.

use super::*;
use crate::heap::Phase;
use crate::{Limits, Vm};
use drip_code::border::Value;
use drip_code::pack::{ListSpan, MapSpan, Packed, PackedType, TableSpan};
use drip_code::{Bug, Func, FuncCase, Ins, Module, Op, Record, Scope, Type, Values, check};

const LIMITS: Limits = Limits {
    steps: 1_000_000,
    depth: 100,
    copies: 10_000_000,
    bytes: 16 << 20,
    event: 64 << 10,
};

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() as usize) % n
    }

    fn coin(&mut self, num: usize, den: usize) -> bool {
        self.below(den) < num
    }
}

/// Builds a rich module with flat records, nested records, self-referential `Opt(Record)`,
/// maps with int/bool/text keys, nested lists, optional types, a scope, and a function type.
fn rich_module(extra_prefix_record: bool) -> drip_code::Checked {
    let mut types = vec![
        Type::Int,  // 0
        Type::Num,  // 1
        Type::Bool, // 2
        Type::Text, // 3
    ];
    let mut records = Vec::new();
    if extra_prefix_record {
        // Shifts all subsequent record indices to test cross-VM OTA version differences!
        records.push(Record {
            name: "DummyPrefix".into(),
            fields: vec![0, 3],
        });
    }
    let rec_offset = records.len() as u16;

    // 4: Opt(Text)
    types.push(Type::Opt(3));
    // 5: List(Int)
    types.push(Type::List(0));
    // 6: List(Text)
    types.push(Type::List(3));
    // 7: Opt(List(Int))
    types.push(Type::Opt(5));
    // 8: Map(Text, Int)
    types.push(Type::Map(3, 0));
    // 9: Map(Int, Text)
    types.push(Type::Map(0, 3));
    // 10: Map(Bool, Num)
    types.push(Type::Map(2, 1));
    // 11: Opt(Map(Text, Int))
    types.push(Type::Opt(8));

    // Flat record (like Expense)
    let flat_rec = rec_offset;
    records.push(Record {
        name: "Flat".into(),
        fields: vec![0, 3, 4, 1, 2, 0],
    });
    // 12: Record(Flat)
    types.push(Type::Record(flat_rec));
    // 13: Opt(Record(Flat))
    types.push(Type::Opt(12));
    // 14: List(Record(Flat))
    types.push(Type::List(12));

    // Empty record (0 fields)
    let empty_rec = rec_offset + 1;
    records.push(Record {
        name: "Empty".into(),
        fields: vec![],
    });
    // 15: Record(Empty)
    types.push(Type::Record(empty_rec));

    // Self-referential Node { value: int, label: text, next: Opt(Node) }
    let node_rec = rec_offset + 2;
    // 16: Record(Node)
    types.push(Type::Record(node_rec));
    // 17: Opt(Record(Node))
    types.push(Type::Opt(16));
    records.push(Record {
        name: "Node".into(),
        fields: vec![0, 3, 17],
    });

    // Complex record containing lists, maps, nested flat record, node, and optional containers
    let complex_rec = rec_offset + 3;
    records.push(Record {
        name: "Complex".into(),
        fields: vec![12, 13, 14, 7, 8, 9, 10, 11, 15, 17],
    });
    // 18: Record(Complex)
    types.push(Type::Record(complex_rec));
    // 19: List(Record(Complex))
    types.push(Type::List(18));
    // 20: List(List(Int))
    types.push(Type::List(5));
    // 21: Map(Text, List(Record(Flat)))
    types.push(Type::Map(3, 14));
    // 22: Map(Int, Record(Complex))
    types.push(Type::Map(0, 18));
    // 23: Scope(1)
    types.push(Type::Scope(1));
    // 24: Func(0)
    types.push(Type::Func(0));
    // 25: Opt(Func(0))
    types.push(Type::Opt(24));

    let module = Module {
        types,
        records,
        scopes: vec![Scope {
            name: "S".into(),
            parent: 0,
            key: vec![0],
            many: false,
        }],
        values: vec![Values {
            name: "Fn0".into(),
            inputs: vec![],
            lent: vec![],
            results: vec![0],
            cases: vec![FuncCase {
                func: 0,
                takes: None,
            }],
        }],
        funcs: vec![Func {
            inputs: 0,
            lent: vec![],
            results: vec![0],
            regs: vec![0],
            code: vec![
                Ins {
                    op: Op::Int,
                    a: 0,
                    b: 0,
                    c: 0,
                    k: 1,
                },
                Ins {
                    op: Op::Ret,
                    a: 0,
                    b: 0,
                    c: 0,
                    k: 0,
                },
            ],
            pauses: false,
            sets: false,
            inside: false,
        }],
        ..Module::default()
    };
    check(module).unwrap()
}

fn rand_text(rng: &mut Rng) -> String {
    let pool = [
        "",
        "a",
        "hello",
        "Station",
        "Coffee 12345",
        "café",
        "日本語🚀",
        "line1\nline2\t\0end",
    ];
    if rng.coin(3, 4) {
        pool[rng.below(pool.len())].to_string()
    } else {
        let len = rng.below(40);
        let mut s = String::with_capacity(len);
        let chars = ['a', 'z', '0', ' ', 'é', '中', '🔥'];
        for _ in 0..len {
            s.push(chars[rng.below(chars.len())]);
        }
        s
    }
}

fn rand_value(rng: &mut Rng, vm: &mut Vm, ty: u16, depth: usize) -> u64 {
    match vm.heap.types[usize::from(ty)] {
        Type::Int => match rng.below(6) {
            0 => 0,
            1 => i64::MIN.cast_unsigned(),
            2 => i64::MAX.cast_unsigned(),
            3 => (-1i64).cast_unsigned(),
            _ => rng.next(),
        },
        Type::Num => match rng.below(7) {
            0 => 0.0f64.to_bits(),
            1 => (-0.0f64).to_bits(),
            2 => f64::NAN.to_bits(),
            3 => f64::INFINITY.to_bits(),
            4 => f64::NEG_INFINITY.to_bits(),
            _ => ((rng.next() as i64) as f64 / 100.0).to_bits(),
        },
        Type::Bool => rng.next() & 1,
        Type::Text => {
            let s = rand_text(rng);
            vm.heap.text_from(&s).unwrap()
        }
        Type::Scope(_) => 0,
        Type::Func(_) => 0,
        Type::Opt(inner) => {
            if rng.coin(1, 3) {
                0
            } else {
                let inner_val = rand_value(rng, vm, inner, depth);
                if inner_val == 0 {
                    // Only wrap `0` into `SOME_ZERO` when it's a valid Drip Opt value, or occasionally test raw `SOME_ZERO`.
                    SOME_ZERO
                } else {
                    inner_val
                }
            }
        }
        Type::List(item_ty) => {
            if depth >= 4 || rng.coin(1, 4) {
                return 0;
            }
            let len = rng.below(12);
            let mut items = Vec::with_capacity(len);
            for _ in 0..len {
                items.push(rand_value(rng, vm, item_ty, depth + 1));
            }
            vm.heap.list_from(ty, &items).unwrap()
        }
        Type::Map(k_ty, v_ty) => {
            if depth >= 4 || rng.coin(1, 4) {
                return 0;
            }
            let len = match vm.heap.types[usize::from(k_ty)] {
                Type::Bool => rng.below(3),
                _ => rng.below(15),
            };
            let mut pairs = Vec::with_capacity(len);
            for _ in 0..len {
                let k = rand_value(rng, vm, k_ty, depth + 1);
                let v = rand_value(rng, vm, v_ty, depth + 1);
                pairs.push((k, v));
            }
            vm.heap.map_from(ty, &pairs).unwrap()
        }
        Type::Record(rec) => {
            if depth >= 5 || rng.coin(1, 6) {
                return 0;
            }
            let first = vm.heap.tables[usize::from(rec)].first;
            let width = vm.heap.tables[usize::from(rec)].width;
            let ftypes = vm.heap.field_types[first..][..width].to_vec();
            let mut fields = Vec::with_capacity(width);
            for fty in ftypes {
                fields.push(rand_value(rng, vm, fty, depth + 1));
            }
            vm.heap.new_row(usize::from(rec), &fields).unwrap()
        }
    }
}

/// Bit-exact comparison of two `Value` trees (handles `NaN` and `-0.0` bit patterns too!).
fn same_value(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Nil, Value::Nil) => true,
        (Value::Int(x), Value::Int(y)) => x == y,
        (Value::Num(x), Value::Num(y)) => x.to_bits() == y.to_bits(),
        (Value::Bool(x), Value::Bool(y)) => x == y,
        (Value::Text(x), Value::Text(y)) => x == y,
        (Value::Scope(x), Value::Scope(y)) => x == y,
        (Value::List(xs), Value::List(ys)) | (Value::Record(xs), Value::Record(ys)) => {
            xs.len() == ys.len() && xs.iter().zip(ys).all(|(x, y)| same_value(x, y))
        }
        (Value::Map(xs), Value::Map(ys)) => {
            xs.len() == ys.len()
                && xs
                    .iter()
                    .zip(ys)
                    .all(|((ak, av), (bk, bv))| same_value(ak, bk) && same_value(av, bv))
        }
        _ => false,
    }
}

#[test]
fn random_values_match_old_value_tree_exactly_including_shifted_record_ids() {
    let mut rng = Rng(0x5eed_cafe_1234_5678);
    let mod_a = rich_module(false);
    // Different record/type numbering (simulates OTA version with extra earlier records).
    let mod_b = rich_module(true);

    let mut src_vm = Vm::new(mod_a.clone(), LIMITS);
    let mut dst_old = Vm::new(mod_b.clone(), LIMITS);
    let mut dst_new = Vm::new(mod_b.clone(), LIMITS);

    // Map each type index in mod_a to the corresponding VM type index in src_vm and dst_* VMs.
    let type_count = mod_a.types.len();
    let rounds = if cfg!(miri) { 30 } else { 1000 };
    let clean_every = if cfg!(miri) { 10 } else { 25 };
    for round in 0..rounds {
        let arity = 1 + rng.below(4);
        let mut src_tys = Vec::with_capacity(arity);
        let mut dst_tys = Vec::with_capacity(arity);
        let mut src_vals = Vec::with_capacity(arity);
        for _ in 0..arity {
            let mod_ty = rng.below(type_count) as u16;
            let s_ty = src_vm.ty(mod_ty);
            let d_ty = dst_old.ty(mod_ty);
            src_tys.push(s_ty);
            dst_tys.push(d_ty);
            src_vals.push(rand_value(&mut rng, &mut src_vm, s_ty, 0));
        }

        // Old path: heap.value -> Vec<Value> -> dst_old.values
        let old_tree: Vec<Value> = src_vals
            .iter()
            .zip(&src_tys)
            .map(|(&v, &ty)| src_vm.heap.value(v, ty, crate::value::Records::Copied))
            .collect();
        let old_unpacked = dst_old.values(old_tree, &dst_tys).expect("old unpack");
        let old_back: Vec<Value> = old_unpacked
            .iter()
            .zip(&dst_tys)
            .map(|(&v, &ty)| dst_old.heap.value(v, ty, crate::value::Records::Copied))
            .collect();

        // New path: pack_values -> Packed -> dst_new.unpack_values
        let packed = src_vm
            .pack_values(&src_vals, &src_tys, 16 << 20)
            .expect("pack");
        let new_unpacked = dst_new
            .unpack_values(&packed, &dst_tys)
            .expect("new unpack");
        let new_back: Vec<Value> = new_unpacked
            .iter()
            .zip(&dst_tys)
            .map(|(&v, &ty)| dst_new.heap.value(v, ty, crate::value::Records::Copied))
            .collect();

        assert_eq!(old_back.len(), new_back.len(), "round {round}");
        for (i, (a, b)) in old_back.iter().zip(&new_back).enumerate() {
            assert!(
                same_value(a, b),
                "round {round} slot {i} mismatch:\nold={a:?}\nnew={b:?}\npacked={packed:?}"
            );
        }
        // Check `Heap::has` and budget accounting on every round.
        for (&v, &ty) in new_unpacked.iter().zip(&dst_tys) {
            assert!(dst_new.world.has(&dst_new.heap, v, ty), "round {round}");
        }
        dst_new.heap.count();

        // Periodically clean up both heaps to also exercise free-slot reuse (`Scatter` path!).
        if round % clean_every == clean_every - 1 {
            dst_new.clean(usize::MAX);
            dst_new.heap.count();
        }
    }
}

#[test]
fn depth_and_memory_limits_and_type_mismatches_refuse_like_old_way() {
    let m = rich_module(false);
    let mut vm = Vm::new(m.clone(), LIMITS);
    let mut dst = Vm::new(m, LIMITS);

    // 1. Cyclic Node -> Bug::Depth (both old measure and new pack_values).
    let node_ty = vm.ty(16);
    let node_rec = match vm.heap.types[usize::from(node_ty)] {
        Type::Record(r) => r,
        _ => unreachable!(),
    };
    let row = vm.heap.new_row(usize::from(node_rec), &[1, 0, 0]).unwrap();
    let next_col = vm.heap.tables[usize::from(node_rec)].first + 2;
    vm.heap.columns[next_col][place(row)] = row;
    let old_err = vm.heap.measure(
        row,
        node_ty,
        crate::value::Records::Copied,
        0,
        &mut u64::MAX.clone(),
    );
    assert_eq!(old_err, Err(Bug::Depth));
    let new_err = vm.pack_values(&[row], &[node_ty], 16 << 20);
    assert_eq!(new_err, Err(Bug::Depth));

    // 2. Non-zero Func -> refused on unpack (same as old Value::Record([])).
    let func_ty = vm.ty(24);
    let fn_val = crate::heap::func_value(0, 0);
    let old_val = vm
        .heap
        .value(fn_val, func_ty, crate::value::Records::Copied);
    assert!(dst.values(vec![old_val], &[func_ty]).is_none());
    let packed_fn = vm.pack_values(&[fn_val], &[func_ty], 16 << 20).unwrap();
    assert!(dst.unpack_values(&packed_fn, &[func_ty]).is_none());

    // Zero Func -> accepted as nil (0).
    let packed_nil_fn = vm.pack_values(&[0], &[func_ty], 16 << 20).unwrap();
    assert_eq!(dst.unpack_values(&packed_nil_fn, &[func_ty]), Some(vec![0]));

    // 3. Size limit -> Bug::Memory without allocating past limit (including > 4 GB past 32-bit offsets).
    let text_ty = vm.ty(3);
    let list_text_ty = vm.ty(6);
    let chunk = if cfg!(miri) { 2_000 } else { 100_000 };
    let limit = if cfg!(miri) { 20_000 } else { 1 << 20 };
    let big = vm.heap.text_from(&"x".repeat(chunk)).unwrap();
    let many = vm.heap.list_from(list_text_ty, &[big; 50]).unwrap();
    assert_eq!(
        vm.pack_values(&[many], &[list_text_ty], limit),
        Err(Bug::Memory)
    );
    if !cfg!(miri) {
        let mb = vm.heap.text_from(&"x".repeat(1 << 20)).unwrap();
        let huge = vm.heap.list_from(list_text_ty, &[mb; 5_000]).unwrap();
        assert_eq!(
            vm.pack_values(&[huge], &[list_text_ty], usize::MAX),
            Err(Bug::Memory)
        );
    }
    assert!(vm.pack_values(&[big], &[text_ty], chunk * 2).is_ok());

    // 4. Type mismatches -> refused without mutating dst.
    let int_ty = vm.ty(0);
    let num_ty = vm.ty(1);
    let bool_ty = vm.ty(2);
    let p_int = vm.pack_values(&[42], &[int_ty], 1 << 20).unwrap();
    assert!(dst.unpack_values(&p_int, &[num_ty]).is_none());
    assert!(dst.unpack_values(&p_int, &[bool_ty]).is_none());
    assert!(dst.unpack_values(&p_int, &[text_ty]).is_none());
    assert!(dst.unpack_values(&p_int, &[int_ty, int_ty]).is_none());
    assert!(dst.unpack_values(&p_int, &[]).is_none());
    dst.heap.count();
}

#[test]
fn damaged_packed_blocks_are_refused_without_panic_or_heap_change() {
    let m = rich_module(false);
    let mut src = Vm::new(m.clone(), LIMITS);
    let mut dst = Vm::new(m, LIMITS);
    let flat_list_ty = src.ty(14);
    let map_text_int_ty = src.ty(8);
    let list_list_int_ty = src.ty(20);
    let node_ty = src.ty(16);
    let text_ty = dst.ty(3);
    let bool_ty = dst.ty(2);
    let list_int_ty = dst.ty(5);
    let scope_ty = dst.ty(23);

    let mut rng = Rng(0xdead_beef_1111_2222);
    let flat_list = rand_value(&mut rng, &mut src, flat_list_ty, 0);
    let good_flat = src
        .pack_values(&[flat_list], &[flat_list_ty], 16 << 20)
        .unwrap();

    let before_held = dst.heap.held();
    let assert_refused = |dst: &mut Vm, p: &Packed, ty: u16, label: &str| {
        assert!(
            dst.unpack_values(p, &[ty]).is_none(),
            "damaged block should be refused: {label}"
        );
        assert_eq!(dst.heap.held(), before_held, "heap mutated on {label}");
        dst.heap.count();
    };

    // 1. Truncated words.
    let mut p = good_flat.clone();
    p.words.clear();
    assert_refused(&mut dst, &p, flat_list_ty, "empty words");

    // 2. Invalid UTF-8 in texts.
    let mut p = good_flat.clone();
    p.texts = vec![0xff, 0xfe];
    p.text_ends = vec![0, 2];
    assert_refused(&mut dst, &p, flat_list_ty, "invalid utf8");

    // 3. Text end cuts a multibyte UTF-8 character in half.
    let mut p = Packed {
        words: vec![1],
        texts: "é".as_bytes().to_vec(),
        text_ends: vec![0, 1, 2],
        types: vec![PackedType::Text],
        roots: vec![0],
        ..Packed::default()
    };
    assert_refused(&mut dst, &p, text_ty, "mid-char boundary");

    // 4. Non-monotonic / empty text span.
    p.texts = b"ab".to_vec();
    p.text_ends = vec![0, 1, 1, 2];
    assert_refused(&mut dst, &p, text_ty, "empty packed text");

    // 5. Out-of-bounds text handle.
    let p_oob_text = Packed {
        words: vec![99],
        texts: b"a".to_vec(),
        text_ends: vec![0, 1],
        types: vec![PackedType::Text],
        roots: vec![0],
        ..Packed::default()
    };
    assert_refused(&mut dst, &p_oob_text, text_ty, "oob text handle");

    // 6. Invalid bool (> 1).
    let p_bad_bool = Packed {
        words: vec![2],
        text_ends: vec![0],
        types: vec![PackedType::Bool],
        roots: vec![0],
        ..Packed::default()
    };
    assert_refused(&mut dst, &p_bad_bool, bool_ty, "bool == 2");

    // 7. Cyclic list (list 1 contains list 1).
    let p_cyc_list = Packed {
        words: vec![1, 1],
        text_ends: vec![0],
        lists: vec![ListSpan { start: 1, len: 1 }],
        types: vec![PackedType::List(1), PackedType::List(0)],
        roots: vec![0],
        ..Packed::default()
    };
    assert_refused(&mut dst, &p_cyc_list, list_list_int_ty, "cyclic list");

    // 8. List span overflowing words.
    let p_oob_list = Packed {
        words: vec![1],
        text_ends: vec![0],
        lists: vec![ListSpan {
            start: u32::MAX,
            len: 2,
        }],
        types: vec![PackedType::List(1), PackedType::Int],
        roots: vec![0],
        ..Packed::default()
    };
    assert_refused(&mut dst, &p_oob_list, list_int_ty, "overflowing list span");

    // 9. Map with duplicate text keys (even with two distinct packed text indices holding "a").
    let p_dup_map = Packed {
        words: vec![1, 1, 2, 10, 20],
        texts: b"aa".to_vec(),
        text_ends: vec![0, 1, 2],
        maps: vec![MapSpan {
            keys: 1,
            values: 3,
            len: 2,
        }],
        types: vec![PackedType::Map(1, 2), PackedType::Text, PackedType::Int],
        roots: vec![0],
        ..Packed::default()
    };
    assert_refused(
        &mut dst,
        &p_dup_map,
        map_text_int_ty,
        "duplicate map text keys",
    );

    // 10. Cyclic record (Node row 1 points to row 1).
    let p_cyc_rec = Packed {
        words: vec![1, 42, 0, 1],
        text_ends: vec![0],
        tables: vec![TableSpan {
            start: 1,
            rows: 1,
            width: 3,
        }],
        types: vec![
            PackedType::Record(0),
            PackedType::Int,
            PackedType::Text,
            PackedType::Opt(0),
        ],
        field_types: vec![1, 2, 3],
        roots: vec![0],
        ..Packed::default()
    };
    assert_refused(&mut dst, &p_cyc_rec, node_ty, "cyclic record");

    // 11. Wrong record width.
    let mut p_width = p_cyc_rec.clone();
    p_width.tables[0].width = 2;
    p_width.field_types.pop();
    assert_refused(&mut dst, &p_width, node_ty, "wrong record width");

    // 12. Invalid scope handle (non-zero unknown scope).
    let p_scope = Packed {
        words: vec![999],
        text_ends: vec![0],
        types: vec![PackedType::Scope],
        roots: vec![0],
        ..Packed::default()
    };
    assert_refused(&mut dst, &p_scope, scope_ty, "unknown scope");
}

#[test]
fn unpacking_during_active_gc_mark_and_sweep_preserves_all_values_and_counts() {
    let m = rich_module(false);
    let mut src = Vm::new(m.clone(), LIMITS);
    let mut dst = Vm::new(m.clone(), LIMITS);

    // Build a flat list to pack.
    let flat_rec = match src.heap.types[usize::from(src.ty(12))] {
        Type::Record(r) => r,
        _ => unreachable!(),
    };
    let count = if cfg!(miri) { 40i64 } else { 300i64 };
    let mut rows = Vec::new();
    for i in 0..count {
        let s = src.heap.text_from(&format!("item {i}")).unwrap();
        let r = src
            .heap
            .new_row(
                usize::from(flat_rec),
                &[
                    i as u64,
                    s,
                    0,
                    (i as f64).to_bits(),
                    (i & 1) as u64,
                    i as u64,
                ],
            )
            .unwrap();
        rows.push(r);
    }
    let flat_list_ty = src.ty(14);
    let list = src.heap.list_from(flat_list_ty, &rows).unwrap();
    let expected = src
        .heap
        .value(list, flat_list_ty, crate::value::Records::Copied);
    let packed = src.pack_values(&[list], &[flat_list_ty], 16 << 20).unwrap();

    // Seed dst with garbage + a kept slot so incremental GC enters Mark and Sweep phases.
    let slot = dst.add_slot(14);
    let mut seed_rows = Vec::new();
    let seed_count = if cfg!(miri) { 30i64 } else { 200i64 };
    for i in 0..seed_count {
        let s = dst.heap.text_from(&format!("old {i}")).unwrap();
        let r = dst
            .heap
            .new_row(usize::from(flat_rec), &[i as u64, s, 0, 0, 0, 0])
            .unwrap();
        seed_rows.push(r);
    }
    let seed_list = dst.heap.list_from(dst.ty(14), &seed_rows).unwrap();
    dst.set_slot(slot, seed_list).unwrap();
    // Force incremental cleanup to enter `Phase::Mark` and stop halfway.
    dst.heap.clean_at(0);
    dst.clean(10);
    assert_eq!(dst.heap.phase, Phase::Mark);

    // Unpack during `Phase::Mark`, store into slot, finish GC cycle, and check value survived!
    let unpacked = dst.unpack_values(&packed, &[dst.ty(14)]).unwrap()[0];
    dst.set_slot(slot, unpacked).unwrap();
    dst.clean(usize::MAX);
    assert_eq!(dst.heap.phase, Phase::Idle);
    dst.heap.count();
    let got = dst
        .heap
        .value(dst.slot(slot), dst.ty(14), crate::value::Records::Copied);
    assert!(same_value(&expected, &got));

    // Now enter `Phase::Sweep` and unpack again (also exercises free-slot reuse!).
    dst.heap.clean_at(0);
    let mut entered_sweep = false;
    for _ in 0..1000 {
        dst.clean(40);
        if matches!(dst.heap.phase, Phase::Sweep(_)) {
            entered_sweep = true;
            break;
        }
    }
    assert!(entered_sweep, "should enter Phase::Sweep");
    let unpacked2 = dst.unpack_values(&packed, &[dst.ty(14)]).unwrap()[0];
    dst.set_slot(slot, unpacked2).unwrap();
    dst.clean(usize::MAX);
    assert_eq!(dst.heap.phase, Phase::Idle);
    dst.heap.count();
    let got2 = dst
        .heap
        .value(dst.slot(slot), dst.ty(14), crate::value::Records::Copied);
    assert!(same_value(&expected, &got2));

    // On a clean heap, unpack once, place a sentinel row and text at the tail, then drop the first
    // batch so GC leaves a contiguous interior hole (exercising `find_contiguous_free` + `claim_contiguous`).
    let mut dst2 = Vm::new(m, LIMITS);
    let slot2 = dst2.add_slot(14);
    let sentinel_slot = dst2.add_slot(12);
    let first_batch = dst2.unpack_values(&packed, &[dst2.ty(14)]).unwrap()[0];
    dst2.set_slot(slot2, first_batch).unwrap();
    let sentinel_text = dst2.heap.text_from("sentinel").unwrap();
    let sentinel_row = dst2
        .heap
        .new_row(usize::from(flat_rec), &[999, sentinel_text, 0, 0, 0, 0])
        .unwrap();
    dst2.set_slot(sentinel_slot, sentinel_row).unwrap();
    dst2.set_slot(slot2, 0).unwrap();
    dst2.heap.clean_at(0);
    dst2.clean(usize::MAX);
    assert_eq!(dst2.heap.phase, Phase::Idle);
    let col0_idx = dst2.heap.tables[usize::from(flat_rec)].first;
    let texts_before = dst2.heap.texts.len();
    let col0_before = dst2.heap.columns[col0_idx].len();

    let unpacked3 = dst2.unpack_values(&packed, &[dst2.ty(14)]).unwrap()[0];
    assert_eq!(
        dst2.heap.texts.len(),
        texts_before,
        "interior texts reused in place"
    );
    assert_eq!(
        dst2.heap.columns[col0_idx].len(),
        col0_before,
        "interior rows reused in place"
    );
    dst2.set_slot(slot2, unpacked3).unwrap();
    dst2.clean(usize::MAX);
    dst2.heap.count();
    let got3 = dst2
        .heap
        .value(dst2.slot(slot2), dst2.ty(14), crate::value::Records::Copied);
    assert!(same_value(&expected, &got3));
    let sentinel_ty = dst2.ty(12);
    let sentinel_h = dst2.slot(sentinel_slot);
    let sentinel_val = dst2
        .heap
        .value(sentinel_h, sentinel_ty, crate::value::Records::Copied);
    assert!(matches!(sentinel_val, Value::Record(ref fs) if fs[0] == Value::Int(999)));
}
