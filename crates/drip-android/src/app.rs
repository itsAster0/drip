//! An app that runs: the engine with a script in it, the clock, and the effects that need no plugin.

pub mod jobs;

use self::jobs::Jobs;
use crate::engine::Phone;
use crate::replay::{Recorder, Replays, Which};
#[cfg(any(test, feature = "edits"))]
use crate::slow::SlowWatch;
use crate::values::{News, Say};
use drip_code::border::{APP, Interpreter, Value};
use drip_code::can::Can;
use drip_code::host::{Host, Rolled};
#[cfg(any(test, feature = "edits"))]
use drip_code::needs::WORKER;
use drip_code::needs::{ANSWER, HAPPEN, TELL, allow, for_plugin, heard, without_hosts};
use drip_code::pack::Packed;
use drip_code::{Bug, Checked, Refused, Type};
use drip_engine::layout::Mistake;
use drip_engine::live::{End, Live, Out, Outside, Views};
use drip_engine::saved::{Reads, Saved};
use drip_engine::timers::{Spans, Timers};
use drip_plugin::Plugins;
use drip_vm::workers::{self, Call, Done, Line, Workers};
use drip_vm::{Failure, Limits, Vm};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::hash::{BuildHasher, RandomState};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// A script that never ends stops here, after about a second on a phone.
pub const LIMITS: Limits = Limits {
    steps: 100_000_000,
    depth: 1_000,
    copies: 100_000_000,
    bytes: 128 << 20,
    event: 1 << 20,
};

/// How much cleanup is done before the next look at the queue. It takes at most about a millisecond.
const CLEAN: usize = 1_000;

/// The event with the size of the window. Before it, nothing can be drawn.
const WINDOW: u8 = 9;

/// What time it is.
#[derive(Clone, Copy)]
pub struct Now {
    /// Milliseconds since 1970, for the script and for how old something is. The user can change it.
    pub clock: i64,
    /// Since some moment before, for `wait` and `every`. It never goes back.
    pub run: Duration,
}

/// So many lines of `log` and `span` are kept until the event is over. A loop that says one each time would fill the memory.
const MOST_LINES: usize = 1_000;

/// What `Log` and `Bugs` of the language are called in a module.
const SAID: &str = "Log.said";
const TOOK: &str = "Log.took";
const FOUND: &str = "Bugs.found";

/// The app says whether it wants to have written down what the user does.
const RECORD: &str = "Replay.record";
/// An app that asks for this has a recording in memory from the start on.
pub const LATELY: &str = "Replay.lately";

enum Heard {
    Out(Out),
    /// A `span` and its time.
    Took(String, Duration),
}

#[derive(Default)]
struct Said {
    all: Vec<Heard>,
    spans: Spans<Instant>,
    /// How many of them are lines, and how many more there would be.
    lines: usize,
    left_out: usize,
}

impl Said {
    fn line(&mut self, line: Heard) {
        if self.lines < MOST_LINES {
            self.lines += 1;
            self.all.push(line);
        } else {
            self.left_out += 1;
        }
    }

    fn take(&mut self) -> Vec<Heard> {
        self.lines = 0;
        std::mem::take(&mut self.all)
    }
}

impl Outside for Said {
    fn say(&mut self, out: Out) {
        match out {
            Out::Log { .. } => self.line(Heard::Out(out)),
            Out::SpanBegan { task, name } => self.spans.began(task, name, Instant::now()),
            Out::SpanEnded { task } => {
                if let Some((name, began)) = self.spans.ended(task) {
                    self.line(Heard::Took(name, began.elapsed()));
                }
            }
            _ => {
                if let Out::Ended { task, .. } = out {
                    self.spans.gone(task);
                }
                self.all.push(Heard::Out(out));
            }
        }
    }
}

/// No app data. A start contributes one sample even if there were several warnings.
#[derive(Default, Debug)]
pub struct Usage {
    pub lowered: bool,
    pub warned: bool,
    pub hard: Option<drip_vm::Place>,
    /// 0 below 32 MB, then 1 below 64, 2 below 96, 3 below 128, 4 otherwise.
    pub band: u8,
}

impl Usage {
    /// Bits 0–2 hold the peak band. Hard failures already travel as bugs with their place.
    pub fn flags(&self) -> u8 {
        self.band | (u8::from(self.warned) << 3) | (u8::from(self.lowered) << 4)
    }
}

/// How many pictures of a `still` are drawn before the next look at the queue.
const MOST_STILLS: usize = 4;

pub struct App {
    lowered: bool,
    hard: Option<drip_vm::Place>,
    live: Live<Vm>,
    pressure: crate::pressure::Pressure,
    said: Said,
    timers: Timers,
    now: Now,
    /// The calls that a plugin has to answer.
    calls: Vec<u64>,
    plugins: Option<Rust>,
    hears: Hears<u32>,
    visible: bool,
    /// Events currently reported as `listening(..., true)` to plugins.
    listening: BTreeSet<String>,
    has_window: bool,
    /// The last bug.
    bug: Option<String>,
    /// The bug that ended `main`.
    main_bug: Option<String>,
    /// A bug in drawing before anything was shown.
    view_bug: Option<String>,
    /// Whether this run has drawn anything to a window yet.
    ever_shown: bool,
    /// Each bug that was told already. So one in every frame isn't told each time, and one in the answer itself can't go round in a circle.
    told: BTreeSet<String>,
    /// What runs, such as `3-1f0c`, as `drip release` calls the file with its lines. Empty for an app without releases.
    release: String,
    jobs: Jobs,
    replays: Replays,
    /// Nothing in a replay, which does the work itself, and in `main`, which runs before they are there.
    workers: Option<Workers>,
    /// The modules of the versions that have a `worker fn`.
    works: Vec<(u64, Arc<Checked>)>,
    /// The calls that a worker has to do, until the app hears of them. Nothing in one says that `workers` have it.
    asked: BTreeMap<u64, Option<Call>>,
    /// There may be something to clean up.
    untidy: bool,
    /// The user left the last screen.
    pub done: bool,
    /// The calls of `Updates.restart()` that wait. One counts also when it's cancelled, as when a loading screen took the place of the one that asked.
    restarts: Vec<u64>,
    /// Who waits for what was written down.
    readers: Vec<(u64, Which)>,
    /// Whether the module calls `Updates.ready()` anywhere.
    uses_updates_ready: bool,
    /// Whether the script has called `Updates.ready()` in this run.
    updates_ready: bool,
    /// Clamped `ready_wait` from the first `Updates.setup(..)` call, if any.
    ready_wait: Option<Duration>,
    #[cfg(any(test, feature = "edits"))]
    slow: SlowWatch,
}

/// What a module hears from outside. Its starts are names, and numbers once the engine has the module.
struct Hears<Start> {
    /// Each `on App.active` and `on App.background`.
    active: Vec<Start>,
    language: Vec<Start>,
    background: Vec<Start>,
    /// Each `on` for an effect, by the effect's event.
    events: HashMap<String, Vec<Start>>,
    /// The answer in Drip to `Bugs`. Without one, a plugin may have native code for it.
    bugs: Option<Start>,
    /// What a call gets that its `needs` don't allow.
    denied: HashMap<String, Vec<Value>>,
}

impl Hears<String> {
    fn new(module: &Checked) -> Self {
        let named = |part: &str| {
            let starts = module.starts.iter().map(|it| &it.name);
            starts.filter(|it| it.contains(part)).cloned().collect()
        };
        let mut events: HashMap<String, Vec<String>> = HashMap::new();
        for start in &module.starts {
            if let Some(event) = heard(&start.name) {
                let all = events.entry(event.into()).or_default();
                all.push(start.name.clone());
            }
        }
        let effects = module.effects.iter();
        let effects = effects.filter(|it| !without_hosts(&it.name).1.is_empty());
        let denied = effects.filter_map(|it| Some((it.name.clone(), denied(module, &it.results)?)));
        let bugs = format!("{ANSWER}{FOUND}");
        let answers = module.starts.iter().any(|it| it.name == bugs);
        let active: Vec<String> = named(" App.active(");
        let (language, active) = active
            .into_iter()
            .partition(|name| name.starts_with(drip_code::needs::LANGUAGE_ON));
        Hears {
            language,
            active,
            background: named(" App.background("),
            events,
            bugs: answers.then_some(bugs),
            denied: denied.collect(),
        }
    }

    fn numbers(self, vm: &mut Vm) -> Hears<u32> {
        let mut all = |names: Vec<String>| names.iter().map(|it| vm.name(it)).collect();
        Hears {
            active: all(self.active),
            language: all(self.language),
            background: all(self.background),
            events: (self.events.into_iter())
                .map(|(event, it)| (event, all(it)))
                .collect(),
            bugs: self.bugs.map(|it| vm.name(&it)),
            denied: self.denied,
        }
    }
}

/// The plugins in Rust, and what they are called through.
pub struct Rust {
    pub inbox: Arc<crate::engine::Inbox>,
    pub app: drip_plugin::App,
    pub plugins: Box<dyn Plugins>,
}

/// The results of a `T!` that says `.Denied`, for effects that ask the web. Nothing for any other.
fn denied(module: &Checked, results: &[u16]) -> Option<Vec<Value>> {
    let zero = |ty: &u16| match module.types[usize::from(*ty)] {
        Type::Int => Value::Int(0),
        Type::Num => Value::Num(0.0),
        Type::Bool => Value::Bool(false),
        Type::Text => Value::Text(String::new()),
        Type::List(_) => Value::List(Vec::new()),
        Type::Map(..) => Value::Map(Vec::new()),
        _ => Value::Nil,
    };
    let mut all: Vec<Value> = results.iter().map(zero).collect();
    let is_error = matches!(
        all[..],
        [
            Value::Bool(_),
            Value::Int(_),
            Value::Nil,
            Value::Text(_),
            ..
        ]
    );
    is_error.then(|| {
        all[0] = Value::Bool(true);
        all[1] = Value::Int(drip_plugin::Error::Denied.case());
        all
    })
}

pub fn load(module: &[u8]) -> Result<Checked, String> {
    let refused = |it: Refused| format!("the module is refused: {}", it.why);
    let checked = drip_code::check(drip_code::decode(module).map_err(refused)?).map_err(refused)?;
    Can::lacks(Can::all(), &checked)?;
    Ok(checked)
}

impl App {
    /// Starts it at `main`, which is the first start of a module.
    pub fn new(
        module: Checked,
        saved: Option<Saved>,
        now: Now,
        plugins: Option<Rust>,
        release: String,
        replays: Replays,
        phone: &mut dyn Phone,
    ) -> Self {
        Self::with_lines(module, saved, now, plugins, release, replays, None, phone)
    }

    /// The same. While developing, `lines` tells the places in its files.
    #[allow(clippy::too_many_arguments)]
    pub fn with_lines(
        module: Checked,
        mut saved: Option<Saved>,
        now: Now,
        plugins: Option<Rust>,
        release: String,
        mut replays: Replays,
        lines: Option<&[u8]>,
        phone: &mut dyn Phone,
    ) -> Self {
        #[cfg(not(any(test, feature = "edits")))]
        let _ = lines;
        let asked = module.settings.memory;
        let module = module.for_phone(phone.memory_cap());
        let pressure = crate::pressure::Pressure::new(module.settings);
        let lowered = asked != module.settings.memory;
        if lowered {
            let notice = format!("Memory lowered to {} KB", pressure.hard / 1024);
            phone.say(&Say::Tell {
                effect: SAID,
                inputs: &[Value::Text(notice)],
            });
        }
        let recorder = replays.recorder.as_mut();
        let random = recorder.as_ref().map(|it| it.random);
        let now = recorder.map_or(now, |it| it.moment(now));
        if let (Some(_), Some(saved)) = (random, &mut saved) {
            saved.reads.get_or_insert_with(Reads::default);
        }
        let hears = Hears::new(&module);
        let uses_updates_ready = module
            .effects
            .iter()
            .any(|it| without_hosts(&it.name).0 == "Updates.ready");
        let main = module.starts.first().map(|it| it.name.clone());
        let works = workers::module(&module).map(|it| (0, it));
        let mut said = Said::default();
        #[cfg(any(test, feature = "edits"))]
        let mut slow = SlowWatch::new(release.is_empty(), lines);
        #[cfg_attr(not(any(test, feature = "edits")), allow(unused_mut))]
        let mut vm = Vm::empty(LIMITS.for_app(module.settings));
        #[cfg(any(test, feature = "edits"))]
        slow.begin_startup(&mut vm);
        let is_kept = replays.recorder.as_ref().is_some_and(Recorder::is_replay);
        let random = random.unwrap_or_else(|| RandomState::new().hash_one(now.clock));
        let mut host = Host::new(now.clock, random);
        // A test that `drip replay` writes needs the numbers.
        if is_kept {
            host.keep();
        }
        let mut live = Live::with_host(vm, module, saved, host, &mut said);
        live.set_backoff_seed(random);
        #[cfg(any(test, feature = "edits"))]
        {
            live.views.warn_shared = true;
            live.views.warn_scroll = true;
            live.views.warn_shaders = true;
        }
        live.tick(&mut said, now.clock);
        let hears = hears.numbers(&mut live.vm);
        let main = main.map(|main| live.vm.name(&main));
        let mut app = App {
            pressure,
            lowered,
            hard: None,
            plugins,
            hears,
            visible: false,
            listening: BTreeSet::new(),
            live,
            said,
            timers: Timers::default(),
            now,
            calls: Vec::new(),
            has_window: false,
            bug: None,
            main_bug: None,
            view_bug: None,
            ever_shown: false,
            told: BTreeSet::new(),
            release,
            jobs: Jobs::default(),
            replays,
            workers: None,
            works: works.into_iter().collect(),
            asked: BTreeMap::new(),
            untidy: true,
            done: false,
            restarts: Vec::new(),
            readers: Vec::new(),
            uses_updates_ready,
            updates_ready: false,
            ready_wait: None,
            #[cfg(any(test, feature = "edits"))]
            slow,
        };
        app.settle(phone);
        app.language(phone);
        if let Some(main) = main {
            let main = app.begins(APP, main);
            app.jobs.main = main;
            app.settle(phone);
        }
        #[cfg(any(test, feature = "edits"))]
        app.slow.finish_startup(&mut app.live, phone);
        app.note(None);
        app.give_replays(phone);
        app
    }

    /// Whether the module calls `Updates.ready()`.
    pub fn uses_updates_ready(&self) -> bool {
        self.uses_updates_ready
    }

    /// Whether the script has called `Updates.ready()` in this run.
    pub fn updates_ready(&self) -> bool {
        self.updates_ready
    }

    /// The `ready_wait` duration from the first `Updates.setup(..)` call, clamped to 1..=30 seconds.
    pub fn ready_wait(&self) -> Option<Duration> {
        self.ready_wait
    }

    /// Sets declared pixel dimensions for the running release's over-the-air pictures before drawing.
    pub fn set_air_sizes(&mut self, sizes: BTreeMap<String, [i32; 2]>) {
        self.live.views.air_sizes = sizes;
    }

    /// The last script bug in this run, if any.
    pub fn bug(&self) -> Option<&str> {
        self.bug.as_deref()
    }

    /// Whether the script asked for the ready release.
    pub fn wants_restart(&self) -> bool {
        !self.restarts.is_empty()
    }

    /// There is none, or it can't start now. So the script goes on, and an app with a loading screen can take it away.
    pub fn no_restart(&mut self, phone: &mut dyn Phone) {
        for call in std::mem::take(&mut self.restarts) {
            let results = Vec::new();
            self.hear(News::Answer { call, results }, phone);
        }
    }

    /// Nothing waits for an answer from outside or for a worker, and no job runs. So a start anew cuts nothing off.
    pub fn is_idle(&self) -> bool {
        self.calls.is_empty() && self.asked.is_empty() && !self.has_jobs()
    }

    /// The end of a recording, because the next release begins its own.
    pub fn record_restart(&mut self) {
        if let Some(recorder) = &mut self.replays.recorder {
            recorder.restart();
        }
    }

    /// The user has left, and the engine may go on for its jobs.
    pub fn leaves(&mut self, phone: &mut dyn Phone) {
        self.visible = false;
        self.has_window = false;
        self.live.hide_all(&mut self.said);
        self.settle(phone);
        self.reconcile_listening(phone);
    }

    /// The engine is ending, so any active event listeners are told to stop.
    pub fn stop_listening(&mut self, phone: &mut dyn Phone) {
        self.visible = false;
        self.reconcile_listening(phone);
    }

    /// Reconciles active event listeners (top-level `on` + mounted view `on`, gated on visibility).
    fn reconcile_listening(&mut self, phone: &mut dyn Phone) {
        if self.listening.is_empty()
            && (!self.visible
                || (self.hears.events.is_empty()
                    && self.live.views.sent_events().is_empty()
                    && self.live.views.followed().next().is_none()))
        {
            return;
        }
        // Built-in language events (`App.active`, `Updates.changed`, etc.) have one dot; plugin events have two (`file.Effect.event`).
        let is_plugin = |event: &str| event.bytes().filter(|&b| b == b'.').count() >= 2;
        let has = |event: &str| {
            self.visible
                && is_plugin(event)
                && (self.hears.events.contains_key(event)
                    || self.live.views.sent_events().contains_key(event)
                    || self.live.views.is_followed(event))
        };
        let mut stop = Vec::new();
        for event in &self.listening {
            if !has(event) {
                stop.push(event.clone());
            }
        }
        let mut start = Vec::new();
        if self.visible {
            for event in self.hears.events.keys() {
                if is_plugin(event) && !self.listening.contains(event) {
                    start.push(event.clone());
                }
            }
            for event in self.live.views.sent_events().keys() {
                if is_plugin(event)
                    && !self.listening.contains(event)
                    && !self.hears.events.contains_key(event)
                {
                    start.push(event.clone());
                }
            }
            for event in self.live.views.followed() {
                if is_plugin(event) && !self.listening.contains(event) {
                    start.push(event.to_string());
                }
            }
            start.sort();
            start.dedup();
        }
        for event in stop {
            self.listening.remove(&event);
            self.tell_listening(&event, false, phone);
        }
        for event in start {
            self.listening.insert(event.clone());
            self.tell_listening(&event, true, phone);
        }
    }

    fn tell_listening(&mut self, event: &str, yes: bool, phone: &mut dyn Phone) {
        let own = self.plugins.as_mut();
        if !own.is_some_and(|it| it.plugins.listening(event, yes)) {
            phone.say(&Say::Listening { event, yes });
        }
    }

    /// Writes down what happened, and what the app did after it. Nothing when nobody wants that.
    pub fn note(&mut self, line: Option<String>) {
        if let Some(recorder) = &mut self.replays.recorder {
            recorder.heard(&mut self.live, line);
        }
    }

    /// Only now, because what happens at the moment is written down after the app is done with it. For a report of a bug, that is the step that
    /// counts. Who asks again at once gets it in the next round, so the app can't hang here.
    fn give_replays(&mut self, phone: &mut dyn Phone) {
        if self.readers.is_empty() {
            return;
        }
        self.untidy = true;
        for (call, which) in std::mem::take(&mut self.readers) {
            let text = self.replays.text(which).map_or(Value::Nil, Value::Text);
            self.live.answer(&mut self.said, call, vec![text]);
            self.settle(phone);
        }
        if let Some(recorder) = &mut self.replays.recorder {
            recorder.heard(&mut self.live, None);
        }
    }

    /// Comes before everything else that happens then. What is due by now happens here.
    pub fn at(&mut self, now: Now, phone: &mut dyn Phone) {
        self.now = now;
        let mut line = None;
        if let Some(recorder) = &mut self.replays.recorder {
            self.now = recorder.moment(now);
            let is_due = self.rests(self.now) == Some(Duration::ZERO);
            line = is_due.then(|| "wake".to_string());
        }
        let now = self.now;
        #[cfg(any(test, feature = "edits"))]
        let due = self.timers.next().is_some_and(|at| at <= now.run)
            || self.live.next_tick().is_some_and(|at| at <= now.clock);
        #[cfg(any(test, feature = "edits"))]
        let seg = due.then(|| self.slow.begin_segment(&mut self.live));
        self.live.tick(&mut self.said, now.clock);
        self.settle(phone);
        while let Some(call) = self.timers.over(now.run) {
            self.untidy = true;
            self.live.answer(&mut self.said, call, Vec::new());
            self.settle(phone);
        }
        #[cfg(any(test, feature = "edits"))]
        if let Some((cpu, gc)) = seg {
            self.slow
                .end_segment(&self.live.vm, "a timer".into(), false, cpu, gc);
        }
        self.note(line);
        self.give_replays(phone);
    }

    /// How long nothing is due by itself. `None` is for ever.
    pub fn rests(&self, now: Now) -> Option<Duration> {
        if self.live.views.has_stills() || !self.readers.is_empty() {
            return Some(Duration::ZERO);
        }
        let tick = self.live.next_tick().map(|at| {
            let left = at.saturating_sub(now.clock).max(0);
            Duration::from_millis(left as u64)
        });
        let timer = self.timers.next().map(|at| at.saturating_sub(now.run));
        let job = self.jobs.ends().map(|at| at.saturating_sub(now.run));
        tick.into_iter().chain(timer).chain(job).min()
    }

    /// Draws the pictures that scripts asked for with `still`, with a screen or without. Not too many at once, so that the screen doesn't wait long.
    pub fn draw_stills(&mut self, phone: &mut dyn Phone) {
        for _ in 0..MOST_STILLS {
            if !self.live.draw_still(&mut self.said, phone.paper()) {
                break;
            }
            self.untidy = true;
            self.settle(phone);
        }
    }

    /// An event from the renderer.
    pub fn deliver(&mut self, bytes: &[u8], phone: &mut dyn Phone) -> Result<(), Mistake> {
        self.untidy = true;
        #[cfg(any(test, feature = "edits"))]
        let desc =
            SlowWatch::describe_event(&self.live.views, &self.live.vm, self.has_window, bytes);
        #[cfg(any(test, feature = "edits"))]
        let (cpu, gc) = self.slow.begin_segment(&mut self.live);
        let recorder = self.replays.recorder.as_mut();
        let line = recorder.and_then(|it| it.event(&mut self.live, bytes));
        self.live.deliver(&mut self.said, bytes)?;
        self.has_window |= bytes.first() == Some(&WINDOW);
        self.settle(phone);
        #[cfg(any(test, feature = "edits"))]
        self.slow.end_segment(&self.live.vm, desc, false, cpu, gc);
        if let Some(recorder) = &mut self.replays.recorder {
            recorder.ended(&mut self.live, line);
        }
        self.give_replays(phone);
        Ok(())
    }

    /// Refresh before main (even without a screen) and before the app's active handlers.
    fn language(&mut self, phone: &mut dyn Phone) {
        if self.hears.language.is_empty() {
            return;
        }
        let before = self.calls.len();
        for &start in &self.hears.language {
            self.live.on(&mut self.said, APP, start, vec![]);
        }
        self.settle(phone);
        for call in self.calls.iter().skip(before).copied().collect::<Vec<_>>() {
            let recorder = self.replays.recorder.as_mut();
            let answer = match &self.plugins {
                Some(rust) => rust.inbox.answer(call),
                None => recorder.and_then(|it| it.immediate_answer(call)),
            };
            let Some(answer) = answer else { continue };
            if let Some(recorder) = &mut self.replays.recorder {
                recorder.answered_at_once(&self.live, &answer);
            }
            if let News::Answer { results, .. } = answer {
                #[cfg(any(test, feature = "edits"))]
                self.slow.take_call(call);
                self.answer(call, results);
                self.settle(phone);
            }
        }
    }

    fn answer(&mut self, call: u64, results: Vec<Value>) -> bool {
        // A cancelled call or one that Kotlin made up does nothing.
        let Some(at) = self.calls.iter().position(|it| *it == call) else {
            return false;
        };
        self.calls.swap_remove(at);
        self.live.answer(&mut self.said, call, results);
        true
    }

    pub fn hear(&mut self, news: News, phone: &mut dyn Phone) {
        self.untidy = true;
        let recorder = self.replays.recorder.as_mut();
        // What only moves something comes many times in a second, and no script hears of it.
        let moves = matches!(&news, News::Happened { event, .. }
            if self.live.views.is_followed(event)
                && !self.hears.events.contains_key(event)
                && !self.live.views.sent_events().contains_key(event));
        let recorder = recorder.filter(|_| !moves);
        let line = recorder.and_then(|it| it.news(&self.live, &news));
        #[cfg(any(test, feature = "edits"))]
        let desc = match &news {
            News::Answer { call, .. } => match self.slow.take_call(*call) {
                Some(name) => Some(format!("the answer to {name}")),
                None => Some("an answer".into()),
            },
            News::Active => Some("on App.active".into()),
            News::Background => Some("on App.background".into()),
            News::Happened { event, .. } => Some(format!("on {event}")),
            News::Job(job) => Some(format!("job {}", job.name)),
            News::Wakes { event, .. } => Some(format!("on {event}")),
            _ => None,
        };
        #[cfg(any(test, feature = "edits"))]
        let seg = desc
            .as_ref()
            .map(|_| self.slow.begin_segment(&mut self.live));
        let mut reconcile = false;
        match news {
            News::Answer { call, results } => {
                if !self.answer(call, results) {
                    return;
                }
            }
            News::Active => {
                self.visible = true;
                reconcile = true;
                self.live.away(&mut self.said, false);
                self.language(phone);
                let starts = &self.hears.active;
                (self.live).happened(&mut self.said, "App.active", starts, vec![]);
            }
            News::Background => {
                self.visible = false;
                reconcile = true;
                self.live.away(&mut self.said, true);
                let starts = &self.hears.background;
                (self.live).happened(&mut self.said, "App.background", starts, vec![]);
            }
            News::Online => self.live.online(&mut self.said),
            News::Happened { event, inputs } => self.happened(&event, inputs),
            News::Trouble(why) => phone.say(&Say::Trouble(&why)),
            News::Renderer => {
                phone.say(&Say::Renderer);
                self.live.begin_again();
                self.has_window = false;
            }
            News::Job(job) => self.jobs.add(job),
            News::Wakes {
                number,
                most,
                event,
                inputs,
            } => (self.jobs).wake((number, event, inputs), self.now.run, most),
            News::Leaves => self.leaves(phone),
            // The engine's loop knows what these two mean for the release.
            News::Drawn | News::Returns => {}
            #[cfg(any(test, feature = "edits"))]
            News::Edit(module) => match load(&module) {
                Ok(module) => {
                    let module = module.for_phone(phone.memory_cap());
                    if module.settings == self.live.settings {
                        self.edit(module);
                        reconcile = true;
                    } else {
                        phone.say(&Say::Trouble(
                            "settings changed: restart the app to use them",
                        ));
                    }
                }
                Err(why) => phone.say(&Say::Trouble(&why)),
            },
            #[cfg(not(any(test, feature = "edits")))]
            News::Edit(_) => phone.say(&Say::Trouble("this library was built without edits")),
            #[cfg(any(test, feature = "edits"))]
            News::Lines(bytes) => self.slow.set_lines(&bytes),
            #[cfg(not(any(test, feature = "edits")))]
            News::Lines(_) => {}
        }
        self.settle(phone);
        if reconcile {
            self.reconcile_listening(phone);
        }
        #[cfg(any(test, feature = "edits"))]
        if let (Some(desc), Some((cpu, gc))) = (desc, seg) {
            self.slow.end_segment(&self.live.vm, desc, false, cpu, gc);
        }
        self.note(line);
        self.give_replays(phone);
    }

    /// From now on, others do what a `worker fn` has to do.
    pub fn work_beside(&mut self, workers: Workers) {
        self.workers = Some(workers);
        let asked: Vec<Call> = self.asked.values_mut().filter_map(Option::take).collect();
        asked.into_iter().for_each(|call| self.beside(call));
    }

    fn beside(&mut self, call: Call) {
        match &self.workers {
            Some(workers) => workers.start(call),
            None => _ = self.asked.insert(call.call, Some(call)),
        }
    }

    /// A worker is done, which is an event like an answer of a plugin.
    pub fn worked(&mut self, done: Done, phone: &mut dyn Phone) {
        self.untidy = true;
        if self.asked.remove(&done.call).is_none() {
            // It was cancelled after the worker was done.
            return;
        }
        #[cfg(any(test, feature = "edits"))]
        let desc = match self.slow.take_call(done.call) {
            Some(name) => format!("the answer from {name}"),
            None => "the answer from a worker".into(),
        };
        #[cfg(any(test, feature = "edits"))]
        let (cpu, gc) = self.slow.begin_segment(&mut self.live);
        let recorder = self.replays.recorder.as_mut();
        let line = recorder.and_then(|it| it.worked(&done));
        for line in done.lines {
            self.said.line(match line {
                Line::Log(text) => Heard::Out(Out::Log { text }),
                Line::Took(name, time) => Heard::Took(name, time),
            });
        }
        self.said.left_out += done.left_out;
        match done.result {
            Ok(results) => self.live.answer_packed(&mut self.said, done.call, *results),
            Err(failure) => {
                if let Some((task, _)) = self.live.asker(done.call) {
                    self.live.vm.failed_beside(task, failure);
                }
                self.live.failed(&mut self.said, done.call);
            }
        }
        self.settle(phone);
        #[cfg(any(test, feature = "edits"))]
        self.slow.end_segment(&self.live.vm, desc, true, cpu, gc);
        self.note(line);
        self.give_replays(phone);
    }

    /// A replay does this call now, or has it end with this bug. Says whether the app waits for it.
    pub fn work_now(&mut self, call: u64, bug: Option<Failure>, phone: &mut dyn Phone) -> bool {
        let Some(Some(asked)) = self.asked.get_mut(&call).map(Option::take) else {
            return false;
        };
        let done = match bug {
            Some(failure) => Done::failed(call, failure),
            None => workers::run(asked, workers::Config::for_app(LIMITS, self.live.settings)),
        };
        self.worked(done, phone);
        true
    }

    #[cfg(any(test, feature = "edits"))]
    fn load(&mut self, module: Checked, now: bool) {
        let works = workers::module(&module);
        self.live.load(&mut self.said, module, now);
        let all: Vec<u64> = self.live.versions().collect();
        self.works.retain(|it| all.contains(&it.0));
        self.works.extend(works.map(|it| (all[0], it)));
    }

    /// The next version, while developing. State, saved values and pages stay. Tasks that are in its way end.
    #[cfg(any(test, feature = "edits"))]
    fn edit(&mut self, module: Checked) {
        // A replay has only one version.
        self.replays.recorder = None;
        let hears = Hears::new(&module);
        self.load(module, true);
        let versions: Vec<u64> = self.live.versions().collect();
        if let Some(&newest) = versions.first() {
            self.slow.on_edit(newest, &versions);
        }
        self.hears = hears.numbers(&mut self.live.vm);
        (self.jobs.same, self.jobs.known) = (false, None);
        // They were in code that is gone.
        self.bug = None;
        self.main_bug = None;
        self.view_bug = None;
        self.told.clear();
    }

    /// Everyone who wrote an `on` for it hears of it.
    fn happened(&mut self, event: &str, inputs: Vec<Value>) {
        let starts = self.hears.events.get(event).map_or(&[][..], |it| it);
        self.live.happened(&mut self.said, event, starts, inputs);
    }

    /// Everything that was said goes to whoever does it. An answer can lead to more.
    fn settle(&mut self, phone: &mut dyn Phone) {
        while !self.said.all.is_empty() {
            for heard in self.said.take() {
                let out = match heard {
                    Heard::Out(out) => out,
                    Heard::Took(name, time) => {
                        let time = Value::Int(time.as_millis() as i64);
                        self.tell_native(TOOK, &[Value::Text(name), time], phone);
                        continue;
                    }
                };
                if self.timers.hear(&self.live.vm, &out, self.now.run) {
                    continue;
                }
                let in_main = matches!(
                    &out,
                    Out::Ended { task, end: End::Bug } if Some(*task) == self.jobs.main
                );
                if let Out::Ended { task, end } = &out {
                    self.jobs.ended(*task, *end);
                }
                match out {
                    Out::Start {
                        call,
                        effect,
                        inputs,
                    } => self.start(call, effect, inputs, phone),
                    Out::Work {
                        call,
                        effect,
                        inputs,
                    } => self.start_work(call, effect, inputs),
                    Out::Cancel { call } => {
                        self.calls.retain(|it| *it != call);
                        self.readers.retain(|it| it.0 != call);
                        #[cfg(any(test, feature = "edits"))]
                        self.slow.cancel_call(call);
                        if let Some(recorder) = &mut self.replays.recorder {
                            recorder.cancels(call);
                        }
                        if self.asked.remove(&call).is_some() {
                            if let Some(workers) = &self.workers {
                                workers.cancel(call);
                            }
                            continue;
                        }
                        let own = self
                            .plugins
                            .as_ref()
                            .is_some_and(|it| it.app.cancelled(call));
                        if !own {
                            phone.say(&Say::Cancel { call });
                        }
                    }
                    Out::Tell { effect, inputs } => self.tell(effect, inputs, phone),
                    Out::Log { text } => self.tell_native(SAID, &[Value::Text(text)], phone),
                    Out::Leave => self.done = true,
                    Out::Opened { .. } | Out::Closed { .. } => self.jobs.same = false,
                    Out::Ended { end: End::Bug, .. } | Out::BadFirst | Out::BadTurn { .. } => {
                        for (_, failure) in self.live.vm.failures() {
                            if failure.bug == drip_code::Bug::Memory {
                                self.hard = failure.places.first().cloned();
                            }
                            let bug = failure.to_string();
                            if let Some(recorder) = &mut self.replays.recorder {
                                recorder.bug(&bug);
                            }
                            phone.say(&Say::Trouble(&format!("bug {bug}")));
                            if in_main {
                                self.main_bug = Some(bug.clone());
                            }
                            self.bug = Some(bug.clone());
                            if self.told.insert(bug.clone()) {
                                self.tell_bug(bug, phone);
                            }
                        }
                    }
                    Out::NotSaved(why) => phone.say(&Say::Trouble(&format!("not saved: {why}"))),
                    Out::NoFit { state, .. } => {
                        let name = self.live.vm.text(state);
                        let why = format!("the saved `{name}` has another type now");
                        phone.say(&Say::Trouble(&why));
                    }
                    _ => {}
                }
            }
        }
        self.pressure.sample(&self.live.vm);
        let left_out = std::mem::take(&mut self.said.left_out);
        if left_out > 0 {
            let why = format!("{left_out} more lines of `log` and `span` were left out");
            phone.say(&Say::Trouble(&why));
        }
    }

    /// The answer in Drip gets one after the other, as an `on` does.
    fn tell_bug(&mut self, bug: String, phone: &mut dyn Phone) {
        let inputs = vec![Value::Text(bug), Value::Text(self.release.clone())];
        match self.hears.bugs {
            Some(start) => self.live.on(&mut self.said, APP, start, inputs),
            None => self.tell_native(FOUND, &inputs, phone),
        }
    }

    fn start_work(&mut self, call: u64, effect: u32, inputs: Result<Box<Packed>, Bug>) {
        let name = self.live.vm.text(effect).to_string();
        if let Some(recorder) = &mut self.replays.recorder {
            recorder.asks(call, &name);
        }
        #[cfg(any(test, feature = "edits"))]
        {
            let short = without_hosts(&name).0.strip_prefix(WORKER).unwrap_or(&name);
            let short = short.split('(').next().unwrap_or(short);
            let short = short.rsplit_once('.').map_or(short, |(_, s)| s);
            self.slow.note_call(call, format!("worker {short}"));
        }
        self.asked.insert(call, None);
        // Nobody when the task was stopped right after it asked. Then the call is cancelled next.
        if let Some((_, version)) = self.live.asker(call)
            && let Some((_, module)) = self.works.iter().find(|it| it.0 == version)
        {
            self.beside(Call {
                call,
                version,
                module: module.clone(),
                start: without_hosts(&name).0.into(),
                inputs,
                limits: None,
            });
        }
    }

    fn start(&mut self, call: u64, effect: u32, mut inputs: Vec<Value>, phone: &mut dyn Phone) {
        let name = self.live.vm.text(effect).to_string();
        if self.jobs.hear(&name, &inputs) {
            return self.live.answer(&mut self.said, call, Vec::new());
        }
        let own = match (&*name, &*inputs) {
            ("Bounds.number" | "Bounds.string", _) => {
                self.pressure
                    .bound(&name, &inputs, self.live.settings, |why| {
                        phone.say(&Say::Trouble(why))
                    })
            }
            ("Memory.used", _) => Value::Int(self.live.vm.used() as i64),
            ("Clock.zone", _) => Value::Record(Vec::new()),
            ("Replay.now" | "Replay.before" | LATELY, _) => {
                let which = match &*name {
                    LATELY => Which::Lately,
                    "Replay.now" => Which::Now,
                    _ => Which::Before,
                };
                return self.readers.push((call, which));
            }
            _ => {
                if let Some(recorder) = &mut self.replays.recorder {
                    recorder.asks(call, &name);
                }
                match allow(&name, &mut inputs) {
                    Ok(effect) => {
                        self.calls.push(call);
                        #[cfg(any(test, feature = "edits"))]
                        self.slow.note_call(call, effect.to_owned());
                        if effect == "Updates.restart" {
                            return self.restarts.push(call);
                        }
                        let own = self.plugins.as_mut();
                        if own.is_some_and(|it| it.plugins.asked(call, effect, &inputs)) {
                            return;
                        }
                        phone.say(&Say::Call {
                            call,
                            effect: &for_plugin(&name),
                            inputs: &inputs,
                        });
                    }
                    Err(why) => {
                        let effect = without_hosts(&name).0;
                        phone.say(&Say::Trouble(&format!("`{effect}` isn't allowed: {why}")));
                        // Without a `T!` the task waits for ever, which is safer than an answer that is made up.
                        if let Some(results) = self.hears.denied.get(&name).cloned() {
                            self.live.answer(&mut self.said, call, results);
                        }
                    }
                }
                return;
            }
        };
        self.live.answer(&mut self.said, call, vec![own]);
    }

    /// An effect that nobody waits for.
    fn tell(&mut self, effect: u32, mut inputs: Vec<Value>, phone: &mut dyn Phone) {
        let name = self.live.vm.text(effect).to_string();
        if let Some(recorder) = &mut self.replays.recorder {
            recorder.tells(&name);
        }
        let own = name.strip_prefix(TELL);
        if let Some(event) = own.and_then(|it| it.strip_prefix(HAPPEN)) {
            return self.sent(event, inputs);
        }
        match allow(&name, &mut inputs) {
            Ok(effect) => self.tell_native(effect, &inputs, phone),
            Err(why) => {
                let effect = without_hosts(&name).0;
                phone.say(&Say::Trouble(&format!("`{effect}` isn't allowed: {why}")));
            }
        }
    }

    /// To a plugin in Rust, or else to Kotlin, which knows whether somebody there wants it.
    fn tell_native(&mut self, effect: &str, inputs: &[Value], phone: &mut dyn Phone) {
        if self.pressure.change(&mut self.live, effect, inputs, |why| {
            phone.say(&Say::Trouble(why))
        }) {
            return;
        }
        if let (RECORD, &[Value::Bool(on)]) = (effect, inputs) {
            if let Err(why) = self.replays.record(on) {
                phone.say(&Say::Trouble(&format!("`{RECORD}` can't do that: {why}")));
            }
            return;
        }
        if effect == "Updates.ready" {
            self.updates_ready = true;
            return;
        }
        if effect == "Updates.setup"
            && self.ready_wait.is_none()
            && let [Value::Record(fields)] = inputs
            && let Some(Value::Int(ms)) = fields.get(3)
        {
            self.ready_wait = Some(Duration::from_millis((*ms).clamp(1_000, 30_000) as u64));
        }
        let own = self.plugins.as_mut();
        if !own.is_some_and(|it| it.plugins.asked(0, effect, inputs)) {
            phone.say(&Say::Tell { effect, inputs });
        }
    }

    /// Shows what changed. An app that a bug has left without a screen is over, because nobody could do anything in it.
    pub fn present(&mut self, phone: &mut dyn Phone) -> Result<(), String> {
        if let Some(bug) = &self.bug
            && self.live.is_blank()
        {
            #[cfg(any(test, feature = "edits"))]
            self.slow.cancel(&mut self.live.vm);
            return Err(format!("the app has no screen after a bug {bug}"));
        }
        if self.has_window
            && !self.ever_shown
            && !self.live.has_screen()
            && let Some(bug) = &self.main_bug
        {
            return Err(format!("the app has no screen after a bug {bug}"));
        }
        #[cfg(any(test, feature = "edits"))]
        let (p_cpu, p_gc) = if self.has_window {
            self.slow.begin_present(&mut self.live)
        } else {
            (0, 0)
        };
        while self.has_window {
            let block = self.live.present(&mut self.said, phone);
            let block =
                block.map_err(|wrong| format!("an answer of measure with a mistake: {wrong:?}"))?;
            if !block.is_empty() {
                phone.present(&block)?;
            }
            self.live.reuse(block);
            // Drawing may have begun a fetch, and what answers that at once is drawn too.
            if self.said.all.is_empty() {
                break;
            }
            let ended = |it: &Heard| matches!(it, Heard::Out(Out::Ended { end: End::Bug, .. }));
            let in_view = self.said.all.iter().any(ended);
            self.settle(phone);
            if in_view {
                self.view_bug = self.bug.clone();
            }
        }
        self.ever_shown |= self.shows_something();
        self.reconcile_listening(phone);
        // A screen may be empty while it loads, also when another task had a bug. After one in its view or in `main` it stays so,
        // unless `main` still goes on and fills it.
        if self.has_window
            && !self.ever_shown
            && self.jobs.main.is_none()
            && let Some(bug) = self.view_bug.as_ref().or(self.main_bug.as_ref())
        {
            return Err(format!("the app has no screen after a bug {bug}"));
        }
        #[cfg(any(test, feature = "edits"))]
        if self.has_window {
            self.slow.finish_present(&mut self.live, phone, p_cpu, p_gc);
        }
        self.note(None);
        Ok(())
    }

    #[cfg(any(test, feature = "edits"))]
    pub fn cancel_slow(&mut self) {
        self.slow.cancel(&mut self.live.vm);
    }

    #[cfg(test)]
    pub fn set_slow_lines(&mut self, bytes: &[u8]) {
        self.slow.enable_with_lines(bytes);
    }

    #[cfg(test)]
    pub fn set_slow_limit_ms(&mut self, ms: u64) {
        self.slow.set_limit_ms(ms);
    }

    #[cfg(test)]
    pub fn replays(&mut self) -> &mut Replays {
        &mut self.replays
    }

    /// What was written down so far, from this byte on. Only in a replay.
    pub fn recorded(&self, from: usize) -> &str {
        let recorder = self.replays.recorder.as_ref();
        recorder.map_or("", |it| &it.text[from..])
    }

    /// The call that still waits for the answer to this effect, where 1 is the first time that it was asked for.
    pub fn call_of(&self, effect: &str, nth: usize) -> Option<u64> {
        self.replays.recorder.as_ref()?.call_of(effect, nth)
    }

    /// The effects that wait for an answer.
    pub fn waits(&self) -> Vec<String> {
        let recorder = self.replays.recorder.as_ref();
        recorder.map_or_else(Vec::new, Recorder::waits)
    }

    /// What the random numbers were since the last look, in a replay.
    pub fn random(&mut self) -> Vec<Rolled> {
        self.live.host.rolled()
    }

    /// What the script calls something, such as the start of a function in [`Views::functions`].
    pub fn name(&self, number: u32) -> &str {
        self.live.vm.text(number)
    }

    pub fn views(&self) -> &Views {
        &self.live.views
    }

    /// Whether the renderer has a screen with something in it.
    pub fn shows_something(&self) -> bool {
        self.has_window && self.live.shows_something()
    }

    /// The release stays, so what it saved may go to the disk, and what is `gone` leaves it.
    pub fn stays(&mut self, gone: BTreeSet<String>) {
        if let Some(saved) = self.live.saved() {
            saved.let_go();
        }
        self.live.remove_gone(gone);
        self.untidy = true;
    }

    /// Does some cleanup when there is time, and says whether there is more to do.
    pub fn clean(&mut self, phone: &mut dyn Phone) -> bool {
        if !self.untidy {
            return false;
        }
        let (more, high) = self
            .pressure
            .clean(&mut self.live, &mut self.said, CLEAN, |why| {
                phone.say(&Say::Trouble(why))
            });
        if let Some(high) = high {
            phone.say(&Say::Trouble(&high.message()));
            if self.hears.events.contains_key(high.event) {
                self.happened(high.event, high.inputs());
            }
        }
        if !self.said.all.is_empty() {
            self.settle(phone);
        }
        self.untidy = more;
        more
    }

    pub fn settings(&self) -> drip_code::settings::Settings {
        self.live.settings
    }
    pub fn usage(&self) -> Usage {
        Usage {
            lowered: self.lowered,
            hard: self.hard,
            warned: self.pressure.high,
            band: self.pressure.band,
        }
    }

    /// Waits until everything `saved` is safe, and says whether it is. The phone may close the app after this without telling it.
    pub fn flush(&mut self, phone: &mut dyn Phone) -> bool {
        let flushed = self.live.saved().map(Saved::flush);
        if let Some(Err(why)) = &flushed {
            phone.say(&Say::Trouble(&format!("not saved: {why}")));
        }
        !matches!(flushed, Some(Err(_)))
    }
}

// Down here, so that the lines before it keep their numbers, which are in the library of a phone.
#[cfg(feature = "look")]
mod look;

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::values::{read, tests::answer};
    use drip_compiler::typed::DeclKind;
    use drip_compiler::{Source, build_for, check};
    use drip_engine::layout::Measure;
    use drip_engine::live::Paper;
    use drip_engine::window::{Letters, Window};
    use drip_vm::workers::Config;
    use std::sync::mpsc::{Receiver, channel};

    const DEMO: &str = include_str!("../../../android/demo/demo.drip");
    const SIGNIN: &str = include_str!("../../../docs/examples/signin.drip");
    const ATTENDANCE: &str = include_str!("../../../docs/examples/attendance.drip");

    /// What `drip build` makes of an app.
    pub fn module(text: &str) -> Vec<u8> {
        module_with(text, "")
    }

    /// The same with one more plugin.
    pub fn module_with(text: &str, more: &str) -> Vec<u8> {
        let app = |name, text| Source {
            name,
            text,
            plugin: false,
        };
        let plugin = |name, text| Source {
            name,
            text,
            plugin: true,
        };
        let checked = check(&[
            app("main", text),
            plugin("more", more),
            plugin(
                "http",
                include_str!("../../drip-compiler/tests/plugins/http.drip"),
            ),
            plugin(
                "captcha",
                include_str!("../../drip-compiler/tests/plugins/captcha.drip"),
            ),
            app(
                "vtop",
                include_str!("../../drip-compiler/tests/plugins/vtop.drip"),
            ),
            app(
                "vtop_pages",
                include_str!("../../drip-compiler/tests/plugins/vtop_pages.drip"),
            ),
        ]);
        let typed = checked
            .app
            .unwrap_or_else(|| panic!("{:?}", checked.errors));
        let is_main = |kind: &DeclKind| matches!(kind, DeclKind::Fn(_));
        let main = typed
            .decls
            .iter()
            .position(|it| it.name == "main" && is_main(&it.kind));
        let built = build_for(&typed, &[main.unwrap()], &|_, _| true);
        let built = built.unwrap_or_else(|errors| panic!("{errors:?}"));
        assert_eq!(built.module.starts[0].name, "main.main()");
        // Only whoever runs a test does these.
        let mut effects = built.module.effects.iter();
        assert!(!effects.any(|it| it.name == "screen.drawn" || it.name == drip_compiler::GAVE));
        drip_code::encode(&built.module)
    }

    pub fn demo() -> Vec<u8> {
        module(DEMO)
    }

    #[derive(Default)]
    pub struct Test {
        pub cap: Option<u32>,
        pub window: Window,
        pub blocks: usize,
        pub calls: Vec<(u64, String, Vec<Value>)>,
        pub told: Vec<(String, Vec<Value>)>,
        pub cancelled: Vec<u64>,
        pub troubles: Vec<String>,
        /// How often another renderer took over.
        pub swaps: usize,
        /// The number of each release that was told, and whether it was new.
        pub releases: Vec<(u64, bool)>,
        /// The undone release numbers sent with each `Say::Release`.
        pub undone: Vec<Vec<u64>>,
        pub firsts: usize,
        /// How often the engine went on without a screen.
        pub lefts: usize,
        pub restarts: usize,
        /// The number of each job that is over, and why it didn't work.
        pub worked: Vec<(u64, Option<String>)>,
        pub begun: Vec<u64>,
        /// The names of the words, each time that there were others.
        pub words: Vec<Vec<String>>,
        /// Each `Say::Listening` sent to Kotlin.
        pub listening: Vec<(String, bool)>,
        /// What it can draw pictures with.
        pub paper: Option<Letters>,
    }

    impl Measure for Test {
        fn measure(&mut self, questions: &[u8]) -> Vec<u8> {
            Letters.measure(questions)
        }
    }

    impl Phone for Test {
        fn memory_cap(&self) -> u32 {
            self.cap.unwrap_or(u32::MAX)
        }

        fn present(&mut self, block: &[u8]) -> Result<(), String> {
            self.blocks += 1;
            self.window
                .apply(block)
                .map_err(|wrong| format!("{wrong:?}"))
        }

        fn paper(&mut self) -> Option<&mut dyn Paper> {
            self.paper.as_mut().map(|it| it as &mut dyn Paper)
        }

        fn say(&mut self, say: &Say) {
            match *say {
                Say::Call {
                    call,
                    effect,
                    inputs,
                } => self.calls.push((call, effect.into(), inputs.to_vec())),
                Say::Tell { effect, inputs } => self.told.push((effect.into(), inputs.to_vec())),
                Say::Cancel { call } => self.cancelled.push(call),
                Say::Trouble(why) => self.troubles.push(why.into()),
                Say::Release {
                    number,
                    is_new,
                    undone,
                    ..
                } => {
                    self.releases.push((number, is_new));
                    self.undone.push(undone.to_vec());
                }
                Say::First => self.firsts += 1,
                Say::Left => self.lefts += 1,
                Say::Restart => self.restarts += 1,
                Say::Memory(_) => {}
                Say::AirAssets(_) | Say::KeepAirAssets(_) => {}
                Say::Listening { event, yes } => self.listening.push((event.into(), yes)),
                Say::Begins { number } => self.begun.push(number),
                Say::Worked { number, why } => self.worked.push((number, why.map(Into::into))),
                Say::Words(words) => {
                    (self.words).push(words.iter().map(|it| it.name.clone()).collect())
                }
                Say::Renderer => {
                    self.window = Window::default();
                    self.swaps += 1;
                }
            }
        }
    }

    pub struct Runs {
        pub app: App,
        pub phone: Test,
        now: Now,
    }

    impl Runs {
        pub fn new(text: &str) -> Runs {
            Runs::of(&module(text))
        }

        pub fn of(module: &[u8]) -> Runs {
            Runs::with(module, None, Replays::default())
        }

        pub fn with(module: &[u8], saved: Option<Saved>, replays: Replays) -> Runs {
            let mut phone = Test::default();
            let now = Now {
                clock: 1_780_000_000_000,
                run: Duration::from_secs(5),
            };
            let module = load(module).unwrap();
            let name = "3-1f0c".into();
            let app = App::new(module, saved, now, None, name, replays, &mut phone);
            let mut runs = Runs { app, phone, now };
            // Nothing is drawn before the size of the window is known.
            runs.app.present(&mut runs.phone).unwrap();
            assert_eq!(runs.phone.blocks, 0);
            runs.deliver(&Window::begins());
            runs
        }

        pub fn deliver(&mut self, event: &[u8]) {
            self.app.at(self.now, &mut self.phone);
            self.app.deliver(event, &mut self.phone).unwrap();
            self.app.present(&mut self.phone).unwrap();
        }

        pub fn hear(&mut self, news: News) {
            self.app.at(self.now, &mut self.phone);
            self.app.hear(news, &mut self.phone);
            self.app.present(&mut self.phone).unwrap();
        }

        pub fn wait(&mut self, ms: u64) {
            self.now.clock += ms as i64;
            self.now.run += Duration::from_millis(ms);
            self.app.at(self.now, &mut self.phone);
            self.app.work(&mut self.phone);
            self.app.present(&mut self.phone).unwrap();
        }

        pub fn rests(&self) -> Option<Duration> {
            self.app.rests(self.now)
        }

        /// The user opens the app again after [`News::Leaves`].
        pub fn comes_back(&mut self) {
            self.hear(News::Renderer);
            self.deliver(&Window::begins());
        }

        pub fn press(&mut self, what: &str) {
            let parent = |node| self.app.live.views.parent(node);
            let tap = self.phone.window.press(what, "", parent).expect(what);
            self.deliver(&tap);
        }

        pub fn write(&mut self, what: &str, by: &str) {
            let parent = |node| self.app.live.views.parent(node);
            for event in self.phone.window.write(what, by, parent).expect(by) {
                self.deliver(&event);
            }
        }

        pub fn shows(&self, what: &str) -> bool {
            self.phone.window.shows(what)
        }

        /// Answers the oldest call, which has to be this one, through the same bytes as Kotlin.
        pub fn answers(&mut self, effect: &str, results: &[Value]) -> Vec<Value> {
            let (call, name, inputs) = self.phone.calls.remove(0);
            assert_eq!(name, effect);
            self.hear(read(&answer(call, results)).unwrap());
            inputs
        }
    }

    #[test]
    fn a_computed_input_reaches_the_plugin_within_its_range() {
        let mut runs = Runs::new(
            r#"
            use http
            needs Http("in.example")
            state input = 40
            fn fetch() { Http.get("/here", redirects: input, wait: 5s) else { return } }
            screen Home() { button("Fetch") { fetch() } }
            fn main() { open(Home()) }
        "#,
        );
        for _ in 0..2 {
            runs.press("Fetch");
            let sent = runs.answers("http.Http.get in.example", &page("", 200));
            assert_eq!(
                &sent[2..],
                &[
                    Value::Int(15000),
                    Value::Int(5000),
                    Value::Int(10),
                    Value::Int(8 << 20),
                    Value::Map(vec![]),
                    Value::Map(vec![])
                ]
            );
        }
        assert_eq!(runs.phone.troubles.len(), 1);
        assert!(runs.phone.troubles[0].contains("http.redirects"));
    }

    #[test]
    fn lowering_the_limit_on_a_small_phone_is_information() {
        let mut phone = Test {
            cap: Some(64 << 20),
            ..Test::default()
        };
        let app = App::new(
            load(&demo()).unwrap(),
            None,
            Now {
                clock: 0,
                run: Duration::ZERO,
            },
            None,
            String::new(),
            Replays::default(),
            &mut phone,
        );
        assert!(app.usage().lowered);
        assert_eq!(app.usage().flags(), 16);
        assert_eq!(app.settings().memory, 64 << 20);
        assert!(phone.troubles.is_empty(), "{:?}", phone.troubles);
        assert!(
            phone
                .told
                .contains(&(SAID.into(), vec![text("Memory lowered to 65536 KB")]))
        );
    }

    #[test]
    fn memory_warning_runs_once_after_cleanup_and_rearms() {
        let mut runs = Runs::new(
            r#"
            state fired = 0
            state all: [int] = []
            on Memory.high { m =>
              if m.used > 0 && m.limit == 33554432 { fired += 1 }
            }
            fn fill() { var rows: [int] = []  for i in 0..50000 { rows.push(i) }  all = rows }
            screen Home() {
              text("warnings {fired}")
              button("Fill") { fill() }
              button("Drop") { all = [] }
            }
            fn main() {
              Memory.limit(32 MB)
              Memory.warn_at(1%)
              open(Home())
            }
        "#,
        );
        let clean = |runs: &mut Runs| {
            while runs.app.clean(&mut runs.phone) {}
            runs.app.present(&mut runs.phone).unwrap();
        };
        for count in 1..=2 {
            runs.press("Fill");
            clean(&mut runs);
            clean(&mut runs);
            assert_eq!(runs.app.usage().flags(), 8);
            assert!(
                runs.shows(&format!("warnings {count}")),
                "{:?} {}",
                runs.phone.troubles,
                runs.phone.window.screen
            );
            assert_eq!(runs.phone.troubles.len(), count);
            runs.press("Drop");
            runs.app.live.vm.start_clean();
            clean(&mut runs);
        }
    }

    /// With the hosts that the file needs, for a plugin that a server sends on.
    const GET: &str = "http.Http.get vtop.vitap.ac.in";
    const POST: &str = "http.Http.post vtop.vitap.ac.in";

    /// How long the engine takes for each step of a fast scroll: `cargo test --release -p drip-android -- --ignored --nocapture fling`.
    #[test]
    #[ignore = "it only measures"]
    fn a_fling() {
        let mut runs = Runs::new(DEMO);
        let nodes = &runs.phone.window.screen.nodes;
        let mut nodes = nodes.iter();
        let list = *nodes.find(|(_, node)| node.scroll.is_some()).unwrap().0;
        for step in [100i32, 400, 1000, 3000] {
            let mut times = vec![];
            for at in 1..200 {
                let mut event = vec![4];
                event.extend(list.to_le_bytes());
                event.extend(0i32.to_le_bytes());
                event.extend((at * step).to_le_bytes());
                let began = std::time::Instant::now();
                runs.app.deliver(&event, &mut runs.phone).unwrap();
                runs.app.present(&mut runs.phone).unwrap();
                times.push(began.elapsed());
            }
            times.sort();
            println!(
                "{step} a step: median {:?}, 90% under {:?}, most {:?}",
                times[99], times[179], times[198]
            );
        }
    }

    #[test]
    fn the_enter_key_ends_typing_when_the_field_does_nothing_with_it() {
        let mut runs = Runs::new(
            r#"
            state name = ""
            state sent = 0
            screen Fields() {
              input(value: name, hint: "Plain") { new => name = new }
              input(value: name, hint: "Sends", submit: () => { sent += 1 }) { new => name = new }
              text("name {name}, sent {sent}")
            }
            fn main() { open(Fields()) }
            "#,
        );
        let mut submit = |by: &str, shown: &str| {
            let parent = |node| runs.app.live.views.parent(node);
            let mut event = runs.phone.window.press(by, "", parent).expect(by);
            runs.deliver(&event);
            let focus = runs.phone.window.screen.focus;
            assert_ne!(focus, 0, "{by}");
            event = vec![6];
            event.extend(focus.to_le_bytes());
            runs.deliver(&event);
            assert!(runs.shows(shown), "{by}");
            runs.phone.window.screen.focus == focus
        };
        assert!(
            submit("Sends", "name , sent 1"),
            "it has a `submit`, which decides"
        );
        assert!(!submit("Plain", "name , sent 1"));
        runs.write("Ada", "Plain");
        assert!(runs.shows("name Ada, sent 1"));
    }

    fn text(text: &str) -> Value {
        Value::Text(text.into())
    }

    /// What a `T!` gives when it went well.
    fn good(value: Value) -> [Value; 5] {
        [
            Value::Bool(false),
            Value::Int(0),
            Value::Nil,
            text(""),
            value,
        ]
    }

    fn page(body: &str, status: i64) -> [Value; 5] {
        let cookies = text(&format!("after {body}"));
        let url = text("");
        good(Value::Record(vec![
            text(body),
            Value::Int(status),
            cookies,
            url,
        ]))
    }

    #[test]
    fn the_sign_in_works_with_answers_from_outside() {
        let mut runs = Runs::new(SIGNIN);
        assert!(runs.shows("Sign in to VTOP") && runs.phone.calls.is_empty());
        runs.write("23BCE0001", "Registration number");
        runs.write("secret", "Password");
        runs.press("Sign in");
        // The plugin gets a whole address, after the engine looked at what the file needs.
        let inputs = runs.answers(GET, &page("a picture", 401));
        assert_eq!(
            inputs,
            [
                text("https://vtop.vitap.ac.in/vtop/open/page"),
                text(""),
                Value::Int(15_000),
                Value::Int(30_000),
                Value::Int(5),
                Value::Int(8_388_608),
                Value::Map(vec![]),
                Value::Map(vec![])
            ]
        );
        assert_eq!(
            runs.answers("captcha.Captcha.read", &good(text("ABCDEF"))),
            [text("a picture")]
        );
        // What the server wants to hear again goes along with the next question.
        let inputs = runs.answers(POST, &page("code", 200));
        assert_eq!(inputs.get(2), Some(&text("after a picture")));
        assert!(runs.shows("Enter the code from your email"));
        runs.write("123456", "");
        runs.press("Sign in");
        let inputs = runs.answers(POST, &page("in", 200));
        assert_eq!(inputs.get(2), Some(&text("after code")));
        assert!(runs.shows("Signed in as 23BCE0001"));
        assert_eq!(runs.phone.troubles, [""; 0]);
        // `toast` stays for 4 seconds, and the app asks to be woken for that.
        assert!(runs.shows("Signed in") && runs.app.rests(runs.now).is_some());
    }

    const BUGS: &str = r#"
        state typed = ""
        state all: [int] = []
        screen Home() {
          input(value: typed, hint: "Password", secret: true) { new => typed = new }
          button("One") { typed = "{typed} {all[typed.len]}" }
          button("Two") { typed = "{all[typed.len + 1]}" }
          button("Log") {
            for n in 0..5000 { log("line {n}") }
            span("work") { typed = "" }
          }
          text("here")
        }
        fn main() { open(Home()) }
    "#;

    #[test]
    fn a_plugin_hears_of_each_bug_once() {
        let mut runs = Runs::new(BUGS);
        runs.write("secret", "Password");
        for what in ["One", "One", "Two", "One"] {
            runs.press(what);
        }
        // The developer's own log has all of them.
        assert_eq!(runs.phone.troubles.len(), 4);
        let [(name, one), (_, two)] = &runs.phone.told[..] else {
            panic!("{:?}", runs.phone.told);
        };
        assert_eq!(name, "Bugs.found");
        assert_ne!(one, two);
        for (at, bug) in [(0, one), (2, two)] {
            let [Value::Text(bug), release] = &bug[..] else {
                panic!("{bug:?}");
            };
            assert_eq!(runs.phone.troubles[at], format!("bug {bug}"));
            assert_eq!(*release, text("3-1f0c"));
            // What it is and where, and nothing that somebody typed.
            let places = bug.strip_prefix("Range ").unwrap();
            assert!(
                places
                    .chars()
                    .all(|c| c.is_ascii_digit() || " :".contains(c))
            );
        }
    }

    #[test]
    fn a_bug_in_what_hears_of_bugs_is_no_circle() {
        // Its state is shown, and what looks at it has a bug too.
        let crash = r#"
            effect Send { it(what: text) }
            state bugs: [text] = []
            on change(bugs) { if bugs[99] == "" { log("never") } }
            answer Bugs {
              found(bug: text, release: text) {
                bugs.push(bug)
                Send.it("{release} {bugs.len}")
                wait(1s)
                log(bugs[bugs.len])
              }
            }
        "#;
        let mut runs = Runs::of(&module_with(BUGS, crash));
        for _ in 0..3 {
            runs.press("One");
        }
        runs.wait(1_000);
        let mut before = runs.phone.troubles.len();
        for _ in 0..20 {
            runs.wait(1_000);
        }
        // The one of the app, the one in the answer, and the one in what its change begins.
        let sent = runs.phone.told.iter().map(|it| it.1[0].clone());
        let sent: Vec<Value> = sent.collect();
        assert_eq!(sent, [1, 2, 3].map(|n| text(&format!("3-1f0c {n}"))));
        assert!(runs.shows("here") && before < 10, "{before}");
        before = runs.phone.troubles.len();
        runs.wait(1_000);
        assert_eq!(runs.phone.troubles.len(), before, "it's quiet again");
    }

    #[test]
    fn who_hears_of_bugs_can_change_with_an_edit() {
        let crash = r#"
            effect Send { it(what: text) }
            answer Bugs { found(bug: text, release: text) { Send.it("{release} {bug}") } }
        "#;
        let mut runs = Runs::new(BUGS);
        runs.press("One");
        runs.hear(News::Edit(module_with(BUGS, crash)));
        // The same bug again, but in the code after the edit.
        runs.press("One");
        runs.press("One");
        runs.hear(News::Edit(module(BUGS)));
        runs.press("One");
        let told: Vec<&str> = runs.phone.told.iter().map(|it| &*it.0).collect();
        assert_eq!(told, ["Bugs.found", "more.Send.it", "Bugs.found"]);
    }

    #[test]
    fn a_plugin_hears_of_the_log() {
        let mut runs = Runs::new(BUGS);
        runs.press("Log");
        let told = &runs.phone.told;
        assert_eq!(told.len(), MOST_LINES);
        assert_eq!(told[7], ("Log.said".into(), vec![text("line 7")]));
        // One more is the `span`.
        let left_out = "4001 more lines of `log` and `span` were left out";
        assert_eq!(runs.phone.troubles, [left_out]);

        let mut runs = Runs::new(
            r#"
            screen Home() { log("drawn")  text("here") }
            fn main() { span("the start") { open(Home()) } }
            "#,
        );
        runs.wait(1);
        let names = runs.phone.told.iter().map(|it| (&*it.0, &it.1[0]));
        let names: Vec<_> = names.collect();
        let (start, drawn) = (text("the start"), text("drawn"));
        assert_eq!(names, [("Log.took", &start), ("Log.said", &drawn)]);
    }

    #[test]
    fn a_failure_from_outside_is_shown_and_tried_again() {
        let mut runs = Runs::new(ATTENDANCE);
        let offline = [
            Value::Bool(true),
            Value::Int(0),
            Value::Nil,
            text(""),
            Value::Nil,
        ];
        runs.answers(GET, &offline);
        assert!(runs.shows("There is no connection"));
        // Nothing is asked before the time for that has come.
        let rests = runs.app.rests(runs.now).unwrap();
        runs.wait(rests.as_millis() as u64 - 1);
        assert!(runs.phone.calls.is_empty());
        runs.wait(1);
        let courses = "Compilers|Dr. Rao|9|10|90|theory\nPhysics|Dr. Sen|5|10|50|theory";
        runs.answers(GET, &page(courses, 200));
        assert!(runs.shows("Can skip 2") && runs.shows("Attend 10"));
        runs.press("Compilers");
        assert!(!runs.shows("Attend 10"));
        runs.deliver(&[8]);
        assert!(runs.shows("Attend 10") && !runs.app.done);
        runs.deliver(&[8]);
        assert!(runs.app.done);
        assert_eq!(runs.phone.troubles, [""; 0]);
    }

    #[test]
    fn the_app_hears_of_time_and_of_the_phone() {
        let mut runs = Runs::new(
            r#"
            state seen = 0
            state ticks = 0
            state from = 0
            state all: [int] = []
            on App.active { seen += 1 }
            on App.background { seen += 10 }
            on every(1s) { ticks += 1 }
            fn dice() { for i in 0..200 { all.push(Random.int(1, 7)) } }
            screen Home() {
              text("seen {seen}, ticks {ticks}")
              text("{all.len} from {all.min() ?? 0} to {all.max() ?? 0}")
              button("Dice") { dice() }
              button("Later") { wait(500ms)  from += 1 }
              text("from {from}")
              button("Bug") { all.clear()  from = all[3] }
            }
            fn main() { open(Home()) }
            "#,
        );
        assert!(
            runs.shows("seen 0, ticks 0"),
            "{}",
            runs.phone.window.screen
        );
        runs.hear(News::Active);
        runs.hear(News::Background);
        assert!(runs.shows("seen 11"));
        assert_eq!(runs.app.rests(runs.now), Some(Duration::from_secs(1)));
        runs.wait(1_000);
        assert!(runs.shows("ticks 1"));
        runs.press("Later");
        assert_eq!(runs.app.rests(runs.now), Some(Duration::from_millis(500)));
        runs.wait(500);
        assert!(runs.shows("from 1") && runs.shows("ticks 1"));
        runs.press("Dice");
        assert!(runs.shows("200 from 1 to 6"));
        // Only the event with the bug is lost, and the developer hears where it was.
        runs.press("Bug");
        assert!(runs.shows("200 from 1 to 6") && runs.shows("from 1"));
        assert!(
            runs.phone.troubles[0].starts_with("bug Range "),
            "{:?}",
            runs.phone.troubles
        );
        // One that nobody asked for does nothing.
        runs.hear(News::Answer {
            call: 99,
            results: vec![],
        });
        while runs.app.clean(&mut runs.phone) {}
    }

    #[test]
    fn a_view_hears_when_the_app_comes_and_goes() {
        let mut runs = Runs::new(
            r#"
            state shown = true
            view Part() {
              state seen = 0
              state left = 0
              on App.active { wait(100ms)  seen += 1 }
              on App.background { left += 1 }
              text("seen {seen}, left {left}")
            }
            screen Home() {
              button("Other") { shown = !shown }
              if shown { Part() }
            }
            fn main() { open(Home()) }
            "#,
        );
        for n in 1..3 {
            runs.hear(News::Active);
            runs.wait(100);
            runs.hear(News::Background);
            let now = format!("seen {n}, left {n}");
            assert!(runs.shows(&now), "{}", runs.phone.window.screen);
        }
        // One that isn't there doesn't hear of it later.
        runs.press("Other");
        runs.hear(News::Active);
        runs.press("Other");
        runs.wait(100);
        assert!(runs.shows("seen 0, left 0"));
        assert_eq!(runs.phone.troubles, [""; 0]);
    }

    /// As when Android makes the activity anew: the engine and all it has stay.
    #[test]
    fn an_edit_goes_on_with_the_state() {
        const BEFORE: &str = r#"
            state taps = 0
            state name = ""
            state kind = 0
            fn sum(to: int) -> int {
              var all = 0
              for n in 0..to { all += n }
              return all
            }
            on App.active { taps += 100 }
            on every(1s) { kind += 1 }
            screen Second() {
              input(value: name, hint: "Name") { new => name = new }
              text("{taps} old {kind}")
              // A view keeps the answer of a loop, but not over an edit.
              text("sum {sum(4)}")
              button("Tap") { taps += 1 }
              button("Slow") { wait(500ms)  taps = 0 }
            }
            screen Home() { button("Next") { open(Second()) } }
            fn main() { open(Home()) }
        "#;
        let after = BEFORE
            .replace(
                "+= 1 }\n              button",
                "+= 10 }\n              button",
            )
            .replace("+= 100", "+= 1000")
            .replace("all += n", "all += 10")
            .replace(" old ", " new ")
            .replace("state kind = 0", "state kind = \"text\"")
            .replace("kind += 1", "taps += 5");
        let mut runs = Runs::new(BEFORE);
        runs.press("Next");
        runs.write("Ada", "Name");
        runs.press("Tap");
        runs.wait(1_000);
        assert!(runs.shows("1 old 1"), "{}", runs.phone.window.screen);
        assert!(runs.shows("sum 6"));
        // It waits in code that is gone after the edit, so it ends.
        runs.press("Slow");
        runs.hear(News::Edit(module(&after)));
        // The page and what is typed stay. A state of another type begins anew.
        let screen = runs.phone.window.screen.to_string();
        assert!(
            runs.shows("1 new text") && screen.contains("Ada"),
            "{screen}"
        );
        runs.press("Tap");
        assert!(runs.shows("11 new text") && runs.shows("sum 40"));
        runs.wait(1_000);
        assert!(runs.shows("16 new text"), "{}", runs.phone.window.screen);
        runs.hear(News::Active);
        assert!(runs.shows("1016 new text"));
        assert_eq!(runs.phone.troubles, [""; 0]);
        // One with damage changes nothing.
        runs.hear(News::Edit(b"DRIP".into()));
        assert!(runs.shows("1016 new text"));
        assert!(runs.phone.troubles[0].contains("refused"));
        // And back again.
        runs.hear(News::Edit(module(BEFORE)));
        assert!(runs.shows("1016 old 0"), "{}", runs.phone.window.screen);
        assert!(runs.shows("sum 6"));
    }

    #[test]
    fn another_renderer_shows_the_same() {
        let mut runs = Runs::new(DEMO);
        runs.press("Row 3");
        runs.write("ada", "Your name");
        let list = |runs: &Runs| {
            let mut nodes = runs.phone.window.screen.nodes.iter();
            let (id, node) = nodes.find(|(_, node)| node.scroll.is_some()).unwrap();
            (*id, node.scrolled)
        };
        let (id, _) = list(&runs);
        for place in [90_000i32, 70_000] {
            // As a finger does it. What the engine moves after that, it never says, as one that is closed before.
            let nodes = &mut runs.phone.window.screen.nodes;
            nodes.get_mut(&id).unwrap().scrolled = [0, place];
            let scrolled = [&[4][..], &id.to_le_bytes(), &[0; 4], &place.to_le_bytes()];
            runs.deliver(&scrolled.concat());
        }
        let shown = |runs: &Runs| runs.phone.window.screen.to_string();
        let before = shown(&runs);
        let blocks = runs.phone.blocks;
        runs.hear(News::Renderer);
        assert_eq!((runs.phone.swaps, runs.phone.blocks), (1, blocks));
        // Nothing is drawn before it says how large its window is.
        runs.wait(10);
        assert_eq!(runs.phone.blocks, blocks);
        runs.deliver(&Window::begins());
        assert_eq!(shown(&runs), before);
        // The rows above 70,000 were longer than the guess.
        assert_eq!(list(&runs).1, [0, 70_025]);
        assert!(runs.shows("Hello, ada"));
        let to = [&[4][..], &id.to_le_bytes(), &[0; 8]].concat();
        runs.deliver(&to);
        assert!(runs.shows("1 tap"));
        assert_eq!(runs.phone.troubles, [""; 0]);
    }

    #[test]
    fn a_late_answer_does_nothing_and_a_wrong_one_is_a_bug() {
        let mut runs = Runs::new(ATTENDANCE);
        let call = runs.phone.calls[0].0;
        let results = vec![Value::Int(1)];
        runs.hear(News::Answer { call, results });
        assert!(runs.phone.troubles.iter().all(|it| it.starts_with("bug ")));
        let results = page("", 200).to_vec();
        runs.hear(News::Answer { call, results });
        assert!(load(b"DRIP").unwrap_err().contains("refused"));
    }

    #[test]
    fn a_tap_on_one_of_ten_thousand_rows_changes_only_that_one() {
        let mut runs = Runs::new(DEMO);
        let before = runs.app.live.views.drawn;
        runs.press("Row 3");
        assert_eq!(runs.app.live.views.drawn - before, 1);
        assert!(runs.shows("1 tap") && runs.phone.window.screen.nodes.len() < 400);
        runs.write("Ada", "Your name");
        assert!(runs.shows("Hello, Ada"));
    }

    fn enable_test_workers(runs: &mut Runs, config: Config) -> Receiver<Done> {
        let (tx, rx) = channel();
        let sink = Arc::new(move |done| _ = tx.send(done));
        runs.app.work_beside(Workers::new(config, sink));
        rx
    }

    fn recv_worker(runs: &mut Runs, rx: &Receiver<Done>) {
        let done = rx
            .recv_timeout(Duration::from_secs(10))
            .expect("worker done");
        runs.app.at(runs.now, &mut runs.phone);
        runs.app.worked(done, &mut runs.phone);
        runs.app.present(&mut runs.phone).unwrap();
    }

    #[test]
    fn app_without_workers_spawns_no_threads() {
        let mut runs = Runs::new(DEMO);
        let _rx = enable_test_workers(&mut runs, Config::new(LIMITS));
        runs.press("Row 3");
        runs.write("Ada", "Your name");
        assert!(runs.shows("Hello, Ada"));
        assert!(runs.app.works.is_empty(), "not even a copy of the module");
        assert_eq!(runs.app.workers.as_ref().unwrap().threads(), 0);
    }

    #[test]
    fn a_worker_that_main_calls_waits_for_the_threads() {
        let mut runs = Runs::new(
            r#"
            state shown = "nothing"
            worker fn twice(n: int) -> int { n * 2 }
            screen Home() { text(shown) }
            fn main() {
              open(Home())
              shown = "{twice(21)}"
            }
            "#,
        );
        assert!(runs.shows("nothing"));
        let rx = enable_test_workers(&mut runs, Config::new(LIMITS));
        recv_worker(&mut runs, &rx);
        assert!(runs.shows("42"));
    }

    /// Whether the thread is warm or new, a call finds what the app began with.
    #[test]
    fn what_a_worker_changes_in_a_let_is_gone_with_the_call() {
        let mut runs = Runs::new(
            r#"
            type Count { n: int }
            let count = Count { n: 0 }
            state shown = "nothing"
            worker fn more() -> int {
              count.n += 1
              return count.n
            }
            screen Home() {
              text(shown)
              button("More") {
                count.n = 10
                let a = more()
                let b = more()
                shown = "{a} {b} {count.n}"
              }
            }
            fn main() { open(Home()) }
            "#,
        );
        let one = Config {
            threads: 1,
            ..Config::new(LIMITS)
        };
        let rx = enable_test_workers(&mut runs, one);
        runs.press("More");
        recv_worker(&mut runs, &rx);
        recv_worker(&mut runs, &rx);
        assert!(runs.shows("1 1 10"), "{}", runs.phone.window.screen);
    }

    #[test]
    fn worker_answer_after_scope_closed_is_dropped() {
        let code = r#"
            state leaked = ""
            scope Account(key id: text) {
              state result = ""
            }
            fn run_work() in Account {
              let got = compute(id)
              result = got
              leaked = got
            }
            worker fn compute(who: text) -> text {
              var s = 0
              for i in 0..200000 { s += i }
              return "from-{who}-{s}"
            }
            screen Home() {
              button("OpenA") { Account.open("a") }
              button("OpenB") { Account.open("b") }
              button("Start") {
                if let a = Account.current { a.run_work() }
              }
              text("leaked:{leaked}")
            }
            fn main() { open(Home()) }
        "#;
        let mut runs = Runs::new(code);
        let rx = enable_test_workers(&mut runs, Config::new(LIMITS));
        runs.press("OpenA");
        runs.press("Start");
        // Wait for the worker to finish so we explicitly test a late answer arriving AFTER Account("a") closed.
        let done = rx.recv_timeout(Duration::from_secs(10)).unwrap();
        runs.press("OpenB");
        assert!(
            runs.phone.cancelled.is_empty(),
            "worker cancel stays internal"
        );
        runs.app.worked(done, &mut runs.phone);
        runs.app.present(&mut runs.phone).unwrap();
        assert!(runs.shows("leaked:"), "late answer must be dropped");
        assert!(!runs.shows("from-a"), "must not mutate after scope closed");
        assert!(runs.phone.troubles.is_empty(), "{:?}", runs.phone.troubles);
    }

    #[test]
    fn new_release_and_edit_while_worker_runs() {
        let v0 = r#"
            state out = ""
            worker fn compute(x: int) -> int {
              var s = 0
              for i in 0..50000 { s += 1 }
              return x + 100
            }
            screen Home() {
              button("Go1") { out = "{compute(7)}" }
              button("Go2") { out = "{compute(7)}" }
              text("out:{out}")
            }
            fn main() { open(Home()) }
        "#;
        let v1 = v0.replace("x + 100", "x + 200");
        let mut runs = Runs::new(v0);
        let rx = enable_test_workers(&mut runs, Config::new(LIMITS));

        // Compatible release load (`now = false`) keeps v0 running while v1 handles new calls.
        runs.press("Go1");
        runs.app.load(load(&module(&v1)).unwrap(), false);
        runs.app.settle(&mut runs.phone);
        runs.app.present(&mut runs.phone).unwrap();
        recv_worker(&mut runs, &rx);
        assert!(
            runs.shows("out:107"),
            "v0 worker should finish with v0 code"
        );

        runs.press("Go2");
        recv_worker(&mut runs, &rx);
        assert!(runs.shows("out:207"), "new call should run v1 code");

        // Hot edit (`News::Edit`) while a worker is running isolates cleanly and new calls run v2 code.
        let v2 = v0.replace("x + 100", "x + 300");
        runs.press("Go1");
        runs.hear(News::Edit(module(&v2)));
        runs.press("Go2");
        // Drain until v2's answer updates the screen.
        for _ in 0..2 {
            if runs.shows("out:307") {
                break;
            }
            recv_worker(&mut runs, &rx);
        }
        assert!(runs.shows("out:307"), "{}", runs.phone.window.screen);
        assert!(runs.phone.troubles.is_empty(), "{:?}", runs.phone.troubles);
    }

    #[test]
    fn new_release_with_new_record_while_worker_with_records_runs() {
        let v0 = r#"
            type Item { name: text, n: int }
            state out = ""
            worker fn build(k: int) -> [Item] {
              [Item { name: "v0-{k}", n: k }, Item { name: "v0-b", n: k + 1 }]
            }
            screen Home() {
              button("Go") {
                let items = build(7)
                out = "{items.len}:{items[0].name}:{items[1].n}"
              }
              text("out:{out}")
            }
            fn main() { open(Home()) }
        "#;
        let v1 = r#"
            type Extra { tag: text }
            type Item { name: text, n: int }
            state out = ""
            state extra: Extra? = nil
            worker fn build(k: int) -> [Item] {
              [Item { name: "v1-{k}", n: k * 2 }]
            }
            screen Home() {
              button("Go") {
                extra = Extra { tag: "new" }
                let items = build(9)
                out = "{items.len}:{items[0].name}:{items[0].n}"
              }
              text("out:{out}")
            }
            fn main() { open(Home()) }
        "#;
        let mut runs = Runs::new(v0);
        let rx = enable_test_workers(&mut runs, Config::new(LIMITS));

        runs.press("Go");
        runs.app.load(load(&module(v1)).unwrap(), false);
        runs.app.settle(&mut runs.phone);
        runs.app.present(&mut runs.phone).unwrap();
        recv_worker(&mut runs, &rx);
        assert!(runs.shows("out:2:v0-7:8"), "{}", runs.phone.window.screen);

        runs.press("Go");
        recv_worker(&mut runs, &rx);
        assert!(runs.shows("out:1:v1-9:18"), "{}", runs.phone.window.screen);
        assert!(runs.phone.troubles.is_empty(), "{:?}", runs.phone.troubles);
    }

    #[test]
    fn damaged_worker_block_ends_only_its_event() {
        let code = r#"
            state out = "clean"
            state taps = 0
            worker fn fetch(n: int) -> [text] { ["ok-{n}"] }
            screen Home() {
              button("Go") { out = fetch(1)[0] }
              button("Tap") { taps += 1 }
              text("out:{out} taps:{taps}")
            }
            fn main() { open(Home()) }
        "#;
        let mut runs = Runs::new(code);
        let _rx = enable_test_workers(&mut runs, Config::new(LIMITS));
        runs.press("Go");
        let call = *runs.app.asked.keys().next().unwrap();
        // Hand back a damaged packed block (invalid UTF-8 and out-of-bounds span).
        let damaged = Packed {
            words: vec![1, 999],
            texts: vec![0xff, 0xfe],
            text_ends: vec![0, 2],
            lists: vec![drip_code::pack::ListSpan { start: 1, len: 1 }],
            types: vec![
                drip_code::pack::PackedType::List(1),
                drip_code::pack::PackedType::Text,
            ],
            roots: vec![0],
            ..Packed::default()
        };
        runs.app
            .worked(Done::from_packed(call, damaged), &mut runs.phone);
        runs.app.present(&mut runs.phone).unwrap();
        assert!(
            runs.shows("out:clean taps:0"),
            "{}",
            runs.phone.window.screen
        );
        // The app keeps working after the damaged block is refused.
        runs.press("Tap");
        assert!(
            runs.shows("out:clean taps:1"),
            "{}",
            runs.phone.window.screen
        );
    }

    #[test]
    fn worker_queue_full_is_bug_at_call_line() {
        let code = r#"
            state done = 0
            worker fn slow(n: int) -> int {
              var s = 0
              for i in 0..5000000 { s += 1 }
              return n + s - s
            }
            screen Home() {
              button("R0") {
                let v = slow(1)
                done += v
              }
              button("R1") {
                let v = slow(1)
                done += v
              }
              button("R2") {
                let v = slow(1)
                done += v
              }
              button("R3") {
                let v = slow(1)
                done += v
              }
              text("done:{done}")
            }
            fn main() { open(Home()) }
        "#;
        let mut runs = Runs::new(code);
        let cfg = Config {
            threads: 1,
            waiting: 2,
            ..Config::new(LIMITS)
        };
        let rx = enable_test_workers(&mut runs, cfg);
        // One runs and two wait. The thread may not have taken the first one yet when the third one comes, and then two are too many.
        for what in ["R0", "R1", "R2", "R3"] {
            runs.press(what);
        }
        // Nothing ends inside of the press: that a call is refused comes as an event too.
        assert!(runs.phone.troubles.is_empty(), "{:?}", runs.phone.troubles);
        assert!(!runs.app.is_idle());
        for _ in 0..4 {
            recv_worker(&mut runs, &rx);
        }
        assert!(runs.app.is_idle());
        let refused = &runs.phone.troubles;
        assert!((1..=2).contains(&refused.len()), "{refused:?}");
        // It has the place of the call, also without a `!`.
        let has_place = |it: &String| it.starts_with("bug Time ");
        assert!(refused.iter().all(has_place), "{refused:?}");
        let done = format!("done:{}", 4 - refused.len());
        assert!(runs.shows(&done), "{}", runs.phone.window.screen);
    }

    #[test]
    fn worker_shared_budget_reached_by_two_workers_at_once() {
        // `grow` fits in the 1.4 MB when it's alone, and not next to what `hold` never gives back.
        let code = r#"
            state ok = 0
            fn parts(n: int) -> [text] {
              var parts: [text] = []
              var s = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"
              for i in 0..n { parts.push("{s}-{i}") }
              return parts
            }
            worker fn hold(n: int) -> int {
              let all = parts(n)
              var i = 0
              while true { i += 1 }
              return all.len
            }
            worker fn grow(n: int) -> int { parts(n).len }
            worker fn echo(t: text) -> int { t.len }
            screen Home() {
              button("Hold") { ok = hold(6000) }
              button("Grow") { ok = grow(8000) }
              button("Huge") {
                var s = "a"
                for i in 0..21 { s = "{s}{s}" }
                ok = echo(s)
              }
              text("ok:{ok}")
            }
            fn main() { open(Home()) }
        "#;
        let cfg = Config {
            threads: 2,
            limits: Limits {
                steps: u64::MAX >> 1,
                depth: 1_000,
                copies: 100_000_000,
                bytes: 1_400_000,
                event: 128 << 10,
            },
            ..Config::new(LIMITS)
        };
        let mut alone = Runs::new(code);
        let rx = enable_test_workers(&mut alone, cfg);
        alone.press("Grow");
        recv_worker(&mut alone, &rx);
        assert!(alone.shows("ok:8000"), "{:?}", alone.phone.troubles);

        // An input that is larger than the budget never gets there.
        assert!(alone.phone.troubles.is_empty());
        alone.press("Huge");
        recv_worker(&mut alone, &rx);
        assert!(
            alone
                .phone
                .troubles
                .iter()
                .any(|t| t.starts_with("bug Memory")),
            "expected queued input Bug::Memory, got {:?}",
            alone.phone.troubles
        );

        let mut runs = Runs::new(code);
        let rx = enable_test_workers(&mut runs, cfg);
        runs.press("Hold");
        // From here on there is too little left for the other one, whichever gets the rest.
        while runs.app.workers.as_ref().unwrap().held() < 650_000 {
            std::thread::yield_now();
        }
        runs.press("Grow");
        recv_worker(&mut runs, &rx);
        assert!(
            runs.phone
                .troubles
                .iter()
                .any(|t| t.starts_with("bug Memory")),
            "expected shared budget Bug::Memory, got troubles={:?}, screen={}",
            runs.phone.troubles,
            runs.phone.window.screen
        );
    }

    /// One text a hundred times takes little inside, and a hundred copies outside.
    #[test]
    fn a_result_that_is_too_large_outside_is_a_bug() {
        let module = module(
            r#"
            state got = 0
            worker fn many(n: int) -> [text] {
              var long = "a"
              for i in 0..20 { long = "{long}{long}" }
              var all: [text] = []
              for i in 0..n { all.push(long) }
              return all
            }
            screen Home() {
              button("Few") { got = many(3).len }
              button("Many") { got = many(100).len }
              text("got {got}")
            }
            fn main() { open(Home()) }
            "#,
        );
        let mut runs = Runs::of(&module);
        let rx = enable_test_workers(&mut runs, Config::new(LIMITS));
        runs.press("Few");
        recv_worker(&mut runs, &rx);
        assert!(runs.shows("got 3"), "{}", runs.phone.window.screen);
        runs.press("Many");
        recv_worker(&mut runs, &rx);
        assert!(runs.shows("got 3"), "{}", runs.phone.window.screen);
        let troubles = &runs.phone.troubles;
        assert!(troubles[0].starts_with("bug Memory"), "{troubles:?}");

        // A replay has no pool that counts what comes back, and it's a bug there too. So the size is looked at before anything is copied.
        let mut runs = Runs::of(&module);
        runs.press("Many");
        let call = *runs.app.asked.keys().next().unwrap();
        assert!(runs.app.work_now(call, None, &mut runs.phone));
        let troubles = &runs.phone.troubles;
        assert!(troubles[0].starts_with("bug Memory"), "{troubles:?}");
    }

    #[test]
    fn cancelled_infinite_loop_stops_quickly_and_worker_stays_reusable() {
        let code = r#"
            state answer = 0
            scope Work(key id: text) { }
            fn start_spin() in Work {
              answer = spin()
            }
            worker fn spin() -> int {
              var i = 0
              while true { i += 1 }
              return i
            }
            worker fn quick(n: int) -> int { n + 1 }
            screen Home() {
              button("Open") { Work.open("a") }
              button("Close") { Work.close() }
              button("Spin") { if let w = Work.current { w.start_spin() } }
              button("Quick") { answer = quick(41) }
              text("answer:{answer}")
            }
            fn main() { open(Home()) }
        "#;
        let mut runs = Runs::new(code);
        let cfg = Config {
            threads: 1,
            ..Config::new(LIMITS)
        };
        let rx = enable_test_workers(&mut runs, cfg);
        runs.press("Open");
        runs.press("Spin");
        // Let the single worker thread enter the infinite loop.
        std::thread::sleep(Duration::from_millis(10));
        let began = Instant::now();
        runs.press("Close");
        // Submit a normal call on the same 1-thread pool: it can only run once `spin()` exits its slice.
        runs.press("Quick");
        recv_worker(&mut runs, &rx);
        let elapsed = began.elapsed();
        assert!(runs.shows("answer:42"), "{}", runs.phone.window.screen);
        assert!(
            elapsed < Duration::from_millis(200),
            "cancelled worker took {elapsed:?} (limit 200 ms)"
        );
        assert!(runs.phone.troubles.is_empty(), "{:?}", runs.phone.troubles);
    }

    #[test]
    fn many_concurrent_calls_and_bug_inside_together() {
        let code = r#"
            state total = 0
            let ids = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19]
            worker fn add1(n: int) -> int { n + 1 }
            worker fn bad(xs: [int]) -> int! { xs[9] }
            worker fn slow() -> int! {
              var i = 0
              while true { i += 1 }
              return i
            }
            screen Home() {
              for n in ids {
                button("Job{n}") {
                  let v = add1(n)
                  total += v
                }
              }
              button("Both") {
                let a, b = together(bad([1]), slow()) else { return }
                total = a + b
              }
              text("total:{total}")
            }
            fn main() { open(Home()) }
        "#;
        let mut runs = Runs::new(code);
        let rx = enable_test_workers(&mut runs, Config::new(LIMITS));
        for n in 0..20 {
            runs.press(&format!("Job{n}"));
        }
        for _ in 0..20 {
            recv_worker(&mut runs, &rx);
        }
        // Sum of 1..=20 = 210
        assert!(runs.shows("total:210"), "{}", runs.phone.window.screen);
        assert!(runs.phone.troubles.is_empty(), "{:?}", runs.phone.troubles);

        // Bug inside `together` stops event and cancels the infinite-loop sibling.
        let began = Instant::now();
        runs.press("Both");
        recv_worker(&mut runs, &rx);
        assert!(
            runs.phone
                .troubles
                .iter()
                .any(|t| t.starts_with("bug Range")),
            "{:?}",
            runs.phone.troubles
        );
        assert!(began.elapsed() < Duration::from_secs(2));
    }

    /// Measures fling frame times with 0 workers vs 4 busy `nice 10` workers:
    /// `cargo test --release -p drip-android -- --ignored --nocapture a_fling_with_busy_workers`
    #[test]
    #[ignore = "it only measures"]
    fn a_fling_with_busy_workers() {
        let measure = |busy_workers: bool| {
            let mut runs = Runs::new(DEMO);
            let _pool = if busy_workers {
                let spinner = load(&module(
                    r#"
                    worker fn spin() -> int {
                      var s = 0
                      for i in 0..20000000 { s += 1 }
                      return s
                    }
                    fn main() {
                      let n = spin()
                      log("{n}")
                    }
                    "#,
                ))
                .unwrap();
                let start = spinner
                    .starts
                    .iter()
                    .find(|s| s.name.starts_with(WORKER))
                    .unwrap()
                    .name
                    .clone();
                let spinner = Arc::new(spinner);
                let cfg = Config {
                    threads: 4,
                    ..Config::new(LIMITS)
                };
                let pool = Workers::new(cfg, Arc::new(|_| {}));
                for call in 1..=16u64 {
                    pool.start(Call {
                        call,
                        version: 0,
                        module: spinner.clone(),
                        start: start.clone(),
                        inputs: Ok(Box::new(Packed::empty())),
                        limits: None,
                    });
                }
                // Let all 4 busy workers start spinning.
                std::thread::sleep(Duration::from_millis(15));
                Some(pool)
            } else {
                None
            };
            let nodes = &runs.phone.window.screen.nodes;
            let list = *nodes
                .iter()
                .find(|(_, node)| node.scroll.is_some())
                .unwrap()
                .0;
            let mut times = Vec::with_capacity(400);
            for at in 1..=400i32 {
                let mut event = vec![4];
                event.extend(list.to_le_bytes());
                event.extend(0i32.to_le_bytes());
                event.extend((at * 400).to_le_bytes());
                let began = Instant::now();
                runs.app.deliver(&event, &mut runs.phone).unwrap();
                runs.app.present(&mut runs.phone).unwrap();
                times.push(began.elapsed());
            }
            times.sort();
            let late_120 = times
                .iter()
                .filter(|d| **d > Duration::from_micros(8_333))
                .count();
            let late_60 = times
                .iter()
                .filter(|d| **d > Duration::from_micros(16_667))
                .count();
            println!(
                "busy_workers={busy_workers}: median={:?}, p90={:?}, p99={:?}, max={:?}, late(>8.3ms)={late_120}, late(>16.7ms)={late_60}",
                times[200], times[360], times[395], times[399]
            );
            (late_120, late_60)
        };
        let (base_120, base_60) = measure(false);
        let (busy_120, busy_60) = measure(true);
        assert!(
            busy_60 <= base_60,
            "60 Hz late frames regressed: {busy_60} > {base_60}"
        );
        assert!(
            busy_120 <= base_120,
            "120 Hz late frames regressed: {busy_120} > {base_120}"
        );
    }

    /// What an `always` told, in order.
    fn on_air(runs: &mut Runs) -> Vec<bool> {
        let told = std::mem::take(&mut runs.phone.told).into_iter();
        let told = told.filter(|it| it.0 == "main.Radio.on_air");
        told.map(|it| it.1 == [Value::Bool(true)]).collect()
    }

    #[test]
    fn a_picture_of_a_view_changes_nothing_on_the_screen() {
        let mut runs = Runs::new(
            r#"
            state said = ""
            state at = 1
            view Card(of: [int]) { text("card {of[at]}") }
            screen Home() {
              text("said {said}")
              button("Draw") {
                let it = still(Card([7, 8]), width: 100, height: 50) else why {
                  said = why.message
                  return
                }
                said = it.words
              }
              button("Break") { at = 5 }
              button("Repair") { at = 0 }
            }
            fn main() { open(Home()) }
        "#,
        );
        let draws = |runs: &mut Runs| {
            runs.press("Draw");
            assert_eq!(runs.rests(), Some(Duration::ZERO));
            runs.app.draw_stills(&mut runs.phone);
            runs.app.present(&mut runs.phone).unwrap();
            assert_ne!(runs.rests(), Some(Duration::ZERO));
        };
        draws(&mut runs);
        assert!(runs.shows("said nothing here draws a picture"));
        runs.phone.paper = Some(Letters);
        draws(&mut runs);
        assert!(runs.shows("said card 8"));
        assert!(!runs.shows("card 7") && runs.phone.troubles.is_empty());

        // One with a bug is told, and the screen goes on.
        runs.press("Break");
        draws(&mut runs);
        assert!(runs.shows("said the view has a bug, or nothing is in it"));
        assert_eq!(runs.phone.troubles.len(), 1, "{:?}", runs.phone.troubles);
        runs.press("Repair");
        draws(&mut runs);
        assert!(runs.shows("said card 7"));
        assert_eq!(runs.app.live.notes_held(), 0);
    }

    #[test]
    fn an_always_runs_however_its_function_ends() {
        let mut runs = Runs::new(
            r#"
            effect Radio { on_air(on: bool)  send(what: text) -> nil! }
            state busy = 0
            state sent = 0
            fn work(how: text) -> int! {
              busy += 1
              Radio.on_air(true)
              always { busy -= 1  Radio.on_air(false) }
              sent += 1
              Radio.send(how) else fail
              sent += 1
              if how == "bug" { return [1].slice(0, 1)[busy + 5] }
              return 3
            }
            view Page() {
              on open { work("page") else { return } }
              text("page")
            }
            state shows = false
            screen Home() {
              text("busy {busy}, sent {sent}")
              button("Good") { work("good") else { return } }
              button("Undo") { work("undo") else undo }
              button("Bug") { work("bug") else { return } }
              button("After") {
                work("after") else { return }
                sent += [1][busy + 5]
              }
              button("Before") {
                busy += 1
                always { busy -= 1  Radio.on_air(false) }
                sent += [1][busy + 5]
              }
              button("Bad") {
                always { busy += [1][5] }
                always { busy += 10 }
                Radio.send("bad") else { return }
                sent += [1][busy + 5]
              }
              button("Page") { shows = !shows }
              if shows { Page() }
            }
            fn main() { open(Home()) }
        "#,
        );
        let answers = |runs: &mut Runs, good: bool| {
            let results = [Value::Bool(!good), Value::Int(0), Value::Nil, text("")];
            runs.answers("main.Radio.send", &results)
        };
        runs.press("Good");
        assert_eq!(on_air(&mut runs), [true]);
        assert!(runs.shows("busy 1, sent 1"));
        answers(&mut runs, true);
        assert_eq!(on_air(&mut runs), [false]);
        assert_eq!(runs.phone.troubles.len(), 0, "{:?}", runs.phone.troubles);
        assert!(runs.shows("busy 0, sent 2"));

        // Everything goes back but what the phone was told.
        runs.press("Undo");
        assert!(runs.shows("busy 1, sent 3"));
        answers(&mut runs, false);
        assert_eq!(on_air(&mut runs), [true, false]);
        assert!(runs.shows("busy 0, sent 2"));

        // A bug takes back what came after the pause, and the block runs after that.
        runs.press("Bug");
        answers(&mut runs, true);
        assert_eq!(on_air(&mut runs), [true, false]);
        assert!(runs.shows("busy 0, sent 3"));
        assert_eq!(runs.phone.troubles.len(), 1);

        // The block ran already, but the bug took that back.
        runs.press("After");
        answers(&mut runs, true);
        assert_eq!(on_air(&mut runs), [true, false]);
        assert!(runs.shows("busy 0, sent 4"));

        // Nothing before the bug counts, so there is nothing to clean up.
        runs.press("Before");
        assert!(on_air(&mut runs).is_empty());
        assert!(runs.shows("busy 0, sent 4"));

        // One with a bug doesn't keep the others from running.
        runs.phone.troubles.clear();
        runs.press("Bad");
        answers(&mut runs, true);
        assert!(runs.shows("busy 10, sent 4"));
        assert!(runs.phone.troubles.len() >= 2, "{:?}", runs.phone.troubles);

        // The page is gone, and with it the event.
        runs.press("Page");
        assert_eq!(on_air(&mut runs), [true]);
        assert!(runs.shows("busy 11, sent 5"));
        runs.press("Page");
        assert_eq!(on_air(&mut runs), [false]);
        assert!(runs.shows("busy 10, sent 5"));
        assert_eq!(runs.phone.cancelled.len(), 1);
        assert_eq!(runs.app.live.notes_held(), 0);
    }

    #[test]
    fn what_follows_an_event_gets_its_number_and_runs_no_script() {
        let source = r#"
            effect Pulse {
              on beat: num
              on chime: nil
            }
            state shows = true
            state hears = false
            state count = 0
            view Ear() {
              on Pulse.beat { _ => count += 1 }
              text("ear")
            }
            screen Cover() { button("Back") { back() } }
            screen Home() {
              text("count {count}")
              button("Shows") { shows = !shows }
              button("Hears") { hears = !hears }
              button("Cover") { go(Cover()) }
              if shows { box(move_x: Pulse.beat.follow([-20: -12, 20: 12])) { text("Card") } }
              if hears { Ear() }
            }
            fn main() { open(Home()) }
        "#;
        let beat = |value| News::Happened {
            event: "main.Pulse.beat".into(),
            inputs: vec![Value::Num(value)],
        };
        let told = |runs: &mut Runs| std::mem::take(&mut runs.phone.listening);
        let on = [("main.Pulse.beat".to_string(), true)];
        let off = [("main.Pulse.beat".to_string(), false)];
        let mut runs = Runs::new(source);
        runs.hear(News::Active);
        // The phone wants less motion.
        assert!(told(&mut runs).is_empty());
        runs.deliver(&Window::event(false, true));
        assert_eq!(told(&mut runs), on);

        let drawn = runs.app.live.views.drawn;
        runs.hear(beat(5.0));
        let events = &runs.phone.window.screen.events;
        assert_eq!(events.values().copied().collect::<Vec<_>>(), [5.0]);
        assert_eq!(runs.app.live.views.drawn, drawn, "no view was drawn");
        let blocks = runs.phone.blocks;
        runs.press("Cover");
        assert_eq!(told(&mut runs), off, "nothing in sight follows it");
        runs.press("Back");
        assert_eq!(told(&mut runs), on);
        assert!(runs.phone.blocks > blocks);

        // A script that hears it too gets each one.
        runs.press("Hears");
        assert!(told(&mut runs).is_empty());
        runs.hear(beat(7.0));
        assert!(runs.shows("count 1"));
        runs.press("Shows");
        assert!(told(&mut runs).is_empty());
        runs.press("Hears");
        assert_eq!(told(&mut runs), off);

        // Another renderer hears the last one again. Until it says that things may move, nothing does.
        runs.press("Shows");
        assert_eq!(told(&mut runs), on);
        runs.hear(News::Renderer);
        assert_eq!(told(&mut runs), off);
        runs.deliver(&Window::event(false, true));
        assert_eq!(told(&mut runs), on);
        let events = &runs.phone.window.screen.events;
        assert_eq!(events.values().copied().collect::<Vec<_>>(), [7.0]);
        runs.hear(News::Background);
        assert_eq!(told(&mut runs), off);
    }

    #[test]
    fn listening_tracks_views_redraw_cover_hide_reload_and_shutdown() {
        let base = r#"
            effect Pulse {
              on beat: int
              on chime: nil
            }
            state a = false
            state b = false
            state count = 0
            view Ear() {
              on Pulse.beat { _ => count += 1 }
              text("ear")
            }
            screen Cover() {
              text("cover")
              button("Back") { back() }
            }
            screen Home() {
              text("count {count}")
              button("A") { a = !a }
              button("B") { b = !b }
              button("Redraw") { count += 1 }
              button("Cover") { go(Cover()) }
              if a { Ear() }
              if b { Ear() }
            }
            fn main() { open(Home()) }
        "#;
        let mut runs = Runs::new(base);
        // Without any active `on` (or before `Active`), nothing is sent.
        assert!(runs.phone.listening.is_empty());
        runs.hear(News::Active);
        assert!(runs.phone.listening.is_empty());

        // First view mounts: 0 -> 1 sends true once.
        runs.press("A");
        assert_eq!(runs.phone.listening, [("main.Pulse.beat".into(), true)]);
        runs.phone.listening.clear();

        // Second view mounts: 1 -> 2 sends nothing.
        runs.press("B");
        assert!(runs.phone.listening.is_empty());

        // Unrelated redraw sends nothing.
        runs.press("Redraw");
        assert!(runs.phone.listening.is_empty());

        // Covering with another screen keeps mounted views listening.
        runs.press("Cover");
        assert!(runs.phone.listening.is_empty());
        runs.press("Back");
        assert!(runs.phone.listening.is_empty());

        // Removing one of two views: 2 -> 1 sends nothing.
        runs.press("A");
        assert!(runs.phone.listening.is_empty());

        // Background stops listening; Active restores it.
        runs.hear(News::Background);
        assert_eq!(runs.phone.listening, [("main.Pulse.beat".into(), false)]);
        runs.phone.listening.clear();
        runs.hear(News::Active);
        assert_eq!(runs.phone.listening, [("main.Pulse.beat".into(), true)]);
        runs.phone.listening.clear();

        // Reload switching the view's `on` from `Pulse.beat` to `Pulse.chime` rebinds cleanly.
        let edited = module(&base.replace(
            "on Pulse.beat { _ => count += 1 }",
            "on Pulse.chime { count += 1 }",
        ));
        runs.hear(News::Edit(edited));
        assert_eq!(
            runs.phone.listening,
            [
                ("main.Pulse.beat".into(), false),
                ("main.Pulse.chime".into(), true),
            ]
        );
        runs.phone.listening.clear();

        // Reload removing the `on` stops it.
        let quiet = module(&base.replace("on Pulse.beat { _ => count += 1 }", ""));
        runs.hear(News::Edit(quiet));
        assert_eq!(runs.phone.listening, [("main.Pulse.chime".into(), false)]);
        runs.phone.listening.clear();

        // Reload adding top-level `on Pulse.beat` starts it, and shutdown stops it.
        let top = module(&format!("on Pulse.beat {{ _ => count += 1 }}\n{base}"));
        runs.hear(News::Edit(top));
        assert_eq!(runs.phone.listening, [("main.Pulse.beat".into(), true)]);
        runs.phone.listening.clear();
        // Mounting and unmounting a view while top-level `on` exists makes no extra calls.
        runs.press("A");
        runs.press("A");
        assert!(runs.phone.listening.is_empty());
        // Leaving stops listening.
        runs.hear(News::Leaves);
        assert_eq!(runs.phone.listening, [("main.Pulse.beat".into(), false)]);
        runs.phone.listening.clear();
        // Returning + shutdown sends false once.
        runs.comes_back();
        runs.hear(News::Active);
        assert_eq!(runs.phone.listening, [("main.Pulse.beat".into(), true)]);
        runs.phone.listening.clear();
        runs.app.stop_listening(&mut runs.phone);
        assert_eq!(runs.phone.listening, [("main.Pulse.beat".into(), false)]);
        runs.phone.listening.clear();
        // Second stop is a no-op.
        runs.app.stop_listening(&mut runs.phone);
        assert!(runs.phone.listening.is_empty());
    }

    #[test]
    fn listening_routes_to_rust_first_and_zero_cost_without_on() {
        use std::sync::{Arc, Mutex};
        struct RustListener {
            seen: Arc<Mutex<Vec<(String, bool)>>>,
        }
        impl Plugins for RustListener {
            fn asked(&mut self, _: u64, _: &str, _: &[Value]) -> bool {
                false
            }
            fn listening(&mut self, event: &str, yes: bool) -> bool {
                if event == "main.Own.ping" {
                    self.seen.lock().unwrap().push((event.into(), yes));
                    true
                } else {
                    false
                }
            }
        }
        let code = module(
            r#"
            effect Own { on ping: nil }
            effect KotlinSide { on pong: nil }
            on App.active { }
            on App.background { }
            on Own.ping { }
            on KotlinSide.pong { }
            screen Home() { text("hi") }
            fn main() { open(Home()) }
            "#,
        );
        let seen = Arc::new(Mutex::new(Vec::new()));
        let rust = Rust {
            inbox: Arc::default(),
            app: drip_plugin::App::new(|_| {}),
            plugins: Box::new(RustListener { seen: seen.clone() }),
        };
        let mut phone = Test::default();
        let now = Now {
            clock: 1_780_000_000_000,
            run: Duration::from_secs(1),
        };
        let mut app = App::new(
            load(&code).unwrap(),
            None,
            now,
            Some(rust),
            String::new(),
            Replays::default(),
            &mut phone,
        );
        app.hear(News::Active, &mut phone);
        assert_eq!(*seen.lock().unwrap(), [("main.Own.ping".into(), true)]);
        assert_eq!(phone.listening, [("main.KotlinSide.pong".into(), true)]);
        app.stop_listening(&mut phone);
        assert_eq!(
            *seen.lock().unwrap(),
            [
                ("main.Own.ping".into(), true),
                ("main.Own.ping".into(), false),
            ]
        );
        assert_eq!(
            phone.listening,
            [
                ("main.KotlinSide.pong".into(), true),
                ("main.KotlinSide.pong".into(), false),
            ]
        );
    }
}
