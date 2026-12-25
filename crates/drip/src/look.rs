//! `drip look`: what an app asked the outside for, its screen with the reasons for what nobody sees, and its theme. `docs/look.md` says how.

mod network;
mod screen;
pub mod theme;

pub use screen::Tree;
pub use theme::wanted;

use crate::app::App;
use crate::json;
use crate::live::{Eyes, Outcome};
use crate::replay;
use crate::run::{one_of, only, run_looked, show_wrong};
use drip_compiler::typed::{self, DeclKind};
use drip_compiler::{Built, place};
use drip_engine::layout::{Id, Shown};
use drip_engine::live::{Found, Laid, Live, Placed};
use drip_engine::window::{Seen, Want, Window};
use drip_vm::Vm;
use std::collections::{BTreeMap, BTreeSet};

// The compiler writes it, and the window of a test reads it. Neither of them knows the other.
const _: () = assert!(drip_compiler::VEIL == drip_engine::window::VEIL);

/// So many letters of a value are shown without `--long`.
const LONG: usize = 80;

struct Asks<'a> {
    file: &'a String,
    test: Option<&'a String>,
    from: Option<&'a String>,
    step: Option<usize>,
    long: usize,
    json: bool,
    /// Names of the theme with other values.
    set: Vec<(&'a str, &'a str)>,
}

/// What is there at the end.
pub struct Sight {
    pub laid: Vec<(Laid, Vec<i64>)>,
    /// What the renderer has.
    pub nodes: BTreeMap<Id, Shown>,
    pub colors: Vec<u32>,
    /// The name of each colour in there.
    pub names: Vec<Option<Placed>>,
    /// The number of the theme that the app has, and what `Theme.use` got.
    pub theme: (i64, String),
    /// Dark, wide, and less motion.
    pub phone: [bool; 3],
    pub size: [i32; 2],
    /// What the theme says about each name that some theme has.
    pub found: Vec<(String, String, Found)>,
}

impl Sight {
    /// `wanted` has each name of a theme with its group.
    pub fn of(live: &Live<Vm>, window: &Window, wanted: &BTreeSet<(String, String)>) -> Sight {
        let (views, looks) = (&live.views, live.views.looks());
        let laid = views.laid().into_iter();
        let laid: Vec<(Laid, Vec<i64>)> = laid
            .map(|it| (views.sites(it.node), it))
            .map(|(a, b)| (b, a))
            .collect();
        let (theme, words) = looks.used();
        let found = wanted.iter().filter_map(|(group, name)| {
            let found = looks.found(group, drip_code::views::named(name))?;
            Some((group.clone(), name.clone(), found))
        });
        let colors = window.screen.colors.clone();
        Sight {
            size: laid
                .first()
                .map_or([0; 2], |it| [it.0.place[2], it.0.place[3]]),
            nodes: window.screen.nodes.clone(),
            names: (0..colors.len() as u32)
                .map(|at| views.color_at(at))
                .collect(),
            colors,
            theme: (theme, words.into()),
            phone: looks.phone(),
            found: found.collect(),
            laid,
        }
    }
}

/// All that a view of an app is made from.
pub struct Look<'a, 'b> {
    app: &'a App,
    typed: &'a typed::App,
    built: &'a mut Built<'b>,
    seen: Seen,
    sight: Option<Sight>,
    long: usize,
}

impl Look<'_, '_> {
    /// The file and the line of a place, for a file that somebody wrote.
    fn line(&self, spot: drip_compiler::Spot) -> Option<(&str, usize)> {
        let file = self.app.files.get(spot.file)?;
        Some((&file.path, place(&file.text, spot.span.start).0))
    }

    /// The first letters of a value.
    fn cut(&self, text: &str) -> String {
        match text.char_indices().nth(self.long) {
            Some((end, _)) => {
                let more = text[end..].chars().count();
                format!("{}.. and {more} more letters", &text[..end])
            }
            None => text.into(),
        }
    }
}

/// `None` when the command can't be read.
pub fn command(args: &[String]) -> Option<bool> {
    let (mut rest, mut left) = (vec![], args.iter());
    let nothing = String::new();
    let mut asks = Asks {
        file: &nothing,
        test: None,
        from: None,
        step: None,
        long: LONG,
        json: false,
        set: vec![],
    };
    while let Some(arg) = left.next() {
        match arg.as_str() {
            "--json" => asks.json = true,
            "--long" => asks.long = left.next()?.parse().ok()?,
            "--step" => asks.step = Some(left.next()?.parse().ok()?),
            "--from" => asks.from = Some(left.next()?),
            "--set" => asks.set.push(left.next()?.split_once('=')?),
            arg if arg.starts_with('-') => return None,
            _ => rest.push(arg),
        }
    }
    let view: View = match (rest.first()?.as_str(), asks.json) {
        ("network", false) => network::text,
        ("network", true) => network::json,
        ("screen", false) => screen::text,
        ("screen", true) => screen::json,
        ("theme", false) => theme::text,
        ("theme", true) => theme::json,
        _ => return None,
    };
    (asks.file, asks.test) = match rest[1..] {
        [file] => (file, None),
        [file, test] if asks.from.is_none() => (file, Some(test)),
        _ => return None,
    };
    if asks.step.is_some() && asks.from.is_none() {
        return None;
    }
    let Some(mut app) = only(asks.file) else {
        return Some(false);
    };
    for (name, value) in &asks.set {
        if let Err(why) = theme::set(&mut app, name, value) {
            eprintln!("{why}");
            return Some(false);
        }
    }
    Some(match asks.from {
        Some(from) => replay::look(
            from,
            &app,
            asks.step,
            &mut |typed, built, seen, sight, note| {
                show(&app, typed, built, seen, sight, (view, &asks), (true, note))
            },
        ),
        None => one_of(&app, asks.test, true, |app, built, id, want| {
            let typed = built.typed();
            let wanted = theme::wanted(typed);
            let mut sight = None;
            let mut end = |live: &mut Live<Vm>, window: &Window| {
                sight = Some(Sight::of(live, window, &wanted));
            };
            let eyes = Eyes {
                end: Some(&mut end),
                step: None,
            };
            let (outcome, seen) = run_looked(built, 0, want, eyes);
            let stopped = want == Want::Start && matches!(outcome, Outcome::Stopped);
            let good = match (&outcome, asks.json) {
                _ if stopped => true,
                (Outcome::Gave(results), true) => built.failed(id.0, results).is_none(),
                (_, true) => false,
                (_, false) => show_wrong(app, built, id, outcome, &seen),
            };
            let note =
                "The test failed, so this is what was there until then. `drip test` says why";
            let note = (!good).then(|| note.to_string());
            show(app, typed, built, seen, sight, (view, &asks), (good, note))
        }),
    })
}

/// One of the three views, as text or as JSON.
type View = fn(&mut Look) -> String;

/// Prints a view, and what else there is to say. Gives whether the app did well.
fn show(
    app: &App,
    typed: &typed::App,
    built: &mut Built,
    seen: Seen,
    sight: Option<Sight>,
    (view, asks): (View, &Asks),
    (good, note): (bool, Option<String>),
) -> bool {
    let mut look = Look {
        app,
        typed,
        built,
        seen,
        sight,
        long: asks.long,
    };
    let shown = view(&mut look);
    if asks.json {
        let note = json::or_null(note.as_deref());
        println!("{{\"good\":{good},\"note\":{note},{shown}}}");
    } else {
        print!("{shown}");
        if let Some(note) = &note {
            println!("\n{note}");
        }
    }
    good
}

/// The place of a declaration with this name that draws something.
fn view_named(look: &Look, name: &str) -> Option<String> {
    let name = name.split('<').next()?;
    let decls = look.typed.decls.iter();
    let mut views = decls
        .filter(|it| it.name == name && matches!(it.kind, DeclKind::View(_) | DeclKind::Screen(_)));
    let decl = views.next()?;
    let file = look.app.files.get(decl.file)?;
    let line = place(&file.text, decl.span.start).0;
    Some(format!("{}:{line}", file.path))
}

/// Milliseconds, as a script writes them.
fn time(at: std::time::Duration) -> String {
    match at.as_millis() as i64 {
        0 => "0s".into(),
        ms => drip_compiler::duration(ms),
    }
}
