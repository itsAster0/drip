use crate::Vm;
use crate::heap::{Heap, SOME_ZERO};
use crate::load::Func;
use drip_code::{Bug, Ins, Op};

/// Copied and zeroed for every call without looking at how many are needed.
const INPUTS: usize = 2;
const ZEROS: usize = 8;
const _: () = assert!(INPUTS <= crate::load::SPARE && ZEROS <= crate::load::SPARE);

impl Vm {
    /// # Safety
    /// The module keeps the rules of the check, `limits.depth` isn't 0, and the first registers in `stack` hold good
    /// values for the types of this function.
    pub(crate) unsafe fn go(&mut self, func: usize) -> Result<Option<u64>, Bug> {
        let heap = &mut self.heap;
        let (ints, nums) = (self.module.ints.as_ptr(), self.module.nums.as_ptr());
        let code = self.code.as_ptr();
        let funcs = self.funcs.as_ptr();
        let calls = &mut self.calls[..];
        let mut depth = 0;
        let mut r = self.stack.as_mut_ptr();
        // When cleanup is due, the steps that are left move to `later`. So `Call`, `Back` and `Loop` find out about
        // it without a second test.
        let (mut steps, mut later) = (self.limits.steps, 0);

        // SAFETY: the check promises that
        // - `i` stays in the code: jumps lead into the same function, and its last instruction never goes on;
        // - registers are below the number that the function has, and constants, functions and fields exist;
        // - a register always holds a value of its type, so what it points to is in its table. Cleanup keeps that,
        //   because it starts from the registers of every running function.
        // The stack has room for `limits.depth` frames of the largest function and `SPARE` more registers, and a
        // `Call` past that depth is a bug. All of the stack was zeroed when it was made. Nothing else uses the
        // stack, the code, the constants or the functions while this runs.
        unsafe {
            let mut i = code.add((*funcs.add(func)).start as usize);

            macro_rules! a {
                () => {
                    *r.add(usize::from((*i).a))
                };
            }
            macro_rules! b {
                () => {
                    *r.add(usize::from((*i).b))
                };
            }
            macro_rules! c {
                () => {
                    *r.add(usize::from((*i).c))
                };
            }
            macro_rules! int {
                ($slot:expr) => {
                    $slot.cast_signed()
                };
            }
            macro_rules! num {
                ($slot:expr) => {
                    f64::from_bits($slot)
                };
            }
            macro_rules! set_int {
                ($value:expr) => {
                    match $value {
                        Some(value) => a!() = value.cast_unsigned(),
                        None => return Err(Bug::Overflow),
                    }
                };
            }
            macro_rules! set_num {
                ($value:expr) => {
                    a!() = f64::to_bits($value)
                };
            }
            macro_rules! jump {
                () => {{
                    i = i.offset((*i).k as isize);
                    continue;
                }};
            }
            // Cleanup waits for the next step, where no instruction is half done.
            macro_rules! made {
                () => {
                    if heap.is_due() && later == 0 {
                        later = steps;
                        steps = 0;
                    }
                };
            }
            macro_rules! step {
                () => {
                    if steps == 0 {
                        if later == 0 {
                            return Err(Bug::Time);
                        }
                        clean(heap, &self.funcs, &self.code, &calls[..depth], i, r);
                        steps = later;
                        later = 0;
                        steps -= 1;
                        made!();
                    } else {
                        steps -= 1;
                    }
                };
            }

            made!();
            loop {
                match (*i).op {
                    Op::Int => a!() = i64::from((*i).k).cast_unsigned(),
                    Op::IntK => a!() = (*ints.add((*i).k as usize)).cast_unsigned(),
                    Op::Num => set_num!(*nums.add((*i).k as usize)),
                    Op::Bool => a!() = (*i).k as u64,
                    // Place 0 is the empty text, and the module's own ones follow.
                    Op::Text => a!() = (*i).k as u64 + 1,
                    Op::Move => {
                        let value = b!();
                        heap.share((*i).c, value);
                        a!() = value;
                    }

                    Op::AddI => set_int!(int!(b!()).checked_add(int!(c!()))),
                    Op::SubI => set_int!(int!(b!()).checked_sub(int!(c!()))),
                    Op::MulI => set_int!(int!(b!()).checked_mul(int!(c!()))),
                    Op::DivI => {
                        let (x, y) = (int!(b!()), int!(c!()));
                        if y == 0 {
                            return Err(Bug::DivZero);
                        }
                        let Some(z) = x.checked_div(y) else {
                            return Err(Bug::Overflow);
                        };
                        // Rust rounds towards zero.
                        let less = x % y != 0 && (x < 0) != (y < 0);
                        a!() = (z - i64::from(less)).cast_unsigned();
                    }
                    Op::RemI => {
                        let (x, y) = (int!(b!()), int!(c!()));
                        if y == 0 {
                            return Err(Bug::DivZero);
                        }
                        let z = x.wrapping_rem(y);
                        let other = z != 0 && (z < 0) != (y < 0);
                        a!() = (if other { z + y } else { z }).cast_unsigned();
                    }
                    Op::AddIK => set_int!(int!(b!()).checked_add(i64::from((*i).k))),
                    Op::MulIK => set_int!(int!(b!()).checked_mul(i64::from((*i).k))),
                    Op::RemIK => {
                        let (x, y) = (b!(), (*i).k as u32);
                        // Dividing 32 bits is much faster on many processors. The check wants k > 0.
                        a!() = match u32::try_from(x) {
                            Ok(x) if y != 0 => u64::from(x % y),
                            _ => int!(x).wrapping_rem_euclid(i64::from(y)).cast_unsigned(),
                        };
                    }

                    Op::AddN => set_num!(num!(b!()) + num!(c!())),
                    Op::SubN => set_num!(num!(b!()) - num!(c!())),
                    Op::MulN => set_num!(num!(b!()) * num!(c!())),
                    Op::DivN => set_num!(num!(b!()) / num!(c!())),
                    Op::ToNum => set_num!(int!(b!()) as f64),
                    Op::Floor => {
                        let x = num!(b!()).floor();
                        // 2^63 is the first one too large, and nothing is true of not-a-number.
                        if !(x >= i64::MIN as f64 && x < -(i64::MIN as f64)) {
                            return Err(Bug::Overflow);
                        }
                        a!() = (x as i64).cast_unsigned();
                    }
                    Op::ScaleN => set_num!(int!(b!()) as f64 * num!(c!())),
                    Op::MulAddN => set_num!(num!(a!()) * num!(b!()) + num!(c!())),

                    Op::EqI | Op::EqR => a!() = u64::from(b!() == c!()),
                    Op::LtI => a!() = u64::from(int!(b!()) < int!(c!())),
                    Op::LeI => a!() = u64::from(int!(b!()) <= int!(c!())),
                    Op::EqN => a!() = u64::from(num!(b!()) == num!(c!())),
                    Op::LtN => a!() = u64::from(num!(b!()) < num!(c!())),
                    Op::LeN => a!() = u64::from(num!(b!()) <= num!(c!())),
                    Op::EqT => a!() = u64::from(heap.same_text(b!(), c!())),
                    Op::Not => a!() = b!() ^ 1,

                    Op::Jump => jump!(),
                    Op::Back => {
                        step!();
                        jump!()
                    }
                    Op::JumpIf => {
                        if a!() != 0 {
                            jump!()
                        }
                    }
                    Op::JumpNot => {
                        if a!() == 0 {
                            jump!()
                        }
                    }
                    Op::JumpLtI => {
                        if int!(a!()) < int!(b!()) {
                            jump!()
                        }
                    }
                    Op::JumpLeI => {
                        if int!(a!()) <= int!(b!()) {
                            jump!()
                        }
                    }
                    Op::JumpLtIK => {
                        if int!(a!()) < i64::from((*i).c) {
                            jump!()
                        }
                    }
                    Op::Loop => {
                        step!();
                        set_int!(int!(a!()).checked_add(1));
                        if int!(a!()) < int!(b!()) {
                            jump!()
                        }
                    }

                    Op::Some => {
                        let value = b!();
                        heap.share((*i).c, value);
                        a!() = if value == 0 { SOME_ZERO } else { value };
                    }
                    Op::Nil => a!() = 0,
                    Op::JumpNil => {
                        let value = b!();
                        if value == 0 {
                            jump!()
                        }
                        heap.share((*i).c, value);
                        a!() = if value == SOME_ZERO { 0 } else { value };
                    }

                    Op::Call => {
                        step!();
                        if depth == calls.len() {
                            return Err(Bug::Depth);
                        }
                        *calls.get_unchecked_mut(depth) = i.offset_from_unsigned(code) as u32;
                        depth += 1;
                        let to = &*funcs.add((*i).k as usize);
                        let from = r.add(usize::from((*i).b));
                        r = r.add(usize::from((*i).c) + 1);
                        let inputs = usize::from(to.inputs);
                        // One by one: a wide read of registers that were just written waits for those writes.
                        *r = *from;
                        *r.add(1) = *from.add(1);
                        if inputs > INPUTS {
                            r.copy_from_nonoverlapping(from, inputs);
                        }
                        r.add(inputs).cast::<[u64; ZEROS]>().write([0; ZEROS]);
                        if to.regs > inputs + ZEROS {
                            let rest = to.regs - inputs - ZEROS;
                            r.add(inputs + ZEROS).write_bytes(0, rest);
                        }
                        i = code.add(to.start as usize);
                        continue;
                    }
                    Op::Ret => {
                        let value = a!();
                        if depth == 0 {
                            return Ok(Some(value));
                        }
                        depth -= 1;
                        i = code.add(*calls.get_unchecked(depth) as usize);
                        r = r.sub(usize::from((*i).c) + 1);
                        a!() = value;
                    }
                    Op::RetNone => {
                        if depth == 0 {
                            return Ok(None);
                        }
                        depth -= 1;
                        i = code.add(*calls.get_unchecked(depth) as usize);
                        r = r.sub(usize::from((*i).c) + 1);
                    }
                    Op::Stop => return Err(Bug::Stop((*i).k)),

                    Op::New => {
                        let record = (*i).k as usize;
                        let width = heap.tables.get_unchecked(record).width;
                        let fields = std::slice::from_raw_parts(r.add(usize::from((*i).b)), width);
                        a!() = heap.new_row(record, fields)?;
                        made!();
                    }
                    Op::GetF => {
                        let column = heap.columns.get_unchecked((*i).k as usize);
                        let value = *column.get_unchecked(b!() as usize);
                        heap.share((*i).c, value);
                        a!() = value;
                    }
                    Op::SetF => {
                        let (row, value) = (a!(), b!());
                        if row == 0 {
                            return Err(Bug::NoRecord);
                        }
                        heap.share((*i).c, value);
                        let column = heap.columns.get_unchecked_mut((*i).k as usize);
                        *column.get_unchecked_mut(row as usize) = value;
                    }

                    Op::NewL | Op::NewM => a!() = 0,
                    Op::LenL => a!() = heap.lists.get_unchecked(b!() as usize).items.len() as u64,
                    Op::GetL => {
                        let list = heap.lists.get_unchecked(b!() as usize);
                        let Some(&value) = list.items.get(c!() as usize) else {
                            return Err(Bug::Range);
                        };
                        let share = list.share;
                        heap.share(share, value);
                        a!() = value;
                    }
                    Op::TryL => {
                        let list = heap.lists.get_unchecked(b!() as usize);
                        let Some(&value) = list.items.get(c!() as usize) else {
                            jump!()
                        };
                        let share = list.share;
                        heap.share(share, value);
                        a!() = value;
                    }
                    Op::SetL => {
                        let (at, value) = (b!() as usize, c!());
                        let mut list = heap.lists.get_unchecked_mut(a!() as usize);
                        if at >= list.items.len() {
                            return Err(Bug::Range);
                        }
                        if list.shared {
                            a!() = heap.copy_list(a!(), None)?;
                            made!();
                            list = heap.lists.get_unchecked_mut(a!() as usize);
                        }
                        *list.items.get_unchecked_mut(at) = value;
                        let share = list.share;
                        heap.share(share, value);
                    }
                    Op::Push => {
                        let value = b!();
                        let list = heap.lists.get_unchecked_mut(a!() as usize);
                        let room = list.items.len() < list.items.capacity();
                        if room && !list.shared && list.share == 0 {
                            list.items.push(value);
                        } else {
                            a!() = heap.push(a!(), value, (*i).k as u16)?;
                            made!();
                        }
                    }
                    Op::RemoveL => {
                        a!() = heap.remove_item(a!(), b!() as usize)?;
                        made!();
                    }

                    Op::LenM => a!() = heap.maps.get_unchecked(b!() as usize).keys.len() as u64,
                    Op::TryM => {
                        let Some(at) = heap.find(b!(), c!()) else {
                            jump!()
                        };
                        let map = heap.maps.get_unchecked(b!() as usize);
                        let (share, value) = (map.share, *map.values.get_unchecked(at));
                        heap.share(share, value);
                        a!() = value;
                    }
                    Op::SetM => {
                        a!() = heap.set_key(a!(), b!(), c!(), (*i).k as u16)?;
                        made!();
                    }
                    Op::RemoveM => {
                        a!() = heap.remove_key(a!(), b!())?;
                        made!();
                    }
                    Op::KeyM => {
                        let map = heap.maps.get_unchecked(b!() as usize);
                        let Some(&key) = map.keys.get(c!() as usize) else {
                            return Err(Bug::Range);
                        };
                        a!() = key;
                    }

                    Op::Join => {
                        a!() = heap.join(b!(), c!())?;
                        made!();
                    }
                    Op::LenT => a!() = heap.text_len(b!()) as u64,
                    Op::IntT => {
                        a!() = heap.int_text(int!(b!()))?;
                        made!();
                    }
                }
                i = i.add(1);
            }
        }
    }
}

/// Cleans up with the registers of all running functions as roots.
///
/// # Safety
/// `i` points into `code`, `r` to the registers of its function, and `calls` holds the `Call` that each caller is at.
#[cold]
#[inline(never)]
unsafe fn clean(
    heap: &mut Heap,
    funcs: &[Func],
    code: &[Ins],
    calls: &[u32],
    i: *const Ins,
    mut r: *const u64,
) {
    let refs = |at: usize| {
        let after = funcs.partition_point(|func| func.start as usize <= at);
        funcs[after - 1].refs.iter()
    };
    // SAFETY: the caller promises that `i` points into `code`.
    let at = unsafe { i.offset_from_unsigned(code.as_ptr()) };
    let frames = std::iter::once((r, at)).chain(calls.iter().rev().map(|&call| {
        let call = call as usize;
        // SAFETY: `Call` moved `r` up by this much, so this is the frame of the caller.
        r = unsafe { r.sub(usize::from(code[call].c) + 1) };
        (r, call)
    }));
    heap.clean(frames.flat_map(|(r, at)| {
        // SAFETY: these registers belong to the function that runs in this frame.
        refs(at).map(move |&(reg, kind)| (kind, unsafe { *r.add(usize::from(reg)) }))
    }));
}
