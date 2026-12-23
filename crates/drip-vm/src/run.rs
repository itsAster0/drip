use crate::heap::{Heap, Kind, Phase, ROW, SOME_ZERO};
use crate::load::{Do, Func, Step};
use crate::{Failure, Place, Slot, Vm, kept};
use drip_code::{Bug, Checked, State};
use std::collections::HashMap;
use std::hash::{BuildHasherDefault, Hasher};

/// Where the registers of the first function are in `Vm::stack`. Before them is room for 8 results, which is the most.
pub const FIRST: usize = 8;

/// `left` counts calls in its low 30 bits and steps in those above. The first bit of each part stays 0, so that one test
/// after taking a step and a call finds out if either was used up. A call is 1 and a step is small too, because the
/// processor takes small numbers right from the instruction.
const ONE_STEP: u64 = 1 << 30;
const CALLS: u64 = ONE_STEP - 1;
const MOST_CALLS: u64 = CALLS >> 1;
const MOST_STEPS: u64 = i64::MAX as u64 >> 30;
const USED_UP: u64 = 1 << 63 | 1 << 29;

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
    /// `limits.depth` isn't 0, and `stack` holds, from place `FIRST`, good values for the inputs of this function. The
    /// results come right before that place.
    pub(crate) unsafe fn go(&mut self, func: usize) -> Result<(), Failure> {
        let heap = &mut self.heap;
        let (ints, nums) = (self.module.ints.as_ptr(), self.module.nums.as_ptr());
        let code = self.code.as_ptr();
        let funcs = self.funcs.as_ptr();
        self.stack[FIRST - 1] = way_back(0, 0);
        // Calls that may still go inside this one, and steps. Together they take one register, and the loop has few. The other
        // steps are in `later`. When cleanup is due, all of them go there, so that `Call`, `Back`, `Loop` and `Each` find out
        // about it without a second test.
        let mut left = u64::from(self.limits.depth - 1).min(MOST_CALLS);
        let mut used = Used {
            module: &self.module,
            slots: &self.slots,
            funcs: &self.funcs,
            code: &self.code,
            known: &mut self.known,
        };
        let later = &mut self.later;
        *later = self.limits.steps;

        // SAFETY: only `check` makes a `Checked`, and its rules promise that
        // - `i` stays in the code: jumps lead into the same function, and its last instruction never goes on. The second of two
        //   that `load` joined is the next one or the one that the first jumps to;
        // - registers are below the number that the function has, and constants, functions and fields exist;
        // - a register is only read where its state isn't `Unset`, and then it holds a value of its type. So what it points
        //   to is in its table. Cleanup keeps that, because it starts from all registers that are set (see "Cleanup").
        // The frame of a called function starts at most `regs` registers after that of its caller (see "Frames"), and a
        // `Call` past `limits.depth` is a bug, so the stack has room for all of them. Nothing else uses the stack, the code,
        // the constants or the functions while this runs.
        unsafe {
            let mut i = code.add((*funcs.add(func)).start as usize);
            // The register before the first one says where the caller goes on.
            let mut r = self.stack.as_mut_ptr().add(FIRST);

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
                        None => break Bug::Overflow,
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
                        *later += left / ONE_STEP;
                        left &= CALLS;
                    }
                };
            }
            // The same for a change of a list or map. Copies that it made before it failed don't count.
            macro_rules! change {
                ($value:expr) => {{
                    let copies = heap.copies;
                    match $value {
                        Ok(value) => a!() = value,
                        Err(bug) => {
                            heap.copies = copies;
                            break bug;
                        }
                    }
                    made!();
                }};
            }
            // Cleanup comes before the step is taken and before the instruction changes anything, so it can start from the
            // states before this instruction.
            macro_rules! step {
                () => {
                    if left < ONE_STEP {
                        if *later == 0 {
                            break Bug::Time;
                        }
                        if heap.is_due()
                            && let Err(bug) = clean(heap, &mut used, i, r, false)
                        {
                            break bug;
                        }
                        let some = MOST_STEPS.min(*later);
                        *later -= some;
                        left += (some - 1) * ONE_STEP;
                        made!();
                    } else {
                        left -= ONE_STEP;
                    }
                };
            }
            // Does something that needs this many steps. They are taken after it, because it may have to run again.
            macro_rules! with_steps {
                ($steps:expr, $what:expr) => {{
                    let steps = $steps as u64;
                    if steps > 0 && steps > *later + left / ONE_STEP {
                        break Bug::Time;
                    }
                    $what;
                    if steps > 0 {
                        *later = *later + left / ONE_STEP - steps;
                        left &= CALLS;
                    }
                }};
            }
            macro_rules! call {
                () => {{
                    let after = left.wrapping_sub(ONE_STEP + 1);
                    if after & USED_UP == 0 {
                        left = after;
                    } else {
                        step!();
                        if left & CALLS == 0 {
                            break Bug::Depth;
                        }
                        left -= 1;
                    }
                    let size = (usize::from((*i).c) + 1) * size_of::<u64>();
                    r = r.byte_add(size);
                    *r.sub(1) = way_back(i.byte_offset_from_unsigned(code), size);
                    jump!()
                }};
            }
            macro_rules! back {
                ($way_back:expr) => {{
                    let (at, size) = caller($way_back);
                    left += 1;
                    i = code.byte_add(at);
                    r = r.byte_sub(size);
                    continue;
                }};
            }
            // With one result, which takes the place of the way back.
            macro_rules! ret {
                ($value:expr) => {{
                    let value = $value;
                    let way_back = *r.sub(1);
                    *r.sub(1) = value;
                    back!(way_back)
                }};
            }
            macro_rules! each {
                (|$item:ident| $then:expr) => {{
                    step!();
                    let Some(at) = int!(c!()).checked_add(1) else {
                        break Bug::Overflow;
                    };
                    c!() = at.cast_unsigned();
                    let list = heap.lists.get_unchecked(b!() as usize);
                    if let Some(&$item) = list.items.get(at as usize) {
                        a!() = $item;
                        $then
                    }
                }};
            }
            macro_rules! list_len {
                ($list:expr) => {
                    heap.lists.get_unchecked($list as usize).items.len()
                };
            }
            macro_rules! text_len {
                ($text:expr) => {
                    heap.texts.get_unchecked($text as usize).len()
                };
            }

            heap.try_again();
            if heap.has_event() || heap.is_due() {
                let cleaned = clean(heap, &mut used, i, r, true);
                cleaned.map_err(|bug| failure(&used, bug, i, r))?;
            }
            i = i.sub(1);
            loop {
                let bug = loop {
                    // Here, all instructions end in the same way, also those that jump. So the compiler can put a copy of it at the
                    // end of each. There is something before every function, at least `END`.
                    i = i.add(1);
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
                        Do::Take | Do::Lend => a!() = b!(),

                        Do::AddI => set_int!(int!(b!()).checked_add(int!(c!()))),
                        Do::SubI => set_int!(int!(b!()).checked_sub(int!(c!()))),
                        Do::MulI => set_int!(int!(b!()).checked_mul(int!(c!()))),
                        Do::DivI => {
                            let (x, y) = (int!(b!()), int!(c!()));
                            if y == 0 {
                                break Bug::DivZero;
                            }
                            let Some(z) = x.checked_div(y) else {
                                break Bug::Overflow;
                            };
                            // Rust rounds towards zero.
                            let less = x % y != 0 && (x < 0) != (y < 0);
                            a!() = (z - i64::from(less)).cast_unsigned();
                        }
                        Do::RemI => {
                            let (x, y) = (int!(b!()), int!(c!()));
                            if y == 0 {
                                break Bug::DivZero;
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
                        Do::RemN => {
                            let (x, y) = (num!(b!()), num!(c!()));
                            // Exact, with the sign of x.
                            let z = x % y;
                            set_num!(if z == 0.0 {
                                0f64.copysign(y)
                            } else if z.is_sign_negative() != y.is_sign_negative() {
                                z + y
                            } else {
                                z
                            });
                        }
                        Do::ToNum => set_num!(int!(b!()) as f64),
                        Do::Floor => {
                            let x = num!(b!()).floor();
                            // 2^63 is the first one too large, and nothing is true of not-a-number.
                            if !(x >= i64::MIN as f64 && x < -(i64::MIN as f64)) {
                                break Bug::Overflow;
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
                        Do::LtT => {
                            let bytes = text_len!(b!()).min(text_len!(c!()));
                            with_steps!(bytes / 512, {
                                a!() = u64::from(heap.text_before(b!(), c!()));
                            });
                        }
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
                        // `JumpLtIK` to a `Ret1`.
                        Do::LtRet => {
                            if int!(a!()) < i64::from((*i).c) {
                                i = i.offset((*i).k as isize + 1);
                                ret!(a!())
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
                        Do::Nil | Do::NoRow | Do::NewL | Do::NewM => a!() = 0,
                        Do::JumpNil => {
                            let value = b!();
                            if value == 0 {
                                jump!()
                            }
                            heap.share((*i).c, value);
                            a!() = if value == SOME_ZERO { 0 } else { value };
                        }

                        Do::Call => call!(),
                        Do::Ret => {
                            // The results of the caller end where this frame starts, so the two don't overlap. Each is read
                            // before the way back is lost, which is in the place of the last one. Without results, a can be
                            // any register.
                            let (from, results) =
                                (r.wrapping_add(usize::from((*i).a)), usize::from((*i).b));
                            let way_back = *r.sub(1);
                            for at in 0..results {
                                *r.sub(results - at) = *from.add(at);
                            }
                            back!(way_back)
                        }
                        Do::Ret1 => {
                            ret!(a!())
                        }
                        // `AddI` and then `Ret` of its sum.
                        Do::AddRet => {
                            let Some(sum) = int!(b!()).checked_add(int!(c!())) else {
                                break Bug::Overflow;
                            };
                            ret!(sum.cast_unsigned())
                        }
                        // `AddIK` and then `Call`.
                        Do::AddCall => {
                            set_int!(int!(b!()).checked_add(i64::from((*i).k)));
                            i = i.add(1);
                            call!()
                        }
                        Do::End => return Ok(()),
                        Do::Stop => break Bug::Stop((*i).k),

                        Do::New => {
                            let record = (*i).k as usize;
                            let width = heap.tables.get_unchecked(record).width;
                            // Without fields, b can be any register, also one after the stack.
                            let fields = std::slice::from_raw_parts(
                                r.wrapping_add(usize::from((*i).b)),
                                width,
                            );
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
                                break Bug::NoRecord;
                            }
                            if (*i).c != 0 && ((*i).c != ROW || heap.is_marking()) {
                                value = make!(heap.store_field((*i).k as usize, value));
                                made!();
                            }
                            let column = heap.columns.get_unchecked_mut((*i).k as usize);
                            *column.get_unchecked_mut(row as usize) = value;
                        }

                        Do::LenL => {
                            a!() = heap.lists.get_unchecked(b!() as usize).items.len() as u64
                        }
                        Do::GetL => {
                            let list = heap.lists.get_unchecked(b!() as usize);
                            let Some(&value) = list.items.get(c!() as usize) else {
                                break Bug::Range;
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
                        Do::GetLF => {
                            let list = heap.lists.get_unchecked(b!() as usize);
                            let Some(&row) = list.items.get(c!() as usize) else {
                                break Bug::Range;
                            };
                            let column = heap.columns.get_unchecked((*i).k as usize);
                            a!() = *column.get_unchecked(row as usize);
                        }
                        Do::Each => each!(|_item| jump!()),
                        // `Each`, and then the `GetF` that it jumps to.
                        Do::EachF => each!(|item| {
                            i = i.offset((*i).k as isize + 1);
                            let column = heap.columns.get_unchecked((*i).k as usize);
                            a!() = *column.get_unchecked(item as usize);
                        }),
                        Do::SumI => with_steps!(
                            list_len!(b!()) / 64,
                            set_int!(heap.sum_ints(b!(), (*i).k as usize))
                        ),
                        Do::SumN => with_steps!(
                            list_len!(b!()) / 64,
                            set_num!(heap.sum_nums(b!(), (*i).k as usize))
                        ),
                        Do::SetL => {
                            let (at, value) = (b!() as usize, c!());
                            let list = heap.lists.get_unchecked_mut(a!() as usize);
                            match list.items.get_mut(at) {
                                Some(item) if !list.shared && is_free(list.code, &heap.phase) => {
                                    *item = value;
                                }
                                _ => change!(heap.set_item(a!(), at, value)),
                            }
                        }
                        Do::Push => {
                            let value = b!();
                            let list = heap.lists.get_unchecked_mut(a!() as usize);
                            let room = list.items.len() < list.items.capacity();
                            if room && !list.shared && is_free(list.code, &heap.phase) {
                                list.items.push(value);
                            } else {
                                change!(heap.push(a!(), value, (*i).k as u16));
                            }
                        }
                        Do::Insert => with_steps!(
                            list_len!(a!()) / 64,
                            change!(heap.insert(a!(), b!() as usize, c!(), (*i).k as u16))
                        ),
                        Do::Append => with_steps!(
                            list_len!(b!()) / 64,
                            change!(heap.append(a!(), b!(), (*i).k as u16))
                        ),
                        Do::RemoveL => with_steps!(
                            list_len!(a!()) / 64,
                            change!(heap.remove_item(a!(), b!() as usize))
                        ),

                        Do::LenM => a!() = heap.maps.get_unchecked(b!() as usize).keys.len() as u64,
                        Do::TryM => {
                            let Some(at) = heap.find(b!(), c!()) else {
                                jump!()
                            };
                            let map = heap.maps.get_unchecked(b!() as usize);
                            a!() = *map.values.get_unchecked(at);
                        }
                        Do::SetM => change!(heap.set_key(a!(), b!(), c!(), (*i).k as u16)),
                        Do::RemoveM => with_steps!(
                            heap.maps.get_unchecked(a!() as usize).keys.len() / 64,
                            change!(heap.remove_key(a!(), b!()))
                        ),
                        Do::KeyM => {
                            let map = heap.maps.get_unchecked(b!() as usize);
                            let Some(&key) = map.keys.get(c!() as usize) else {
                                break Bug::Range;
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
                        Do::NumT => {
                            a!() = make!(heap.num_text(num!(b!())));
                            made!();
                        }
                        Do::JoinL => with_steps!(list_len!(b!()) / 64, {
                            a!() = make!(heap.join_all(b!(), c!()));
                            made!();
                        }),
                        Do::FindT => with_steps!(text_len!(b!()) / 512, {
                            a!() = heap.find_text(b!(), c!()).cast_unsigned();
                        }),
                        Do::CutT => with_steps!(text_len!(b!()) / 512, {
                            let to = *r.add(usize::from((*i).c) + 1);
                            a!() = make!(heap.cut(b!(), c!(), to));
                            made!();
                        }),
                        Do::SplitT => with_steps!(text_len!(b!()) / 512, {
                            a!() = make!(heap.split(b!(), c!(), (*i).k as u16));
                            made!();
                        }),
                        Do::GetS
                        | Do::SetS
                        | Do::KeyS
                        | Do::Outer
                        | Do::Current
                        | Do::Open
                        | Do::Close
                        | Do::Ask
                        | Do::Single
                        | Do::Together
                        | Do::Undo
                        | Do::Quit => todo!("docs/events.md"),
                    }
                };
                // Without memory it cleans up and does the instruction again. Until that is done it changes no register, and in
                // memory only what doesn't matter.
                if bug != Bug::Memory || make_room(heap, &mut used, i, r).is_err() {
                    return Err(failure(&used, bug, i, r));
                }
                i = i.sub(1);
            }
        }
    }
}

/// Whether an item with this `Kind::code` goes into a list as it is. A number needs nothing but the first test.
#[inline(always)]
fn is_free(code: u8, phase: &Phase) -> bool {
    code == 0 || code == ROW && *phase != Phase::Mark
}

/// Which registers cleanup starts from, for each place where it did so before. The place is one in `Vm::code`, times 2,
/// plus 1 when the function waits for its `Call` there.
pub type Known = HashMap<usize, Box<[(u8, Kind)]>, BuildHasherDefault<PlaceHasher>>;

/// Cleanup looks up each running function, and a script can't choose these numbers to make that slow.
#[derive(Default)]
pub struct PlaceHasher(u64);

impl Hasher for PlaceHasher {
    fn write(&mut self, _: &[u8]) {
        unreachable!("only places are hashed");
    }
    fn write_usize(&mut self, place: usize) {
        // The map takes the last bits and the first 7, and this mixes both.
        self.0 = (place as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    }
    fn finish(&self) -> u64 {
        self.0 ^ self.0 >> 32
    }
}

/// What cleanup needs to find everything that is still used, besides the place where the script is.
struct Used<'a> {
    module: &'a Checked,
    slots: &'a [Slot],
    funcs: &'a [Func],
    code: &'a [Step],
    known: &'a mut Known,
}

impl Used<'_> {
    /// The function and instruction at this place in `code`.
    fn place(&self, at: usize) -> Place {
        let after = self.funcs.partition_point(|func| func.start as usize <= at);
        Place {
            func: after - 1,
            at: at - self.funcs[after - 1].start as usize,
        }
    }

    /// Asks the check about these places, unless it did so before.
    fn learn(&mut self, heap: &Heap, places: impl Iterator<Item = (usize, bool)>) {
        for (at, waits) in places {
            let key = at * 2 + usize::from(waits);
            if self.known.contains_key(&key) {
                continue;
            }
            let place = self.place(at);
            let states = if waits {
                self.module.waiting(place.func, place.at)
            } else {
                self.module.states(place.func, place.at)
            };
            let kinds = self.module.funcs[place.func]
                .regs
                .iter()
                .map(|&ty| heap.kinds[usize::from(ty)]);
            let refs = (0..=255).zip(states).zip(kinds);
            let set = refs
                .filter(|((_, state), kind)| *state != State::Unset && *kind != Kind::Plain)
                .map(|((reg, _), kind)| (reg, kind));
            self.known.insert(key, set.collect());
        }
    }
}

/// All running functions from the last one on: the first register, the place in `code`, and whether it waits.
///
/// # Safety
/// `i` points into `code`, and `r` to the registers of its function. Before each frame is the place of the `Call` that
/// made it.
unsafe fn frames(
    code: &[Step],
    i: *const Step,
    r: *mut u64,
) -> impl Iterator<Item = (*mut u64, usize, bool)> + Clone {
    // SAFETY: the caller promises that `i` points into `code`.
    let at = unsafe { i.offset_from_unsigned(code.as_ptr()) };
    std::iter::successors(Some((r, at, false)), |&(r, ..)| {
        // SAFETY: "Frames" in the contract leaves the register before each frame to the interpreter, and `Call` wrote this
        // there.
        let (at, size) = caller(unsafe { *r.sub(1) });
        // The first function has no caller, and place 0 is in `END`.
        (at != 0).then(|| {
            // SAFETY: `Call` moved `r` up by this much, so this is the frame of the caller.
            let r = unsafe { r.byte_sub(size) };
            (r, at / size_of::<Step>(), true)
        })
    })
}

/// The registers of all running functions that are set and point to memory.
///
/// # Safety
/// As for `frames`, and `used` knows all of these places.
unsafe fn roots(
    used: &Used,
    i: *const Step,
    r: *mut u64,
) -> impl Iterator<Item = (Kind, *mut u64)> + Clone {
    let known = &*used.known;
    // SAFETY: the caller promises the same.
    unsafe { frames(used.code, i, r) }.flat_map(move |(r, at, waits)| {
        let refs = known[&(at * 2 + usize::from(waits))].iter();
        // SAFETY: these registers belong to the function of this frame.
        refs.map(move |&(reg, kind)| (kind, unsafe { r.add(usize::from(reg)) }))
    })
}

/// # Safety
/// As for `frames`.
#[cold]
#[inline(never)]
unsafe fn clean(
    heap: &mut Heap,
    used: &mut Used,
    i: *const Step,
    r: *mut u64,
    ends: bool,
) -> Result<(), Bug> {
    // SAFETY: a register that `Checked::states` or `Checked::waiting` calls set holds a good value of its type, and
    // everything else that is used is in the slots. The loop waits while this changes them.
    unsafe {
        used.learn(
            heap,
            frames(used.code, i, r).map(|(_, at, waits)| (at, waits)),
        );
        heap.clean(roots(used, i, r), &kept(used.slots), ends)
    }
}

/// # Safety
/// As for `frames`.
#[cold]
#[inline(never)]
unsafe fn make_room(
    heap: &mut Heap,
    used: &mut Used,
    i: *const Step,
    r: *mut u64,
) -> Result<(), Bug> {
    // SAFETY: as in `clean`.
    unsafe {
        used.learn(
            heap,
            frames(used.code, i, r).map(|(_, at, waits)| (at, waits)),
        );
        heap.make_room(roots(used, i, r), &kept(used.slots))
    }
}

/// # Safety
/// As for `frames`.
#[cold]
#[inline(never)]
unsafe fn failure(used: &Used, bug: Bug, i: *const Step, r: *mut u64) -> Failure {
    // SAFETY: the caller promises the same.
    let frames = unsafe { frames(used.code, i, r) }.take(Failure::MOST);
    Failure {
        bug,
        places: frames.map(|(_, at, _)| used.place(at)).collect(),
    }
}
