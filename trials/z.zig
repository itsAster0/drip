const Ins = extern struct { op: u8, a: u8, b: u8, c: u8, k: i32 };
const List = extern struct { p: [*]i64, len: u64 };
const Back = extern struct { pc: [*]const Ins, r: [*]i64 };
const Vm = extern struct { code: [*]const Ins, top: [*]i64, lists: [*]List, nums: [*]const f64, frames: [*]Back, fp: [*]Back, steps: u64, out: i64 };
const Op = enum(u8) { CONSTI, ADDI, ADDIK, MULIK, REMIK, JGEIK, JGEI, JLEI, CALL, RET, LOOP, GET, GETAT, SET, SETAT, PUSH, CONSTN, ADDN, MULN, TONUM, SCALEN, MULADDN };
inline fn n(x: i64) f64 { return @bitCast(x); }
inline fn b(x: f64) i64 { return @bitCast(x); }
inline fn op(i: [*]const Ins) Op { return @enumFromInt(i[0].op); }
inline fn at(m: *Vm, k: i32) [*]const Ins { return m.code + @as(usize, @intCast(k)); }
export fn run_zig(m: *Vm, start: u64) c_int {
    m.fp = m.frames;
    var i = m.code + start;
    var r = m.top - 16384;
    var steps: u64 = 0;
    sw: switch (op(i)) {
        .CONSTI => { r[i[0].a] = i[0].k; i += 1; continue :sw op(i); },
        .CONSTN => { r[i[0].a] = b(m.nums[@intCast(i[0].k)]); i += 1; continue :sw op(i); },
        .ADDI => { const s = @addWithOverflow(r[i[0].b], r[i[0].c]); if (s[1] != 0) return 0; r[i[0].a] = s[0]; i += 1; continue :sw op(i); },
        .ADDIK => { const s = @addWithOverflow(r[i[0].b], @as(i64, i[0].k)); if (s[1] != 0) return 0; r[i[0].a] = s[0]; i += 1; continue :sw op(i); },
        .MULIK => { const s = @mulWithOverflow(r[i[0].b], @as(i64, i[0].k)); if (s[1] != 0) return 0; r[i[0].a] = s[0]; i += 1; continue :sw op(i); },
        .REMIK => { const x = r[i[0].b]; const k: u32 = @intCast(i[0].k);
            if (@as(u64, @bitCast(x)) <= 4294967295) { r[i[0].a] = @as(u32, @intCast(x)) % k; } else { r[i[0].a] = @mod(x, @as(i64, i[0].k)); }
            i += 1; continue :sw op(i); },
        .ADDN => { r[i[0].a] = b(n(r[i[0].b]) + n(r[i[0].c])); i += 1; continue :sw op(i); },
        .MULN => { r[i[0].a] = b(n(r[i[0].b]) * n(r[i[0].c])); i += 1; continue :sw op(i); },
        .TONUM => { r[i[0].a] = b(@floatFromInt(r[i[0].b])); i += 1; continue :sw op(i); },
        .SCALEN => { r[i[0].a] = b(@as(f64, @floatFromInt(r[i[0].b])) * n(r[i[0].c])); i += 1; continue :sw op(i); },
        .MULADDN => { r[i[0].a] = b(n(r[i[0].a]) * n(r[i[0].b]) + n(r[i[0].c])); i += 1; continue :sw op(i); },
        .JGEIK => { i = if (r[i[0].a] >= i[0].c) at(m, i[0].k) else i + 1; continue :sw op(i); },
        .JGEI => { i = if (r[i[0].a] >= r[i[0].b]) at(m, i[0].k) else i + 1; continue :sw op(i); },
        .JLEI => { i = if (r[i[0].a] <= r[i[0].b]) at(m, i[0].k) else i + 1; continue :sw op(i); },
        .CALL => { steps += 1; m.fp[0] = .{ .pc = i + 1, .r = r }; m.fp += 1; r += i[0].b; if (@intFromPtr(r) > @intFromPtr(m.top - 256)) return 0; i = at(m, i[0].k); continue :sw op(i); },
        .RET => { const v = r[i[0].a]; r[0] = v; if (m.fp == m.frames) { m.out = v; return 1; } m.fp -= 1; r = m.fp[0].r; i = m.fp[0].pc; continue :sw op(i); },
        .LOOP => { steps += 1; if (steps > 100000000) return 0; const x = r[i[0].a] + 1; r[i[0].a] = x; i = if (x < r[i[0].b]) at(m, i[0].k) else i + 1; continue :sw op(i); },
        .GET => { const l = &m.lists[@intCast(r[i[0].b])]; const x: u64 = @bitCast(r[i[0].c]); if (x >= l.len) return 0; r[i[0].a] = l.p[x]; i += 1; continue :sw op(i); },
        .GETAT => { const l = &m.lists[@intCast(r[i[0].b])]; const x: u64 = @bitCast(r[i[0].c] + i[0].k); if (x >= l.len) return 0; r[i[0].a] = l.p[x]; i += 1; continue :sw op(i); },
        .SET => { const l = &m.lists[@intCast(r[i[0].a])]; const x: u64 = @bitCast(r[i[0].b]); if (x >= l.len) return 0; l.p[x] = r[i[0].c]; i += 1; continue :sw op(i); },
        .SETAT => { const l = &m.lists[@intCast(r[i[0].a])]; const x: u64 = @bitCast(r[i[0].b] + i[0].k); if (x >= l.len) return 0; l.p[x] = r[i[0].c]; i += 1; continue :sw op(i); },
        .PUSH => { const l = &m.lists[@intCast(r[i[0].a])]; l.p[l.len] = r[i[0].b]; l.len += 1; i += 1; continue :sw op(i); },
    }
}
