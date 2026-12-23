#![allow(clippy::all)]
#[repr(u8)] #[derive(Clone, Copy)] #[allow(dead_code)]
pub enum Op { ConstI, AddI, AddIK, MulIK, RemIK, JgeIK, JgeI, JleI, Call, Ret, Loop, Get, GetAt, Set, SetAt, Push, ConstN, AddN, MulN, ToNum, ScaleN, MulAddN }
#[repr(C)] #[derive(Clone, Copy)] pub struct Ins { op: Op, a: u8, b: u8, c: u8, k: i32 }
#[repr(C)] pub struct List { p: *mut i64, len: u64 }
#[repr(C)] #[derive(Clone, Copy)] pub struct Back { pc: *const Ins, r: *mut i64 }
#[repr(C)] pub struct Vm { code: *const Ins, top: *mut i64, lists: *mut List, nums: *const f64, frames: *mut Back, fp: *mut Back, steps: u64, out: i64 }
#[no_mangle] pub unsafe extern "C" fn run_rust(m: &mut Vm, start: u64) -> i32 { unsafe {
    m.fp = m.frames;
    let mut i = m.code.add(start as usize);
    let mut r = m.top.sub(16384);
    let mut steps = 0u64;
    macro_rules! a { () => { *r.add((*i).a as usize) } }
    macro_rules! b { () => { *r.add((*i).b as usize) } }
    macro_rules! c { () => { *r.add((*i).c as usize) } }
    macro_rules! n { ($e:expr) => { f64::from_bits($e as u64) } }
    macro_rules! k { () => { (*i).k as i64 } }
    macro_rules! to { () => {{ i = m.code.add((*i).k as usize); continue }} }
    loop {
        match (*i).op {
            Op::ConstI => a!() = k!(),
            Op::ConstN => a!() = (*m.nums.add((*i).k as usize)).to_bits() as i64,
            Op::AddI => match b!().checked_add(c!()) { Some(s) => a!() = s, None => return 0 },
            Op::AddIK => match b!().checked_add(k!()) { Some(s) => a!() = s, None => return 0 },
            Op::MulIK => match b!().checked_mul(k!()) { Some(s) => a!() = s, None => return 0 },
            Op::RemIK => { let x = b!(); let d = (*i).k as u32; if d == 0 { return 0 } a!() = if x as u64 <= 4294967295 { (x as u32 % d) as i64 } else { x.wrapping_rem_euclid(d as i64) } }
            Op::AddN => a!() = (n!(b!()) + n!(c!())).to_bits() as i64,
            Op::MulN => a!() = (n!(b!()) * n!(c!())).to_bits() as i64,
            Op::ToNum => a!() = (b!() as f64).to_bits() as i64,
            Op::ScaleN => a!() = (b!() as f64 * n!(c!())).to_bits() as i64,
            Op::MulAddN => a!() = (n!(a!()) * n!(b!()) + n!(c!())).to_bits() as i64,
            Op::JgeIK => if a!() >= (*i).c as i64 { to!() },
            Op::JgeI => if a!() >= b!() { to!() },
            Op::JleI => if a!() <= b!() { to!() },
            Op::Call => { steps += 1; *m.fp = Back { pc: i.add(1), r }; m.fp = m.fp.add(1); r = r.add((*i).b as usize); if r > m.top.sub(256) { return 0 } to!() }
            Op::Ret => { let v = a!(); *r = v; if m.fp == m.frames { m.out = v; return 1 } m.fp = m.fp.sub(1); r = (*m.fp).r; i = (*m.fp).pc; continue }
            Op::Loop => { steps += 1; if steps > 100_000_000 { return 0 } let x = a!().wrapping_add(1); a!() = x; if x < b!() { to!() } }
            Op::Get => { let l = &*m.lists.add(b!() as usize); let x = c!() as u64; if x >= l.len { return 0 } a!() = *l.p.add(x as usize) }
            Op::GetAt => { let l = &*m.lists.add(b!() as usize); let x = c!().wrapping_add(k!()) as u64; if x >= l.len { return 0 } a!() = *l.p.add(x as usize) }
            Op::Set => { let l = &*m.lists.add(a!() as usize); let x = b!() as u64; if x >= l.len { return 0 } *l.p.add(x as usize) = c!() }
            Op::SetAt => { let l = &*m.lists.add(a!() as usize); let x = b!().wrapping_add(k!()) as u64; if x >= l.len { return 0 } *l.p.add(x as usize) = c!() }
            Op::Push => { let l = &mut *m.lists.add(a!() as usize); *l.p.add(l.len as usize) = b!(); l.len += 1 }
        }
        i = i.add(1);
    }
} }
