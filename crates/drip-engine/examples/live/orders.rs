//! Every order of a few steps: those in "Done when" of step 2 in docs/plan.md, an event with two parts, a source with
//! inputs, a source with its times, and one that only one version has. The apps and the steps are those of `model/Orders.lean`, which also says what is right.

use crate::toy::{ANSWERS, App, Ins, Managed, Module, Tells, View, number};
use drip_code::border::Value;
use drip_engine::live::Out;
use std::io::{self, Write};

/// The app of an order.
#[derive(Clone, Copy)]
pub enum What<'a> {
    /// Its version, and the shape of its source
    Fetch(i64, u64),
    /// How the event with two parts ends
    Split(&'a str),
}

/// What an order needs from an app, whoever interprets it.
pub trait Runs {
    fn start(what: What) -> Self;
    fn event(&mut self, scope: u64, func: u32);
    fn answer(&mut self, call: u64, answer: Option<i64>);
    fn refresh(&mut self, scope: u64, source: u32);
    fn load(&mut self, what: What, now: bool);
    fn cleanup(&mut self);
    fn said(&mut self) -> Vec<Out>;
    /// Number and kind of each open scope
    fn scopes(&self) -> Vec<(u64, u32)>;
    fn waits(&self) -> bool;
    fn line(&self, said: &[Out]) -> String;
}

fn module(what: What) -> Module {
    match what {
        What::Fetch(version, shape) => app(version, shape),
        What::Split(way) => splits(way),
    }
}

impl Runs for App {
    fn start(what: What) -> Self {
        App::new(module(what))
    }
    fn event(&mut self, scope: u64, func: u32) {
        self.event(scope, func, 0);
    }
    fn answer(&mut self, call: u64, answer: Option<i64>) {
        self.answer(call, answer);
    }
    fn refresh(&mut self, scope: u64, source: u32) {
        self.refresh(scope, source);
    }
    fn load(&mut self, what: What, now: bool) {
        self.load(module(what), now);
    }
    fn cleanup(&mut self) {
        self.cleanup();
    }
    fn said(&mut self) -> Vec<Out> {
        self.said()
    }
    fn scopes(&self) -> Vec<(u64, u32)> {
        self.live.scopes().collect()
    }
    fn waits(&self) -> bool {
        self.live.tasks().count() > 0
    }
    fn line(&self, said: &[Out]) -> String {
        format!("{} | {}", self.said_text(said), self.text(1))
    }
}

const STEPS: [&str; 6] = ["refresh", "load", "move", "switch", "reopen", "answer"];

/// The app has state 12, a record. Account is a scope of kind 1 with source 10, a record too.
fn app(version: i64, shape: u64) -> Module {
    use Ins::*;
    let fetch = vec![
        Make(1),
        Num(2, version),
        Set(1, 20, 2),
        Call(3, 7, 0, false),
        Set(1, 21, 3),
        Done(1),
    ];
    // One record that stays between two that don't
    let keep = vec![
        Make(1),
        Make(2),
        Num(3, 9),
        Set(2, 20, 3),
        Write(0, 12, 2),
        Make(1),
        Done(0),
    ];
    Module {
        states: vec![(0, 12, 0), (1, 10, shape)],
        funcs: vec![
            (1, vec![Enter(0, 1, 1), Done(0)]),
            (2, vec![Enter(0, 1, 2), Done(0)]),
            (3, keep),
            (10, fetch),
        ],
        ..Module::default()
    }
}

fn order<A: Runs>(out: &mut impl Write, kind: &str, steps: &[&str]) -> io::Result<()> {
    writeln!(out, "{kind}: {}", steps.join(" "))?;
    let mut app_now = A::start(What::Fetch(1, 0));
    app_now.event(1, 3);
    app_now.event(1, 1);
    app_now.said();
    let mut key = 1;
    // The first call of the refresh, and the account that made it
    let mut call = None;
    for &step in steps {
        match step {
            "refresh" => {
                let account = app_now.scopes()[1].0;
                app_now.refresh(account, 10);
            }
            "load" => app_now.load(What::Fetch(2, u64::from(kind != "same")), kind == "other"),
            "move" => app_now.cleanup(),
            "switch" => {
                app_now.event(1, 2);
                key = 2;
            }
            "reopen" => {
                app_now.event(1, 1);
                key = 1;
            }
            _ => {
                if let Some((call, key)) = call {
                    app_now.answer(call, Some(100 + key));
                }
            }
        }
        let said = app_now.said();
        if step == "refresh" {
            let started = said.iter().find_map(|out| match out {
                Out::Start { call, .. } => Some(*call),
                _ => None,
            });
            call = started.map(|call| (call, key));
        }
        line(out, step, &said, &app_now)?;
    }
    // What still waits gets its answer, so that everything ends. Only the refresh can wait.
    if let Some((call, key)) = call.filter(|_| app_now.waits()) {
        app_now.answer(call, Some(100 + key));
    }
    let said = app_now.said();
    line(out, "rest", &said, &app_now)
}

/// An event of the account has two parts. As `splits` in the model
fn splits(way: &str) -> Module {
    use Ins::*;
    let start = vec![
        Num(1, 1),
        Write(1, 12, 1),
        Together(2, vec![(5, 0), (6, 0)], way == "undone"),
        Num(1, 4),
        Write(0, 10, 1),
        Done(2),
    ];
    let first = vec![Num(1, 2), Write(1, 12, 1), Call(1, 5, 0, false), Done(1)];
    let second = vec![
        Num(1, 3),
        Write(1, 12, 1),
        Call(1, 6, 0, way == "inside"),
        if way == "good" { Done(1) } else { Fail },
    ];
    Module {
        states: vec![(0, 12, 0), (1, 10, 0)],
        funcs: vec![
            (1, vec![Enter(0, 1, 1), Done(0)]),
            (2, vec![Exit(0, 1), Done(0)]),
            (3, vec![Num(1, 9), Write(0, 12, 1), Done(0)]),
            (4, start),
            (5, first),
            (6, second),
        ],
        ..Module::default()
    }
}

fn order_split<A: Runs>(out: &mut impl Write, way: &str, steps: &[&str]) -> io::Result<()> {
    writeln!(out, "{way}: {}", steps.join(" "))?;
    let mut app = A::start(What::Split(way));
    app.event(1, 1);
    app.said();
    // Each call with its effect
    let mut calls = Vec::new();
    let answer = |app: &mut A, calls: &[(u64, u32)], wanted: u32| {
        for &(call, effect) in calls.iter().filter(|c| c.1 == wanted) {
            let fails = effect == 6 && way != "good";
            app.answer(call, (!fails).then_some(100 + i64::from(effect)));
        }
    };
    for &step in steps {
        match step {
            "start" => app.event(3, 4),
            "first" => answer(&mut app, &calls, 5),
            "second" => answer(&mut app, &calls, 6),
            "load" => app.load(What::Split(way), false),
            "close" => app.event(1, 2),
            _ => app.event(1, 3),
        }
        let said = app.said();
        for heard in &said {
            if let Out::Start { call, effect, .. } = *heard {
                calls.push((call, effect));
            }
        }
        line(out, step, &said, &app)?;
    }
    answer(&mut app, &calls, 5);
    answer(&mut app, &calls, 6);
    let said = app.said();
    line(out, "rest", &said, &app)
}

/// A source with one input in the account. As `seats` in the model
fn seats() -> Module {
    use Ins::*;
    Module {
        states: vec![(0, 12, 0), (1, 10, 0), (2, 10, 0)],
        funcs: vec![
            (1, vec![Enter(0, 1, 1), Done(0)]),
            (2, vec![Exit(0, 1), Done(0)]),
            (10, vec![Call(1, 7, 0, false), Done(1)]),
        ],
        ..Module::default()
    }
}

fn order_seats(out: &mut impl Write, how: &str, steps: &[&str]) -> io::Result<()> {
    writeln!(out, "{how}: {}", steps.join(" "))?;
    let mut app = App::new(seats());
    app.event(1, 1, 0);
    app.said();
    let (account, _) = app.live.scopes().nth(1).expect("the account");
    // Each call with its answer: the input, and how many there were for it
    let mut calls: Vec<(u64, i64)> = Vec::new();
    let answers = |app: &mut App, calls: &[(u64, i64)]| {
        for &(call, value) in calls.iter().rev() {
            app.answer(call, Some(value));
        }
    };
    for &step in steps {
        let key = if step.ends_with('6') || step == "six" {
            6
        } else {
            5
        };
        match step {
            "five" | "six" | "back" => {
                let scope = app.source(account, 2, key, true);
                // In a closed account the model asks for a scope that never was.
                app.refresh(scope.unwrap_or(u64::MAX), 10);
            }
            "leave5" | "leave6" => {
                if let Some(scope) = app.live.find(account, 2, number(key)) {
                    app.leave(scope, 10);
                }
            }
            "answers" => answers(&mut app, &calls),
            _ => match how {
                "none" => app.forget(0),
                "one" => app.forget(1),
                _ => app.event(1, 2, 0),
            },
        }
        let said = app.said();
        for heard in &said {
            if let Out::Start { call, inputs, .. } = heard {
                let [Value::Int(key)] = inputs[..] else {
                    panic!("the key of the source")
                };
                let before = calls.iter().filter(|c| c.1 / 100 == key).count() as i64;
                calls.push((*call, key * 100 + 1 + before));
            }
        }
        line(out, step, &said, &app)?;
    }
    answers(&mut app, &calls);
    let said = app.said();
    line(out, "rest", &said, &app)
}

/// A source that is old after a minute, and an `every` that counts. As `lives` in the model
fn lives() -> Module {
    use Ins::*;
    let beat = vec![
        Call(1, 9, 0, false),
        Read(1, 0, 12),
        Add(1, 1, 1),
        Write(0, 12, 1),
        Done(0),
    ];
    Module {
        states: (10..=15).map(|name| (0, name, 0)).collect(),
        funcs: vec![
            (5, beat),
            (6, vec![Num(1, 1), Write(0, 13, 1), Done(0)]),
            (10, vec![Call(1, 7, 0, true), Done(1)]),
        ],
        firsts: vec![(0, 15, Some(60_000))],
        every: vec![(0, 5)],
        sources: vec![Managed {
            kind: 0,
            name: 10,
            updated: 11,
            old: 13,
            loading: 14,
            fresh: Some(15),
            keep: None,
        }],
        ..Module::default()
    }
}

fn order_life(out: &mut impl Write, how: &str, steps: &[&str]) -> io::Result<()> {
    writeln!(out, "{how}: {}", steps.join(" "))?;
    let mut app = App::new(lives());
    let mut now = 1_000_000;
    app.tick(now);
    // The last call of the source with the number of its request, and the one of the `every`
    let (mut call, mut wait) = ((0, 0), 0);
    let hear = |said: &[Out], call: &mut (u64, i64), wait: &mut u64| {
        for heard in said {
            match *heard {
                Out::Start {
                    call, effect: 9, ..
                } => *wait = call,
                Out::Start { call: new, .. } => *call = (new, call.1 + 1),
                _ => {}
            }
        }
    };
    let answer = |app: &mut App, (call, count): (u64, i64)| {
        if count > 0 {
            app.answer(call, (how == "good" || count > 1).then_some(100 + count));
        }
    };
    for &step in ["begin"].iter().chain(steps) {
        match step {
            "begin" => {}
            "show" => app.look(1, 10, true),
            "hide" => app.look(1, 10, false),
            "answer" => answer(&mut app, call),
            "expire" => app.event(1, 6, 0),
            "later" => {
                now += 60_000;
                app.tick(now);
            }
            "load" => app.load(lives(), false),
            _ => app.answer(wait, Some(0)),
        }
        let said = app.said();
        hear(&said, &mut call, &mut wait);
        writeln!(out, "{step}: {}", app.after(&said))?;
    }
    app.tick(now + 3_600_000);
    let mut said = app.said();
    hear(&said, &mut call, &mut wait);
    answer(&mut app, call);
    said.extend(app.said());
    writeln!(out, "rest: {}", app.after(&said))
}

/// An event waits for source 10 with `get()`. Without the source, function 10 is a `single fn`. As `gets` in the model
fn gets(has: bool) -> Module {
    use Ins::*;
    let get = vec![
        Call(1, 5, 0, false),
        Single(1, 10, 0, 0, false),
        if has { Read(1, 0, 10) } else { Add(1, 1, 0) },
        Write(0, 12, 1),
        Done(0),
    ];
    let count = vec![Read(1, 0, 15), Add(1, 1, 1), Write(0, 15, 1), Done(0)];
    let own: &[u32] = if has { &[10, 11, 13, 14] } else { &[] };
    let source = Managed {
        kind: 0,
        name: 10,
        updated: 11,
        old: 13,
        loading: 14,
        fresh: None,
        keep: None,
    };
    Module {
        states: [12, 15].iter().chain(own).map(|&it| (0, it, 0)).collect(),
        funcs: vec![
            (1, get),
            (9, count),
            (10, vec![Call(1, 7, 0, false), Done(1)]),
        ],
        after: vec![(0, 9)],
        sources: Vec::from_iter(has.then_some(source)),
        ..Module::default()
    }
}

fn order_get(out: &mut impl Write, has: &str, steps: &[&str]) -> io::Result<()> {
    writeln!(out, "{has}: {}", steps.join(" "))?;
    let mut app = App::new(gets(has != "new"));
    app.tick(1_000_000);
    // The calls of the event, and those of the source
    let (mut calls, mut fetches) = (vec![], vec![]);
    let ends = ["more", "more", "rest"];
    for &step in steps.iter().chain(&ends) {
        match step {
            "start" | "again" => app.event(1, 1, 0),
            "load" => app.load(gets(has != "old"), false),
            _ => {}
        }
        if step == "first" || ends.contains(&step) {
            calls.iter().for_each(|&call| app.answer(call, Some(0)));
        }
        if step == "second" || ends.contains(&step) {
            let answers = fetches.iter().zip(101..);
            answers.for_each(|(&call, answer)| app.answer(call, Some(answer)));
        }
        let said = app.said();
        for heard in &said {
            match *heard {
                Out::Start {
                    call, effect: 5, ..
                } => calls.push(call),
                Out::Start { call, .. } => fetches.push(call),
                _ => {}
            }
        }
        writeln!(out, "{step}: {}", app.after(&said))?;
    }
    Ok(())
}

/// The home page is always there. An event of the account asks page 2, whose answer comes at once (5) or after a call (6).
fn asking() -> Module {
    use Ins::*;
    let ask = vec![
        Num(1, 2),
        Tell(Tells::Ask, 1),
        Call(1, ANSWERS, 0, false),
        Add(1, 1, 1),
        Write(1, 12, 1),
        Done(0),
    ];
    let slow = vec![
        Call(1, 6, 0, false),
        Num(1, 8),
        Tell(Tells::Back, 1),
        Done(0),
    ];
    let view = |name, buttons| View {
        name,
        shows: vec![],
        buttons,
    };
    Module {
        states: vec![(0, 12, 0)],
        funcs: vec![
            (1, vec![Enter(0, 1, 1), Done(0)]),
            (2, vec![Exit(0, 1), Done(0)]),
            (3, vec![Num(1, 1), Tell(Tells::Go, 1), Done(0)]),
            (4, ask),
            (5, vec![Num(1, 7), Tell(Tells::Back, 1), Done(0)]),
            (6, slow),
        ],
        views: vec![view(1, vec![]), view(2, vec![5, 6])],
        ..Module::default()
    }
}

fn order_ask(out: &mut impl Write, how: &str, steps: &[&str]) -> io::Result<()> {
    writeln!(out, "{how}: {}", steps.join(" "))?;
    let mut app = App::new(asking());
    app.opens();
    app.event(1, 1, 0);
    app.event(1, 3, 0);
    assert!(app.draw());
    app.said();
    let mut scopes = app.live.scopes();
    let account = scopes.find(|it| it.1 == 1).expect("it just opened").0;
    drop(scopes);
    let mut call = 0;
    for &step in steps {
        match step {
            "ask" => app.event(account, 4, 0),
            "yes" => app.tap(5),
            "slow" => app.tap(6),
            "late" if call > 0 => app.answer(call, Some(0)),
            "back" => app.back(),
            "close" => app.event(1, 2, 0),
            "draw" => assert!(app.draw()),
            _ => {}
        }
        if how == "each" {
            assert!(app.draw());
        }
        let said = app.said();
        for heard in &said {
            if let Out::Start { call: new, .. } = *heard {
                call = new;
            }
        }
        writeln!(out, "{step}: {}", app.after_drawing(&said))?;
    }
    if call > 0 {
        app.answer(call, Some(0));
    }
    assert!(app.draw());
    let said = app.said();
    writeln!(out, "rest: {}", app.after_drawing(&said))
}

fn line(out: &mut impl Write, step: &str, said: &[Out], app: &impl Runs) -> io::Result<()> {
    writeln!(out, "{step}: {}", app.line(said))
}

/// Calls `each` with every order of `left`, after what is in `steps`.
fn orders<'a>(
    steps: &mut Vec<&'a str>,
    left: &[&'a str],
    each: &mut impl FnMut(&[&'a str]) -> io::Result<()>,
) -> io::Result<()> {
    if left.is_empty() {
        return each(steps);
    }
    for at in 0..left.len() {
        let mut left = left.to_vec();
        steps.push(left.remove(at));
        orders(steps, &left, each)?;
        steps.pop();
    }
    Ok(())
}

pub fn print(out: &mut impl Write) -> io::Result<()> {
    let steps = ["ask", "yes", "slow", "late", "back", "close", "draw"];
    for how in ["each", "rare"] {
        orders(&mut Vec::new(), &steps, &mut |steps| {
            order_ask(out, how, steps)
        })?;
    }
    let steps = ["show", "hide", "answer", "expire", "later", "load", "beat"];
    for how in ["good", "fails"] {
        orders(&mut Vec::new(), &steps, &mut |steps| {
            order_life(out, how, steps)
        })?;
    }
    let steps = ["start", "again", "first", "second", "load"];
    for has in ["both", "old", "new"] {
        orders(&mut Vec::new(), &steps, &mut |steps| {
            order_get(out, has, steps)
        })?;
    }
    let steps = ["five", "six", "answers", "leave5", "leave6", "ends", "back"];
    for how in ["none", "one", "close"] {
        orders(&mut Vec::new(), &steps, &mut |steps| {
            order_seats(out, how, steps)
        })?;
    }
    splits_and_fetches::<App>(out)?;
    out.flush()
}

/// All orders but those of a source with inputs.
pub fn splits_and_fetches<A: Runs>(out: &mut impl Write) -> io::Result<()> {
    let steps = ["start", "first", "second", "load", "close", "other"];
    for way in ["good", "fails", "undone", "inside"] {
        orders(&mut Vec::new(), &steps, &mut |steps| {
            order_split::<A>(out, way, steps)
        })?;
    }
    for kind in ["same", "other", "released"] {
        orders(&mut Vec::new(), &STEPS, &mut |steps| {
            order::<A>(out, kind, steps)
        })?;
    }
    Ok(())
}
