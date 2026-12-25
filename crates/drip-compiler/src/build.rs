//! From an app without mistakes to a module that the interpreter runs.

use crate::emit;
use crate::error::{Error, Span};
use crate::improve::{Improvement, branch, is_on, known::Cases};
use crate::inline::{Inlined, inline};
use crate::ir::{End, Func, FuncId, Place, Site, What};
use crate::lines::{self, Lines};
use crate::lower::{
    self, Has, Made, OWN_MISTAKE, TOO_LARGE, Tables, Tells, apply, lower, lower_checked,
};
use crate::typed::{App, Decl, DeclKind, Event, Id, On, Type};
use drip_code::needs::{ANSWER, WORKER, WORKER_GAVE, is_for_a_plugin, without_hosts};
use drip_code::{Checked, Op};
use std::collections::{BTreeSet, HashMap, HashSet};

pub struct Built<'t> {
    pub module: Checked,
    /// One for each declaration that was asked for.
    pub runs: Vec<Run>,
    /// How many calls are gone, because the function was built into its caller.
    pub built_in: usize,
    /// Where each instruction of each function comes from.
    places: Vec<Vec<Place>>,
    /// The calls of each function that were replaced by what they do.
    sites: Vec<Vec<Site>>,
    /// The declaration that each function comes from.
    owners: Vec<Option<Id>>,
    pub(crate) made: Made<'t>,
    pub(crate) app: &'t App,
}

pub struct Run {
    pub decl: Id,
    /// Its number in the module, or why it can't run.
    pub func: Result<usize, Vec<Error>>,
    /// What the engine starts it by.
    pub start: String,
    /// Of a test: the starts of each `earlier { }` in it, which run before, each with a new app and the values that the one before saved.
    pub earlier: Vec<String>,
}

/// Makes a module from these tests and functions, and from all that they use. One that can't run yet is left out of it. A function
/// for any type can't be asked for, because nothing says which type.
///
/// Gives errors only when there is no module at all.
pub fn build<'t>(app: &'t App, wanted: &[Id]) -> Result<Built<'t>, Vec<Error>> {
    build_all(app, wanted, Tells::Nothing, &|_, _| true, true)
}

/// The same, for an app build that has only some parts of the effects. `has X { }` is worked out here, and nothing of the other
/// branch gets into the module. An `on` for something that the build lacks is left out, because it can never happen there.
/// [`Built::asks`] says what is still used.
pub fn build_for<'t>(
    app: &'t App,
    wanted: &[Id],
    has: &'t dyn Fn(Id, usize) -> bool,
) -> Result<Built<'t>, Vec<Error>> {
    let waits = crate::explains::waits_for_itself(app);
    if !waits.is_empty() {
        return Err(waits);
    }
    let mut wanted = wanted.to_vec();
    wanted.extend(app.decls.iter().enumerate().filter_map(|(id, decl)| {
        let (effect, part) = event_of(decl)?;
        // The states of the language bring their own.
        let own = decl.file == app.files.len() - 1;
        (!own && has(effect, part)).then_some(id)
    }));
    build_all(app, &wanted, Tells::Changes, has, true)
}

/// What in the first `files` of the app can't run, with the messages that a test or `main` would give: everything with the code
/// [`NOT_YET`](crate::NOT_YET) is right, but not built yet. What is for any type counts only where something uses it.
pub fn cannot_run(app: &App, files: usize) -> Vec<Error> {
    let decls = app.decls.iter().enumerate();
    let wanted = decls.filter(|(_, decl)| {
        decl.file < files
            && match &decl.kind {
                DeclKind::Fn(it) | DeclKind::Screen(it) | DeclKind::View(it) => {
                    it.generics.is_empty()
                }
                DeclKind::On(_) | DeclKind::Test(_) => true,
                _ => false,
            }
    });
    // Together with a test, effects would be answered and never asked.
    let (tests, others): (Vec<Id>, Vec<Id>) = wanted
        .map(|(id, _)| id)
        .partition(|&id| matches!(app.decls[id].kind, DeclKind::Test(_)));
    let mut all: Vec<Error> = vec![];
    let mut done = HashSet::new();
    if !others.is_empty() {
        let (made, starts, known) = lower_checked(app, &others, None);
        let ids: Vec<FuncId> = starts.iter().map(|it| it.0).collect();
        for error in made.why_not(&ids) {
            if !all.contains(&error) {
                all.push(error);
            }
        }
        done = known;
    }
    if !tests.is_empty() {
        let (made, starts, _) = lower_checked(app, &tests, Some(&done));
        let ids: Vec<FuncId> = starts.iter().map(|it| it.0).collect();
        for error in made.why_not(&ids) {
            if !all.contains(&error) {
                all.push(error);
            }
        }
    }
    all.sort_by_key(|error| (error.file, error.span.start));
    all
}

/// Every `saved` in the source with its type, when somebody would notice that it's lost. That is each one but a `saved source` in
/// which every field is fetched again.
pub fn saved(app: &App) -> Vec<SavedType> {
    lower::saved(app)
}

/// The types of a `saved`.
pub struct SavedType {
    pub id: Id,
    pub now: Type,
    /// The one that it had under each of its names from before.
    pub was: Vec<Type>,
}

/// What an `on Push.opened` waits for.
fn event_of(decl: &Decl) -> Option<(Id, usize)> {
    match &decl.kind {
        DeclKind::On(On {
            event: Event::Effect(effect, part),
            ..
        }) => Some((*effect, *part)),
        _ => None,
    }
}

/// The same, to run them on this computer. Each function without inputs and each test gets a start that asks for the effect
/// [`GAVE`](crate::GAVE) with its results, and every `on change` goes along.
pub fn build_to_run<'t>(app: &'t App, wanted: &[Id]) -> Result<Built<'t>, Vec<Error>> {
    build_all(app, wanted, Tells::All, &|_, _| true, true)
}

/// Same as [`build_to_run`], skipping inlining and branch simplification for one-shot compile-time helper modules.
pub(crate) fn build_fast<'t>(app: &'t App, wanted: &[Id]) -> Result<Built<'t>, Vec<Error>> {
    build_all(app, wanted, Tells::All, &|_, _| true, false)
}

/// A module that works out one `let` of a file, and tells its value when that is plain.
pub(crate) fn build_let(app: &App, id: Id) -> Result<Built<'_>, Vec<Error>> {
    build_all(app, &[id], Tells::Results, &|_, _| true, true)
}

fn build_all<'t>(
    app: &'t App,
    wanted: &[Id],
    tells: Tells,
    has: Has<'t>,
    optimize: bool,
) -> Result<Built<'t>, Vec<Error>> {
    let (mut made, starts) = lower(app, wanted, tells, has);
    let mut ids: Vec<FuncId> = starts.iter().map(|it| it.0).collect();
    ids.extend(&made.others);
    let all = made.reached(&good(&made, &ids));
    let mut funcs: HashMap<FuncId, Func> = HashMap::new();
    for &id in &all {
        let func = match made.applies.get(&id) {
            Some(&at) => {
                let cases = &made.types.functions[at].cases;
                let there: Vec<usize> = (0..cases.len())
                    .filter(|&case| all.contains(&cases[case].0))
                    .collect();
                apply(&mut made.types, at, &there)
            }
            None => made.funcs[id].take().expect("each function is made once"),
        };
        funcs.insert(id, func);
    }
    let all = first_values(&mut made, &mut funcs, all);
    let all = defaults(&mut made, &mut funcs, all);
    let may = may(&made, &funcs, true);
    for (id, func) in &mut funcs {
        (func.pauses, func.sets, func.tells) = (may[id].pauses, may[id].sets, may[id].tells);
    }
    let mut inlined = if optimize {
        let values = made.applies.iter();
        let cases: Cases = values
            .map(|(&id, &at)| (id, &*made.types.functions[at].cases))
            .collect();
        let inlined = inline(&mut funcs, &all, &made.types, &cases);
        if is_on(Improvement::Branch) {
            funcs.values_mut().for_each(branch::branch);
        }
        inlined
    } else {
        Inlined {
            before: HashMap::new(),
            calls: 0,
        }
    };

    let mut consts = emit::Consts::default();
    let mut chosen: HashMap<FuncId, emit::Chosen> = HashMap::new();
    let mut codes = loop {
        let mut left = good(&made, &ids);
        while let Some(id) = left.pop() {
            if let Some(func) = funcs.remove(&id) {
                chosen.insert(
                    id,
                    emit::choose(func, &made.types, &made.tables, &mut consts),
                );
                left.extend(chosen[&id].needs(&made.tables));
            }
        }
        let lent = emit::lent(&chosen, &made.types);
        // One that nobody can call any more isn't needed.
        let called = called(&good(&made, &ids), &chosen, &made.tables);
        let mut codes: Vec<(FuncId, emit::Code)> = vec![];
        let mut again = false;
        for id in called {
            if let Some(code) = emit::finish(&chosen[&id], &made.types, &lent, id) {
                codes.push((id, code));
            } else if let Some(before) = inlined.before.remove(&id) {
                // It may have too many values at once only because of what was built in.
                funcs.insert(id, before);
                again = true;
            } else {
                let place = chosen[&id].place();
                made.errors.entry(id).or_default().push(Error {
                    code: TOO_LARGE.into(),
                    file: place.file,
                    span: place.span,
                    message: "This has more values at once than a function can hold".into(),
                    fix: Some("split it into smaller functions".into()),
                    ..Error::default()
                });
                again = true;
            }
        }
        if !again {
            break codes;
        }
    };

    let mut numbers = HashMap::new();
    let (mut funcs, mut places, mut sites) = (vec![], vec![], vec![]);
    let mut owners = vec![];
    for (id, code) in codes.drain(..) {
        numbers.insert(id, funcs.len());
        funcs.push(code.func);
        places.push(code.places);
        sites.push(code.sites);
        owners.push(chosen[&id].owner());
    }
    let module = emit::module(funcs, &numbers, &made.types, &made.tables, consts);
    let module = drip_code::check(module).map_err(|refused| {
        let place = places
            .get(refused.func)
            .and_then(|places| places.get(refused.at))
            .copied()
            .unwrap_or_default();
        let large = refused.why == "a record has more than 256 fields";
        vec![Error {
            code: if large { TOO_LARGE } else { OWN_MISTAKE }.into(),
            file: place.file,
            span: place.span,
            message: if large {
                "A record or an `enum` here has more than 256 values".into()
            } else {
                format!(
                    "The compiler made a module that is refused: {}",
                    refused.why
                )
            },
            ..Error::default()
        }]
    })?;
    let runs = wanted
        .iter()
        .zip(starts)
        .map(|(&decl, (id, start))| Run {
            decl,
            func: numbers.get(&id).copied().ok_or_else(|| made.why_not(&[id])),
            start,
            earlier: made.earlier.get(&decl).cloned().unwrap_or_default(),
        })
        .collect();
    Ok(Built {
        module,
        runs,
        built_in: inlined.calls,
        places,
        sites,
        owners,
        made,
        app,
    })
}

/// These functions and all that they still call, in order.
fn called(
    ids: &[FuncId],
    chosen: &HashMap<FuncId, emit::Chosen>,
    tables: &Tables,
) -> BTreeSet<FuncId> {
    let mut called = BTreeSet::new();
    let mut left = ids.to_vec();
    while let Some(id) = left.pop() {
        if called.insert(id) {
            left.extend(chosen[&id].needs(tables));
        }
    }
    called
}

/// What a function may do, also through others.
#[derive(Clone, Copy, Default, PartialEq)]
struct May {
    pauses: bool,
    sets: bool,
    /// It tells a plugin something.
    tells: bool,
}

/// What each function may do. Without `values`, a call of a function that is a value counts for nothing.
fn may(made: &Made, funcs: &HashMap<FuncId, Func>, values: bool) -> HashMap<FuncId, May> {
    let mut callers: HashMap<FuncId, Vec<FuncId>> = HashMap::new();
    let mut may: HashMap<FuncId, May> = HashMap::new();
    for (&id, func) in funcs {
        let own = may.entry(id).or_default();
        let counts = values || !made.applies.contains_key(&id);
        for block in &func.blocks {
            own.sets |= matches!(block.end, End::Quit);
            for step in &block.steps {
                own.pauses |= step.what.pauses();
                own.sets |= step.what.sets();
                own.tells |= matches!(step.what, What::Tell(at)
                    if is_for_a_plugin(&made.tables.effects[at].name));
                let starts = match step.what {
                    What::Call(to) => vec![to],
                    What::Single(at) => made.tables.funcs(Op::Single, at),
                    What::Together(at) => made.tables.funcs(Op::Together, at),
                    _ => vec![],
                };
                for to in starts.into_iter().filter(|_| counts) {
                    callers.entry(to).or_default().push(id);
                }
            }
        }
    }
    let mut left: Vec<FuncId> = may.keys().copied().collect();
    while let Some(id) = left.pop() {
        let own = may[&id];
        for &caller in callers.get(&id).into_iter().flatten() {
            let old = may[&caller];
            let new = May {
                pauses: old.pauses || own.pauses,
                sets: old.sets || own.sets,
                tells: old.tells || own.tells,
            };
            if new != old {
                may.insert(caller, new);
                left.push(caller);
            }
        }
    }
    may
}

/// What gives a state or a field its first values may neither pause nor change anything. It never does, but a call of a function that is a
/// value looks like it may do all that any function of this type does. So here it gets copies that know only the harmless ones.
fn first_values(
    made: &mut Made,
    funcs: &mut HashMap<FuncId, Func>,
    mut all: Vec<FuncId>,
) -> Vec<FuncId> {
    let may_do = may(made, funcs, true);
    let does = |may: &HashMap<FuncId, May>, id| may.get(&id).is_some_and(|it| it.pauses || it.sets);
    let states = made.tables.states.iter();
    let firsts = states.flat_map(|state| [state.first].into_iter().chain(state.early()));
    let mut left: Vec<FuncId> = firsts.collect();
    if !left.iter().any(|&id| does(&may_do, id)) {
        return all;
    }
    let harmful = may(made, funcs, false);
    let mut next = free(made, &all);
    let mut copies: HashMap<FuncId, FuncId> = HashMap::new();
    while let Some(id) = left.pop() {
        if copies.contains_key(&id) || !does(&may_do, id) {
            continue;
        }
        let copy = match made.applies.get(&id) {
            Some(&at) => {
                let cases = &made.types.functions[at].cases;
                let there: Vec<usize> = (0..cases.len())
                    .filter(|&case| {
                        funcs.contains_key(&cases[case].0) && !does(&harmful, cases[case].0)
                    })
                    .collect();
                apply(&mut made.types, at, &there)
            }
            None => funcs[&id].clone(),
        };
        left.extend(called_by(&copy));
        copies.insert(id, next);
        funcs.insert(next, copy);
        all.push(next);
        next += 1;
    }
    call_copies(funcs, &copies);
    for state in &mut made.tables.states {
        state.first = copies.get(&state.first).copied().unwrap_or(state.first);
        for id in state.early_mut() {
            *id = copies.get(id).copied().unwrap_or(*id);
        }
    }
    made.tables.shapes.rename(&copies);
    all
}

/// The default of a field that a `saved` from before didn't have, and what makes a value of now from one of another type. Both run before
/// any state is there, also before those of a `let` of a file. So they get copies of the functions, which work out what such a `let` is
/// and what a state of the app starts with. Without them it would be a bug, and everything in the `saved` would be lost.
fn defaults(
    made: &mut Made,
    funcs: &mut HashMap<FuncId, Func>,
    mut all: Vec<FuncId>,
) -> Vec<FuncId> {
    let mut next = free(made, &all);
    let mut copies: HashMap<FuncId, FuncId> = HashMap::new();
    let states = &made.tables.states;
    let mut left: Vec<FuncId> = states.iter().flat_map(|it| it.early()).collect();
    if left.is_empty() {
        return all;
    }
    // Those that read one, also through others.
    let mut callers: HashMap<FuncId, Vec<FuncId>> = HashMap::new();
    let mut open = vec![];
    for (&id, func) in &*funcs {
        called_by(func).for_each(|to| callers.entry(to).or_default().push(id));
        let mut steps = func.blocks.iter().flat_map(|block| &block.steps);
        if steps.any(|step| matches!(step.what, What::State(at) if states[at].scope.is_none())) {
            open.push(id);
        }
    }
    let mut reads: HashSet<FuncId> = HashSet::new();
    while let Some(id) = open.pop() {
        if reads.insert(id) {
            open.extend(callers.get(&id).into_iter().flatten());
        }
    }
    while let Some(id) = left.pop() {
        if copies.contains_key(&id) || !reads.contains(&id) {
            continue;
        }
        let mut copy = funcs[&id].clone();
        for step in copy.blocks.iter_mut().flat_map(|block| &mut block.steps) {
            if let What::State(at) = step.what
                && states[at].scope.is_none()
            {
                step.what = What::Call(states[at].first);
            }
        }
        left.extend(called_by(&copy));
        copies.insert(id, next);
        funcs.insert(next, copy);
        all.push(next);
        next += 1;
    }
    call_copies(funcs, &copies);
    for state in &mut made.tables.states {
        for id in state.early_mut() {
            *id = copies.get(id).copied().unwrap_or(*id);
        }
    }
    made.tables.shapes.rename(&copies);
    all
}

/// The first number that no function has.
fn free(made: &Made, all: &[FuncId]) -> FuncId {
    let last = all.iter().max().map_or(0, |it| it + 1);
    last.max(made.funcs.len())
}

/// Lets copies call each other.
fn call_copies(funcs: &mut HashMap<FuncId, Func>, copies: &HashMap<FuncId, FuncId>) {
    for id in copies.values() {
        let func = funcs.get_mut(id).expect("it was just made");
        for step in func.blocks.iter_mut().flat_map(|block| &mut block.steps) {
            if let What::Call(to) = &mut step.what
                && let Some(&copy) = copies.get(to)
            {
                *to = copy;
            }
        }
    }
}

fn called_by(func: &Func) -> impl Iterator<Item = FuncId> {
    let steps = func.blocks.iter().flat_map(|block| &block.steps);
    steps.filter_map(|step| match step.what {
        What::Call(to) => Some(to),
        _ => None,
    })
}

/// The ones that use nothing with an error.
fn good(made: &Made, ids: &[FuncId]) -> Vec<FuncId> {
    ids.iter()
        .copied()
        .filter(|&id| made.why_not(&[id]).is_empty())
        .collect()
}

/// A place where a module asks for something that the engine or a plugin does.
pub struct Ask {
    /// As the engine knows it, without addresses.
    pub name: String,
    /// The effect and its part. Nothing for what only the language has, such as `wait`.
    pub of: Option<(Id, usize)>,
    /// The web addresses that it may reach.
    pub hosts: Vec<String>,
    pub place: Place,
}

impl Built<'_> {
    /// Everything that the module asks for, in the order of its functions.
    pub fn asks(&self) -> Vec<Ask> {
        let decls = self.app.decls.iter().enumerate();
        let parts = decls.flat_map(|(id, decl)| match &decl.kind {
            DeclKind::Effect { calls, .. } => (0..calls.len()).map(|at| (id, at)).collect(),
            _ => vec![],
        });
        let known: HashMap<String, (Id, usize)> = parts
            .map(|(id, at)| (self.app.effect_name(id, at), (id, at)))
            .collect();
        let mut asks = vec![];
        for (func, places) in self.module.funcs.iter().zip(&self.places) {
            for (ins, &place) in func.code.iter().zip(places) {
                if ins.op == Op::Ask {
                    let name = &self.module.effects[ins.k as usize].name;
                    // A view of the app and an answer in Drip are in the module itself.
                    if name.starts_with("view ") || name.starts_with(ANSWER) || name == WORKER_GAVE
                    {
                        continue;
                    }
                    if name.starts_with(WORKER) {
                        asks.push(Ask {
                            name: "worker".into(),
                            of: None,
                            hosts: vec![],
                            place,
                        });
                        continue;
                    }
                    let (name, hosts) = without_hosts(name);
                    asks.push(Ask {
                        name: name.into(),
                        of: known.get(name).copied(),
                        hosts: hosts.into_iter().map(String::from).collect(),
                        place,
                    });
                }
            }
        }
        asks
    }

    /// The events that something in the module waits for: each effect with its part, and where the `on` is.
    pub fn events(&self) -> Vec<((Id, usize), Place)> {
        let runs = self.runs.iter();
        let of_files = runs.filter_map(|run| {
            let decl = &self.app.decls[run.decl];
            let place = Place {
                file: decl.file,
                span: decl.span,
                ..Place::default()
            };
            Some((event_of(decl)?, place))
        });
        let told = self.told("on.sent");
        let of_views = self.made.heard.iter();
        let of_views = of_views.filter(|(_, _, step)| told.contains(&(step.file, step.span)));
        of_files.chain(of_views.map(|it| (it.0, it.1))).collect()
    }

    /// The native views that something in the module shows, such as `maps.Map`, and where.
    pub fn phones(&self) -> Vec<(&str, Place)> {
        let mut told = self.told("draw.phone");
        told.extend(self.told("draw.holder"));
        let all = self.made.phones.iter();
        let all = all.filter(|(_, _, step)| told.contains(&(step.file, step.span)));
        all.map(|it| (&*it.0, it.1)).collect()
    }

    /// The effects named by `screen ... needs ...` for every screen that remained in the module.
    pub fn screen_needs(&self) -> Vec<((Id, usize), Place)> {
        let mut seen = HashSet::new();
        let mut out = vec![];
        for id in self.owners.iter().flatten().copied() {
            if !seen.insert(id) {
                continue;
            }
            let decl = &self.app.decls[id];
            let DeclKind::Screen(screen) = &decl.kind else {
                continue;
            };
            let Some((effect, part, span)) = screen.needs else {
                continue;
            };
            let place = Place {
                file: decl.file,
                span,
                ..Place::default()
            };
            let DeclKind::Effect { calls, .. } = &self.app.decls[effect].kind else {
                continue;
            };
            let parts = match part {
                Some(at) => at..at + 1,
                None => 0..calls.len(),
            };
            for at in parts {
                out.push(((effect, at), place));
            }
        }
        out
    }

    /// Where the module tells the engine something with this name.
    fn told(&self, name: &str) -> Vec<(usize, Span)> {
        let mut all = vec![];
        for (func, places) in self.module.funcs.iter().zip(&self.places) {
            for (ins, place) in func.code.iter().zip(places) {
                if ins.op == Op::Ask && self.module.effects[ins.k as usize].name == name {
                    all.push((place.file, place.span));
                }
            }
        }
        all
    }

    /// Those of [`saved`] that are in the module.
    pub fn saved(&self) -> Vec<SavedType> {
        let states = self.module.states.iter();
        let names: HashSet<&str> = states.map(|it| &*it.name).collect();
        let mut all = saved(self.app);
        all.retain(|it| names.contains(&*self.app.path(it.id)));
        all
    }

    /// Where an instruction of the module comes from.
    pub fn place(&self, func: usize, at: usize) -> Option<Place> {
        self.places.get(func)?.get(at).copied()
    }

    /// The call in the source that draws a part with this site, and whether it gets something private.
    pub fn drawn(&self, site: i64) -> Option<(Place, bool)> {
        let drawn = self.made.drawn.get(&site)?;
        Some((drawn.place, drawn.private))
    }

    /// Why the code ended with [`drip_code::Bug::Stop`].
    pub fn stop(&self, number: i32) -> Option<&str> {
        let stop = self.made.stops.get(usize::try_from(number).ok()?)?;
        Some(&stop.why)
    }

    /// The line of each instruction. `files` has the path and the text of each source, in the order of the check.
    pub fn lines(&self, files: &[(&str, &str)]) -> Lines {
        let stops = self.made.stops.iter().map(|stop| stop.why.to_string());
        let funcs = self.owners.iter().zip(&self.places).zip(&self.sites);
        Lines {
            files: files.iter().map(|&(a, b)| (a.into(), b.into())).collect(),
            names: self.app.decls.iter().map(|it| it.name.clone()).collect(),
            stops: stops.collect(),
            funcs: funcs
                .map(|((&owner, places), sites)| lines::Func {
                    owner,
                    places: places.clone(),
                    sites: sites.clone(),
                })
                .collect(),
        }
    }
}

impl Made<'_> {
    /// These functions and all that they use, in the order in which they were asked for.
    fn reached(&self, from: &[FuncId]) -> Vec<FuncId> {
        let mut seen: HashSet<FuncId> = from.iter().copied().collect();
        let mut left = from.to_vec();
        while let Some(id) = left.pop() {
            left.extend(self.uses[id].iter().filter(|&&used| seen.insert(used)));
        }
        let mut all: Vec<FuncId> = seen.into_iter().collect();
        all.sort_unstable();
        all
    }

    fn why_not(&self, ids: &[FuncId]) -> Vec<Error> {
        let mut all: Vec<Error> = vec![];
        for id in self.reached(ids) {
            for error in self.errors.get(&id).into_iter().flatten() {
                if !all.contains(error) {
                    all.push(error.clone());
                }
            }
        }
        all.sort_by_key(|error| (error.file, error.span.start));
        all
    }
}
