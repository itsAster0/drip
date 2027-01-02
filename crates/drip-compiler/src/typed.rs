//! The tree with types, which step 5 of the plan turns into an IR.
//!
//! # What the next step may rely on
//!
//! [`crate::check`] gives this tree only when there are no errors. Then:
//!
//! - **Types.** Every expression has the type of the slots it leaves behind. There is no [`Type::Wrong`], no
//!   [`Type::Open`] and no [`ExprKind::Wrong`]. [`Type::Generic`] stands only inside the declaration that has that `T`, and
//!   each call says what its `T`s are.
//! - **Conversions are written out.** Where a value has another type than what takes it, there is a
//!   [`ExprKind::ToNum`], [`ExprKind::Some`] or [`ExprKind::Open`]. Constants are converted already. `private` changes nothing
//!   while running, so it has no step of its own, and neither has [`Type::Never`], which is never reached.
//! - **Names.** Each is a [`Local`] of its [`Body`] or a [`Decl`]. A small function shares the locals of the body around it,
//!   and `depth` tells which of them it takes from outside. No two that are visible together have the same name.
//! - **Calls.** Inputs are in the order of the declaration. `None` is the default, which the declaration holds. `does` says
//!   whether a call can fail, pause or change state, with everything that its functions do counted in. A block that runs later,
//!   such as that of a `button`, isn't counted: it is an event of its own.
//! - **Failing.** A value with the type [`Type::OrError`] is only the result of a call. It goes to a handler, into a `return`, to
//!   `together` or to `answer`, or is the whole body of a function. A handler with a block always leaves.
//! - **Matches** cover every case or have an arm for the rest. Small functions that are kept in a record, a list or a state
//!   neither pause nor change state, and neither does anything that draws.
//! - **Bodies that are empty** in the file of the language are work for the engine. `find(key)` takes the key of a `T`, though it
//!   says `T` there.
//!
//! Worth knowing: a call of an input that is a function says nothing in `does`, because only its callers know. Each effect counts
//! as a pause, also the clock. [`Decl::scope`] is worked out for functions without `pub` that use the names of a scope.
//!
//! Not checked here: an `enum` that holds itself, whether a plugin
//! does each effect, and whether the scope of a screen is open where it's opened.

use crate::error::Span;
use crate::tree::{Binary, FnKind, Unary};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

/// Index in [`App::decls`].
pub type Id = usize;
/// Index in [`Body::locals`].
pub type LocalId = usize;

#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub enum Type {
    /// After an error. It fits everywhere, so that one mistake gives one error.
    Wrong,
    /// Of something that is never reached, such as after `fail`.
    Never,
    Nil,
    Int,
    Num,
    Bool,
    Text,
    Duration,
    Time,
    Date,
    /// What a view draws.
    View,
    List(Rc<Type>),
    Map(Rc<Type>, Rc<Type>),
    Maybe(Rc<Type>),
    /// The `enum` says which errors.
    OrError(Rc<Type>, Id),
    Private(Rc<Type>),
    Fn(Rc<[Type]>, Rc<Type>),
    /// A record, an `enum`, a `new` type, a handle or a scope that is open.
    Named(Id, Rc<[Type]>),
    /// The name of a look of this part, such as `.title`.
    Look(Id),
    /// The `T` of a declaration.
    Generic(Id, usize),
    /// Worked out while a call is checked.
    Open(usize),
}

pub struct App {
    /// Constants that a plugin explicitly publishes with each release.
    pub exports: Vec<drip_code::exports::Export>,
    pub settings: drip_code::settings::Settings,
    pub plugin_settings: Vec<crate::settings::PluginSetting>,
    pub set_at: HashMap<String, (usize, Span)>,
    pub files: Vec<File>,
    pub decls: Vec<Decl>,
    /// All that can be translated.
    pub words: Vec<Words>,
    /// Each literal language in a `Language.use("hi")` or a `Language.fill("hi", ..)`.
    pub(crate) picks: Vec<(usize, Span, String)>,
    /// Whether a file uses `Language.fill`. Without it, a `tr` knows only what the build gave it.
    pub(crate) fills: bool,
    /// Whether something draws a `still`. Then each part says when it shows something private.
    pub(crate) stills: bool,
    /// Values that aren't private, where one that is would do as well. Their type says private.
    pub(crate) plain: HashSet<(usize, Span)>,
    /// The functions of effects that need the user's yes, with what the phone calls that. The build fills it in.
    pub asks_user: std::collections::HashMap<(Id, usize), String>,
    /// For somebody who looks into the app, as `drip look` does: private texts are marked with [`crate::VEIL`] where they are drawn, and a
    /// test tells what each answer gave. The command says so before it builds.
    pub looked_into: bool,
    /// Only for `drip sim`: answered effects can fail before or after the test's answer runs, and test-level `check`s don't stop a perturbed run.
    pub sim: bool,
    /// Filled in by [`crate::translate`].
    pub(crate) languages: Vec<Language>,
    /// The function that was made for a function and its types. Filled in by [`crate::check_and_make`].
    pub(crate) made: HashMap<(Id, Vec<Type>), Id>,
    /// Validated AGSL source for each shader function referenced by `shader(...)`.
    pub shaders: HashMap<Id, String>,
    /// What looks at the uses of a declaration, for those that are `checked by` a function.
    pub(crate) checked_by: HashMap<Id, Id>,
    /// Functions for any type that call one that is made with a `T` of theirs. So it makes a difference for them whether that is a
    /// `duration` or an `int`.
    pub(crate) exact: HashSet<Id>,
    /// What the build found out about each `let` of a file. Filled in by [`crate::check_and_make`].
    pub(crate) lets: HashMap<Id, Worked>,
    /// Where each screen and view keeps what is `saved` in it. Views for any type have one entry per concrete set of types.
    pub(crate) in_views: HashMap<(Id, Rc<[Type]>), InView>,
    pub(crate) known: std::cell::OnceCell<crate::core_tree::Known>,
}

/// A `saved` in a view is one of the file, in a scope whose key is what tells this view apart.
pub(crate) struct InView {
    /// That scope. Many of its kind are open at once.
    pub place: Id,
    pub keys: Vec<KeyPart>,
    /// The declaration of each, by its name in the view.
    pub states: HashMap<LocalId, Id>,
    /// For a `saved .. for`: the saved key type and, when the `for` value is a record with a `key`, that field.
    pub restart: HashMap<LocalId, (Type, Option<usize>)>,
}

/// An input that tells a view apart, or the `key` of the record in it.
pub(crate) struct KeyPart {
    pub input: usize,
    pub field: Option<usize>,
    pub ty: Type,
}

/// A `let` of a file that the build has worked out.
#[derive(Default)]
pub(crate) struct Worked {
    /// Its slots, when each is one plain value. Then this stands where the `let` is used, and nothing is left of it.
    pub plain: Option<Vec<drip_code::border::Value>>,
    /// Another number when something in what it's made of is different.
    pub mark: u64,
}

/// A text that has translations: a `tr(..)`, or the message of an error.
pub struct Words {
    pub file: usize,
    /// The whole call, or the `enum`.
    pub span: Span,
    /// As it's written in the source.
    pub words: String,
    pub about: String,
    /// What stands between its braces, each once.
    pub(crate) values: Vec<String>,
    /// The value that picks one of the forms.
    pub(crate) count: Option<usize>,
    /// The original, with what `one:` says before it.
    pub(crate) own: Vec<Vec<Part>>,
    pub message: bool,
}

impl Words {
    pub(crate) fn key(&self) -> (String, String) {
        (self.words.clone(), self.about.clone())
    }
}

pub(crate) struct Language {
    /// Such as `hi` or `pt-BR`.
    pub name: String,
    /// The function that picks a form, or an empty text when there is only one.
    pub rule: &'static str,
    /// The names of its forms, in the order of what `rule` gives.
    pub forms: &'static [&'static str],
    /// By the text and what it's `about`: each form.
    pub texts: std::collections::HashMap<(String, String), Vec<Vec<Part>>>,
}

#[derive(Clone, PartialEq, Debug)]
pub(crate) enum Part {
    Text(String),
    /// One of the values of the text.
    Value(usize),
}

impl App {
    /// The path of a declaration, as it's in the module: `http.Page`.
    pub fn path(&self, id: Id) -> String {
        let decl = &self.decls[id];
        let file = &self.files[decl.file];
        match file.from {
            From::Language => decl.name.clone(),
            _ => format!("{}.{}", file.name, decl.name),
        }
    }

    /// The name as this file has to write it, except for an effect.
    pub fn path_in(&self, id: Id, file: usize) -> String {
        let decl = &self.decls[id];
        match decl.file == file {
            true => decl.name.clone(),
            false => self.path(id),
        }
    }

    /// Who does the work of an effect in this app, when somebody does.
    pub fn doer(&self, effect: Id) -> Option<Doer<'_>> {
        doer(&self.decls, effect)
    }

    /// The function that does this part of an effect in Drip.
    pub fn answer_of(&self, effect: Id, part: usize) -> Option<Id> {
        self.doer(effect)?.parts.get(part).copied().flatten()
    }

    /// Whether this file answers the effect in Drip, so its events come from there.
    pub fn sends(&self, effect: Id, file: usize) -> bool {
        self.doer(effect)
            .is_some_and(|it| it.file == file && !it.parts.is_empty())
    }

    /// The function that does it in a test that gives no answer itself.
    pub fn stand_in(&self, effect: Id, part: usize) -> Option<Id> {
        self.decls.iter().find_map(|decl| match &decl.kind {
            DeclKind::StandIn { effect: of, parts } if *of == effect => parts[part],
            _ => None,
        })
    }

    /// What the module calls a part of an effect, without the addresses that it may reach.
    pub fn effect_name(&self, effect: Id, part: usize) -> String {
        match &self.decls[effect].kind {
            DeclKind::Effect { calls, .. } => {
                format!("{}.{}", self.path(effect), calls[part].name)
            }
            _ => String::new(),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum From {
    App,
    Plugin,
    /// What the language brings.
    Language,
}

pub struct File {
    pub name: String,
    pub from: From,
    /// The file that says what this one needs. It's another one for what was made for a type: the plugin that made it.
    pub home: usize,
}

pub struct Decl {
    pub file: usize,
    pub name: String,
    /// Where the name is.
    pub span: Span,
    pub public: bool,
    pub doc: Option<String>,
    /// The scope that holds it, or the one it is `in`.
    pub scope: Option<Id>,
    /// It is written inside `scope`, so there is one for each time the scope is open.
    pub member: bool,
    /// Of something `saved`, or a scope: the names that the phone may still have it under, as [`App::path`] gives them.
    pub was: Vec<Old>,
    pub kind: DeclKind,
}

impl Decl {
    /// Each of the names from before, with this after it.
    pub fn names_before(&self, part: &str) -> Vec<String> {
        let all = self.was.iter();
        all.map(|old| format!("{}{part}", old.name)).collect()
    }
}

/// A name from before.
#[derive(Clone, PartialEq, Debug)]
pub struct Old {
    pub name: String,
    /// The function that makes the value of now when it had another type. Its only input is the old value.
    pub turn: Option<Id>,
}

pub enum DeclKind {
    Let(Value),
    State {
        /// Where, for a `saved`.
        saved: Option<drip_code::Place>,
        value: Value,
        /// Starts again when this changes.
        restart: Option<Body>,
    },
    Source {
        /// Where a `saved source` keeps its answers (`Place::Cache` or `Place::Device`), or `None` for an unsaved `source`.
        saved: Option<drip_code::Place>,
        inputs: Rc<[Input]>,
        /// What one good answer is.
        ty: Type,
        fetch: Body,
        fresh_for: Option<Body>,
        keep_for: Option<Body>,
    },
    Scope {
        inputs: Rc<[Input]>,
        within: Option<Id>,
    },
    Fn(Function),
    Screen(Function),
    View(Function),
    Behavior(Function),
    Record {
        generics: Rc<[Generic]>,
        fields: Rc<[Input]>,
        key: Option<usize>,
        /// A `value type`: `==` compares what is inside, and no field is ever set.
        is_value: bool,
        rules: Option<Rc<Rules>>,
        /// The functions that give the defaults, for what is made for the type.
        defaults: Rc<[(usize, Id)]>,
    },
    /// `= new text`
    New(Type),
    /// A type without fields: something the engine owns.
    Handle(Rc<[Generic]>),
    Enum {
        generics: Rc<[Generic]>,
        cases: Rc<[Case]>,
    },
    Effect {
        inputs: Rc<[Input]>,
        calls: Vec<EffectCall>,
    },
    Theme {
        from: Option<Id>,
        values: Vec<ThemeValue>,
        looks: Vec<Look>,
        /// A view, and the one that this theme builds instead of it
        views: Vec<(Id, Id)>,
    },
    Look(Look),
    On(On),
    Test(Body),
    /// `always "name" { check(..) }`: checked by `drip sim` after every drawn pause or event.
    Always(Body),
    /// `job Name(..) { }`: one call, worked out by the build.
    Word(Value),
    /// `needs Http("example.com")`
    Needs {
        effect: Id,
        inputs: Vec<Option<Body>>,
    },
    /// `answer Http with http_android`: the plugin's file. For `answer Http` in a plugin it's that file itself.
    Answer {
        effect: Id,
        with: usize,
        /// A function for each part of the effect, in its order. An event has none. Nothing here when native code does it.
        parts: Vec<Option<Id>>,
    },
    /// `answer Http with http_android` in an app that uses neither of them.
    Idle,
    /// `test answer Jobs { .. }`: what a test gets that says nothing itself, for each part of the effect. An event has none.
    StandIn {
        effect: Id,
        parts: Vec<Option<Id>>,
    },
}

/// A `let` or a `state` and its type.
pub struct Value {
    pub ty: Type,
    pub body: Body,
}

pub struct Generic {
    pub name: String,
    pub ability: Option<Ability>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Ability {
    Equal,
    Order,
    Key,
    Save,
    /// `int`, `num` and `duration`. Only the language's own file asks for it, for `sum` and `abs`.
    Number,
}

/// An input of a function or a field of a record.
pub struct Input {
    pub name: String,
    pub span: Span,
    pub ty: Type,
    /// `key` stands before it.
    pub key: bool,
    /// What stands after `as` at a field of a type.
    pub outside: Option<String>,
    pub has_default: bool,
    /// Filled in after all signatures are known.
    pub default: std::cell::OnceCell<Body>,
}

pub struct Case {
    pub name: String,
    /// Without a name of its own, a value has an empty one.
    pub values: Vec<(String, Type)>,
    pub message: Option<String>,
    /// What stands after `as`.
    pub outside: Option<String>,
}

pub struct EffectCall {
    pub name: String,
    pub span: Span,
    pub doc: Option<String>,
    pub kind: EffectKind,
}

pub enum EffectKind {
    Call {
        inputs: Rc<[Input]>,
        result: Type,
        /// It has no `->`, so nobody waits for it.
        told: bool,
    },
    Event(Type),
}

/// Who does the work of an effect.
#[derive(Clone, Copy)]
pub struct Doer<'t> {
    /// The plugin's file.
    pub file: usize,
    /// A function for each part of the effect, and none for an event. Nothing here when native code does it.
    pub parts: &'t [Option<Id>],
}

/// The plugin that the app picked, or the only one. One that comes with the effect counts when there is no other.
pub(crate) fn doer(decls: &[Decl], id: Id) -> Option<Doer<'_>> {
    // With the file that says so.
    let answers = || {
        decls.iter().filter_map(|decl| match &decl.kind {
            DeclKind::Answer {
                effect,
                with,
                parts,
            } if *effect == id => Some((decl.file, Doer { file: *with, parts })),
            _ => None,
        })
    };
    let picked = answers().find(|(file, it)| *file != it.file);
    let picked = picked.map(|(_, it)| it.file);
    let does = answers().filter(|(file, it)| *file == it.file);
    does.map(|(_, it)| it)
        .min_by_key(|it| (picked != Some(it.file), it.file == decls[id].file))
}

/// Whether a function of an effect takes a block: what it opens is there for that long, and then it's closed.
pub fn opens(inputs: &[Input]) -> bool {
    matches!(inputs.last(), Some(input) if matches!(input.ty, Type::Fn(..)))
}

/// Whether the first input of this function is something that another function of the same effect opened. An address was looked at then, so
/// this one needs none.
pub(crate) fn uses_opened(calls: &[EffectCall], inputs: &[Input]) -> bool {
    let Some(first) = inputs.first() else {
        return false;
    };
    calls.iter().any(|call| {
        let EffectKind::Call { inputs, .. } = &call.kind else {
            return false;
        };
        matches!(inputs.last().map(|it| &it.ty), Some(Type::Fn(takes, _)) if **takes == [first.ty.clone()])
    })
}

/// What a function of an effect asks for without its block, and whether that worked.
pub(crate) fn plain<'t>(inputs: &'t [Input], result: &Type) -> (&'t [Input], Type) {
    match (result, inputs) {
        (Type::OrError(_, kind), [rest @ .., _]) if opens(inputs) => {
            (rest, Type::OrError(Rc::new(Type::Nil), *kind))
        }
        _ => (inputs, result.clone()),
    }
}

pub struct Function {
    pub kind: FnKind,
    pub generics: Rc<[Generic]>,
    /// The function that writes the body for each type. There is no body then.
    pub maker: Option<Id>,
    pub inputs: Rc<[Input]>,
    /// [`Type::View`] for a view. What a screen answers with, for a screen.
    pub result: Type,
    /// The first locals are the inputs.
    pub body: Option<Body>,
    /// For a screen: `over dialog` (or `sheet`, `menu`, or a panel view of the app).
    pub over: Option<(Id, Span)>,
    /// For a screen: `needs Camera.scan`, checked per target during builds.
    pub needs: Option<(Id, Option<usize>, Span)>,
    /// What it does itself. What it does with the functions it gets is up to each call.
    pub does: Does,
}

impl Function {
    /// Whether the type of the result says what is private in it, for a function that is made: each `T` that it takes is in there too, and
    /// a field that is private is so on both sides. The code that was made is checked against that type.
    pub fn tells_private(&self) -> bool {
        let given = |it: &Type| self.result.any(&mut |ty| ty == it);
        let hides = |input: &Input| {
            input.ty.any(&mut |ty| match ty {
                Type::Private(_) => true,
                Type::Named(_, of) => of.is_empty(),
                Type::Generic(..) => !given(ty),
                _ => false,
            })
        };
        !self.inputs.iter().any(hides)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub struct Does {
    pub fails: bool,
    pub pauses: bool,
    pub changes: bool,
}

pub struct ThemeValue {
    /// `colors`, or `dark` for the ones that replace them.
    pub group: String,
    pub name: String,
    pub value: Body,
}

pub struct Look {
    /// Nothing for the `look` in a behaviour, or for `look screen`.
    pub part: Option<Id>,
    /// The `main` of `button.main`.
    pub name: Option<String>,
    /// True for `look screen { .. }`.
    pub screen: bool,
    pub entries: Vec<Entry>,
    pub(crate) core: std::cell::OnceCell<Vec<crate::core_tree::Entry>>,
}

pub enum Entry {
    /// Index of the field in the language's `Look`.
    Value(usize, Expr),
    /// `pressed { }`
    When(String, Vec<Entry>),
}

pub struct On {
    pub event: Event,
    /// The names of a block that gets a value are its first locals.
    pub body: Body,
    pub(crate) core: std::cell::OnceCell<crate::core_tree::On>,
}

pub enum Event {
    /// `on open`
    Open,
    /// `on back`
    Back,
    /// `on Push.opened`: an effect and one of its parts.
    Effect(Id, usize),
    /// `on courses.changed`, `on every(1s)` or `on drag.end`.
    Value(Expr),
}

/// What runs on its own: a function, a test, an event or a single value.
#[derive(Default)]
pub struct Body {
    pub locals: Vec<Local>,
    pub block: Block,
    /// Made of the others when somebody needs it.
    pub(crate) core: std::cell::OnceCell<crate::core_tree::Body>,
}

impl Body {
    /// Where each `earlier { }` that a test begins with is, and its block. `id` is that function.
    pub(crate) fn earlier(&self, id: Id) -> impl Iterator<Item = (Span, &Block)> {
        self.block.statements.iter().map_while(move |statement| {
            let StmtKind::Expr {
                value,
                handler: None,
            } = &statement.kind
            else {
                return None;
            };
            let ExprKind::Call(call) = &value.kind else {
                return None;
            };
            let Some(Some(run)) = call.inputs.first() else {
                return None;
            };
            match &run.kind {
                ExprKind::Small { body, .. } if matches!(call.to, Target::Decl(to) if to == id) => {
                    Some((value.span, body))
                }
                _ => None,
            }
        })
    }
}

#[derive(Clone)]
pub struct Local {
    pub name: String,
    pub span: Span,
    pub ty: Type,
    pub kind: LocalKind,
    /// How many small functions are around it.
    pub depth: usize,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum LocalKind {
    Let,
    Var,
    Input,
    /// `state` in a view, or `saved`.
    State,
    /// A `source` in a view. Its type is that of the source.
    Source,
}

#[derive(Default)]
pub struct Block {
    pub statements: Vec<Stmt>,
    /// What the block gives, in a function with one expression and in a branch of an `if` that gives a value.
    pub value: Option<Box<Expr>>,
    pub span: Span,
}

pub struct Stmt {
    pub kind: StmtKind,
    pub span: Span,
}

pub enum StmtKind {
    Let {
        local: LocalId,
        value: Expr,
        handler: Option<Handler>,
    },
    /// `let a, b = together(..)`. When the calls have different kinds of errors, each becomes a plain `Error` first.
    Together {
        locals: Vec<LocalId>,
        calls: Vec<Expr>,
        handler: Handler,
    },
    State {
        local: LocalId,
        /// Where, for a `saved`.
        saved: Option<drip_code::Place>,
        value: Expr,
        restart: Option<Expr>,
    },
    Source {
        local: LocalId,
        saved: bool,
        inputs: Vec<LocalId>,
        fetch: Expr,
        fresh_for: Option<Expr>,
        keep_for: Option<Expr>,
    },
    On {
        event: Event,
        names: Vec<LocalId>,
        body: Block,
    },
    Look(Look),
    Set {
        to: Expr,
        with: Option<Binary>,
        value: Expr,
        handler: Option<Handler>,
    },
    Return(Option<Expr>),
    Break,
    Continue,
    /// Over a list, with its items and places, or a map, with its keys and values.
    For {
        names: Vec<Option<LocalId>>,
        over: Expr,
        body: Block,
    },
    While {
        condition: Expr,
        body: Block,
    },
    Expr {
        value: Expr,
        handler: Option<Handler>,
    },
}

pub struct Handler {
    pub kind: HandlerKind,
    /// It handles a `T!`, and otherwise a `T?`.
    pub error: bool,
    pub span: Span,
}

pub enum HandlerKind {
    Fail(Pass),
    /// In a `single fn` it also hands the error on like this.
    Undo(Option<Pass>),
    Block {
        error: Option<LocalId>,
        body: Block,
    },
}

/// A text without anything that is only known later.
pub(crate) fn written(value: &Expr) -> Option<&str> {
    match &value.kind {
        ExprKind::Text(pieces) => match &**pieces {
            [] => Some(""),
            [Piece::Text(text)] => Some(text),
            _ => None,
        },
        _ => None,
    }
}

/// How an error of one kind becomes one of another.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Pass {
    Same,
    /// To a plain `Error`: the one inside it, or else `.Failed` with its message.
    Plain,
    /// Into this case, which holds an `Error`.
    Inside(usize),
}

pub struct Expr {
    pub kind: ExprKind,
    pub ty: Type,
    pub span: Span,
}

pub enum ExprKind {
    Wrong,
    Nil,
    Bool(bool),
    Int(i64),
    Num(f64),
    Duration(i64),
    Color(u32),
    Text(Vec<Piece>),
    Local(LocalId),
    /// A `let`, a `state`, a theme or what a word made. The scope is the one that is open, unless there is a value for it.
    Decl(Id, Option<Box<Expr>>),
    /// One source, for these inputs.
    Source {
        of: Id,
        scope: Option<Box<Expr>>,
        inputs: Vec<Option<Expr>>,
    },
    /// The same for a source in a view.
    LocalSource {
        of: LocalId,
        inputs: Vec<Option<Expr>>,
    },
    /// A function as a value.
    Fn(Target),
    /// A field, counted from 0. `value` of a source is one too.
    Field(Box<Expr>, usize),
    /// The `.raw` of a `new` type.
    Raw(Box<Expr>),
    /// The `.message` of an error.
    Message(Box<Expr>),
    /// `xs[3]` or `m["a"]`
    Index(Box<Expr>, Box<Expr>),
    Call(Call),
    /// The fields that are given, by their place.
    Record {
        of: Id,
        from: Option<Box<Expr>>,
        fields: Vec<(usize, Expr)>,
    },
    Case {
        case: usize,
        values: Vec<Expr>,
    },
    /// `CourseId("a")`
    New(Box<Expr>),
    List(Vec<Expr>),
    Map(Vec<(Expr, Expr)>),
    Unary(Unary, Box<Expr>),
    /// Both sides have one type, except for a `time` or a `duration` with a number.
    Binary(Binary, Box<Expr>, Box<Expr>),
    Small {
        inputs: Vec<Option<LocalId>>,
        body: Block,
    },
    If {
        branches: Vec<Branch>,
        otherwise: Option<Block>,
    },
    Match {
        value: Box<Expr>,
        arms: Vec<Arm>,
    },
    /// An effect and one of its parts, or a view that shows a native one.
    Has(Id, Option<usize>),
    /// A bundled font, picture or icon of the app.
    HasAsset(crate::tree::AssetKind, String),
    /// An engine capability (`canvas`, `labels`, `arranged`, `shader`, `hold`, `slip`, `look.<field>`, `Display.use`, `on.back`, `scroll.past`, `scroll.turned`, `scroll.show`, `scroll.clip_cross`, `scroll.inset`, `scroll.bars`).
    HasCap(String),
    Fail {
        /// An error, or a text that becomes `.Failed`.
        why: Box<Expr>,
        pass: Pass,
        message: Option<Box<Expr>>,
    },
    /// The name of a look of a part.
    Look(Id, String),
    /// The name of a value of the theme, in this group.
    ThemeValue(&'static str, String),
    /// `Account.current`
    Current(Id),
    /// An input of a scope, such as its `key`: of the one that is open, unless there is a value for it.
    ScopeInput(Id, usize, Option<Box<Expr>>),
    /// An `int` as a `num`, or an `int?` as a `num?`.
    ToNum(Box<Expr>),
    /// A `T` as a `T?`.
    Some(Box<Expr>),
    /// A `T?` as a `T`, after a test such as `x != nil` showed that it's there.
    Open(Box<Expr>),
    /// `shader(f, ..., else: .card)` compiled to AGSL and evaluated by the renderer.
    Shader(ShaderCall),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ShaderUniformKind {
    Num,
    Int,
    Bool,
    Color,
}

pub struct ShaderArg {
    /// Parameter index on [`ShaderCall::func`].
    pub input: usize,
    pub kind: ShaderUniformKind,
    /// `None` uses the parameter's default on the shader function.
    pub value: Option<Expr>,
}

pub struct ShaderCall {
    pub func: Id,
    pub args: Vec<ShaderArg>,
    pub fallback: Box<Expr>,
}

pub enum Piece {
    Text(String),
    Value(Expr),
}

pub struct Call {
    pub to: Target,
    pub inputs: Vec<Option<Expr>>,
    /// Those of the last inputs, which only a `phone` has: it takes more than its declaration says.
    pub names: Vec<String>,
    /// The types of the `T`s, in their order.
    pub of: Vec<Type>,
    /// A function that is `in` a scope, called through a value: `account.page(path)`.
    pub scope: Option<Box<Expr>>,
    /// What a view can also be given: values of a look by their place in `Look`, and names of looks.
    pub looks: Vec<(usize, Expr)>,
    pub look: Option<Box<Expr>>,
    /// `shared: key` at a view call: pairs a leaving part with an arriving one of the same key.
    pub shared: Option<Box<Expr>>,
    /// `mark: key` at a view call: names this part so `scroll.show(key)` can scroll to it.
    pub mark: Option<Box<Expr>>,
    /// `above_flights: bool` at a view call: keeps this box above flying `shared` parts.
    pub above_flights: Option<Box<Expr>>,
    pub does: Does,
}

/// The rules of a type: see [`crate::tree::Rules`].
#[derive(Clone, PartialEq, Debug)]
pub struct Rules {
    /// The places of the fields that each names, and the functions that take them.
    pub each: Vec<RuleOf>,
    pub keeps: Id,
    pub sure: Id,
}

#[derive(Clone, PartialEq, Debug)]
pub struct RuleOf {
    pub fields: Vec<usize>,
    pub test: Id,
    pub broken: Id,
}

/// What such a function is called in what was made.
pub fn made_name(hidden: &str) -> String {
    hidden.replace(' ', "_")
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum ScopeCall {
    Open,
    Close,
    Forget,
}

/// What a call reaches.
pub enum Target {
    /// A function, a view, a screen or a behaviour.
    Decl(Id),
    Effect(Id, usize),
    /// An input, or a value that holds a function.
    Value(Box<Expr>),
    Scope(Id, ScopeCall),
    /// `answer(what, with)`. The function or source is the first input.
    Answer,
    /// `calls(what)`
    Calls,
    /// `happen(Push.opened, note)`: an effect, one of its events, and what comes with it.
    Happen(Id, usize),
    /// `Sensors.roll.follow(points)`: an effect and one of its events that gives a number. The points are the only input.
    Follows(Id, usize),
    /// `s.errors(Http.get, [.Offline, ..])` in a plugin `Sim` hook.
    SimErrors(Id, usize),
    /// `s.event(Links.opened, "/broken")` in a plugin `Sim` hook.
    SimEvent(Id, usize),
    /// `back()` or `back(answer)`
    Back,
}

pub struct Branch {
    pub condition: Condition,
    pub body: Block,
}

pub enum Condition {
    Is(Expr),
    Let(LocalId, Expr),
    /// `if let .AtRisk(n) = value`
    Case(Pattern, Expr),
}

pub struct Arm {
    pub pattern: Pattern,
    pub body: Block,
}

/// What a value of an `enum` has to be.
pub struct Pattern {
    /// Nothing for `_`.
    pub case: Option<usize>,
    pub names: Vec<Option<LocalId>>,
    /// What also has to be true. For `.Page(0)` the value has a local without a name, which is compared here.
    pub test: Option<Box<Expr>>,
}
