use crate::heap::{Heap, Owner, Phase, ROW, SOME_ZERO, func_parts, func_value, of_int, of_num};
use crate::load::{Do, Step, ready};
use crate::many;
use crate::place;
use crate::task::Task;
use crate::views::tell;
use crate::world::{Spot, StateAt, World, caller, way_back};
use drip_code::Bug;
use drip_code::border::{APP, Cell, Engine, More};
use drip_code::fits;
use drip_code::host::Now;
use drip_code::views::open_in;
use std::ptr;

/// `left` counts calls in its low 30 bits and steps in those above. The first bit of each part stays 0, so that one test
/// after taking a step and a call finds out if either was used up. A call is 1 and a step is small too, because the
/// processor takes small numbers right from the instruction.
const ONE_STEP: u64 = 1 << 30;
const CALLS: u64 = ONE_STEP - 1;
pub const MOST_CALLS: u64 = CALLS >> 1;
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

/// Why the loop ended.
pub enum Halt {
    /// The first function gave its results.
    Done,
    /// A scope that it uses is closed.
    Gone,
    /// It stands at an instruction that `Vm::ask` does.
    Asks,
    /// It stands at the start of a function whose code isn't there yet. `go` makes that and goes on, so nobody else sees this one.
    Unready,
    Bug(Bug),
}

/// Runs a task until it ends or asks for something, and leaves its place in it. The last function has the bug, if there is one.
///
/// # Safety
/// `world` has the version of the task, and its stack is as long as that wants. The task stands at an instruction whose set
/// registers hold good values, also in all functions that wait. No other task has something of the event.
///
/// With `EACH`, it tells the profile of each instruction. Nothing but the command has that one in it.
#[inline(never)]
pub unsafe fn go<E: Engine, const EACH: bool>(
    heap: &mut Heap,
    world: &mut World,
    task: &mut Task,
    engine: &mut E,
    #[cfg(feature = "slow")] slow: &mut crate::slow::Slow,
) -> Halt {
    let version = world.version(task.version);
    let of = &world.versions[version];
    let (ints, nums) = (of.module.ints.as_ptr(), of.module.nums.as_ptr());
    let code = of.code.as_ptr().cast::<Step>();
    let cases = of.cases.as_ptr();
    let (stack, size) = (task.stack.as_mut_ptr(), task.stack.len());
    // Calls that may still go inside this one, and steps. Together they take one register, and the loop has few. The other
    // steps are in `later`. When cleanup is due, all of them go there, so that `Call`, `Back`, `Loop` and `Each` find out
    // about it without a second test.
    let mut left = task.calls;
    let later = &mut task.steps;
    let quiet = task.quiet;
    #[cfg(feature = "slow")]
    let mut slow_ran = false;

    // SAFETY: only `check` makes a `Checked`, and its rules promise that
    // - `i` stays in the code: jumps lead into the same function, and its last instruction never goes on. The second of two
    //   that `ready` joined is the next one or the one that the first jumps to;
    // - registers are below the number that the function has, and constants, functions and fields exist;
    // - a register is only read where its state isn't `Unset`, and then it holds a value of its type. So what it points
    //   to is in its table. Cleanup keeps that, because it starts from all registers that are set (see "Cleanup").
    // `Version::stack` counts how far the frame of a called function is after that of its caller at most, and a `Call` past
    // `limits.depth` is a bug, so the stack has room for all of them. Nothing else uses the stack,
    // the constants or the functions while this runs. The code is in cells, and only `ready` changes it: that of a function that nobody
    // is in, because each begins at its first instruction.
    unsafe {
        let mut i = code.add(task.at);
        // The register before the first one says where the caller goes on.
        let mut r = stack.add(task.base);
        macro_rules! spot {
            () => {
                Spot {
                    version,
                    at: i.offset_from_unsigned(code),
                    base: r.offset_from_unsigned(stack),
                }
            };
        }

        // The whole stack, for a function that does something else meanwhile. Until it's back nothing here uses a register.
        macro_rules! stack {
            () => {
                std::slice::from_raw_parts_mut(stack, size)
            };
        }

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
                    None => break Halt::Bug(Bug::Overflow),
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
                    Err(bug) => break Halt::Bug(bug),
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
                        break Halt::Bug(bug);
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
                        break Halt::Bug(Bug::Time);
                    }
                    if heap.is_due()
                        && let Err(bug) = clean(
                            heap,
                            world,
                            engine,
                            stack!(),
                            spot!(),
                            false,
                            #[cfg(feature = "slow")]
                            slow,
                        )
                    {
                        break Halt::Bug(bug);
                    }
                    #[cfg(feature = "slow")]
                    let max_steps = if slow.active {
                        if slow_ran {
                            slow.sample(world, stack!(), spot!());
                            slow.steps_left = crate::slow::SAMPLE_STEPS;
                        }
                        slow_ran = true;
                        slow.steps_left.max(1)
                    } else {
                        MOST_STEPS
                    };
                    #[cfg(not(feature = "slow"))]
                    let max_steps = MOST_STEPS;
                    let some = max_steps.min(*later);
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
                    break Halt::Bug(Bug::Time);
                }
                #[cfg(feature = "slow")]
                let big = if slow.active && steps >= crate::slow::BIG_STEPS {
                    Some((crate::slow::cpu_ns(), slow.gc_ns))
                } else {
                    None
                };
                $what;
                #[cfg(feature = "slow")]
                if let Some((before_cpu, before_gc)) = big {
                    slow.sample_between(world, stack!(), spot!(), before_cpu, before_gc);
                    slow.steps_left = crate::slow::SAMPLE_STEPS;
                }
                if steps > 0 {
                    *later = *later + left / ONE_STEP - steps;
                    left &= CALLS;
                }
            }};
        }
        // Takes a step and a call, and goes to the registers of the new function. `i` still stands at the call.
        macro_rules! enter {
            () => {{
                let after = left.wrapping_sub(ONE_STEP + 1);
                if after & USED_UP == 0 {
                    left = after;
                } else {
                    step!();
                    if left & CALLS == 0 {
                        break Halt::Bug(Bug::Depth);
                    }
                    left -= 1;
                }
                let size = ((*i).row() + 1) * size_of::<u64>();
                r = r.byte_add(size);
                *r.sub(1) = way_back(i.byte_offset_from_unsigned(code), size);
            }};
        }
        macro_rules! call {
            () => {{
                enter!();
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
                    break Halt::Bug(Bug::Overflow);
                };
                c!() = at.cast_unsigned();
                let list = heap.lists.get_unchecked(place(b!()));
                if let Ok(at) = usize::try_from(at.cast_unsigned())
                    && let Some(&$item) = list.items.get(at)
                {
                    a!() = $item;
                    $then
                }
            }};
        }
        macro_rules! counts {
            ($then:expr) => {{
                step!();
                set_int!(int!(a!()).checked_add(1));
                if int!(a!()) < int!(b!()) {
                    $then
                }
            }};
        }
        // Many rounds of a loop at once, when it isn't better to do the next one by itself.
        macro_rules! many {
            ($rows:expr) => {
                // The profile counts each instruction of each row.
                if heap.wait > 0 || EACH {
                    heap.wait = heap.wait.saturating_sub(1);
                } else if $rows < heap.least {
                    // The end is near.
                    heap.wait = $rows;
                } else {
                    let many = &world.versions.get_unchecked(version).many;
                    let many = many.get_unchecked((*i).k as usize & 0xff_ffff);
                    let regs = std::slice::from_raw_parts_mut(r, many.regs);
                    let rows = many::run(many, heap, engine, regs, left / ONE_STEP);
                    if rows > 0 {
                        left -= rows as u64 * ONE_STEP;
                        i = i.sub(1);
                        continue;
                    }
                }
            };
        }
        // How many items come after the one that an `Each` is at.
        macro_rules! rows_left {
            () => {{
                let list = heap.lists.get_unchecked(place(b!()));
                let next = usize::try_from(c!().wrapping_add(1));
                list.items.len().saturating_sub(next.unwrap_or(usize::MAX))
            }};
        }
        // A `GetF` of this record
        macro_rules! field {
            ($item:expr) => {{
                reads!((*i).k, $item);
                let column = heap.columns.get_unchecked((*i).k as usize);
                a!() = *column.get_unchecked(place($item));
            }};
        }
        // To the start of a loop that can take many.
        macro_rules! again {
            () => {{
                i = i.offset((*i).k as isize >> 24);
                continue;
            }};
        }
        macro_rules! list_len {
            ($list:expr) => {
                heap.lists.get_unchecked(place($list)).items.len()
            };
        }
        macro_rules! text_len {
            ($text:expr) => {
                heap.texts.get_unchecked(place($text)).len()
            };
        }

        // An engine that draws hears of every read. For any other the compiler leaves this out.
        macro_rules! reads {
            ($column:expr, $row:expr) => {
                if E::READS {
                    let (column, row) = ($column as u32, fits!($row, u32));
                    engine.reads(Cell::Field { column, row });
                }
            };
        }

        heap.epoch = task.epoch;
        heap.copies = task.copies;
        heap.try_again();
        if (heap.has_event() || heap.is_due() || heap.is_over())
            && let Err(bug) = clean(
                heap,
                world,
                engine,
                stack!(),
                spot!(),
                true,
                #[cfg(feature = "slow")]
                slow,
            )
        {
            return Halt::Bug(bug);
        }
        #[cfg(feature = "slow")]
        let (slow_start, slow_gc_start) = if slow.active {
            let now = crate::slow::cpu_ns();
            slow.last_cpu = now;
            slow.gc_at_sample = slow.gc_ns;
            (now, slow.gc_ns)
        } else {
            (0, 0)
        };
        i = i.sub(1);
        // Where memory ran out last: the instruction, the steps that were left, and how often in a row.
        let mut failed = ((ptr::null(), 0), 0);
        loop {
            let halt = loop {
                // Here, all instructions end in the same way, also those that jump. So the compiler can put a copy of it at the
                // end of each. There is something before every function, at least `END`.
                i = i.add(1);
                #[cfg(feature = "profile")]
                if EACH && (*i).op != Do::Unready {
                    crate::profile::step(i.offset_from_unsigned(code));
                }
                match (*i).op {
                    Do::Int => a!() = i64::from((*i).k).cast_unsigned(),
                    Do::IntK => a!() = (*ints.add((*i).k as usize)).cast_unsigned(),
                    Do::Num => set_num!(*nums.add((*i).k as usize)),
                    Do::Bool => a!() = (*i).k as u64,
                    // `ready` put its place here.
                    Do::Text => a!() = (*i).k as u64,
                    Do::Move => {
                        let value = b!();
                        heap.share((*i).c, value);
                        a!() = value;
                    }
                    Do::Take | Do::Lend => a!() = b!(),
                    Do::MoveW => {
                        let (to, from) = (*i).wide();
                        let value = *r.add(from);
                        heap.share((*i).c, value);
                        *r.add(to) = value;
                    }
                    Do::TakeW | Do::LendW => {
                        let (to, from) = (*i).wide();
                        *r.add(to) = *r.add(from);
                    }

                    Do::AddI => set_int!(int!(b!()).checked_add(int!(c!()))),
                    Do::SubI => set_int!(int!(b!()).checked_sub(int!(c!()))),
                    Do::MulI => set_int!(int!(b!()).checked_mul(int!(c!()))),
                    Do::DivI => {
                        let (x, y) = (int!(b!()), int!(c!()));
                        if y == 0 {
                            break Halt::Bug(Bug::DivZero);
                        }
                        let Some(z) = x.checked_div(y) else {
                            break Halt::Bug(Bug::Overflow);
                        };
                        // Rust rounds towards zero.
                        let less = x % y != 0 && (x < 0) != (y < 0);
                        a!() = (z - i64::from(less)).cast_unsigned();
                    }
                    Do::RemI => {
                        let (x, y) = (int!(b!()), int!(c!()));
                        if y == 0 {
                            break Halt::Bug(Bug::DivZero);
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
                            break Halt::Bug(Bug::Overflow);
                        }
                        #[expect(clippy::cast_possible_truncation, reason = "it fits")]
                        let x = x as i64;
                        a!() = x.cast_unsigned();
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
                    Do::Loop => counts!(jump!()),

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
                            break Halt::Bug(Bug::Overflow);
                        };
                        ret!(sum.cast_unsigned())
                    }
                    // `AddIK` and then `Call`.
                    Do::AddCall => {
                        set_int!(int!(b!()).checked_add(i64::from((*i).k)));
                        i = i.add(1);
                        call!()
                    }
                    Do::End => break Halt::Done,
                    Do::Unready => break Halt::Unready,
                    Do::Stop => break Halt::Bug(Bug::Stop((*i).k)),

                    Do::New => {
                        let record = (*i).k as usize;
                        let width = heap.tables.get_unchecked(record).width;
                        // Without fields, the row can start anywhere, also after the stack.
                        let fields = std::slice::from_raw_parts(r.wrapping_add((*i).row()), width);
                        a!() = make!(heap.new_row(record, fields));
                        made!();
                    }
                    Do::NewF => {
                        let case = (*i).k as usize;
                        let row = match heap.takes(case) {
                            None => 0,
                            Some(record) => {
                                let record = usize::from(record);
                                let width = heap.tables.get_unchecked(record).width;
                                let fields = std::slice::from_raw_parts(r.add((*i).row()), width);
                                make!(heap.new_row(record, fields))
                            }
                        };
                        a!() = func_value(case, row);
                        made!();
                    }
                    Do::CallF => {
                        // What cleanup moves are lists, maps and texts, so this stays the same value.
                        let value = *r.add((*i).row() + 1);
                        let Some((case, row)) = func_parts(value) else {
                            break Halt::Bug(Bug::NoRecord);
                        };
                        let case = *cases.add(case);
                        if quiet && case.does {
                            break Halt::Bug(Bug::NoRecord);
                        }
                        enter!();
                        // The value stood in the first register, and the inputs after it. Now what it takes along comes first.
                        let takes = usize::from(case.takes);
                        ptr::copy(r.add(1), r.add(takes), usize::from(case.inputs));
                        for at in 0..takes {
                            let column = heap.columns.get_unchecked(case.first as usize + at);
                            *r.add(at) = *column.get_unchecked(place(row));
                        }
                        i = code.add(case.start as usize - 1);
                    }
                    Do::GetF => {
                        reads!((*i).k, b!());
                        let column = heap.columns.get_unchecked((*i).k as usize);
                        let value = *column.get_unchecked(place(b!()));
                        heap.share((*i).c, value);
                        a!() = value;
                    }
                    Do::SetF => {
                        let (row, mut value) = (a!(), b!());
                        if row == 0 {
                            break Halt::Bug(Bug::NoRecord);
                        }
                        if (*i).c != 0 && ((*i).c != ROW || heap.is_marking()) {
                            value = make!(heap.store_field((*i).k as usize, value));
                            made!();
                        }
                        let column = (*i).k as usize;
                        if !heap.is_fresh(column, row) {
                            let cell = Cell::Field {
                                column: fits!(column, u32),
                                row: fits!(row, u32),
                            };
                            let old = heap.columns.get_unchecked(column);
                            let old = *old.get_unchecked(place(row));
                            heap.share((*i).c, old);
                            engine.changes(cell, old, None);
                            if old != value {
                                engine.differs(cell);
                            }
                        }
                        let column = heap.columns.get_unchecked_mut(column);
                        *column.get_unchecked_mut(place(row)) = value;
                    }
                    Do::MutField => {
                        let row = b!();
                        if row == 0 {
                            reads!((*i).k, 0);
                            a!() = 0;
                            continue;
                        }
                        let column = (*i).k as usize;
                        reads!((*i).k, row);
                        let old = *heap.columns.get_unchecked(column).get_unchecked(place(row));
                        let cell = Cell::Field {
                            column: fits!(column, u32),
                            row: fits!(row, u32),
                        };
                        let fresh = heap.is_fresh(column, row);
                        let next = *i.add(1);
                        let is_map = matches!(next.op, Do::SetM | Do::RemoveM);
                        let in_place =
                            (fresh || engine.noted(cell)) && heap.is_owned_by(is_map, old, cell);
                        if next.op == Do::Push && in_place {
                            let list = heap.lists.get_unchecked_mut(place(old));
                            if list.items.len() < list.items.capacity()
                                && is_free(list.code, &heap.phase)
                            {
                                list.items.push(*r.add(usize::from(next.b)));
                                if !fresh {
                                    engine.changes(cell, old, None);
                                    engine.differs(cell);
                                }
                                a!() = 0;
                                i = i.add(2);
                                continue;
                            }
                        }
                        let arg_b = *r.add(usize::from(next.b));
                        let steps = match next.op {
                            Do::Insert | Do::RemoveL => list_len!(old) / 64,
                            Do::Append => list_len!(arg_b) / 64,
                            Do::RemoveM => heap.maps.get_unchecked(place(old)).keys.len() / 64,
                            _ => 0,
                        } as u64;
                        if steps > 0 && steps > *later + left / ONE_STEP {
                            i = i.add(1);
                            break Halt::Bug(Bug::Time);
                        }
                        #[cfg(feature = "slow")]
                        let big = if slow.active && steps >= crate::slow::BIG_STEPS {
                            Some((crate::slow::cpu_ns(), slow.gc_ns))
                        } else {
                            None
                        };
                        let arg_c = if matches!(next.op, Do::SetL | Do::Insert | Do::SetM) {
                            *r.add(usize::from(next.c))
                        } else {
                            0
                        };
                        let copies = heap.copies;
                        let (new, mutated) = match heap.mutate_cell(
                            next.op,
                            old,
                            cell,
                            in_place,
                            arg_b,
                            arg_c,
                            fits!(next.k, u16),
                        ) {
                            Ok(done) => done,
                            Err(bug) => {
                                heap.copies = copies;
                                if bug != Bug::Memory {
                                    i = i.add(1);
                                }
                                break Halt::Bug(bug);
                            }
                        };
                        #[cfg(feature = "slow")]
                        if let Some((before_cpu, before_gc)) = big {
                            slow.sample_between(world, stack!(), spot!(), before_cpu, before_gc);
                            slow.steps_left = crate::slow::SAMPLE_STEPS;
                        }
                        if steps > 0 {
                            *later = *later + left / ONE_STEP - steps;
                            left &= CALLS;
                        }
                        if !fresh {
                            engine.changes(cell, old, None);
                            if mutated {
                                engine.differs(cell);
                            }
                        }
                        *heap
                            .columns
                            .get_unchecked_mut(column)
                            .get_unchecked_mut(place(row)) = new;
                        a!() = 0;
                        made!();
                        i = i.add(2);
                    }
                    Do::AddF => {
                        let (row, column) = (a!(), (*i).k as usize);
                        if row == 0 {
                            break Halt::Bug(Bug::NoRecord);
                        }
                        let old = heap.columns.get_unchecked(column);
                        let old = *old.get_unchecked(place(row));
                        let (new, more) = make!(added(old, b!(), (*i).c));
                        if !heap.is_fresh(column, row) {
                            let cell = Cell::Field {
                                column: fits!(column, u32),
                                row: fits!(row, u32),
                            };
                            engine.changes(cell, old, Some(more));
                            if old != new {
                                engine.differs(cell);
                            }
                        }
                        let column = heap.columns.get_unchecked_mut(column);
                        *column.get_unchecked_mut(place(row)) = new;
                    }

                    Do::LenL => a!() = heap.lists.get_unchecked(place(b!())).items.len() as u64,
                    Do::GetL => {
                        let list = heap.lists.get_unchecked(place(b!()));
                        let Ok(at) = usize::try_from(c!()) else {
                            break Halt::Bug(Bug::Range);
                        };
                        let Some(&value) = list.items.get(at) else {
                            break Halt::Bug(Bug::Range);
                        };
                        a!() = value;
                    }
                    Do::TryL => {
                        let list = heap.lists.get_unchecked(place(b!()));
                        let Ok(at) = usize::try_from(c!()) else {
                            jump!()
                        };
                        let Some(&value) = list.items.get(at) else {
                            jump!()
                        };
                        a!() = value;
                    }
                    Do::GetLF => {
                        let list = heap.lists.get_unchecked(place(b!()));
                        let Ok(at) = usize::try_from(c!()) else {
                            break Halt::Bug(Bug::Range);
                        };
                        let Some(&row) = list.items.get(at) else {
                            break Halt::Bug(Bug::Range);
                        };
                        reads!((*i).k, row);
                        let column = (*i).k as usize;
                        let value = *heap.columns.get_unchecked(column).get_unchecked(place(row));
                        heap.share_field(column, value);
                        a!() = value;
                    }
                    Do::Each => each!(|_item| jump!()),
                    // `Each`, and then the `GetF` that it jumps to.
                    Do::EachF => each!(|item| {
                        i = i.offset((*i).k as isize + 1);
                        field!(item);
                    }),
                    Do::EachMany => {
                        many!(rows_left!());
                        each!(|_item| again!())
                    }
                    Do::EachManyF => {
                        many!(rows_left!());
                        each!(|item| {
                            i = i.offset(((*i).k as isize >> 24) + 1);
                            field!(item);
                        })
                    }
                    Do::LoopMany => {
                        let rows = int!(b!()).saturating_sub(int!(a!()).saturating_add(1));
                        let rows = usize::try_from(rows.max(0)).unwrap_or(usize::MAX);
                        many!(rows);
                        counts!(again!())
                    }
                    Do::SumI => {
                        reads!((*i).k, 0);
                        with_steps!(
                            list_len!(b!()) / 64,
                            set_int!(heap.sum_ints(b!(), (*i).k as usize))
                        );
                    }
                    Do::SumN => {
                        reads!((*i).k, 0);
                        with_steps!(
                            list_len!(b!()) / 64,
                            set_num!(heap.sum_nums(b!(), (*i).k as usize))
                        );
                    }
                    Do::SortI => with_steps!(heap.steps_to_sort(b!(), false), {
                        a!() = make!(heap.sort(b!(), of_int, fits!((*i).k, u16)));
                        made!();
                    }),
                    Do::SortN => with_steps!(heap.steps_to_sort(b!(), false), {
                        a!() = make!(heap.sort(b!(), of_num, fits!((*i).k, u16)));
                        made!();
                    }),
                    Do::SortT => with_steps!(heap.steps_to_sort(b!(), true), {
                        a!() = make!(heap.sort_texts(b!(), fits!((*i).k, u16)));
                        made!();
                    }),
                    Do::SetL => {
                        let Ok(at) = usize::try_from(b!()) else {
                            break Halt::Bug(Bug::Range);
                        };
                        let value = c!();
                        let list = heap.lists.get_unchecked_mut(place(a!()));
                        match list.items.get_mut(at) {
                            Some(item)
                                if list.owner == Owner::Reg && is_free(list.code, &heap.phase) =>
                            {
                                *item = value;
                            }
                            _ => change!(heap.set_item(a!(), at, value)),
                        }
                    }
                    Do::Push => {
                        let value = b!();
                        let list = heap.lists.get_unchecked_mut(place(a!()));
                        let room = list.items.len() < list.items.capacity();
                        if room && list.owner == Owner::Reg && is_free(list.code, &heap.phase) {
                            list.items.push(value);
                        } else {
                            change!(heap.push(a!(), value, fits!((*i).k, u16)));
                        }
                    }
                    Do::Insert => with_steps!(
                        list_len!(a!()) / 64,
                        change!(match usize::try_from(b!()) {
                            Ok(at) => heap.insert(a!(), at, c!(), fits!((*i).k, u16)),
                            Err(_) => Err(Bug::Range),
                        })
                    ),
                    Do::Append => with_steps!(
                        list_len!(b!()) / 64,
                        change!(heap.append(a!(), b!(), fits!((*i).k, u16)))
                    ),
                    Do::RemoveL => with_steps!(
                        list_len!(a!()) / 64,
                        change!(match usize::try_from(b!()) {
                            Ok(at) => heap.remove_item(a!(), at),
                            Err(_) => Err(Bug::Range),
                        })
                    ),

                    Do::LenM => a!() = heap.maps.get_unchecked(place(b!())).keys.len() as u64,
                    Do::TryM => {
                        let Some(at) = heap.find(b!(), c!()) else {
                            jump!()
                        };
                        let map = heap.maps.get_unchecked(place(b!()));
                        a!() = *map.values.get_unchecked(at);
                    }
                    Do::SetM => change!(heap.set_key(a!(), b!(), c!(), fits!((*i).k, u16))),
                    Do::RemoveM => with_steps!(
                        heap.maps.get_unchecked(place(a!())).keys.len() / 64,
                        change!(heap.remove_key(a!(), b!()))
                    ),
                    Do::KeyM => {
                        let map = heap.maps.get_unchecked(place(b!()));
                        let Ok(at) = usize::try_from(c!()) else {
                            break Halt::Bug(Bug::Range);
                        };
                        let Some(&key) = map.keys.get(at) else {
                            break Halt::Bug(Bug::Range);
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
                        a!() = make!(heap.split(b!(), c!(), fits!((*i).k, u16)));
                        made!();
                    }),
                    Do::CharT => {
                        a!() = make!(heap.char_text(b!()));
                        made!();
                    }
                    Do::CodesT => with_steps!(text_len!(b!()) / 512, {
                        a!() = make!(heap.codes(b!(), fits!((*i).k, u16)));
                        made!();
                    }),
                    Do::ReadN => with_steps!(text_len!(b!()) / 512, {
                        set_num!(heap.read_num(b!()));
                    }),

                    Do::GetS => {
                        let scope = if (*i).c == 1 { APP } else { b!() };
                        let row = r.add(usize::from((*i).a));
                        if !get_state(heap, world, version, (*i).k as usize, scope, row) {
                            break Halt::Gone;
                        }
                        if E::READS {
                            let state = world.versions[version].states[(*i).k as usize];
                            for value in state.first..state.first + u32::from(state.count) {
                                engine.reads(Cell::State { scope, value });
                            }
                        }
                    }
                    Do::SetS => {
                        let scope = if (*i).c == 1 { APP } else { b!() };
                        let row = r.add(usize::from((*i).a));
                        let state = (*i).k as usize;
                        if !make!(set_state(heap, world, engine, version, state, scope, row)) {
                            break Halt::Gone;
                        }
                        made!();
                    }
                    Do::MutState => {
                        let scope = if (*i).c == 1 { APP } else { b!() };
                        let Some(open) = world.open(scope) else {
                            break Halt::Gone;
                        };
                        let state = *world
                            .versions
                            .get_unchecked(version)
                            .states
                            .get_unchecked((*i).k as usize);
                        let old = open.values.get_unchecked(state.slot as usize).value;
                        let cell = Cell::State {
                            scope,
                            value: state.first,
                        };
                        if E::READS {
                            engine.reads(cell);
                        }
                        let next = *i.add(1);
                        let is_map = matches!(next.op, Do::SetM | Do::RemoveM);
                        let in_place = engine.noted(cell) && heap.is_owned_by(is_map, old, cell);
                        if next.op == Do::Push && in_place {
                            let list = heap.lists.get_unchecked_mut(place(old));
                            if list.items.len() < list.items.capacity()
                                && is_free(list.code, &heap.phase)
                            {
                                list.items.push(*r.add(usize::from(next.b)));
                                engine.changes(cell, old, None);
                                engine.differs(cell);
                                a!() = 0;
                                i = i.add(2);
                                continue;
                            }
                        }
                        let arg_b = *r.add(usize::from(next.b));
                        let steps = match next.op {
                            Do::Insert | Do::RemoveL => list_len!(old) / 64,
                            Do::Append => list_len!(arg_b) / 64,
                            Do::RemoveM => heap.maps.get_unchecked(place(old)).keys.len() / 64,
                            _ => 0,
                        } as u64;
                        if steps > 0 && steps > *later + left / ONE_STEP {
                            i = i.add(1);
                            break Halt::Bug(Bug::Time);
                        }
                        #[cfg(feature = "slow")]
                        let big = if slow.active && steps >= crate::slow::BIG_STEPS {
                            Some((crate::slow::cpu_ns(), slow.gc_ns))
                        } else {
                            None
                        };
                        let arg_c = if matches!(next.op, Do::SetL | Do::Insert | Do::SetM) {
                            *r.add(usize::from(next.c))
                        } else {
                            0
                        };
                        let copies = heap.copies;
                        let (new, mutated) = match heap.mutate_cell(
                            next.op,
                            old,
                            cell,
                            in_place,
                            arg_b,
                            arg_c,
                            fits!(next.k, u16),
                        ) {
                            Ok(done) => done,
                            Err(bug) => {
                                heap.copies = copies;
                                if bug != Bug::Memory {
                                    i = i.add(1);
                                }
                                break Halt::Bug(bug);
                            }
                        };
                        #[cfg(feature = "slow")]
                        if let Some((before_cpu, before_gc)) = big {
                            slow.sample_between(world, stack!(), spot!(), before_cpu, before_gc);
                            slow.steps_left = crate::slow::SAMPLE_STEPS;
                        }
                        if steps > 0 {
                            *later = *later + left / ONE_STEP - steps;
                            left &= CALLS;
                        }
                        engine.changes(cell, old, None);
                        if mutated {
                            engine.differs(cell);
                        }
                        let open = world.open_mut(scope).unwrap_unchecked();
                        open.values.get_unchecked_mut(state.slot as usize).value = new;
                        a!() = 0;
                        made!();
                        i = i.add(2);
                    }
                    Do::AddS => {
                        let scope = if (*i).c & 4 != 0 { APP } else { b!() };
                        let state = world.versions[version].states[(*i).k as usize];
                        if !make!(add_state(world, engine, state, scope, a!(), (*i).c)) {
                            break Halt::Gone;
                        }
                    }
                    Do::KeyS => {
                        let Some(scope) = world.open(b!()) else {
                            break Halt::Gone;
                        };
                        a!() = world.key(scope.key).parts[(*i).k as usize].value;
                    }
                    Do::Outer => {
                        let Some(scope) = world.open(b!()) else {
                            break Halt::Gone;
                        };
                        a!() = scope.parent;
                    }
                    Do::Current => {
                        let parent = if (*i).c == 1 { APP } else { b!() };
                        if !world.is_open(parent) {
                            break Halt::Gone;
                        }
                        if E::READS {
                            engine.reads(open_in(parent, (*i).k as u32));
                        }
                        let scope = engine.current(parent, (*i).k as u32);
                        let right = scope.is_none_or(|it| world.is_scope(it, fits!((*i).k, u16)));
                        assert!(right, "the engine gave a scope of another kind");
                        a!() = u64::from(scope.is_some());
                        *r.add(usize::from((*i).a) + 1) = scope.unwrap_or(0);
                    }
                    Do::Now => {
                        step!();
                        a!() = match Now::of((*i).k) {
                            Some(Now::Int) => read_int(engine, int!(b!()), int!(c!())),
                            other => read_phone(engine, other == Some(Now::Clock)),
                        };
                    }
                    Do::Tell => {
                        step!();
                        let spot = spot!();
                        let row = spot.base + (*i).row() + 1;
                        make!(tell(
                            heap,
                            world,
                            engine,
                            stack!(),
                            spot,
                            (*i).k as usize,
                            row
                        ));
                        made!();
                    }
                    Do::Ask | Do::Single | Do::Together | Do::Open | Do::Forget => {
                        step!();
                        break Halt::Asks;
                    }
                    Do::Close | Do::Undo | Do::Quit => break Halt::Asks,
                }
            };
            // `code` was made from cells, so it may change under these pointers. No step was taken yet.
            if matches!(halt, Halt::Unready) {
                let at = i.offset_from_unsigned(code);
                ready(&mut world.versions[version], heap, at);
                i = i.sub(1);
                continue;
            }
            // Without memory it cleans up and does the instruction again. Until that is done it changes no register, and in
            // memory only what doesn't matter.
            if matches!(halt, Halt::Bug(Bug::Memory)) {
                // It only comes to an instruction again with a step, so with the same steps left nothing else ran since. The first cleanup
                // may only have ended one that ran already, and the second one was whole. What an instruction makes before it fails looks
                // like something new to clean up, so nothing else would end this.
                let here = (i, *later + left / ONE_STEP);
                let times = if failed.0 == here { failed.1 + 1 } else { 1 };
                failed = (here, times);
                if times <= 2
                    && make_room(
                        heap,
                        world,
                        engine,
                        stack!(),
                        spot!(),
                        #[cfg(feature = "slow")]
                        slow,
                    )
                    .is_ok()
                {
                    i = i.sub(1);
                    continue;
                }
            }
            let spot = spot!();
            #[cfg(feature = "slow")]
            if slow.active {
                let now = crate::slow::cpu_ns();
                let elapsed = now
                    .saturating_sub(slow_start)
                    .saturating_sub(slow.gc_ns.saturating_sub(slow_gc_start));
                slow.vm_ns = slow.vm_ns.saturating_add(elapsed);
                if slow_ran {
                    let rem = left / ONE_STEP;
                    slow.steps_left = if rem == 0 {
                        crate::slow::SAMPLE_STEPS
                    } else {
                        rem.min(crate::slow::SAMPLE_STEPS)
                    };
                }
                let tail = now
                    .saturating_sub(slow.last_cpu)
                    .saturating_sub(slow.gc_ns.saturating_sub(slow.gc_at_sample));
                if tail >= 500_000 {
                    slow.sample(world, stack!(), spot);
                }
            }
            (task.at, task.base) = (spot.at, spot.base);
            task.calls = left & CALLS;
            task.steps += left / ONE_STEP;
            task.copies = heap.copies;
            return halt;
        }
    }
}

/// The clock, or a random Num.
#[cold]
#[inline(never)]
fn read_phone(engine: &mut impl Engine, clock: bool) -> u64 {
    match (engine.host(), clock) {
        (Some(host), true) => host.clock().cast_unsigned(),
        (Some(host), false) => host.num().to_bits(),
        // 0 and 0.0 have the same bits.
        (None, _) => 0,
    }
}

/// A random Int from `from` to before `to`.
#[cold]
#[inline(never)]
fn read_int(engine: &mut impl Engine, from: i64, to: i64) -> u64 {
    let int = engine.host().map_or(from, |host| host.int(from, to));
    int.cast_unsigned()
}

/// Whether an item with this `Kind::code` goes into a list as it is. A number needs nothing but the first test.
#[inline(always)]
fn is_free(code: u8, phase: &Phase) -> bool {
    code == 0 || code == ROW && *phase != Phase::Mark
}

/// Copies the values of a state to these registers, or gives `false` when its scope is closed.
/// Marks any list or map read out of the state as shared.
///
/// # Safety
/// The registers are there.
#[inline(never)]
unsafe fn get_state(
    heap: &mut Heap,
    world: &World,
    version: usize,
    state: usize,
    scope: u64,
    to: *mut u64,
) -> bool {
    let Some(scope) = world.open(scope) else {
        return false;
    };
    let state = world.versions[version].states[state];
    let values = &scope.values[state.slot as usize..][..state.count.into()];
    for (at, slot) in values.iter().enumerate() {
        heap.share(slot.kind.code(), slot.value);
        // SAFETY: the caller promises that these are there.
        unsafe { *to.add(at) = slot.value };
    }
    true
}

/// The other way around. Without memory nothing has changed, and it can run again.
///
/// # Safety
/// The registers hold good values of the state's types.
#[inline(never)]
unsafe fn set_state(
    heap: &mut Heap,
    world: &mut World,
    engine: &mut impl Engine,
    version: usize,
    state: usize,
    scope: u64,
    from: *const u64,
) -> Result<bool, Bug> {
    let state = world.versions[version].states[state];
    let Some(open) = world.open_mut(scope) else {
        return Ok(false);
    };
    let values = &mut open.values[state.slot as usize..][..state.count.into()];
    let mut new = [0; 8];
    for (at, (new, slot)) in new.iter_mut().zip(&*values).enumerate() {
        // SAFETY: the caller promises that these are good.
        *new = heap.store(slot.kind, unsafe { *from.add(at) })?;
    }
    for ((value, slot), new) in (state.first..).zip(values).zip(new) {
        let cell = Cell::State { scope, value };
        heap.share(slot.kind.code(), slot.value);
        engine.changes(cell, slot.value, None);
        if slot.value != new {
            engine.differs(cell);
        }
        slot.value = new;
    }
    Ok(true)
}

/// The sum of an `AddF` or `AddS`, and what the engine keeps of it. In `how`, 1 takes `by` away, and 2 says that both are Num.
#[inline(always)]
fn added(old: u64, by: u64, how: u8) -> Result<(u64, More), Bug> {
    let less = how & 1 != 0;
    if how & 2 != 0 {
        let by = f64::from_bits(by);
        let by = if less { -by } else { by };
        return Ok(((f64::from_bits(old) + by).to_bits(), More::Num(by)));
    }
    let (old, by) = (old.cast_signed(), by.cast_signed());
    let (new, more) = if less {
        // Without its sign, the smallest one is 1 too large. That only counts for an `Undo` below it.
        (old.checked_sub(by), by.saturating_neg())
    } else {
        (old.checked_add(by), by)
    };
    Ok((new.ok_or(Bug::Overflow)?.cast_unsigned(), More::Int(more)))
}

/// Adds to the one value of a state, or gives `false` when its scope is closed.
#[inline(never)]
fn add_state(
    world: &mut World,
    engine: &mut impl Engine,
    state: StateAt,
    scope: u64,
    by: u64,
    how: u8,
) -> Result<bool, Bug> {
    let Some(open) = world.open_mut(scope) else {
        return Ok(false);
    };
    let slot = &mut open.values[state.slot as usize];
    let (new, more) = added(slot.value, by, how)?;
    let cell = Cell::State {
        scope,
        value: state.first,
    };
    engine.changes(cell, slot.value, Some(more));
    if slot.value != new {
        engine.differs(cell);
    }
    slot.value = new;
    Ok(true)
}

/// Does the cleanup that is due. Every register that `Checked::states` or `Checked::waiting` calls set is a root, and `World::kept`
/// gives everything else that is used.
#[cold]
#[inline(never)]
pub fn clean(
    heap: &mut Heap,
    world: &mut World,
    engine: &impl Engine,
    stack: &mut [u64],
    spot: Spot,
    ends: bool,
    #[cfg(feature = "slow")] slow: &mut crate::slow::Slow,
) -> Result<(), Bug> {
    #[cfg(feature = "slow")]
    let start = if slow.active {
        crate::slow::cpu_ns()
    } else {
        0
    };
    world.learn(stack, spot);
    let result = heap.clean(world.roots(stack, spot), &world.kept(engine), ends);
    #[cfg(feature = "slow")]
    slow.record_gc(start);
    result
}

/// The same without memory for something.
#[cold]
#[inline(never)]
fn make_room(
    heap: &mut Heap,
    world: &mut World,
    engine: &impl Engine,
    stack: &mut [u64],
    spot: Spot,
    #[cfg(feature = "slow")] slow: &mut crate::slow::Slow,
) -> Result<(), Bug> {
    #[cfg(feature = "slow")]
    let start = if slow.active {
        crate::slow::cpu_ns()
    } else {
        0
    };
    world.learn(stack, spot);
    let result = heap.make_room(world.roots(stack, spot), &world.kept(engine));
    #[cfg(feature = "slow")]
    slow.record_gc(start);
    result
}
