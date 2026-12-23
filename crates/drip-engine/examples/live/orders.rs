//! Every order of the six steps in "Done when" of step 2 in docs/plan.md. The app and the steps are those of
//! `model/Orders.lean`, which also says what is right.

use crate::toy::{App, Ins, Module, said_text};
use drip_engine::live::Out;
use std::io::{self, Write};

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
        input: 0,
    }
}

fn order(out: &mut impl Write, kind: &str, steps: &[&str]) -> io::Result<()> {
    writeln!(out, "{kind}: {}", steps.join(" "))?;
    let mut app_now = App::new(app(1, 0));
    app_now.event(1, 3, 0);
    app_now.event(1, 1, 0);
    app_now.said();
    let mut key = 1;
    // The first call of the refresh, and the account that made it
    let mut call = None;
    for &step in steps {
        match step {
            "refresh" => {
                let account = app_now.live.scopes().find(|s| s.1 == 1).unwrap().0;
                app_now.refresh(account, 10);
            }
            "load" => app_now.load(app(2, u64::from(kind != "same")), kind == "other"),
            "move" => app_now.cleanup(),
            "switch" => {
                app_now.event(1, 2, 0);
                key = 2;
            }
            "reopen" => {
                app_now.event(1, 1, 0);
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
    if let Some((call, key)) = call.filter(|_| app_now.live.tasks().count() > 0) {
        app_now.answer(call, Some(100 + key));
    }
    let said = app_now.said();
    line(out, "rest", &said, &app_now)
}

fn line(out: &mut impl Write, step: &str, said: &[Out], app: &App) -> io::Result<()> {
    writeln!(out, "{step}: {} | {}", said_text(said), app.text(1))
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
    for kind in ["same", "other", "released"] {
        orders(&mut Vec::new(), &STEPS, &mut |steps| {
            order(out, kind, steps)
        })?;
    }
    out.flush()
}
