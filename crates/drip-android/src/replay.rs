//! Writes down what a user does, so that a developer can go through it on a computer. `docs/replay.md` has the format, what never gets into
//! it, and the reasons.

#[cfg(test)]
mod tests;
pub mod values;

use crate::app::Now;
use crate::values::News;
use drip_code::border::{Cell, Interpreter, Value};
use drip_code::needs::{Hides, hidden, without_hosts};
use drip_code::{Bug, Checked, Type};
use drip_engine::layout::{Content, Id};
use drip_engine::live::Live;
use drip_engine::values::Reader;
use drip_vm::Vm;
use drip_vm::workers::Done;
use std::collections::{HashMap, HashSet, VecDeque};
use std::fmt::Write as _;
use std::fs::{self, File};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::time::Duration;
use values::{Kinds, Rows, put, quoted};

/// So many bytes are kept of one start. The beginning is what counts, because a replay from the middle is none.
pub const MOST: usize = 2 << 20;

/// The same for what is only in memory. Every user of the app has that, and hardly anybody sends it.
const MOST_IN_MEMORY: usize = 1 << 20;

/// So many bytes of the newest lines are kept after that, and of each line at most so many.
const NEWEST: usize = 64 << 10;
const LINE: usize = 1000;

/// The user can change the clock of the phone. Less than this is only how the two clocks differ.
const DRIFT: i64 = 100;

const DRAG: u8 = 3;
const SCROLLED: u8 = 4;
const TYPED: u8 = 5;
const TAP: u8 = 1;
const PICTURED: u8 = 10;
const CALLED: u8 = 17;
const SELECTED: u8 = 21;
const DROPPED: u8 = 24;
const STROKES: u8 = 25;
const CAPTURED: u8 = 26;

/// An event of the renderer, as docs/screen.md has them.
pub struct Shape {
    pub number: u8,
    pub name: &'static str,
    /// It begins with a node.
    pub has_node: bool,
    /// What comes after that: `b` is a `u8`, `h` a `u16`, `i` an `i32` and `f` an `f32`.
    pub rest: &'static str,
}

const fn event(number: u8, name: &'static str, has_node: bool, rest: &'static str) -> Shape {
    Shape {
        number,
        name,
        has_node,
        rest,
    }
}

pub const EVENTS: [Shape; 26] = [
    event(TAP, "tap", true, "ff"),
    event(2, "long", true, ""),
    event(DRAG, "drag", true, "bffffff"),
    event(SCROLLED, "scrolled", true, "ii"),
    // And the text.
    event(TYPED, "typed", true, "i"),
    event(6, "submit", true, ""),
    event(7, "focus", true, "b"),
    event(8, "back", false, ""),
    event(9, "window", false, "iiffiiiiibbbi"),
    event(PICTURED, "pictured", true, "ii"),
    event(11, "rests", true, "h"),
    event(12, "link", true, "h"),
    event(13, "offer", true, "b"),
    event(14, "backs", false, "bb"),
    event(15, "arrives", true, ""),
    event(16, "zoomed", true, "f"),
    // Which function of a native view, as an `i64`, and the values that it gets.
    event(CALLED, "called", true, ""),
    event(18, "passed", true, "hb"),
    event(19, "slipped", true, "b"),
    event(20, "stands", true, "h"),
    event(SELECTED, "selected", true, "iii"),
    event(22, "touched", true, "bff"),
    event(23, "tapped_twice", true, "ff"),
    // And the dropped text.
    event(DROPPED, "dropped", true, ""),
    // Count and points (x, y, force, time).
    event(STROKES, "strokes", true, ""),
    event(CAPTURED, "captured", false, "ib"),
];

/// Where the app keeps what is written down.
pub struct Files {
    folder: PathBuf,
}

impl Files {
    /// In the folder that is in no backup.
    pub fn new(device: &Path) -> Self {
        Files {
            folder: device.join("replay"),
        }
    }

    /// The app wants what happens from now on: a new file for it, and whether there is one of the start before.
    pub fn begin(&self) -> Option<(File, bool)> {
        if !self.folder.join("on").exists() {
            return None;
        }
        let [now, before] = ["now", "before"].map(|it| self.folder.join(it));
        // A job in the background is no start that a user saw.
        let seen = |text: String| {
            text.lines()
                .any(|it| it.split(' ').nth(1) == Some("window"))
        };
        if fs::read_to_string(&now).is_ok_and(seen) {
            fs::rename(&now, &before).ok()?;
        }
        Some((File::create(now).ok()?, before.exists()))
    }

    pub fn record(&self, on: bool) -> std::io::Result<()> {
        if on {
            fs::create_dir_all(&self.folder)?;
            return fs::write(self.folder.join("on"), "");
        }
        match fs::remove_dir_all(&self.folder) {
            Err(why) if why.kind() != std::io::ErrorKind::NotFound => Err(why),
            _ => Ok(()),
        }
    }

    pub fn read(&self, name: &str) -> Option<String> {
        fs::read_to_string(self.folder.join(name)).ok()
    }
}

/// Where a recording goes.
pub enum To {
    /// Its user agreed before.
    File(File),
    /// For `Replay.lately`. Nobody has agreed yet, so nothing that they type or draw is in it.
    Memory,
    /// The app runs in `drip`. `lately` says that a phone had it only in memory, so `Replay.now` had nothing.
    Replay { lately: bool },
}

/// What an app asks for.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Which {
    Now,
    Before,
    Lately,
}

/// The newest lines, after the beginning got too large. A person can read them, and no replay can go through them.
#[derive(Default)]
struct Newest {
    lines: VecDeque<String>,
    size: usize,
}

impl Newest {
    fn add(&mut self, lines: &str) {
        for line in lines.lines() {
            let cut = line.floor_char_boundary(LINE);
            let end = if cut < line.len() { " ..\n" } else { "\n" };
            let line = format!("{}{end}", &line[..cut]);
            self.size += line.len();
            self.lines.push_back(line);
        }
        while self.size > NEWEST
            && let Some(line) = self.lines.pop_front()
        {
            self.size -= line.len();
        }
    }

    /// From the first one that says when it was.
    fn text(&self) -> String {
        let has_time = |line: &&String| line.starts_with(|it: char| it.is_ascii_digit());
        let lines = self.lines.iter().skip_while(|it| !has_time(it));
        lines.map(String::as_str).collect()
    }
}

/// What an app has for this. Both are nothing for most apps.
#[derive(Default)]
pub struct Replays {
    /// Only on a phone.
    pub files: Option<Files>,
    pub recorder: Option<Recorder>,
}

impl Replays {
    /// For the app: what happened since this start, or in the one before.
    pub fn text(&mut self, which: Which) -> Option<String> {
        if let (Some(files), Which::Before) = (&self.files, which) {
            return files.read("before");
        }
        let recorder = self.recorder.as_mut()?;
        match (&recorder.to, which) {
            (To::Replay { .. }, Which::Before) => recorder.before.then(|| recorder.text.clone()),
            (To::Memory | To::Replay { lately: true }, Which::Now) => None,
            (To::Replay { .. }, _) => Some(recorder.text.clone()),
            (To::File(_), _) => {
                recorder.moved();
                self.files.as_ref()?.read("now")
            }
            (To::Memory, _) => {
                recorder.moved();
                Some(format!("{}{}", recorder.text, recorder.newest.text()))
            }
        }
    }

    /// In a replay nothing changes, because nothing is kept.
    pub fn record(&mut self, on: bool) -> std::io::Result<()> {
        let Some(files) = &self.files else {
            return Ok(());
        };
        if !on {
            self.recorder = None;
        }
        files.record(on)
    }
}

/// An event that is worked on now.
pub struct Line {
    kind: u8,
    node: Id,
    name: &'static str,
    /// Empty for what has nothing to do with a part of the screen.
    way: String,
    is_private: bool,
    rest: String,
}

/// The last move of a scroll or a finger, which changed nothing, or something hidden. The next one takes its place, so nobody can count the
/// letters of a password or the keys of a PIN.
struct Moves {
    kind: u8,
    node: Id,
    is_hidden: bool,
    round: u64,
    ms: u64,
    line: String,
}

pub struct Recorder {
    /// Where the random numbers of the app begin.
    pub random: u64,
    /// The app has something of the start before.
    pub before: bool,
    kinds: Kinds,
    /// What the clock of the phone said at 0.
    clock: i64,
    to: To,
    /// All of it when there is no file.
    pub text: String,
    newest: Newest,
    size: usize,
    is_full: bool,
    /// Milliseconds since the engine began.
    ms: u64,
    /// How often the engine looked what is new, and when it was that a line was written.
    round: u64,
    written: Option<u64>,
    moves: Option<Moves>,
    /// What the app did since the last line.
    did: String,
    calls: HashMap<u64, (String, usize)>,
    /// How often each effect was asked for.
    asked: HashMap<String, usize>,
    /// Answers already waiting at startup or activation, keyed just like an ordinary answer.
    pub immediate: HashMap<(String, usize), Vec<Value>>,
}

impl Recorder {
    /// `module` is what the engine runs, and `sha` the name of its bytes.
    pub fn new(
        module: &Checked,
        sha: &str,
        release: &str,
        now: Now,
        random: u64,
        to: To,
        before: bool,
    ) -> Self {
        let ms = now.run.as_millis() as u64;
        let mut it = Recorder {
            random,
            before,
            kinds: Kinds::new(module),
            clock: now.clock - ms as i64,
            to,
            text: String::new(),
            newest: Newest::default(),
            size: 0,
            is_full: false,
            ms,
            round: 0,
            written: None,
            moves: None,
            did: String::new(),
            calls: HashMap::new(),
            asked: HashMap::new(),
            immediate: HashMap::new(),
        };
        let release = if release.is_empty() { "none" } else { release };
        it.write(&format!(
            "drip replay 1\nrelease {release}\nmodule {sha}\nclock {}\nrandom {random}\n",
            it.clock
        ));
        if before {
            it.write("before\n");
        }
        if matches!(it.to, To::Memory | To::Replay { lately: true }) {
            it.write("lately\n");
        }
        it.timed("start");
        it
    }

    /// The engine looks what is new. From here on it has whole milliseconds, so that a replay counts the same.
    pub fn moment(&mut self, now: Now) -> Now {
        self.ms = now.run.as_millis() as u64;
        self.round += 1;
        if (now.clock - self.clock - self.ms as i64).abs() > DRIFT {
            self.clock = now.clock - self.ms as i64;
            self.write(&format!("clock {}\n", self.clock));
        }
        Now {
            clock: self.clock + self.ms as i64,
            run: Duration::from_millis(self.ms),
        }
    }

    /// Before the engine hears of it. Afterwards, what it is about can be gone.
    pub fn event(&mut self, live: &mut Live<Vm>, bytes: &[u8]) -> Option<Line> {
        live.views.set = Some(vec![]);
        let shape = EVENTS.iter().find(|it| Some(&it.number) == bytes.first())?;
        let mut left = &bytes[1..];
        let node = if shape.has_node {
            u32::from_le_bytes(take(&mut left)?)
        } else {
            0
        };
        let mut line = Line {
            kind: shape.number,
            node,
            name: shape.name,
            way: String::new(),
            is_private: false,
            rest: String::new(),
        };
        if shape.has_node {
            let way = live.views.way_of(node);
            if way.steps.is_empty() {
                return None;
            }
            line.is_private = way.is_private()
                || matches!(self.to, To::Memory)
                    && matches!(shape.number, TYPED | DROPPED | STROKES);
            line.way = way.to_string();
        }
        let shown = live.views.size_and_content(node);
        match shape.number {
            TAP => {
                // How large the part is could say how long a text in it is.
                let ([width, height], _) = shown?;
                for size in [width, height] {
                    let at = f32::from_le_bytes(take(&mut left)?);
                    let at = (at * 1000.0 / size.max(1) as f32).round();
                    _ = write!(line.rest, " {}", at as i32);
                }
            }
            TYPED => {
                left = left.get(8..)?;
                line.is_private |=
                    matches!(shown, Some((_, Some(Content::Input(it)))) if it.is_hidden());
                line.rest = String::from_utf8_lossy(left).into_owned();
            }
            DROPPED => {
                let len = u32::from_le_bytes(take(&mut left)?) as usize;
                if len == 0 {
                    return None;
                }
                let bytes = left.get(..len)?;
                line.rest = String::from_utf8_lossy(bytes).into_owned();
            }
            STROKES if line.is_private => line.rest = " hidden".into(),
            STROKES => {
                let count = u16::from_le_bytes(take(&mut left)?);
                _ = write!(line.rest, " {count}");
                for _ in 0..count {
                    let x = f32::from_le_bytes(take(&mut left)?);
                    let y = f32::from_le_bytes(take(&mut left)?);
                    let force = f32::from_le_bytes(take(&mut left)?);
                    let time = i32::from_le_bytes(take(&mut left)?);
                    _ = write!(line.rest, " {x:?} {y:?} {force:?} {time}");
                }
            }
            CALLED => {
                let number = i64::from_le_bytes(take(&mut left)?);
                let values = Reader::new(left, 0).all(0).ok()?;
                let functions = live.views.functions(node);
                // One from before, which nobody hears.
                let which = functions.iter().position(|it| it.0 == number)?;
                let (_, start, marks) = &functions[which];
                let (types, hides) = self.kinds.call(live.vm.text(*start), marks)?;
                _ = write!(line.rest, " {which}");
                put_all(&mut line.rest, &self.kinds, &types, &hides, &values);
            }
            PICTURED if line.is_private => line.rest = " hidden".into(),
            SELECTED
                if line.is_private
                    || matches!(shown, Some((_, Some(Content::Input(it)))) if it.is_hidden()) =>
            {
                line.is_private = true;
                line.rest = " hidden".into();
            }
            CAPTURED => {
                let token = u32::from_le_bytes(take(&mut left)?);
                let ok = take::<1>(&mut left)?[0];
                let len = u32::from_le_bytes(take(&mut left)?) as usize;
                let text = std::str::from_utf8(left.get(..len)?).ok()?;
                _ = write!(line.rest, " {token} {ok} {}", quoted(text));
            }
            _ => {
                for kind in shape.rest.bytes() {
                    _ = match kind {
                        b'b' => write!(line.rest, " {}", take::<1>(&mut left)?[0]),
                        b'h' => write!(line.rest, " {}", u16::from_le_bytes(take(&mut left)?)),
                        b'i' => write!(line.rest, " {}", i32::from_le_bytes(take(&mut left)?)),
                        _ => write!(line.rest, " {:?}", f32::from_le_bytes(take(&mut left)?)),
                    };
                }
            }
        }
        Some(line)
    }

    /// The engine has done all that came of it.
    pub fn ended(&mut self, live: &mut Live<Vm>, line: Option<Line>) {
        let set = live.views.set.take().unwrap_or_default();
        let Some(mut line) = line else {
            return self.rest(live);
        };
        let hides = gives_private(&self.kinds, &live.vm, &set);
        let is_hidden = hides || matches!(line.kind, TYPED | DROPPED) && line.is_private;
        if hides && !matches!(line.kind, TYPED | DROPPED) {
            // Which part it was is hidden too, so another key of a PIN pad is the same.
            line.node = 0;
        }
        let text = match line.kind {
            TYPED | DROPPED if is_hidden => format!("{} {} hidden", line.name, line.way),
            TYPED | DROPPED => format!("{} {} {}", line.name, line.way, quoted(&line.rest)),
            _ if hides => format!("{} hidden", line.name),
            _ => {
                if line.kind == SCROLLED
                    && let Some((row, away)) = live.views.list_top(line.node)
                {
                    line.rest = format!(" row {row} {away}");
                }
                let space = if line.way.is_empty() { "" } else { " " };
                format!("{}{space}{}{}", line.name, line.way, line.rest)
            }
        };
        let is_move = match line.kind {
            SCROLLED => true,
            // Neither its begin nor its end.
            DRAG => line.rest.starts_with(" 1"),
            _ => false,
        };
        let own = (line.kind, line.node, is_hidden);
        let same = |it: &Moves| (it.kind, it.node, it.is_hidden) == own;
        if self.moves.as_ref().is_some_and(same) {
            self.moves = None;
        }
        self.moved();
        if (is_hidden || is_move && set.is_empty()) && self.did.is_empty() {
            self.moves = Some(Moves {
                kind: line.kind,
                node: line.node,
                is_hidden,
                round: self.round,
                ms: self.ms,
                line: text,
            });
            return;
        }
        self.timed(&text);
        self.rest(live);
    }

    /// Before the engine hears of it. Nothing for what changes nothing in the app.
    pub fn news(&mut self, live: &Live<Vm>, news: &News) -> Option<String> {
        Some(match news {
            News::Answer { call, results } => {
                let (effect, nth) = self.calls.remove(call)?;
                let mut line = format!("answer {} {nth}", without_hosts(&effect).0);
                let (types, hides) = self.kinds.effects.get(&effect)?;
                put_all(&mut line, &self.kinds, types, hides, results);
                line
            }
            News::Happened { event, inputs } | News::Wakes { event, inputs, .. } => {
                let mut line = match news {
                    // One that waits longer than this for `main` never happens.
                    News::Wakes { most, .. } => format!("wakes {event} {}", most.as_millis()),
                    _ => format!("happened {event}"),
                };
                let hearer = || {
                    let (start, marks) = live.views.hearer(event)?;
                    Some((live.vm.text(start), marks))
                };
                match self.kinds.event(event, inputs.len(), hearer) {
                    Some((types, hides)) => put_all(&mut line, &self.kinds, &types, &hides, inputs),
                    // Nothing says what is private in it.
                    None => line += &" hidden".repeat(inputs.len()),
                }
                line
            }
            News::Active => "active".into(),
            News::Background => "background".into(),
            News::Online => "online".into(),
            News::Renderer => "renderer".into(),
            News::Leaves => "leaves".into(),
            News::Job(job) => format!("job {} {}", job.name, job.most.as_millis()),
            // A replay has only one version, so this is the end of it.
            News::Edit(_) => {
                self.moved();
                self.timed("edit");
                return None;
            }
            News::Trouble(_) | News::Drawn | News::Returns | News::Lines(_) => return None,
        })
    }

    /// The engine ends for the next release, and so does this recording.
    pub fn restart(&mut self) {
        self.moved();
        self.timed("restart");
    }

    /// Something else than an event of the renderer: news, or only time.
    pub fn heard(&mut self, live: &mut Live<Vm>, line: Option<String>) {
        if let Some(line) = line {
            self.moved();
            self.timed(&line);
        }
        self.rest(live);
    }

    pub fn asks(&mut self, call: u64, effect: &str) {
        let name = without_hosts(effect).0;
        let nth = self.asked.entry(name.into()).or_default();
        *nth += 1;
        _ = writeln!(self.did, "> ask {name} {nth}");
        self.calls.insert(call, (effect.into(), *nth));
    }

    pub fn immediate_answer(&mut self, call: u64) -> Option<News> {
        let results = self.immediate.remove(self.calls.get(&call)?)?;
        Some(News::Answer { call, results })
    }

    /// Keep the answer with the step that asked, even when the step hasn't been written yet.
    pub fn answered_at_once(&mut self, live: &Live<Vm>, answer: &News) {
        if let Some(line) = self.news(live, answer) {
            _ = writeln!(self.did, "> {line}");
        }
    }

    pub fn call_of(&self, effect: &str, nth: usize) -> Option<u64> {
        let mut calls = self.calls.iter();
        let is = |it: &(String, usize)| it.1 == nth && without_hosts(&it.0).0 == effect;
        calls.find(|it| is(it.1)).map(|it| *it.0)
    }

    pub fn waits(&self) -> Vec<String> {
        let mut calls: Vec<_> = self.calls.iter().collect();
        calls.sort();
        let names = calls.into_iter().map(|it| without_hosts(&it.1.0).0);
        names.map(String::from).collect()
    }

    /// Whether `drip` goes through it, and not a phone.
    pub fn is_replay(&self) -> bool {
        matches!(self.to, To::Replay { .. })
    }

    pub fn cancels(&mut self, call: u64) {
        self.calls.remove(&call);
    }

    /// A worker is done. A replay does the same work again, so what came of it isn't here. Only a bug is, when it comes from what else ran:
    /// too little memory, or too many calls.
    pub fn worked(&mut self, done: &Done) -> Option<String> {
        let (effect, nth) = self.calls.remove(&done.call)?;
        let mut line = format!("worked {} {nth}", without_hosts(&effect).0);
        if let Err(failure) = &done.result
            && (failure.bug == Bug::Memory || failure.places.is_empty())
        {
            _ = write!(line, " {failure}");
        }
        Some(line)
    }

    pub fn tells(&mut self, effect: &str) {
        _ = writeln!(self.did, "> tell {}", without_hosts(effect).0);
    }

    pub fn bug(&mut self, bug: &str) {
        _ = writeln!(self.did, "> bug {bug}");
    }

    /// Writes what the app read and did since the last line.
    pub fn rest(&mut self, live: &mut Live<Vm>) {
        let reads = live.saved().and_then(|it| it.reads.as_mut());
        let read = reads.map(|it| std::mem::take(&mut it.read));
        let mut lines = String::new();
        for (first, kept) in read.unwrap_or_default() {
            let Some((state, _)) = live.vm.state_of(first) else {
                continue;
            };
            _ = write!(lines, "saved {}", state.name);
            if let Some(kept) = kept
                && let Some((types, hides)) = self.kinds.states.get(&state.name)
            {
                let mut rows = Rows::new(&kept.rows);
                for (at, (&ty, value)) in types.iter().zip(&kept.values).enumerate() {
                    lines.push(' ');
                    let hides = hides.at(at, None);
                    put(&mut lines, &self.kinds, ty, value, hides, &mut rows);
                }
                rows.put(&mut lines, &self.kinds);
            }
            lines.push('\n');
        }
        lines += &std::mem::take(&mut self.did);
        if !lines.is_empty() {
            self.moved();
            self.write(&lines);
        }
    }

    /// Something else comes after the last move.
    pub fn moved(&mut self) {
        if let Some(it) = self.moves.take() {
            let now = (self.round, self.ms);
            (self.round, self.ms) = (it.round, it.ms);
            self.timed(&it.line);
            (self.round, self.ms) = now;
        }
    }

    fn timed(&mut self, line: &str) {
        if self.written == Some(self.round) {
            self.write(&format!("+ {line}\n"));
        } else {
            self.written = Some(self.round);
            self.write(&format!("{} {line}\n", self.ms));
        }
    }

    fn write(&mut self, lines: &str) {
        if !self.is_full {
            self.size += lines.len();
            let most = match self.to {
                To::Memory => MOST_IN_MEMORY,
                _ => MOST,
            };
            self.is_full = self.size > most;
            let lines = if self.is_full { "full\n" } else { lines };
            match &mut self.to {
                // What isn't written is missing, and the app goes on.
                To::File(file) => self.is_full |= file.write_all(lines.as_bytes()).is_err(),
                _ => self.text += lines,
            }
            if !self.is_full {
                return;
            }
        }
        if let To::Memory = self.to {
            self.newest.add(lines);
        }
    }
}

fn take<const N: usize>(from: &mut &[u8]) -> Option<[u8; N]> {
    let (own, rest) = from.split_first_chunk::<N>()?;
    *from = rest;
    Some(*own)
}

fn put_all(line: &mut String, kinds: &Kinds, types: &[u16], hides: &Hides, values: &[Value]) {
    // From a plugin that gives something else than it promised. The app doesn't take it.
    if types.len() != values.len() {
        *line += &" hidden".repeat(values.len());
        return;
    }
    for (at, (&ty, value)) in types.iter().zip(values).enumerate() {
        line.push(' ');
        let hides = hides.at(at, None);
        put(line, kinds, ty, value, hides, &mut Rows::new(&[]));
    }
}

/// Whether one of these cells has something private now that isn't empty. A tap that did this may be a key of a PIN pad, so where it was
/// says what the user typed.
fn gives_private(kinds: &Kinds, vm: &Vm, set: &[Cell]) -> bool {
    let mut seen = HashSet::new();
    set.iter().any(|&cell| {
        let (is_hidden, at, ty, values) = match cell {
            Cell::State { scope, value } => {
                let Some((state, at)) = vm.state_of(value) else {
                    return true;
                };
                let Some(hides) = hidden(&state.means) else {
                    return false;
                };
                let values = vm.state_values(scope, value - at as u32);
                let ty = kinds.states.get(&state.name).and_then(|it| it.0.get(at));
                (hides.at(at, None), at, ty, values)
            }
            Cell::Field { column, row } => {
                let (name, at) = vm.field_of(column);
                let Some(hides) = hidden(name) else {
                    return false;
                };
                let record = vm.record(column);
                let values = vm.row_values(drip_code::border::Row { record, row });
                let ty = kinds.fields.get(name).and_then(|it| it.get(at));
                let first = values.as_ref().and_then(|it| it.first());
                (hides.at(at, first), at, ty, values)
            }
        };
        match (ty, values.as_ref().and_then(|it| it.get(at))) {
            (Some(&ty), Some(value)) => holds(kinds, vm, ty, value, is_hidden, &mut seen),
            // It's gone already, or from another version. It may have been.
            _ => true,
        }
    })
}

fn holds(
    kinds: &Kinds,
    vm: &Vm,
    ty: u16,
    value: &Value,
    is_hidden: bool,
    seen: &mut HashSet<drip_code::border::Row>,
) -> bool {
    let is_empty = match value {
        Value::Nil | Value::Int(0) | Value::Bool(false) => true,
        Value::Num(number) => *number == 0.0,
        Value::Text(text) => text.is_empty(),
        Value::List(items) => items.is_empty(),
        Value::Map(entries) => entries.is_empty(),
        _ => false,
    };
    if is_empty || is_hidden {
        return !is_empty;
    }
    match (kinds.inside(ty), value) {
        (Type::List(of), Value::List(items)) => {
            let mut items = items.iter();
            items.any(|it| holds(kinds, vm, of, it, false, seen))
        }
        (Type::Map(_, of), Value::Map(entries)) => {
            let mut entries = entries.iter();
            entries.any(|it| holds(kinds, vm, of, &it.1, false, seen))
        }
        (Type::Record(record), Value::Row(row)) => {
            if !seen.insert(*row) {
                return false;
            }
            let (types, hides) = &kinds.records[usize::from(record)];
            let fields = vm.row_values(*row).unwrap_or_default();
            let first = fields.first();
            let mut fields = types.iter().zip(&fields).enumerate();
            fields.any(|(at, (&ty, value))| holds(kinds, vm, ty, value, hides.at(at, first), seen))
        }
        _ => false,
    }
}
