//! `drip replay`: goes through what a user did, with the engine and the app of a phone. `docs/replay.md` says how.

mod read;
mod test;

use crate::app::App as Files;
use crate::live::{Asker, KEPT, fetches, show, told, whole, why_drawn};
use crate::look::{Sight, wanted};
use crate::native::can;
use crate::run::{built_for_phone, only, typed_for_phone};
use crate::seen;
use drip_android::app::{App, Now, load};
use drip_android::engine::Phone;
use drip_android::replay::values::Kinds;
use drip_android::replay::{EVENTS, Recorder, Replays, To};
use drip_android::values::{Job, News, Say};
use drip_code::Bug;
use drip_code::border::Value;
use drip_code::host::Rolled;
use drip_code::needs::without_hosts;
use drip_compiler::typed::App as Typed;
use drip_compiler::{Built, quoted};
use drip_engine::layout::{Id, Measure, WINDOW};
use drip_engine::live::{Watch, Way};
use drip_engine::release::sha256;
use drip_engine::saved::{Pretend, Reads, Saved, ToyVault};
use drip_engine::values::put_all;
use drip_engine::window::{Asked, Came, Cost, Letters, Seen, Window};
use drip_vm::{Failure, Place};
use read::{Recording, count, read, saved, typed, values};
use std::collections::HashMap;
use std::fmt::Write as _;
use std::time::Duration;

/// `drip replay report.txt app.drip`. With `until` it shows the screen after this step, and with `as_test` it writes a test.
pub fn replay(file: &str, app: &String, until: Option<usize>, as_test: bool) -> bool {
    let text = match std::fs::read_to_string(file) {
        Ok(text) => text,
        Err(error) => {
            eprintln!("{file}: {error}");
            return false;
        }
    };
    let recording = match read(&text) {
        Ok(recording) => recording,
        Err(why) => {
            eprintln!("{file}: {why}");
            return false;
        }
    };
    let steps: usize = recording.rounds.iter().map(|it| it.steps.len()).sum();
    if until.is_some_and(|it| it == 0 || it > steps) {
        eprintln!("{file}: It has the steps 1 to {steps}");
        return false;
    }
    let Some(files) = &only(app) else {
        return false;
    };
    let Some((typed, main)) = typed_for_phone(files) else {
        return false;
    };
    let has = |of, part| can(&typed, of, part);
    let has_asset = |path: &str| crate::assets::has(&files.folder, path);
    let Some(mut built) = built_for_phone(files, &typed, main, &has, &has_asset) else {
        return false;
    };
    let mut run = match Run::new(files, &built, &recording) {
        Ok(run) => run,
        Err(why) => {
            eprintln!("{file}: {why}");
            return false;
        }
    };
    run.goes(&recording, until);
    let (went, kinds) = (std::mem::take(&mut run.went), &run.kinds);
    if as_test {
        let is_same = run.is_same;
        print!(
            "{}",
            test::write(files, &typed, &mut built, kinds, &recording, &went, is_same)
        );
        return true;
    }
    if !run.is_same {
        println!(
            "Another version of the app wrote this down, of release {}, so it may differ\n",
            recording.release
        );
    }
    if until.is_some() {
        let last = went.last().expect("it has this step");
        print!("{}", list(std::slice::from_ref(last)));
        println!();
        print!("{}", seen::screen(files, &built, &run.sees()));
    } else {
        print!("{}", list(&went));
    }
    let lines = built.lines(&files.shown());
    for it in &went {
        let bugs = it.did.iter().filter_map(|it| it.strip_prefix("bug "));
        for bug in bugs {
            println!("\nThe bug at step {}:", it.number);
            crate::paint::put(lines.explain(bug).unwrap_or_default());
        }
    }
    if let Some(why) = &run.ends {
        println!("\nIt ends there: {why}");
    }
    if let Some((number, why)) = &run.differs {
        println!("\nFrom step {number} on it isn't the same as on the phone: {why}");
        if run.is_same {
            println!(
                "It's the same version, so it comes from something that was hidden, or from the letters: they have another size here, and a list can show other rows"
            );
        }
    }
    if recording.is_full && until.is_none() {
        println!("\nThe rest is missing, because it got too large");
        if !recording.newest.is_empty() {
            println!("These are the newest lines, which a replay can't go through:\n");
            recording.newest.iter().for_each(|it| println!("{it}"));
        }
    }
    true
}

/// What `drip look` shows: the app with its types, as it was built, what happened, what is there at the end, and what else to say.
pub type Shows<'a> =
    &'a mut dyn FnMut(&Typed, &mut Built, Seen, Option<Sight>, Option<String>) -> bool;

/// Goes through a recording for `drip look`, up to a step or to its end.
pub fn look(file: &str, app: &Files, until: Option<usize>, shows: Shows) -> bool {
    let read = std::fs::read_to_string(file).map_err(|error| error.to_string());
    let recording = match read.and_then(|text| read::read(&text)) {
        Ok(recording) => recording,
        Err(why) => {
            eprintln!("{file}: {why}");
            return false;
        }
    };
    let steps: usize = recording.rounds.iter().map(|it| it.steps.len()).sum();
    if until.is_some_and(|it| it == 0 || it > steps) {
        eprintln!("{file}: It has the steps 1 to {steps}");
        return false;
    }
    let Some((mut typed, main)) = typed_for_phone(app) else {
        return false;
    };
    // The same module as on the phone says whether it is that one.
    let sha = {
        let has = |of, part| can(&typed, of, part);
        let has_asset = |path: &str| crate::assets::has(&app.folder, path);
        let Some(built) = built_for_phone(app, &typed, main, &has, &has_asset) else {
            return false;
        };
        sha256(&drip_code::encode(&built.module)).to_string()
    };
    typed.looked_into = true;
    let has = |of, part| can(&typed, of, part);
    let has_asset = |path: &str| crate::assets::has(&app.folder, path);
    let Some(mut built) = built_for_phone(app, &typed, main, &has, &has_asset) else {
        return false;
    };
    let mut run = match Run::new(app, &built, &recording) {
        Ok(run) => run,
        Err(why) => {
            eprintln!("{file}: {why}");
            return false;
        }
    };
    run.is_same = sha == recording.module;
    run.screen.heard = Some(vec![]);
    run.notes = Some(Notes {
        asked: vec![],
        open: HashMap::new(),
        steps: vec![],
        fetches: fetches(&built.module),
        now: Duration::ZERO,
        answered: 0,
    });
    run.app.live().views.watch = Some(Watch::default());
    run.goes(&recording, until);
    let mut seen = run.sees();
    if let Some(notes) = run.notes.take() {
        (seen.asked, seen.costs) = (notes.asked, Some(notes.steps));
    }
    let sight = Sight::of(run.app.live(), &run.screen.window, &wanted(&typed));
    let last = recording.rounds.last().and_then(|it| it.steps.last());
    let edited = until.is_none() && last.is_some_and(|it| it.what == "edit");
    let mut notes = vec![];
    if !run.is_same {
        notes.push("Another version of the app wrote this down, so it may differ".to_string());
    }
    if edited {
        notes.push("Then the app was edited, which ends a recording. Start it again".into());
    }
    notes.extend(run.ends.take().map(|why| format!("It ends there: {why}")));
    notes.extend(run.differs.take().map(|(number, why)| {
        format!("From step {number} on it isn't the same as on the phone: {why}")
    }));
    if recording.is_full && until.is_none() {
        notes.push("The rest is missing, because it got too large".into());
    }
    drop(run);
    let note = (!notes.is_empty()).then(|| notes.join("\n"));
    shows(&typed, &mut built, seen, Some(sight), note)
}

/// What became of a step.
struct Went {
    number: usize,
    ms: u64,
    clock: i64,
    what: What,
    /// For a person.
    says: String,
    /// That something was hidden in it, or why it wasn't possible here.
    note: Option<String>,
    is_missing: bool,
    /// What the app did then, as a recording has it.
    did: Vec<String>,
    /// The random numbers that it got.
    random: Vec<Rolled>,
}

/// What a test can do too.
enum What {
    Press {
        /// `press` or `press_long`.
        press: &'static str,
        what: String,
        by: String,
    },
    Write {
        way: String,
        text: String,
        by: String,
    },
    Back,
    /// An event of a plugin, or one that the app hears from the phone.
    Happens {
        event: String,
        inputs: Vec<Value>,
    },
    Resize(i32),
    /// It has nothing to do in a test, because something else leads to it there.
    Quiet,
    Other,
}

/// The renderer that tests have.
#[derive(Default)]
struct Screen {
    window: Window,
    /// What the app asked for since somebody last looked. Only for `drip look`.
    heard: Option<Vec<Heard>>,
}

enum Heard {
    Call(u64, String, Vec<Value>),
    Tell(String, Vec<Value>),
    Cancel(u64),
}

impl Measure for Screen {
    fn measure(&mut self, questions: &[u8]) -> Vec<u8> {
        Letters.measure(questions)
    }
}

impl Phone for Screen {
    fn present(&mut self, block: &[u8]) -> Result<(), String> {
        let applied = self.window.apply(block);
        applied.map_err(|wrong| format!("{wrong:?}"))
    }

    fn say(&mut self, say: &Say) {
        if let Some(heard) = &mut self.heard {
            heard.extend(match say {
                Say::Call {
                    call,
                    effect,
                    inputs,
                } => Some(Heard::Call(*call, effect.to_string(), inputs.to_vec())),
                Say::Tell { effect, inputs } => {
                    Some(Heard::Tell(effect.to_string(), inputs.to_vec()))
                }
                Say::Cancel { call } => Some(Heard::Cancel(*call)),
                _ => None,
            });
        }
        if let Say::Renderer = say {
            self.window = Window {
                height: self.window.height,
                ..Window::default()
            };
        }
    }
}

struct Run<'a> {
    files: &'a Files,
    built: &'a Built<'a>,
    kinds: Kinds,
    app: App,
    screen: Screen,
    /// How many pixels of the phone are one here.
    unit: f32,
    /// So much of its own recording was looked at.
    looked: usize,
    /// It's the module that ran on the phone.
    is_same: bool,
    went: Vec<Went>,
    /// The first step where the app did something else, and what.
    differs: Option<(usize, String)>,
    /// Why the app ended.
    ends: Option<String>,
    /// Only for `drip look`.
    notes: Option<Notes>,
}

/// What `drip look` shows of a recording.
struct Notes {
    asked: Vec<Asked>,
    /// The calls that wait, each with its place in `asked`.
    open: HashMap<u64, usize>,
    steps: Vec<Cost>,
    fetches: HashMap<usize, String>,
    /// The time of the step, and how many answers came.
    now: Duration,
    answered: usize,
}

/// Why a step can't be done.
enum Not {
    /// The phone hid what it was.
    Hidden,
    /// It's about something that isn't there.
    There(String),
}

fn there(why: impl Into<String>) -> Not {
    Not::There(why.into())
}

impl<'a> Run<'a> {
    fn new(files: &'a Files, built: &'a Built<'a>, recording: &Recording) -> Result<Self, String> {
        let bytes = drip_code::encode(&built.module);
        let sha = sha256(&bytes).to_string();
        let module = load(&bytes)?;
        let kinds = Kinds::new(&module);
        let first = &recording.rounds[0];
        let now = now(first);
        let mut given = vec![];
        for (line, name, text) in &recording.saved {
            // One that this version doesn't have is never read.
            if let Some((types, _)) = kinds.states.get(name) {
                let kept = saved(&kinds, types, text);
                let kept = kept.map_err(|why| format!("Line {line}, the saved `{name}`: {why}"))?;
                given.push((name.clone(), kept.0));
            }
        }
        let files_of = Pretend::new(0);
        let mut store = Saved::in_memory(&files_of, ToyVault::new(1))
            .map_err(|_| "there is no memory for what is saved")?;
        store.reads = Some(Reads {
            read: vec![],
            given,
        });
        let (random, before) = (recording.random, recording.before);
        let release = &recording.release;
        let to = To::Replay {
            lately: recording.lately,
        };
        let mut recorder = Recorder::new(&module, &sha, release, now, random, to, before);
        for step in recording.rounds.iter().flat_map(|round| &round.steps) {
            for answer in step
                .did
                .iter()
                .filter_map(|line| line.strip_prefix("answer "))
            {
                let wrong = || format!("Step at line {} has an unreadable answer", step.line);
                let (effect, rest) = answer.split_once(' ').ok_or_else(wrong)?;
                let (nth, text) = rest.split_once(' ').ok_or_else(wrong)?;
                let nth = nth.parse().map_err(|_| wrong())?;
                let Some((types, _)) = kinds.effects.get(effect) else {
                    continue;
                };
                let (results, _) = values(&kinds, types, text).map_err(|_| wrong())?;
                recorder.immediate.insert((effect.into(), nth), results);
            }
        }
        let replays = Replays {
            files: None,
            recorder: Some(recorder),
        };
        let mut screen = Screen::default();
        let release = release.clone();
        let app = App::new(
            module,
            Some(store),
            now,
            None,
            release,
            replays,
            &mut screen,
        );
        Ok(Run {
            files,
            built,
            kinds,
            app,
            screen,
            unit: 1.0,
            looked: 0,
            is_same: sha == recording.module,
            went: vec![],
            differs: None,
            ends: None,
            notes: None,
        })
    }

    /// As the loop of the engine on a phone does it.
    fn goes(&mut self, recording: &Recording, until: Option<usize>) {
        for (at, round) in recording.rounds.iter().enumerate() {
            let mut theirs = vec![];
            let from = self.went.len();
            if let Some(notes) = &mut self.notes {
                notes.now = Duration::from_millis(round.ms - recording.rounds[0].ms);
            }
            if at > 0 {
                self.app.at(now(round), &mut self.screen);
            }
            for step in &round.steps {
                let (what, says, not) = self.step(&step.what);
                let is_missing = matches!(not, Some(Not::There(_)));
                let note = not.map(|not| match not {
                    Not::Hidden => "hidden on the phone".into(),
                    Not::There(why) => format!("{why} (line {} of the file)", step.line),
                });
                let (did, random) = (self.did(), self.app.random());
                self.note(Some(&says));
                self.went.push(Went {
                    number: self.went.len() + 1,
                    ms: round.ms - recording.rounds[0].ms,
                    clock: round.clock + round.ms as i64,
                    what,
                    says,
                    note,
                    is_missing,
                    did,
                    random,
                });
                theirs.push(&step.did);
                if until == Some(self.went.len()) {
                    break;
                }
            }
            self.app.work(&mut self.screen);
            if std::mem::take(&mut self.app.done) {
                self.app.leaves(&mut self.screen);
            }
            let presented = self.app.present(&mut self.screen);
            self.note(None);
            let (did, random) = (self.did(), self.app.random());
            let last = self.went.last_mut().expect("a round has a step");
            last.did.extend(did);
            last.random.extend(random);
            if until == Some(self.went.len()) {
                // Its last one may not have all that came of the round on the phone.
                theirs.pop();
            }
            for (at, theirs) in (from..).zip(theirs) {
                self.compare(at, theirs);
            }
            if let Err(why) = presented {
                self.ends = Some(why);
                return;
            }
            if until == Some(self.went.len()) {
                return;
            }
        }
    }

    /// What the app did since the last look, by its own recording.
    fn did(&mut self) -> Vec<String> {
        let new = self.app.recorded(self.looked).to_string();
        self.looked += new.len();
        if self.notes.is_some() {
            self.note_kept(&new);
        }
        let did = new.lines().filter_map(|it| it.strip_prefix("> "));
        did.map(String::from).collect()
    }

    /// What the app read from the phone, as its own recording has it.
    fn note_kept(&mut self, new: &str) {
        let Some(notes) = &mut self.notes else { return };
        for line in new.lines().filter_map(|it| it.strip_prefix("saved ")) {
            let (name, text) = line.split_once(' ').unwrap_or((line, ""));
            // What the engine keeps for a source has a name with a space in it, which is none here.
            let Some((types, _)) = self.kinds.states.get(name) else {
                continue;
            };
            if let Ok((Some(kept), _)) = saved(&self.kinds, types, text) {
                notes.asked.push(Asked {
                    gave: whole(&kept).unwrap_or_default(),
                    ..told(KEPT.to_string() + name, &[], notes.now)
                });
            }
        }
    }

    fn note_answer(&mut self, news: &News) {
        let (Some(notes), News::Answer { call, results }) = (&mut self.notes, news) else {
            return;
        };
        if let Some(at) = notes.open.remove(call) {
            let asked = &mut notes.asked[at];
            asked.came = Came::Answered(notes.now, notes.answered);
            asked.gave.clone_from(results);
            notes.answered += 1;
        }
    }

    /// Notes what the app asked for and drew since the last time. A step has a name, and what is drawn after it belongs to it.
    fn note(&mut self, step: Option<&str>) {
        let Some(notes) = &mut self.notes else { return };
        let heard = self.screen.heard.as_mut().map(std::mem::take);
        let live = self.app.live();
        for heard in heard.unwrap_or_default() {
            match heard {
                Heard::Call(call, name, inputs) => {
                    let asker = Asker::of(live, call, &notes.fetches, &mut vec![]);
                    notes.open.insert(call, notes.asked.len());
                    notes.asked.push(Asked {
                        came: Came::Not,
                        places: asker.places,
                        fetch: asker.fetch,
                        ..told(without_hosts(&name).0, &inputs, notes.now)
                    });
                }
                Heard::Tell(name, inputs) => {
                    let name = without_hosts(&name).0;
                    notes.asked.push(told(name, &inputs, notes.now));
                }
                Heard::Cancel(call) => {
                    if let Some(at) = notes.open.remove(&call) {
                        notes.asked[at].came = Came::Dropped(notes.now, None);
                    }
                }
            }
        }
        if let Some(what) = step {
            notes.steps.push(Cost {
                what: what.into(),
                time: Duration::ZERO,
                script: Duration::ZERO,
                layout: Duration::ZERO,
                made: 0,
                drawn: vec![],
                fetched: vec![],
            });
        }
        let watch = live.views.watch.as_mut();
        let drawn = watch.map_or(vec![], |it| std::mem::take(&mut it.drawn));
        let drawn = drawn.into_iter().map(|it| why_drawn(&live.vm, it.0, it.1));
        if let Some(last) = notes.steps.last_mut() {
            last.drawn.extend(drawn);
        }
    }

    fn compare(&mut self, at: usize, theirs: &[String]) {
        if self.differs.is_some() {
            return;
        }
        // Another version has its bugs at other places.
        let alike = |a: &String, b: &String| {
            let kind = |it: &str| it.split(' ').take(2).map(String::from).collect::<Vec<_>>();
            a == b || !self.is_same && a.starts_with("bug ") && kind(a) == kind(b)
        };
        let went = &self.went[at];
        if went.is_missing {
            self.differs = went.note.clone().map(|why| (went.number, why));
            return;
        }
        let same = theirs.len() == went.did.len();
        if same && theirs.iter().zip(&went.did).all(|(a, b)| alike(a, b)) {
            return;
        }
        let other = theirs.iter().zip(&went.did);
        let first = other.take_while(|(a, b)| alike(a, b)).count();
        let what = |all: &[String]| {
            let next = all.get(first).map(|it| shown(it));
            next.unwrap_or("did nothing more".into())
        };
        let (theirs, own) = (what(theirs), what(&went.did));
        let why = format!("there the app {theirs}, and here it {own}");
        self.differs = Some((went.number, why));
    }

    fn sees(&self) -> Seen {
        let mut seen = Seen {
            want: drip_engine::window::Want::Start,
            waits: self.app.waits(),
            ..Seen::default()
        };
        show(self.app.views(), &self.screen.window, &mut seen);
        seen
    }

    /// Does what a line says, and tells what it was.
    fn step(&mut self, line: &str) -> (What, String, Option<Not>) {
        let (name, rest) = line.split_once(' ').unwrap_or((line, ""));
        let quiet = |says: &str| (What::Quiet, says.to_string(), None);
        let news = match name {
            "start" => return quiet("the app starts"),
            "wake" => return quiet("time goes by"),
            "edit" => return quiet("the app was edited, which is the end of a recording"),
            "restart" => return quiet("the app restarted for an update"),
            "active" => {
                let says = "the app comes to the front";
                return self.moves(News::Active, "App.active", says);
            }
            "background" => {
                let says = "the app goes to the background";
                return self.moves(News::Background, "App.background", says);
            }
            "online" => (News::Online, "the phone has a connection again".into()),
            "renderer" => (News::Renderer, "the screen is made anew".into()),
            "leaves" => (News::Leaves, "the user leaves the app".into()),
            "job" => {
                let (job, most) = rest.split_once(' ').unwrap_or((rest, ""));
                let job = Job {
                    number: 0,
                    name: job.into(),
                    // Nobody waits longer than that on a phone.
                    most: Duration::from_millis(most.parse().unwrap_or(600_000)),
                };
                let says = format!("the job {}", job.name);
                (News::Job(job), says)
            }
            "worked" => {
                let (effect, rest) = rest.split_once(' ').unwrap_or((rest, ""));
                let (nth, bug) = rest.split_once(' ').unwrap_or((rest, ""));
                let says = format!("{} is done", short(effect));
                let call = nth.parse().ok();
                let call = call.and_then(|nth| self.app.call_of(effect, nth));
                let bug = beside(bug, self.is_same);
                let went = call.is_some_and(|it| self.app.work_now(it, bug, &mut self.screen));
                let why = || format!("the app doesn't wait for `{}` here", short(effect));
                return match went {
                    true => (What::Quiet, says, None),
                    false => (What::Other, says, Some(there(why()))),
                };
            }
            "answer" | "happened" | "wakes" => {
                let says = match (name, short(rest.split(' ').next().unwrap_or(""))) {
                    ("answer", effect) => format!("{effect} answers"),
                    (_, event) => format!("{event} comes"),
                };
                return match self.told(name, rest) {
                    Ok((news, hidden)) => {
                        let what = match &news {
                            News::Happened { event, inputs }
                            | News::Wakes { event, inputs, .. } => What::Happens {
                                event: event.clone(),
                                inputs: inputs.clone(),
                            },
                            _ => What::Quiet,
                        };
                        self.note_answer(&news);
                        self.app.hear(news, &mut self.screen);
                        (what, says, (hidden > 0).then_some(Not::Hidden))
                    }
                    Err(why) => (What::Other, says, Some(there(why))),
                };
            }
            _ => return self.event(name, rest),
        };
        self.app.hear(news.0, &mut self.screen);
        let what = if name == "renderer" {
            What::Quiet
        } else {
            What::Other
        };
        (what, news.1, None)
    }

    /// The app goes, or comes back. A test only has to say so when the app listens.
    fn moves(&mut self, news: News, event: &str, says: &str) -> (What, String, Option<Not>) {
        self.app.hear(news, &mut self.screen);
        let what = match self.kinds.events.contains_key(event) {
            true => What::Happens {
                event: event.into(),
                inputs: vec![],
            },
            false => What::Quiet,
        };
        (what, says.into(), None)
    }

    /// An answer or an event of a plugin, and how many values in it were hidden.
    fn told(&self, name: &str, rest: &str) -> Result<(News, usize), String> {
        let (of, rest) = rest.split_once(' ').unwrap_or((rest, ""));
        if name != "answer" {
            let event = of.to_string();
            let (most, rest) = match name {
                "wakes" => {
                    let (most, rest) = rest.split_once(' ').unwrap_or((rest, ""));
                    let most = most.parse().map_err(|_| "its time can't be read")?;
                    (Some(Duration::from_millis(most)), rest)
                }
                _ => (None, rest),
            };
            let news = |event, inputs| match most {
                Some(most) => News::Wakes {
                    // Whoever asked for it on the phone isn't here.
                    number: 0,
                    most,
                    event,
                    inputs,
                },
                None => News::Happened { event, inputs },
            };
            let hearer = || {
                let (start, marks) = self.app.views().hearer(of)?;
                Some((self.app.name(start), marks))
            };
            let slots = self.kinds.event(of, count(rest), hearer);
            // Nothing waited for it on the phone either, or its values would be there.
            if slots.is_none() && rest.split(' ').all(|it| it == "hidden") {
                return Ok((news(event, vec![]), 0));
            }
            let (types, _) = slots.ok_or("nothing in this version of the app waits for it")?;
            let (inputs, hidden) = values(&self.kinds, &types, rest)?;
            return Ok((news(event, inputs), hidden));
        }
        let (nth, rest) = rest.split_once(' ').unwrap_or((rest, ""));
        let nth = nth
            .parse()
            .map_err(|_| "nobody can read which call it was")?;
        let call = self.app.call_of(of, nth);
        let call = call.ok_or_else(|| format!("the app doesn't wait for `{}` here", short(of)))?;
        let mut effects = self.kinds.effects.iter();
        let same = |name: &str| drip_code::needs::without_hosts(name).0 == of;
        let effect = effects.find(|it| same(it.0));
        let (types, _) = effect.ok_or("this version of the app doesn't know it")?.1;
        let (results, hidden) = values(&self.kinds, types, rest)?;
        Ok((News::Answer { call, results }, hidden))
    }

    /// What came from the renderer.
    fn event(&mut self, name: &str, rest: &str) -> (What, String, Option<Not>) {
        let of = |not: Option<Not>| (What::Other, format!("{} ..", said(name)), not);
        if rest == "hidden" {
            return of(Some(Not::Hidden));
        }
        let Some(shape) = EVENTS.iter().find(|it| it.name == name) else {
            return of(Some(there("this `drip` doesn't know it")));
        };
        if name == "window" {
            return match self.sized(rest) {
                Some((bytes, width, says)) => self.sends(&bytes, What::Resize(width), says, None),
                None => of(Some(there("the size of the window can't be read"))),
            };
        }
        if !shape.has_node {
            let mut bytes = vec![shape.number];
            if name == "captured" {
                let mut parts = rest.splitn(3, ' ');
                let (Some(token), Some(ok), Some(words)) =
                    (parts.next(), parts.next(), parts.next())
                else {
                    return of(Some(there("it can't be read")));
                };
                let (Ok(token), Ok(ok)) = (token.parse::<u32>(), ok.parse::<u8>()) else {
                    return of(Some(there("it can't be read")));
                };
                let Ok(Some(text)) = typed(words) else {
                    return of(Some(there("it can't be read")));
                };
                bytes.extend(token.to_le_bytes());
                bytes.push(ok);
                bytes.extend((text.len() as u32).to_le_bytes());
                bytes.extend(text.as_bytes());
                return self.sends(&bytes, What::Quiet, said(name).into(), None);
            }
            if self.put(&mut bytes, shape.rest, rest).is_none() {
                return of(Some(there("it can't be read")));
            }
            let what = if name == "back" {
                What::Back
            } else {
                What::Quiet
            };
            return self.sends(&bytes, what, said(name).into(), None);
        }
        let (way, rest) = rest.split_once(' ').unwrap_or((rest, ""));
        let Some(node) = Way::read(way).and_then(|way| self.node(&way)) else {
            let site = Way::read(way).and_then(|way| Some(way.steps.last()?.site));
            let at = site.map(|site| seen::drawn(self.files, self.built, &[site]).0);
            let known = at.filter(|_| site.is_some_and(|it| self.built.drawn(it).is_some()));
            let (from, why) = match known {
                Some(at) => (at, "it isn't on the screen here"),
                None => (
                    "..".into(),
                    "this version of the app doesn't have this part",
                ),
            };
            let says = format!("{} {from}", said(name));
            return (What::Other, says, Some(there(why)));
        };
        let from = seen::drawn(self.files, self.built, &self.app.views().sites(node)).0;
        let mut says = format!("{} {from}", said(name));
        let parent = |node| self.app.views().parent(node);
        let mut bytes = vec![shape.number];
        bytes.extend(node.to_le_bytes());
        match name {
            "typed" => {
                let text = match typed(rest) {
                    Ok(text) => text,
                    Err(why) => return (What::Other, says, Some(there(why))),
                };
                let not = text.is_none().then_some(Not::Hidden);
                let text = text.unwrap_or_else(|| "hidden".into());
                let by = self.screen.window.told_by(&bytes, parent).map(|it| it.1);
                let Some(bytes) = self.screen.window.types(node, &text) else {
                    return (What::Other, says, Some(there("this part takes no text")));
                };
                let Some(by) = by else {
                    return self.sends(&bytes, What::Other, says, not);
                };
                let says = format!("write({}{})", quoted(&text), by_of(&by));
                let way = way.into();
                return self.sends(&bytes, What::Write { way, text, by }, says, not);
            }
            "dropped" => {
                let text = match typed(rest) {
                    Ok(text) => text,
                    Err(why) => return (What::Other, says, Some(there(why))),
                };
                let not = text.is_none().then_some(Not::Hidden);
                let text = text.unwrap_or_else(|| "hidden".into());
                if text.is_empty() {
                    return (What::Other, says, Some(there("dropped text is empty")));
                }
                bytes.extend((text.len() as u32).to_le_bytes());
                bytes.extend(text.as_bytes());
                return self.sends(&bytes, What::Other, says, not);
            }
            "strokes" => {
                if rest == "hidden" {
                    return (What::Other, says, Some(Not::Hidden));
                }
                let mut parts = rest.split(' ');
                let Some(Ok(count)) = parts.next().map(str::parse::<u16>) else {
                    return (What::Other, says, Some(there("its points can't be read")));
                };
                bytes.extend(count.to_le_bytes());
                for _ in 0..count {
                    let point = (|| {
                        let x: f32 = parts.next()?.parse().ok()?;
                        let y: f32 = parts.next()?.parse().ok()?;
                        let force: f32 = parts.next()?.parse().ok()?;
                        let time: i32 = parts.next()?.parse().ok()?;
                        Some((x, y, force, time))
                    })();
                    let Some((x, y, force, time)) = point else {
                        return (What::Other, says, Some(there("its points can't be read")));
                    };
                    bytes.extend(x.to_le_bytes());
                    bytes.extend(y.to_le_bytes());
                    bytes.extend(force.to_le_bytes());
                    bytes.extend(time.to_le_bytes());
                }
            }
            "tap" => {
                let size = self.app.views().size_and_content(node);
                let ([width, height], _) = size.unwrap_or_default();
                let mut parts = rest.split(' ').map(str::parse::<f32>);
                for size in [width, height] {
                    let Some(Ok(at)) = parts.next() else {
                        return (What::Other, says, Some(there("its place can't be read")));
                    };
                    bytes.extend((at * size as f32 / 1000.0).to_le_bytes());
                }
            }
            "scrolled" => {
                let to = match rest.strip_prefix("row ") {
                    Some(row) => self.row(node, row),
                    None => {
                        let mut parts = rest.split(' ').map(|it| it.parse::<i32>().ok());
                        let mut part = || Some((parts.next()?? as f32 / self.unit) as i32);
                        part().zip(part()).map(|(x, y)| [x, y])
                    }
                };
                let Some(to) = to else {
                    return (
                        What::Other,
                        says,
                        Some(there("this part doesn't scroll that far")),
                    );
                };
                bytes.extend(to.map(i32::to_le_bytes).concat());
                if let Some(node) = self.screen.window.screen.nodes.get_mut(&node) {
                    node.scrolled = to;
                }
            }
            "called" => {
                let (which, rest) = rest.split_once(' ').unwrap_or((rest, ""));
                let functions = self.app.views().functions(node);
                let function = which.parse().ok().and_then(|it: usize| functions.get(it));
                let Some((number, start, marks)) = function else {
                    return (
                        What::Other,
                        says,
                        Some(there("this part has no such function")),
                    );
                };
                let start = self.app.name(*start).to_string();
                let slots = self.kinds.call(&start, marks).unwrap_or_default();
                match values(&self.kinds, &slots.0, rest) {
                    Ok((values, hidden)) => {
                        bytes.extend(number.to_le_bytes());
                        put_all(&mut bytes, &values);
                        let not = (hidden > 0).then_some(Not::Hidden);
                        return self.sends(&bytes, What::Other, says, not);
                    }
                    Err(why) => return (What::Other, says, Some(there(why))),
                }
            }
            // Its size is hidden, but that it came isn't.
            "pictured" if rest == "hidden" => {
                bytes.extend([100i32; 2].map(i32::to_le_bytes).concat())
            }
            _ => {
                if self.put(&mut bytes, shape.rest, rest).is_none() {
                    return (What::Other, says, Some(there("it can't be read")));
                }
            }
        }
        if name == "focus" {
            let on = bytes.last() == Some(&1);
            let had = &mut self.screen.window.screen.focus;
            if on {
                says = format!("the focus goes to {from}");
                *had = node;
            } else if *had == node {
                *had = WINDOW;
            }
        }
        let parent = |node| self.app.views().parent(node);
        let (what, says) = match name {
            "tap" | "link" | "offer" | "long" => match self.screen.window.told_by(&bytes, parent) {
                Some((what, by)) => {
                    let press = if name == "long" {
                        "press_long"
                    } else {
                        "press"
                    };
                    let says = format!("{press}({}{})", quoted(&what), by_of(&by));
                    (What::Press { press, what, by }, says)
                }
                None => (What::Other, says),
            },
            // What a finger does has steps in between.
            "drag" if !rest.starts_with('0') => (What::Quiet, says),
            "focus" | "pictured" | "arrives" | "stands" => (What::Quiet, says),
            _ => (What::Other, says),
        };
        self.sends(&bytes, what, says, None)
    }

    fn sends(
        &mut self,
        bytes: &[u8],
        what: What,
        says: String,
        not: Option<Not>,
    ) -> (What, String, Option<Not>) {
        match self.app.deliver(bytes, &mut self.screen) {
            Ok(()) => (what, says, not),
            Err(wrong) => (What::Other, says, Some(there(wrong.what))),
        }
    }

    /// The values of an event by their kinds, as in [`EVENTS`]. Speeds and ways of a finger are in pixels.
    fn put(&self, bytes: &mut Vec<u8>, kinds: &str, text: &str) -> Option<()> {
        let mut words = text.split(' ').filter(|it| !it.is_empty());
        for kind in kinds.bytes() {
            let word = words.next()?;
            match kind {
                b'b' => bytes.push(word.parse().ok()?),
                b'h' => bytes.extend(word.parse::<u16>().ok()?.to_le_bytes()),
                b'i' => bytes.extend(word.parse::<i32>().ok()?.to_le_bytes()),
                _ => {
                    let value: f32 = word.parse().ok()?;
                    // A scale is none.
                    let unit = if kinds.len() > 1 { self.unit } else { 1.0 };
                    bytes.extend((value / unit).to_le_bytes());
                }
            }
        }
        words.next().is_none().then_some(())
    }

    /// The window of the phone, with one pixel for each unit. So places are numbers that a developer knows from the source.
    fn sized(&mut self, text: &str) -> Option<(Vec<u8>, i32, String)> {
        let words: Vec<&str> = text.split(' ').collect();
        let [width, height, unit, font, ref rest @ ..] = words[..] else {
            return None;
        };
        let unit: f32 = unit.parse().ok().filter(|it: &f32| *it > 0.0)?;
        let (edges, dark, still, rtl, short) = match rest {
            [e0, e1, e2, e3, e4, dark, still, rtl] => {
                ([*e0, *e1, *e2, *e3, *e4], *dark, *still, *rtl, None)
            }
            [e0, e1, e2, e3, e4, dark, still, rtl, short] => {
                ([*e0, *e1, *e2, *e3, *e4], *dark, *still, *rtl, Some(*short))
            }
            _ => return None,
        };
        let size = |word: &str| Some((word.parse::<i32>().ok()? as f32 / unit) as i32);
        let (width, height) = (size(width)?, size(height)?);
        let mut bytes = vec![EVENTS.iter().find(|it| it.name == "window")?.number];
        bytes.extend([width, height].map(i32::to_le_bytes).concat());
        bytes.extend(1.0f32.to_le_bytes());
        bytes.extend(font.parse::<f32>().ok()?.to_le_bytes());
        for edge in edges {
            bytes.extend(size(edge)?.to_le_bytes());
        }
        let mut says = format!("the window is {width}x{height}");
        for (word, name) in [
            (dark, "dark"),
            (still, "less motion"),
            (rtl, "right to left"),
        ] {
            let on: u8 = word.parse().ok()?;
            bytes.push(on);
            if on == 1 {
                says += &format!(", {name}");
            }
        }
        let short_side = match short {
            Some(word) => size(word)?,
            None => 0,
        };
        bytes.extend(short_side.to_le_bytes());
        (self.unit, self.screen.window.height) = (unit, height);
        Some((bytes, width, says))
    }

    /// Where a list is when this row is at its top, as in `50 0`.
    fn row(&self, node: Id, text: &str) -> Option<[i32; 2]> {
        let (row, away) = text.split_once(' ')?;
        let top = (row.parse().ok()?, away.parse().ok()?);
        self.app.views().list_place(node, top)
    }

    fn find(&self, way: &Way) -> Option<Id> {
        let mut nodes = self.screen.window.screen.nodes.keys().copied();
        nodes.find(|&node| node != WINDOW && self.app.views().way_of(node) == *way)
    }

    /// The node at this way. A list only has the rows that can be seen, so it may have to go there first.
    fn node(&mut self, way: &Way) -> Option<Id> {
        if let Some(node) = self.find(way) {
            return Some(node);
        }
        for (at, step) in way.steps.iter().enumerate() {
            let Some(row) = step.row else { continue };
            let mut list = Way {
                steps: way.steps[..=at].to_vec(),
                inside: vec![],
            };
            list.steps[at].row = None;
            let node = self.find(&list)?;
            let to = self.app.views().list_place(node, (row, 0))?;
            let mut bytes = vec![EVENTS.iter().find(|it| it.name == "scrolled")?.number];
            bytes.extend(node.to_le_bytes());
            bytes.extend(to.map(i32::to_le_bytes).concat());
            self.screen.window.screen.nodes.get_mut(&node)?.scrolled = to;
            self.app.deliver(&bytes, &mut self.screen).ok()?;
            self.app.present(&mut self.screen).ok()?;
        }
        self.find(way)
    }
}

fn now(round: &read::Round) -> Now {
    Now {
        clock: round.clock + round.ms as i64,
        run: Duration::from_millis(round.ms),
    }
}

/// What a person did, by the name of its event.
fn said(name: &str) -> &str {
    match name {
        "tap" => "a tap on",
        "long" => "a long press on",
        "drag" => "a finger moves",
        "scrolled" => "scrolls",
        "typed" => "types into",
        "submit" => "the enter key in",
        "focus" => "the focus leaves",
        "back" => "press_back()",
        "backs" => "the back gesture begins or ends",
        "pictured" => "the picture came for",
        "rests" | "arrives" => "comes to rest:",
        "zoomed" => "zooms",
        "called" => "the native view calls:",
        "window" => "the window",
        "link" => "a link in",
        "offer" => "another action of",
        "passed" => "scrolls past",
        "slipped" => "a bar goes away or comes back in",
        "stands" => "has turned to its page:",
        "selected" => "moves the cursor in",
        "touched" => "a finger touches",
        "tapped_twice" => "tapped twice",
        "dropped" => "dropped text on",
        "strokes" => "draws on",
        "captured" => "a picture was captured",
        name => name,
    }
}

/// The bug of a worker that came from what else ran on the phone, such as `Memory 12:34`. In another version of the app its places are others.
fn beside(said: &str, is_same: bool) -> Option<Failure> {
    let mut parts = said.split(' ');
    let bug = match parts.next()? {
        "Memory" => Bug::Memory,
        "Time" => Bug::Time,
        _ => return None,
    };
    let place = |it: &str| {
        let (func, at) = it.split_once(':')?;
        let (func, at) = (func.parse().ok()?, at.parse().ok()?);
        Some(Place { func, at })
    };
    let places = parts.filter(|_| is_same).filter_map(place);
    Some(Failure {
        bug,
        places: places.collect(),
    })
}

/// An effect without its file, as a script writes it: `Http.get`.
fn short(name: &str) -> &str {
    match name.split_once('.') {
        Some((_, rest)) if rest.contains('.') => rest,
        _ => name,
    }
}

fn by_of(by: &str) -> String {
    match by {
        "" => String::new(),
        by => format!(", by: {}", quoted(by)),
    }
}

/// `ask http.Http.get 1` as a person reads it.
fn shown(did: &str) -> String {
    match did.split_once(' ') {
        Some(("ask", effect)) => {
            let effect = effect.split(' ').next().unwrap_or(effect);
            format!("asks {}", short(effect))
        }
        Some(("answer", rest)) => format!("{} answers", rest.split(' ').next().unwrap_or(rest)),
        Some(("tell", effect)) => format!("tells {}", short(effect)),
        Some(("bug", _)) => format!("has the {did}"),
        _ => did.into(),
    }
}

/// More letters of one step than this only push the rest away.
const WIDE: usize = 44;

fn list(went: &[Went]) -> String {
    let mut out = String::new();
    let cut = |text: &str| match text.char_indices().nth(WIDE) {
        Some((end, _)) => format!("{}..", &text[..end]),
        None => text.into(),
    };
    let says: Vec<String> = went.iter().map(|it| cut(&it.says)).collect();
    let width = says.iter().map(|it| it.chars().count()).max().unwrap_or(0);
    let digits = went.last().map_or(1, |it| it.number.to_string().len());
    for (it, says) in went.iter().zip(says) {
        let mut then: Vec<String> = it.did.iter().map(|it| shown(it)).collect();
        then.extend(it.note.clone());
        let time = format!("{:.1}s", it.ms as f64 / 1000.0);
        let line = format!(
            "{:digits$}  {time:>7}  {says:width$}  {}",
            it.number,
            then.join(", ")
        );
        _ = writeln!(out, "{}", line.trim_end());
    }
    out
}
