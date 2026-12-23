use crate::heap::{Heap, Kind, Phase, ROW, SOME_ZERO};
use crate::load::{Do, Func, SPARE, Step};
use crate::{Slot, Vm, kept};
use drip_code::Bug;

/// The registers that a call of a small function sets to zero after its inputs, without looking at how many it has.
pub const ZEROS: usize = 8;
const _: () = assert!(ZEROS <= SPARE);

/// The low half of `left`. Its first bit stays 0, and so does the first of the upper half, so that one test after
/// taking a step and a call from them finds out if either was used up.
const STEPS: u64 = i32::MAX as u64;
const ONE_CALL: u64 = 1 << 32;
const USED_UP: u64 = 1 << 63 | 1 << 31;

/// The first two steps of `Vm::code`. The first function goes back to these, as if the first was its `Call`. So going
/// back needs no test for the end.
pub const END: [Step; 2] = {
    let first = Step {
        op: Do::Stop,
        a: 0,
        b: 0,
        c: 0,
        k: 0,
    };
    [
        first,
        Step {
            op: Do::End,
            ..first
        },
    ]
};

/// How many bytes a `Call` is after the start of the code, and how many it moves the registers. Both in one slot, so
/// that going back waits for only one read.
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
        let has_result = self.module.funcs[func].result.is_some();
        self.stack[0] = way_back(0, 0);
        // Calls that may still go inside this one, and in the low half steps. Together they take one register, and the
        // loop has few. The other steps are in `later`. When cleanup is due, all of them go there, so that `Call`,
        // `Back` and `Loop` find out about it without a second test.
        let mut left = u64::from(self.limits.depth - 1).min(STEPS) << 32;
        let used = Used {
            slots: &self.slots,
            funcs: &self.funcs,
            code: &self.code,
        };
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
            // What an instruction makes. If that fails, the inner loop ends.
            macro_rules! make {
                ($value:expr) => {
                    match $value {
                        Ok(value) => value,
                        Err(bug) => break bug,
                    }
                };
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
                            clean(heap, &used, i, r, false)?;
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
            // Everything but the registers of the new function. Gives the place of the inputs.
            macro_rules! enter {
                () => {{
                    let after = left.wrapping_sub(ONE_CALL + 1);
                    if after & USED_UP == 0 {
                        left = after;
                    } else {
                        step!();
                        if left < ONE_CALL {
                            return Err(Bug::Depth);
                        }
                        left -= ONE_CALL;
                    }
                    let from = r.add(usize::from((*i).b));
                    // Over the last register of this function and the place for the way back.
                    let size = (usize::from((*i).c) + 2) * size_of::<u64>();
                    r = r.byte_add(size);
                    *r.sub(1) = way_back(i.byte_offset_from_unsigned(code), size);
                    i = i.offset((*i).k as isize);
                    from
                }};
            }
            // The inputs go one by one: a wide read of registers that were just written waits for those writes.
            macro_rules! small_call {
                ($($input:literal)*) => {{
                    let from = enter!();
                    $(*r.add($input) = *from.add($input);)*
                    let inputs = [$($input),*].len();
                    r.add(inputs).cast::<[u64; ZEROS]>().write([0; ZEROS]);
                    continue;
                }};
            }
            macro_rules! back {
                () => {
                    let (at, size) = caller(*r.sub(1));
                    left += ONE_CALL;
                    i = code.byte_add(at);
                    r = r.byte_sub(size);
                };
            }
            macro_rules! ret {
                ($value:expr) => {{
                    let value = $value;
                    back!();
                    a!() = value;
                }};
            }

            heap.try_again();
            if heap.has_event() || heap.is_due() {
                clean(heap, &used, i, r, true)?;
            }
            loop {
                let bug = loop {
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

                        Do::Call => {
                            let from = enter!();
                            large_frame(from, r, i.sub(1));
                            continue;
                        }
                        Do::Call0 => {
                            enter!();
                            r.cast::<[u64; ZEROS]>().write([0; ZEROS]);
                            continue;
                        }
                        Do::Call1 => small_call!(0),
                        Do::Call2 => small_call!(0 1),
                        Do::AddCall1 => {
                            let Some(sum) = int!(b!()).checked_add(i64::from((*i).k)) else {
                                return Err(Bug::Overflow);
                            };
                            a!() = sum.cast_unsigned();
                            i = i.add(1);
                            enter!();
                            *r = sum.cast_unsigned();
                            r.add(1).cast::<[u64; ZEROS]>().write([0; ZEROS]);
                            continue;
                        }
                        Do::Ret => ret!(a!()),
                        Do::AddRet => {
                            let Some(sum) = int!(b!()).checked_add(int!(c!())) else {
                                return Err(Bug::Overflow);
                            };
                            ret!(sum.cast_unsigned())
                        }
                        Do::RetNone => {
                            back!();
                        }
                        Do::End => return Ok(has_result.then_some(*r)),
                        Do::Stop => return Err(Bug::Stop((*i).k)),

                        Do::New => {
                            let record = (*i).k as usize;
                            let width = heap.tables.get_unchecked(record).width;
                            let fields =
                                std::slice::from_raw_parts(r.add(usize::from((*i).b)), width);
                            a!() = make!(heap.new_row(record, fields));
                            made!();
                        }
                        Do::GetF => {
                            let column = heap.columns.get_unchecked((*i).k as usize);
                            a!() = *column.get_unchecked(b!() as usize);
                        }
                        Do::SetF => {
                            let (row, mut value) = (a!(), b!());
                            if row == 0 {
                                return Err(Bug::NoRecord);
                            }
                            if (*i).c != 0 && ((*i).c != ROW || heap.is_marking()) {
                                value = make!(heap.store_field((*i).k as usize, value));
                                made!();
                            }
                            let column = heap.columns.get_unchecked_mut((*i).k as usize);
                            *column.get_unchecked_mut(row as usize) = value;
                        }

                        Do::NewL | Do::NewM => a!() = 0,
                        Do::LenL => {
                            a!() = heap.lists.get_unchecked(b!() as usize).items.len() as u64
                        }
                        Do::GetL => {
                            let list = heap.lists.get_unchecked(b!() as usize);
                            let Some(&value) = list.items.get(c!() as usize) else {
                                return Err(Bug::Range);
                            };
                            a!() = value;
                        }
                        Do::TryL => {
                            let list = heap.lists.get_unchecked(b!() as usize);
                            let Some(&value) = list.items.get(c!() as usize) else {
                                jump!()
                            };
                            a!() = value;
                        }
                        Do::SetL => {
                            let (at, value) = (b!() as usize, c!());
                            let list = heap.lists.get_unchecked_mut(a!() as usize);
                            match list.items.get_mut(at) {
                                Some(item) if !list.shared && is_free(list.code, &heap.phase) => {
                                    *item = value;
                                }
                                _ => {
                                    a!() = make!(heap.set_item(a!(), at, value));
                                    made!();
                                }
                            }
                        }
                        Do::Push => {
                            let value = b!();
                            let list = heap.lists.get_unchecked_mut(a!() as usize);
                            let room = list.items.len() < list.items.capacity();
                            if room && !list.shared && is_free(list.code, &heap.phase) {
                                list.items.push(value);
                            } else {
                                a!() = make!(heap.push(a!(), value, (*i).k as u16));
                                made!();
                            }
                        }
                        Do::RemoveL => {
                            a!() = make!(heap.remove_item(a!(), b!() as usize));
                            made!();
                        }

                        Do::LenM => a!() = heap.maps.get_unchecked(b!() as usize).keys.len() as u64,
                        Do::TryM => {
                            let Some(at) = heap.find(b!(), c!()) else {
                                jump!()
                            };
                            let map = heap.maps.get_unchecked(b!() as usize);
                            a!() = *map.values.get_unchecked(at);
                        }
                        Do::SetM => {
                            a!() = make!(heap.set_key(a!(), b!(), c!(), (*i).k as u16));
                            made!();
                        }
                        Do::RemoveM => {
                            a!() = make!(heap.remove_key(a!(), b!()));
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
                            a!() = make!(heap.join(b!(), c!()));
                            made!();
                        }
                        Do::LenT => a!() = heap.text_len(b!()) as u64,
                        Do::IntT => {
                            a!() = make!(heap.int_text(int!(b!())));
                            made!();
                        }
                    }
                    i = i.add(1);
                };
                if bug != Bug::Memory {
                    return Err(bug);
                }
                // There was no memory. Cleans up and does the instruction again. Until it's done it changes no register, and
                // in memory only what doesn't matter.
                make_room(heap, &used, i, r)?;
            }
        }
    }
}

/// The registers of a function that isn't small.
///
/// # Safety
/// `from` has the inputs that `head` tells of, and `to` room for all of its registers.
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

/// Whether an item with this `Kind::code` goes into a list as it is. A number needs nothing but the first test.
#[inline(always)]
fn is_free(code: u8, phase: &Phase) -> bool {
    code == 0 || code == ROW && *phase != Phase::Mark
}

/// What cleanup needs to find everything that is still used, besides the place where the script is.
struct Used<'a> {
    slots: &'a [Slot],
    funcs: &'a [Func],
    code: &'a [Step],
}

/// The registers of all running functions that point to memory.
///
/// # Safety
/// `i` points into `used.code`, and `r` to the registers of its function. Before each frame is the place of the `Call`
/// that made it.
unsafe fn roots(
    used: &Used,
    i: *const Step,
    r: *mut u64,
) -> impl Iterator<Item = (Kind, *mut u64)> + Clone {
    let (funcs, code) = (used.funcs, used.code);
    let refs = |at: usize| {
        let after = funcs.partition_point(|func| func.start as usize <= at);
        funcs[after - 1].refs.iter()
    };
    // SAFETY: the caller promises that `i` points into `code`.
    let at = unsafe { i.offset_from_unsigned(code.as_ptr()) };
    let frames = std::iter::successors(Some((r, at)), |&(r, _)| {
        // SAFETY: each frame has this place before it.
        let (at, size) = caller(unsafe { *r.sub(1) });
        // The first function has no caller, and place 0 is in `END`.
        (at != 0).then(|| {
            // SAFETY: `Call` moved `r` up by this much, so this is the frame of the caller.
            (unsafe { r.byte_sub(size) }, at / size_of::<Step>())
        })
    });
    frames.flat_map(move |(r, at)| {
        // SAFETY: these registers belong to the function that runs in this frame.
        refs(at).map(move |&(reg, kind)| (kind, unsafe { r.add(usize::from(reg)) }))
    })
}

/// # Safety
/// As for `roots`.
#[cold]
#[inline(never)]
unsafe fn clean(
    heap: &mut Heap,
    used: &Used,
    i: *const Step,
    r: *mut u64,
    ends: bool,
) -> Result<(), Bug> {
    // SAFETY: registers always hold good values, and the loop waits while this changes them.
    unsafe { heap.clean(roots(used, i, r), &kept(used.slots), ends) }
}

/// # Safety
/// As for `roots`.
#[cold]
#[inline(never)]
unsafe fn make_room(heap: &mut Heap, used: &Used, i: *const Step, r: *mut u64) -> Result<(), Bug> {
    // SAFETY: as in `clean`.
    unsafe { heap.make_room(roots(used, i, r), &kept(used.slots)) }
}
