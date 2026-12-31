//! Runs one function of a module on this computer, with the engine around it and only the clock from outside.

// Compiler integration tests also run this file without linking the Android library.
#[path = "../../drip-android/src/pressure.rs"]
pub mod pressure;

use drip_code::border::{self, APP, Cell, Interpreter, Value};
use drip_code::host::{Host, Now};
use drip_code::needs::{TELL, heard, without_hosts};
use drip_code::pack::Packed;
use drip_code::{Bug, Checked};
use drip_compiler::{
    ANSWERED, CAME, EVENT, GAVE, HAPPEN, OLDER, ORIGINAL, READS, duration, quoted,
};
use drip_engine::live::{
    End, Fetched, Live, Out, Outside, Views, Watch, Why, WhyFetched, Word, take_older,
};
use drip_engine::saved::{Pretend, Reads, Saved, ToyVault};
use drip_engine::timers::{Spans, Timers};
use drip_engine::window::{
    Asked as Told, Came, Cost, Cut, Letters, Missed, PHONES, Part, Seen, Text, Want, Window,
};
use drip_vm::workers::{self, Call, Config, Done, Line, Workers};
use drip_vm::{Failure, Limits, Vm, profile};
use std::collections::{BTreeSet, HashMap};
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

/// What the stand-in of a plugin tells the test about a moment.
const WAKE: &str = "tell Clock.wake";

/// How a run ended.
pub enum Outcome {
    /// Its results.
    Gave(Vec<Value>),
    Bug(Failure),
    /// `else undo`, or its scope closed.
    Stopped,
    /// `sleep` said to stop. When that happened during `Clock.move(by)` with an active `on every`, carries `Some(by)`.
    TooLong(#[allow(dead_code)] Option<i64>),
    /// It needs this effect, which only a phone has.
    Needs(String),
}

/// Where the time of a run comes from.
pub trait Time {
    /// Lets this much time go by, and says whether to go on after it.
    fn sleep(&mut self, time: Duration) -> bool;
    /// What `Clock.now()` gives, in milliseconds, after this much time went by in the run.
    fn now(&self, run: Duration) -> i64;
    /// How much of this time in the run went by without waiting for it.
    fn made_up(&self, run: Duration) -> Duration;
}

/// The time of a test. It's made up, starts at 0, and nothing has to wait for it.
pub struct MadeUp {
    /// How often it may still go on.
    pub left: usize,
}

impl Time for MadeUp {
    fn sleep(&mut self, _: Duration) -> bool {
        self.left = self.left.saturating_sub(1);
        self.left > 0
    }

    fn now(&self, run: Duration) -> i64 {
        run.as_millis() as i64
    }

    fn made_up(&self, run: Duration) -> Duration {
        run
    }
}

#[derive(Default)]
struct Said {
    outs: Vec<Out>,
    /// With the time and `made_up` when each began.
    spans: Spans<(Instant, Duration)>,
    /// How much time that nothing waited for went by so far.
    made_up: Duration,
}

impl Outside for Said {
    /// Shows at once what is only for the one at the console. That is for errors, so a value that `drip run` prints stays alone.
    fn say(&mut self, out: Out) {
        match out {
            Out::Log { text } => eprintln!("log: {text}"),
            Out::SpanBegan { task, name } => {
                (self.spans).began(task, name, (Instant::now(), self.made_up));
            }
            Out::SpanEnded { task } => {
                if let Some((name, (began, made_up))) = self.spans.ended(task) {
                    let time = began.elapsed() + (self.made_up - made_up);
                    eprintln!("span: {name} took {}", shown(time));
                }
            }
            out => {
                if let Out::Ended { task, .. } = out {
                    self.spans.gone(task);
                }
                self.outs.push(out);
            }
        }
    }
}

fn shown(time: Duration) -> String {
    let seconds = time.as_secs_f64();
    if seconds < 1.0 {
        format!("{:.1} ms", seconds * 1000.0)
    } else {
        format!("{seconds:.1} s")
    }
}

/// Starts an event of the app, and gives its task.
fn event(live: &mut Live<Vm>, said: &mut Said, scope: u64, start: u32) -> Option<u64> {
    let before = said.outs.len();
    live.event(said, scope, start, vec![]);
    match said.outs.get(before) {
        Some(Out::Began { task, .. }) => Some(*task),
        _ => None,
    }
}

/// What a phone does before each frame. The renderer for tests refuses what the one on the phone refuses.
fn draw(live: &mut Live<Vm>, said: &mut Said, window: &mut Window, meter: &mut Meter) {
    for _ in 0..4 {
        let (began, script) = (Instant::now(), profile::total().time);
        let drawn = live.present(said, &mut Letters);
        let good = drawn.and_then(|bytes| window.apply(&bytes));
        good.expect("the engine and the renderer know the same bytes");
        meter.layout += began
            .elapsed()
            .saturating_sub(profile::total().time - script);
        let mut passed = window.settle_marks();
        passed.extend(window.settle_pages());
        if passed.is_empty() {
            break;
        }
        for ev in passed {
            live.deliver(said, &ev)
                .expect("marks and pages belong to a scroll");
        }
    }
}

/// A step of a test that isn't over yet.
struct Begun {
    call: u64,
    what: String,
    at: Instant,
    script: profile::Total,
    layout: Duration,
    /// How many views were drawn before, and how many sources fetched.
    drawn: usize,
    fetched: usize,
}

/// Measures the steps of a test, for `drip profile`.
#[derive(Default)]
struct Meter {
    on: bool,
    layout: Duration,
    begun: Vec<Begun>,
}

impl Meter {
    fn begin(&mut self, live: &Live<Vm>, call: u64, what: String) {
        if self.on {
            self.begun.push(Begun {
                call,
                what,
                script: profile::total(),
                layout: self.layout,
                drawn: live.views.watch.as_ref().map_or(0, |it| it.drawn.len()),
                fetched: live.views.watch.as_ref().map_or(0, |it| it.fetched.len()),
                at: Instant::now(),
            });
        }
    }

    fn end(&mut self, live: &Live<Vm>, call: u64, seen: &mut Seen) {
        let Some(at) = self.begun.iter().position(|it| it.call == call) else {
            return;
        };
        let begun = self.begun.remove(at);
        let (time, script) = (begun.at.elapsed(), profile::total());
        let drawn = live.views.watch.iter().flat_map(|it| &it.drawn);
        let drawn = drawn
            .skip(begun.drawn)
            .map(|&(start, why)| why_drawn(&live.vm, start, why));
        let drawn = drawn.collect();
        let fetched = live.views.watch.iter().flat_map(|it| &it.fetched);
        let fetched = fetched.skip(begun.fetched).map(|it| {
            let name = live.vm.text(it.fetch);
            let name = name.strip_prefix(FETCH).unwrap_or(name);
            (in_file(name).into(), why_fetched(&live.vm, it))
        });
        let fetched = fetched.collect();
        seen.costs.get_or_insert_default().push(Cost {
            what: begun.what,
            time,
            script: script.time - begun.script.time,
            layout: self.layout - begun.layout,
            made: script.made - begun.script.made,
            drawn,
            fetched,
        });
    }
}

/// Before the name of a source, for the start that fetches it.
const FETCH: &str = "fetch ";

/// The name of a view, and why it was drawn.
pub fn why_drawn(vm: &Vm, start: u32, why: Why) -> (String, String) {
    let why = match why {
        Why::New => "it's new".into(),
        Why::Read(cell) => match vm.cell_name(cell) {
            Some(name) if matches!(cell, Cell::Field { .. }) => {
                format!("a `{}` that it reads changed", in_file(&name))
            }
            Some(name) => format!("`{}` changed", in_file(&name)),
            None => "something that it reads changed".into(),
        },
        Why::Inputs => "it gets other inputs".into(),
        Why::Again => "it can be seen again".into(),
    };
    // The block of a `list` has no name.
    let view = vm.text(start).strip_prefix("view ");
    (view.map_or("a row of a list", in_file).into(), why)
}

/// Why a source was fetched, and by which view.
pub fn why_fetched(vm: &Vm, it: &Fetched) -> String {
    let why = match it.why {
        WhyFetched::Empty => "it had no answer yet",
        WhyFetched::Failed => "the last fetch failed",
        WhyFetched::Late => "it's older than `fresh for`",
        WhyFetched::Expired => "`expire()` was called",
        WhyFetched::Refresh => "`refresh()` was called",
        WhyFetched::Get => "`get()` was called, and it had no answer that isn't old",
        WhyFetched::Apart => "its connection had ended",
    };
    // The last view of the app itself, because a `page` of the language says nothing.
    let views = it.shown.iter().rev();
    let mut views = views.filter_map(|&it| vm.text(it).strip_prefix("view "));
    let by = views.find_map(|it| it.split_once('.'));
    match (it.why, by) {
        (WhyFetched::Refresh | WhyFetched::Get, _) | (_, None) => why.into(),
        (_, Some((_, view))) => format!("`{view}` shows it, and {why}"),
    }
}

/// The starts that fetch a source, by their functions in the module.
pub fn fetches(module: &Checked) -> HashMap<usize, String> {
    let starts = module.starts.iter();
    let fetches = starts.filter(|it| it.name.starts_with(FETCH));
    fetches
        .map(|it| (it.func as usize, it.name.clone()))
        .collect()
}

/// What somebody who looks into an app wants to know of a call: what waits for it, and the source that is fetched with it.
pub struct Asker {
    pub places: Vec<(usize, usize)>,
    pub fetch: Option<(String, String)>,
}

impl Asker {
    /// A bug that nobody has heard of yet goes into `bugs`, because the interpreter tells its places in the same way.
    pub fn of(
        live: &mut Live<Vm>,
        call: u64,
        fetches: &HashMap<usize, String>,
        bugs: &mut Vec<(u64, Failure)>,
    ) -> Asker {
        bugs.extend(live.vm.failures());
        if let Some((task, _)) = live.asker(call) {
            let nothing = Failure {
                bug: Bug::Time,
                places: vec![],
            };
            live.vm.failed_beside(task, nothing);
        }
        let places = live.vm.failures().pop().map(|it| it.1.places);
        let places: Vec<(usize, usize)> = (places.iter().flatten())
            .map(|it| (it.func, it.at))
            .collect();
        let fetch = places.last().and_then(|it| fetches.get(&it.0));
        let fetch = fetch.and_then(|name| {
            let mut all = live.views.watch.iter().flat_map(|it| &it.fetched).rev();
            let last = all.find(|it| live.vm.text(it.fetch) == *name);
            Some((name[FETCH.len()..].into(), why_fetched(&live.vm, last?)))
        });
        Asker { places, fetch }
    }
}

/// What the app read from the phone since the last time, by the names of the states.
pub fn read_kept(live: &mut Live<Vm>) -> Vec<(String, Vec<Value>)> {
    let reads = live.saved().and_then(|it| it.reads.as_mut());
    let read = reads.map_or(vec![], |it| std::mem::take(&mut it.read));
    let there = read.into_iter().filter_map(|(first, kept)| {
        let state = live.vm.state_of(first)?.0;
        // What the engine keeps for a source has a name with a space, such as `main.stops old`.
        if state.name.contains(' ') {
            return None;
        }
        Some((state.name.clone(), whole(&kept?).unwrap_or_default()))
    });
    there.collect()
}

/// The values with their records in them. Nothing when one leads to itself, which no source can say.
pub fn whole(kept: &border::Kept) -> Option<Vec<Value>> {
    fn one(kept: &border::Kept, value: &Value, depth: usize) -> Option<Value> {
        if depth > 100 {
            return None;
        }
        let all = |items: &[Value]| -> Option<Vec<Value>> {
            items.iter().map(|it| one(kept, it, depth + 1)).collect()
        };
        Some(match value {
            Value::Kept(at) => Value::Record(all(kept.rows.get(*at as usize)?)?),
            Value::Record(fields) => Value::Record(all(fields)?),
            Value::List(items) => Value::List(all(items)?),
            Value::Map(entries) => {
                let (names, values): (Vec<Value>, Vec<Value>) = entries.iter().cloned().unzip();
                Value::Map(names.into_iter().zip(all(&values)?).collect())
            }
            value => value.clone(),
        })
    }
    kept.values.iter().map(|it| one(kept, it, 0)).collect()
}

/// Before the name of a `saved` that the app read from the phone, among what it asked for.
pub const KEPT: &str = "kept ";

/// A name without its file, as it's written there.
pub fn in_file(name: &str) -> &str {
    name.split_once('.').map_or(name, |it| it.1)
}

/// A `press`, a `press_long` or a `write` as the test has it, without what is private on the screen or goes into a private field.
fn step(live: &Live<Vm>, window: &Window, name: &str, what: &str, by: &str) -> String {
    let is_private = |node| live.views.way_of(node).is_private();
    let shown = |text: &str| {
        let texts = window.texts();
        match texts.iter().any(|it| it.1 == text && is_private(it.0)) {
            true => "private".into(),
            false => quoted(text),
        }
    };
    let field = window.field(by, |node| live.views.parent(node));
    let what = match name {
        "write" if field.is_some_and(is_private) => "private".into(),
        "write" => quoted(what),
        _ => shown(what),
    };
    match by {
        "" => format!("{name}({what})"),
        by => format!("{name}({what}, by: {})", shown(by)),
    }
}

/// The start of an app isn't a call.
const MAIN: u64 = u64::MAX;

/// What a test asked of its screen, which gets its answer when nothing else is due now.
enum Asked {
    Shows(String),
    Visible(String),
    /// Whether there was something to press or to write into.
    Found(bool),
    Drawn,
    /// `main` came to its end and gave this. What it opened may still begin something.
    Started(Vec<Value>),
}

/// What looks at an app when its run is over.
type AtEnd<'a> = &'a mut dyn FnMut(&mut Live<Vm>, &Window);

/// Somebody who looks at the app while it runs.
#[derive(Default)]
pub struct Eyes<'a> {
    pub end: Option<AtEnd<'a>>,
    /// After each step of a test, such as a tap with all that came of it.
    pub step: Option<&'a mut dyn FnMut(&mut Stage)>,
}

/// The screen after a step of a test, which can be drawn on other phones too. Only the command does that, and not the tests of the compiler,
/// which have this file too.
#[allow(dead_code)]
pub struct Stage<'a> {
    pub live: &'a mut Live<Vm>,
    pub window: &'a mut Window,
    said: &'a mut Said,
    /// What the phone of the test says about its window, and the language that the app is in.
    own: (&'a [u8], &'a str),
    /// The starts by which the app hears that the phone has another language. Only an app with translations has them.
    hears: &'a [u32],
}

#[allow(dead_code)]
impl Stage<'_> {
    /// Draws the screen on another phone. The app stays as it is, but what it begins because of that begins.
    pub fn on(&mut self, window: &[u8], language: &str) {
        self.live
            .deliver(self.said, window)
            .expect("a window has a size");
        if !self.hears.is_empty() {
            let before = self.said.outs.len();
            self.live
                .happened(self.said, "App.active", self.hears, vec![]);
            let asks = self.said.outs[before..].iter().position(|out| {
                matches!(out, Out::Start { effect, .. } if self.live.vm.text(*effect) == LANGUAGE)
            });
            if let Some(at) = asks
                && let Out::Start { call, .. } = self.said.outs.remove(before + at)
            {
                let language = Value::List(vec![Value::Text(language.into())]);
                self.live.answer(self.said, call, vec![language]);
            }
        }
        draw(self.live, self.said, self.window, &mut Meter::default());
    }

    /// The phone of the test again.
    pub fn back(&mut self) {
        let (window, language) = self.own;
        let (window, language) = (window.to_vec(), language.to_string());
        self.on(&window, &language);
    }
}

/// By this the app asks the phone for its language.
const LANGUAGE: &str = "Phone.language";

/// What the last drawing left on the screen.
fn see(live: &mut Live<Vm>, window: &Window, seen: &mut Seen, eyes: &mut Eyes) {
    if let Some(end) = &mut eyes.end {
        end(live, window);
    }
    if seen.costs.is_some() {
        let spent = live.vm.spent().into_iter();
        seen.spent = spent
            .map(|it| (it.place.func, it.place.at, it.time, it.times))
            .collect();
    }
    show(&live.views, window, seen);
}

/// Looks at the last screen on other phones. The test is over, so what a view does because of that counts no more.
fn fit(live: &mut Live<Vm>, said: &mut Said, window: &mut Window, seen: &mut Seen) {
    if !seen.fits || live.is_blank() {
        return;
    }
    for (at, phone) in PHONES.iter().enumerate() {
        live.deliver(said, &Window::of_phone(phone))
            .expect("a window has a size");
        draw(live, said, window, &mut Meter::default());
        for (node, over, below) in window.cut(phone.size) {
            let texts = window.texts_in(node).into_iter().next();
            seen.cuts.push(Cut {
                phone: at,
                sites: live.views.sites(node),
                text: texts.map(|(of, text)| (text, live.views.sites(of))),
                over,
                below,
            });
        }
    }
}

/// What a window shows now.
pub fn show(views: &Views, window: &Window, seen: &mut Seen) {
    let texts = |found: Vec<(u32, String)>| {
        let with_sites = |(node, text)| Text {
            text,
            sites: views.sites(node),
        };
        found.into_iter().map(with_sites).collect()
    };
    // The window itself is always there.
    if window.screen.nodes.len() > 1 {
        seen.texts = Some(texts(window.texts()));
    }
    if let Some(missed) = &mut seen.missed {
        missed.among = texts(window.finds(missed.types));
    }
    if seen.want != Want::Texts {
        let sites = |part: Part| {
            let of_text = part.text.as_ref().map(|it| views.sites(it.0));
            let own = views.sites(part.node);
            (part, own, of_text.unwrap_or_default())
        };
        seen.parts = window.parts().into_iter().map(sites).collect();
    }
}

/// `start` is the name of a start that tells what it gave.
pub fn run(module: Checked, start: &str, limits: Limits, time: &mut impl Time) -> Outcome {
    let mut now = Duration::ZERO;
    once(
        module,
        start,
        limits,
        time,
        &mut now,
        Kept {
            saved: None,
            channel: &mut None,
            group: &mut None,
            moments: &mut Vec::new(),
        },
        (&mut Seen::default(), Eyes::default()),
    )
}

/// Runs a test, and says what the screen showed at its end. Each `earlier { }` comes first, with an app of its own that finds what the one
/// before saved. The time goes on through all of them.
#[allow(dead_code)]
pub fn run_test(
    module: &Checked,
    earlier: &[String],
    start: &str,
    limits: Limits,
    time: &mut impl Time,
    seen: &mut Seen,
    eyes: Eyes,
) -> Outcome {
    let files = Pretend::new(0);
    let open = || {
        Saved::in_memory(&files, ToyVault::new(1))
            .expect("memory has no trouble and the files are whole")
    };
    let mut now = Duration::ZERO;
    let mut channel = None;
    let mut group = None;
    let mut moments = Vec::new();
    for start in earlier {
        let outcome = once(
            module.clone(),
            start,
            limits,
            time,
            &mut now,
            Kept {
                saved: Some(open()),
                channel: &mut channel,
                group: &mut group,
                moments: &mut moments,
            },
            (seen, Eyes::default()),
        );
        // It gives a report only when something was wrong.
        if !matches!(&outcome, Outcome::Gave(results) if matches!(**results, [Value::Nil])) {
            return outcome;
        }
        *seen = Seen {
            want: seen.want,
            fits: seen.fits,
            looks: seen.looks,
            costs: seen.costs.is_some().then(Vec::new),
            ..Seen::default()
        };
        take_older(&mut open(), OLDER).expect("it had room for the same values");
    }
    let kept = Kept {
        saved: (!earlier.is_empty()).then(open),
        channel: &mut channel,
        group: &mut group,
        moments: &mut moments,
    };
    once(
        module.clone(),
        start,
        limits,
        time,
        &mut now,
        kept,
        (seen, eyes),
    )
}

/// A word of the app that has a time, such as `job Sync(every: 2h) { }` or `job Digest(at: 8h) { }`. The names of its fields say so, because
/// the record belongs to the plugin. On a phone the native half of that plugin reads the same fields.
struct Due {
    word: Word,
    start: u32,
    again: Option<Again>,
    at: Duration,
}

#[derive(Clone, Copy)]
enum Again {
    Every(Duration),
    /// A time of the day. The days of a test begin in London.
    Daily(Duration),
}

const DAY: Duration = Duration::from_secs(24 * 60 * 60);
/// How long a phone waits before it tries once more, and at most after many times.
const AGAIN: Duration = Duration::from_secs(30);
const AT_MOST: Duration = Duration::from_secs(5 * 60 * 60);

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

/// The jobs in a test, which `Clock.move` runs when they are due. One at a time, as on a phone.
struct Jobs<'a> {
    all: Vec<Due>,
    /// The moments from `Clock.wake`, each with the name of its word and how often it failed.
    moments: &'a mut Vec<(String, Duration, u32)>,
    /// Those of the last moment, one for each open scope.
    waiting: Vec<(u64, u32)>,
    /// The last moment.
    last: Option<(String, u32)>,
    /// The task of the one that runs.
    runs: Option<u64>,
}

impl Jobs<'_> {
    /// Those in a scope are there as long as it's open. Each counts from when it came.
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

    /// What `Clock.wake` says.
    fn wake(&mut self, name: &str, at: Option<Duration>) {
        self.moments.retain(|it| it.0 != name);
        self.moments.extend(at.map(|at| (name.into(), at, 0)));
    }

    /// The moment of the one that is due first until then.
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

    /// The scope and the start of the one that [`Jobs::next`] meant, now that it's time.
    fn take(&mut self, clock: i64, now: Duration) -> Option<(u64, u32)> {
        if self.waiting.is_empty() {
            self.last = None;
            let mut dues = self.all.iter_mut();
            if let Some(due) = dues.find(|due| due.again.is_some() && due.at <= now) {
                // On a phone that slept too, it runs once for all the times that it missed.
                due.at = due.again.map_or(now, |it| it.after(clock, now));
                let name = &due.word.name;
                // This is the next try too, if the last turn failed.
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

    /// The one that runs says that it failed, so it's tried again.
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

/// The workers of an app that has some.
struct Beside {
    module: Arc<Checked>,
    workers: Workers,
    waits: BTreeSet<u64>,
    came: HashMap<u64, Done>,
    hears: mpsc::Receiver<Done>,
}

impl Beside {
    fn new(module: Arc<Checked>, limits: Limits) -> Self {
        let (tells, hears) = mpsc::channel();
        // Nobody hears of what ends after the test.
        let sink = Arc::new(move |done| _ = tells.send(done));
        let config = Config::for_app(limits, module.settings);
        Self {
            module,
            workers: Workers::new(config, sink),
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

    /// The one that was asked first, also when another one is done before, so that a test always goes the same way.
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
}

/// Something that nobody waits for.
pub fn told(name: impl Into<String>, inputs: &[Value], at: Duration) -> Told {
    Told {
        name: name.into(),
        inputs: inputs.to_vec(),
        at,
        came: Came::Told,
        places: vec![],
        fetch: None,
        gave: vec![],
    }
}

/// A bug in what gives a state its first value, or in what makes a `saved` from one of another type.
fn is_bad_start(out: &Out) -> bool {
    matches!(out, Out::BadFirst | Out::BadTurn { .. })
}

/// What the phone still has from the start before.
struct Kept<'a> {
    /// The phone keeps planned wakeups and their retry counts across starts.
    moments: &'a mut Vec<(String, Duration, u32)>,
    saved: Option<Saved>,
    /// What `Updates.join` said.
    channel: &'a mut Option<String>,
    /// What `Updates.set_group` said.
    group: &'a mut Option<String>,
}

/// What `calls(..)` gives for the clock or a random number.
pub(crate) fn reads(host: &Host, name: &str) -> Value {
    let now = name.strip_prefix(READS).and_then(Now::named);
    Value::Int(now.map_or(0, |now| host.reads(now) as i64))
}

/// Runs one start of an app.
fn once(
    module: Checked,
    start: &str,
    limits: Limits,
    time: &mut impl Time,
    now: &mut Duration,
    mut kept: Kept,
    (seen, mut eyes): (&mut Seen, Eyes),
) -> Outcome {
    if let Some(saved) = kept.saved.as_mut().filter(|_| seen.looks) {
        saved.reads = Some(Reads::default());
    }
    let mut pressure = pressure::Pressure::new(module.settings);
    let fetches = fetches(&module);
    // An app that is looked into waits for the number of each answer.
    let numbers = |it: &drip_code::Effect| it.name.starts_with(ANSWERED) && !it.results.is_empty();
    let numbers = module.effects.iter().any(numbers);
    let mut bugs = vec![];
    let mut said = Said {
        made_up: time.made_up(*now),
        ..Said::default()
    };
    let kinds = module.scopes.clone();
    let hears: Vec<String> = (module.starts.iter().map(|it| it.name.clone()))
        .filter(|name| heard(name).is_some())
        .collect();
    let mut beside = workers::module(&module).map(|it| Beside::new(it, limits));
    let host = Host::new(time.now(*now), 0);
    let mut live = Live::with_host(Vm::empty(limits), module, kept.saved, host, &mut said);
    live.views.warn_canvas = true;
    live.views.warn_shared = true;
    live.views.warn_scroll = true;
    live.views.warn_shaders = true;
    let start = live.vm.name(start);
    let mut meter = Meter {
        on: seen.costs.is_some(),
        ..Meter::default()
    };
    if meter.on {
        live.views.watch = Some(Watch::default());
    }
    if seen.want == Want::Start {
        meter.begin(&live, MAIN, "main()".into());
    }
    let mut own = None;
    if !said.outs.iter().any(is_bad_start) {
        live.tick(&mut said, time.now(*now));
        own = event(&mut live, &mut said, APP, start);
    }
    // Time only goes on while everything waits, so the order never depends on how fast this computer is.
    let mut timers = Timers::default();
    let mut moving: Option<(u64, i64)> = None;
    // The calls of `event { }` with the task of each, and whether that came to its end.
    let mut events: HashMap<u64, (u64, bool)> = HashMap::new();
    let mut asked: HashMap<u64, Asked> = HashMap::new();
    // Stand-in tasks paused on `test_wait(name)` until a test calls `test_wake(name)`.
    let mut waiting: Vec<(u64, String)> = Vec::new();
    // What a test answers, with its place in `seen`, and how many answers came.
    let mut answers: HashMap<u64, usize> = HashMap::new();
    let mut answered = 0;
    let mut scopes: HashMap<u64, String> = HashMap::new();
    let mut window = Window::default();
    window.screen.now = *now;
    let mut jobs = Jobs {
        moments: kept.moments,
        all: Vec::new(),
        waiting: Vec::new(),
        last: None,
        runs: None,
    };
    // `drip run` has no clock that moves.
    if seen.want != Want::Start {
        jobs.look(&mut live, &mut said, time.now(*now), *now);
    }
    // The window that the test has now, and the language that it picked.
    let mut phone = Window::begins();
    let mut language = ORIGINAL.to_string();
    let hears_language = |it: &&String| {
        it.starts_with(drip_code::needs::LANGUAGE_ON) && it.ends_with(" App.active(nil)")
    };
    let hears_language = hears.iter().filter(hears_language);
    let hears_language: Vec<u32> = hears_language.map(|it| live.vm.name(it)).collect();
    live.deliver(&mut said, &phone)
        .expect("a window has a size");
    loop {
        while live.draw_still(&mut said, Some(&mut Letters)) {}
        settle_pressure(&mut pressure, &mut live, &mut said, &hears, |why| {
            eprintln!("{why}")
        });
        let out = std::mem::take(&mut said.outs);
        // Also one in something else that ran because of it, such as an `on change`.
        let bug = |out: &Out| is_bad_start(out) || matches!(out, Out::Ended { end: End::Bug, .. });
        if out.iter().any(bug) {
            see(&mut live, &window, seen, &mut eyes);
            // The first one may have led to the others. There is none when a closed scope is used.
            bugs.extend(live.vm.failures());
            return bugs
                .into_iter()
                .next()
                .map_or(Outcome::Stopped, |it| Outcome::Bug(it.1));
        }
        // An answer that can't be used any more. What came with it in the same moment says why.
        let undone = out.iter().any(|it| {
            matches!(
                it,
                Out::Ended {
                    end: End::Undone,
                    ..
                }
            )
        });
        let closed = out.iter().find_map(|it| match it {
            Out::Closed { scope } => scopes.remove(scope),
            _ => None,
        });
        // Views and the places of a source are scopes too, but not for whoever wrote the app.
        for (scope, kind) in live.scopes() {
            let kind = (kind as usize).checked_sub(1).map(|at| &kinds[at]);
            if let Some(kind) = kind.filter(|it| !it.many) {
                scopes.entry(scope).or_insert_with(|| kind.name.clone());
            }
        }
        if seen.looks {
            for (name, gave) in read_kept(&mut live) {
                seen.asked.push(Told {
                    gave,
                    ..told(KEPT.to_string() + &name, &[], *now)
                });
            }
        }
        for out in out {
            match &out {
                Out::Start {
                    call,
                    effect,
                    inputs,
                } => {
                    if let ("Clock.move", [Value::Int(time)]) = (live.vm.text(*effect), &**inputs) {
                        moving = Some((*call, *time));
                        meter.begin(&live, *call, format!("Clock.move({})", duration(*time)));
                    }
                }
                Out::Cancel { call } => {
                    if moving.is_some_and(|(id, _)| id == *call) {
                        moving = None;
                    }
                    waiting.retain(|(id, _)| id != call);
                    if let Some(beside) = &mut beside {
                        beside.cancel(*call);
                    }
                    if let Some(at) = answers.remove(call) {
                        let why = match &closed {
                            _ if undone => Some("an `else undo` ended its event".into()),
                            Some(scope) => Some(format!("`{}` closed", in_file(scope))),
                            None => None,
                        };
                        seen.asked[at].came = Came::Dropped(*now, why);
                    }
                }
                Out::Tell { effect, inputs } if live.vm.text(*effect) == WAKE => {
                    if let [Value::Text(name), Value::Bool(there), Value::Int(at)] = &**inputs {
                        let left = u64::try_from(at - time.now(*now)).unwrap_or(0);
                        let at = there.then(|| *now + Duration::from_millis(left));
                        jobs.wake(name, at);
                    }
                }
                Out::Tell { effect, inputs } => {
                    let effect_name = live.vm.text(*effect);
                    if let Some(name @ ("Memory.limit" | "Memory.warn_at")) =
                        effect_name.strip_prefix(TELL)
                    {
                        let name = name.to_owned();
                        pressure.change(&mut live, &name, inputs, |why| eprintln!("{why}"));
                        continue;
                    }
                    let name = effect_name.strip_prefix(TELL);
                    if let Some(name) = name.filter(|it| it.starts_with(ANSWERED)) {
                        seen.asked.push(told(name, inputs, *now));
                    } else if let Some(name) = name
                        && name.starts_with(CAME)
                        && let [Value::Int(at), gave @ ..] = &**inputs
                    {
                        seen.asked[*at as usize].gave = gave.to_vec();
                    }
                }
                _ => {}
            }
            if timers.hear(&live.vm, &out, *now) {
                continue;
            }
            match out {
                Out::Opened { .. } | Out::Closed { .. } if seen.want != Want::Start => {
                    jobs.look(&mut live, &mut said, time.now(*now), *now);
                }
                Out::Ended { task, .. } if jobs.runs == Some(task) => jobs.runs = None,
                Out::Ended { task, .. } if own == Some(task) => return Outcome::Stopped,
                Out::Ended { task, end } => {
                    let event = events.values_mut().find(|it| it.0 == task);
                    if let Some(event) = event {
                        event.1 = end == End::Done;
                    }
                }
                Out::Start {
                    call,
                    effect,
                    inputs,
                } => match (live.vm.text(effect), &*inputs) {
                    (GAVE, _) if seen.want == Want::Start => {
                        draw(&mut live, &mut said, &mut window, &mut meter);
                        asked.insert(call, Asked::Started(inputs));
                        timers.quiet(call, *now);
                    }
                    (GAVE, _) => {
                        // Its last lines may have changed something, and nobody looked since.
                        if seen.want == Want::Screen || !live.is_blank() {
                            draw(&mut live, &mut said, &mut window, &mut meter);
                        }
                        see(&mut live, &window, seen, &mut eyes);
                        // The app may be closed now, and what it did is saved.
                        live.answer(&mut said, call, vec![]);
                        if let Some(files) = live.saved() {
                            files.flush().expect("memory has no trouble");
                        }
                        fit(&mut live, &mut said, &mut window, seen);
                        return Outcome::Gave(inputs);
                    }
                    // A job is over.
                    (how @ ("word.done" | "word.failed"), _) => {
                        if how == "word.failed" {
                            jobs.failed(*now);
                        }
                        live.answer(&mut said, call, vec![]);
                    }
                    (name @ ("Bounds.number" | "Bounds.string"), _) => {
                        let value =
                            pressure.bound(name, &inputs, live.settings, |why| eprintln!("{why}"));
                        live.answer(&mut said, call, vec![value]);
                    }
                    ("Memory.used", _) => {
                        let used = Value::Int(live.vm.used() as i64);
                        live.answer(&mut said, call, vec![used]);
                    }
                    (name, _) if name.starts_with(READS) => {
                        let reads = reads(&live.host, name);
                        live.answer(&mut said, call, vec![reads]);
                    }
                    // This computer has no language to say.
                    (LANGUAGE | "Phone.zone", _) => {
                        if let [Value::Text(pick), ..] = &*inputs
                            && !pick.is_empty()
                        {
                            language.clone_from(pick);
                        }
                        live.answer(&mut said, call, vec![Value::List(vec![])]);
                    }
                    // `.Nothing`, and the places of what the others hold.
                    ("Updates.check", _) => {
                        let empty = Value::Text(String::new());
                        let nothing = vec![
                            Value::Int(0),
                            Value::Num(0.0),
                            Value::Int(0),
                            empty,
                            Value::Nil,
                        ];
                        live.answer(&mut said, call, nothing);
                    }
                    // As on a phone, but nothing is asked.
                    ("Updates.channel", _) => {
                        let joined = kept.channel.clone().map_or(Value::Nil, Value::Text);
                        live.answer(&mut said, call, vec![joined]);
                    }
                    ("Updates.join", [name]) => {
                        match name {
                            Value::Text(name) if drip_engine::release::is_channel(name) => {
                                *kept.channel = Some(name.clone());
                            }
                            Value::Nil => *kept.channel = None,
                            _ => {}
                        }
                        live.answer(&mut said, call, vec![]);
                    }
                    ("Updates.group", _) => {
                        let current = kept.group.clone().map_or(Value::Nil, Value::Text);
                        live.answer(&mut said, call, vec![current]);
                    }
                    ("Updates.set_group", [name]) => {
                        match name {
                            Value::Text(name) => {
                                let lowered = name.to_ascii_lowercase();
                                if drip_engine::release::is_group(&lowered) {
                                    *kept.group = Some(lowered);
                                }
                            }
                            Value::Nil => *kept.group = None,
                            _ => {}
                        }
                        live.answer(&mut said, call, vec![]);
                    }
                    // On a phone the next release would run now.
                    ("Updates.restart", _) => {}
                    (name, [Value::Int(time), inputs @ ..]) if name.starts_with(ANSWERED) => {
                        timers.after(call, *time, *now);
                        answers.insert(call, seen.asked.len());
                        seen.asked.push(Told {
                            came: Came::Not,
                            ..told(name, inputs, *now)
                        });
                        if seen.looks {
                            let asker = Asker::of(&mut live, call, &fetches, &mut bugs);
                            let last = seen.asked.last_mut().expect("it was just added");
                            (last.places, last.fetch) = (asker.places, asker.fetch);
                        }
                    }
                    ("screen.press_back", _) => {
                        draw(&mut live, &mut said, &mut window, &mut meter);
                        meter.begin(&live, call, "press_back()".into());
                        live.deliver(&mut said, &[8]).expect("it's an event");
                        asked.insert(call, Asked::Drawn);
                        timers.quiet(call, *now);
                    }
                    ("screen.drawn", _) => {
                        meter.begin(&live, call, "open".into());
                        draw(&mut live, &mut said, &mut window, &mut meter);
                        asked.insert(call, Asked::Drawn);
                        timers.quiet(call, *now);
                    }
                    ("screen.resize", [Value::Int(width)]) => {
                        let width = i32::try_from(*width).unwrap_or(0).clamp(1, 10_000);
                        meter.begin(&live, call, format!("resize({width})"));
                        phone = Window::sized(width);
                        live.deliver(&mut said, &phone)
                            .expect("a window has a size");
                        draw(&mut live, &mut said, &mut window, &mut meter);
                        asked.insert(call, Asked::Drawn);
                        timers.quiet(call, *now);
                    }
                    ("screen.shows", [Value::Text(what)]) => {
                        draw(&mut live, &mut said, &mut window, &mut meter);
                        asked.insert(call, Asked::Shows(what.clone()));
                        timers.quiet(call, *now);
                    }
                    ("screen.visible", [Value::Text(what)]) => {
                        draw(&mut live, &mut said, &mut window, &mut meter);
                        asked.insert(call, Asked::Visible(what.clone()));
                        timers.quiet(call, *now);
                    }
                    (
                        does @ ("screen.press" | "screen.press_long" | "screen.write"),
                        [Value::Text(what), Value::Text(by)],
                    ) => {
                        let types = does == "screen.write";
                        let long = does == "screen.press_long";
                        draw(&mut live, &mut said, &mut window, &mut meter);
                        if meter.on {
                            let name = match (types, long) {
                                (true, _) => "write",
                                (_, true) => "press_long",
                                _ => "press",
                            };
                            let step = step(&live, &window, name, what, by);
                            meter.begin(&live, call, step);
                        }
                        let parent = |node| live.views.parent(node);
                        let events = if types {
                            window.write(what, by, parent)
                        } else if long {
                            window.press_long(what, by, parent).map(|it| vec![it])
                        } else {
                            window.press(what, by, parent).map(|event| vec![event])
                        };
                        for event in events.iter().flatten() {
                            live.deliver(&mut said, event).expect("it's there");
                        }
                        if events.is_none() {
                            seen.missed = Some(Missed {
                                types,
                                what: what.clone(),
                                by: by.clone(),
                                among: vec![],
                            });
                        }
                        asked.insert(call, Asked::Found(events.is_some()));
                        timers.quiet(call, *now);
                    }
                    (EVENT, _) => {
                        meter.begin(&live, call, "event { }".into());
                        let start = live.vm.name(EVENT);
                        if let Some(task) = event(&mut live, &mut said, APP, start) {
                            events.insert(call, (task, false));
                        }
                        timers.quiet(call, *now);
                    }
                    ("test.wait", [Value::Text(name)]) => {
                        waiting.push((call, name.clone()));
                    }
                    ("test.wake", [Value::Text(name)]) => {
                        let mut woken = Vec::new();
                        waiting.retain(|(id, tag)| {
                            if tag == name {
                                woken.push(*id);
                                false
                            } else {
                                true
                            }
                        });
                        for waiter in woken {
                            live.answer(&mut said, waiter, vec![]);
                        }
                        timers.quiet(call, *now);
                    }
                    (name, _) if name.starts_with(HAPPEN) => {
                        let event = name[HAPPEN.len()..].to_string();
                        meter.begin(&live, call, format!("happen({})", in_file(&event)));
                        let starts = hears.iter().filter(|it| heard(it) == Some(&event));
                        let starts: Vec<u32> = starts.map(|it| live.vm.name(it)).collect();
                        live.happened(&mut said, &event, &starts, inputs);
                        timers.quiet(call, *now);
                    }
                    (name, _) if seen.want == Want::Start => {
                        let name = without_hosts(name).0.to_string();
                        if seen.looks {
                            let asker = Asker::of(&mut live, call, &fetches, &mut bugs);
                            seen.asked.push(Told {
                                came: Came::Not,
                                places: asker.places,
                                fetch: asker.fetch,
                                ..told(&*name, &inputs, *now)
                            });
                        }
                        seen.waits.push(name);
                    }
                    (name, _) => return Outcome::Needs(without_hosts(name).0.into()),
                },
                Out::Work {
                    call,
                    effect,
                    inputs,
                } => {
                    let name = live.vm.text(effect);
                    let beside = beside.as_mut().expect("its start is in the module");
                    beside.start(call, without_hosts(name).0, inputs);
                }
                _ => {}
            }
        }
        if !said.outs.is_empty() || pressure.due(&mut live) {
            continue;
        }
        // Workers take no time of the clock.
        if let Some(done) = beside.as_mut().and_then(Beside::next) {
            for line in done.lines {
                match line {
                    Line::Log(text) => said.say(Out::Log { text }),
                    Line::Took(name, time) => eprintln!("span: {name} took {}", shown(time)),
                }
            }
            if done.left_out > 0 {
                eprintln!("{} more lines of `log` and `span`", done.left_out);
            }
            match done.result {
                Ok(results) => live.answer_packed(&mut said, done.call, *results),
                Err(failure) => {
                    if let Some((task, _)) = live.asker(done.call) {
                        live.vm.failed_beside(task, failure);
                    }
                    live.failed(&mut said, done.call);
                }
            }
            continue;
        }
        let Some(next) = timers.next() else {
            see(&mut live, &window, seen, &mut eyes);
            fit(&mut live, &mut said, &mut window, seen);
            return Outcome::Stopped;
        };
        let due = jobs.next(*now, next.max(*now));
        let next = due.unwrap_or(next);
        // A phone draws before time goes on. What is new then may begin something, such as a fetch.
        if next > *now && seen.want != Want::Start && !live.is_blank() {
            draw(&mut live, &mut said, &mut window, &mut meter);
            if !said.outs.is_empty() {
                continue;
            }
        }
        // What the engine does by itself comes first, such as an `on every` in a view, or a source that is old now.
        let clock = time.now(*now);
        let tick = live.next_tick().filter(|&at| at > clock);
        let tick = tick.map(|at| *now + Duration::from_millis((at - clock) as u64));
        if let Some(tick) = tick.filter(|&at| at <= next) {
            if !time.sleep(tick - *now) {
                let by = moving.filter(|_| live.has_view_every()).map(|(_, by)| by);
                return Outcome::TooLong(by);
            }
            *now = tick;
            window.screen.now = *now;
            said.made_up = time.made_up(*now);
            live.tick(&mut said, time.now(*now));
            // An `on` of a view runs while it's drawn.
            draw(&mut live, &mut said, &mut window, &mut meter);
            continue;
        }
        if !time.sleep(next.saturating_sub(*now)) {
            let by = moving.filter(|_| timers.has_every()).map(|(_, by)| by);
            return Outcome::TooLong(by);
        }
        *now = next.max(*now);
        window.screen.now = *now;
        said.made_up = time.made_up(*now);
        live.tick(&mut said, time.now(*now));
        if due.is_some() {
            if let Some((scope, start)) = jobs.take(time.now(*now), *now) {
                jobs.runs = event(&mut live, &mut said, scope, start);
            }
            continue;
        }
        let call = timers.over(*now).expect("it was due next");
        if moving.is_some_and(|(id, _)| id == call) {
            moving = None;
        }
        if asked.contains_key(&call) {
            draw(&mut live, &mut said, &mut window, &mut meter);
            // What it shows now may have begun something, such as a fetch.
            if !said.outs.is_empty() {
                timers.quiet(call, *now);
                continue;
            }
        }
        meter.end(&live, call, seen);
        if let Some(step) = &mut eyes.step
            && !live.is_blank()
            && (asked.contains_key(&call) || events.contains_key(&call))
        {
            draw(&mut live, &mut said, &mut window, &mut meter);
            step(&mut Stage {
                live: &mut live,
                window: &mut window,
                said: &mut said,
                own: (&phone, &language),
                hears: &hears_language,
            });
        }
        let came = answers.remove(&call);
        if let Some(at) = came {
            seen.asked[at].came = Came::Answered(*now, answered);
            answered += 1;
        }
        let results = match (events.remove(&call), asked.remove(&call)) {
            (Some((_, done)), _) => vec![Value::Bool(done)],
            (_, Some(Asked::Shows(what))) => vec![Value::Bool(window.shows(&what))],
            (_, Some(Asked::Visible(what))) => vec![Value::Bool(window.visible(&what))],
            (_, Some(Asked::Found(good))) => vec![Value::Bool(good)],
            (_, Some(Asked::Started(results))) => {
                meter.end(&live, MAIN, seen);
                see(&mut live, &window, seen, &mut eyes);
                fit(&mut live, &mut said, &mut window, seen);
                return Outcome::Gave(results);
            }
            // The test says with this number what the answer gave.
            _ => came
                .filter(|_| numbers)
                .map_or(vec![], |at| vec![Value::Int(at as i64)]),
        };
        live.answer(&mut said, call, results);
    }
}

/// Finish one cleanup pass before delivering a warning as a separate event.
pub fn settle_pressure(
    pressure: &mut pressure::Pressure,
    live: &mut Live<Vm>,
    said: &mut impl Outside,
    hears: &[String],
    mut say: impl FnMut(&str),
) {
    pressure.sample(&live.vm);
    if pressure.due(live) {
        loop {
            let (more, high) = pressure.clean(live, said, 1000, &mut say);
            if let Some(high) = high {
                say(&high.message());
                let names = hears.iter().filter(|it| heard(it) == Some(high.event));
                let starts: Vec<_> = names.map(|it| live.vm.name(it)).collect();
                live.happened(said, high.event, &starts, high.inputs());
                break;
            }
            if !more {
                break;
            }
        }
    }
}
