//! Runs one deterministic simulation of a test with realistic phone perturbations and built-in fault detectors.

use super::replay::{ReplayEvent, ReplayLog};
use super::rng::Rng;
use super::trace::{
    CallChoice, CallOutcome, Fault, FaultKind, Injected, Perturb, Schedule, Stats, Step,
};
use crate::live::{Asker, in_file, pressure::Pressure, reads, settle_pressure};
use drip_code::border::{APP, Interpreter, Value};
use drip_code::host::{Host, Now};
use drip_code::needs::{TELL, heard, without_hosts};
use drip_code::pack::Packed;
use drip_code::{Bug, Checked};
use drip_compiler::{
    ANSWERED, CAME, EVENT, GAVE, HAPPEN, Lines, OLDER, ORIGINAL, READS, SIM_ERROR, SIM_EVENT,
    SIM_MISSING, Spot,
};
use drip_engine::layout::{Id, hears};
use drip_engine::live::{End, Live, Out, Outside, Word, take_older};
use drip_engine::saved::{Pretend, Reads, Saved, ToyVault};
use drip_engine::timers::Timers;
use drip_engine::window::{Letters, VEIL, Window};
use drip_vm::workers::{Call, Config, Done, Workers};
use drip_vm::{Failure, Limits, Vm};
use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};
use std::sync::{Arc, mpsc};
use std::time::Duration;

/// VM limits per event in simulation (generous for tests, stops infinite loops fast).
const LIMITS: Limits = Limits {
    steps: 20_000_000,
    depth: 2_000,
    copies: 20_000_000,
    bytes: 1 << 27,
    event: 1 << 20,
};

/// Maximum pauses in a single simulation run before flagging a `hang`.
const MAX_PAUSES: usize = 20_000;

/// Consecutive identical calls without user action, app timer, clock jump, or backoff before flagging `loop`.
const LOOP_LIMIT: usize = 6;

/// Phone window presets for `phone` perturbation.
const SIZES: [[i32; 2]; 4] = [[400, 800], [320, 640], [800, 1280], [800, 400]];
const LETTERS: [f32; 3] = [1.0, 1.3, 2.0];
const WAKE: &str = "tell Clock.wake";
const LANGUAGE: &str = "Phone.language";
const DAY: Duration = Duration::from_secs(24 * 60 * 60);
const AGAIN: Duration = Duration::from_secs(30);
const AT_MOST: Duration = Duration::from_secs(5 * 60 * 60);

/// Error cases that an answered effect or function can return.
#[derive(Clone, Debug)]
pub struct EffectMeta {
    /// `(case_index, case_name, may_have_had_effect)`
    pub cases: Vec<(usize, String, bool)>,
}

/// One test to simulate.
#[derive(Clone, Debug)]
pub struct TestMeta {
    pub name: String,
    pub start: String,
    pub earlier: Vec<String>,
    pub setup: Option<String>,
}

/// One `always "name" { .. }` invariant to check after every drawn pause or event.
#[derive(Clone, Debug)]
pub struct InvariantMeta {
    pub id: usize,
    pub name: String,
    pub start: String,
    pub spot: Spot,
}

/// Sync interval matching `SYNC_AFTER` in `drip-engine/src/saved.rs`.
const SYNC_AFTER: Duration = Duration::from_secs(1);

/// Read-only plan shared across worker threads (`Send + Sync`).
pub struct Plan {
    pub module: Checked,
    pub main_start: Option<String>,
    pub fetches: HashMap<usize, String>,
    pub effects: HashMap<String, EffectMeta>,
    /// Names of genuine `effect` calls (not answered internal Drip functions), for `drip replay` eligibility.
    pub real_effects: HashSet<String>,
    pub lines: Lines,
    pub drawn: HashMap<i64, (Spot, bool)>,
    /// Module function indices that belong directly to `test` bodies (not app code).
    pub test_funcs: HashSet<usize>,
    pub invariants: Vec<InvariantMeta>,
    /// Typed events registered by plugin `pub fn ...(s: Sim)` hooks (`(event_name, payload_values)`).
    pub plugin_events: Vec<(String, Vec<Value>)>,
    pub languages: Vec<String>,
    pub plugin_files: Vec<bool>,
    pub hears: Vec<String>,
    pub active_names: Vec<String>,
    pub bg_names: Vec<String>,
    pub worker_module: Option<Arc<Checked>>,
    pub tests: Vec<TestMeta>,
    pub faults: Vec<Perturb>,
    pub checks: Vec<FaultKind>,
    pub max_steps: usize,
}

impl Plan {
    pub fn has_fault(&self, p: Perturb) -> bool {
        self.faults.contains(&p)
    }

    pub fn has_check(&self, k: FaultKind) -> bool {
        self.checks.contains(&k)
    }

    pub fn spot_of_places(&self, places: &[(usize, usize)]) -> Option<Spot> {
        let all = self.lines.lines(places);
        all.iter()
            .find(|(spot, _)| !self.plugin_files.get(spot.file).copied().unwrap_or(false))
            .or_else(|| all.first())
            .map(|(spot, _)| *spot)
    }

    pub fn spot_of_sites(&self, sites: &[i64]) -> Option<Spot> {
        sites
            .iter()
            .rev()
            .filter_map(|site| self.drawn.get(site))
            .find(|(spot, _)| !self.plugin_files.get(spot.file).copied().unwrap_or(false))
            .or_else(|| {
                sites
                    .iter()
                    .rev()
                    .filter_map(|site| self.drawn.get(site))
                    .next()
            })
            .map(|(spot, _)| *spot)
    }

    pub fn format_spot(&self, spot: Spot) -> String {
        if let Some((path, text)) = self.lines.files().get(spot.file) {
            let (line, _) = drip_compiler::place(text, spot.span.start);
            return format!("{path}:{line}");
        }
        String::new()
    }
}

/// Output of one simulation run.
pub struct RunResult {
    pub fault: Option<Fault>,
    pub stats: Stats,
}

#[derive(Default)]
struct Said {
    outs: Vec<Out>,
}

impl Outside for Said {
    fn say(&mut self, out: Out) {
        match out {
            Out::Log { .. } | Out::SpanBegan { .. } | Out::SpanEnded { .. } => {}
            out => self.outs.push(out),
        }
    }
}

/// What a test asked of its screen.
enum Asked {
    Shows(String),
    Visible(String),
    Found(bool),
    Drawn,
}

/// One in-flight answered effect call.
struct InFlight {
    call: u64,
    seq: usize,
    effect_nth: usize,
    name: String,
    due: Duration,
    outcome: CallOutcome,
    spot: Option<Spot>,
}

/// One scheduled job word (mirrors `live.rs`).
struct Due {
    word: Word,
    start: u32,
    again: Option<Again>,
    at: Duration,
}

#[derive(Clone, Copy)]
enum Again {
    Every(Duration),
    Daily(Duration),
}

impl Again {
    fn after(self, clock: i64, now: Duration) -> Duration {
        match self {
            Again::Every(every) => now + every,
            Again::Daily(at) => {
                let day = DAY.as_millis() as i64;
                let gone = (clock - at.as_millis() as i64).rem_euclid(day);
                now + Duration::from_millis((day - gone) as u64)
            }
        }
    }
}

#[derive(Default)]
struct Jobs {
    all: Vec<Due>,
    moments: Vec<(String, Duration, u32)>,
    waiting: Vec<(u64, u32)>,
    last: Option<(String, u32)>,
    runs: Option<u64>,
}

impl Jobs {
    fn look(&mut self, live: &mut Live<Vm>, said: &mut Said, clock: i64, now: Duration) {
        let words = live.words(said);
        self.all.retain(|due| words.contains(&due.word));
        for word in words {
            let field = |of: &str| {
                word.fields.iter().find_map(|field| match field {
                    (name, Value::Int(time)) if name == of => {
                        u64::try_from(*time).ok().map(Duration::from_millis)
                    }
                    _ => None,
                })
            };
            let every = field("every").filter(|it| !it.is_zero());
            let again = field("at").map(Again::Daily).or(every.map(Again::Every));
            if let Some(start) = word.start
                && !self.all.iter().any(|due| due.word == word)
            {
                self.all.push(Due {
                    at: again.map_or(now, |it| it.after(clock, now)),
                    word,
                    start,
                    again,
                });
            }
        }
    }

    fn wake(&mut self, name: &str, at: Option<Duration>) {
        self.moments.retain(|it| it.0 != name);
        self.moments.extend(at.map(|at| (name.into(), at, 0)));
    }

    fn next(&self, now: Duration, until: Duration) -> Option<Duration> {
        if self.runs.is_some() {
            return None;
        }
        if !self.waiting.is_empty() {
            return Some(now);
        }
        let there = |name: &str| self.all.iter().any(|due| due.word.name == name);
        let all = self.all.iter().filter(|due| due.again.is_some());
        let moments = self.moments.iter().filter(|it| there(&it.0));
        let all = all.map(|due| due.at).chain(moments.map(|it| it.1));
        all.min().map(|at| at.max(now)).filter(|at| *at <= until)
    }

    fn take(&mut self, clock: i64, now: Duration) -> Option<(u64, u32)> {
        if self.waiting.is_empty() {
            self.last = None;
            let mut dues = self.all.iter_mut();
            if let Some(due) = dues.find(|due| due.again.is_some() && due.at <= now) {
                due.at = due.again.map_or(now, |it| it.after(clock, now));
                let name = &due.word.name;
                self.moments.retain(|it| it.2 == 0 || it.0 != *name);
                self.last = Some((name.clone(), 0));
                return Some((due.word.scope, due.start));
            }
            let there = |name: &str| self.all.iter().any(|due| due.word.name == name);
            let mut moments = self.moments.iter();
            let at = moments.position(|it| it.1 <= now && there(&it.0))?;
            let (name, _, failed) = self.moments.remove(at);
            let all = self.all.iter().filter(|due| due.word.name == name);
            self.waiting = all.map(|due| (due.word.scope, due.start)).collect();
            self.last = Some((name, failed));
        }
        self.waiting.pop()
    }

    fn failed(&mut self, now: Duration) {
        if let Some((name, failed)) = self.last.take()
            && !self.moments.iter().any(|it| it.0 == name)
        {
            let wait = AGAIN * 2u32.pow(failed.min(16));
            self.moments
                .push((name, now + wait.min(AT_MOST), failed + 1));
        }
    }
}

struct Beside {
    module: Arc<Checked>,
    workers: Workers,
    waits: BTreeSet<u64>,
    came: HashMap<u64, Done>,
    hears: mpsc::Receiver<Done>,
}

impl Beside {
    fn new(module: Arc<Checked>) -> Self {
        let (tells, hears) = mpsc::channel();
        let sink = Arc::new(move |done| _ = tells.send(done));
        Self {
            workers: Workers::new(Config::for_app(LIMITS, module.settings), sink),
            module,
            waits: BTreeSet::new(),
            came: HashMap::new(),
            hears,
        }
    }

    fn start(&mut self, call: u64, start: &str, inputs: Result<Box<Packed>, Bug>) {
        self.waits.insert(call);
        self.workers.start(Call {
            call,
            version: 0,
            module: self.module.clone(),
            start: start.into(),
            inputs,
            limits: None,
        });
    }

    fn cancel(&mut self, call: u64) {
        if self.waits.remove(&call) {
            self.workers.cancel(call);
        }
    }

    fn next(&mut self) -> Option<Done> {
        let first = self.waits.pop_first()?;
        loop {
            if let Some(done) = self.came.remove(&first) {
                return Some(done);
            }
            let done = self.hears.recv().expect("each call that waits is told");
            self.came.insert(done.call, done);
        }
    }

    fn is_empty(&self) -> bool {
        self.waits.is_empty()
    }
}

/// Focus profile for a random run so each class of phone timing issue is explored reliably.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Profile {
    Mixed,
    /// Sustained network/server failures with few extra injections (exposes retry loops and offline paths).
    Outage,
    /// Heavy delays, reordering, lost replies, and double-taps (exposes race conditions and double sends).
    Race,
    /// Lifecycle, kill+restart, back, clock jumps, and phone config changes.
    Lifecycle,
}

/// Source of choices: either generating randomly and recording, or replaying a fixed `Schedule`.
enum Driver<'a> {
    Random {
        rng: Rng,
        recorded: Schedule,
        injected_count: usize,
        killed: bool,
        profile: Profile,
    },
    Replay {
        schedule: &'a Schedule,
        call_at: usize,
        action_at: usize,
        probe_overlay: bool,
    },
}

/// Collected registrations from one plugin `pub fn ...(s: Sim)` hook.
pub struct SimHookResult {
    pub errors: HashMap<String, Vec<usize>>,
    pub events: Vec<(String, Vec<Value>)>,
}

/// Executes one plugin `pub fn ...(s: Sim)` hook on a fresh VM and collects its `s.errors` and `s.event` registrations.
pub fn run_sim_hook(module: &Checked, start_name: &str) -> SimHookResult {
    let mut said = Said::default();
    let mut live = Live::new(
        Vm::empty(LIMITS.for_app(module.settings)),
        module.clone(),
        None,
        &mut said,
    );
    let mut pressure = Pressure::new(module.settings);
    let start = live.vm.name(start_name);
    begin_event(&mut live, &mut said, APP, start);
    let mut errors: HashMap<String, Vec<usize>> = HashMap::new();
    let mut events: Vec<(String, Vec<Value>)> = vec![];
    for _ in 0..32 {
        let outs = std::mem::take(&mut said.outs);
        if outs.is_empty() {
            break;
        }
        for out in outs {
            if setting(&out, &mut pressure, &mut live, &mut said) {
                continue;
            }
            match out {
                Out::Tell { effect, inputs } => {
                    let name = live.vm.text(effect);
                    if let Some(rest) = name.strip_prefix(TELL) {
                        if let Some(effect_name) = rest.strip_prefix(SIM_ERROR) {
                            if let [Value::List(items)] = inputs.as_slice() {
                                let entry = errors.entry(effect_name.to_string()).or_default();
                                for item in items {
                                    let case = match item {
                                        Value::Int(c) => usize::try_from(*c).ok(),
                                        Value::Record(fields) => match fields.first() {
                                            Some(Value::Int(c)) => usize::try_from(*c).ok(),
                                            _ => None,
                                        },
                                        _ => None,
                                    };
                                    if let Some(c) = case
                                        && !entry.contains(&c)
                                    {
                                        entry.push(c);
                                    }
                                }
                            }
                        } else if let Some(event_name) = rest.strip_prefix(SIM_EVENT) {
                            events.push((event_name.to_string(), inputs));
                        }
                    }
                }
                Out::Start { call, effect, .. } if live.vm.text(effect) == GAVE => {
                    live.answer(&mut said, call, vec![]);
                }
                _ => {}
            }
        }
    }
    SimHookResult { errors, events }
}

/// Runs one deterministic simulation of `plan.tests[test_index]`.
pub fn run_one(plan: &Plan, test_index: usize, seed: u64, replay: Option<&Schedule>) -> RunResult {
    run_with_probe(plan, test_index, seed, replay, None, None)
}

/// Replays a minimized `schedule` once and collects a `ReplayLog` for `drip replay`.
pub fn record_replay(plan: &Plan, test_index: usize, seed: u64, schedule: &Schedule) -> ReplayLog {
    let mut log = ReplayLog::default();
    run_with_probe(plan, test_index, seed, Some(schedule), None, Some(&mut log));
    log
}

/// Optional extra action executed at the end of a replay to probe whether an `above` overlay is genuinely stuck.
#[derive(Clone, Copy)]
enum OverlayProbe {
    Back,
    Tap(usize),
}

fn run_with_probe(
    plan: &Plan,
    test_index: usize,
    seed: u64,
    replay: Option<&Schedule>,
    probe: Option<OverlayProbe>,
    mut rlog: Option<&mut ReplayLog>,
) -> RunResult {
    let test = &plan.tests[test_index];
    let files = Pretend::new(seed);
    let mut now = Duration::ZERO;
    let mut clock_offset: i64 = 0;
    let mut channel: Option<String> = None;
    let mut group: Option<String> = None;
    let mut stats = Stats {
        runs: 1,
        ..Stats::default()
    };

    // Run `earlier { }` blocks cleanly on the `Pretend` disk before the main simulation starts.
    for earlier in &test.earlier {
        let Ok(saved) = Saved::in_memory(&files, ToyVault::new(1)) else {
            return RunResult { fault: None, stats };
        };
        if !run_clean_prefix(
            plan,
            earlier,
            saved,
            &mut now,
            clock_offset,
            &mut channel,
            &mut group,
        ) {
            return RunResult { fault: None, stats };
        }
        if let Ok(mut reopen) = Saved::in_memory(&files, ToyVault::new(1)) {
            let _ = take_older(&mut reopen, OLDER);
            let _ = reopen.flush();
        }
    }

    let mut driver = match replay {
        Some(schedule) => Driver::Replay {
            schedule,
            call_at: 0,
            action_at: 0,
            probe_overlay: probe.is_some(),
        },
        None => {
            let mut rng = Rng::new(seed);
            let profile = match rng.below(10) {
                0 | 1 => Profile::Outage,
                2..=4 => Profile::Race,
                5 | 6 => Profile::Lifecycle,
                _ => Profile::Mixed,
            };
            Driver::Random {
                rng,
                recorded: Schedule::default(),
                injected_count: 0,
                killed: false,
                profile,
            }
        }
    };

    let mut saved = match Saved::in_memory(&files, ToyVault::new(1)) {
        Ok(saved) => saved,
        Err(err) => {
            let fault = make_fault(
                FaultKind::Saved,
                format!("saved values could not be opened: {err}"),
                String::new(),
                None,
                test,
                test_index,
                seed,
                vec![],
                Schedule::default(),
            );
            return RunResult {
                fault: plan.has_check(FaultKind::Saved).then_some(fault),
                stats,
            };
        }
    };
    // Hold writes in memory until deterministic sync points (`SYNC_AFTER` or `Away`), so `Kill`
    // can deterministically either flush them or drop the unsynced tail without OS thread races.
    saved.hold();
    if rlog.is_some() {
        saved.reads = Some(Reads::default());
    }
    if let Some(log) = rlog.as_deref_mut() {
        log.clock = clock_offset;
        log.events.push(ReplayEvent::Window {
            ms: 0,
            width: 400,
            height: 800,
            letters: 1.0,
            dark: false,
            rtl: false,
        });
    }

    let mut sim = SimState::new(
        plan,
        saved,
        now,
        clock_offset,
        channel,
        group,
        &test.start,
        seed,
    );
    let mut last_sync = sim.now;
    let mut dirty = true;
    let mut steps: Vec<Step> = vec![];
    let mut pauses = 0usize;
    let mut turn = 0usize;
    let mut call_seq = 0usize;
    let mut consecutive: HashMap<(String, String), usize> = HashMap::new();
    let mut last_tap: Option<(Vec<u8>, String, Option<Spot>)> = None;
    let mut had_screen = false;
    let mut left_root = false;
    let mut own_done = false;
    let mut post_kill_steps = 0usize;
    let mut post_done_steps = 0usize;
    let mut after_kill = false;

    loop {
        while sim.live.draw_still(&mut sim.said, Some(&mut Letters)) {}
        settle_pressure(
            &mut sim.pressure,
            &mut sim.live,
            &mut sim.said,
            &sim.hears,
            |_| {},
        );
        // 1. Drain engine outputs.
        let out = std::mem::take(&mut sim.said.outs);
        if !out.is_empty() {
            dirty = true;
        }
        if let Some(log) = rlog.as_deref_mut() {
            drain_saved_reads(&mut sim.live, log);
            for item in &out {
                if let Out::Tell { effect, inputs } = item {
                    let name = sim.live.vm.text(*effect);
                    if let Some(rest) = name.strip_prefix(TELL)
                        && let Some(rest) = rest.strip_prefix(CAME)
                        && let Some(bare) = rest.strip_prefix(ANSWERED)
                        && !inputs.is_empty()
                    {
                        let nth = sim
                            .pending_nth
                            .get_mut(bare)
                            .and_then(VecDeque::pop_front)
                            .unwrap_or(1);
                        log.events.push(ReplayEvent::Answer {
                            ms: sim.now.as_millis() as u64,
                            effect: bare.to_string(),
                            nth,
                            results: inputs[1..].to_vec(),
                        });
                    }
                    // A phone reads its own clock and numbers, not the answer of a test.
                    let answered = name
                        .strip_prefix(TELL)
                        .and_then(|it| it.strip_prefix(ANSWERED));
                    log.non_replayable |= answered.and_then(Now::named).is_some();
                }
            }
        }
        match check_engine_outs(
            plan, &mut sim, &out, test, test_index, seed, &steps, &driver, after_kill,
        ) {
            OutCheck::Fault(fault) => {
                return RunResult {
                    fault: Some(*fault),
                    stats,
                };
            }
            OutCheck::TestScriptMismatch => {
                stats.stopped_unanswered += 1;
                return RunResult { fault: None, stats };
            }
            OutCheck::Ok => {}
        }

        for out in out {
            if setting(&out, &mut sim.pressure, &mut sim.live, &mut sim.said) {
                continue;
            }
            match &out {
                Out::Leave => left_root = true,
                Out::Cancel { call } => {
                    if let Some(beside) = &mut sim.beside {
                        beside.cancel(*call);
                    }
                    sim.in_flight.retain(|it| it.call != *call);
                    sim.waiting.retain(|(id, _)| id != call);
                }
                Out::Tell { effect, inputs } if sim.live.vm.text(*effect) == WAKE => {
                    if let [Value::Text(name), Value::Bool(there), Value::Int(at)] = &**inputs {
                        let left = u64::try_from(at - sim.clock()).unwrap_or(0);
                        let at = there.then(|| sim.now + Duration::from_millis(left));
                        sim.jobs.wake(name, at);
                    }
                }
                _ => {}
            }
            if sim.timers.hear(&sim.live.vm, &out, sim.now) {
                continue;
            }
            match out {
                Out::Opened { .. } | Out::Closed { .. } => {
                    let clock = sim.clock();
                    sim.jobs.look(&mut sim.live, &mut sim.said, clock, sim.now);
                }
                Out::Ended { task, .. } if sim.jobs.runs == Some(task) => sim.jobs.runs = None,
                Out::Ended { task, .. } if sim.own == Some(task) => own_done = true,
                Out::Ended { task, end } => {
                    if let Some(ev) = sim.events.values_mut().find(|it| it.0 == task) {
                        ev.1 = end == End::Done;
                    }
                }
                Out::Start {
                    call,
                    effect,
                    inputs,
                } => {
                    let effect_name = sim.live.vm.text(effect).to_string();
                    match (effect_name.as_str(), &*inputs) {
                        (GAVE, _) => {
                            if !sim.live.is_blank() {
                                draw(&mut sim.live, &mut sim.said, &mut sim.window);
                                if sim.live.shows_something() {
                                    had_screen = true;
                                }
                            }
                            sim.live.answer(&mut sim.said, call, vec![]);
                            if let Some(saved) = sim.live.saved() {
                                let _ = saved.flush();
                            }
                            own_done = true;
                        }
                        (how @ ("word.done" | "word.failed"), _) => {
                            if how == "word.failed" {
                                sim.jobs.failed(sim.now);
                            }
                            sim.live.answer(&mut sim.said, call, vec![]);
                        }
                        (name, _) if name.starts_with(READS) => {
                            let reads = reads(&sim.live.host, name);
                            sim.live.answer(&mut sim.said, call, vec![reads]);
                        }
                        (LANGUAGE | "Phone.zone", _) => {
                            if let [Value::Text(pick), ..] = &*inputs
                                && !pick.is_empty()
                            {
                                sim.language.clone_from(pick);
                            }
                            let langs = if sim.language == ORIGINAL {
                                vec![]
                            } else {
                                vec![Value::Text(sim.language.clone())]
                            };
                            sim.live
                                .answer(&mut sim.said, call, vec![Value::List(langs)]);
                        }
                        ("Updates.check", _) => {
                            let nothing = vec![
                                Value::Int(0),
                                Value::Num(0.0),
                                Value::Int(0),
                                Value::Text(String::new()),
                                Value::Nil,
                            ];
                            sim.live.answer(&mut sim.said, call, nothing);
                        }
                        ("Updates.channel", _) => {
                            let joined = sim.channel.clone().map_or(Value::Nil, Value::Text);
                            sim.live.answer(&mut sim.said, call, vec![joined]);
                        }
                        ("Updates.join", [name]) => {
                            match name {
                                Value::Text(name) if drip_engine::release::is_channel(name) => {
                                    sim.channel = Some(name.clone());
                                }
                                Value::Nil => sim.channel = None,
                                _ => {}
                            }
                            sim.live.answer(&mut sim.said, call, vec![]);
                        }
                        ("Updates.group", _) => {
                            let current = sim.group.clone().map_or(Value::Nil, Value::Text);
                            sim.live.answer(&mut sim.said, call, vec![current]);
                        }
                        ("Updates.set_group", [name]) => {
                            match name {
                                Value::Text(name) => {
                                    let lowered = name.to_ascii_lowercase();
                                    if drip_engine::release::is_group(&lowered) {
                                        sim.group = Some(lowered);
                                    }
                                }
                                Value::Nil => sim.group = None,
                                _ => {}
                            }
                            sim.live.answer(&mut sim.said, call, vec![]);
                        }
                        // On a phone, if no update is ready, `no_restart` answers so the app resets its state.
                        ("Updates.restart", _) => {
                            sim.timers.after(call, 50, sim.now);
                        }
                        (name, _) if name.starts_with(SIM_MISSING) => {
                            let bare = &name[SIM_MISSING.len()..];
                            if let Some(meta) = plan.effects.get(bare)
                                && !meta.cases.is_empty()
                            {
                                // Realistic failure for an effect this test didn't mock (e.g. `.Denied` or first case).
                                let case = meta
                                    .cases
                                    .iter()
                                    .find(|(_, n, _)| n == "Denied" || n == "Offline")
                                    .unwrap_or(&meta.cases[0])
                                    .0;
                                sim.live.answer(
                                    &mut sim.said,
                                    call,
                                    vec![Value::Int(case as i64 + 1)],
                                );
                            } else {
                                // Non-fallible unmocked effect: end run cleanly without false fault.
                                stats.stopped_unanswered += 1;
                                return RunResult { fault: None, stats };
                            }
                        }
                        (name, [Value::Int(test_delay), rest @ ..])
                            if name.starts_with(ANSWERED) =>
                        {
                            let bare = &name[ANSWERED.len()..];
                            if let Some(log) = rlog.as_deref_mut()
                                && !plan.real_effects.contains(bare)
                            {
                                log.non_replayable = true;
                            }
                            let asker_task = sim.live.asker(call).map(|it| it.0);
                            let asker =
                                Asker::of(&mut sim.live, call, &plan.fetches, &mut sim.bugs);
                            let spot = plan.spot_of_places(&asker.places);

                            // Loop detection: same call with same inputs from app code (not test body).
                            if plan.has_check(FaultKind::Loop) && asker_task != sim.own {
                                let key = (bare.to_string(), inputs_key(rest));
                                let count = consecutive.entry(key).or_insert(0);
                                *count += 1;
                                if *count >= LOOP_LIMIT {
                                    let fault = make_fault(
                                        FaultKind::Loop,
                                        format!(
                                            "`{}` was asked {} times in a row with the same inputs",
                                            in_file(bare),
                                            *count
                                        ),
                                        String::new(),
                                        spot,
                                        test,
                                        test_index,
                                        seed,
                                        steps,
                                        schedule_of(&driver),
                                    );
                                    return RunResult {
                                        fault: Some(fault),
                                        stats,
                                    };
                                }
                            }

                            let choice = choose_call(
                                plan,
                                bare,
                                (*test_delay).max(0) as u64,
                                !sim.in_flight.is_empty(),
                                &mut driver,
                            );
                            if choice.delay_ms > (*test_delay).max(0) as u64 {
                                stats.late += 1;
                            }
                            let due = sim.now + Duration::from_millis(choice.delay_ms);
                            call_seq += 1;
                            if let Some(last) = steps.last_mut()
                                && !last.text.contains(" -> asks ")
                                && (last.text.starts_with("tap ")
                                    || last.text.starts_with("press long ")
                                    || last.text.starts_with("write "))
                            {
                                if let Some(tap_spot) = last.spot.take() {
                                    last.text
                                        .push_str(&format!(" ({})", plan.format_spot(tap_spot)));
                                }
                                let at_spot = spot
                                    .map(|s| format!(" ({})", plan.format_spot(s)))
                                    .unwrap_or_default();
                                last.text
                                    .push_str(&format!(" -> asks {}{at_spot}", in_file(bare)));
                            }
                            let effect_nth = {
                                let count = sim.effect_asked.entry(bare.to_string()).or_insert(0);
                                *count += 1;
                                *count
                            };
                            sim.in_flight.push(InFlight {
                                call,
                                seq: call_seq,
                                effect_nth,
                                name: bare.to_string(),
                                due,
                                outcome: choice.outcome,
                                spot,
                            });
                        }
                        ("screen.press_back", _) => {
                            draw(&mut sim.live, &mut sim.said, &mut sim.window);
                            consecutive.clear();
                            if let Some(log) = rlog.as_deref_mut() {
                                let ms = sim.now.as_millis() as u64;
                                log.events.push(ReplayEvent::Back { ms });
                            }
                            steps.push(Step {
                                text: "press Back".into(),
                                spot: None,
                            });
                            let _ = sim.live.deliver(&mut sim.said, &[8]);
                            sim.asked.insert(call, Asked::Drawn);
                            sim.timers.quiet(call, sim.now);
                        }
                        ("screen.drawn", _) => {
                            draw(&mut sim.live, &mut sim.said, &mut sim.window);
                            if sim.live.shows_something() {
                                had_screen = true;
                                if let Some(log) = rlog.as_deref_mut() {
                                    log.had_screen = true;
                                }
                            }
                            consecutive.clear();
                            steps.push(Step {
                                text: "open screen".into(),
                                spot: None,
                            });
                            sim.asked.insert(call, Asked::Drawn);
                            sim.timers.quiet(call, sim.now);
                        }
                        ("screen.resize", [Value::Int(width)]) => {
                            let width = i32::try_from(*width).unwrap_or(0).clamp(1, 10_000);
                            sim.phone = Window::sized(width);
                            let _ = sim.live.deliver(&mut sim.said, &sim.phone);
                            draw(&mut sim.live, &mut sim.said, &mut sim.window);
                            sim.asked.insert(call, Asked::Drawn);
                            sim.timers.quiet(call, sim.now);
                        }
                        ("screen.shows", [Value::Text(what)]) => {
                            draw(&mut sim.live, &mut sim.said, &mut sim.window);
                            sim.asked.insert(call, Asked::Shows(what.clone()));
                            sim.timers.quiet(call, sim.now);
                        }
                        ("screen.visible", [Value::Text(what)]) => {
                            draw(&mut sim.live, &mut sim.said, &mut sim.window);
                            sim.asked.insert(call, Asked::Visible(what.clone()));
                            sim.timers.quiet(call, sim.now);
                        }
                        (
                            does @ ("screen.press" | "screen.press_long" | "screen.write"),
                            [Value::Text(what), Value::Text(by)],
                        ) => {
                            let types = does == "screen.write";
                            let long = does == "screen.press_long";
                            draw(&mut sim.live, &mut sim.said, &mut sim.window);
                            consecutive.clear();
                            let parent = |node| sim.live.views.parent(node);
                            let events = if types {
                                sim.window.write(what, by, parent)
                            } else if long {
                                sim.window.press_long(what, by, parent).map(|ev| vec![ev])
                            } else {
                                sim.window.press(what, by, parent).map(|ev| vec![ev])
                            };
                            if let Some(events) = &events {
                                if !types && let Some(ev) = events.first() {
                                    let node = node_of_event(ev);
                                    let spot = node
                                        .and_then(|n| plan.spot_of_sites(&sim.live.views.sites(n)));
                                    let label = safe_label(plan, &sim.live, node, what);
                                    if let Some(log) = rlog.as_deref_mut()
                                        && let Some(n) = node
                                    {
                                        let way = sim.live.views.way_of(n);
                                        let ms = sim.now.as_millis() as u64;
                                        let way = way.to_string();
                                        log.events.push(match long {
                                            true => ReplayEvent::Long { ms, way },
                                            false => ReplayEvent::Tap { ms, way },
                                        });
                                    }
                                    // Only a tap comes twice by mistake.
                                    if !long {
                                        last_tap = Some((ev.clone(), label.clone(), spot));
                                    }
                                    let name = if long { "press long" } else { "tap" };
                                    steps.push(Step {
                                        text: format!("{name} {label}"),
                                        spot,
                                    });
                                } else if types {
                                    let node = sim.window.field(by, parent).or_else(|| {
                                        events.first().and_then(|ev| node_of_event(ev))
                                    });
                                    let spot = node
                                        .and_then(|n| plan.spot_of_sites(&sim.live.views.sites(n)));
                                    let shown = safe_label(plan, &sim.live, node, what);
                                    if let Some(log) = rlog.as_deref_mut()
                                        && let Some(n) = node
                                    {
                                        let way = sim.live.views.way_of(n);
                                        let hidden = is_node_private(plan, &sim.live, n)
                                            || shown == "private";
                                        log.events.push(ReplayEvent::Typed {
                                            ms: sim.now.as_millis() as u64,
                                            way: way.to_string(),
                                            text: what.clone(),
                                            hidden,
                                        });
                                    }
                                    steps.push(Step {
                                        text: format!("write {shown}"),
                                        spot,
                                    });
                                }
                                for event in events {
                                    let _ = sim.live.deliver(&mut sim.said, event);
                                }
                            }
                            // In simulation, a missing target from the test's own script is skipped (not an app fault).
                            sim.asked.insert(call, Asked::Found(true));
                            sim.timers.quiet(call, sim.now);
                        }
                        (EVENT, _) => {
                            consecutive.clear();
                            let start = sim.live.vm.name(EVENT);
                            if let Some(task) =
                                begin_event(&mut sim.live, &mut sim.said, APP, start)
                            {
                                sim.events.insert(call, (task, false));
                            }
                            sim.timers.quiet(call, sim.now);
                        }
                        ("test.wait", [Value::Text(name)]) => {
                            sim.waiting.push((call, name.clone()));
                        }
                        ("test.wake", [Value::Text(name)]) => {
                            let mut woken = Vec::new();
                            sim.waiting.retain(|(id, tag)| {
                                if tag == name {
                                    woken.push(*id);
                                    false
                                } else {
                                    true
                                }
                            });
                            for waiter in woken {
                                sim.live.answer(&mut sim.said, waiter, vec![]);
                            }
                            sim.timers.quiet(call, sim.now);
                        }
                        (name, _) if name.starts_with(HAPPEN) => {
                            consecutive.clear();
                            let event = name[HAPPEN.len()..].to_string();
                            if let Some(log) = rlog.as_deref_mut() {
                                log.events.push(ReplayEvent::Happened {
                                    ms: sim.now.as_millis() as u64,
                                    event: event.clone(),
                                    inputs: inputs.clone(),
                                });
                            }
                            let starts: Vec<u32> = sim
                                .hears
                                .iter()
                                .filter(|it| heard(it) == Some(&event))
                                .map(|it| sim.live.vm.name(it))
                                .collect();
                            sim.live.happened(&mut sim.said, &event, &starts, inputs);
                            steps.push(Step {
                                text: format!("event {}", in_file(&event)),
                                spot: None,
                            });
                            sim.timers.quiet(call, sim.now);
                        }
                        (_, _) => {
                            // Unmocked built-in/native effect that wasn't wrapped in `asked_body`.
                            stats.stopped_unanswered += 1;
                            return RunResult { fault: None, stats };
                        }
                    }
                }
                Out::Work {
                    call,
                    effect,
                    inputs,
                } => {
                    let name = sim.live.vm.text(effect);
                    let beside = sim.beside.as_mut().expect("its start is in the module");
                    beside.start(call, without_hosts(name).0, inputs);
                }
                _ => {}
            }
        }
        if !sim.said.outs.is_empty() || sim.pressure.due(&mut sim.live) {
            continue;
        }

        // 2. Finish any ready workers.
        if let Some(done) = sim.beside.as_mut().and_then(Beside::next) {
            match done.result {
                Ok(results) => sim.live.answer_packed(&mut sim.said, done.call, *results),
                Err(failure) => {
                    if let Some((task, _)) = sim.live.asker(done.call) {
                        sim.live.vm.failed_beside(task, failure);
                    }
                    sim.live.failed(&mut sim.said, done.call);
                }
            }
            dirty = true;
            continue;
        }

        // Draw screen if open and dirty so state & parts are current.
        if dirty && !sim.live.is_blank() {
            draw(&mut sim.live, &mut sim.said, &mut sim.window);
            dirty = false;
            if sim.live.shows_something() {
                had_screen = true;
                if let Some(log) = rlog.as_deref_mut() {
                    log.had_screen = true;
                }
            }
            if !sim.said.outs.is_empty() {
                continue;
            }
        }

        // Check `always` invariants at every drawn pause / settled event (never mid-event).
        if (turn > 0 || own_done || !sim.in_flight.is_empty() || had_screen)
            && let Some(fault) =
                check_invariants(plan, &mut sim, test, test_index, seed, &steps, &driver)
        {
            return RunResult {
                fault: Some(fault),
                stats,
            };
        }

        // Check blank screen (`stuck`) when not caused by root `back`.
        if plan.has_check(FaultKind::Stuck) && had_screen && sim.live.is_blank() && !left_root {
            let fault = make_fault(
                FaultKind::Stuck,
                "the screen went blank".into(),
                String::new(),
                None,
                test,
                test_index,
                seed,
                steps,
                schedule_of(&driver),
            );
            return RunResult {
                fault: Some(fault),
                stats,
            };
        }

        // 3. Maybe inject a perturbation at this turn boundary (while calls are in flight or between steps).
        turn += 1;
        let retry_after_error = own_done
            && had_screen
            && !sim.live.is_blank()
            && (stats.failed_after > 0 || stats.failed_before > 0)
            && post_done_steps < 3;
        let replay_has_more = matches!(
            &driver,
            Driver::Replay {
                schedule,
                action_at,
                ..
            } if *action_at < schedule.actions.len()
        );
        let can_inject = !own_done
            || (after_kill && post_kill_steps < 4)
            || !sim.in_flight.is_empty()
            || retry_after_error
            || replay_has_more;
        if can_inject
            && let Some(action) = next_injection(
                plan,
                &sim,
                &last_tap,
                turn,
                had_screen,
                test.setup.is_some() && plan.main_start.is_some(),
                retry_after_error,
                &mut driver,
            )
        {
            if after_kill {
                post_kill_steps += 1;
            }
            if own_done {
                post_done_steps += 1;
            }
            if let Injected::Kill {
                clear_cache,
                lose_unsynced,
            } = action
            {
                if let (Some(setup), Some(main_start)) = (&test.setup, &plan.main_start) {
                    match kill_and_restart(
                        plan,
                        sim,
                        &files,
                        setup,
                        main_start,
                        clear_cache,
                        lose_unsynced,
                        &mut stats,
                        &mut steps,
                        &mut consecutive,
                        &mut had_screen,
                        &mut left_root,
                        &mut own_done,
                        &mut after_kill,
                        &mut post_kill_steps,
                        &mut last_sync,
                        rlog.as_deref_mut(),
                    ) {
                        Ok(next) => {
                            sim = next;
                            dirty = true;
                            continue;
                        }
                        Err(saved_err) => {
                            if plan.has_check(FaultKind::Saved) {
                                let fault = make_fault(
                                    FaultKind::Saved,
                                    saved_err,
                                    String::new(),
                                    None,
                                    test,
                                    test_index,
                                    seed,
                                    steps,
                                    schedule_of(&driver),
                                );
                                return RunResult {
                                    fault: Some(fault),
                                    stats,
                                };
                            }
                            return RunResult { fault: None, stats };
                        }
                    }
                }
            } else if apply_injection(
                plan,
                &mut sim,
                &action,
                &last_tap,
                &mut stats,
                &mut steps,
                &mut consecutive,
                &mut clock_offset,
                &mut last_sync,
                rlog.as_deref_mut(),
            )
            .unwrap_or(false)
            {
                dirty = true;
                continue;
            }
        } else if retry_after_error {
            post_done_steps += 1;
        }

        // 4. Advance time to next due in-flight call, timer, job, or source tick.
        let next_call = sim.in_flight.iter().map(|it| it.due).min();
        let next_timer = sim.timers.next();

        // Stop cleanly once the test (and any post-kill exploration) and all in-flight calls are done,
        // so repeating `on every` timers don't spin forever.
        if own_done
            && sim.in_flight.is_empty()
            && sim.jobs.runs.is_none()
            && sim.beside.as_ref().is_none_or(Beside::is_empty)
            && (!after_kill || post_kill_steps >= 2)
            && (!retry_after_error || post_done_steps >= 2)
        {
            // If probing an overlay in a replay probe, apply the probe now and report whether it escaped.
            if let Some(probe) = probe {
                let escaped = run_overlay_probe(&mut sim, probe);
                if !escaped {
                    let fault = make_fault(
                        FaultKind::Stuck,
                        "overlay stayed open".into(),
                        String::new(),
                        None,
                        test,
                        test_index,
                        seed,
                        steps,
                        schedule_of(&driver),
                    );
                    return RunResult {
                        fault: Some(fault),
                        stats,
                    };
                }
                stats.finished += 1;
                return RunResult { fault: None, stats };
            }
            // Check whether a settled `above` overlay is genuinely trapped.
            if plan.has_check(FaultKind::Stuck)
                && !matches!(
                    driver,
                    Driver::Replay {
                        probe_overlay: true,
                        ..
                    }
                )
                && let Some((overlay_sites, tap_count)) = active_overlay(&sim.live, &sim.window)
            {
                let sched = schedule_of(&driver);
                if verify_overlay_stuck(plan, test_index, seed, &sched, tap_count) {
                    let spot = plan.spot_of_sites(&overlay_sites);
                    let fault = make_fault(
                        FaultKind::Stuck,
                        "an overlay stayed open after trying Back and every control on it".into(),
                        String::new(),
                        spot,
                        test,
                        test_index,
                        seed,
                        steps,
                        sched,
                    );
                    return RunResult {
                        fault: Some(fault),
                        stats,
                    };
                }
            }
            stats.finished += 1;
            return RunResult { fault: None, stats };
        }

        let next_event = [next_call, next_timer].into_iter().flatten().min();
        let Some(next) = next_event else {
            // Nothing in timers or in-flight calls. Check for a real `hang` (deadlocked task).
            if plan.has_check(FaultKind::Hang)
                && !own_done
                && sim.live.tasks().next().is_some()
                && active_overlay(&sim.live, &sim.window).is_none()
            {
                let why = if sim.live.untils().is_empty() {
                    "a task stayed waiting with nothing left to wake it"
                } else {
                    "a `wait(until: ..)` waits for something that nothing left can bring"
                };
                let fault = make_fault(
                    FaultKind::Hang,
                    why.into(),
                    String::new(),
                    None,
                    test,
                    test_index,
                    seed,
                    steps,
                    schedule_of(&driver),
                );
                return RunResult {
                    fault: Some(fault),
                    stats,
                };
            }
            stats.finished += 1;
            return RunResult { fault: None, stats };
        };

        let due_job = sim.jobs.next(sim.now, next.max(sim.now));
        let next = due_job.unwrap_or(next);

        let clock = sim.clock();
        let tick = sim
            .live
            .next_tick()
            .filter(|&at| at > clock)
            .map(|at| sim.now + Duration::from_millis((at - clock) as u64));

        pauses += 1;
        if pauses > MAX_PAUSES {
            if plan.has_check(FaultKind::Hang) {
                let fault = make_fault(
                    FaultKind::Hang,
                    format!("hit the pause limit ({MAX_PAUSES}) without settling"),
                    String::new(),
                    None,
                    test,
                    test_index,
                    seed,
                    steps,
                    schedule_of(&driver),
                );
                return RunResult {
                    fault: Some(fault),
                    stats,
                };
            }
            return RunResult { fault: None, stats };
        }

        if let Some(tick) = tick.filter(|&at| at <= next) {
            let delta = tick.saturating_sub(sim.now);
            if !delta.is_zero() {
                consecutive.clear();
            }
            sim.now = tick;
            maybe_sync_saved(&mut sim.live, sim.now, &mut last_sync);
            let clock = sim.clock();
            sim.live.tick(&mut sim.said, clock);
            dirty = true;
            continue;
        }

        sim.now = next.max(sim.now);
        maybe_sync_saved(&mut sim.live, sim.now, &mut last_sync);
        let clock = sim.clock();
        sim.live.tick(&mut sim.said, clock);

        // Deliver any due job.
        if due_job.is_some() {
            consecutive.clear();
            if let Some((scope, start)) = sim.jobs.take(sim.clock(), sim.now) {
                sim.jobs.runs = begin_event(&mut sim.live, &mut sim.said, scope, start);
            }
            dirty = true;
            continue;
        }

        // Deliver any due in-flight effect call first (so reordered replies arrive at their scheduled time).
        if let Some(pos) = sim
            .in_flight
            .iter()
            .enumerate()
            .filter(|(_, it)| it.due <= sim.now)
            .min_by_key(|(_, it)| (it.due, it.seq))
            .map(|(i, _)| i)
        {
            let ready = sim.in_flight.remove(pos);
            // Reordering happened if an earlier call is still open and waiting.
            if sim.in_flight.iter().any(|other| other.seq < ready.seq) {
                stats.reordered += 1;
            }
            let cmd = match &ready.outcome {
                CallOutcome::Answer => {
                    steps.push(Step {
                        text: format!("{} #{} answers", in_file(&ready.name), ready.seq),
                        spot: ready.spot,
                    });
                    0i64
                }
                CallOutcome::FailBefore { case, name } => {
                    stats.failed_before += 1;
                    steps.push(Step {
                        text: format!("{} #{} fails with .{name}", in_file(&ready.name), ready.seq),
                        spot: ready.spot,
                    });
                    *case as i64 + 1
                }
                CallOutcome::FailAfter { case, name } => {
                    stats.failed_after += 1;
                    steps.push(Step {
                        text: format!(
                            "{} #{} ran, then failed with .{name} (answer lost)",
                            in_file(&ready.name),
                            ready.seq
                        ),
                        spot: ready.spot,
                    });
                    -(*case as i64 + 1)
                }
            };
            if rlog.is_some() {
                sim.pending_nth
                    .entry(ready.name.clone())
                    .or_default()
                    .push_back(ready.effect_nth);
            }
            sim.live
                .answer(&mut sim.said, ready.call, vec![Value::Int(cmd)]);
            dirty = true;
            continue;
        }

        // Otherwise fire the next due timer (app `wait`/`every`/`Clock.move` or test quiet step).
        if let Some(call) = sim.timers.over(sim.now) {
            if sim.asked.contains_key(&call) {
                if dirty {
                    draw(&mut sim.live, &mut sim.said, &mut sim.window);
                    dirty = false;
                }
                if !sim.said.outs.is_empty() {
                    sim.timers.quiet(call, sim.now);
                    continue;
                }
            } else if !sim.events.contains_key(&call) {
                // App timer (`wait`, `every`, `Clock.move`, `Updates.restart`) fired.
                consecutive.clear();
            }
            let results = match (sim.events.remove(&call), sim.asked.remove(&call)) {
                (Some((_, done)), _) => vec![Value::Bool(done)],
                (_, Some(Asked::Shows(what))) => vec![Value::Bool(sim.window.shows(&what))],
                (_, Some(Asked::Visible(what))) => vec![Value::Bool(sim.window.visible(&what))],
                (_, Some(Asked::Found(good))) => vec![Value::Bool(good)],
                _ => vec![],
            };
            sim.live.answer(&mut sim.said, call, results);
            dirty = true;
        }
    }
}

struct SimState {
    pressure: Pressure,
    live: Live<Vm>,
    said: Said,
    timers: Timers,
    window: Window,
    jobs: Jobs,
    beside: Option<Beside>,
    own: Option<u64>,
    events: HashMap<u64, (u64, bool)>,
    asked: HashMap<u64, Asked>,
    waiting: Vec<(u64, String)>,
    in_flight: Vec<InFlight>,
    effect_asked: HashMap<String, usize>,
    pending_nth: HashMap<String, VecDeque<usize>>,
    bugs: Vec<(u64, Failure)>,
    now: Duration,
    clock_offset: i64,
    phone: Vec<u8>,
    language: String,
    hears: Vec<String>,
    hears_language: Vec<u32>,
    hears_active: Vec<u32>,
    hears_background: Vec<u32>,
    channel: Option<String>,
    group: Option<String>,
    seed: u64,
}

impl SimState {
    #[allow(clippy::too_many_arguments)]
    fn new(
        plan: &Plan,
        saved: Saved,
        now: Duration,
        clock_offset: i64,
        channel: Option<String>,
        group: Option<String>,
        start_name: &str,
        seed: u64,
    ) -> Self {
        let mut said = Said::default();
        let hears = plan.hears.clone();
        let beside = plan.worker_module.clone().map(Beside::new);
        let clock = clock_offset + now.as_millis() as i64;
        let mut live = Live::with_host(
            Vm::empty(LIMITS.for_app(plan.module.settings)),
            plan.module.clone(),
            Some(saved),
            Host::new(clock, seed),
            &mut said,
        );
        live.set_backoff_seed(seed);
        let start = live.vm.name(start_name);
        let hears_language: Vec<u32> = hears
            .iter()
            .filter(|it| {
                it.starts_with(drip_code::needs::LANGUAGE_ON) && it.ends_with(" App.active(nil)")
            })
            .map(|it| live.vm.name(it))
            .collect();
        let hears_active: Vec<u32> = plan
            .active_names
            .iter()
            .map(|it| live.vm.name(it))
            .collect();
        let hears_background: Vec<u32> = plan.bg_names.iter().map(|it| live.vm.name(it)).collect();
        let phone = Window::begins();
        let mut jobs = Jobs::default();
        let own = if !said.outs.iter().any(is_bad_saved) {
            live.tick(&mut said, clock);
            let _ = live.deliver(&mut said, &phone);
            jobs.look(&mut live, &mut said, clock, now);
            begin_event(&mut live, &mut said, APP, start)
        } else {
            None
        };
        SimState {
            pressure: Pressure::new(plan.module.settings),
            live,
            said,
            timers: Timers::default(),
            window: Window::default(),
            jobs,
            beside,
            own,
            events: HashMap::new(),
            asked: HashMap::new(),
            waiting: Vec::new(),
            in_flight: vec![],
            effect_asked: HashMap::new(),
            pending_nth: HashMap::new(),
            bugs: vec![],
            now,
            clock_offset,
            phone,
            language: ORIGINAL.to_string(),
            hears,
            hears_language,
            hears_active,
            hears_background,
            channel,
            group,
            seed,
        }
    }

    fn clock(&self) -> i64 {
        self.clock_offset + self.now.as_millis() as i64
    }
}

fn is_bad_saved(out: &Out) -> bool {
    matches!(
        out,
        Out::BadFirst | Out::BadTurn { .. } | Out::NoFit { .. } | Out::NotSaved(_)
    )
}

enum OutCheck {
    Ok,
    Fault(Box<Fault>),
    /// A bug directly in the test script's own happy-path code (such as `Notices.there()[0]` after an injected failure).
    TestScriptMismatch,
}

#[allow(clippy::too_many_arguments)]
fn check_engine_outs(
    plan: &Plan,
    sim: &mut SimState,
    outs: &[Out],
    test: &TestMeta,
    test_index: usize,
    seed: u64,
    steps: &[Step],
    driver: &Driver,
    after_kill: bool,
) -> OutCheck {
    for out in outs {
        match out {
            Out::NoFit { state, .. } if plan.has_check(FaultKind::Saved) => {
                let name = in_file(sim.live.vm.text(*state)).to_string();
                return OutCheck::Fault(Box::new(make_fault(
                    FaultKind::Saved,
                    format!("saved `{name}` could not be read after restart"),
                    String::new(),
                    None,
                    test,
                    test_index,
                    seed,
                    steps.to_vec(),
                    schedule_of(driver),
                )));
            }
            Out::NotSaved(err) if after_kill && plan.has_check(FaultKind::Saved) => {
                return OutCheck::Fault(Box::new(make_fault(
                    FaultKind::Saved,
                    format!("saved values failed after restart: {err}"),
                    String::new(),
                    None,
                    test,
                    test_index,
                    seed,
                    steps.to_vec(),
                    schedule_of(driver),
                )));
            }
            Out::BadFirst | Out::BadTurn { .. } | Out::Ended { end: End::Bug, .. } => {
                sim.bugs.extend(sim.live.vm.failures());
                let failure = sim.bugs.drain(..).next();
                if let Some((_, f)) = &failure
                    && f.places
                        .first()
                        .is_some_and(|p| plan.test_funcs.contains(&p.func))
                {
                    return OutCheck::TestScriptMismatch;
                }
                let is_saved = matches!(out, Out::BadFirst | Out::BadTurn { .. }) && after_kill;
                let kind = if is_saved {
                    FaultKind::Saved
                } else {
                    FaultKind::Bug
                };
                if !plan.has_check(kind) {
                    continue;
                }
                let (title, spot) = match failure {
                    Some((_, f)) => {
                        let places: Vec<(usize, usize)> =
                            f.places.iter().map(|p| (p.func, p.at)).collect();
                        let spot = plan.spot_of_places(&places);
                        let shown = plan.lines.show(f.bug, &places);
                        let headline = shown.lines().next().unwrap_or("a bug").trim().to_string();
                        (headline, spot)
                    }
                    None => ("a bug ended the event".into(), None),
                };
                return OutCheck::Fault(Box::new(make_fault(
                    kind,
                    title,
                    String::new(),
                    spot,
                    test,
                    test_index,
                    seed,
                    steps.to_vec(),
                    schedule_of(driver),
                )));
            }
            _ => {}
        }
    }
    OutCheck::Ok
}

fn choose_call(
    plan: &Plan,
    bare_name: &str,
    test_delay: u64,
    has_other_open: bool,
    driver: &mut Driver,
) -> CallChoice {
    match driver {
        Driver::Replay {
            schedule, call_at, ..
        } => {
            let choice = schedule.calls.get(*call_at).cloned().unwrap_or(CallChoice {
                delay_ms: test_delay,
                outcome: CallOutcome::Answer,
            });
            *call_at += 1;
            choice
        }
        Driver::Random {
            rng,
            recorded,
            profile,
            ..
        } => {
            let mut delay_ms = test_delay;
            let slow_chance = match profile {
                Profile::Race => 85,
                Profile::Outage => 30,
                _ => 55,
            };
            if plan.has_fault(Perturb::Slow) && rng.percent(slow_chance) {
                delay_ms = match rng.below(4) {
                    0 => rng.range(50, 400),
                    1 => rng.range(400, 2_000),
                    2 => rng.range(2_000, 8_000),
                    _ => rng.range(8_000, 30_000),
                };
            }
            // When another call is open and `order` is enabled, occasionally make this one finish faster.
            let order_chance = if *profile == Profile::Race { 70 } else { 45 };
            if has_other_open && plan.has_fault(Perturb::Order) && rng.percent(order_chance) {
                delay_ms = rng.range(10, 150);
            }
            let fail_chance = match profile {
                Profile::Outage => 95,
                Profile::Race => 45,
                _ => 25,
            };
            let outcome = if plan.has_fault(Perturb::Fail)
                && let Some(meta) = plan.effects.get(bare_name)
                && !meta.cases.is_empty()
                && rng.percent(fail_chance)
            {
                let (case, ref name, may_effect) = meta.cases[rng.below(meta.cases.len())];
                let lost_chance = if *profile == Profile::Race { 65 } else { 40 };
                if may_effect && rng.percent(lost_chance) {
                    CallOutcome::FailAfter {
                        case,
                        name: name.clone(),
                    }
                } else {
                    CallOutcome::FailBefore {
                        case,
                        name: name.clone(),
                    }
                }
            } else {
                CallOutcome::Answer
            };
            let choice = CallChoice { delay_ms, outcome };
            recorded.calls.push(choice.clone());
            choice
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn next_injection(
    plan: &Plan,
    sim: &SimState,
    last_tap: &Option<(Vec<u8>, String, Option<Spot>)>,
    turn: usize,
    had_screen: bool,
    can_kill: bool,
    retry_after_error: bool,
    driver: &mut Driver,
) -> Option<Injected> {
    match driver {
        Driver::Replay {
            schedule,
            action_at,
            ..
        } => {
            if let Some((at, action)) = schedule.actions.get(*action_at)
                && *at == turn
            {
                *action_at += 1;
                return Some(action.clone());
            }
            None
        }
        Driver::Random {
            rng,
            recorded,
            injected_count,
            killed,
            profile,
        } => {
            if *injected_count >= plan.max_steps {
                return None;
            }
            let chance = if retry_after_error {
                85
            } else {
                match profile {
                    Profile::Outage => 5,
                    Profile::Race => {
                        if !sim.in_flight.is_empty() {
                            40
                        } else {
                            15
                        }
                    }
                    Profile::Lifecycle => 30,
                    Profile::Mixed => {
                        if !sim.in_flight.is_empty() {
                            25
                        } else {
                            18
                        }
                    }
                }
            };
            if !rng.percent(chance) {
                return None;
            }
            if retry_after_error
                && plan.has_fault(Perturb::Tap)
                && had_screen
                && !tappable_controls(&sim.window).is_empty()
                && rng.percent(80)
            {
                let picked = Injected::TapVisible {
                    index: rng.below(64),
                };
                *injected_count += 1;
                recorded.actions.push((turn, picked.clone()));
                return Some(picked);
            }
            let mut choices: Vec<Injected> = vec![];
            if plan.has_fault(Perturb::Tap) {
                if !sim.in_flight.is_empty() && last_tap.is_some() {
                    choices.push(Injected::DoubleTap);
                    choices.push(Injected::DoubleTap);
                }
                if had_screen && !tappable_controls(&sim.window).is_empty() {
                    choices.push(Injected::TapVisible {
                        index: rng.below(64),
                    });
                }
            }
            if plan.has_fault(Perturb::Back) && had_screen {
                choices.push(Injected::Back);
            }
            if plan.has_fault(Perturb::Away) && had_screen {
                choices.push(Injected::Away {
                    wait_ms: if rng.percent(50) {
                        rng.range(500, 30_000)
                    } else {
                        0
                    },
                    online: rng.percent(50),
                    renderer: rng.percent(35),
                });
            }
            if plan.has_fault(Perturb::Kill) && can_kill && !*killed && turn >= 2 {
                choices.push(Injected::Kill {
                    clear_cache: rng.percent(40),
                    lose_unsynced: rng.percent(40),
                });
            }
            if plan.has_fault(Perturb::Clock) {
                let delta_ms = match rng.below(5) {
                    0 => 60_000,         // +1m
                    1 => 15 * 60_000,    // +15m
                    2 => 6 * 3_600_000,  // +6h
                    3 => 2 * 86_400_000, // +2d
                    _ => -3_600_000,     // -1h (NTP/DST)
                };
                choices.push(Injected::ClockJump { delta_ms });
            }
            if plan.has_fault(Perturb::Phone) && had_screen {
                let size = SIZES[rng.below(SIZES.len())];
                let letters = LETTERS[rng.below(LETTERS.len())];
                let dark = rng.percent(50);
                let rtl = rng.percent(25);
                let lang_count = plan.languages.len().max(1);
                let language = rng.below(lang_count);
                choices.push(Injected::PhoneChange {
                    dark,
                    width: size[0],
                    height: size[1],
                    letters,
                    rtl,
                    language,
                });
            }
            if !plan.plugin_events.is_empty() {
                let index = rng.below(plan.plugin_events.len());
                choices.push(Injected::PluginEvent { index });
            }
            if choices.is_empty() {
                return None;
            }
            let picked = choices.swap_remove(rng.below(choices.len()));
            if matches!(picked, Injected::Kill { .. }) {
                *killed = true;
            }
            *injected_count += 1;
            recorded.actions.push((turn, picked.clone()));
            Some(picked)
        }
    }
}

fn sync_saved(live: &mut Live<Vm>) {
    if let Some(saved) = live.saved() {
        saved.let_go();
        let _ = saved.flush();
        saved.hold();
    }
}

fn maybe_sync_saved(live: &mut Live<Vm>, now: Duration, last_sync: &mut Duration) {
    if now.saturating_sub(*last_sync) >= SYNC_AFTER {
        sync_saved(live);
        *last_sync = now;
    }
}

#[allow(clippy::too_many_arguments)]
fn kill_and_restart(
    plan: &Plan,
    mut sim: SimState,
    files: &Pretend,
    setup: &str,
    main_start: &str,
    clear_cache: bool,
    lose_unsynced: bool,
    stats: &mut Stats,
    steps: &mut Vec<Step>,
    consecutive: &mut HashMap<(String, String), usize>,
    had_screen: &mut bool,
    left_root: &mut bool,
    own_done: &mut bool,
    after_kill: &mut bool,
    post_kill_steps: &mut usize,
    last_sync: &mut Duration,
    rlog: Option<&mut ReplayLog>,
) -> Result<SimState, String> {
    stats.kills += 1;
    consecutive.clear();
    if !lose_unsynced && let Some(saved) = sim.live.saved() {
        saved.let_go();
        let _ = saved.flush();
    }
    let now = sim.now;
    let channel = sim.channel.clone();
    let group = sim.group.clone();
    let offset = sim.clock_offset;
    let seed = sim.seed;
    // Drop old VM and its `Saved` writer completely before reopening `Saved`.
    // When `lose_unsynced` is true, held (unsynced) writes are discarded on drop.
    drop(sim);
    if clear_cache {
        files.world().clear_cache();
    }
    files.world().restart();
    let mut reopened = Saved::in_memory(files, ToyVault::new(1))
        .map_err(|err| format!("saved values could not be opened after restart: {err}"))?;
    reopened.hold();
    if rlog.is_some() {
        reopened.reads = Some(Reads::default());
    }
    if let Some(log) = rlog {
        log.reset_after_kill(offset);
        log.events.push(ReplayEvent::Window {
            ms: now.as_millis() as u64,
            width: 400,
            height: 800,
            letters: 1.0,
            dark: false,
            rtl: false,
        });
    }
    // Run `sim_setup` to re-register the test's `answer(..)` handlers, then start `main`.
    let mut next = SimState::new(plan, reopened, now, offset, channel, group, setup, seed);
    // Settle `sim_setup` synchronously (it has no effects other than `GAVE`).
    settle_setup(&mut next);
    let main = next.live.vm.name(main_start);
    next.own = begin_event(&mut next.live, &mut next.said, APP, main);
    *had_screen = false;
    *left_root = false;
    *own_done = false;
    *after_kill = true;
    *post_kill_steps = 0;
    *last_sync = now;
    let note = match (clear_cache, lose_unsynced) {
        (true, true) => " (cache and unsynced writes lost)",
        (true, false) => " (cache cleared)",
        (false, true) => " (unsynced writes lost)",
        (false, false) => "",
    };
    steps.push(Step {
        text: format!("kill app{note} and restart"),
        spot: None,
    });
    Ok(next)
}

#[allow(clippy::too_many_arguments)]
fn apply_injection(
    plan: &Plan,
    sim: &mut SimState,
    action: &Injected,
    last_tap: &Option<(Vec<u8>, String, Option<Spot>)>,
    stats: &mut Stats,
    steps: &mut Vec<Step>,
    consecutive: &mut HashMap<(String, String), usize>,
    clock_offset: &mut i64,
    last_sync: &mut Duration,
    mut rlog: Option<&mut ReplayLog>,
) -> Result<bool, String> {
    match action {
        Injected::DoubleTap => {
            let Some((ev, label, spot)) = last_tap else {
                return Ok(false);
            };
            let Some(node) = node_of_event(ev) else {
                return Ok(false);
            };
            // Only re-tap if the exact node is still visible, enabled, and not covered by an overlay.
            if !tappable_controls(&sim.window).contains(&node) {
                return Ok(false);
            }
            consecutive.clear();
            stats.taps += 1;
            if let Some(log) = rlog.as_deref_mut() {
                let way = sim.live.views.way_of(node);
                log.events.push(ReplayEvent::Tap {
                    ms: sim.now.as_millis() as u64,
                    way: way.to_string(),
                });
            }
            let open_note = sim
                .in_flight
                .last()
                .map(|c| format!(" before {} #{} answers", in_file(&c.name), c.seq))
                .unwrap_or_default();
            steps.push(Step {
                text: format!("tap {label} again{open_note}"),
                spot: *spot,
            });
            let _ = sim.live.deliver(&mut sim.said, ev);
            Ok(true)
        }
        Injected::TapVisible { index } => {
            let controls = tappable_controls(&sim.window);
            if controls.is_empty() {
                return Ok(false);
            }
            let node = controls[*index % controls.len()];
            let Some(ev) = tap_event(&sim.window, node) else {
                return Ok(false);
            };
            consecutive.clear();
            stats.taps += 1;
            if let Some(log) = rlog.as_deref_mut() {
                let way = sim.live.views.way_of(node);
                log.events.push(ReplayEvent::Tap {
                    ms: sim.now.as_millis() as u64,
                    way: way.to_string(),
                });
            }
            let spot = plan.spot_of_sites(&sim.live.views.sites(node));
            let label = control_label(plan, &sim.live, &sim.window, node);
            steps.push(Step {
                text: format!("tap {label}"),
                spot,
            });
            let _ = sim.live.deliver(&mut sim.said, &ev);
            Ok(true)
        }
        Injected::Back => {
            consecutive.clear();
            stats.backs += 1;
            if let Some(log) = rlog.as_deref_mut() {
                log.events.push(ReplayEvent::Back {
                    ms: sim.now.as_millis() as u64,
                });
            }
            steps.push(Step {
                text: "press Back".into(),
                spot: None,
            });
            let _ = sim.live.deliver(&mut sim.said, &[8]);
            Ok(true)
        }
        Injected::Away {
            wait_ms,
            online,
            renderer,
        } => {
            stats.away += 1;
            if let Some(log) = rlog.as_deref_mut() {
                log.events.push(ReplayEvent::Background {
                    ms: sim.now.as_millis() as u64,
                });
            }
            sim.live.away(&mut sim.said, true);
            (sim.live).happened(
                &mut sim.said,
                "App.background",
                &sim.hears_background,
                vec![],
            );
            sync_saved(&mut sim.live);
            *last_sync = sim.now;
            if *wait_ms > 0 {
                sim.now += Duration::from_millis(*wait_ms);
                let clock = sim.clock();
                sim.live.tick(&mut sim.said, clock);
            }
            if *online {
                if let Some(log) = rlog.as_deref_mut() {
                    log.events.push(ReplayEvent::Online {
                        ms: sim.now.as_millis() as u64,
                    });
                }
                sim.live.online(&mut sim.said);
            }
            if *renderer {
                if let Some(log) = rlog.as_deref_mut() {
                    log.events.push(ReplayEvent::Renderer {
                        ms: sim.now.as_millis() as u64,
                    });
                }
                sim.live.begin_again();
                sim.window = Window::default();
            }
            sim.live.away(&mut sim.said, false);
            (sim.live).happened(&mut sim.said, "App.active", &sim.hears_active, vec![]);
            if let Some(log) = rlog.as_deref_mut() {
                log.events.push(ReplayEvent::Active {
                    ms: sim.now.as_millis() as u64,
                });
            }
            if *renderer {
                let _ = sim.live.deliver(&mut sim.said, &sim.phone);
            }
            steps.push(Step {
                text: format!(
                    "leave app and return{}{}",
                    if *online { " (online)" } else { "" },
                    if *renderer { " (new screen)" } else { "" }
                ),
                spot: None,
            });
            Ok(true)
        }
        Injected::Kill { .. } => Ok(false),
        Injected::ClockJump { delta_ms } => {
            consecutive.clear();
            stats.clock += 1;
            *clock_offset += *delta_ms;
            sim.clock_offset = *clock_offset;
            if let Some(log) = rlog.as_deref_mut() {
                log.events.push(ReplayEvent::Clock {
                    clock: *clock_offset,
                });
            }
            let clock = sim.clock();
            sim.live.tick(&mut sim.said, clock);
            let dir = if *delta_ms >= 0 { "+" } else { "-" };
            steps.push(Step {
                text: format!(
                    "clock jumps {dir}{}",
                    drip_compiler::duration(delta_ms.abs())
                ),
                spot: None,
            });
            Ok(true)
        }
        Injected::PhoneChange {
            dark,
            width,
            height,
            letters,
            rtl,
            language,
        } => {
            stats.phone += 1;
            if let Some(log) = rlog {
                log.events.push(ReplayEvent::Window {
                    ms: sim.now.as_millis() as u64,
                    width: *width,
                    height: *height,
                    letters: *letters,
                    dark: *dark,
                    rtl: *rtl,
                });
            }
            let mut bytes = Window::event(*dark, false);
            bytes[1..5].copy_from_slice(&width.to_le_bytes());
            bytes[5..9].copy_from_slice(&height.to_le_bytes());
            bytes[13..17].copy_from_slice(&letters.to_bits().to_le_bytes());
            bytes[39] = u8::from(*rtl);
            sim.phone = bytes;
            let _ = sim.live.deliver(&mut sim.said, &sim.phone);
            if let Some(lang) = plan.languages.get(*language)
                && !sim.hears_language.is_empty()
            {
                sim.language.clone_from(lang);
                let before = sim.said.outs.len();
                sim.live
                    .happened(&mut sim.said, "App.active", &sim.hears_language, vec![]);
                let asks = sim.said.outs[before..].iter().position(|out| {
                    matches!(out, Out::Start { effect, .. } if sim.live.vm.text(*effect) == LANGUAGE)
                });
                if let Some(at) = asks
                    && let Out::Start { call, .. } = sim.said.outs.remove(before + at)
                {
                    let val = Value::List(vec![Value::Text(lang.clone())]);
                    sim.live.answer(&mut sim.said, call, vec![val]);
                }
            }
            steps.push(Step {
                text: format!(
                    "change phone ({width}x{height}{}{})",
                    if *dark { ", dark" } else { "" },
                    if *rtl { ", rtl" } else { "" }
                ),
                spot: None,
            });
            Ok(true)
        }
        Injected::PluginEvent { index } => {
            if plan.plugin_events.is_empty() {
                return Ok(false);
            }
            let (event, inputs) = &plan.plugin_events[*index % plan.plugin_events.len()];
            consecutive.clear();
            stats.events += 1;
            if let Some(log) = rlog {
                log.events.push(ReplayEvent::Happened {
                    ms: sim.now.as_millis() as u64,
                    event: event.clone(),
                    inputs: inputs.clone(),
                });
            }
            let starts: Vec<u32> = sim
                .hears
                .iter()
                .filter(|it| heard(it) == Some(event.as_str()))
                .map(|it| sim.live.vm.name(it))
                .collect();
            sim.live
                .happened(&mut sim.said, event, &starts, inputs.clone());
            steps.push(Step {
                text: format!("event {}", in_file(event)),
                spot: None,
            });
            Ok(true)
        }
    }
}

/// Settles a pure `sim_setup` start until it calls `GAVE`, leaving `Hidden::Answer` populated.
fn settle_setup(sim: &mut SimState) {
    for _ in 0..32 {
        let outs = std::mem::take(&mut sim.said.outs);
        let mut saw_gave = false;
        let mut keep = vec![];
        for out in outs {
            match out {
                Out::Start { call, effect, .. } if sim.live.vm.text(effect) == GAVE => {
                    sim.live.answer(&mut sim.said, call, vec![]);
                    saw_gave = true;
                }
                other => keep.push(other),
            }
        }
        sim.said.outs.extend(keep);
        if saw_gave {
            break;
        }
    }
}

/// These are local operations. They cannot be delayed or failed by a simulated network.
fn setting(out: &Out, pressure: &mut Pressure, live: &mut Live<Vm>, said: &mut Said) -> bool {
    match out {
        Out::Tell { effect, inputs } => {
            let name = match live.vm.text(*effect).strip_prefix(TELL) {
                Some("Memory.limit") => "Memory.limit",
                Some("Memory.warn_at") => "Memory.warn_at",
                _ => return false,
            };
            pressure.change(live, name, inputs, |_| {})
        }
        Out::Start {
            call,
            effect,
            inputs,
        } => {
            let value = match live.vm.text(*effect) {
                "Memory.used" => Value::Int(live.vm.used() as i64),
                name @ ("Bounds.number" | "Bounds.string") => {
                    pressure.bound(name, inputs, live.settings, |_| {})
                }
                _ => return false,
            };
            live.answer(said, *call, vec![value]);
            true
        }
        _ => false,
    }
}

/// Runs an `earlier { }` prefix cleanly on `Pretend` disk before the main simulation starts.
fn run_clean_prefix(
    plan: &Plan,
    start_name: &str,
    saved: Saved,
    now: &mut Duration,
    clock_offset: i64,
    channel: &mut Option<String>,
    group: &mut Option<String>,
) -> bool {
    let mut said = Said::default();
    let module = &plan.module;
    let mut pressure = Pressure::new(module.settings);
    let mut live = Live::with_host(
        Vm::empty(LIMITS.for_app(module.settings)),
        module.clone(),
        Some(saved),
        Host::new(clock_offset + now.as_millis() as i64, 0),
        &mut said,
    );
    let mut timers = Timers::default();
    let mut window = Window::default();
    let mut asked: HashMap<u64, Asked> = HashMap::new();
    let mut events: HashMap<u64, (u64, bool)> = HashMap::new();
    let mut answers: BTreeSet<u64> = BTreeSet::new();
    let start = live.vm.name(start_name);
    live.tick(&mut said, clock_offset + now.as_millis() as i64);
    let _ = live.deliver(&mut said, &Window::begins());
    let _ = begin_event(&mut live, &mut said, APP, start);
    for _ in 0..MAX_PAUSES {
        settle_pressure(&mut pressure, &mut live, &mut said, &plan.hears, |_| {});
        let outs = std::mem::take(&mut said.outs);
        for out in outs {
            if matches!(
                out,
                Out::Ended { end: End::Bug, .. } | Out::BadFirst | Out::BadTurn { .. }
            ) {
                return false;
            }
            if setting(&out, &mut pressure, &mut live, &mut said)
                || timers.hear(&live.vm, &out, *now)
            {
                continue;
            }
            match out {
                Out::Ended { task, end } => {
                    if let Some(ev) = events.values_mut().find(|it| it.0 == task) {
                        ev.1 = end == End::Done;
                    }
                }
                Out::Start {
                    call,
                    effect,
                    inputs,
                } => match (live.vm.text(effect), &*inputs) {
                    (GAVE, _) => {
                        if !live.is_blank() {
                            draw(&mut live, &mut said, &mut window);
                        }
                        live.answer(&mut said, call, vec![]);
                        if let Some(saved) = live.saved() {
                            let _ = saved.flush();
                        }
                        return true;
                    }
                    (name, _) if name.starts_with(READS) => {
                        let reads = reads(&live.host, name);
                        live.answer(&mut said, call, vec![reads]);
                    }
                    (LANGUAGE | "Phone.zone", _) => {
                        live.answer(&mut said, call, vec![Value::List(vec![])]);
                    }
                    ("Updates.channel", _) => {
                        let joined = channel.clone().map_or(Value::Nil, Value::Text);
                        live.answer(&mut said, call, vec![joined]);
                    }
                    ("Updates.join", [name]) => {
                        match name {
                            Value::Text(name) if drip_engine::release::is_channel(name) => {
                                *channel = Some(name.clone());
                            }
                            Value::Nil => *channel = None,
                            _ => {}
                        }
                        live.answer(&mut said, call, vec![]);
                    }
                    ("Updates.group", _) => {
                        let current = group.clone().map_or(Value::Nil, Value::Text);
                        live.answer(&mut said, call, vec![current]);
                    }
                    ("Updates.set_group", [name]) => {
                        match name {
                            Value::Text(name) => {
                                let lowered = name.to_ascii_lowercase();
                                if drip_engine::release::is_group(&lowered) {
                                    *group = Some(lowered);
                                }
                            }
                            Value::Nil => *group = None,
                            _ => {}
                        }
                        live.answer(&mut said, call, vec![]);
                    }
                    (name, [Value::Int(delay), ..]) if name.starts_with(ANSWERED) => {
                        timers.after(call, *delay, *now);
                        answers.insert(call);
                    }
                    ("screen.press_back", _) => {
                        draw(&mut live, &mut said, &mut window);
                        let _ = live.deliver(&mut said, &[8]);
                        asked.insert(call, Asked::Drawn);
                        timers.quiet(call, *now);
                    }
                    ("screen.drawn", _) => {
                        draw(&mut live, &mut said, &mut window);
                        asked.insert(call, Asked::Drawn);
                        timers.quiet(call, *now);
                    }
                    ("screen.shows", [Value::Text(what)]) => {
                        draw(&mut live, &mut said, &mut window);
                        asked.insert(call, Asked::Shows(what.clone()));
                        timers.quiet(call, *now);
                    }
                    ("screen.visible", [Value::Text(what)]) => {
                        draw(&mut live, &mut said, &mut window);
                        asked.insert(call, Asked::Visible(what.clone()));
                        timers.quiet(call, *now);
                    }
                    (
                        does @ ("screen.press" | "screen.press_long" | "screen.write"),
                        [Value::Text(what), Value::Text(by)],
                    ) => {
                        let types = does == "screen.write";
                        let long = does == "screen.press_long";
                        draw(&mut live, &mut said, &mut window);
                        let parent = |n| live.views.parent(n);
                        let evs = if types {
                            window.write(what, by, parent)
                        } else if long {
                            window.press_long(what, by, parent).map(|e| vec![e])
                        } else {
                            window.press(what, by, parent).map(|e| vec![e])
                        };
                        for ev in evs.iter().flatten() {
                            let _ = live.deliver(&mut said, ev);
                        }
                        asked.insert(call, Asked::Found(evs.is_some()));
                        timers.quiet(call, *now);
                    }
                    (EVENT, _) => {
                        let s = live.vm.name(EVENT);
                        if let Some(task) = begin_event(&mut live, &mut said, APP, s) {
                            events.insert(call, (task, false));
                        }
                        timers.quiet(call, *now);
                    }
                    _ => return false,
                },
                _ => {}
            }
        }
        if !said.outs.is_empty() || pressure.due(&mut live) {
            continue;
        }
        let Some(next) = timers.next() else {
            return true;
        };
        *now = next.max(*now);
        live.tick(&mut said, clock_offset + now.as_millis() as i64);
        if let Some(call) = timers.over(*now) {
            let results = if answers.remove(&call) {
                vec![Value::Int(0)]
            } else {
                match (events.remove(&call), asked.remove(&call)) {
                    (Some((_, done)), _) => vec![Value::Bool(done)],
                    (_, Some(Asked::Shows(w))) => vec![Value::Bool(window.shows(&w))],
                    (_, Some(Asked::Visible(w))) => vec![Value::Bool(window.visible(&w))],
                    (_, Some(Asked::Found(g))) => vec![Value::Bool(g)],
                    _ => vec![],
                }
            };
            live.answer(&mut said, call, results);
        }
    }
    false
}

/// Visible, enabled, on-screen tappable controls. When an `above` overlay is open, only controls inside it.
fn tappable_controls(window: &Window) -> Vec<Id> {
    let parts = window.parts();
    let overlay_start = parts
        .iter()
        .rposition(|p| !p.away && p.kind == "over the screen");
    let slice = match overlay_start {
        Some(at) => {
            let depth = parts[at].depth;
            let end = parts[at + 1..]
                .iter()
                .position(|p| p.depth <= depth)
                .map_or(parts.len(), |n| at + 1 + n);
            &parts[at..end]
        }
        None => &parts[..],
    };
    let mut out = vec![];
    for p in slice {
        if p.away || p.place[2] <= 0 || p.place[3] <= 0 {
            continue;
        }
        if p.states.iter().any(|s| s == "disabled") {
            continue;
        }
        if window
            .screen
            .nodes
            .get(&p.node)
            .is_some_and(|n| n.hears & hears::TAP != 0)
            && !out.contains(&p.node)
        {
            out.push(p.node);
        }
    }
    out
}

/// If a visible `above` overlay is open, returns its `sites` and how many tappable controls it holds.
fn active_overlay(live: &Live<Vm>, window: &Window) -> Option<(Vec<i64>, usize)> {
    let parts = window.parts();
    let at = parts
        .iter()
        .rposition(|p| !p.away && p.kind == "over the screen")?;
    let sites = live.views.sites(parts[at].node);
    let taps = tappable_controls(window).len();
    Some((sites, taps))
}

/// Verifies an `above` overlay is truly trapped by trying `Back` and every tappable control on it from that exact state.
fn verify_overlay_stuck(
    plan: &Plan,
    test_index: usize,
    seed: u64,
    schedule: &Schedule,
    tap_count: usize,
) -> bool {
    let back_res = run_with_probe(
        plan,
        test_index,
        seed,
        Some(schedule),
        Some(OverlayProbe::Back),
        None,
    );
    if back_res.fault.is_none() {
        return false;
    }
    for i in 0..tap_count {
        let tap_res = run_with_probe(
            plan,
            test_index,
            seed,
            Some(schedule),
            Some(OverlayProbe::Tap(i)),
            None,
        );
        if tap_res.fault.is_none() {
            return false;
        }
    }
    true
}

/// Applies one probe action to an open overlay and returns `true` if the overlay closed or work started.
fn run_overlay_probe(sim: &mut SimState, probe: OverlayProbe) -> bool {
    let before_overlay = active_overlay(&sim.live, &sim.window).map(|it| it.0);
    match probe {
        OverlayProbe::Back => {
            let _ = sim.live.deliver(&mut sim.said, &[8]);
        }
        OverlayProbe::Tap(index) => {
            let controls = tappable_controls(&sim.window);
            let Some(&node) = controls.get(index) else {
                return false;
            };
            let Some(ev) = tap_event(&sim.window, node) else {
                return false;
            };
            let _ = sim.live.deliver(&mut sim.said, &ev);
        }
    }
    // Check if any effect, timer, or screen close was triggered.
    let started_work = sim
        .said
        .outs
        .iter()
        .any(|o| matches!(o, Out::Start { .. } | Out::Leave));
    if !sim.live.is_blank() {
        draw(&mut sim.live, &mut sim.said, &mut sim.window);
    }
    let after_overlay = active_overlay(&sim.live, &sim.window).map(|it| it.0);
    started_work || sim.live.is_blank() || after_overlay != before_overlay
}

fn tap_event(window: &Window, node: Id) -> Option<Vec<u8>> {
    let [_, _, w, h] = window.screen.nodes.get(&node)?.place;
    let mut bytes = vec![1];
    bytes.extend(node.to_le_bytes());
    bytes.extend((w as f32 / 2.0).to_le_bytes());
    bytes.extend((h as f32 / 2.0).to_le_bytes());
    Some(bytes)
}

fn node_of_event(bytes: &[u8]) -> Option<Id> {
    Some(Id::from_le_bytes(bytes.get(1..5)?.try_into().ok()?))
}

fn is_node_private(plan: &Plan, live: &Live<Vm>, node: Id) -> bool {
    if live.views.way_of(node).is_private() {
        return true;
    }
    if live
        .views
        .sites(node)
        .iter()
        .any(|site| plan.drawn.get(site).is_some_and(|(_, p)| *p))
    {
        return true;
    }
    matches!(
        live.views.size_and_content(node),
        Some((_, Some(drip_engine::layout::Content::Input(it))))
            if it.is_hidden() || it.value.starts_with(VEIL)
    )
}

fn safe_label(plan: &Plan, live: &Live<Vm>, node: Option<Id>, text: &str) -> String {
    if text.starts_with(VEIL) || node.is_some_and(|n| is_node_private(plan, live, n)) {
        return "private".into();
    }
    drip_compiler::quoted(text)
}

fn control_label(plan: &Plan, live: &Live<Vm>, window: &Window, node: Id) -> String {
    if is_node_private(plan, live, node) {
        return "private".into();
    }
    if let Some((_, text)) = window.texts_in(node).into_iter().next() {
        if text.starts_with(VEIL) {
            return "private".into();
        }
        return drip_compiler::quoted(&text);
    }
    let label = window
        .screen
        .nodes
        .get(&node)
        .map(|n| n.says.label.as_str())
        .unwrap_or("");
    if !label.is_empty() && !label.starts_with(VEIL) {
        return drip_compiler::quoted(label);
    }
    "control".into()
}

fn inputs_key(inputs: &[Value]) -> String {
    let mut out = String::new();
    for (i, v) in inputs.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        format_key(v, &mut out, 0);
    }
    out
}

fn format_key(value: &Value, out: &mut String, depth: usize) {
    if depth > 8 {
        out.push_str("..");
        return;
    }
    match value {
        Value::Nil => out.push_str("nil"),
        Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Value::Int(n) => out.push_str(&n.to_string()),
        Value::Num(n) => out.push_str(&n.to_bits().to_string()),
        Value::Text(s) => {
            if s.starts_with(VEIL) {
                out.push_str("private");
            } else {
                out.push_str(&drip_compiler::quoted(s));
            }
        }
        Value::List(items) => {
            out.push('[');
            for (i, it) in items.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                format_key(it, out, depth + 1);
            }
            out.push(']');
        }
        Value::Map(entries) => {
            out.push('{');
            for (i, (k, v)) in entries.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                format_key(k, out, depth + 1);
                out.push(':');
                format_key(v, out, depth + 1);
            }
            out.push('}');
        }
        Value::Record(fields) => {
            out.push('(');
            for (i, f) in fields.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                format_key(f, out, depth + 1);
            }
            out.push(')');
        }
        _ => out.push('_'),
    }
}

fn begin_event(live: &mut Live<Vm>, said: &mut Said, scope: u64, start: u32) -> Option<u64> {
    let before = said.outs.len();
    live.event(said, scope, start, vec![]);
    match said.outs.get(before) {
        Some(Out::Began { task, .. }) => Some(*task),
        _ => None,
    }
}

fn draw(live: &mut Live<Vm>, said: &mut Said, window: &mut Window) {
    if let Ok(bytes) = live.present(said, &mut Letters) {
        let _ = window.apply(&bytes);
        live.reuse(bytes);
    }
}

fn schedule_of(driver: &Driver) -> Schedule {
    match driver {
        Driver::Random { recorded, .. } => recorded.clone(),
        Driver::Replay { schedule, .. } => (*schedule).clone(),
    }
}

#[allow(clippy::too_many_arguments)]
fn check_invariants(
    plan: &Plan,
    sim: &mut SimState,
    test: &TestMeta,
    test_index: usize,
    seed: u64,
    steps: &[Step],
    driver: &Driver,
) -> Option<Fault> {
    if !plan.has_check(FaultKind::Always) || plan.invariants.is_empty() {
        return None;
    }
    for inv in &plan.invariants {
        let start = sim.live.vm.name(&inv.start);
        let mut inv_said = Said::default();
        begin_event(&mut sim.live, &mut inv_said, APP, start);
        for _ in 0..64 {
            let outs = std::mem::take(&mut inv_said.outs);
            if outs.is_empty() {
                break;
            }
            for out in outs {
                match out {
                    Out::Ended { end: End::Bug, .. } => {
                        sim.bugs.extend(sim.live.vm.failures());
                        let failure = sim.bugs.drain(..).next();
                        let (title, spot) = match failure {
                            Some((_, f)) => {
                                let places: Vec<(usize, usize)> =
                                    f.places.iter().map(|p| (p.func, p.at)).collect();
                                let spot = plan.spot_of_places(&places);
                                let shown = plan.lines.show(f.bug, &places);
                                let headline =
                                    shown.lines().next().unwrap_or("a bug").trim().to_string();
                                (headline, spot)
                            }
                            None => ("a bug in an `always` block".into(), Some(inv.spot)),
                        };
                        return Some(make_fault(
                            FaultKind::Bug,
                            title,
                            String::new(),
                            spot,
                            test,
                            test_index,
                            seed,
                            steps.to_vec(),
                            schedule_of(driver),
                        ));
                    }
                    Out::Start {
                        call,
                        effect,
                        inputs,
                    } => match (sim.live.vm.text(effect), &*inputs) {
                        ("screen.shows", [Value::Text(what)]) => {
                            let found = sim.window.shows(what);
                            sim.live
                                .answer(&mut inv_said, call, vec![Value::Bool(found)]);
                        }
                        ("screen.visible", [Value::Text(what)]) => {
                            let found = sim.window.visible(what);
                            sim.live
                                .answer(&mut inv_said, call, vec![Value::Bool(found)]);
                        }
                        (GAVE, _) => {
                            let failed = !matches!(inputs.as_slice(), [] | [Value::Nil]);
                            sim.live.answer(&mut inv_said, call, vec![]);
                            if failed {
                                let mut fault = make_fault(
                                    FaultKind::Always,
                                    drip_compiler::quoted(&inv.name),
                                    String::new(),
                                    Some(inv.spot),
                                    test,
                                    test_index,
                                    seed,
                                    steps.to_vec(),
                                    schedule_of(driver),
                                );
                                fault.report = Some((inv.id, inputs));
                                return Some(fault);
                            }
                        }
                        _ => {}
                    },
                    _ => {}
                }
            }
        }
    }
    None
}

fn drain_saved_reads(live: &mut Live<Vm>, log: &mut ReplayLog) {
    let Some(reads) = live.saved().and_then(|s| s.reads.as_mut()) else {
        return;
    };
    let items = std::mem::take(&mut reads.read);
    for (first, kept) in items {
        let Some((state, _)) = live.vm.state_of(first) else {
            continue;
        };
        if state.name.contains(' ') {
            continue;
        }
        log.saved.push((state.name.clone(), kept));
    }
}

#[allow(clippy::too_many_arguments)]
fn make_fault(
    kind: FaultKind,
    title: String,
    detail: String,
    spot: Option<Spot>,
    test: &TestMeta,
    test_index: usize,
    seed: u64,
    steps: Vec<Step>,
    schedule: Schedule,
) -> Fault {
    Fault {
        kind,
        title,
        detail,
        spot,
        test_name: test.name.clone(),
        test_index,
        seed,
        steps,
        schedule,
        report: None,
        replay_path: None,
        other_ways: 0,
    }
}
