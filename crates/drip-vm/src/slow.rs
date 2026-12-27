//! Cheap sampling of slow runs while developing. Never compiled into a release build for a store.

use crate::world::{Spot, World, frames};
use crate::{Place, Vm};
use drip_code::Op;

/// Steps between samples while sampling is active. Short runs stay below this and pay no clock call inside the loop.
pub(crate) const SAMPLE_STEPS: u64 = 16_384;

/// A single instruction (`with_steps!`) taking at least this many steps is timed around its work.
pub(crate) const BIG_STEPS: u64 = 256;

/// Cap distinct sampled places per run so memory stays bounded.
const MOST_SAMPLES: usize = 64;

/// Up to so many caller frames are captured on the first hit of a place.
const MOST_CALLERS: usize = 8;

/// Thread CPU time in nanoseconds on Android and Linux, excluding OS preemption when the phone is busy.
#[cfg(all(any(target_os = "android", target_os = "linux"), not(miri)))]
pub fn cpu_ns() -> u64 {
    const CLOCK_THREAD_CPUTIME_ID: i32 = 3;
    #[repr(C)]
    struct Timespec {
        tv_sec: std::ffi::c_long,
        tv_nsec: std::ffi::c_long,
    }
    unsafe extern "C" {
        fn clock_gettime(clock_id: i32, tp: *mut Timespec) -> i32;
    }
    let mut ts = Timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: `ts` is a valid aligned pointer to a `Timespec` matching Linux and Android ABI (`c_long` fields).
    if unsafe { clock_gettime(CLOCK_THREAD_CPUTIME_ID, &raw mut ts) } != 0 {
        return 0;
    }
    let sec = u64::try_from(ts.tv_sec).unwrap_or(0);
    let nsec = u64::try_from(ts.tv_nsec).unwrap_or(0);
    sec.saturating_mul(1_000_000_000).saturating_add(nsec)
}

/// Fallback monotonic clock on platforms without Linux/Android `CLOCK_THREAD_CPUTIME_ID`, and under Miri.
#[cfg(not(all(any(target_os = "android", target_os = "linux"), not(miri))))]
pub fn cpu_ns() -> u64 {
    use std::sync::OnceLock;
    use std::time::Instant;
    static START: OnceLock<Instant> = OnceLock::new();
    u64::try_from(START.get_or_init(Instant::now).elapsed().as_nanos()).unwrap_or(u64::MAX)
}

/// CPU time attributed to one instruction, with its callers captured on first hit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sample {
    pub version: u64,
    pub place: Place,
    pub ns: u64,
    pub callers: Vec<Place>,
}

/// Summary of one engine-thread run.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SlowRun {
    /// Script CPU time excluding GC.
    pub vm_ns: u64,
    /// GC and arena cleanup CPU time spent during the run.
    pub gc_ns: u64,
    /// Hottest places first.
    pub samples: Vec<Sample>,
}

pub(crate) struct Slow {
    pub active: bool,
    pub steps_left: u64,
    pub last_cpu: u64,
    pub gc_ns: u64,
    pub gc_at_sample: u64,
    pub vm_ns: u64,
    pub samples: Vec<Sample>,
}

impl Default for Slow {
    fn default() -> Self {
        Self {
            active: false,
            steps_left: SAMPLE_STEPS,
            last_cpu: 0,
            gc_ns: 0,
            gc_at_sample: 0,
            vm_ns: 0,
            samples: Vec::new(),
        }
    }
}

impl Slow {
    pub(crate) fn begin(&mut self) {
        self.active = true;
        self.steps_left = SAMPLE_STEPS;
        self.last_cpu = cpu_ns();
        self.gc_ns = 0;
        self.gc_at_sample = 0;
        self.vm_ns = 0;
        self.samples.clear();
    }

    pub(crate) fn take(&mut self) -> SlowRun {
        self.active = false;
        self.samples.sort_by_key(|it| std::cmp::Reverse(it.ns));
        SlowRun {
            vm_ns: self.vm_ns,
            gc_ns: self.gc_ns,
            samples: std::mem::take(&mut self.samples),
        }
    }

    #[inline]
    pub(crate) fn record_gc(&mut self, start_cpu: u64) {
        if self.active {
            self.gc_ns = self
                .gc_ns
                .saturating_add(cpu_ns().saturating_sub(start_cpu));
        }
    }

    /// Attributes CPU time since `last_cpu` (minus GC) to `spot`.
    ///
    /// # Safety
    /// `spot` points into `world.versions[spot.version]` with a valid stack, as in `World::roots`.
    #[cold]
    #[inline(never)]
    pub(crate) unsafe fn sample(&mut self, world: &World, spot: Spot) {
        let now = cpu_ns();
        let dt = now
            .saturating_sub(self.last_cpu)
            .saturating_sub(self.gc_ns.saturating_sub(self.gc_at_sample));
        self.last_cpu = now;
        self.gc_at_sample = self.gc_ns;
        if dt == 0 {
            return;
        }
        // SAFETY: caller guarantees `spot` is valid in `world`.
        unsafe { self.add(world, spot, dt) };
    }

    /// Attributes CPU time between `(before_cpu, before_gc)` and now to `spot`.
    ///
    /// # Safety
    /// As for `sample`.
    #[cold]
    #[inline(never)]
    pub(crate) unsafe fn sample_between(
        &mut self,
        world: &World,
        spot: Spot,
        before_cpu: u64,
        before_gc: u64,
    ) {
        let now = cpu_ns();
        let dt = now
            .saturating_sub(before_cpu)
            .saturating_sub(self.gc_ns.saturating_sub(before_gc));
        self.last_cpu = now;
        self.gc_at_sample = self.gc_ns;
        if dt == 0 {
            return;
        }
        // SAFETY: caller guarantees `spot` is valid in `world`.
        unsafe { self.add(world, spot, dt) };
    }

    /// # Safety
    /// As for `sample`.
    unsafe fn add(&mut self, world: &World, spot: Spot, dt: u64) {
        let of = &world.versions[spot.version];
        let first = of.funcs.first().map_or(usize::MAX, |it| it.start as usize);
        if spot.at < first || spot.at >= of.code.len() {
            return;
        }
        let place = of.place(spot.at);
        if let Some(existing) = self
            .samples
            .iter_mut()
            .find(|it| it.version == of.number && it.place == place)
        {
            existing.ns = existing.ns.saturating_add(dt);
            return;
        }
        if self.samples.len() >= MOST_SAMPLES {
            return;
        }
        // SAFETY: caller guarantees `spot` has a valid frame chain in `world`.
        let callers = unsafe { frames(spot) }
            .skip(1)
            .filter(|&(_, at, _)| at >= first && at < of.code.len())
            .take(MOST_CALLERS)
            .map(|(_, at, _)| of.place(at))
            .collect();
        self.samples.push(Sample {
            version: of.number,
            place,
            ns: dt,
            callers,
        });
    }
}

impl Vm {
    /// Starts sampling slow runs on this VM. Worker VMs never call this.
    pub fn begin_slow(&mut self) {
        self.slow.begin();
    }

    /// Finishes sampling and returns script CPU time, GC CPU time, and hottest places.
    pub fn take_slow(&mut self) -> SlowRun {
        self.slow.take()
    }

    pub fn slow_gc_ns(&self) -> u64 {
        self.slow.gc_ns
    }

    pub fn slow_vm_ns(&self) -> u64 {
        self.slow.vm_ns
    }

    /// Whether the loop containing `place` writes app state (`SetS` or `AddS`), so a `worker fn` can't run it directly.
    pub fn loop_sets_state(&self, version: u64, place: Place) -> bool {
        let Some(of) = self.world.versions.iter().find(|it| it.number == version) else {
            return false;
        };
        let Some(func) = of.module.funcs.get(place.func) else {
            return false;
        };
        let code = &func.code;
        if place.at >= code.len() {
            return false;
        }
        let is_back = |op| matches!(op, Op::Back | Op::Loop | Op::Each);
        let range = if is_back(code[place.at].op) {
            let target = usize::try_from(code[place.at].k).unwrap_or(place.at);
            target.min(place.at)..=place.at
        } else if let Some((end, target)) =
            code[place.at..].iter().enumerate().find_map(|(d, ins)| {
                if !is_back(ins.op) {
                    return None;
                }
                let target = usize::try_from(ins.k).ok()?;
                (target <= place.at).then_some((place.at + d, target))
            })
        {
            target..=end
        } else {
            0..=code.len() - 1
        };
        code[range]
            .iter()
            .any(|ins| matches!(ins.op, Op::SetS | Op::AddS))
    }

    /// Start metadata for an entry function, if it is a `Start` of `version`.
    pub fn start_of_func(&self, version: u64, func: usize) -> Option<(&str, bool, bool)> {
        let of = self.world.versions.iter().find(|it| it.number == version)?;
        let start = of
            .module
            .starts
            .iter()
            .find(|it| it.func as usize == func)?;
        Some((&start.name, start.after, start.every))
    }

    /// Source name if `func` is a `changed` handler of a source in `version`.
    pub fn source_changed_by(&self, version: u64, func: usize) -> Option<&str> {
        let of = self.world.versions.iter().find(|it| it.number == version)?;
        let start_idx = u32::try_from(
            of.module
                .starts
                .iter()
                .position(|it| it.func as usize == func)?,
        )
        .ok()?;
        let source = of
            .module
            .sources
            .iter()
            .find(|it| it.changed.contains(&start_idx))?;
        let fetch = &of.module.starts[source.fetch as usize].name;
        Some(fetch.strip_prefix("fetch ").unwrap_or(fetch))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Limits;
    use drip_compiler::{Source, build_to_run, check};

    fn run_func(code: &str, name: &str) -> (Vm, usize) {
        let checked = check(&[Source {
            name: "main",
            text: code,
            plugin: false,
        }]);
        let app = checked
            .app
            .unwrap_or_else(|| panic!("{:?}", checked.errors));
        let id = app
            .decls
            .iter()
            .position(|it| it.name == name)
            .expect("function");
        let built = build_to_run(&app, &[id]).unwrap();
        let func = built.module.starts[0].func as usize;
        let vm = Vm::new(
            built.module,
            Limits {
                steps: 100_000_000,
                depth: 1_000,
                copies: 100_000_000,
                bytes: 64 << 20,
                event: 1 << 20,
            },
        );
        (vm, func)
    }

    #[test]
    fn short_runs_record_no_samples_and_long_loops_sample_the_hot_function() {
        let code = r#"
fn helper(n: int) -> int {
  var s = 0
  for i in 0..n { s += i % 7 }
  return s
}

fn fast() -> int { helper(100) }
fn slow() -> int { helper(200000) }
"#;
        let (mut vm, fast_fn) = run_func(code, "fast");
        vm.begin_slow();
        vm.run(fast_fn, &[]).unwrap();
        let fast = vm.take_slow();
        assert!(fast.samples.is_empty(), "short run took samples: {fast:?}");

        let (mut vm, slow_fn) = run_func(code, "slow");
        vm.begin_slow();
        vm.run(slow_fn, &[]).unwrap();
        let slow = vm.take_slow();
        assert!(!slow.samples.is_empty(), "long loop recorded no samples");
        assert!(slow.vm_ns > 0);
        // The hottest loop is in `helper`, which does not set app state.
        let top = &slow.samples[0];
        assert!(!vm.loop_sets_state(top.version, top.place));
    }

    #[test]
    fn state_mutating_loop_is_recognized() {
        let code = r#"
state total = 0
fn bump() {
  for i in 0..100000 { total += 1 }
}
"#;
        let (mut vm, func) = run_func(code, "bump");
        vm.begin_slow();
        vm.run(func, &[]).unwrap();
        let run = vm.take_slow();
        assert!(!run.samples.is_empty());
        let top = &run.samples[0];
        assert!(vm.loop_sets_state(top.version, top.place));
    }

    #[test]
    fn gc_time_is_tracked_separately_when_heap_cleans() {
        let code = r#"
type Box { name: text }
fn churn() -> int {
  var last = 0
  for i in 0..40000 {
    let b = Box { name: "row {i}" }
    last = b.name.len
  }
  return last
}
"#;
        let (mut vm, func) = run_func(code, "churn");
        vm.always_clean(Some(200));
        vm.begin_slow();
        vm.run(func, &[]).unwrap();
        let run = vm.take_slow();
        assert!(run.gc_ns > 0, "expected GC time to be tracked: {run:?}");
    }

    #[test]
    fn sampling_does_not_alter_step_limit() {
        let code = r#"
fn spin() -> int {
  var s = 0
  for i in 0..500000 { s += 1 }
  return s
}
"#;
        let checked = check(&[Source {
            name: "main",
            text: code,
            plugin: false,
        }]);
        let app = checked.app.unwrap();
        let id = app.decls.iter().position(|it| it.name == "spin").unwrap();
        let built = build_to_run(&app, &[id]).unwrap();
        let func = built.module.starts[0].func as usize;
        let limits = Limits {
            steps: 50_000,
            depth: 100,
            copies: 100_000,
            bytes: 8 << 20,
            event: 1 << 20,
        };
        let mut a = Vm::new(built.module.clone(), limits);
        let mut b = Vm::new(built.module, limits);
        b.begin_slow();
        assert_eq!(a.run(func, &[]), b.run(func, &[]));
    }
}
