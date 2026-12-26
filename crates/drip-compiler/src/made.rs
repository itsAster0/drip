//! Functions that are `made by` another one. This finds the types for which they are used, lets the other function write a body for
//! each, and checks that like any other code.
//!
//! What was written stands in a file of its own, `json.decode<trial.Mark>`, which sees what the plugin's file sees. So mistakes
//! in it have a place and are shown with it. The new body can need more of them, so this goes on until nothing is missing.
//! Types have their names here and not their numbers, because those change with each file that is added.
//!
//! `use form.of(Outing) as outing` goes the same way, before all functions: what was written is then the file that `outing` stands for.
//! Until it's there, its names are wrong without a message.

use crate::build::{Built, build_fast, build_let};
use crate::check::walk::{Part, each_expr};
use crate::check::{
    Ask, Checked, LANGUAGE, Of, Seen, Source, Written, check_helper, check_made, check_with,
    names_to_make,
};
use crate::error::{Error, Note, Span};
use crate::growth;
use crate::ir::Place;
use crate::memo::{self, read_once};
use crate::texts::escaped;
use crate::tree::{FnKind, ItemKind, UseMade};
use crate::typed::*;
use crate::words::reserved;
use drip_code::border::Value;
use std::collections::{HashMap, HashSet, VecDeque};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::iter::successors;

/// A type with more parts than this, such as `[[[..]]]`, comes only from what asks for a new type each time.
const MOST_PARTS: usize = 60;

/// A longer text is there once, and isn't put in wherever it's used.
const MOST_BYTES: usize = 200;

/// Runs one start of a module in the build, and gives what it told. It gets no effects, and has a limit.
pub type Runs<'a> = &'a dyn Fn(&Built, &str) -> Result<Vec<Value>, Stopped>;

/// Why it gave nothing.
pub struct Stopped {
    pub why: String,
    pub place: Option<Place>,
}

/// One that is still missing.
struct Want {
    /// The function without a body. Nothing for a file with names.
    of: Option<Id>,
    /// The one that writes it.
    maker: Id,
    types: Vec<Of>,
    /// See [`Written::used_as`].
    used_as: Vec<(usize, String)>,
    name: String,
    /// The first place that asks for it.
    file: usize,
    span: Span,
}

/// Where the app asks for something, also when that is only because of something else that was made.
#[derive(Clone)]
pub(crate) struct Asked {
    file: usize,
    span: Span,
}

impl Asked {
    fn by(want: &Want) -> Asked {
        Asked {
            file: want.file,
            span: want.span,
        }
    }
}

/// Checks a whole app, has all functions made that it needs, and works out each `let` of a file.
pub fn check_and_make(sources: &[Source], run: Runs) -> Checked {
    check_types(sources, run).finish(run)
}

/// The first and longest part of [`check_and_make`]: names and types.
pub fn check_types<'a>(sources: &'a [Source<'a>], run: Runs) -> Begun<'a> {
    let (written, asked) = make_names(sources, run);
    let checked = check_with(sources, &written);
    Begun {
        sources,
        checked,
        written,
        asked,
    }
}

/// An app that has its types, and not yet what is made for them.
pub struct Begun<'a> {
    sources: &'a [Source<'a>],
    checked: Checked,
    written: Vec<Written>,
    asked: Vec<Asked>,
}

impl Begun<'_> {
    /// Whether nothing was wrong until here. Otherwise the rest finds nothing that is worth waiting for.
    pub fn is_good(&self) -> bool {
        self.checked.app.is_some()
    }

    /// What is wrong so far.
    pub fn errors(&self) -> &[Error] {
        &self.checked.errors
    }

    pub fn finish(self, run: Runs) -> Checked {
        let Begun {
            sources,
            mut checked,
            mut written,
            mut asked,
        } = self;
        loop {
            if let Some(errors) = one_round(sources, &mut checked, &mut written, &mut asked, run) {
                if !errors.is_empty() {
                    checked.app = None;
                    checked.errors.extend(errors);
                }
                add_reasons(sources, &mut checked, &written, &asked);
                checked.made = written;
                return checked;
            }
            checked = check_with(sources, &written);
        }
    }
}

/// Makes what is missing, or gives what else is wrong when that's the end.
fn one_round(
    sources: &[Source],
    checked: &mut Checked,
    written: &mut Vec<Written>,
    asked: &mut Vec<Asked>,
    run: Runs,
) -> Option<Vec<Error>> {
    let mut errors = vec![];
    if let Some((app, asks)) = checked.open.take() {
        let (some, wants) = names_wanted(&app, &asks, sources, written);
        if !wants.is_empty() {
            let roots: Vec<Asked> = wants.iter().map(Asked::by).collect();
            let (new, wrong) = make(&app, sources, written, &wants, &roots, run);
            asked.extend(roots);
            written.extend(new);
            errors = wrong;
        }
        if (some || !wants.is_empty()) && errors.is_empty() {
            return None;
        }
        // Nothing is wrong, and still none of them can be the first.
        if errors.is_empty() && checked.errors.iter().all(|it| it.warning) {
            errors.extend(asks.iter().map(in_circle));
        }
    }
    let mut wants = vec![];
    if let Some(app) = &mut checked.app
        && app.has_makers()
    {
        app.exact.extend(exact(app));
        let known = written.iter().enumerate();
        let known = known.map(|(at, it)| (&*it.name, sources.len() + at));
        (app.made, wants) = wanted(app, &known.collect());
    }
    let root = |want: &Want| match want.file.checked_sub(sources.len()) {
        Some(at) if at < asked.len() => asked[at].clone(),
        _ => Asked::by(want),
    };
    if let Some(app) = &checked.app
        && !wants.is_empty()
    {
        let roots: Vec<Asked> = wants.iter().map(root).collect();
        let endless = wants.iter().position(|it| {
            it.types
                .iter()
                .any(|it| matches!(it, Of::Type(ty) if has_many_parts(ty)))
        });
        if let Some(at) = endless {
            errors.push(never_ends(&wants[at], &roots[at], app));
        } else {
            let prev = written.len();
            let (new, wrong) = make(app, sources, written, &wants, &roots, run);
            asked.extend(roots);
            written.extend(new);
            if wrong.is_empty() {
                errors = more_made(sources, written, asked, prev, run);
                if errors.is_empty() {
                    return None;
                }
            } else {
                errors = wrong;
            }
        }
    } else if let Some(app) = &mut checked.app {
        errors = work_out(app, run);
        if errors.is_empty()
            && let Err(why) = publish(app)
        {
            errors.push(*why);
        }
    }
    Some(errors)
}

/// Discovers and generates further rounds of `made by` bodies without re-checking every file of the app on each round.
fn more_made(
    sources: &[Source],
    written: &mut Vec<Written>,
    asked: &mut Vec<Asked>,
    mut prev: usize,
    run: Runs,
) -> Vec<Error> {
    loop {
        let Some(mut app) = check_made(sources, written, prev) else {
            return vec![];
        };
        app.exact = exact(&app);
        let known: HashMap<&str, usize> = written
            .iter()
            .enumerate()
            .map(|(at, it)| (&*it.name, sources.len() + at))
            .collect();
        let (_, wants) = wanted_from(&app, &known, sources.len() + prev);
        if wants.is_empty() {
            return vec![];
        }
        let roots: Vec<Asked> = wants
            .iter()
            .map(|want| match want.file.checked_sub(sources.len()) {
                Some(at) if at < asked.len() => asked[at].clone(),
                _ => Asked::by(want),
            })
            .collect();
        let endless = wants.iter().position(|it| {
            it.types
                .iter()
                .any(|it| matches!(it, Of::Type(ty) if has_many_parts(ty)))
        });
        if let Some(at) = endless {
            if check_with(sources, written).app.is_none() {
                return vec![];
            }
            return vec![never_ends(&wants[at], &roots[at], &app)];
        }
        prev = written.len();
        let asked_prev = asked.len();
        let (new, wrong) = make(&app, sources, written, &wants, &roots, run);
        asked.extend(roots);
        written.extend(new);
        if !wrong.is_empty() {
            if check_with(sources, &written[..prev]).app.is_none() {
                written.truncate(prev);
                asked.truncate(asked_prev);
                return vec![];
            }
            return wrong;
        }
    }
}

/// A mistake in what was made says what it was made for.
fn add_reasons(sources: &[Source], checked: &mut Checked, written: &[Written], asked: &[Asked]) {
    for error in &mut checked.errors {
        if let Some(at) = error.file.checked_sub(sources.len())
            && let Some(from) = asked.get(at)
        {
            let (name, home) = (&written[at].name, name_of(sources, written[at].home));
            error.notes.push(Note {
                file: from.file,
                span: from.span,
                message: format!("`{home}` made `{name}` for this. `drip expand` shows it"),
            });
        }
    }
}

fn name_of<'a>(sources: &[Source<'a>], home: Option<usize>) -> &'a str {
    home.and_then(|at| sources.get(at)).map_or("", |it| it.name)
}

/// The names that files ask for with `use form.of(Outing) as outing`, and who asked for them. It stops when something is wrong with one: the
/// whole check says what.
pub(crate) fn make_names(sources: &[Source], run: Runs) -> (Vec<Written>, Vec<Asked>) {
    let (mut written, mut asked) = (vec![], vec![]);
    while let Some((app, asks)) = names_to_make(sources, &written) {
        let (some, wants) = names_wanted(&app, &asks, sources, &mut written);
        let roots: Vec<Asked> = wants.iter().map(Asked::by).collect();
        let (new, wrong) = make(&app, sources, &written, &wants, &roots, run);
        if !wrong.is_empty() || new.is_empty() && !some {
            break;
        }
        asked.extend(roots);
        written.extend(new);
    }
    (written, asked)
}

/// Finds what can be written for each `use form.of(Outing) as outing` that has no names yet. Says whether some of them only had to be
/// told of a file that is there already, because another file asked for the same.
fn names_wanted(
    app: &App,
    asks: &[Ask],
    sources: &[Source],
    written: &mut [Written],
) -> (bool, Vec<Want>) {
    let (mut some, mut wants) = (false, Vec::<Want>::new());
    let waits: HashSet<usize> = asks.iter().map(|it| it.file).collect();
    for ask in asks {
        let Some(maker) = ask.maker else { continue };
        if !ask.of.iter().all(|it| is_whole(app, it)) {
            continue;
        }
        let home = app.decls[maker].file;
        // What writes them runs with the files that it uses, so all names in those come first.
        if used_by(sources, home).iter().any(|it| waits.contains(it)) {
            continue;
        }
        let name = names(app, maker, &ask.of);
        let used = (ask.file, ask.name.clone());
        if let Some(there) = written.iter_mut().find(|it| it.name == name) {
            there.used_as.push(used);
            some = true;
        } else if let Some(there) = wants.iter_mut().find(|it| it.name == name) {
            there.used_as.push(used);
        } else {
            wants.push(Want {
                of: None,
                maker,
                types: ask.of.clone(),
                used_as: vec![used],
                name,
                file: ask.file,
                span: ask.span,
            });
        }
    }
    (some, wants)
}

/// Whether all types in it are known.
fn is_whole(app: &App, of: &Of) -> bool {
    let mut left = match of {
        Of::Type(ty) => vec![ty.clone()],
        Of::Screen(id) => screen_types(app, *id),
    };
    let mut seen: HashSet<Type> = HashSet::new();
    while let Some(ty) = left.pop() {
        if ty.any(&mut |ty| *ty == Type::Wrong) {
            return false;
        }
        if has_many_parts(&ty) {
            continue;
        }
        ty.any(&mut |ty| {
            if let Type::Named(id, of) = ty
                && seen.insert(ty.clone())
            {
                let inside: Vec<&Type> = match &app.decls[*id].kind {
                    DeclKind::New(ty) => vec![ty],
                    DeclKind::Record { fields, .. } => fields.iter().map(|it| &it.ty).collect(),
                    DeclKind::Enum { cases, .. } => cases
                        .iter()
                        .flat_map(|it| &it.values)
                        .map(|it| &it.1)
                        .collect(),
                    _ => vec![],
                };
                left.extend(inside.into_iter().map(|ty| ty.fill(*id, of)));
            }
            false
        });
    }
    true
}

fn in_circle(ask: &Ask) -> Error {
    Error {
        code: "E058".into(),
        file: ask.file,
        span: ask.span,
        message: format!(
            "`{}` is made from something that needs `{}` already",
            ask.name, ask.name
        ),
        fix: Some("take out of these types what this line makes".into()),
        ..Error::default()
    }
}

impl App {
    fn has_makers(&self) -> bool {
        self.decls.iter().any(|it| maker(it).is_some())
    }
}

fn maker(decl: &Decl) -> Option<Id> {
    match &decl.kind {
        DeclKind::Fn(it) => it.maker,
        _ => None,
    }
}

// Which ones are needed.

fn defaults(inputs: &[Input]) -> impl Iterator<Item = &Body> {
    inputs.iter().filter_map(|it| it.default.get())
}

/// Every call of a declaration.
fn each_call<'t>(decl: &'t Decl, f: &mut dyn FnMut(&'t Call, Span)) {
    each_value(decl, &mut |value| {
        if let ExprKind::Call(call) = &value.kind {
            f(call, value.span);
        }
    });
}

/// Every value in a declaration.
pub(crate) fn each_value<'t>(decl: &'t Decl, f: &mut dyn FnMut(&'t Expr)) {
    let mut bodies: Vec<&Body> = vec![];
    match &decl.kind {
        DeclKind::Let(value) | DeclKind::Word(value) => bodies.push(&value.body),
        DeclKind::State { value, restart, .. } => {
            bodies.push(&value.body);
            bodies.extend(restart);
        }
        DeclKind::Source {
            inputs,
            fetch,
            fresh_for,
            keep_for,
            ..
        } => {
            bodies.extend(defaults(inputs));
            bodies.push(fetch);
            bodies.extend(fresh_for.iter().chain(keep_for));
        }
        DeclKind::Scope { inputs, .. } | DeclKind::Record { fields: inputs, .. } => {
            bodies.extend(defaults(inputs));
        }
        DeclKind::Fn(it) | DeclKind::Screen(it) | DeclKind::View(it) | DeclKind::Behavior(it) => {
            bodies.extend(defaults(&it.inputs).chain(&it.body));
        }
        DeclKind::Theme { values, .. } => {
            bodies.extend(values.iter().map(|it| &it.value));
        }
        DeclKind::On(on) => {
            if let Event::Value(value) = &on.event {
                each_expr(Part::Expr(value), f);
            }
            bodies.push(&on.body);
        }
        DeclKind::Test(body) | DeclKind::Always(body) => bodies.push(body),
        DeclKind::Effect { .. }
        | DeclKind::Needs { .. }
        | DeclKind::Look(_)
        | DeclKind::New(_)
        | DeclKind::Handle(_)
        | DeclKind::Enum { .. }
        | DeclKind::Answer { .. }
        | DeclKind::Idle
        | DeclKind::StandIn { .. } => {}
    }
    for body in bodies {
        each_expr(Part::Block(&body.block), f);
    }
}

fn has_generic(ty: &Type) -> bool {
    ty.any(&mut |ty| matches!(ty, Type::Generic(..)))
}

/// See [`App::exact`].
fn exact(app: &App) -> HashSet<Id> {
    let mut calls: Vec<(Id, Id)> = vec![];
    for (id, decl) in app.decls.iter().enumerate() {
        if matches!(&decl.kind, DeclKind::Fn(it) if !it.generics.is_empty()) {
            each_call(decl, &mut |call, _| {
                if let Target::Decl(to) = call.to
                    && call.of.iter().any(has_generic)
                {
                    calls.push((id, to));
                }
            });
        }
    }
    let mut exact = HashSet::new();
    loop {
        let before = exact.len();
        for (id, to) in &calls {
            if exact.contains(to) || maker(&app.decls[*to]).is_some() {
                exact.insert(*id);
            }
        }
        if exact.len() == before {
            return exact;
        }
    }
}

/// The function that was made for each function and its types.
type Made = HashMap<(Id, Vec<Type>), Id>;

/// What was made for each function and its types, and what is missing. `known` are the files with what was made, by their names.
fn wanted(app: &App, known: &HashMap<&str, usize>) -> (Made, Vec<Want>) {
    wanted_from(app, known, 0)
}

/// Same as [`wanted`], starting only from declarations in files at or after `from_file`.
fn wanted_from(app: &App, known: &HashMap<&str, usize>, from_file: usize) -> (Made, Vec<Want>) {
    let (mut made, mut wants) = (HashMap::new(), vec![]);
    let own = app.decls.iter().enumerate();
    let own: HashMap<usize, Id> = own.map(|(id, decl)| (decl.file, id)).collect();
    let all = (0..app.decls.len()).filter(|&id| {
        let file = app.decls[id].file;
        file >= from_file
            && (from_file == 0 || file + 1 < app.files.len())
            && !app.exact.contains(&id)
    });
    // Each with its types and the place of the one that calls it.
    let mut left: Vec<(Id, Vec<Type>, Option<usize>)> = all.map(|id| (id, vec![], None)).collect();
    let mut at = 0;
    let mut seen: HashSet<(Id, Vec<Type>)> = HashSet::new();
    let mut versions: HashMap<Id, usize> = HashMap::new();
    while let Some((id, of, _)) = left.get(at).cloned() {
        let by = Some(at);
        at += 1;
        let decl = &app.decls[id];
        each_call(decl, &mut |call, span| {
            let Target::Decl(to) = call.to else { return };
            let maker = maker(&app.decls[to]);
            if maker.is_none() && !app.exact.contains(&to) {
                return;
            }
            let types: Vec<Type> = call.of.iter().map(|ty| ty.fill(id, &of)).collect();
            if !seen.insert((to, types.clone())) {
                return;
            }
            let Some(maker) = maker else {
                // The build reports one that never ends.
                let versions = versions.entry(to).or_default();
                *versions += 1;
                left.push((to, types, by));
                let last = left.len() - 1;
                let chain = successors(Some(last), |&at| left[at].2).map(|at| &left[at]);
                let chain = chain.filter(|it| it.0 == to).map(|it| &*it.1);
                if growth::endless(chain, *versions > growth::MANY).is_some() {
                    left.pop();
                }
                return;
            };
            let types: Vec<Of> = types.into_iter().map(Of::Type).collect();
            let name = names(app, to, &types);
            if let Some(file) = known.get(&*name) {
                let types = types.into_iter().filter_map(|it| match it {
                    Of::Type(ty) => Some(ty),
                    Of::Screen(_) => None,
                });
                made.insert((to, types.collect()), own[file]);
            } else {
                wants.push(Want {
                    of: Some(to),
                    maker,
                    types,
                    used_as: vec![],
                    name,
                    file: decl.file,
                    span,
                });
            }
        });
    }
    (made, wants)
}

/// `json.decode<trial.Mark>`
fn names(app: &App, of: Id, types: &[Of]) -> String {
    let home = app.decls[of].file;
    let types = types.iter().map(|it| match it {
        Of::Type(ty) => shown(app, ty, home),
        Of::Screen(id) => path(app, *id, home),
    });
    let types: Vec<String> = types.collect();
    format!("{}<{}>", app.path(of), types.join(", "))
}

/// A type as it's written in what is made for this file.
pub(crate) fn shown(app: &App, ty: &Type, home: usize) -> String {
    let show = |ty: &Type| shown(app, ty, home);
    match ty {
        Type::Nil | Type::Never => "nil".into(),
        Type::Int => "int".into(),
        Type::Num => "num".into(),
        Type::Bool => "bool".into(),
        Type::Text => "text".into(),
        Type::Duration => "duration".into(),
        Type::Time => "time".into(),
        Type::Date => "date".into(),
        Type::View => "view".into(),
        Type::List(of) => format!("[{}]", show(of)),
        Type::Map(key, of) => format!("[{}: {}]", show(key), show(of)),
        Type::Maybe(of) if matches!(**of, Type::Fn(..)) => format!("({})?", show(of)),
        Type::Maybe(of) => format!("{}?", show(of)),
        Type::OrError(of, kind) if app.path(*kind) == "Error" => format!("{}!", show(of)),
        Type::OrError(of, kind) => format!("{}!{}", show(of), path(app, *kind, home)),
        Type::Private(of) => format!("private {}", show(of)),
        Type::Fn(inputs, result) => {
            let inputs: Vec<String> = inputs.iter().map(show).collect();
            format!("({}) -> {}", inputs.join(", "), show(result))
        }
        Type::Named(id, of) if of.is_empty() => path(app, *id, home),
        Type::Named(id, of) => {
            let of: Vec<String> = of.iter().map(show).collect();
            format!("{}<{}>", path(app, *id, home), of.join(", "))
        }
        Type::Look(_) | Type::Generic(..) | Type::Open(_) | Type::Wrong => "?".into(),
    }
}

fn path(app: &App, id: Id, home: usize) -> String {
    let decl = &app.decls[id];
    if decl.file == home {
        decl.name.clone()
    } else {
        format!("{}.{}", module(app, decl.file), decl.name)
    }
}

/// The file's name as it can stand before a dot. One that no file uses, such as `my-app.drip` or `match.drip`, can be anything.
fn module(app: &App, file: usize) -> String {
    let all = &app.files[file].name;
    let known = |c: char| c.is_ascii_alphanumeric() || c == '_';
    let good = all.starts_with(|c: char| c.is_ascii_lowercase()) && all.chars().all(known);
    if good && reserved(all).is_none() {
        return all.clone();
    }
    let mut name: String = all
        .chars()
        .map(|c| if known(c) { c } else { '_' })
        .collect();
    name.make_ascii_lowercase();
    if !name.starts_with(|c: char| c.is_ascii_lowercase()) {
        name = format!("file_{name}");
    }
    while reserved(&name).is_some() || app.files.iter().any(|it| it.name == name) {
        name.push('_');
    }
    name
}

// What they are made of.

/// Writes a `Shape` as Drip, with a function for each type in it. They stand in the file that calls what makes the functions.
pub(crate) struct Shapes<'a> {
    app: &'a App,
    /// The files that were given, and those that were written.
    texts: Vec<&'a str>,
    home: usize,
    /// The number of the function for each type, by its name, and the types right inside it.
    numbers: HashMap<String, (usize, Vec<Type>)>,
    pub out: String,
}

impl<'a> Shapes<'a> {
    pub fn new(app: &'a App, sources: &[Source<'a>], made: &'a [Written], home: usize) -> Self {
        let given = sources.iter().map(|it| it.text);
        Shapes {
            app,
            texts: given.chain(made.iter().map(|it| &*it.text)).collect(),
            home,
            numbers: HashMap::new(),
            out: String::new(),
        }
    }

    pub fn name(&self, ty: &Type) -> String {
        shown(self.app, ty, self.home)
    }

    /// All types inside this one and itself, each once.
    fn inside(&mut self, ty: &Type) -> Vec<Type> {
        self.all_inside(vec![ty.clone()])
    }

    fn all_inside(&mut self, types: Vec<Type>) -> Vec<Type> {
        let (mut all, mut seen) = (vec![], HashSet::new());
        let mut left = VecDeque::from(types);
        while let Some(ty) = left.pop_front() {
            let name = self.name(&ty);
            if !seen.insert(name.clone()) {
                continue;
            }
            if !self.numbers.contains_key(&name) {
                self.kind(&ty, name.clone());
            }
            left.extend(self.numbers[&name].1.iter().cloned());
            all.push(ty);
        }
        all
    }

    /// Writes the function that gives the kind of this type.
    fn kind(&mut self, ty: &Type, name: String) {
        let mut inside = vec![];
        let mut one = |c: &Self, ty: &Type| {
            inside.push(ty.clone());
            quoted(c.name(ty))
        };
        let mut before = String::new();
        let kind = match ty {
            Type::Nil | Type::Never => ".Nil".into(),
            Type::Bool => ".Bool".into(),
            Type::Int => ".Int".into(),
            Type::Num => ".Num".into(),
            Type::Text => ".Text".into(),
            Type::Duration => ".Duration".into(),
            Type::Time => ".Time".into(),
            Type::Date => ".Date".into(),
            Type::List(of) => format!(".List({})", one(self, of)),
            Type::Maybe(of) => format!(".Maybe({})", one(self, of)),
            Type::Private(of) => format!(".Private({})", one(self, of)),
            Type::Map(key, of) => format!(".Map({}, {})", one(self, key), one(self, of)),
            Type::Named(id, of) => match &self.app.decls[*id].kind {
                DeclKind::New(of) => format!(".New({})", one(self, of)),
                DeclKind::Record {
                    fields,
                    key,
                    defaults,
                    ..
                } if self.app.path(*id) != "Source" => {
                    let types: Vec<Type> = fields.iter().map(|it| it.ty.fill(*id, of)).collect();
                    before += &self.fields(*id, fields, &types, *key, defaults);
                    inside.extend(types);
                    ".Record(fields)".into()
                }
                DeclKind::Enum { cases, .. } => {
                    before += "  var cases: [ShapeCase] = []\n  var values: [ShapeField] = []\n";
                    for case in cases.iter() {
                        for (name, ty) in &case.values {
                            before += &format!(
                                "  values.push(ShapeField {{ name: {0}, outside: {0}, type: {1}, default: nil, key: false }})\n",
                                quoted(name),
                                one(self, &ty.fill(*id, of)),
                            );
                        }
                        before += &format!(
                            "  cases.push(ShapeCase {{ name: {}, outside: {}, values }})\n  values.clear()\n",
                            quoted(&case.name),
                            quoted(case.outside.as_ref().unwrap_or(&case.name))
                        );
                    }
                    ".Enum(cases)".into()
                }
                _ => ".Other".into(),
            },
            _ => ".Other".into(),
        };
        // `type Box<T> { inside: Box<[T]>? }` holds another type each time.
        if has_many_parts(ty) {
            self.add_kind(name, vec![], "", ".Other");
            return;
        }
        self.add_kind(name, inside, &before, &kind);
    }

    fn add_kind(&mut self, name: String, inside: Vec<Type>, before: &str, kind: &str) {
        let number = self.numbers.len();
        self.out += &format!("fn kind_{number}() -> ShapeKind {{\n{before}  return {kind}\n}}\n");
        self.numbers.insert(name, (number, inside));
    }

    /// The fields of a record, or the inputs of a screen, with their types.
    fn fields(
        &self,
        of: Id,
        fields: &[Input],
        types: &[Type],
        key: Option<usize>,
        defaults: &[(usize, Id)],
    ) -> String {
        let otherwise = |at: usize| {
            let mut all = defaults.iter();
            Some(all.find(|it| it.0 == at)?.1)
        };
        let mut out = "  var fields: [ShapeField] = []\n".to_string();
        for (at, (field, ty)) in fields.iter().zip(types).enumerate() {
            let default = field.default.get();
            let default = default.map(|body| self.source(of, body.block.span));
            out += &format!(
                "  fields.push(ShapeField {{ name: {}, outside: {}, type: {}, default: {}, key: {}, otherwise: {} }})\n",
                quoted(&field.name),
                quoted(field.outside.as_ref().unwrap_or(&field.name)),
                quoted(self.name(ty)),
                default.map_or("nil".into(), quoted),
                key == Some(at),
                otherwise(at).map_or("nil".into(), |id| quoted(self.hidden(of, id) + "()")),
            );
        }
        out
    }

    /// The name of a function that the compiler wrote for a type.
    fn hidden(&self, of: Id, id: Id) -> String {
        let file = module(self.app, self.app.decls[of].file);
        format!("{file}.{}", made_name(&self.app.decls[id].name))
    }

    /// The rules of a type, as they stand in its shape.
    fn rules(&self, of: &Type) -> Option<String> {
        let Type::Named(id, _) = of else { return None };
        let DeclKind::Record {
            fields,
            rules: Some(rules),
            ..
        } = &self.app.decls[*id].kind
        else {
            return None;
        };
        let each = rules.each.iter().map(
            |RuleOf {
                 fields: at, broken, ..
             }| {
                let names = at.iter().map(|&at| quoted(&fields[at].name));
                let names = names.collect::<Vec<_>>().join(", ");
                let broken = quoted(self.hidden(*id, *broken));
                format!("ShapeRule {{ fields: [{names}], broken: {broken} }}")
            },
        );
        Some(each.collect::<Vec<_>>().join(", "))
    }

    fn source(&self, id: Id, span: Span) -> &str {
        let text = self.texts.get(self.app.decls[id].file);
        &text.unwrap_or(&LANGUAGE)[span.start..span.end]
    }

    /// The function that gives the shape of a type or a screen.
    pub fn shape(&mut self, of: &Of, number: &str) {
        let (name, all) = match of {
            Of::Type(ty) => (self.name(ty), self.inside(ty)),
            Of::Screen(id) => {
                let name = path(self.app, *id, self.home);
                let mut types = screen_types(self.app, *id);
                let all = self.all_inside(types.clone());
                if !self.numbers.contains_key(&name)
                    && let DeclKind::Screen(it) = &self.app.decls[*id].kind
                {
                    let answer = types.pop().map_or(String::new(), |it| self.name(&it));
                    let fields = self.fields(*id, &it.inputs, &types, None, &[]);
                    let scope = self.app.decls[*id].scope;
                    let scope =
                        scope.map_or("nil".into(), |it| quoted(path(self.app, it, self.home)));
                    let kind = format!(".Screen(fields, {}, {scope})", quoted(answer));
                    self.add_kind(name.clone(), vec![], &fields, &kind);
                }
                (name, all)
            }
        };
        let mut body = "  var types: [text: ShapeKind] = [:]\n".to_string();
        let mut ruled = String::new();
        for ty in all {
            let name = self.name(&ty);
            let kind = self.numbers[&name].0;
            body += &format!("  types[{}] = kind_{kind}()\n", quoted(&name));
            if let Some(rules) = self.rules(&ty) {
                ruled += &format!("  rules[{}] = [{rules}]\n", quoted(&name));
            }
        }
        let rules = if ruled.is_empty() { "[:]" } else { "rules" };
        if !ruled.is_empty() {
            body += &format!("  var rules: [text: [ShapeRule]] = [:]\n{ruled}");
        }
        let kind = self.numbers[&name].0;
        self.out += &format!(
            "fn shape_{number}() -> Shape {{\n{body}  return Shape {{ name: {}, kind: kind_{kind}(), types, rules: {rules} }}\n}}\n",
            quoted(&name),
        );
    }

    /// The names of all types inside these that are in other files, and of the screens.
    fn sees(&mut self, of: &[Of]) -> Vec<Seen> {
        let mut sees = vec![];
        let mut left = vec![];
        for of in of {
            match of {
                Of::Type(ty) => {
                    left.push(ty.clone());
                    left.extend(self.inside(ty));
                }
                Of::Screen(id) => {
                    self.see(*id, &mut sees);
                    let types = screen_types(self.app, *id);
                    left.extend(self.all_inside(types));
                }
            }
        }
        for ty in left {
            ty.any(&mut |ty| {
                if let Type::Named(id, _) | Type::OrError(_, id) = ty {
                    self.see(*id, &mut sees);
                }
                false
            });
        }
        sees
    }

    fn see(&self, id: Id, sees: &mut Vec<Seen>) {
        let decl = &self.app.decls[id];
        let one = Seen {
            module: module(self.app, decl.file),
            name: decl.name.clone(),
            file: decl.file,
        };
        let own = decl.file == self.home;
        if !own && decl.file < self.texts.len() && !sees.contains(&one) {
            sees.push(one);
        }
        if let DeclKind::Record {
            rules, defaults, ..
        } = &decl.kind
        {
            let each = rules.iter().flat_map(|it| &it.each);
            // The second one calls the first.
            let each = each.flat_map(|it| [it.test, it.broken]);
            for id in each.chain(defaults.iter().map(|it| it.1)) {
                let one = Seen {
                    module: module(self.app, decl.file),
                    name: made_name(&self.app.decls[id].name),
                    file: decl.file,
                };
                if !sees.contains(&one) {
                    sees.push(one);
                }
            }
        }
    }
}

/// The types of its inputs, and of its answer at the end.
fn screen_types(app: &App, id: Id) -> Vec<Type> {
    let DeclKind::Screen(it) = &app.decls[id].kind else {
        return vec![];
    };
    let inputs = it.inputs.iter().map(|it| it.ty.clone());
    inputs.chain([it.result.clone()]).collect()
}

pub(crate) fn quoted(text: impl AsRef<str>) -> String {
    format!("\"{}\"", escaped(text.as_ref()).replace('"', "\\\""))
}

// Making them.

fn not_made(want: &Want, root: &Asked, app: &App, why: &str) -> Error {
    let mut error = Error {
        code: "E058".into(),
        file: root.file,
        span: root.span,
        message: format!("`{}` can't be made: {why}", want.name),
        ..Error::default()
    };
    let decl = &app.decls[want.of.unwrap_or(want.maker)];
    let what = match want.of {
        Some(_) => "this function is made for each type",
        None => "this function writes the names",
    };
    error.note(decl.file, decl.span, what);
    error
}

fn has_many_parts(ty: &Type) -> bool {
    let mut parts = 0;
    ty.any(&mut |_| {
        parts += 1;
        parts > MOST_PARTS
    })
}

fn never_ends(want: &Want, root: &Asked, app: &App) -> Error {
    let name = app.path(want.of.unwrap_or(want.maker));
    let mut error = not_made(want, root, app, "");
    error.message =
        format!("What is made for `{name}` needs it for a new type each time, which never ends");
    error
}

/// Why a function wrote nothing.
enum Wrong {
    Checked(Error),
    Refused(String),
    Stopped(Stopped),
}

/// How many `made by` calls are compiled and run together in one VM start, keeping memory and module size bounded.
const BATCH: usize = 64;

/// What each function writes for its types. `some` are the files that this takes, and the first one of `around` calls them.
fn bodies(
    some: &[Source],
    around: &[Written],
    wants: &[(usize, &Want)],
    run: Runs,
    wrong: &mut dyn FnMut(Wrong, usize),
) -> Vec<Option<String>> {
    let first = wants[0].0;
    let checked = check_helper(some, around);
    let Some(alone) = &checked.app else {
        let all = checked.errors.into_iter().filter(|it| !it.warning);
        all.for_each(|error| wrong(Wrong::Checked(error), first));
        return vec![];
    };
    let own: HashMap<&str, Id> = alone
        .decls
        .iter()
        .enumerate()
        .filter(|(_, it)| it.file == some.len())
        .map(|(id, it)| (it.name.as_str(), id))
        .collect();
    let unpack = |given: &Value, at: usize, wrong: &mut dyn FnMut(Wrong, usize)| {
        let text = match given {
            Value::Text(text) => text.as_str(),
            _ => "it gave no text",
        };
        match text.strip_prefix('=') {
            Some(body) => Some(body.to_string()),
            None => {
                let why = text.trim_start_matches('!').to_string();
                wrong(Wrong::Refused(why), at);
                None
            }
        }
    };
    // Happy path: run all wants of this batch in one VM start when the plugin has no module state,
    // so we only clone and initialize the module once.
    let stateless = !alone.decls.iter().any(|it| {
        it.file < some.len()
            && matches!(
                it.kind,
                DeclKind::State { .. } | DeclKind::Source { .. } | DeclKind::Scope { .. }
            )
    });
    if wants.len() > 1
        && stateless
        && let Some(&all_id) = own.get("make_all")
        && let Ok(built) = build_fast(alone, &[all_id])
        && built.runs[0].func.is_ok()
        && let Ok(given) = run(&built, &built.runs[0].start)
        && let [Value::List(items)] = given.as_slice()
        && items.len() == wants.len()
    {
        return wants
            .iter()
            .zip(items)
            .map(|(&(at, _), item)| unpack(item, at, wrong))
            .collect();
    }
    let starts: Vec<Id> = wants
        .iter()
        .map(|(at, _)| own[format!("make_{at}").as_str()])
        .collect();
    let built = match build_fast(alone, &starts) {
        Ok(built) => built,
        Err(all) => {
            all.into_iter()
                .for_each(|error| wrong(Wrong::Checked(error), first));
            return vec![];
        }
    };
    let mut bodies = vec![];
    for (&(at, _), start) in wants.iter().zip(&built.runs) {
        let body = match &start.func {
            Err(all) => {
                all.iter()
                    .for_each(|error| wrong(Wrong::Checked(error.clone()), at));
                None
            }
            Ok(_) => match run(&built, &start.start) {
                Ok(given) => match written(&given).strip_prefix('=') {
                    Some(body) => Some(body.to_string()),
                    None => {
                        let why = written(&given).trim_start_matches('!').to_string();
                        wrong(Wrong::Refused(why), at);
                        None
                    }
                },
                Err(stopped) => {
                    wrong(Wrong::Stopped(stopped), at);
                    None
                }
            },
        };
        bodies.push(body);
    }
    bodies
}

/// Lets all of these be written. What was written is there also when something is wrong with it, to be shown.
fn make(
    app: &App,
    sources: &[Source],
    before: &[Written],
    wants: &[Want],
    roots: &[Asked],
    run: Runs,
) -> (Vec<Written>, Vec<Error>) {
    memo::next_written_round();
    let mut done: Vec<Option<Written>> = wants.iter().map(|_| None).collect();
    let mut errors = vec![];
    // What writes a function stands in the same file as that function.
    let home_of = |it: &Want| app.decls[it.maker].file;
    let mut homes: Vec<usize> = wants.iter().map(home_of).collect();
    homes.sort_unstable();
    homes.dedup();
    for home in homes {
        let all_here: Vec<(usize, &Want)> = wants
            .iter()
            .enumerate()
            .filter(|it| home_of(it.1) == home)
            .collect();
        let files = used_by(sources, home);
        let alone = files.iter().position(|&at| at == home);
        let alone = alone.expect("it's the first of them");
        let some: Vec<Source> = files.iter().map(|&at| sources[at]).collect();
        let extra = names_for(&files, sources.len(), before);
        // A place in the file that calls it says nothing to anyone.
        let back = |mut error: Error, at: usize| {
            let Some(&file) = files.get(error.file) else {
                return not_made(&wants[at], &roots[at], app, &error.message);
            };
            error.file = file;
            error.notes.retain(|note| note.file < files.len());
            error
                .notes
                .iter_mut()
                .for_each(|note| note.file = files[note.file]);
            error
        };
        for here in all_here.chunks(BATCH) {
            let mut shapes = Shapes::new(app, sources, before, home);
            let mut sees = vec![];
            let mut seen_makers = HashSet::new();
            for &(at, want) in here {
                let mut inputs = vec![];
                for (n, ty) in want.types.iter().enumerate() {
                    shapes.shape(ty, &format!("{at}_{n}"));
                    inputs.push(format!("shape_{at}_{n}()"));
                }
                let maker = &app.decls[want.maker];
                let fails = matches!(&maker.kind, DeclKind::Fn(it) if matches!(it.result, Type::OrError(..)));
                let otherwise = if fails {
                    " else err { return \"!{err.message}\" }"
                } else {
                    ""
                };
                shapes.out += &format!(
                    "fn make_{at}() -> text {{\n  let made = {}.{}({}){otherwise}\n  return \"={{made}}\"\n}}\n",
                    sources[home].name,
                    maker.name,
                    inputs.join(", ")
                );
                if seen_makers.insert(want.maker) {
                    sees.push(Seen {
                        module: sources[home].name.to_string(),
                        name: maker.name.clone(),
                        file: alone,
                    });
                }
            }
            if here.len() > 1 {
                shapes.out += "fn make_all() -> [text] {\n  var all: [text] = []\n";
                for &(at, _) in here {
                    shapes.out += &format!("  all.push(make_{at}())\n");
                }
                shapes.out += "  return all\n}\n";
            }
            let caller = Written {
                name: "make".into(),
                text: std::mem::take(&mut shapes.out),
                home: None,
                sees,
                of: String::new(),
                used_as: vec![],
            };
            let mut around = Vec::with_capacity(1 + extra.len());
            around.push(caller);
            around.extend(extra.iter().map(|it| Written {
                name: it.name.clone(),
                text: it.text.clone(),
                home: it.home,
                sees: it.sees.clone(),
                of: it.of.clone(),
                used_as: it.used_as.clone(),
            }));
            let mark = memo::mark(&(&some, &around));
            let bodies = match memo::written(mark) {
                Some(texts) => texts.iter().cloned().map(Some).collect(),
                None => {
                    let before_err = errors.len();
                    let bodies = bodies(&some, &around, here, run, &mut |error, at| {
                        errors.push(match error {
                            Wrong::Checked(error) => back(error, at),
                            Wrong::Refused(why) => not_made(&wants[at], &roots[at], app, &why),
                            Wrong::Stopped(stopped) => {
                                let want = &wants[at];
                                let mut error = not_made(want, &roots[at], app, &stopped.why);
                                let place = stopped.place.filter(|it| it.file < files.len());
                                if let Some(place) = place {
                                    let maker = &app.decls[want.maker].name;
                                    let message = format!("`{maker}` stopped here");
                                    error.note(files[place.file], place.span, message);
                                }
                                error
                            }
                        });
                    });
                    if errors.len() == before_err {
                        memo::keep_written(mark, bodies.iter().flatten());
                    }
                    bodies
                }
            };
            for (&(at, want), body) in here.iter().zip(bodies) {
                let Some(body) = body else { continue };
                let sees = shapes.sees(&want.types);
                let text = match want.of {
                    Some(of) => {
                        let header = header(app, of, &want.types, &mut shapes);
                        format!("{header} {{\n{}\n}}\n", body.trim_end())
                    }
                    None => format!("{}\n", body.trim_end()),
                };
                let text = crate::format(&text).unwrap_or(text);
                let read = read_once(&text);
                let mut items = read.file.items.iter();
                let (more, what, fix) = match want.of {
                    Some(_) => (
                        items.nth(1),
                        "more than the body of a function",
                        "write only what stands between its `{ }`",
                    ),
                    None => (
                        items.find(|it| !can_be_added(&it.kind)),
                        "something that can't be added to an app like this",
                        "write only `fn`, `type`, `enum`, `view` and `let`, and the rest in the plugin's own file",
                    ),
                };
                if let Some(more) = more {
                    errors.push(Error {
                        code: "E058".into(),
                        file: sources.len() + before.len() + at,
                        span: more.span,
                        message: format!("`{}` wrote {what}", app.path(want.maker)),
                        fix: Some(fix.into()),
                        ..Error::default()
                    });
                }
                done[at] = Some(Written {
                    name: want.name.clone(),
                    text,
                    home: Some(home),
                    sees,
                    of: want
                        .of
                        .map_or(String::new(), |of| app.decls[of].name.clone()),
                    used_as: want.used_as.clone(),
                });
            }
        }
    }
    let blank = |want: &Want| Written {
        name: want.name.clone(),
        text: String::new(),
        home: None,
        sees: vec![],
        of: String::new(),
        used_as: want.used_as.clone(),
    };
    let done = done.into_iter().zip(wants);
    let done = done.map(|(one, want)| one.unwrap_or_else(|| blank(want)));
    (done.collect(), errors)
}

/// What only stands there, and does nothing by itself.
fn can_be_added(kind: &ItemKind) -> bool {
    match kind {
        ItemKind::Fn(it) => it.kind != FnKind::Word && it.maker.is_none(),
        ItemKind::Type(_) | ItemKind::Enum(_) | ItemKind::View(_) | ItemKind::Let(_) => true,
        _ => false,
    }
}

/// The files with names that these ones asked for, when only these are checked. They come after the file that calls what writes, and
/// `given` is how many files there are in the whole app.
pub(crate) fn names_for(files: &[usize], given: usize, written: &[Written]) -> Vec<Written> {
    let mut kept: Vec<usize> = vec![];
    let mut all = vec![];
    for (at, it) in written.iter().enumerate() {
        let new = |file: usize| match file.checked_sub(given) {
            None => files.iter().position(|&it| it == file),
            Some(at) => {
                let at = kept.iter().position(|&it| it == at)?;
                Some(files.len() + 1 + at)
            }
        };
        let used = it.used_as.iter();
        let used_as = used.filter_map(|(file, name)| Some((new(*file)?, name.clone())));
        let used_as: Vec<_> = used_as.collect();
        let sees: Option<Vec<Seen>> = it
            .sees
            .iter()
            .map(|it| {
                Some(Seen {
                    file: new(it.file)?,
                    module: it.module.clone(),
                    name: it.name.clone(),
                })
            })
            .collect();
        let (Some(sees), Some(home)) = (sees, it.home.and_then(new)) else {
            continue;
        };
        if used_as.is_empty() {
            continue;
        }
        kept.push(at);
        all.push(Written {
            name: it.name.clone(),
            text: it.text.clone(),
            home: Some(home),
            sees,
            of: String::new(),
            used_as,
        });
    }
    all
}

/// What a function that writes code gave.
fn written(given: &[Value]) -> &str {
    match given {
        [Value::Text(text)] => text,
        _ => "it gave no text",
    }
}

// The `let` of a file.

/// Works out each `let` of a file. A bug in one is a mistake of the build then, and none for the user.
fn work_out(app: &mut App, run: Runs) -> Vec<Error> {
    let is = |id: &Id| matches!(app.decls[*id].kind, DeclKind::Let(_));
    let mut errors = vec![];
    let mut tried = HashSet::new();
    for id in (0..app.decls.len()).filter(is).collect::<Vec<_>>() {
        work_out_one(app, id, run, &mut tried, &mut errors);
    }
    errors
}

/// Does nothing for one that was tried before, because others need it. Without a value for it, they have none either.
fn work_out_one(
    app: &mut App,
    id: Id,
    run: Runs,
    tried: &mut HashSet<Id>,
    errors: &mut Vec<Error>,
) {
    if !tried.insert(id) {
        return;
    }
    let worked = loop {
        // What can't run yet is told when the app is built.
        let Ok(built) = build_let(app, id) else {
            return;
        };
        let [start] = &*built.runs else { return };
        if start.func.is_err() {
            return;
        }
        let missing = |it: &Id| !app.lets.contains_key(it) && *it != id;
        let mut needs: Vec<Id> = built.made.lets.iter().copied().filter(missing).collect();
        needs.sort_unstable();
        if needs.is_empty() {
            match run(&built, &start.start) {
                Ok(given) => {
                    let mut mark = DefaultHasher::new();
                    drip_code::encode(&built.module).hash(&mut mark);
                    let long = |it: &Value| matches!(it, Value::Text(it) if it.len() > MOST_BYTES);
                    let is_plain = !given.is_empty()
                        && !built.made.by_build
                        && (!given.iter().any(long) || export(app, id).is_some());
                    break Worked {
                        plain: is_plain.then_some(given),
                        mark: mark.finish(),
                    };
                }
                Err(stopped) => {
                    errors.push(has_bug(app, id, &stopped));
                    return;
                }
            }
        }
        for &one in &needs {
            work_out_one(app, one, run, tried, errors);
        }
        if needs.iter().any(|it| !app.lets.contains_key(it)) {
            return;
        }
    };
    app.lets.insert(id, worked);
}

fn has_bug(app: &App, id: Id, stopped: &Stopped) -> Error {
    let decl = &app.decls[id];
    let own = app.files.len() - 1;
    let place = stopped.place.filter(|it| it.file != own);
    let (file, span) = place.map_or((decl.file, decl.span), |it| (it.file, it.span));
    let mut error = Error {
        code: "E095".into(),
        file,
        span,
        message: format!("The build can't work out `{}`: {}", decl.name, stopped.why),
        ..Error::default()
    };
    let whole = match &decl.kind {
        DeclKind::Let(value) => value.body.block.span,
        _ => decl.span,
    };
    if file != decl.file || span.start < whole.start || span.end > whole.end {
        error.note(decl.file, decl.span, "it's worked out for this `let`");
    }
    error
}

/// The file and those that it uses, in their order.
pub(crate) fn used_by(sources: &[Source], home: usize) -> Vec<usize> {
    let mut files = vec![home];
    let mut at = 0;
    while at < files.len() {
        for item in &read_once(sources[files[at]].text).file.items {
            if let ItemKind::Use(name) | ItemKind::UseMade(UseMade { file: name, .. }) = &item.kind
                && let Some(file) = sources.iter().position(|it| it.name == name.text)
                && !files.contains(&file)
            {
                files.push(file);
            }
        }
        at += 1;
    }
    files.sort_unstable();
    files
}

/// `fn decode(from: text) -> trial.Mark!`
fn header(app: &App, id: Id, types: &[Of], shapes: &mut Shapes) -> String {
    let decl = &app.decls[id];
    let types = types.iter().filter_map(|it| match it {
        Of::Type(ty) => Some(ty.clone()),
        Of::Screen(_) => None,
    });
    let types: Vec<Type> = types.collect();
    let DeclKind::Fn(function) = &decl.kind else {
        unreachable!("only functions are made");
    };
    let mut private = false;
    let mut inputs = vec![];
    for input in function.inputs.iter() {
        let ty = input.ty.fill(id, &types);
        let mut inside = shapes.inside(&ty).into_iter();
        private |= inside.any(|ty| matches!(ty, Type::Private(_)));
        inputs.push(format!("{}: {}", input.name, shapes.name(&ty)));
    }
    private &= !function.tells_private();
    let hide = |ty: Type| if private { Type::private(ty) } else { ty };
    let result = match function.result.fill(id, &types) {
        Type::Nil => Type::Nil,
        Type::OrError(of, kind) => Type::OrError(hide((*of).clone()).into(), kind),
        ty => hide(ty),
    };
    let result = match result {
        Type::Nil => String::new(),
        ty => format!(" -> {}", shapes.name(&ty)),
    };
    format!("fn {}({}){result}", decl.name, inputs.join(", "))
}

fn export(app: &App, id: Id) -> Option<(&str, &str, &str)> {
    let decl = &app.decls[id];
    let file = &app.files[decl.file];
    let home = &app.files[file.home];
    if !decl.public
        || file.home == decl.file
        || !matches!(home.from, From::Plugin)
        || !matches!(decl.kind, DeclKind::Let(_))
    {
        return None;
    }
    let name = decl.name.strip_prefix("release_")?;
    let (maker, _) = file
        .name
        .strip_prefix(&home.name)?
        .strip_prefix('.')?
        .split_once('<')?;
    Some((&home.name, maker, name))
}

/// Only generated plugin files can publish defaults. The same constants go in the caller and in the list.
fn publish(app: &mut App) -> Result<(), Box<Error>> {
    use drip_code::exports::{Constant, Export};
    let mut all = std::collections::BTreeMap::new();
    let mut last = None;
    let wrong = |id: Id, why: &str| {
        let decl = &app.decls[id];
        Box::new(Error {
            code: "E095".into(),
            file: decl.file,
            span: decl.span,
            message: format!("Can't publish `{}`: {why}", decl.name),
            ..Error::default()
        })
    };
    for (id, decl) in app.decls.iter().enumerate() {
        let Some((plugin, maker, name)) = export(app, id) else {
            continue;
        };
        let DeclKind::Let(it) = &decl.kind else {
            continue;
        };
        let values = app
            .lets
            .get(&id)
            .and_then(|it| it.plain.as_deref())
            .unwrap_or_default();
        let value = match (&it.ty, values) {
            (Type::Bool, [Value::Bool(b)]) => Constant::Bool(*b),
            (Type::Int, [Value::Int(n)]) => Constant::Int(*n),
            (Type::Num, [Value::Num(n)]) => Constant::Num(n.to_bits()),
            (Type::Text, [Value::Text(s)]) => Constant::Text(s.clone()),
            (Type::Named(ty, args), [Value::Int(index)])
                if args.is_empty()
                    && let DeclKind::Enum { cases, .. } = &app.decls[*ty].kind =>
            {
                if cases
                    .iter()
                    .any(|it| !it.values.is_empty() || it.message.is_some() || it.outside.is_some())
                {
                    return Err(wrong(id, "only plain enum cases can be published"));
                }
                let case = usize::try_from(*index)
                    .ok()
                    .and_then(|at| cases.get(at))
                    .ok_or_else(|| wrong(id, "unknown case"))?;
                let mut names: Vec<_> = cases.iter().map(|it| it.name.clone()).collect();
                names.sort();
                Constant::Choice {
                    ty: app.path(*ty),
                    case: case.name.clone(),
                    cases: names,
                }
            }
            _ => {
                return Err(wrong(
                    id,
                    "expected a constant bool, int, num, text or plain enum",
                ));
            }
        };
        let item = Export {
            plugin: plugin.into(),
            name: name.into(),
            maker: maker.into(),
            value,
        };
        if all.insert((plugin, name), item).is_some() {
            return Err(wrong(id, "this name is published twice"));
        }
        if all.len() > 128 {
            return Err(wrong(id, "at most 128 plugin defaults fit in a release"));
        }
        last = Some(id);
    }
    if let Some(id) = last {
        let entries: Vec<_> = all.into_values().collect();
        drip_code::exports::encode(&entries).map_err(|why| wrong(id, why))?;
        app.exports = entries;
    }
    Ok(())
}
