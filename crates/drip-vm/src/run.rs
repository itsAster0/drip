use crate::Vm;
use crate::heap::{Heap, SOME_ZERO};
use crate::load::{Do, Func, SPARE, Step};
use drip_code::Bug;

/// What a small function gets without looking at how much it needs.
pub const INPUTS: usize = 2;
pub const ZEROS: usize = 8;
const _: () = assert!(INPUTS <= SPARE && ZEROS <= SPARE);

const STEPS: u64 = u32::MAX as u64;
const ONE_CALL: u64 = 1 << 32;

/// Where the first function goes back to.
const NOWHERE: u64 = u64::MAX;

/// The place of a `Call`, and how far it moves the registers. Both in one slot, so that going back waits for only one
/// read.
fn way_back(at: usize, size: usize) -> u64 {
    (size as u64) << 32 | at as u64
}

fn caller(way_back: u64) -> (usize, usize) {
    (way_back as u32 as usize, (way_back >> 32) as usize)
}

impl Vm {
    /// # Safety
    /// The module keeps the rules of the check, `limits.depth` isn't 0, and `stack` holds, from place 1, good
    /// values for the registers of this function.
    pub(crate) unsafe fn go(&mut self, func: usize) -> Result<Option<u64>, Bug> {
        let heap = &mut self.heap;
        let (ints, nums) = (self.module.ints.as_ptr(), self.module.nums.as_ptr());
        let code = self.code.as_ptr();
        let funcs = self.funcs.as_ptr();
        self.stack[0] = NOWHERE;
        // Calls that may still go inside this one, and in the low half steps. Together they take one register, and the
        // loop has few. The other steps are in `later`. When cleanup is due, all of them go there, so that `Call`,
        // `Back` and `Loop` find out about it without a second test.
        let mut left = u64::from(self.limits.depth - 1) << 32;
        let later = &mut self.later;
        *later = self.limits.steps;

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
            // The place before the registers of a function says where its caller goes on.
            let mut r = self.stack.as_mut_ptr().add(1);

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
                    if heap.is_due() {
                        *later += left & STEPS;
                        left &= !STEPS;
                    }
                };
            }
            macro_rules! step {
                () => {
                    if left & STEPS == 0 {
                        if *later == 0 {
                            return Err(Bug::Time);
                        }
                        if heap.is_due() {
                            clean(heap, &self.funcs, &self.code, i, r);
                        }
                        let some = STEPS.min(*later);
                        *later -= some;
                        left |= some;
                        left -= 1;
                        made!();
                    } else {
                        left -= 1;
                    }
                };
            }
            macro_rules! call {
                () => {{
                        step!();
                        if left < ONE_CALL {
                            return Err(Bug::Depth);
                        }
                        left -= ONE_CALL;
                        let from = r.add(usize::from((*i).b));
                        // Over the last register of this function and the place for the way back.
                        let size = usize::from((*i).c) + 2;
                        r = r.add(size);
                        *r.sub(1) = way_back(i.offset_from_unsigned(code), size);
                        i = i.offset((*i).k as isize);
                        let head = i.sub(1);
                        // One by one: a wide read of registers that were just written waits for those writes.
                        *r = *from;
                        *r.add(1) = *from.add(1);
                        r.add(usize::from((*head).a))
                            .cast::<[u64; ZEROS]>()
                            .write([0; ZEROS]);
                        if (*head).c != 0 {
                            large_frame(from, r, head);
                        }
                        continue;
                                    }};
            }
            macro_rules! ret {
                ($value:expr) => {{
                    let value = $value;
                    let back = *r.sub(1);
                    if back == NOWHERE {
                        return Ok(Some(value));
                    }
                    left += ONE_CALL;
                    let (at, size) = caller(back);
                    i = code.add(at);
                    r = r.sub(size);
                    a!() = value;
                }};
            }

            loop {
                match (*i).op {
                    Do::Int => a!() = i64::from((*i).k).cast_unsigned(),
                    Do::IntK => a!() = (*ints.add((*i).k as usize)).cast_unsigned(),
                    Do::Num => set_num!(*nums.add((*i).k as usize)),
                    Do::Bool => a!() = (*i).k as u64,
                    // Place 0 is the empty text, and the module's own ones follow.
                    Do::Text => a!() = (*i).k as u64 + 1,
                    Do::Move => {
                        let value = b!();
                        heap.share((*i).c, value);
                        a!() = value;
                    }

                    Do::AddI => set_int!(int!(b!()).checked_add(int!(c!()))),
                    Do::SubI => set_int!(int!(b!()).checked_sub(int!(c!()))),
                    Do::MulI => set_int!(int!(b!()).checked_mul(int!(c!()))),
                    Do::DivI => {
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
                    Do::RemI => {
                        let (x, y) = (int!(b!()), int!(c!()));
                        if y == 0 {
                            return Err(Bug::DivZero);
                        }
                        let z = x.wrapping_rem(y);
                        let other = z != 0 && (z < 0) != (y < 0);
                        a!() = (if other { z + y } else { z }).cast_unsigned();
                    }
                    Do::AddIK => set_int!(int!(b!()).checked_add(i64::from((*i).k))),
                    Do::MulIK => set_int!(int!(b!()).checked_mul(i64::from((*i).k))),
                    Do::RemIK => {
                        let (x, y) = (b!(), (*i).k as u32);
                        // Dividing 32 bits is much faster on many processors. The check wants k > 0.
                        a!() = match u32::try_from(x) {
                            Ok(x) if y != 0 => u64::from(x % y),
                            _ => int!(x).wrapping_rem_euclid(i64::from(y)).cast_unsigned(),
                        };
                    }

                    Do::AddN => set_num!(num!(b!()) + num!(c!())),
                    Do::SubN => set_num!(num!(b!()) - num!(c!())),
                    Do::MulN => set_num!(num!(b!()) * num!(c!())),
                    Do::DivN => set_num!(num!(b!()) / num!(c!())),
                    Do::ToNum => set_num!(int!(b!()) as f64),
                    Do::Floor => {
                        let x = num!(b!()).floor();
                        // 2^63 is the first one too large, and nothing is true of not-a-number.
                        if !(x >= i64::MIN as f64 && x < -(i64::MIN as f64)) {
                            return Err(Bug::Overflow);
                        }
                        a!() = (x as i64).cast_unsigned();
                    }
                    Do::ScaleN => set_num!(int!(b!()) as f64 * num!(c!())),
                    Do::MulAddN => set_num!(num!(a!()) * num!(b!()) + num!(c!())),

                    Do::EqI | Do::EqR => a!() = u64::from(b!() == c!()),
                    Do::LtI => a!() = u64::from(int!(b!()) < int!(c!())),
                    Do::LeI => a!() = u64::from(int!(b!()) <= int!(c!())),
                    Do::EqN => a!() = u64::from(num!(b!()) == num!(c!())),
                    Do::LtN => a!() = u64::from(num!(b!()) < num!(c!())),
                    Do::LeN => a!() = u64::from(num!(b!()) <= num!(c!())),
                    Do::EqT => a!() = u64::from(heap.same_text(b!(), c!())),
                    Do::Not => a!() = b!() ^ 1,

                    Do::Jump => jump!(),
                    Do::Back => {
                        step!();
                        jump!()
                    }
                    Do::JumpIf => {
                        if a!() != 0 {
                            jump!()
                        }
                    }
                    Do::JumpNot => {
                        if a!() == 0 {
                            jump!()
                        }
                    }
                    Do::JumpLtI => {
                        if int!(a!()) < int!(b!()) {
                            jump!()
                        }
                    }
                    Do::JumpLeI => {
                        if int!(a!()) <= int!(b!()) {
                            jump!()
                        }
                    }
                    Do::JumpLtIK => {
                        if int!(a!()) < i64::from((*i).c) {
                            jump!()
                        }
                    }
                    Do::Loop => {
                        step!();
                        set_int!(int!(a!()).checked_add(1));
                        if int!(a!()) < int!(b!()) {
                            jump!()
                        }
                    }

                    Do::Some => {
                        let value = b!();
                        heap.share((*i).c, value);
                        a!() = if value == 0 { SOME_ZERO } else { value };
                    }
                    Do::Nil => a!() = 0,
                    Do::JumpNil => {
                        let value = b!();
                        if value == 0 {
                            jump!()
                        }
                        heap.share((*i).c, value);
                        a!() = if value == SOME_ZERO { 0 } else { value };
                    }

                    Do::Call => call!(),
                    Do::AddCall => {
                        set_int!(int!(b!()).checked_add(i64::from((*i).k)));
                        i = i.add(1);
                        call!()
                    }
                    Do::Ret => ret!(a!()),
                    Do::AddRet => {
                        let Some(sum) = int!(b!()).checked_add(int!(c!())) else {
                            return Err(Bug::Overflow);
                        };
                        ret!(sum.cast_unsigned())
                    }
                    Do::RetNone => {
                        let back = *r.sub(1);
                        if back == NOWHERE {
                            return Ok(None);
                        }
                        left += ONE_CALL;
                        let (at, size) = caller(back);
                        i = code.add(at);
                        r = r.sub(size);
                    }
                    Do::Stop => return Err(Bug::Stop((*i).k)),

                    Do::New => {
                        let record = (*i).k as usize;
                        let width = heap.tables.get_unchecked(record).width;
                        let fields = std::slice::from_raw_parts(r.add(usize::from((*i).b)), width);
                        a!() = heap.new_row(record, fields)?;
                        made!();
                    }
                    Do::GetF => {
                        let column = heap.columns.get_unchecked((*i).k as usize);
                        let value = *column.get_unchecked(b!() as usize);
                        heap.share((*i).c, value);
                        a!() = value;
                    }
                    Do::SetF => {
                        let (row, value) = (a!(), b!());
                        if row == 0 {
                            return Err(Bug::NoRecord);
                        }
                        heap.share((*i).c, value);
                        let column = heap.columns.get_unchecked_mut((*i).k as usize);
                        *column.get_unchecked_mut(row as usize) = value;
                    }

                    Do::NewL | Do::NewM => a!() = 0,
                    Do::LenL => a!() = heap.lists.get_unchecked(b!() as usize).items.len() as u64,
                    Do::GetL => {
                        let list = heap.lists.get_unchecked(b!() as usize);
                        let Some(&value) = list.items.get(c!() as usize) else {
                            return Err(Bug::Range);
                        };
                        let share = list.share;
                        heap.share(share, value);
                        a!() = value;
                    }
                    Do::TryL => {
                        let list = heap.lists.get_unchecked(b!() as usize);
                        let Some(&value) = list.items.get(c!() as usize) else {
                            jump!()
                        };
                        let share = list.share;
                        heap.share(share, value);
                        a!() = value;
                    }
                    Do::SetL => {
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
                    Do::Push => {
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
                    Do::RemoveL => {
                        a!() = heap.remove_item(a!(), b!() as usize)?;
                        made!();
                    }

                    Do::LenM => a!() = heap.maps.get_unchecked(b!() as usize).keys.len() as u64,
                    Do::TryM => {
                        let Some(at) = heap.find(b!(), c!()) else {
                            jump!()
                        };
                        let map = heap.maps.get_unchecked(b!() as usize);
                        let (share, value) = (map.share, *map.values.get_unchecked(at));
                        heap.share(share, value);
                        a!() = value;
                    }
                    Do::SetM => {
                        a!() = heap.set_key(a!(), b!(), c!(), (*i).k as u16)?;
                        made!();
                    }
                    Do::RemoveM => {
                        a!() = heap.remove_key(a!(), b!())?;
                        made!();
                    }
                    Do::KeyM => {
                        let map = heap.maps.get_unchecked(b!() as usize);
                        let Some(&key) = map.keys.get(c!() as usize) else {
                            return Err(Bug::Range);
                        };
                        a!() = key;
                    }

                    Do::Join => {
                        a!() = heap.join(b!(), c!())?;
                        made!();
                    }
                    Do::LenT => a!() = heap.text_len(b!()) as u64,
                    Do::IntT => {
                        a!() = heap.int_text(int!(b!()))?;
                        made!();
                    }
                }
                i = i.add(1);
            }
        }
    }
}

/// The part of a call that small functions don't need.
///
/// # Safety
/// `from` has the inputs that `head` tells of, and `to` room for all of its registers.
#[cold]
#[inline(never)]
unsafe fn large_frame(from: *const u64, to: *mut u64, head: *const Step) {
    // SAFETY: the caller promises that this comes before a function.
    let head = unsafe { *head };
    let (inputs, regs) = (usize::from(head.a), usize::from(head.b) + 1);
    // SAFETY: as the caller promises. The two frames don't overlap.
    unsafe {
        to.copy_from_nonoverlapping(from, inputs);
        to.add(inputs).write_bytes(0, regs - inputs);
    }
}

/// Cleans up with the registers of all running functions as roots.
///
/// # Safety
/// `i` points into `code`, and `r` to the registers of its function. Before each frame is the place of the `Call`
/// that made it.
#[cold]
#[inline(never)]
unsafe fn clean(heap: &mut Heap, funcs: &[Func], code: &[Step], i: *const Step, r: *const u64) {
    let refs = |at: usize| {
        let after = funcs.partition_point(|func| func.start as usize <= at);
        funcs[after - 1].refs.iter()
    };
    // SAFETY: the caller promises that `i` points into `code`.
    let at = unsafe { i.offset_from_unsigned(code.as_ptr()) };
    let frames = std::iter::successors(Some((r, at)), |&(r, _)| {
        // SAFETY: each frame has this place before it.
        let back = unsafe { *r.sub(1) };
        (back != NOWHERE).then(|| {
            let (at, size) = caller(back);
            // SAFETY: `Call` moved `r` up by this much, so this is the frame of the caller.
            (unsafe { r.sub(size) }, at)
        })
    });
    heap.clean(frames.flat_map(|(r, at)| {
        // SAFETY: these registers belong to the function that runs in this frame.
        refs(at).map(move |&(reg, kind)| (kind, unsafe { *r.add(usize::from(reg)) }))
    }));
}
