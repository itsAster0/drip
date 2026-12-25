//! A memory budget shared across all worker interpreters and queued copies.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

/// Counts bytes held across all worker heaps and waiting copies together.
#[derive(Debug)]
pub struct SharedBudget {
    limit: usize,
    used: AtomicUsize,
}

impl SharedBudget {
    pub fn new(limit: usize) -> Arc<Self> {
        Arc::new(Self {
            limit,
            used: AtomicUsize::new(0),
        })
    }

    pub fn limit(&self) -> usize {
        self.limit
    }

    pub fn used(&self) -> usize {
        self.used.load(Ordering::Relaxed)
    }

    pub fn left(&self) -> usize {
        self.limit.saturating_sub(self.used())
    }

    pub fn is_over(&self) -> bool {
        self.used() > self.limit
    }

    /// Reserves `bytes` if the shared budget has room.
    pub fn try_take(&self, bytes: usize) -> bool {
        if bytes == 0 {
            return true;
        }
        let mut cur = self.used.load(Ordering::Relaxed);
        loop {
            let Some(next) = cur.checked_add(bytes) else {
                return false;
            };
            if next > self.limit {
                return false;
            }
            match self
                .used
                .compare_exchange_weak(cur, next, Ordering::Relaxed, Ordering::Relaxed)
            {
                Ok(_) => return true,
                Err(seen) => cur = seen,
            }
        }
    }

    /// Reserves `bytes` even when temporarily over the limit (as during `unlimited` or `empty_arena`).
    pub fn take_any(&self, bytes: usize) {
        if bytes > 0 {
            self.used.fetch_add(bytes, Ordering::Relaxed);
        }
    }

    /// Returns `bytes` that were previously taken.
    pub fn give(&self, bytes: usize) {
        if bytes > 0 {
            self.used.fetch_sub(bytes, Ordering::Relaxed);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Limits, Slice, Vm};
    use drip_code::border::{APP, Cell, Engine, Interpreter, Kept, Rest, Row, Value};
    use drip_code::views::Hears;
    use drip_code::{Effect, Func, Ins, Module, Op, Start, Type};

    struct Quiet;
    impl Hears for Quiet {}
    impl Engine for Quiet {
        fn changes(&mut self, _: Cell, _: u64) {}
        fn current(&self, _: u64, _: u32) -> Option<u64> {
            None
        }
        fn saved(&self, _: u64, _: u32) -> Option<&Kept> {
            None
        }
        fn rows(&self, _: &mut dyn FnMut(Row)) {}
        fn notes(&self, _: &mut dyn FnMut(Cell, u64)) {}
    }

    #[test]
    fn shared_budget_across_threads_and_run_slice() {
        let budget = SharedBudget::new(1024);
        assert!(budget.try_take(600));
        assert!(!budget.try_take(500));
        let b2 = budget.clone();
        let t = std::thread::spawn(move || {
            assert!(b2.try_take(400));
            assert!(!b2.try_take(25));
            b2.give(400);
        });
        t.join().unwrap();
        budget.give(600);
        assert_eq!(budget.used(), 0);

        // Simple loop module to exercise `Vm::with_budget`, `run_slice`, and `cancel_slice` under Miri.
        let module = drip_code::check(Module {
            types: vec![Type::Int],
            records: vec![],
            scopes: vec![],
            states: vec![],
            shapes: vec![],
            effects: vec![Effect {
                name: "worker.gave".into(),
                tells: false,
                inputs: vec![0],
                results: vec![],
            }],
            starts: vec![Start {
                name: "worker:loop".into(),
                func: 0,
                after: false,
                every: false,
            }],
            sources: vec![],
            groups: vec![],
            was: vec![],
            ints: vec![],
            nums: vec![],
            texts: vec![],
            funcs: vec![Func {
                inputs: 1,
                lent: vec![false],
                results: vec![],
                inside: false,
                pauses: true,
                sets: false,
                regs: vec![0, 0, 0],
                code: vec![
                    Ins {
                        op: Op::Int,
                        a: 1,
                        b: 0,
                        c: 0,
                        k: 50,
                    }, // r1 = 50
                    Ins {
                        op: Op::Loop,
                        a: 0,
                        b: 1,
                        c: 0,
                        k: 1,
                    }, // r0 += 1; if r0 < r1 jump 1
                    Ins {
                        op: Op::Move,
                        a: 2,
                        b: 0,
                        c: 0,
                        k: 0,
                    }, // r2 = r0
                    Ins {
                        op: Op::Ask,
                        a: 1,
                        b: 0,
                        c: 0,
                        k: 0,
                    }, // ask worker.gave(r2)
                    Ins {
                        op: Op::Ret,
                        a: 0,
                        b: 0,
                        c: 0,
                        k: 0,
                    },
                ],
            }],
        })
        .unwrap();

        let shared = SharedBudget::new(4 << 20);
        let limits = Limits {
            steps: 10_000,
            depth: 64,
            copies: 10_000,
            bytes: 4 << 20,
            event: 64 << 10,
        };
        let mut vm = Vm::with_budget(limits, Some(shared.clone()));
        vm.load(0, module.clone());
        let mut quiet = Quiet;
        assert!(vm.open(APP, 0, 0, 0, &mut quiet));
        let start = vm.name("worker:loop");
        assert!(vm.begin(1, 0, start, APP, vec![Value::Int(0)]));
        let mut used = 0;
        let mut slices = 0;
        let rest = loop {
            match vm.run_slice(1, 20, &mut used, &mut quiet) {
                Slice::More => slices += 1,
                Slice::Rest(r) => break r,
            }
        };
        assert!(slices >= 2, "expected multiple slices, got {slices}");
        assert!(matches!(rest, Rest::Ask { .. }));
        assert_eq!(vm.asked(1), vec![Value::Int(50)]);
        vm.free(1);

        // Now start again and cancel mid-slice.
        assert!(vm.begin(2, 0, start, APP, vec![Value::Int(0)]));
        let mut used2 = 0;
        assert_eq!(vm.run_slice(2, 20, &mut used2, &mut quiet), Slice::More);
        vm.cancel_slice(2);
        drop(vm);
        assert_eq!(shared.used(), 0);
    }
}
