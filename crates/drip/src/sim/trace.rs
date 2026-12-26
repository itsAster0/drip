//! Concrete choice traces, fault kinds, step logs, and disturbance counters for `drip sim`.

use drip_code::border::Value;
use drip_compiler::Spot;

/// Built-in and app-defined fault kinds.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub enum FaultKind {
    Bug,
    Hang,
    Loop,
    Saved,
    Stuck,
    Always,
}

impl FaultKind {
    pub fn name(self) -> &'static str {
        match self {
            FaultKind::Bug => "bug",
            FaultKind::Hang => "hang",
            FaultKind::Loop => "loop",
            FaultKind::Saved => "saved",
            FaultKind::Stuck => "stuck",
            FaultKind::Always => "always",
        }
    }
}

pub const ALL_CHECKS: [FaultKind; 6] = [
    FaultKind::Bug,
    FaultKind::Hang,
    FaultKind::Loop,
    FaultKind::Saved,
    FaultKind::Stuck,
    FaultKind::Always,
];

/// Perturbations that can happen on a real phone.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Perturb {
    Slow,
    Order,
    Fail,
    Tap,
    Back,
    Away,
    Kill,
    Clock,
    Phone,
}

impl Perturb {
    pub fn name(self) -> &'static str {
        match self {
            Perturb::Slow => "slow",
            Perturb::Order => "order",
            Perturb::Fail => "fail",
            Perturb::Tap => "tap",
            Perturb::Back => "back",
            Perturb::Away => "away",
            Perturb::Kill => "kill",
            Perturb::Clock => "clock",
            Perturb::Phone => "phone",
        }
    }
}

pub const ALL_FAULTS: [Perturb; 9] = [
    Perturb::Slow,
    Perturb::Order,
    Perturb::Fail,
    Perturb::Tap,
    Perturb::Back,
    Perturb::Away,
    Perturb::Kill,
    Perturb::Clock,
    Perturb::Phone,
];

/// How an in-flight answered effect call ends.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum CallOutcome {
    /// Runs the test's answer handler and returns its value.
    Answer,
    /// Fails before the test's answer runs (no server-side effect).
    FailBefore { case: usize, name: String },
    /// Runs the test's answer (server-side effect happens), then discards the reply and fails.
    FailAfter { case: usize, name: String },
}

/// Decision for one effect call in order of arrival.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct CallChoice {
    pub delay_ms: u64,
    pub outcome: CallOutcome,
}

/// One user or phone disturbance injected into a run.
#[derive(Clone, PartialEq, Debug)]
pub enum Injected {
    /// Tap the last tapped control again while an effect is still in flight.
    DoubleTap,
    /// Tap one of the currently visible enabled controls (by index mod count).
    TapVisible { index: usize },
    /// Press Android system Back.
    Back,
    /// App goes to background, optionally waits, reconnects or recreates renderer, and returns.
    Away {
        wait_ms: u64,
        online: bool,
        renderer: bool,
    },
    /// Kill the VM, keep committed `saved` files (optionally clearing `.cache` or dropping unsynced tail writes), restart `main`.
    Kill {
        clear_cache: bool,
        lose_unsynced: bool,
    },
    /// Jump wall `Clock.now` forward or backward without moving monotonic `run` backward.
    ClockJump { delta_ms: i64 },
    /// Change phone settings (dark mode, window size, font scale, RTL, language).
    PhoneChange {
        dark: bool,
        width: i32,
        height: i32,
        letters: f32,
        rtl: bool,
        language: usize,
    },
    /// Fire a typed event registered by a plugin's `pub fn ...(s: Sim)` hook.
    PluginEvent { index: usize },
}

/// Concrete sequence of choices recorded during a run, so the exact run can be replayed or shrunk.
#[derive(Clone, Default, Debug)]
pub struct Schedule {
    /// Choices for effect calls in order (`0, 1, ...`).
    pub calls: Vec<CallChoice>,
    /// `(step_point, action)` injected during the run.
    pub actions: Vec<(usize, Injected)>,
}

/// One step in plain words, with its source place when known.
#[derive(Clone, Debug)]
pub struct Step {
    pub text: String,
    pub spot: Option<Spot>,
}

/// Counts of what actually happened across simulation runs.
#[derive(Clone, Default, Debug)]
pub struct Stats {
    pub runs: usize,
    pub finished: usize,
    pub stopped_unanswered: usize,
    pub late: usize,
    pub reordered: usize,
    pub failed_before: usize,
    pub failed_after: usize,
    pub taps: usize,
    pub backs: usize,
    pub away: usize,
    pub kills: usize,
    pub clock: usize,
    pub phone: usize,
    pub events: usize,
}

impl Stats {
    pub fn add(&mut self, other: &Stats) {
        self.runs += other.runs;
        self.finished += other.finished;
        self.stopped_unanswered += other.stopped_unanswered;
        self.late += other.late;
        self.reordered += other.reordered;
        self.failed_before += other.failed_before;
        self.failed_after += other.failed_after;
        self.taps += other.taps;
        self.backs += other.backs;
        self.away += other.away;
        self.kills += other.kills;
        self.clock += other.clock;
        self.phone += other.phone;
        self.events += other.events;
    }

    pub fn summary(&self) -> String {
        let mut parts = vec![format!("{} finished", self.finished)];
        if self.stopped_unanswered > 0 {
            parts.push(format!("{} stopped early", self.stopped_unanswered));
        }
        let items = [
            (self.late, "late"),
            (self.reordered, "reordered"),
            (self.failed_before, "failed"),
            (self.failed_after, "lost"),
            (self.taps, "taps"),
            (self.backs, "backs"),
            (self.away, "away"),
            (self.kills, "kills"),
            (self.clock, "clock"),
            (self.phone, "phone"),
            (self.events, "events"),
        ];
        for (n, label) in items {
            if n > 0 {
                parts.push(format!("{n} {label}"));
            }
        }
        parts.join(", ")
    }
}

/// A unique fault found in a simulation run.
#[derive(Clone, Debug)]
pub struct Fault {
    pub kind: FaultKind,
    /// Headline of the fault (bug text, invariant name, etc.).
    pub title: String,
    /// Detail lines (such as `Left:` / `Right:` for an `always` check).
    pub detail: String,
    /// Source place for deduplication and `// sim:` acceptance.
    pub spot: Option<Spot>,
    pub test_name: String,
    pub test_index: usize,
    pub seed: u64,
    pub steps: Vec<Step>,
    pub schedule: Schedule,
    /// Raw report values from a failing `always` block `(decl_id, results)`, decoded on the main thread.
    pub report: Option<(usize, Vec<Value>)>,
    /// Path of the generated `drip replay 1` file, when replayable.
    pub replay_path: Option<String>,
    pub other_ways: usize,
}

impl Fault {
    /// Key used to deduplicate identical faults across runs.
    pub fn dedup_key(&self) -> (FaultKind, Option<(usize, usize)>, String) {
        let place = self.spot.map(|s| (s.file, s.span.start));
        let key_title = if self.kind == FaultKind::Always || place.is_none() {
            self.title.clone()
        } else {
            String::new()
        };
        (self.kind, place, key_title)
    }
}
