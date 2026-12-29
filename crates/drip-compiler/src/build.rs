//! From an app without mistakes to a module that the interpreter runs.

use crate::assets::AssetUse;
use crate::check::walk::{Part, each_expr};
use crate::emit;
use crate::error::{Error, Span};
use crate::ir::{self, FuncId, Place, Site};
use crate::lines::{self, Lines};
use crate::lower::types::FuncCase;
use crate::lower::{
    self, Has, HasAsset, HasCap, Made, OWN_MISTAKE, TOO_LARGE, Tables, Tells, lower, lower_checked,
};
use crate::ssa::inline::inline;
use crate::ssa::{self, End, What};
use crate::typed::{App, Call, Decl, DeclKind, Event, ExprKind, Id, On, Target, Type};
use drip_code::host::Now;
use drip_code::needs::{ANSWER, WORKER, WORKER_GAVE, heard, is_for_a_plugin, without_hosts};
use drip_code::{Checked, Ins, ModuleNeeds, Op, To};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::OnceLock;

/// Cached per-capability digests parsed from `language.drip`.
pub fn language_caps() -> &'static drip_code::caps::LanguageCaps {
    static CAPS: OnceLock<drip_code::caps::LanguageCaps> = OnceLock::new();
    CAPS.get_or_init(|| drip_code::caps::parse_language_caps(include_str!("language.drip")))
}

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
    /// Functions reachable from the entry points before inlining.
    reached: HashSet<FuncId>,
    /// First source place for each used permanent `Look` ID.
    look_places: BTreeMap<u16, Place>,
    /// First source place for each used `Whens` bit.
    when_places: BTreeMap<u8, Place>,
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
    /// Only for `drip sim`: registers the test's leading `answer(..)` handlers on a restarted VM without touching app state.
    pub setup: Option<String>,
}

/// Makes a module from these tests and functions, and from all that they use. One that can't run yet is left out of it. A function
/// for any type can't be asked for, because nothing says which type.
///
/// Gives errors only when there is no module at all.
pub fn build<'t>(app: &'t App, wanted: &[Id]) -> Result<Built<'t>, Vec<Error>> {
    build_all(
        app,
        wanted,
        Tells::Nothing,
        lower::ALL,
        &|_| true,
        &|_| true,
        true,
    )
}

/// Builds a pure module exporting these `pub fn`s for calling from outside Drip (such as a Rust server).
///
/// Refuses any function that is not a non-generic `pub fn`/`pub worker fn` outside scopes, uses
/// non-transferable types, or reaches effects, screens, `state`, `saved`, `source`, scopes, or `else undo`.
pub fn build_exports<'t>(app: &'t App, wanted: &[Id]) -> Result<Built<'t>, Vec<Error>> {
    if wanted.is_empty() {
        return Err(vec![Error {
            message: "No functions were named to export".into(),
            ..Error::default()
        }]);
    }
    let mut errors = Vec::new();
    let mut seen_ids = HashSet::new();
    for &id in wanted {
        if !seen_ids.insert(id) {
            let decl = &app.decls[id];
            errors.push(Error {
                file: decl.file,
                span: decl.span,
                message: format!("`{}` was named twice to export", app.path(id)),
                ..Error::default()
            });
            continue;
        }
        let decl = &app.decls[id];
        let path = app.path(id);
        let DeclKind::Fn(function) = &decl.kind else {
            errors.push(Error {
                file: decl.file,
                span: decl.span,
                message: format!("`{path}` isn't a function; only a `pub fn` can be exported"),
                ..Error::default()
            });
            continue;
        };
        if !decl.public {
            errors.push(Error {
                file: decl.file,
                span: decl.span,
                message: format!("`{path}` isn't `pub`, so it can't be exported"),
                fix: Some("write `pub fn`".into()),
                ..Error::default()
            });
        }
        if !function.generics.is_empty() {
            errors.push(Error {
                file: decl.file,
                span: decl.span,
                message: format!("`{path}` has type parameters and can't be exported"),
                ..Error::default()
            });
        }
        if decl.scope.is_some() {
            errors.push(Error {
                file: decl.file,
                span: decl.span,
                message: format!("`{path}` runs in a scope and can't be exported"),
                ..Error::default()
            });
        }
        if !matches!(
            function.kind,
            crate::tree::FnKind::Plain | crate::tree::FnKind::Worker
        ) {
            errors.push(Error {
                file: decl.file,
                span: decl.span,
                message: format!(
                    "`{path}` can't be exported; only a plain or `worker` `pub fn` can"
                ),
                ..Error::default()
            });
        }
        for input in function.inputs.iter() {
            let mut visited = HashSet::new();
            if let Err(why) = check_export_type(app, &input.ty, false, &mut visited, 0) {
                errors.push(Error {
                    file: decl.file,
                    span: input.span,
                    message: format!(
                        "Input `{}` of `{path}` can't be exported: {why}",
                        input.name
                    ),
                    ..Error::default()
                });
            }
        }
        let mut visited = HashSet::new();
        if let Err(why) = check_export_type(app, &function.result, true, &mut visited, 0) {
            errors.push(Error {
                file: decl.file,
                span: decl.span,
                message: format!("Result of `{path}` can't be exported: {why}"),
                ..Error::default()
            });
        }
    }
    if !errors.is_empty() {
        return Err(errors);
    }

    let built = build_all(
        app,
        wanted,
        Tells::Exports,
        lower::ALL,
        &|_| true,
        &|_| true,
        true,
    )?;

    for run in &built.runs {
        if let Err(errs) = &run.func {
            errors.extend(errs.iter().cloned());
        }
    }
    if !errors.is_empty() {
        return Err(errors);
    }

    let language = app.files.len().saturating_sub(1);
    let place_of = |func_idx: usize, ins_idx: usize| -> Place {
        let mut place = built.places[func_idx][ins_idx];
        let sites = &built.sites[func_idx];
        while place.file == language && place.site > 0 {
            let Some(site) = sites.get(place.site as usize - 1) else {
                break;
            };
            place = site.call;
        }
        place
    };

    // Map each emitted state name to whether it is a read-only file-level `let`.
    let let_names: HashSet<&str> = built
        .made
        .tables
        .states
        .iter()
        .filter(|s| s.is_let && s.scope.is_none() && s.saved.is_none())
        .map(|s| s.name.as_str())
        .collect();

    let mut seen_effects = HashSet::new();
    let mut seen_states = HashSet::new();
    for (func_idx, func) in built.module.funcs.iter().enumerate() {
        for (ins_idx, ins) in func.code.iter().enumerate() {
            match ins.op {
                Op::Ask | Op::Tell => {
                    let start = match built.module.tells.get(ins.k as usize) {
                        Some(tell) if ins.op == Op::Tell => match tell.to {
                            To::Start(at) => built.module.starts.get(at as usize),
                            To::Effect(_) => None,
                        },
                        _ => None,
                    };
                    let effect = built.module.asks(*ins);
                    let effect = effect.map(|at| &built.module.effects[at].name);
                    let raw = start.map(|it| &it.name).or(effect);
                    let raw = raw.map_or("", String::as_str);
                    let clean = without_hosts(raw).0;
                    if matches!(clean, WORKER_GAVE | "log" | "span.begins" | "span.ends") {
                        continue;
                    }
                    if seen_effects.insert(raw) {
                        let place = place_of(func_idx, ins_idx);
                        let message = if clean.starts_with(WORKER) {
                            format!(
                                "Exported function can't call worker `{}`",
                                clean.trim_start_matches(WORKER)
                            )
                        } else if clean.starts_with("view ") {
                            "Exported function can't use screens or views".into()
                        } else {
                            format!(
                                "Exported function can't use effect `{clean}` (only pure code, `log` and `span` are allowed)"
                            )
                        };
                        errors.push(Error {
                            file: place.file,
                            span: place.span,
                            message,
                            ..Error::default()
                        });
                    }
                }
                Op::GetS | Op::SetS | Op::AddS => {
                    let state_idx = ins.k as usize;
                    let state = &built.module.states[state_idx];
                    let allowed_read = ins.op == Op::GetS
                        && state.scope == 0
                        && state.saved.is_none()
                        && let_names.contains(state.name.as_str());
                    if !allowed_read && seen_states.insert(state_idx) {
                        let place = place_of(func_idx, ins_idx);
                        errors.push(Error {
                            file: place.file,
                            span: place.span,
                            message: format!(
                                "Exported function can't use state `{}` (only pure code and file-level `let`s are allowed)",
                                state.name
                            ),
                            ..Error::default()
                        });
                    }
                }
                Op::Now => {
                    let place = place_of(func_idx, ins_idx);
                    let name = reads(ins).map_or("", Now::name);
                    errors.push(Error {
                        file: place.file,
                        span: place.span,
                        message: format!(
                            "Exported function can't use `{name}` (only pure code, `log` and `span` are allowed)"
                        ),
                        ..Error::default()
                    });
                }
                Op::Open
                | Op::Close
                | Op::Forget
                | Op::Current
                | Op::Outer
                | Op::KeyS
                | Op::Single
                | Op::Together
                | Op::Undo
                | Op::Quit => {
                    let place = place_of(func_idx, ins_idx);
                    errors.push(Error {
                        file: place.file,
                        span: place.span,
                        message: "Exported function can't use scopes, `single`, `together` or `else undo`".into(),
                        ..Error::default()
                    });
                }
                _ => {}
            }
        }
    }

    if !built.module.scopes.is_empty() || !built.module.sources.is_empty() {
        errors.push(Error {
            message: "Exported module can't contain scopes or sources".into(),
            ..Error::default()
        });
    }

    if !errors.is_empty() {
        return Err(errors);
    }
    Ok(built)
}

/// Checks whether a Drip type can cross the host border of an exported function.
fn check_export_type(
    app: &App,
    ty: &Type,
    allow_top_result: bool,
    seen: &mut HashSet<(Id, Vec<Type>)>,
    depth: usize,
) -> Result<(), String> {
    // A type like Node<T> containing Node<[T]> never repeats a key.
    if depth > drip_code::border::Value::DEEPEST || lower::too_many_parts(ty) {
        return Err("the exported type is nested too deeply".into());
    }
    match ty {
        Type::Private(of) => check_export_type(app, of, allow_top_result, seen, depth + 1),
        Type::Nil if allow_top_result => Ok(()),
        Type::Nil => Err("`nil` isn't a value type here".into()),
        Type::Int
        | Type::Num
        | Type::Bool
        | Type::Text
        | Type::Date
        | Type::Time
        | Type::Duration => Ok(()),
        Type::List(of) | Type::Maybe(of) => check_export_type(app, of, false, seen, depth + 1),
        Type::Map(k, v) => {
            check_export_type(app, k, false, seen, depth + 1)?;
            check_export_type(app, v, false, seen, depth + 1)
        }
        Type::OrError(ok, err_id) if allow_top_result => {
            let ok_plain = ok.open().0;
            if *ok_plain != Type::Nil {
                check_export_type(app, ok_plain, false, seen, depth + 1)?;
            }
            check_export_type(app, &Type::named(*err_id, &[]), false, seen, depth + 1)
        }
        Type::OrError(..) => Err("a fallible `T!` can only be the top-level result".into()),
        Type::Fn(..) => Err("functions can't cross the host border".into()),
        Type::View => Err("views can't cross the host border".into()),
        Type::Look(_) => Err("looks can't cross the host border".into()),
        Type::Named(id, args) => {
            let key = (*id, args.to_vec());
            if !seen.insert(key) {
                return Ok(());
            }
            match &app.decls[*id].kind {
                DeclKind::New(inner) => check_export_type(app, inner, false, seen, depth + 1),
                DeclKind::Record { fields, .. } => {
                    for field in fields.iter() {
                        let filled = field.ty.fill(*id, args);
                        check_export_type(app, &filled, false, seen, depth + 1)?;
                    }
                    Ok(())
                }
                DeclKind::Enum { cases, .. } => {
                    for case in cases.iter() {
                        for (_, part_ty) in case.values.iter() {
                            let filled = part_ty.fill(*id, args);
                            check_export_type(app, &filled, false, seen, depth + 1)?;
                        }
                    }
                    Ok(())
                }
                DeclKind::Handle(_) => Err(format!(
                    "handle `{}` can't cross the host border",
                    app.path(*id)
                )),
                DeclKind::Scope { .. } | DeclKind::Source { .. } => Err(format!(
                    "scope `{}` can't cross the host border",
                    app.path(*id)
                )),
                _ => Err(format!("`{}` can't cross the host border", app.path(*id))),
            }
        }
        Type::Generic(..) | Type::Open(_) | Type::Wrong | Type::Never => {
            Err("unresolved type can't be exported".into())
        }
    }
}

/// The same, for an app build that has only some parts of the effects. `has X { }` is worked out here, and nothing of the other
/// branch gets into the module. An `on` for something that the build lacks is left out, because it can never happen there.
/// [`Built::asks`] says what is still used.
pub fn build_for<'t>(
    app: &'t App,
    wanted: &[Id],
    has: &'t dyn Fn(Id, usize) -> bool,
) -> Result<Built<'t>, Vec<Error>> {
    build_for_caps(app, wanted, has, &|_| true, &|_| true)
}

/// Like [`build_for`], also evaluating `has font/picture/icon` against the target build's bundled files.
pub fn build_for_assets<'t>(
    app: &'t App,
    wanted: &[Id],
    has: &'t dyn Fn(Id, usize) -> bool,
    has_asset: &'t dyn Fn(&str) -> bool,
) -> Result<Built<'t>, Vec<Error>> {
    build_for_caps(app, wanted, has, has_asset, &|_| true)
}

/// Like [`build_for_assets`], also evaluating `has <engine-cap>` (`canvas`, `look.<field>`, ..) against the target build.
pub fn build_for_caps<'t>(
    app: &'t App,
    wanted: &[Id],
    has: &'t dyn Fn(Id, usize) -> bool,
    has_asset: &'t dyn Fn(&str) -> bool,
    has_cap: &'t dyn Fn(&str) -> bool,
) -> Result<Built<'t>, Vec<Error>> {
    build_for_prefixes(app, wanted, has, has_asset, has_cap, &|_, _, _, _| {
        usize::MAX
    })
}

/// Like build_for_caps, with the number of inputs the native plugin takes for each call.
pub fn build_for_prefixes<'t>(
    app: &'t App,
    wanted: &[Id],
    has: &'t dyn Fn(Id, usize) -> bool,
    has_asset: &'t dyn Fn(&str) -> bool,
    has_cap: &'t dyn Fn(&str) -> bool,
    prefix: &'t dyn Fn(Id, usize, &crate::core_tree::Call, Place) -> usize,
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
    build_all(
        app,
        &wanted,
        Tells::Changes,
        Has { part: has, prefix },
        has_asset,
        has_cap,
        true,
    )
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
                DeclKind::On(_) | DeclKind::Test(_) | DeclKind::Always(_) => true,
                _ => false,
            }
    });
    // Together with a test, effects would be answered and never asked.
    let helpers = for_tests(app);
    let (tests, others): (Vec<Id>, Vec<Id>) = wanted.map(|(id, _)| id).partition(|&id| {
        matches!(app.decls[id].kind, DeclKind::Test(_) | DeclKind::Always(_))
            || helpers.contains(&id)
    });
    let mut all: Vec<Error> = vec![];
    let mut done = HashSet::new();
    if !others.is_empty() {
        let (made, starts, known) = lower_checked(app, &others, false, None);
        let ids: Vec<FuncId> = starts.iter().map(|it| it.0).collect();
        for error in made.why_not(&ids) {
            if !all.contains(&error) {
                all.push(error);
            }
        }
        done = known;
    }
    if !tests.is_empty() {
        let (made, starts, _) = lower_checked(app, &tests, true, Some(&done));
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

/// The functions that use something that only a test has, such as `Clock.move`, also through others. The app itself can't call them, so
/// they are looked at as a part of a test. When the app does call one, that is found where it's called.
fn for_tests(app: &App) -> HashSet<Id> {
    let language = app.files.len() - 1;
    let mut callers: HashMap<Id, Vec<Id>> = HashMap::new();
    let mut left = vec![];
    for (id, decl) in app.decls.iter().enumerate() {
        let DeclKind::Fn(function) = &decl.kind else {
            continue;
        };
        if decl.file == language && matches!(&*decl.name, "test_wait" | "test_wake") {
            left.push(id);
        }
        let Some(body) = &function.body else { continue };
        each_expr(Part::Block(&body.block), &mut |value| {
            let (ExprKind::Call(Call { to, .. }) | ExprKind::Fn(to)) = &value.kind else {
                return;
            };
            match to {
                Target::Decl(to) => callers.entry(*to).or_default().push(id),
                Target::Happen(..) => left.push(id),
                Target::Effect(of, at)
                    if matches!(&*app.effect_name(*of, *at), "Clock.move" | "Clock.wake") =>
                {
                    left.push(id);
                }
                _ => {}
            }
        });
    }
    let mut all = HashSet::new();
    while let Some(id) = left.pop() {
        // The app begins here, whatever it does.
        if app.decls[id].name != "main" && all.insert(id) {
            left.extend(callers.get(&id).into_iter().flatten());
        }
    }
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
    build_all(
        app,
        wanted,
        Tells::All,
        lower::ALL,
        &|_| true,
        &|_| true,
        true,
    )
}

/// Same as [`build_to_run`], skipping inlining and branch simplification for one-shot compile-time helper modules.
pub(crate) fn build_fast<'t>(app: &'t App, wanted: &[Id]) -> Result<Built<'t>, Vec<Error>> {
    build_all(
        app,
        wanted,
        Tells::All,
        lower::ALL,
        &|_| true,
        &|_| true,
        false,
    )
}

/// A module that works out one `let` of a file, and tells its value when that is plain.
pub(crate) fn build_let(app: &App, id: Id) -> Result<Built<'_>, Vec<Error>> {
    build_all(
        app,
        &[id],
        Tells::Results,
        lower::ALL,
        &|_| true,
        &|_| true,
        true,
    )
}

fn build_all<'t>(
    app: &'t App,
    wanted: &[Id],
    tells: Tells,
    has: Has<'t>,
    has_asset: HasAsset<'t>,
    has_cap: HasCap<'t>,
    optimize: bool,
) -> Result<Built<'t>, Vec<Error>> {
    let (mut made, starts) = lower(app, wanted, tells, has, has_asset, has_cap);
    let mut ids: Vec<FuncId> = starts.iter().map(|it| it.0).collect();
    ids.extend(&made.others);
    let all = made.reached(&good(&made, &ids));
    let mut funcs: HashMap<FuncId, ir::Func> = HashMap::new();
    for &id in &all {
        let func = made.funcs[id].take().expect("each function is made once");
        funcs.insert(id, func);
    }
    let all = defaults(&mut made, &mut funcs, all);
    // Copies are new, and states go to them now.
    made.needs.resize(free(&made, &all), vec![]);
    for (&id, func) in &funcs {
        made.needs[id] = made.tables.needs(func).collect();
    }
    let reached: HashSet<FuncId> = all.iter().copied().collect();
    let mut texts = ssa::Texts::default();
    let mut funcs: HashMap<FuncId, ssa::Func> = funcs
        .into_iter()
        .map(|(id, func)| (id, ssa::from(func, &made.types, &mut texts)))
        .collect();
    let may = may(&made, &funcs, true);
    for (id, func) in &mut funcs {
        (func.pauses, func.sets, func.tells) = (may[id].pauses, may[id].sets, may[id].tells);
    }
    let built_in = if optimize {
        inline(&mut funcs, &all, &mut texts)
    } else {
        0
    };
    // Only now, because some calls of a value go right to a function by now.
    let may = self::may(&made, &funcs, false);
    for (id, func) in &mut funcs {
        (func.pauses, func.sets) = (may[id].pauses, may[id].sets);
    }

    let mut consts = emit::Consts::default();
    let mut chosen: HashMap<FuncId, emit::Chosen> = HashMap::new();
    let (mut codes, lent) = loop {
        let mut left = good(&made, &ids);
        let mut seen: HashSet<FuncId> = left.iter().copied().collect();
        while let Some(id) = left.pop() {
            // The second time round all of them are there.
            if let Some(func) = funcs.remove(&id) {
                let func = emit::choose(func, &made.types, &made.tables, &mut consts, &texts);
                chosen.insert(id, func);
            }
            left.extend(
                chosen[&id]
                    .needs(&made.tables)
                    .filter(|&id| seen.insert(id)),
            );
        }
        let lent = emit::lent(&chosen, &made.types);
        // One that nobody can call any more isn't needed.
        let called = called(&good(&made, &ids), &chosen, &made.tables);
        let mut codes: Vec<(FuncId, emit::Code)> = vec![];
        let mut again = false;
        for id in called {
            if let Some(code) = emit::finish(&chosen[&id], &made.types, &lent, id) {
                codes.push((id, code));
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
            break (codes, lent);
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
    let mut module = emit::module(funcs, &numbers, &made.types, &made.tables, &lent, consts);
    module.settings = app.settings;
    let language = app.files.len().saturating_sub(1);
    let (needs, look_places, when_places) =
        collect_needs(app, &module, &numbers, &chosen, language)?;
    module.needs = needs;
    if cfg!(debug_assertions) {
        let unknown = drip_code::told::unknown(&module);
        assert!(unknown.is_empty(), "the engine doesn't know {unknown:?}");
    }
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
            setup: made.setups.get(&decl).cloned(),
        })
        .collect();
    Ok(Built {
        module,
        runs,
        built_in,
        places,
        sites,
        owners,
        reached,
        look_places,
        when_places,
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

/// What each function may do. Without `values`, a call of a function that is a value counts for nothing, as in the module.
fn may(made: &Made, funcs: &HashMap<FuncId, ssa::Func>, values: bool) -> HashMap<FuncId, May> {
    let mut callers: HashMap<FuncId, Vec<FuncId>> = HashMap::new();
    let mut may: HashMap<FuncId, May> = HashMap::new();
    for (&id, func) in funcs {
        let own = may.entry(id).or_default();
        for block in &func.blocks {
            own.sets |= matches!(block.end, End::Quit);
            for step in &block.steps {
                let step = &func.steps[step.at()];
                own.pauses |= step.what.pauses();
                own.sets |= step.what.sets();
                own.tells |= matches!(step.what, What::Tell(at)
                    if is_for_a_plugin(made.tables.told(&made.tables.tells[at as usize])));
                let starts = match step.what {
                    What::Call(to) => vec![to as FuncId],
                    What::Single(at) => made.tables.funcs(Op::Single, at as usize),
                    What::Together(at) => made.tables.funcs(Op::Together, at as usize),
                    What::CallValue(at) if values => {
                        let cases = made.types.functions[at as usize].cases.iter();
                        let cases = cases.map(|case| case.func);
                        cases.filter(|id| funcs.contains_key(id)).collect()
                    }
                    _ => vec![],
                };
                for to in starts {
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

/// The default of a field that a `saved` from before didn't have, and what makes a value of now from one of another type. Both run before
/// any state is there, also before those of a `let` of a file. So they get copies of the functions, which work out what such a `let` is
/// and what a state of the app starts with. Without them it would be a bug, and everything in the `saved` would be lost.
fn defaults(
    made: &mut Made,
    funcs: &mut HashMap<FuncId, ir::Func>,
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
        uses(func).for_each(|to| callers.entry(to).or_default().push(id));
        let mut steps = func.blocks.iter().flat_map(|block| &block.steps);
        if steps.any(|step| matches!(step.what, ir::What::State(at) if states[at].scope.is_none()))
        {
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
            if let ir::What::State(at) = step.what
                && states[at].scope.is_none()
            {
                step.what = ir::What::Call(states[at].first);
            }
        }
        left.extend(uses(&copy));
        copies.insert(id, next);
        funcs.insert(next, copy);
        all.push(next);
        next += 1;
    }
    // A value of such a copy is another case of its type. It never gets out of what makes the default.
    for of in &mut made.types.functions {
        for at in 0..of.cases.len() {
            if let Some(&func) = copies.get(&of.cases[at].func) {
                let called = format!("{} in a default", of.cases[at].called);
                let takes = of.cases[at].takes;
                of.cases.push(FuncCase {
                    func,
                    takes,
                    called,
                });
            }
        }
    }
    use_copies(funcs, &copies);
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

/// Lets copies use each other.
fn use_copies(funcs: &mut HashMap<FuncId, ir::Func>, copies: &HashMap<FuncId, FuncId>) {
    for id in copies.values() {
        let func = funcs.get_mut(id).expect("it was just made");
        for step in func.blocks.iter_mut().flat_map(|block| &mut block.steps) {
            if let ir::What::Call(to) | ir::What::Value(to) = &mut step.what
                && let Some(&copy) = copies.get(to)
            {
                *to = copy;
            }
        }
    }
}

/// The functions that this one calls or makes a value of.
fn uses(func: &ir::Func) -> impl Iterator<Item = FuncId> {
    let steps = func.blocks.iter().flat_map(|block| &block.steps);
    steps.filter_map(|step| match step.what {
        ir::What::Call(to) | ir::What::Value(to) => Some(to),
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

impl<'t> Built<'t> {
    /// Why something isn't in the module that the app does by itself, such as an `on` or a look. No run has these errors.
    pub fn left_out(&self) -> Vec<Error> {
        self.made.why_not(&self.made.others)
    }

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
                if let Some(now) = reads(ins) {
                    asks.push(Ask {
                        name: now.name().into(),
                        of: known.get(now.name()).copied(),
                        hosts: vec![],
                        place,
                    });
                }
                if let Some(effect) = self.module.asks(*ins) {
                    let name = &self.module.effects[effect].name;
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

    /// Every VM instruction present in the emitted module, with its first source place
    /// (resolved out of `language.drip` to the user call site when inlined or called from user code).
    pub fn op_places(&self) -> Vec<(Op, Place)> {
        let language = self.app.files.len().saturating_sub(1);
        let unwind = |func_idx: usize, mut place: Place| -> Place {
            let sites = &self.sites[func_idx];
            while place.file == language && place.site > 0 {
                let Some(site) = sites.get(place.site as usize - 1) else {
                    break;
                };
                place = site.call;
            }
            place
        };
        // First user-file call site for each function, in case a language helper was not inlined.
        let mut caller_of: HashMap<usize, Place> = HashMap::new();
        for (func_idx, (func, places)) in self.module.funcs.iter().zip(&self.places).enumerate() {
            for (ins, &place) in func.code.iter().zip(places) {
                if ins.op == Op::Call {
                    let target = ins.k as usize;
                    let resolved = unwind(func_idx, place);
                    if resolved.file != language {
                        caller_of.entry(target).or_insert(resolved);
                    }
                }
            }
        }
        // Propagate one hop in case a language helper calls another language helper.
        for _ in 0..4 {
            let snapshot = caller_of.clone();
            for (func_idx, func) in self.module.funcs.iter().enumerate() {
                let Some(&call_place) = snapshot.get(&func_idx) else {
                    continue;
                };
                for ins in &func.code {
                    if ins.op == Op::Call {
                        caller_of.entry(ins.k as usize).or_insert(call_place);
                    }
                }
            }
        }
        let mut first: BTreeMap<u8, (Op, Place)> = BTreeMap::new();
        for (func_idx, (func, places)) in self.module.funcs.iter().zip(&self.places).enumerate() {
            for (ins, &place) in func.code.iter().zip(places) {
                let mut resolved = unwind(func_idx, place);
                if resolved.file == language
                    && let Some(&call_place) = caller_of.get(&func_idx)
                {
                    resolved = call_place;
                }
                let entry = first.entry(ins.op as u8).or_insert((ins.op, resolved));
                if entry.1.file == language && resolved.file != language {
                    entry.1 = resolved;
                }
            }
        }
        first.into_values().collect()
    }

    /// Permanent `Look` IDs used by the emitted module, with their first source places.
    pub fn look_places(&self) -> &BTreeMap<u16, Place> {
        &self.look_places
    }

    /// `Whens` bits used by the emitted module, with their first source places.
    pub fn when_places(&self) -> &BTreeMap<u8, Place> {
        &self.when_places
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
        let followed = self.made.followed.iter();
        let followed = followed.filter(|it| self.reached.contains(&it.2));
        of_files
            .chain(of_views.map(|it| (it.0, it.1)))
            .chain(followed.map(|it| (it.0, it.1)))
            .collect()
    }

    /// The native views that something in the module shows, such as `maps.Map`, and where.
    pub fn phones(&self) -> Vec<(&str, Place)> {
        let mut told = self.told("draw.phone");
        told.extend(self.told("draw.holder"));
        let all = self.made.phones.iter();
        let all = all.filter(|(_, _, step)| told.contains(&(step.file, step.span)));
        all.map(|it| (&*it.0, it.1)).collect()
    }

    /// Bundled fonts, pictures and icons used by reachable code in the module.
    pub fn assets(&self) -> Vec<AssetUse> {
        let mut out: Vec<AssetUse> = self
            .made
            .assets
            .iter()
            .filter(|(_, func)| self.reached.contains(func))
            .map(|(asset, _)| asset.clone())
            .collect();
        out.sort_by_key(|it| (it.place.file, it.place.span.start, it.kind));
        out.dedup();
        out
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
                let asks = self.module.asks(*ins);
                if asks.is_some_and(|at| self.module.effects[at].name == name) {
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

    /// All drawn part sites with their source places and privacy flags.
    pub fn drawn_all(&self) -> impl Iterator<Item = (i64, (Place, bool))> + '_ {
        self.made
            .drawn
            .iter()
            .map(|(&site, it)| (site, (it.place, it.private)))
    }

    /// The declaration that a function in the module comes from, when it has one.
    pub fn owner(&self, func: usize) -> Option<Id> {
        self.owners.get(func).copied().flatten()
    }

    /// The app that it was built from.
    pub fn typed(&self) -> &'t App {
        self.app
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
            left.extend(self.needs[id].iter().filter(|&&used| seen.insert(used)));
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

/// What this instruction reads from the phone without a pause.
fn reads(ins: &Ins) -> Option<Now> {
    (ins.op == Op::Now).then(|| Now::of(ins.k)).flatten()
}

/// Whether an effect name is an internal/test-runner synthetic hook rather than an engine capability.
fn is_synthetic_effect(raw_without_tell: &str) -> bool {
    raw_without_tell.starts_with("view ")
        || raw_without_tell.starts_with(ANSWER)
        || raw_without_tell == crate::GAVE
        || raw_without_tell == crate::EVENT
        || raw_without_tell == "test.wait"
        || raw_without_tell == "test.wake"
        || matches!(
            raw_without_tell,
            "screen.drawn"
                | "screen.resize"
                | "screen.press"
                | "screen.press_long"
                | "screen.press_back"
                | "screen.write"
                | "screen.visible"
                | "screen.shows"
        )
        || raw_without_tell.starts_with(crate::ANSWERED)
        || raw_without_tell.starts_with(crate::READS)
        || raw_without_tell.starts_with(crate::SIM_MISSING)
        || raw_without_tell.starts_with(crate::SIM_ERROR)
        || raw_without_tell.starts_with(crate::SIM_EVENT)
        || raw_without_tell.starts_with(crate::CAME)
        || raw_without_tell.starts_with(crate::HAPPEN)
        || raw_without_tell.starts_with(crate::OLDER)
}

type CollectedNeeds = (ModuleNeeds, BTreeMap<u16, Place>, BTreeMap<u8, Place>);

/// Collects the engine capabilities, look IDs, and `Whens` bits referenced by the final emitted module.
/// Returns a compiler error if any engine capability used by the module has no shape digest.
fn collect_needs(
    app: &App,
    module: &drip_code::Module,
    numbers: &HashMap<FuncId, usize>,
    chosen: &HashMap<FuncId, emit::Chosen>,
    language: usize,
) -> Result<CollectedNeeds, Vec<Error>> {
    let mut whens = 0u64;
    let mut look_places: BTreeMap<u16, Place> = BTreeMap::new();
    let mut when_places: BTreeMap<u8, Place> = BTreeMap::new();
    let mut ordered_ids: Vec<(usize, FuncId)> = numbers.iter().map(|(&id, &at)| (at, id)).collect();
    ordered_ids.sort_unstable();
    for (_, id) in ordered_ids {
        let func = &chosen[&id];
        for &(look_id, place) in func.looks() {
            let entry = look_places.entry(look_id).or_insert(place);
            if entry.file == language && place.file != language {
                *entry = place;
            }
        }
        for &(bit, place) in func.whens() {
            whens |= 1u64 << bit;
            let entry = when_places.entry(bit).or_insert(place);
            if entry.file == language && place.file != language {
                *entry = place;
            }
        }
    }
    let looks: Vec<u16> = look_places.keys().copied().collect();

    let mut user_effects: HashSet<String> = HashSet::new();
    for (id, decl) in app.decls.iter().enumerate() {
        if decl.file != language
            && let DeclKind::Effect { calls, .. } = &decl.kind
        {
            for part in 0..calls.len() {
                user_effects.insert(app.effect_name(id, part));
            }
        }
    }

    let digests = &language_caps().digests;
    let mut caps = BTreeMap::new();
    let mut errors = Vec::new();
    let mut require_cap = |name: &str, errors: &mut Vec<Error>| {
        if let Some(&digest) = digests.get(name) {
            caps.insert(name.to_string(), digest);
        } else {
            errors.push(Error {
                code: OWN_MISTAKE.into(),
                message: format!("Engine capability `{name}` has no shape digest"),
                ..Error::default()
            });
        }
    };

    for effect in &module.effects {
        let stripped = effect
            .name
            .strip_prefix(drip_code::needs::TELL)
            .unwrap_or(&effect.name);
        if is_synthetic_effect(stripped) {
            continue;
        }
        let (raw, _) = without_hosts(&effect.name);
        if raw.starts_with(WORKER) || raw == WORKER_GAVE {
            require_cap("worker", &mut errors);
        } else if !user_effects.contains(raw) {
            require_cap(raw, &mut errors);
        }
    }
    for start in &module.starts {
        if let Some(event) = heard(&start.name)
            && !matches!(event, "change" | "changes" | "changed")
            && !user_effects.contains(event)
        {
            require_cap(event, &mut errors);
        }
    }
    for &id in &looks {
        match drip_code::caps::look_by_id(id) {
            Some(def) => require_cap(&format!("look:{}", def.name), &mut errors),
            None => errors.push(Error {
                code: OWN_MISTAKE.into(),
                message: format!("Unknown look ID `{id}` has no shape digest"),
                ..Error::default()
            }),
        }
    }
    for bit in 0..64u8 {
        if (whens & (1u64 << bit)) != 0 {
            match drip_code::caps::when_by_bit(bit) {
                Some(def) => require_cap(&format!("when:{}", def.name), &mut errors),
                None => errors.push(Error {
                    code: OWN_MISTAKE.into(),
                    message: format!("Unknown when bit `{bit}` has no shape digest"),
                    ..Error::default()
                }),
            }
        }
    }
    for name in module.settings.custom_names() {
        require_cap(&format!("setting:{name}"), &mut errors);
    }

    if !errors.is_empty() {
        return Err(errors);
    }

    Ok((
        ModuleNeeds {
            whens,
            looks,
            caps: caps.into_iter().collect(),
        },
        look_places,
        when_places,
    ))
}

#[cfg(test)]
mod needs_tests {
    use super::*;
    use drip_code::{Effect, Module};

    #[test]
    fn missing_engine_effect_digest_is_a_compiler_error() {
        let mut module = Module::default();
        module.effects.push(Effect {
            name: "draw.unknown_future_part".into(),
            tells: true,
            inputs: vec![],
            results: vec![],
        });
        let app = crate::check(&[crate::Source {
            name: "main",
            text: "fn main() { }",
            plugin: false,
        }])
        .app
        .unwrap();
        let err = collect_needs(
            &app,
            &module,
            &HashMap::new(),
            &HashMap::new(),
            app.files.len() - 1,
        )
        .unwrap_err();
        assert!(
            err.iter()
                .any(|e| e.message.contains("draw.unknown_future_part")),
            "{err:?}"
        );
    }
}
