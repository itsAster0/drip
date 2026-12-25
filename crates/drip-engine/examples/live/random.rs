//! Random apps and random steps. Every number in a step is chosen while the app runs, so that most steps hit something
//! that is there. The apps follow the rules that the compiler and the check will enforce: a function belongs to one kind of
//! scope, and only names what exists there.

use crate::toy::{ANSWERS, App, Ins, Managed, Module, Tells, View};
use drip_engine::live::{APP, Out};
use drip_fuzz::Rng;
use std::io::{self, Write};

const STEPS: usize = 50;

/// The kinds of scopes, and the one that each is in. Kind 0 is the app. The last two are for sources with inputs.
const AROUND: [Option<u32>; 6] = [None, Some(0), Some(1), Some(0), Some(0), Some(1)];
const INPUTS: std::ops::Range<u32> = 4..6;

// The names in each kind of scope, after 100 times the kind. Each second state and source holds a record.
const EVENTS: [u32; 4] = [0, 1, 2, 3];
const SINGLES: [u32; 2] = [10, 11];
const STATES: [u32; 4] = [20, 21, 22, 23];
const SOURCES: [u32; 2] = [30, 31];
/// Functions that run as parts. They can have parts too, but only later ones, or there would be no end.
const PARTS: [u32; 3] = [40, 41, 42];
/// Functions with `after`
const AFTERS: [u32; 2] = [5, 6];
/// Functions with `every`
const EVERIES: [u32; 2] = [7, 8];
/// The source that the engine looks after, and its other states
const MANAGED: u32 = SOURCES[0];
const OLD: u32 = 50;
const LOADING: u32 = 60;
const UPDATED: u32 = 70;
const FRESH: u32 = 80;
const KEEP: u32 = 90;

/// The effect that an `every` waits with
const WAIT: u32 = 9;

const NUMBERS: [usize; 4] = [0, 1, 2, 3];
const RECORDS: [usize; 3] = [4, 5, 6];
const NUMBER_FIELD: u32 = 20;
const RECORD_FIELD: u32 = 21;

fn kinds_around(kind: u32) -> Vec<u32> {
    std::iter::successors(Some(kind), |&k| AROUND[k as usize]).collect()
}

/// The views that a screen can show
const VIEWS: [u32; 3] = [1, 2, 3];

/// `views` are those of its version. Without any, it says nothing about screens.
fn function(rng: &mut Rng, kind: u32, name: u32, singles: &[u32], views: &[u32]) -> Vec<Ins> {
    let around = kinds_around(kind);
    let mut code = Vec::new();
    // Without these, an account or a semester would rarely be open.
    if name == EVENTS[0] || name == EVENTS[1] && kind == 0 {
        let inner = (1..4).filter(|&k| AROUND[k as usize] == Some(kind));
        if let Some(inner) = inner.clone().nth(name as usize) {
            code.push(Ins::Enter(0, inner, 1 + rng.below(2) as u64));
        }
    }
    // Registers that surely hold a record
    let mut made: Vec<usize> = Vec::new();
    for _ in 0..1 + rng.below(10) {
        let up = rng.below(around.len());
        let there = around[up] * 100;
        let (n, r) = (rng.pick(&NUMBERS), rng.pick(&RECORDS));
        let known = if made.is_empty() || rng.percent(3) {
            r
        } else {
            rng.pick(&made)
        };
        // `after` runs again after everything that a source does, so one that begins a fetch can go on without an end.
        let asks = EVENTS.contains(&name) || EVERIES.contains(&name);
        let says = !views.is_empty() && !AFTERS.contains(&name) && !SOURCES.contains(&name);
        let says = says && !EVERIES.contains(&name);
        let ins = match rng.below(if says { 152 } else { 132 }) {
            132..152 => {
                let what = match rng.below(20) {
                    0..=5 => Tells::Go,
                    6..=7 => Tells::Open,
                    8..=13 => Tells::Ask,
                    _ => Tells::Back,
                };
                if !matches!(what, Tells::Back) {
                    code.push(Ins::Num(n, rng.pick(views).into()));
                }
                code.push(Ins::Tell(what, n));
                if !matches!(what, Tells::Ask) {
                    continue;
                }
                Ins::Call(rng.pick(&NUMBERS), ANSWERS, n, rng.percent(50))
            }
            // `refresh()`, `expire()` and a value by hand
            114..=122 if asks => {
                let (state, value) = rng.pick(&[
                    (LOADING, 1),
                    (LOADING, 1),
                    (OLD, 1),
                    (OLD, 1),
                    (UPDATED, -1),
                ]);
                code.push(Ins::Num(n, value));
                Ins::Write(up, there + state, n)
            }
            // It says so of itself.
            114..=115 if name == MANAGED => {
                code.push(Ins::Num(n, 1));
                Ins::Write(0, kind * 100 + OLD, n)
            }
            // `get()`
            123..=126 if asks || SOURCES.contains(&name) => {
                Ins::Single(rng.pick(&NUMBERS), there + MANAGED, up, n, rng.percent(50))
            }
            114..=126 => continue,
            127..=128 => {
                code.push(Ins::Num(n, rng.below(5) as i64 * 700));
                Ins::Write(up, there + rng.pick(&[FRESH, KEEP]), n)
            }
            129..=130 => Ins::Read(n, up, there + rng.pick(&[OLD, LOADING, UPDATED])),
            131 => {
                let inner =
                    (1..AROUND.len() as u32).filter(|&k| AROUND[k as usize] == Some(around[up]));
                let inner: Vec<u32> = inner.collect();
                if inner.is_empty() {
                    continue;
                }
                Ins::Forget(up, rng.pick(&inner), 1 + rng.below(3) as u64)
            }
            0..=7 => Ins::Num(n, rng.below(10) as i64),
            8..=17 => Ins::Add(n, rng.pick(&NUMBERS), 1 + rng.below(5) as i64),
            18..=24 => Ins::Read(n, up, there + rng.pick(&[20, 22, 30])),
            25..=30 => {
                made.retain(|&m| m != r);
                if rng.percent(70) {
                    made.push(r);
                }
                Ins::Read(r, up, there + rng.pick(&[21, 23, 31]))
            }
            31..=37 => Ins::Write(up, there + rng.pick(&[20, 22, 30]), n),
            38..=43 => Ins::More(up, there + rng.pick(&[20, 22, 30]), n),
            44..=50 => Ins::Write(up, there + rng.pick(&[21, 23, 31]), known),
            51..=58 => {
                made.push(r);
                Ins::Make(r)
            }
            59..=71 if made.is_empty() => {
                made.push(r);
                Ins::Make(r)
            }
            59..=61 => Ins::Get(n, known, NUMBER_FIELD),
            62..=64 => {
                made.retain(|&m| m != r);
                Ins::Get(r, known, RECORD_FIELD)
            }
            65..=71 => Ins::Set(known, NUMBER_FIELD, n),
            72..=75 => Ins::Set(known, RECORD_FIELD, r),
            76..=87 => {
                let input = if rng.percent(90) { n } else { known };
                Ins::Call(
                    rng.pick(&NUMBERS),
                    rng.below(3) as u32,
                    input,
                    rng.percent(50),
                )
            }
            88..=92 => {
                let here: Vec<u32> = singles
                    .iter()
                    .copied()
                    .filter(|s| s / 100 == around[up])
                    .collect();
                if here.is_empty() {
                    continue;
                }
                let input = if rng.percent(75) { n } else { known };
                Ins::Single(
                    rng.pick(&[1, 2, 3, 7]),
                    rng.pick(&here),
                    up,
                    input,
                    rng.percent(50),
                )
            }
            93..=95 => {
                let inner: Vec<u32> = (1..4)
                    .filter(|&k| AROUND[k as usize] == Some(around[up]))
                    .collect();
                if inner.is_empty() {
                    continue;
                }
                let kind = rng.pick(&inner);
                if rng.percent(60) {
                    Ins::Enter(up, kind, 1 + rng.below(2) as u64)
                } else {
                    Ins::Exit(up, kind)
                }
            }
            96 => Ins::Fail,
            97 => Ins::Bug,
            98..=99 => Ins::Done(if rng.percent(50) { n } else { known }),
            107..=109 => {
                let inner: Vec<u32> = INPUTS
                    .filter(|&k| AROUND[k as usize] == Some(around[up]))
                    .collect();
                if inner.is_empty() {
                    continue;
                }
                let kind = rng.pick(&inner);
                Ins::Peek(n, up, kind, 1 + rng.below(3) as u64, kind * 100 + 30)
            }
            110..=112 => Ins::Undo,
            113 if exit_after_undo(&code) => continue,
            113 => Ins::Quit,
            _ => {
                let later: Vec<u32> = PARTS.into_iter().filter(|&p| p > name).collect();
                if later.is_empty() {
                    continue;
                }
                let count = 1 + rng.below(3);
                let mut part = || {
                    let input = if rng.percent(90) {
                        rng.pick(&NUMBERS)
                    } else {
                        known
                    };
                    (kind * 100 + rng.pick(&later), input)
                };
                let parts = (0..count).map(|_| part()).collect();
                Ins::Together(rng.below(4 - count), parts, rng.percent(50))
            }
        };
        code.push(ins);
    }
    code.push(Ins::Done(if rng.percent(60) {
        1
    } else {
        rng.pick(&RECORDS)
    }));
    code
}

/// Since an `Undo` it only closed scopes, or tried to, or said something about the screens, which the compiler never does. When none was open, the engine says `undone` at a `Quit` here and otherwise
/// `stopped`. The model can't tell from the code, and only that word would differ.
fn exit_after_undo(code: &[Ins]) -> bool {
    let mut exits = false;
    for ins in code.iter().rev() {
        match ins {
            Ins::Undo => return exits,
            Ins::Exit(..) | Ins::Forget(..) | Ins::Tell(..) => exits = true,
            Ins::Num(..)
            | Ins::Add(..)
            | Ins::Read(..)
            | Ins::Peek(..)
            | Ins::Make(_)
            | Ins::Get(..) => {}
            _ => return false,
        }
    }
    false
}

/// The first version, or the next one with a few changes.
fn module(rng: &mut Rng, old: Option<&Module>, pages: bool) -> Module {
    let mut new = Module::default();
    for kind in 0..AROUND.len() as u32 {
        for name in STATES.into_iter().chain(SOURCES) {
            let name = kind * 100 + name;
            let before = old.map(|old| old.states.iter().find(|s| s.1 == name));
            match before {
                _ if rng.below(1000) < 8 => {}
                Some(Some(state)) => {
                    new.states
                        .push((kind, name, state.2 + u64::from(rng.below(1000) < 10)));
                }
                _ => new.states.push((kind, name, 0)),
            }
        }
        let name = |short| kind * 100 + short;
        let value = new.states.iter().find(|s| s.1 == name(MANAGED)).copied();
        if let Some((.., shape)) = value {
            // Their types say the type of the value too.
            for state in [OLD, LOADING, UPDATED] {
                new.states.push((kind, name(state), shape));
            }
            let mut time = |state| {
                let had = old.is_none_or(|old| old.states.iter().any(|s| s.1 == name(state)));
                let has = rng.percent(if had { 80 } else { 10 });
                has.then(|| new.states.push((kind, name(state), 0)));
                has.then_some(name(state))
            };
            let (fresh, keep) = (time(FRESH), time(KEEP));
            new.sources.push(Managed {
                kind,
                name: name(MANAGED),
                updated: name(UPDATED),
                old: name(OLD),
                loading: name(LOADING),
                fresh,
                keep,
            });
        }
    }
    new.many = INPUTS.collect();
    for name in VIEWS.into_iter().filter(|_| pages) {
        if rng.percent(90) {
            let shows = rng.percent(50).then_some(MANAGED);
            new.views.push(View {
                name,
                shows: shows.into_iter().collect(),
                buttons: EVENTS.into_iter().filter(|_| rng.percent(60)).collect(),
            });
        }
    }
    let views: Vec<u32> = new.views.iter().map(|view| view.name).collect();
    // A function that names state which is gone can't be built. So all of them stay in some version until then.
    let has = |name: &u32| new.states.iter().any(|s| s.1 == *name);
    let singles: Vec<u32> = (0..4)
        .flat_map(|kind| SINGLES.map(|s| kind * 100 + s))
        .filter(|_| rng.percent(95))
        .collect();
    for kind in 0..AROUND.len() as u32 {
        for short in EVENTS
            .into_iter()
            .chain(SINGLES)
            .chain(SOURCES)
            .chain(PARTS)
            .chain(AFTERS)
            .chain(EVERIES)
        {
            let name = kind * 100 + short;
            let exists = match short {
                10..20 => singles.contains(&name),
                // They are here only to be fetched, with their parts.
                0..10 if INPUTS.contains(&kind) => false,
                30..40 => has(&name),
                40.. => true,
                5..9 => rng.percent(50),
                _ => rng.percent(97),
            };
            if !exists {
                continue;
            }
            let fits = |code: &&Vec<Ins>| {
                code.iter().all(|ins| match ins {
                    Ins::Read(_, _, name)
                    | Ins::Write(_, name, _)
                    | Ins::More(_, name, _)
                    | Ins::Peek(_, _, _, _, name) => has(name),
                    Ins::Single(_, name, ..) if name % 100 == MANAGED => has(name),
                    Ins::Single(_, name, ..) => singles.contains(name),
                    _ => true,
                })
            };
            let same = old.and_then(|old| old.funcs.iter().find(|f| f.0 == name));
            let goes = |code: &&Vec<Ins>| {
                code.windows(2).all(|two| match two {
                    [_, Ins::Tell(Tells::Back, _)] => true,
                    [Ins::Num(_, view), Ins::Tell(..)] => views.contains(&(*view as u32)),
                    _ => true,
                })
            };
            let same = same.map(|f| &f.1).filter(fits).filter(goes);
            let same = same.filter(|_| rng.percent(75));
            let code = same.cloned().unwrap_or_else(|| {
                let mut code = function(rng, kind, short, &singles, &views);
                code.retain(|ins| fits(&&vec![ins.clone()]));
                if EVERIES.contains(&short) {
                    // It begins with its wait. One that has a bug there never comes again.
                    if rng.percent(10) {
                        code = vec![Ins::Bug];
                    } else {
                        code.insert(0, Ins::Call(3, WAIT, 0, false));
                    }
                }
                code
            });
            new.funcs.push((name, code));
            if AFTERS.contains(&short) {
                new.after.push((kind, name));
            }
            if EVERIES.contains(&short) {
                new.every.push((kind, name));
            }
        }
    }
    // Only states with numbers have a first value here. Sources with inputs have none in the model.
    for &(kind, name, _) in &new.states {
        if !INPUTS.contains(&kind) && [20, 22].contains(&(name % 100)) && rng.percent(40) {
            // The engine keeps old code a little longer for a screen that wasn't drawn yet, and with it a bug there.
            let bug = kind != 0 && !pages && rng.percent(3);
            new.firsts
                .push((kind, name, (!bug).then(|| 1 + rng.below(9) as i64)));
        }
    }
    for source in &new.sources {
        let times = [source.fresh, source.keep].into_iter().flatten();
        for name in times.filter(|_| !INPUTS.contains(&source.kind)) {
            let first = rng.below(5) as i64 * 700;
            new.firsts.push((source.kind, name, Some(first)));
        }
    }
    // Nor can a `single fn` with `Quit`, or with parts that use `else undo`: that would end it without results for its callers.
    let undoes: Vec<u32> = (new.funcs.iter().map(|f| f.0))
        .filter(|&name| part_undoes(&new, name))
        .collect();
    // Nor can a source that a `get()` waits for.
    let waited = |name: &u32| singles.contains(name) || name % 100 == MANAGED;
    for (_, code) in new.funcs.iter_mut().filter(|f| waited(&f.0)) {
        code.retain(|ins| match ins {
            Ins::Together(_, parts, _) => !parts.iter().any(|p| undoes.contains(&p.0)),
            Ins::Quit => false,
            _ => true,
        });
    }
    new
}

/// The function has a `Quit` or an `else undo`, or one of its parts does.
fn part_undoes(module: &Module, name: u32) -> bool {
    let func = module.funcs.iter().find(|f| f.0 == name);
    func.is_some_and(|(_, code)| {
        code.iter().any(|ins| match ins {
            Ins::Call(.., undo) | Ins::Single(.., undo) => *undo,
            Ins::Quit => true,
            Ins::Together(_, parts, undo) => {
                *undo || parts.iter().any(|p| part_undoes(module, p.0))
            }
            _ => false,
        })
    })
}

/// One app with its steps on one line of `apps`, and one line in `lines` for each step.
pub fn run(seed: u64, apps: &mut impl Write, lines: &mut impl Write) -> io::Result<()> {
    let rng = &mut Rng::new(seed);
    let pages = rng.percent(50);
    let mut modules = vec![module(rng, None, pages)];
    let mut steps = Vec::new();
    let mut app = App::new(modules[0].clone());
    if pages {
        app.opens();
    }
    // Nothing happened since everything was drawn.
    let mut drawn = false;
    let mut calls: Vec<u64> = Vec::new();
    let mut waiting: Vec<u64> = Vec::new();
    let mut now = 0;
    writeln!(lines, "run {seed}")?;
    // The model doesn't say when a new version's first value has a bug.
    let hear = |app: &mut App, calls: &mut Vec<u64>, waiting: &mut Vec<u64>| {
        let mut said = app.said();
        said.retain(|out| !matches!(out, Out::BadFirst));
        for out in &said {
            match *out {
                Out::Start { call, .. } => {
                    calls.push(call);
                    waiting.push(call);
                }
                Out::Cancel { call } => waiting.retain(|&c| c != call),
                _ => {}
            }
        }
        app.after_drawing(&said)
    };
    let line = hear(&mut app, &mut calls, &mut waiting);
    writeln!(lines, "begin: {line}")?;
    for step in 0..STEPS {
        let scopes: Vec<(u64, u32)> = app.live.scopes().collect();
        // Sometimes one that never was, or is closed already
        let (scope, kind) = if rng.percent(3) {
            let never = app.other_than_drawing(APP + rng.below(60) as u64);
            (never, rng.below(4) as u32)
        } else {
            rng.pick(&scopes)
        };
        // A function runs only in its own kind of scope.
        let kind = scopes.iter().find(|s| s.0 == scope).map_or(kind, |s| s.1);
        let source = kind * 100 + SOURCES[1];
        let managed = kind * 100 + MANAGED;
        // What the model calls it
        let place = app.number(scope);
        let mut answered = None;
        let (name, step) = match rng.below(154) {
            _ if step == 0 || rng.percent(12) => {
                now = match rng.below(10) {
                    0 => 1.max(now - 1 - rng.below(20_000) as i64),
                    1 => now + 1 + rng.below(1_000_000) as i64,
                    2..=5 => app.live.next_tick().map_or(now, |next| next.max(now)),
                    _ => now + 1 + rng.below(3_000) as i64,
                };
                now = now.max(1);
                app.tick(now);
                ("tick", format!("10 {now}"))
            }
            114..=134 if pages => {
                let func = rng.pick(&EVENTS);
                app.tap(func);
                ("tap", format!("12 {func}"))
            }
            135..=140 if pages => {
                app.back();
                ("back", "13".into())
            }
            84..=90 if pages && !drawn => ("draw", "14".into()),
            141..=149 if pages => ("draw", "14".into()),
            114..=149 => {
                let shown = rng.percent(65);
                app.look(scope, managed, shown);
                ("look", format!("9 {place} {managed} {}", u8::from(shown)))
            }
            150..=153 => {
                app.online();
                ("online", "11".into())
            }
            // Nothing else happens in the scope for some inputs.
            0..=36 if INPUTS.contains(&kind) => {
                app.refresh(scope, source);
                ("refresh", format!("3 {place} {source}"))
            }
            0..=36 => {
                let func = kind * 100 + rng.pick(&EVENTS);
                let input = rng.below(10) as i64;
                app.event(scope, func, input);
                ("event", format!("0 {place} {func} {input}"))
            }
            37..=70 => {
                let call = if waiting.is_empty() || rng.percent(10) {
                    // With screens only one that was there, because drawing takes numbers too.
                    let last = calls.last().map_or(5, |&call| call as usize);
                    let any = 1 + rng.below(if pages {
                        last.min(app.last())
                    } else {
                        last + 1
                    });
                    app.other_than_drawing(any as u64)
                } else {
                    rng.pick(&waiting)
                };
                answered = Some(call);
                let number = app.number(call);
                if rng.percent(35) {
                    app.answer(call, None);
                    ("answer", format!("2 {number}"))
                } else {
                    let value = rng.below(100) as i64;
                    app.answer(call, Some(value));
                    ("answer", format!("1 {number} {value}"))
                }
            }
            71..=80 => {
                app.refresh(scope, source);
                ("refresh", format!("3 {place} {source}"))
            }
            81..=83 => {
                app.leave(scope, source);
                ("leave", format!("4 {place} {source}"))
            }
            84..=90 => {
                let new = module(rng, modules.last(), pages);
                let now = rng.percent(40);
                modules.push(new.clone());
                app.load(new, now);
                ("load", format!("5 {} {}", modules.len() - 1, u8::from(now)))
            }
            100..=109 => {
                // Each kind of source belongs to one kind of scope, and there's always the app.
                let inside = |&k: &u32| AROUND[k as usize] == Some(kind);
                let (scope, kind) = match INPUTS.clone().find(inside) {
                    Some(inner) => (scope, inner),
                    None => (APP, INPUTS.start),
                };
                let (key, shown) = (1 + rng.below(3) as i64, rng.percent(60));
                app.source(scope, kind, key, shown);
                let shown = u8::from(shown);
                (
                    "source",
                    format!("7 {} {kind} {key} {shown}", app.number(scope)),
                )
            }
            110..=113 => {
                let kept = rng.below(3);
                app.forget(kept);
                ("forget", format!("8 {kept}"))
            }
            _ => {
                app.cleanup();
                ("move", "6".into())
            }
        };
        // While two versions are there, a screen that wasn't drawn yet could need the old one, which the model doesn't know.
        drawn = pages && (name == "draw" || app.live.versions().count() > 1 || rng.percent(50));
        steps.push(format!("{} {step}", u8::from(drawn)));
        if drawn && !app.draw() {
            writeln!(lines, "{name}: draws on")?;
            break;
        }
        let line = hear(&mut app, &mut calls, &mut waiting);
        waiting.retain(|&call| Some(call) != answered);
        writeln!(lines, "{name}: {line}")?;
    }
    write!(apps, "{seed} {}", modules.len())?;
    for module in &modules {
        write_module(module, apps)?;
    }
    writeln!(apps, " {} {}", steps.len(), steps.join(" "))
}

/// Numbers only: how many there are of something, then each of them. An instruction starts with its place in the model's list.
fn write_module(module: &Module, to: &mut impl Write) -> io::Result<()> {
    write!(to, " {}", module.states.len())?;
    for (kind, name, shape) in &module.states {
        write!(to, " {kind} {name} {shape}")?;
    }
    write!(to, " {}", module.funcs.len())?;
    for (name, code) in &module.funcs {
        write!(to, " {name} {}", code.len())?;
        for ins in code {
            match ins {
                Ins::Num(r, n) => write!(to, " 0 {r} {n}"),
                Ins::Add(r, a, n) => write!(to, " 1 {r} {a} {n}"),
                Ins::Read(r, up, name) => write!(to, " 2 {r} {up} {name}"),
                Ins::Peek(r, up, kind, key, name) => {
                    write!(to, " 15 {r} {up} {kind} {key} {name}")
                }
                Ins::Write(up, name, a) => write!(to, " 3 {up} {name} {a}"),
                Ins::Make(r) => write!(to, " 4 {r}"),
                Ins::Get(r, a, name) => write!(to, " 5 {r} {a} {name}"),
                Ins::Set(a, name, r) => write!(to, " 6 {a} {name} {r}"),
                Ins::Call(r, effect, a, undo) => {
                    write!(to, " 7 {r} {effect} {a} {}", u8::from(*undo))
                }
                Ins::Single(r, name, up, a, undo) => {
                    write!(to, " 8 {r} {name} {up} {a} {}", u8::from(*undo))
                }
                Ins::Together(r, parts, undo) => {
                    write!(to, " 14 {r} {}", parts.len())?;
                    for (name, a) in parts {
                        write!(to, " {name} {a}")?;
                    }
                    write!(to, " {}", u8::from(*undo))
                }
                Ins::Enter(up, kind, key) => write!(to, " 9 {up} {kind} {key}"),
                Ins::Exit(up, kind) => write!(to, " 10 {up} {kind}"),
                Ins::Done(a) => write!(to, " 11 {a}"),
                Ins::Fail => write!(to, " 12"),
                Ins::Bug => write!(to, " 13"),
                Ins::Undo => write!(to, " 16"),
                Ins::Quit => write!(to, " 17"),
                Ins::Forget(up, kind, key) => write!(to, " 18 {up} {kind} {key}"),
                Ins::Tell(what, a) => write!(to, " 19 {} {a}", *what as u8),
                Ins::More(up, name, a) => write!(to, " 20 {up} {name} {a}"),
                Ins::Into(_) | Ins::Back => unreachable!("not in the model"),
            }?;
        }
    }
    write!(to, " {}", module.firsts.len())?;
    for (kind, name, first) in &module.firsts {
        match first {
            Some(n) => write!(to, " {kind} {name} 1 {n}")?,
            None => write!(to, " {kind} {name} 0")?,
        }
    }
    for starts in [&module.after, &module.every] {
        write!(to, " {}", starts.len())?;
        for (kind, name) in starts {
            write!(to, " {kind} {name}")?;
        }
    }
    write!(to, " {}", module.sources.len())?;
    for s in &module.sources {
        let (kind, name) = (s.kind, s.name);
        write!(to, " {kind} {name} {} {} {}", s.updated, s.old, s.loading)?;
        for time in [s.fresh, s.keep] {
            match time {
                Some(name) => write!(to, " 1 {name}")?,
                None => write!(to, " 0")?,
            }
        }
    }
    write!(to, " {}", module.views.len())?;
    for view in &module.views {
        write!(to, " {}", view.name)?;
        for all in [&view.shows, &view.buttons] {
            write!(to, " {}", all.len())?;
            for name in all {
                write!(to, " {name}")?;
            }
        }
    }
    Ok(())
}
