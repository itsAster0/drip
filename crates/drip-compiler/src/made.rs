//! Functions that are `made by` another one. This finds the types for which they are used, lets the other function write a body for
//! each, and checks that like any other code.
//!
//! What was written stands in a file of its own, `json.decode<trial.Mark>`, which sees what the plugin's file sees. So mistakes
//! in it have a place and are shown with it. The new body can need more of them, so this goes on until nothing is missing.
//! Types have their names here and not their numbers, because those change with each file that is added.

use crate::build::{Built, build_let, build_to_run};
use crate::check::walk::{Part, each_expr};
use crate::check::{Checked, LANGUAGE, Seen, Source, Written, check_with};
use crate::error::{Error, Note, Span};
use crate::ir::Place;
use crate::texts::escaped;
use crate::typed::*;
use crate::words::reserved;
use drip_code::border::Value;
use std::collections::{HashMap, HashSet, VecDeque};
use std::hash::{DefaultHasher, Hash, Hasher};

/// A type with more parts than this, such as `[[[..]]]`, comes only from what asks for a new type each time.
const MOST_PARTS: usize = 60;

/// So many versions of one function for any type are looked at. The build reports more.
const MOST_VERSIONS: usize = 1000;

/// A longer text is there once, and isn't put in wherever it's used.
const MOST_BYTES: usize = 200;

/// What was made for one type.
pub struct MadeCode {
    /// Such as `json.decode<trial.Mark>`. It stands for the path of a file.
    pub name: String,
    pub text: String,
}

/// Runs one start of a module in the build, and gives what it told. It gets no effects, and has a limit.
pub type Runs<'a> = &'a dyn Fn(&Built, &str) -> Result<Vec<Value>, Stopped>;

/// Why it gave nothing.
pub struct Stopped {
    pub why: String,
    pub place: Option<Place>,
}

/// One that is still missing.
struct Want {
    /// The function without a body, and the one that writes it.
    of: Id,
    maker: Id,
    types: Vec<Type>,
    name: String,
    /// The first place that asks for it.
    file: usize,
    span: Span,
}

/// Where the app asks for something, also when that is only because of something else that was made.
#[derive(Clone)]
struct Asked {
    file: usize,
    span: Span,
}

/// Checks a whole app, has all functions made that it needs, and works out each `let` of a file.
pub fn check_and_make(sources: &[Source], run: Runs) -> Checked {
    let mut written: Vec<Written> = vec![];
    let mut asked: Vec<Asked> = vec![];
    loop {
        let mut checked = check_with(sources, &written);
        let mut wants = vec![];
        if let Some(app) = &mut checked.app
            && app.has_makers()
        {
            app.exact = exact(app);
            let known = written.iter().enumerate();
            let known = known.map(|(at, it)| (&*it.name, sources.len() + at));
            (app.made, wants) = wanted(app, &known.collect());
        }
        let root = |want: &Want| match want.file.checked_sub(sources.len()) {
            Some(at) if at < asked.len() => asked[at].clone(),
            _ => Asked {
                file: want.file,
                span: want.span,
            },
        };
        let mut errors = vec![];
        if let Some(app) = &checked.app
            && !wants.is_empty()
        {
            let roots: Vec<Asked> = wants.iter().map(root).collect();
            let endless = wants
                .iter()
                .position(|it| it.types.iter().any(has_many_parts));
            if let Some(at) = endless {
                errors.push(never_ends(&wants[at], &roots[at], app));
            } else {
                let (new, wrong) = make(app, sources, written.len(), &wants, &roots, run);
                asked.extend(roots);
                written.extend(new);
                if wrong.is_empty() {
                    continue;
                }
                errors = wrong;
            }
        } else if let Some(app) = &mut checked.app {
            errors = work_out(app, run);
        }
        if !errors.is_empty() {
            checked.app = None;
            checked.errors.extend(errors);
        }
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
        let made = written.into_iter().map(|it| MadeCode {
            name: it.name,
            text: it.text,
        });
        checked.made = made.collect();
        return checked;
    }
}

fn name_of<'a>(sources: &[Source<'a>], home: Option<usize>) -> &'a str {
    home.and_then(|at| sources.get(at)).map_or("", |it| it.name)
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
    let mut bodies: Vec<&Body> = vec![];
    let mut call = |value: &'t Expr| {
        if let ExprKind::Call(call) = &value.kind {
            f(call, value.span);
        }
    };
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
        DeclKind::Theme { values, views, .. } => {
            bodies.extend(values.iter().map(|it| &it.value));
            bodies.extend(views.iter().filter_map(|(_, it)| it.body.as_ref()));
        }
        DeclKind::On(on) => {
            if let Event::Value(value) = &on.event {
                each_expr(Part::Expr(value), &mut call);
            }
            bodies.push(&on.body);
        }
        DeclKind::Test(body) => bodies.push(body),
        DeclKind::Effect { .. }
        | DeclKind::Needs { .. }
        | DeclKind::Look(_)
        | DeclKind::New(_)
        | DeclKind::Handle(_)
        | DeclKind::Enum { .. }
        | DeclKind::Answer { .. } => {}
    }
    for body in bodies {
        each_expr(Part::Block(&body.block), &mut call);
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
    let (mut made, mut wants) = (HashMap::new(), vec![]);
    let own = app.decls.iter().enumerate();
    let own: HashMap<usize, Id> = own.map(|(id, decl)| (decl.file, id)).collect();
    let all = (0..app.decls.len()).filter(|id| !app.exact.contains(id));
    let mut left: VecDeque<(Id, Vec<Type>)> = all.map(|id| (id, vec![])).collect();
    let mut seen: HashSet<(Id, Vec<Type>)> = HashSet::new();
    let mut versions: HashMap<Id, usize> = HashMap::new();
    while let Some((id, of)) = left.pop_front() {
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
                if *versions <= MOST_VERSIONS {
                    left.push_back((to, types));
                }
                return;
            };
            let name = names(app, to, &types);
            if let Some(file) = known.get(&*name) {
                made.insert((to, types), own[file]);
            } else {
                wants.push(Want {
                    of: to,
                    maker,
                    types,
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
fn names(app: &App, of: Id, types: &[Type]) -> String {
    let home = app.decls[of].file;
    let types: Vec<String> = types.iter().map(|ty| shown(app, ty, home)).collect();
    format!("{}<{}>", app.path(of), types.join(", "))
}

/// A type as it's written in what is made for this file.
fn shown(app: &App, ty: &Type, home: usize) -> String {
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
struct Shapes<'a> {
    app: &'a App,
    sources: &'a [Source<'a>],
    home: usize,
    /// The number of the function for each type, by its name, and the types right inside it.
    numbers: HashMap<String, (usize, Vec<Type>)>,
    out: String,
}

impl Shapes<'_> {
    fn name(&self, ty: &Type) -> String {
        shown(self.app, ty, self.home)
    }

    /// All types inside this one and itself, each once.
    fn inside(&mut self, ty: &Type) -> Vec<Type> {
        let (mut all, mut seen) = (vec![], HashSet::new());
        let mut left = VecDeque::from([ty.clone()]);
        while let Some(ty) = left.pop_front() {
            let name = self.name(&ty);
            if !seen.insert(name.clone()) {
                continue;
            }
            if !self.numbers.contains_key(&name) {
                self.kind(&ty, &name);
            }
            left.extend(self.numbers[&name].1.iter().cloned());
            all.push(ty);
        }
        all
    }

    /// Writes the function that gives the kind of this type.
    fn kind(&mut self, ty: &Type, name: &str) {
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
                DeclKind::Record { fields, key, .. } if self.app.path(*id) != "Source" => {
                    before += "  var fields: [ShapeField] = []\n";
                    for (at, field) in fields.iter().enumerate() {
                        let default = field.default.get();
                        let default = default.map(|body| self.source(*id, body.block.span));
                        before += &format!(
                            "  fields.push(ShapeField {{ name: {}, outside: {}, type: {}, default: {}, key: {} }})\n",
                            quoted(&field.name),
                            quoted(field.outside.as_ref().unwrap_or(&field.name)),
                            one(self, &field.ty.fill(*id, of)),
                            default.map_or("nil".into(), quoted),
                            *key == Some(at),
                        );
                    }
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
        let number = self.numbers.len();
        self.out += &format!("fn kind_{number}() -> ShapeKind {{\n{before}  return {kind}\n}}\n");
        self.numbers.insert(name.into(), (number, inside));
    }

    fn source(&self, id: Id, span: Span) -> &str {
        let text = self.sources.get(self.app.decls[id].file);
        &text.map_or(LANGUAGE, |it| it.text)[span.start..span.end]
    }

    /// The function that gives the shape of a type.
    fn shape(&mut self, ty: &Type, number: &str) {
        let mut body = "  var types: [text: ShapeKind] = [:]\n".to_string();
        for ty in self.inside(ty) {
            let name = self.name(&ty);
            let kind = self.numbers[&name].0;
            body += &format!("  types[{}] = kind_{kind}()\n", quoted(&name));
        }
        let name = self.name(ty);
        let kind = self.numbers[&name].0;
        self.out += &format!(
            "fn shape_{number}() -> Shape {{\n{body}  return Shape {{ name: {}, kind: kind_{kind}(), types }}\n}}\n",
            quoted(&name)
        );
    }

    /// The names of all types inside these that are in other files.
    fn sees(&mut self, types: &[Type]) -> Vec<Seen> {
        let mut sees = vec![];
        let mut left: Vec<Type> = types.to_vec();
        for ty in types {
            left.extend(self.inside(ty));
        }
        for ty in left {
            ty.any(&mut |ty| {
                if let Type::Named(id, _) | Type::OrError(_, id) = ty {
                    let decl = &self.app.decls[*id];
                    let one = Seen {
                        module: module(self.app, decl.file),
                        name: decl.name.clone(),
                        file: decl.file,
                    };
                    if decl.file != self.home
                        && decl.file < self.sources.len()
                        && !sees.contains(&one)
                    {
                        sees.push(one);
                    }
                }
                false
            });
        }
        sees
    }
}

fn quoted(text: impl AsRef<str>) -> String {
    format!("\"{}\"", escaped(text.as_ref()).replace('"', "\\\""))
}

// Making them.

fn not_made(want: &Want, root: &Asked, app: &App, why: &str) -> Error {
    let mut error = Error {
        code: "E058",
        file: root.file,
        span: root.span,
        message: format!("`{}` can't be made: {why}", want.name),
        ..Error::default()
    };
    let decl = &app.decls[want.of];
    error.note(decl.file, decl.span, "this function is made for each type");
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
    let name = app.path(want.of);
    let mut error = not_made(want, root, app, "");
    error.message =
        format!("What is made for `{name}` needs it for a new type each time, which never ends");
    error
}

/// Lets all of these be written. What was written is there also when something is wrong with it, to be shown.
fn make(
    app: &App,
    sources: &[Source],
    before: usize,
    wants: &[Want],
    roots: &[Asked],
    run: Runs,
) -> (Vec<Written>, Vec<Error>) {
    let mut done: Vec<Option<Written>> = wants.iter().map(|_| None).collect();
    let mut errors = vec![];
    let mut homes: Vec<usize> = wants.iter().map(|it| app.decls[it.of].file).collect();
    homes.sort_unstable();
    homes.dedup();
    for home in homes {
        let mut shapes = Shapes {
            app,
            sources,
            home,
            numbers: HashMap::new(),
            out: String::new(),
        };
        let here = |it: &(usize, &Want)| app.decls[it.1.of].file == home;
        let here: Vec<(usize, &Want)> = wants.iter().enumerate().filter(here).collect();
        let mut sees = vec![];
        for &(at, want) in &here {
            let mut inputs = vec![];
            for (n, ty) in want.types.iter().enumerate() {
                shapes.shape(ty, &format!("{at}_{n}"));
                inputs.push(format!("shape_{at}_{n}()"));
            }
            let maker = &app.decls[want.maker];
            let fails =
                matches!(&maker.kind, DeclKind::Fn(it) if matches!(it.result, Type::OrError(..)));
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
        }
        let files = used_by(sources, home);
        let alone = files.iter().position(|&at| at == home);
        let alone = alone.expect("it's the first of them");
        for &(_, want) in &here {
            sees.push(Seen {
                module: sources[home].name.to_string(),
                name: app.decls[want.maker].name.clone(),
                file: alone,
            });
        }
        let some: Vec<Source> = files.iter().map(|&at| sources[at]).collect();
        let caller = Written {
            name: "make".into(),
            text: std::mem::take(&mut shapes.out),
            home: None,
            sees,
            of: String::new(),
        };
        let caller = [caller];
        let checked = check_with(&some, &caller);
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
        let Some(alone) = &checked.app else {
            let wrong = checked.errors.into_iter().filter(|it| !it.warning);
            errors.extend(wrong.map(|error| back(error, here[0].0)));
            continue;
        };
        let start = |at: usize| {
            let name = format!("make_{at}");
            let there = |it: &Decl| it.file == files.len() && it.name == name;
            alone
                .decls
                .iter()
                .position(there)
                .expect("it was just written")
        };
        let starts: Vec<Id> = here.iter().map(|it| start(it.0)).collect();
        let built = match build_to_run(alone, &starts) {
            Ok(built) => built,
            Err(all) => {
                errors.extend(all.into_iter().map(|error| back(error, here[0].0)));
                continue;
            }
        };
        for (&(at, want), start) in here.iter().zip(&built.runs) {
            if let Err(all) = &start.func {
                errors.extend(all.iter().map(|error| back(error.clone(), at)));
                continue;
            }
            let body = match run(&built, &start.start) {
                Ok(given) => match written(&given).strip_prefix('=') {
                    Some(body) => body.to_string(),
                    None => {
                        errors.push(not_made(
                            want,
                            &roots[at],
                            app,
                            written(&given).trim_start_matches('!'),
                        ));
                        continue;
                    }
                },
                Err(stopped) => {
                    let mut error = not_made(want, &roots[at], app, &stopped.why);
                    let place = stopped.place.filter(|it| it.file < files.len());
                    if let Some(place) = place {
                        let maker = &app.decls[want.maker].name;
                        let message = format!("`{maker}` stopped here");
                        error.note(files[place.file], place.span, message);
                    }
                    errors.push(error);
                    continue;
                }
            };
            let sees = shapes.sees(&want.types);
            let text = format!(
                "{} {{\n{}\n}}\n",
                header(app, want, &mut shapes),
                body.trim_end()
            );
            let text = crate::format(&text).unwrap_or(text);
            let more = crate::read(&text).file.items.into_iter().nth(1);
            if let Some(more) = more {
                errors.push(Error {
                    code: "E058",
                    file: sources.len() + before + at,
                    span: more.span,
                    message: format!(
                        "`{}` wrote more than the body of a function",
                        app.path(want.maker)
                    ),
                    fix: Some("write only what stands between its `{ }`".into()),
                    ..Error::default()
                });
            }
            done[at] = Some(Written {
                name: want.name.clone(),
                text,
                home: Some(home),
                sees,
                of: app.decls[want.of].name.clone(),
            });
        }
    }
    let blank = |want: &Want| Written {
        name: want.name.clone(),
        text: String::new(),
        home: None,
        sees: vec![],
        of: String::new(),
    };
    let done = done.into_iter().zip(wants);
    let done = done.map(|(one, want)| one.unwrap_or_else(|| blank(want)));
    (done.collect(), errors)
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
                    let is_plain =
                        !given.is_empty() && !built.made.by_build && !given.iter().any(long);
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
        code: "E095",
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
fn used_by(sources: &[Source], home: usize) -> Vec<usize> {
    let mut files = vec![home];
    let mut at = 0;
    while at < files.len() {
        for item in crate::read(sources[files[at]].text).file.items {
            if let crate::tree::ItemKind::Use(name) = item.kind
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
fn header(app: &App, want: &Want, shapes: &mut Shapes) -> String {
    let decl = &app.decls[want.of];
    let DeclKind::Fn(function) = &decl.kind else {
        unreachable!("only functions are made");
    };
    let mut private = false;
    let mut inputs = vec![];
    for input in function.inputs.iter() {
        let ty = input.ty.fill(want.of, &want.types);
        let mut inside = shapes.inside(&ty).into_iter();
        private |= inside.any(|ty| matches!(ty, Type::Private(_)));
        inputs.push(format!("{}: {}", input.name, shapes.name(&ty)));
    }
    let hide = |ty: Type| if private { Type::private(ty) } else { ty };
    let result = match function.result.fill(want.of, &want.types) {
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
