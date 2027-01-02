//! Works out names and types for a whole app, and then what may pause and change state.
//!
//! First every declaration gets a number, then its inputs and fields get their types, and then the bodies are checked. What
//! comes out is the tree in [`crate::typed`]. After a mistake the type is [`Type::Wrong`], which fits everywhere, so nothing
//! that follows from it is reported too.

mod answers;
mod calls;
mod copies;
mod does;
mod kept;
mod looks;
pub(crate) mod marks;
mod names;
mod old;
mod open;
mod outlives;
mod part_looks;
mod renamed;
mod signs;
mod statements;
mod texts;
mod types;
mod values;
pub(crate) mod walk;

pub(crate) use names::Found as Meaning;
pub(crate) use statements::PART;

use crate::Read;
use crate::error::{Edit, Error, Note, Span};
use crate::memo::{next_round, read_once};
use crate::tree;
use crate::typed::*;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

/// One file of an app, or a plugin.
#[derive(Clone, Copy, Hash)]
pub struct Source<'a> {
    /// What `use` calls it: the name of the file without `.drip`.
    pub name: &'a str,
    pub text: &'a str,
    pub plugin: bool,
}

/// `trial.Mark`, and the number of its file. The name before the dot is made up when the file's own can't stand in code.
#[derive(Clone, PartialEq, Hash)]
pub(crate) struct Seen {
    pub module: String,
    pub name: String,
    pub file: usize,
}

/// A file that the compiler wrote itself, with what was made.
#[derive(Hash)]
pub struct Written {
    /// Such as `json.decode<trial.Mark>`. It stands for the path of a file.
    pub name: String,
    pub text: String,
    /// The file whose names it sees.
    pub(crate) home: Option<usize>,
    /// The types that it sees besides.
    pub(crate) sees: Vec<Seen>,
    /// The function in `home` that this is, for one of the types that it was asked for.
    pub(crate) of: String,
    /// It has names of its own for the files that asked for them, each with what it's called there: the `outing` of
    /// `use form.of(Outing) as outing`. Nothing for a function.
    pub used_as: Vec<(usize, String)>,
}

/// `use form.of(Outing) as outing`, with what stands in it.
pub(crate) struct Ask {
    pub file: usize,
    /// All of it after `use`.
    pub span: Span,
    pub name: String,
    /// Nothing after a mistake.
    pub maker: Option<Id>,
    pub of: Vec<Of>,
}

/// What something is made from.
#[derive(Clone, PartialEq)]
pub(crate) enum Of {
    Type(Type),
    Screen(Id),
}

/// The names that a file gets from `use form.of(Outing) as outing`.
pub(crate) struct Names<'a> {
    pub tree: &'a tree::UseMade,
    /// The file of the function that writes them.
    pub from: Option<usize>,
    /// The file with the names, once it's written.
    pub made: usize,
}

/// Stands for a file that isn't written yet. Everything in it is [`Type::Wrong`], without a message.
pub(crate) const NOT_MADE: usize = usize::MAX;

pub struct Checked {
    /// In the order of the files and their lines. Some may be warnings.
    pub errors: Vec<Error>,
    /// Nothing when there is an error.
    pub app: Option<App>,
    /// What was made for this app. Its places come after those of the sources.
    pub made: Vec<Written>,
    /// The names that are still missing, and the app with [`Type::Wrong`] in their place.
    pub(crate) open: Option<(App, Vec<Ask>)>,
}

/// The language's own file.
pub(crate) const LANGUAGE: &str = include_str!("../language.drip");

/// Where a declaration is in the tree as it was read.
#[derive(Clone, Copy)]
pub(crate) enum Node<'a> {
    Let(&'a tree::Let),
    State(&'a tree::State),
    Source(&'a tree::Source),
    Scope(&'a tree::Scope),
    Fn(&'a tree::Fn),
    Record(&'a tree::Type),
    New(&'a tree::Type),
    Enum(&'a tree::Enum),
    Effect(&'a tree::Effect),
    Screen(&'a tree::Screen),
    View(&'a tree::View),
    /// How the theme builds a view
    Built(&'a tree::View, Id),
    Behavior(&'a tree::Behavior),
    Look(&'a tree::Look),
    Theme(&'a tree::Theme),
    On(&'a tree::On),
    Test(&'a tree::Test),
    Always(&'a tree::Test),
    Word(&'a tree::Word),
    Needs(&'a tree::Expr),
    Answer(&'a tree::Path, Option<&'a tree::Path>, &'a [tree::Fn]),
    /// `test answer Jobs { .. }`
    StandIn(&'a tree::Path, &'a [tree::Fn]),
    /// What makes the value of this `saved` from one of another type.
    Turn(&'a tree::Turn, Id),
}

/// The declarations of the language that the compiler has to know about.
#[derive(Default)]
pub(crate) struct Known {
    pub error: Id,
    pub source: Id,
    pub event: Id,
    pub screen: Id,
    pub color: Id,
    pub rgb: Id,
    pub with_alpha: Id,
    pub brush: Id,
    pub effect_shader: Id,
    pub moving: Id,
    pub space: Id,
    pub corner: Id,
    pub font: Id,
    pub theme: Id,
    pub look: Id,
    pub whens: Id,
    pub transition: Id,
    pub spring: Id,
    pub change: Id,
    /// The function, not the type of what `on` waits for
    pub own_event: Id,
    pub earlier: Id,
    pub wait: Id,
    pub wait_until: Id,
    pub always: Id,
    pub older: Id,
    pub connected: Id,
    pub connection: Id,
    pub list_view: Id,
    pub phone: Id,
    pub drag: Id,
    pub rest: Id,
    pub text: Id,
    pub text_view: Id,
    pub num: Id,
    pub list: Id,
    pub map: Id,
    pub tr: Id,
    pub use_language: Id,
    pub shape: Id,
    pub use_: Id,
    pub use_warning: Id,
    pub sim: Id,
    pub fill_language: Id,
    pub still: Id,
    pub capture: Id,
    pub path_step: Id,
    pub svg_path: Id,
}

/// What is known inside the body that is being checked.
#[derive(Default)]
pub(crate) struct Ctx {
    pub file: usize,
    pub owner: Option<Id>,
    pub locals: Vec<Local>,
    pub visible: Vec<LocalId>,
    /// Locals of the type `T?` that are known to be there.
    pub there: Vec<LocalId>,
    /// What each `?.` around this place looks into, and the closest one last.
    pub looked_into: Vec<LocalId>,
    pub depth: usize,
    /// What `return` takes. Nothing outside of a function.
    pub result: Option<Type>,
    pub loops: usize,
    /// Right inside a view, where parts are drawn.
    pub drawing: bool,
    pub scope: Option<Id>,
    pub test: bool,
    pub always: bool,
    /// Inside a block that runs later, when something happens.
    pub event: bool,
    pub on_change: bool,
    /// Inside the block of `Account.open`, where sources can be filled in.
    pub filling: bool,
    /// Right in `answer(..)` or `calls(..)`, where a function is only named.
    pub asked: bool,
    /// Inside the target of `on x.changed`, where a scoped source may be named as `Scope.source`.
    pub listening: bool,
    /// The whole right side of the source that this is in.
    pub fetch: Option<Span>,
    /// The `err` of the `else err { }` that this is in.
    pub caught: Option<LocalId>,
    /// Directly inside the items of a list, map or call (where a comma separates items).
    pub in_list: bool,
}

pub(crate) struct Checker<'a> {
    pub settings: drip_code::settings::Settings,
    /// `saved source in .device` (or `.cache`) in `app.drip`: default for all `saved source` in app files.
    pub source_place: Option<(drip_code::Place, usize, Span)>,
    /// `saved source in .device` (or `.cache`) inside a `scope`.
    pub scope_source_places: HashMap<Id, (drip_code::Place, Span)>,
    pub env_names: HashMap<String, usize>,
    pub plugin_settings: Vec<crate::settings::PluginSetting>,
    pub set_at: HashMap<String, (usize, Span)>,
    pub trees: &'a [Rc<Read>],
    /// The files right before the one of the language, which the compiler wrote.
    pub written: &'a [Written],
    pub files: Vec<File>,
    pub texts: Vec<&'a str>,
    /// The file of the language. It's the last one.
    pub language: usize,
    pub decls: Vec<Decl>,
    pub nodes: Vec<Node<'a>>,
    /// The names at the top of each file.
    pub own: Vec<HashMap<&'a str, Id>>,
    /// The scopes of each file.
    pub scopes: Vec<Vec<Id>>,
    /// What the compiler wrote for a type. These names have a space in them, so nobody else can call it. They are here as
    /// [`made_name`] too.
    pub hidden: HashMap<(usize, String), Id>,
    /// The names inside scopes.
    pub members: HashMap<Id, Vec<Id>>,
    /// The functions of the language that are called with a dot.
    pub methods: HashMap<&'a str, Vec<Id>>,
    pub uses: Vec<Vec<usize>>,
    pub names: Vec<Vec<Names<'a>>>,
    pub asks: Vec<Ask>,
    pub generics: HashMap<Id, Rc<[Generic]>>,
    /// What a `new` type is made from.
    pub inside: HashMap<Id, Type>,
    pub rules: HashMap<Id, Rc<Rules>>,
    /// The functions that give the defaults of a type's fields.
    pub given: HashMap<Id, Rc<[(usize, Id)]>>,
    /// The types of `let`, `state` and the like, once they are known.
    pub value_types: HashMap<Id, Type>,
    /// The inputs of sources inside views.
    pub local_inputs: HashMap<(Option<Id>, LocalId), Rc<[Input]>>,
    pub busy: HashSet<Id>,
    /// How many values are being worked out inside each other.
    pub deep: usize,
    pub done: HashSet<Id>,
    pub known: Known,
    pub opens: Vec<Option<Type>>,
    pub ctx: Ctx,
    pub errors: Vec<Error>,
    /// Where a `has` asks for a view: the file, the place and the view.
    pub views_asked: Vec<(usize, Span, Id)>,
    /// A theme, a view, and the one that the theme builds instead of it
    pub built: Vec<(Id, Id, Id)>,
    /// Names that were already reported, for each file.
    pub missing: HashSet<(usize, String)>,
    pub looks: Vec<looks::NamedLook>,
    pub used_looks: HashSet<(Id, String)>,
    /// Where a view's own part name took precedence over a look on the inner part.
    pub shadowed_looks: HashMap<(Id, String), Id>,
    /// Effects with inputs that a file `needs`.
    pub needed: HashSet<(usize, Id)>,
    /// The types that are `new` for something private, so all of their values are.
    pub private_new: HashSet<Id>,
    /// What is `checked by` a function, with its name.
    pub checked: Vec<(Id, &'a tree::Name)>,
    /// See [`App::checked_by`].
    pub checked_by: HashMap<Id, Id>,
    /// Functions that a test answers: they have to be able to pause.
    pub answered: Vec<(Id, usize, Span)>,
    /// Views in the rows of a list, with their filled-in types when generic.
    pub rows: Vec<(Id, Vec<Type>, usize, Span)>,
    pub local_saved: kept::AllSaved,
    /// What tells each view with a `saved` apart, by view and concrete type arguments.
    pub view_keys: HashMap<(Id, Vec<Type>), Vec<KeyPart>>,
    /// For each `saved .. for` in a view: the saved key type and optional record key field.
    pub view_restarts: kept::ViewRestarts,
    /// Generic views that keep a `saved` value, or call one with a type parameter of theirs.
    pub view_exact: HashSet<Id>,
    pub words: Vec<Words>,
    pub words_at: HashSet<(usize, Span)>,
    pub words_key: HashMap<(String, String), usize>,
    pub picks: Vec<(usize, Span, String)>,
    pub fills: bool,
    pub stills: bool,
    /// See [`App::plain`].
    pub plain: HashSet<(usize, Span)>,
    pub acts: does::Acts,
    pub shader_uses: Vec<(Id, usize, Span)>,
    pub shaders: HashMap<Id, String>,
    pub probe: Option<crate::at::Probe>,
    /// What each name in the source means, when somebody asks for that.
    pub marks: Option<marks::Marks<'a>>,
}

/// Checks a whole app. A file that isn't among them can't be used. Functions that are made from a type stay without a body, so they
/// can't run. For that there is [`crate::check_and_make`].
pub fn check(sources: &[Source]) -> Checked {
    let mut checked = check_with(sources, &[]);
    for ask in checked.open.take().map_or(vec![], |it| it.1) {
        checked.errors.push(Error {
            code: "E058".into(),
            file: ask.file,
            span: ask.span,
            message: format!("Nothing made `{}` here", ask.name),
            ..Error::default()
        });
    }
    checked
}

/// The same, with what the compiler wrote.
pub(crate) fn check_with(sources: &[Source], written: &[Written]) -> Checked {
    let (trees, mut errors) = read_with(sources, written);
    let broken: HashSet<usize> = errors
        .iter()
        .filter(|error| !error.warning && error.code == "E001")
        .map(|error| error.file)
        .collect();
    let mut checker = Checker::new(sources, written, &trees);
    checker.run();
    // What uses a file with a mistake in how it's written can look wrong only because of that.
    let mut hidden = broken;
    loop {
        let more: Vec<usize> = (0..sources.len())
            .filter(|file| {
                !hidden.contains(file) && checker.needs_files(*file).any(|f| hidden.contains(&f))
            })
            .collect();
        if more.is_empty() {
            break;
        }
        hidden.extend(more);
    }
    let found = std::mem::take(&mut checker.errors);
    // Nobody can do something about a warning in what was made.
    let made = |error: &Error| (sources.len()..checker.language).contains(&error.file);
    errors.extend(
        found
            .into_iter()
            .filter(|error| !hidden.contains(&error.file) && !(error.warning && made(error))),
    );
    errors.sort_by_key(|error| (error.file, error.span.start, error.span.end));
    errors.dedup_by(|a, b| {
        a.file == b.file && a.span == b.span && a.code == b.code && a.message == b.message
    });
    let mut good = errors.iter().all(|error| error.warning);
    let asks = checker.missing_names();
    let language = checker.language;
    let local_saved = std::mem::take(&mut checker.local_saved);
    let view_keys = std::mem::take(&mut checker.view_keys);
    let view_restarts = std::mem::take(&mut checker.view_restarts);
    let view_exact = std::mem::take(&mut checker.view_exact);
    let views_asked = std::mem::take(&mut checker.views_asked);
    let mut app = checker.into_app();
    good &= errors.iter().all(|e| e.warning);
    if !asks.is_empty() {
        return Checked {
            errors,
            app: None,
            made: vec![],
            open: Some((app, asks)),
        };
    }
    if good {
        app.exact.extend(view_exact);
        kept::add_places(&mut app, language, local_saved, view_keys, view_restarts);
        let native = crate::native::mistakes(&app, &views_asked);
        good = native.is_empty();
        errors.extend(native);
    }
    Checked {
        errors,
        app: good.then_some(app),
        made: vec![],
        open: None,
    }
}

/// Checks only newly written `made by` bodies (plus record/screen defaults and non-language generic functions) so intermediate
/// `made by` rounds don't re-check every file of the app. Returns `None` when any new written file has an error, so the caller
/// runs a full check.
pub(crate) fn check_made(
    sources: &[Source],
    written: &[Written],
    from_written: usize,
) -> Option<App> {
    let (trees, errors) = read_with(sources, written);
    let new_start = sources.len() + from_written;
    if errors.iter().any(|e| !e.warning && e.file >= new_start) {
        return None;
    }
    let mut checker = Checker::new(sources, written, &trees);
    checker.declare();
    checker.signatures();
    checker.what_to_make();
    for id in 0..checker.decls.len() {
        if matches!(
            checker.nodes[id],
            Node::Let(_) | Node::State(_) | Node::Source(_) | Node::Word(_)
        ) {
            checker.value_type(id);
        }
    }
    let language = checker.language;
    for id in 0..checker.decls.len() {
        let file = checker.decls[id].file;
        let in_new = (new_start..language).contains(&file);
        match checker.nodes[id] {
            _ if in_new => checker.body(id),
            Node::Record(_) => checker.body(id),
            Node::Screen(it) => checker.screen_defaults(id, it),
            Node::Fn(it) if !it.generics.is_empty() && file != language => checker.body(id),
            _ => {}
        }
    }
    if checker
        .errors
        .iter()
        .any(|e| !e.warning && (new_start..language).contains(&e.file))
    {
        return None;
    }
    Some(checker.into_app())
}

/// Fast check for compiler-generated helper files (`made by` and `checked by`), skipping UI views in `language.drip`
/// and whole-app post-passes. Falls back to [`check_with`] if any error is found so error output is identical.
pub(crate) fn check_helper(sources: &[Source], written: &[Written]) -> Checked {
    let (trees, errors) = read_with(sources, written);
    if errors.iter().any(|e| !e.warning) {
        return check_with(sources, written);
    }
    let mut checker = Checker::new(sources, written, &trees);
    checker.declare();
    checker.signatures();
    checker.what_to_make();
    checker.find_looks();
    for id in 0..checker.decls.len() {
        if matches!(
            checker.nodes[id],
            Node::Let(_) | Node::State(_) | Node::Source(_) | Node::Word(_)
        ) {
            checker.value_type(id);
        }
    }
    let language = checker.language;
    for id in 0..checker.decls.len() {
        if checker.decls[id].file == language
            && matches!(
                checker.nodes[id],
                Node::View(_)
                    | Node::Screen(_)
                    | Node::Behavior(_)
                    | Node::Theme(_)
                    | Node::Look(_)
            )
        {
            continue;
        }
        checker.body(id);
    }
    // Whether each function may pause or change something decides how it's called, and a plugin can break its rules before the app was
    // checked as a whole.
    checker.what_it_does();
    if checker.errors.iter().any(|e| !e.warning) || !checker.missing_names().is_empty() {
        return check_with(sources, written);
    }
    Checked {
        errors: vec![],
        app: Some(checker.into_app()),
        made: vec![],
        open: None,
    }
}

/// What still has to be made for a `use form.of(Outing) as outing`, and an app that has only what this follows from: the types of
/// declarations and the first values of fields. That takes a small part of a whole check.
pub(crate) fn names_to_make(sources: &[Source], written: &[Written]) -> Option<(App, Vec<Ask>)> {
    let (trees, _) = read_with(sources, written);
    let mut items = trees.iter().flat_map(|it| &it.file.items);
    if !items.any(|it| matches!(it.kind, tree::ItemKind::UseMade(_))) {
        return None;
    }
    let mut checker = Checker::new(sources, written, &trees);
    checker.declare();
    checker.signatures();
    checker.what_to_make();
    for id in 0..checker.decls.len() {
        match checker.nodes[id] {
            Node::Record(_) => checker.body(id),
            Node::Screen(it) => checker.screen_defaults(id, it),
            _ => {}
        }
    }
    let asks = checker.missing_names();
    (!asks.is_empty()).then(|| (checker.into_app(), asks))
}

pub(crate) fn checker_for<'a>(sources: &[Source<'a>], trees: &'a [Rc<Read>]) -> Checker<'a> {
    Checker::new(sources, &[], trees)
}

/// What is wrong with the language's own file, as text. There should be nothing.
#[cfg(test)]
pub(crate) fn check_language() -> String {
    let (trees, _) = read_all(&[]);
    let read: String = crate::read_language(LANGUAGE)
        .errors
        .iter()
        .map(|error| error.show("language", LANGUAGE) + "\n")
        .collect();
    let mut checker = Checker::new(&[], &[], &trees);
    checker.run();
    let files = [("language", LANGUAGE)];
    read + &checker
        .errors
        .iter()
        .map(|error| error.show_in(&files) + "\n")
        .collect::<String>()
}

pub(crate) fn read_all(sources: &[Source]) -> (Vec<Rc<Read>>, Vec<Error>) {
    read_with(sources, &[])
}

pub(crate) fn read_with(sources: &[Source], written: &[Written]) -> (Vec<Rc<Read>>, Vec<Error>) {
    next_round();
    let (mut trees, mut errors) = (vec![], vec![]);
    let texts = sources.iter().map(|it| it.text);
    let texts = texts.chain(written.iter().map(|it| &*it.text));
    for (at, text) in texts.enumerate() {
        let read = read_once(text);
        errors.extend(read.errors.iter().cloned().map(|mut error| {
            error.file = at;
            error.edits.iter_mut().for_each(|edit| edit.file = at);
            error
        }));
        trees.push(read);
    }
    crate::environment::bind(sources, &mut trees, &mut errors);
    trees.push(crate::memo::read_language_once(LANGUAGE));
    (trees, errors)
}

impl<'a> Checker<'a> {
    pub fn new(sources: &[Source<'a>], written: &'a [Written], trees: &'a [Rc<Read>]) -> Self {
        let mut files: Vec<File> = sources
            .iter()
            .enumerate()
            .map(|(home, source)| File {
                home,
                name: source.name.to_string(),
                from: if source.plugin {
                    From::Plugin
                } else {
                    From::App
                },
            })
            .collect();
        for it in written {
            files.push(File {
                home: it.home.unwrap_or(files.len()),
                name: it.name.clone(),
                from: From::Plugin,
            });
        }
        files.push(File {
            home: files.len(),
            name: "language".into(),
            from: From::Language,
        });
        let mut texts: Vec<&str> = sources.iter().map(|source| source.text).collect();
        texts.extend(written.iter().map(|it| &*it.text));
        texts.push(LANGUAGE);
        // These are large, and to move them each time the list grows takes a while. Scopes hold more than one.
        let some = trees.iter().map(|it| it.file.items.len()).sum::<usize>() * 5 / 4;
        let mut settings = Default::default();
        let mut set_at = HashMap::new();
        let mut limits_errors = vec![];
        crate::settings::limits(
            sources,
            trees,
            &mut settings,
            &mut set_at,
            &mut limits_errors,
        );
        let plugin_settings =
            crate::settings::plugins(sources, trees, settings, &mut limits_errors);
        let env_names = trees
            .iter()
            .enumerate()
            .flat_map(|(file, t)| {
                t.file
                    .items
                    .iter()
                    .filter_map(move |item| match &item.kind {
                        tree::ItemKind::Env { binding, .. } => {
                            Some((binding.names[0].text.clone(), file))
                        }
                        _ => None,
                    })
            })
            .collect();
        Checker {
            env_names,
            plugin_settings,
            settings,
            source_place: None,
            scope_source_places: HashMap::new(),
            set_at,
            trees,
            written,
            language: files.len() - 1,
            own: files.iter().map(|_| HashMap::new()).collect(),
            uses: files.iter().map(|_| vec![]).collect(),
            names: files.iter().map(|_| vec![]).collect(),
            scopes: files.iter().map(|_| vec![]).collect(),
            asks: vec![],
            files,
            texts,
            decls: Vec::with_capacity(some),
            nodes: Vec::with_capacity(some),
            hidden: HashMap::new(),
            members: HashMap::new(),
            methods: HashMap::new(),
            generics: HashMap::new(),
            inside: HashMap::new(),
            rules: HashMap::new(),
            given: HashMap::new(),
            value_types: HashMap::new(),
            local_inputs: HashMap::new(),
            busy: HashSet::new(),
            deep: 0,
            done: HashSet::new(),
            known: Known::default(),
            opens: vec![],
            ctx: Ctx::default(),
            errors: limits_errors,
            views_asked: vec![],
            built: vec![],
            missing: HashSet::new(),
            looks: vec![],
            used_looks: HashSet::new(),
            shadowed_looks: HashMap::new(),
            needed: HashSet::new(),
            private_new: HashSet::new(),
            answered: vec![],
            rows: vec![],
            local_saved: Default::default(),
            view_keys: HashMap::new(),
            view_restarts: HashMap::new(),
            view_exact: HashSet::new(),
            words: vec![],
            words_at: HashSet::new(),
            words_key: HashMap::new(),
            picks: vec![],
            checked: vec![],
            checked_by: HashMap::new(),
            plain: HashSet::new(),
            fills: false,
            stills: false,
            acts: does::Acts::default(),
            shader_uses: vec![],
            shaders: HashMap::new(),
            probe: None,
            marks: None,
        }
    }

    pub fn run(&mut self) {
        self.names();
        // Values first, so that their types are known in every body. This also finds those that need themselves.
        for id in 0..self.decls.len() {
            if matches!(
                self.nodes[id],
                Node::Let(_) | Node::State(_) | Node::Source(_) | Node::Word(_)
            ) {
                self.value_type(id);
            }
        }
        for id in 0..self.decls.len() {
            self.body(id);
        }
        self.saved_in_views();
        self.who_answers();
        self.unused_looks();
        self.hard_to_read();
        self.ignored_looks();
        self.what_it_does();
        self.check_shaders();
        self.answer_circles();
        self.old_values();
        self.copies_in_loops();
        self.view_closures_in_state();
        self.messages();
        self.what_is_open();
    }

    fn names(&mut self) {
        self.declare();
        self.signatures();
        self.what_to_make();
        self.who_checks();
        self.old_names();
        self.find_looks();
        self.note_needs();
    }

    /// As much of [`Self::run`] as a question about a place in these files needs. What is wrong isn't all found.
    pub fn run_in(&mut self, files: &[usize]) {
        self.names();
        for id in 0..self.decls.len() {
            let file = self.decls[id].file;
            let seen = files
                .iter()
                .any(|&it| it == file || self.uses[it].contains(&file));
            if seen
                && matches!(
                    self.nodes[id],
                    Node::Let(_) | Node::State(_) | Node::Source(_) | Node::Word(_)
                )
            {
                self.value_type(id);
            }
        }
        for id in 0..self.decls.len() {
            if files.contains(&self.decls[id].file) {
                self.body(id);
            }
        }
        self.who_answers();
    }

    fn missing_names(&mut self) -> Vec<Ask> {
        let mut asks = std::mem::take(&mut self.asks);
        asks.retain(|it| {
            let mut names = self.names[it.file].iter();
            names.any(|names| names.tree.name.text == it.name && names.made == NOT_MADE)
        });
        asks
    }

    fn into_app(mut self) -> App {
        // The translators get them in this order, with those of the language at the end.
        self.words.sort_by_key(|it| (it.file, it.span.start));
        App {
            exports: vec![],
            plugin_settings: self.plugin_settings,
            settings: self.settings,
            set_at: self.set_at,
            files: self.files,
            decls: self.decls,
            words: self.words,
            picks: self.picks,
            checked_by: self.checked_by,
            fills: self.fills,
            stills: self.stills,
            plain: self.plain,
            asks_user: Default::default(),
            looked_into: false,
            sim: false,
            languages: vec![],
            made: HashMap::new(),
            exact: HashSet::new(),
            lets: HashMap::new(),
            in_views: HashMap::new(),
            shaders: self.shaders,
            known: Default::default(),
        }
    }

    fn check_shaders(&mut self) {
        if self.shader_uses.is_empty() {
            return;
        }
        let (shaders, errors) = crate::shader::compile_all(
            &self.decls,
            self.language,
            self.known.color,
            self.known.rgb,
            &self.shader_uses,
        );
        self.shaders = shaders;
        self.errors.extend(errors);
    }

    // Errors.

    /// An error in the file that is being checked.
    pub fn error(
        &mut self,
        code: &'static str,
        span: Span,
        message: impl Into<String>,
        fix: impl Into<String>,
    ) -> &mut Error {
        self.error_in(self.ctx.file, code, span, message, fix)
    }

    pub fn error_in(
        &mut self,
        file: usize,
        code: &'static str,
        span: Span,
        message: impl Into<String>,
        fix: impl Into<String>,
    ) -> &mut Error {
        let fix = fix.into();
        self.errors.push(Error {
            code: code.into(),
            warning: code.starts_with('W'),
            file,
            span,
            message: message.into(),
            fix: (!fix.is_empty()).then_some(fix),
            edits: vec![],
            notes: vec![],
        });
        self.errors.last_mut().expect("it was just added")
    }

    /// The source of a place in the file that is being checked.
    pub fn source(&self, span: Span) -> &'a str {
        &self.texts[self.ctx.file][span.start..span.end]
    }
}

impl Error {
    /// Adds the exact change, for errors with one right answer.
    pub(crate) fn edit(&mut self, span: Span, text: impl Into<String>) -> &mut Self {
        self.edits.push(Edit {
            file: self.file,
            span,
            text: text.into(),
        });
        self
    }

    pub(crate) fn note(
        &mut self,
        file: usize,
        span: Span,
        message: impl Into<String>,
    ) -> &mut Self {
        self.notes.push(Note {
            file,
            span,
            message: message.into(),
        });
        self
    }
}

/// All declarations, each one after those that it needs. In a circle, the one that closes it comes first.
pub(crate) fn needed_first(count: usize, needs: impl Fn(Id) -> Vec<Id>) -> Vec<Id> {
    let (mut seen, mut order) = (HashSet::new(), vec![]);
    for first in 0..count {
        if !seen.insert(first) {
            continue;
        }
        // A list of its own, because a chain can be longer than the stack is deep.
        let mut open = vec![(first, needs(first))];
        while let Some((id, left)) = open.last_mut() {
            match left.pop() {
                Some(next) if seen.insert(next) => open.push((next, needs(next))),
                Some(_) => {}
                None => {
                    order.push(*id);
                    open.pop();
                }
            }
        }
    }
    order
}

/// `a`, `a and b` or `a, b and c`, each between backticks.
pub(crate) fn all_of(names: &[String]) -> String {
    let names: Vec<_> = names.iter().map(|name| format!("`{name}`")).collect();
    match names.as_slice() {
        [] => String::new(),
        [one] => one.clone(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

/// `1 input`, `2 inputs`
pub(crate) fn count(number: usize, what: &str) -> String {
    match number {
        0 => format!("no {what}s"),
        1 => format!("1 {what}"),
        _ => format!("{number} {what}s"),
    }
}

/// The one name that is most like this one, when one is close enough.
pub fn closest<'n>(name: &str, names: impl IntoIterator<Item = &'n str>) -> Option<&'n str> {
    let mut best: Option<(usize, &str)> = None;
    let mut twice = false;
    for other in names {
        let distance = distance(&name.to_lowercase(), &other.to_lowercase());
        // Short names are close to each other without meaning the same.
        if distance > 2 || distance * 3 > name.len().max(other.len()) {
            continue;
        }
        match best {
            Some((least, first)) if least == distance => twice |= first != other,
            Some((least, _)) if least < distance => {}
            _ => {
                best = Some((distance, other));
                twice = false;
            }
        }
    }
    best.filter(|_| !twice).map(|(_, name)| name)
}

/// How many letters to change, add, take out or swap with the next one.
fn distance(a: &str, b: &str) -> usize {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let mut rows = vec![(0..=b.len()).collect::<Vec<usize>>()];
    for i in 1..=a.len() {
        let mut row = vec![i];
        for j in 1..=b.len() {
            let same = rows[i - 1][j - 1] + usize::from(a[i - 1] != b[j - 1]);
            let mut least = same.min(rows[i - 1][j] + 1).min(row[j - 1] + 1);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                least = least.min(rows[i - 2][j - 2] + 1);
            }
            row.push(least);
        }
        rows.push(row);
    }
    rows[a.len()][b.len()]
}
