//! Makes the IR from the tree with types: only for what is used, and a function for any type once for each type it is used with.
//!
//! What comes first in the source runs first, and each input once.

mod behaviors;
mod blocks;
mod calls;
mod changes;
mod kept;
mod made;
mod seen;
pub(crate) mod shapes;
mod sources;
mod state;
mod texts;
pub(crate) mod types;
mod values;
mod views;
mod words;

pub(crate) use sources::saved;
use sources::{Given, Own, Source};

use crate::assets::AssetUse;
use crate::core_tree::{
    Block, Body, Call, Entry, Event, Expr, ExprKind, Part, Piece, ShaderCall, Sign, Stmt, StmtKind,
    Target, Test, TestKind, each_expr, in_block, in_expr, in_statement, written,
};
use crate::error::{Error, Span};
use crate::growth;
use crate::ir::{BlockId, End, Func, FuncId, Place, Slot, Step, What};
use crate::tree::AssetKind;
use crate::typed::*;
use drip_code::{Op, Type as Raw};
use std::borrow::Cow;
use std::collections::{HashMap, HashSet, VecDeque};
use std::iter::successors;
use std::rc::Rc;
use types::{Shared, Types};

/// Something of the language that has no instruction and no way around it yet.
pub const NOT_YET: &str = "E100";
/// Something that is larger than a module can hold.
pub(crate) const TOO_LARGE: &str = "E101";
/// A mistake of the compiler.
pub(crate) const OWN_MISTAKE: &str = "E102";

/// The type of a `saved` leads to types with at most this many parts.
const MOST_PARTS: usize = 100;
/// A function gives back more than this many slots in one record.
pub(crate) const MOST_RESULTS: usize = 8;

/// What a module has besides the functions that were asked for.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Tells {
    Nothing,
    /// Every `on change`.
    Changes,
    /// These, and a start for each function and test that tells what it gave.
    All,
    /// Only the start for each.
    Results,
    /// Pure exported functions wrapped for external callers (`worker.gave`).
    Exports,
}

/// Whether the app build that the module is for has this part of an effect.
pub(crate) struct Has<'t> {
    pub part: &'t dyn Fn(Id, usize) -> bool,
    pub prefix: &'t dyn Fn(Id, usize, &Call, Place) -> usize,
}

pub(crate) const ALL: Has<'static> = Has {
    part: &|_, _| true,
    prefix: &|_, _, _, _| usize::MAX,
};
/// Whether the app build that the module is for has this bundled asset file (`fonts/...`, `pictures/...`, `icons/...`).
pub(crate) type HasAsset<'t> = &'t dyn Fn(&str) -> bool;
/// Whether the app build that the module is for has this engine capability (`canvas`, `look.blur`, ..).
pub(crate) type HasCap<'t> = &'t dyn Fn(&str) -> bool;

/// Which function of the module something is.
#[derive(Clone, PartialEq, Eq, Hash)]
pub(crate) enum Key {
    Decl(Id, Rc<[Type]>),
    /// A `let` outside of functions.
    Let(Id),
    /// A test, or one of its `earlier { }`, counted from 1.
    Test(Id, usize),
    /// Only for `drip sim`: registers a test's leading `answer(..)` handlers on a restarted VM.
    SimSetup(Id),
    /// `==` for this type.
    Same(Type),
    /// The message of this kind of error.
    Message(Id),
    /// An error of this kind as a plain `Error`.
    Plain(Id),
    /// The first values of a state.
    First(Hidden),
    /// Makes the value of a `saved source` from an older one that the function of this declaration takes, when there is one.
    Turn(Id),
    /// The default of a field, for a `saved` from before it was there.
    Default(Id, Rc<[Type]>, usize),
    /// Runs after an event: what starts a state again, or an `on change`.
    After(Id),
    /// In a test: does what `event { }` was given.
    Event,
    /// An `on` of a file or a scope.
    On(Id),
    /// An `on` that hears what a new answer changed.
    Changed(Id),
    /// Whether an `on` is about the inputs of this place of a source.
    Hears(Id),
    /// Fetches a source.
    Fetch(Id),
    /// Takes one more answer of a source that stays connected.
    Give(Id),
    /// Sets how long a source is fresh or kept, when that is worked out.
    Age(Id, Own),
    /// Puts the fields of a new record of this type into an old one, for this source.
    Put(Id, Type),
    /// Whether two values are the same down to the last field, also in records.
    Alike(Type),
    /// In a test: counts, and gives the answer of the test when there is one.
    Asked(Asked),
    /// In a test: adds to this state.
    Add(Hidden),
    /// A value of the second type out of a function with the first one.
    Wrap(Type, Type),
    /// Runs a function or a test, and tells what it gave with an effect. The number is as in `Test`.
    Run(Id, usize),
    /// A function of this type that always gives the same, which it takes along.
    Always(Type),
    /// Draws a screen or a view.
    View(Id, Rc<[Type]>),
    /// The body of a screen that opens `over` a panel, passed as its `body: view`.
    OverBody(Id),
    /// Calls `screen.back` with no answer, passed as `close` to the panel of an `over` screen.
    CloseScreen,
    /// Tells the view of a screen, which is what a screen as a value does.
    Shows(Id, Rc<[Type]>),
    /// Calls a function of this type that the engine kept.
    Calls(Type),
    /// Tells what a layout of this type gives, for the `arranged` at this place.
    Arranges(Type, Id, Span),
    /// Tells what a `canvas` of this type gives, for the `canvas` at this place.
    Paints(Type, Id, Span),
    /// Tells what a `labels` of this type gives, for the `labels` at this place.
    Anchors(Type, Id, Span),
    /// Tells what a `clipped` path function of this type gives, for the `clipped` at this place.
    Outlines(Type, Id, Span),
    /// Tells a look or a theme.
    Dress(Id),
    /// Tells what the engine hears once for each version: the source of each shader, and the names of events that move something.
    Once,
    /// `refresh()` of a source, for the button of a `page`.
    Again(Id),
    /// Tells what a word made.
    Word(Id),
    /// Runs the function that a word got.
    Runs(Id),
    /// The start that runs a `worker fn` on its own thread and gives back its results via `worker.gave`.
    Worker(Id, Rc<[Type]>),
    /// The start that runs an exported pure `pub fn` and hands its results to `worker.gave`.
    Export(Id),
}

/// A state of the module. Only `Own` is one that the source names.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub(crate) enum Hidden {
    Own(Id),
    /// The last value after `for`, or of an `on change`.
    Last(Id),
    /// One of the states of a source.
    Source(Id, Own),
    /// Catch-all answer function for a parameterized source, in its enclosing scope.
    SourceAnswer(Id),
    /// Version counter for the catch-all answer of a parameterized source.
    SourceAnswerVer(Id),
    /// What changed in a source since this `on` ran.
    Changes(Id),
    /// In a test, how often something was asked.
    Count(Asked),
    /// In a test, the function that answers for something.
    Answer(Asked),
    /// In a test, how late this answer comes.
    Late(Asked),
    /// In a test, the function that `event { }` was given.
    Event,
    /// In a test, whether it runs already. The states of the app get their first values before.
    Begun,
    /// In a test, what an older release saved under this name.
    Older(Rc<str>, Type),
    /// Of a `state` in a view.
    View(Id, LocalId, views::Keeps),
    /// Of an `on change` in a view: the last value, which has this type, or else how often it was another one.
    Watched(Id, usize, Option<Type>),
    /// Of an answer that a view keeps, by its place there.
    Kept(Id, usize, kept::Holds),
}

/// Something that a test can answer.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub(crate) enum Asked {
    Effect(Id, usize),
    Decl(Id, Rc<[Type]>),
}

pub(crate) struct State {
    pub name: String,
    pub means: String,
    pub scope: Option<Id>,
    /// True only for a file-level `let`, which is read-only after startup.
    pub is_let: bool,
    /// The names of a `saved` in older releases.
    pub was: Vec<Old>,
    /// The shape of a `saved`. There once its first values are.
    pub saved: Option<u16>,
    /// The functions for fields that an older release may not have saved, also in the types of `was`.
    pub defaults: Vec<FuncId>,
    pub private: bool,
    pub place: drip_code::Place,
    pub first: FuncId,
    /// What starts it again.
    pub after: Option<usize>,
    /// The source that it's a part of.
    pub source: Option<usize>,
    /// The start that keeps it as the phone says.
    pub heard: Option<usize>,
}

pub(crate) struct Old {
    pub name: String,
    /// The shape that it had when that was another one, and what makes the value of now from it. There once the first values are.
    pub turn: Option<(u16, FuncId)>,
}

impl State {
    /// What the engine calls while no state is there yet.
    pub fn early(&self) -> impl Iterator<Item = FuncId> {
        let turns = self.was.iter().filter_map(|old| old.turn);
        self.defaults.iter().copied().chain(turns.map(|it| it.1))
    }

    pub fn early_mut(&mut self) -> impl Iterator<Item = &mut FuncId> {
        let turns = self.was.iter_mut().filter_map(|old| old.turn.as_mut());
        self.defaults.iter_mut().chain(turns.map(|it| &mut it.1))
    }
}

pub(crate) struct Effect {
    pub name: String,
    pub tells: bool,
    pub inputs: Vec<u16>,
    pub results: Vec<u16>,
    /// What the engine runs because of it.
    pub starts: Vec<FuncId>,
}

/// One way to tell the engine or a plugin something.
#[derive(Clone, PartialEq, Eq, Hash)]
pub(crate) struct Tell {
    pub to: Whom,
    /// With the number of each, in order.
    pub inputs: Vec<(u16, Said)>,
    /// What the engine may run because of it, besides the starts that it names.
    pub runs: Vec<FuncId>,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Whom {
    /// By its place in [`Tables::effects`].
    Effect(usize),
    /// A start of the app itself, by its place in [`Tables::starts`].
    Start(usize),
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Said {
    /// The next value of the step, of this type.
    Value(u16),
    /// The name of a start.
    Start(usize),
}

/// An input for [`Lower::tell_at`].
#[derive(Clone, Copy)]
pub(super) enum Say {
    Slot(Slot),
    /// The start of this function.
    Start(FuncId),
}

pub(crate) struct Start {
    pub name: String,
    pub func: FuncId,
    pub after: bool,
    pub every: bool,
}

pub(crate) struct Export {
    pub name: String,
    pub start: usize,
    pub inputs: Vec<(String, u16)>,
    pub result: Option<u16>,
    pub error: Option<u16>,
}

/// What the module has besides functions. Only what is used gets into it.
#[derive(Default)]
pub(crate) struct Tables {
    pub states: Vec<State>,
    pub effects: Vec<Effect>,
    pub tells: Vec<Tell>,
    pub starts: Vec<Start>,
    pub sources: Vec<Source>,
    pub groups: Vec<Vec<FuncId>>,
    pub shapes: shapes::Shapes,
    pub exports: Vec<Export>,
}

impl Tables {
    /// The name of what a `Tell` is for.
    pub fn told(&self, tell: &Tell) -> &str {
        match tell.to {
            Whom::Effect(at) => &self.effects[at].name,
            Whom::Start(at) => &self.starts[at].name,
        }
    }

    /// The functions that this one needs: those that it calls or makes a value of, and those of its states and of what it starts.
    /// Everything that asks what is reached goes by this and [`Tables::funcs`], so there is only one answer.
    pub fn needs<'a>(&'a self, func: &'a Func) -> impl Iterator<Item = FuncId> + 'a {
        let steps = func.blocks.iter().flat_map(|block| &block.steps);
        let steps = steps.flat_map(|step| match step.what {
            What::Call(id) | What::Value(id) => vec![id],
            _ => step
                .what
                .table()
                .map_or(vec![], |(op, at)| self.funcs(op, at)),
        });
        steps.chain(func.with.iter().copied())
    }

    /// The functions that something in these tables needs.
    pub fn funcs(&self, op: Op, at: usize) -> Vec<FuncId> {
        match op {
            Op::GetS | Op::SetS | Op::AddS => {
                let own = |state: &State| {
                    let after = state.after.map(|at| self.starts[at].func);
                    let own = [Some(state.first), after].into_iter().flatten();
                    own.chain(state.early()).collect::<Vec<_>>()
                };
                let state = &self.states[at];
                let mut all = own(state);
                all.extend(state.heard.map(|at| self.starts[at].func));
                if let Some(source) = state.source.map(|at| &self.sources[at]) {
                    all.extend(source.states().flat_map(|at| own(&self.states[at])));
                    let starts = source.changed.iter().chain([&source.fetch]);
                    all.extend(starts.map(|&at| self.starts[at].func));
                }
                all
            }
            Op::Single => vec![self.starts[at].func],
            Op::Ask => self.effects[at].starts.clone(),
            Op::Tell => {
                let tell = &self.tells[at];
                let named = tell.inputs.iter().filter_map(|it| match it.1 {
                    Said::Start(at) => Some(at),
                    Said::Value(_) => None,
                });
                let own = match tell.to {
                    Whom::Start(at) => Some(at),
                    Whom::Effect(_) => None,
                };
                let starts = own.into_iter().chain(named);
                let starts = starts.map(|at| self.starts[at].func);
                starts.chain(tell.runs.iter().copied()).collect()
            }
            Op::Together => self.groups[at].clone(),
            _ => vec![],
        }
    }
}

/// What still has to be made.
enum Job<'t> {
    Key(Key),
    Small {
        inputs: Vec<Option<LocalId>>,
        body: &'t Block,
        ty: Type,
        code: Code<'t>,
        /// The locals from outside that it uses.
        outside: Vec<LocalId>,
    },
    /// One value on its own, such as a part of `together`.
    Alone {
        value: &'t Expr,
        ty: Type,
        code: Code<'t>,
        outside: Vec<LocalId>,
        /// What it gets, already worked out.
        first: Vec<&'t Expr>,
    },
}

/// Where in the source we are, and what its names and `T`s stand for.
#[derive(Clone)]
struct Code<'t> {
    file: usize,
    owner: Id,
    of: Rc<[Type]>,
    locals: &'t [Local],
    slots: HashMap<LocalId, Vec<Slot>>,
    /// Locals bound with `let` to a source (`let week = classes(id)`): the source declaration id.
    sources: HashMap<LocalId, Id>,
    /// The scope that it runs in.
    scope: Option<(Id, Slot)>,
}

/// The function that is being made.
struct Frame<'t> {
    id: FuncId,
    func: Func,
    now: BlockId,
    place: Place,
    code: Code<'t>,
    /// Values that whoever calls it has worked out.
    given: Vec<(&'t Expr, Vec<Slot>)>,
    result: Type,
    /// Where `continue` and `break` go, and whether anything jumped to `break`.
    loops: Vec<(BlockId, BlockId, bool)>,
    /// The block of each `always` so far, which runs before the function ends.
    always: Vec<Vec<Slot>>,
    /// The test that this is.
    test: Option<Id>,
    /// It is a `single fn` itself, so its callers get the error of an `else undo`.
    single: bool,
    /// It is [`crate::tree::Rules::sure`], where `fail` stops.
    sure: bool,
    /// It is the body of a screen or a view.
    view: bool,
    /// Of a view that may keep answers.
    keeping: Option<kept::Keeping<'t>>,
    /// How many lines of `look`, `on` and `drag` it has told so far.
    told: usize,
    /// It gives a state its first value.
    first: bool,
    /// Slots that have a name or are used by others, so nothing else may set them.
    taken: HashSet<Slot>,
    /// Lists and maps that a later statement can change.
    changing: HashSet<Slot>,
    zeros: HashMap<u16, Slot>,
}

/// What a failed test gives, which is a record that all of its checks share.
pub struct Report {
    pub record: u16,
    pub shared: Shared,
    pub checks: Vec<Check>,
}

pub struct Check {
    pub place: Place,
    pub kind: CheckKind,
}

pub enum CheckKind {
    /// None of these was right, and one of them had to be.
    Halves(Vec<Failed>),
    /// The test ended with an error. The field has its message.
    Error(u16),
}

/// A part of a `check` that wasn't right.
pub struct Failed {
    pub place: Place,
    pub was: bool,
    pub of: Of,
}

pub enum Of {
    /// Nothing more is known than that.
    Nothing,
    /// The two sides of a comparison: their types and fields. A private one has no fields.
    Sides([(Type, Vec<u16>); 2]),
    /// `shows(..)`, and the field with the text that it looked for.
    Shows(u16),
}

/// Why a function ends with [`drip_code::Bug::Stop`].
pub struct Stop {
    pub why: Cow<'static, str>,
}

/// What a test shows of something that it can answer.
#[derive(Clone)]
pub struct Answer {
    /// As a test writes it.
    pub name: String,
    /// The type of each input that is told, or what to show in its place.
    pub inputs: Vec<Result<Type, &'static str>>,
    /// Input position, its name and the plugin setting supplying its default.
    pub settings: Vec<(usize, String, usize)>,
    /// The type of what it gives, when that can be told too.
    pub gives: Option<Type>,
}

/// All that was made, before anything is left out.
pub struct Made<'t> {
    pub types: Types<'t>,
    pub funcs: Vec<Option<Func>>,
    pub errors: HashMap<FuncId, Vec<Error>>,
    /// What each function needs, from [`Tables::needs`].
    pub needs: Vec<Vec<FuncId>>,
    pub reports: HashMap<Id, Report>,
    /// What a test can answer, by its name.
    pub answers: HashMap<String, Answer>,
    /// The starts of each `earlier { }` of a test.
    pub earlier: HashMap<Id, Vec<String>>,
    /// Only for `drip sim`: the setup start for each test.
    pub setups: HashMap<Id, String>,
    pub stops: Vec<Stop>,
    pub(crate) tables: Tables,
    /// By their sites, for what a test shows of a screen.
    pub drawn: HashMap<i64, Drawn>,
    /// What the engine starts by itself.
    pub(crate) others: Vec<FuncId>,
    /// The events of effects that a view waits for, and where.
    pub(crate) heard: Vec<Heard>,
    /// The native views, such as `maps.Map`, and where.
    pub(crate) phones: Vec<Shown>,
    /// The events that something follows, and in which function that is said.
    pub(crate) followed: Vec<((Id, usize), Place, FuncId)>,
    /// The calls of effects that are answered in Drip, and in which function they are.
    pub(crate) in_drip: Vec<((Id, usize), Place, FuncId)>,
    /// Bundled fonts, pictures and icons used by each lowered function.
    pub(crate) assets: Vec<(AssetUse, FuncId)>,
    /// Each `let` of a file that isn't written as a plain value.
    pub(crate) lets: HashSet<Id>,
    /// Something in it depends on what the app build has.
    pub(crate) by_build: bool,
}

/// A call that draws something.
pub struct Drawn {
    pub place: Place,
    /// It gets something private, which no message may show.
    pub private: bool,
}

/// An `on` in a view: the event, where it is, and the place of the step that tells it. A step in a branch that `has` takes out
/// isn't in the module.
type Heard = ((Id, usize), Place, Place);
/// The same for a native view.
type Shown = (String, Place, Place);

pub(crate) struct Lower<'t> {
    app: &'t App,
    language: usize,
    /// The declarations of the language that are looked for here.
    names: HashMap<&'t str, Vec<Id>>,
    /// For a view, those that themes build instead of it
    built: HashMap<Id, Vec<Id>>,
    types: Types<'t>,
    known: HashMap<Key, FuncId>,
    /// For each declaration for any type, how many of its functions are made. Nothing when they would never end.
    versions: HashMap<Id, Option<usize>>,
    /// The declaration and the types of a function, if it isn't inside another one.
    made_for: HashMap<FuncId, (Id, Rc<[Type]>)>,
    jobs: VecDeque<(FuncId, Job<'t>)>,
    funcs: Vec<Option<Func>>,
    /// Who asked for a function first, and where.
    asked: Vec<Option<(FuncId, Place)>>,
    errors: HashMap<FuncId, Vec<Error>>,
    answers: HashMap<String, Answer>,
    reports: HashMap<Id, Report>,
    earlier: HashMap<Id, Vec<String>>,
    setups: HashMap<Id, String>,
    stops: Vec<Stop>,
    tables: Tables,
    state_at: HashMap<Hidden, usize>,
    /// By name and inputs, because any function can tell what it gave.
    effect_at: HashMap<(String, Vec<u16>, Vec<u16>), usize>,
    tell_at: HashMap<Tell, usize>,
    start_at: HashMap<FuncId, usize>,
    source_at: HashMap<Id, usize>,
    /// Sources whose `.state` is read somewhere, so they need quiet copies of `updated` and `loading`.
    state_readers: HashSet<Id>,
    /// What the fetch of each source gives, once somebody asked.
    given: HashMap<Id, Rc<Given>>,
    /// Effects are answered by the test, and not asked.
    test: bool,
    has: Has<'t>,
    has_asset: HasAsset<'t>,
    has_cap: HasCap<'t>,
    /// How many small functions each declaration has so far.
    smalls: HashMap<Id, usize>,
    /// Functions that a test answers or counts.
    answered: HashSet<Id>,
    /// Parameterized sources that have a catch-all `answer(source, ..)` (value = all answers are pure).
    source_answers: HashMap<Id, bool>,
    /// What each function does that a view could keep the answer of.
    works: HashMap<Id, kept::Work>,
    /// The numbers of what each view draws.
    sites: HashMap<Id, HashMap<Span, i64>>,
    drawn: HashMap<i64, Drawn>,
    /// What the engine starts by itself.
    others: Vec<FuncId>,
    heard: Vec<Heard>,
    phones: Vec<Shown>,
    followed: Vec<((Id, usize), Place, FuncId)>,
    in_drip: Vec<((Id, usize), Place, FuncId)>,
    /// The names of these events. Each has its place here as its number.
    moves: Vec<String>,
    assets: Vec<(AssetUse, FuncId)>,
    lets: HashSet<Id>,
    by_build: std::cell::Cell<bool>,
    /// Views that have a default (unnamed) look, maybe inside a theme.
    default_looks: HashSet<Id>,
    /// Index of `app.words` by `(file, span)` for O(1) `tr(..)` lookup.
    words_at: HashMap<(usize, Span), usize>,
    /// Index of error-message words in `app.words` by escaped text.
    word_messages: HashMap<&'t str, usize>,
    /// The `on` declarations of the language file, in order.
    language_ons: Vec<Id>,
    /// Keys already lowered in an earlier `cannot_run` pass that do not need to be lowered again.
    skip: Option<&'t HashSet<Key>>,
    /// Reachable shaders `(fn_id, agsl)` in index order.
    shaders: Vec<(Id, String)>,
    /// Whether any reachable code calls `joined`.
    used_joined: bool,
    f: Frame<'t>,
}

/// Makes these declarations and all that they use. Each is a function, a test or an `on`. With a test among them, effects are
/// answered by the tests and never asked.
pub(crate) fn lower<'t>(
    app: &'t App,
    roots: &[Id],
    tells: Tells,
    has: Has<'t>,
    has_asset: HasAsset<'t>,
    has_cap: HasCap<'t>,
) -> (Made<'t>, Vec<(FuncId, String)>) {
    let test = roots
        .iter()
        .any(|&id| matches!(app.decls[id].kind, DeclKind::Test(_) | DeclKind::Always(_)));
    let (made, ids, _) = lower_with(app, roots, test, tells, has, has_asset, has_cap, None);
    (made, ids)
}

/// Same as [`lower`], as in a `test` or not, skipping keys already lowered in an earlier pass, and returning all keys lowered here.
pub(crate) fn lower_checked<'t>(
    app: &'t App,
    roots: &[Id],
    test: bool,
    skip: Option<&'t HashSet<Key>>,
) -> (Made<'t>, Vec<(FuncId, String)>, HashSet<Key>) {
    lower_with(
        app,
        roots,
        test,
        Tells::Nothing,
        ALL,
        &|_| true,
        &|_| true,
        skip,
    )
}

#[expect(clippy::too_many_arguments)]
fn lower_with<'t>(
    app: &'t App,
    roots: &[Id],
    test: bool,
    tells: Tells,
    has: Has<'t>,
    has_asset: HasAsset<'t>,
    has_cap: HasCap<'t>,
    skip: Option<&'t HashSet<Key>>,
) -> (Made<'t>, Vec<(FuncId, String)>, HashSet<Key>) {
    let mut seeds: Vec<Id> = roots.to_vec();
    if matches!(tells, Tells::All | Tells::Changes) {
        seeds.extend(app.decls.iter().enumerate().filter_map(|(id, decl)| {
            let by_itself = match &decl.kind {
                DeclKind::Word(_) => true,
                DeclKind::On(on) => matches!(on.event, crate::typed::Event::Value(_)),
                _ => false,
            };
            by_itself.then_some(id)
        }));
    }
    let mut lower = Lower::of(app, &seeds, has, has_asset, has_cap, skip);
    lower.test = test;
    lower.find_source_answers(roots);
    if lower.test {
        lower.find_answered(roots);
        // `calls.rs` reports `NOT_YET` when a test answers a `made by` function, and `test answer`
        // stand-ins are only lowered when `self.test` is true; don't skip already-lowered callers then.
        let answers_made = lower.answered.iter().any(|&id| {
            app.exact.contains(&id)
                || matches!(&app.decls[id].kind, DeclKind::Fn(f) if f.maker.is_some())
        });
        let has_stand_in = app
            .decls
            .iter()
            .any(|decl| matches!(decl.kind, DeclKind::StandIn { .. }));
        if answers_made || has_stand_in || !lower.source_answers.is_empty() {
            lower.skip = None;
        }
    }
    let mut ids: Vec<(FuncId, String)> = if tells == Tells::Exports {
        roots.iter().map(|&id| lower.export_root(id)).collect()
    } else {
        roots.iter().map(|&id| lower.root(id)).collect()
    };
    if matches!(tells, Tells::All | Tells::Results) {
        for (at, &id) in roots.iter().enumerate() {
            if let Some((func, name)) = lower.run_start(id) {
                lower.others.push(func);
                ids[at].1 = name;
            }
            let earlier = lower.earlier_starts(id);
            lower.earlier.insert(id, earlier);
            if app.sim
                && let Some(setup) = lower.sim_setup_start(id)
            {
                lower.setups.insert(id, setup);
            }
        }
    }
    if matches!(tells, Tells::All | Tells::Changes) {
        let more = lower.by_itself();
        lower.others.extend(more);
    }
    // Nobody in the app asked for these.
    lower.asked.iter_mut().for_each(|asked| *asked = None);
    while let Some((id, job)) = lower.jobs.pop_front() {
        lower.make(id, job);
    }
    if !lower.shaders.is_empty() || !lower.moves.is_empty() || lower.used_joined {
        let func = lower.function(Key::Once);
        lower.start_of(func, "once".into());
        lower.others.push(func);
        while let Some((id, job)) = lower.jobs.pop_front() {
            lower.make(id, job);
        }
    }
    // Only the engine calls it.
    lower.others.extend(lower.known.get(&Key::Event));
    lower.types.finish();
    for report in lower.reports.values() {
        if let Some(fields) = lower.types.records.get_mut(usize::from(report.record)) {
            fields.clone_from(&report.shared.slots);
        }
    }
    let needs = lower.funcs.iter().map(|func| match func {
        Some(func) => lower.tables.needs(func).collect(),
        None => vec![],
    });
    let needs = needs.collect();
    let made = Made {
        types: lower.types,
        funcs: lower.funcs,
        errors: lower.errors,
        needs,
        reports: lower.reports,
        answers: lower.answers,
        earlier: lower.earlier,
        setups: lower.setups,
        stops: lower.stops,
        tables: lower.tables,
        drawn: lower.drawn,
        others: lower.others,
        heard: lower.heard,
        phones: lower.phones,
        followed: lower.followed,
        in_drip: lower.in_drip,
        assets: lower.assets,
        lets: lower.lets,
        by_build: lower.by_build.get(),
    };
    let known = lower.known.into_keys().collect();
    (made, ids, known)
}

fn empty(place: Place) -> Func {
    Func {
        place,
        owner: None,
        sites: vec![],
        inputs: 0,
        inside: false,
        pauses: false,
        sets: false,
        tells: false,
        results: vec![],
        slots: vec![],
        with: vec![],
        blocks: vec![new_block(place)],
    }
}

fn new_block(place: Place) -> crate::ir::Block {
    crate::ir::Block {
        steps: vec![],
        // Only what is never reached keeps it.
        end: End::Stop(-1),
        place,
    }
}

impl<'t> Lower<'t> {
    fn of(
        app: &'t App,
        roots: &[Id],
        has: Has<'t>,
        has_asset: HasAsset<'t>,
        has_cap: HasCap<'t>,
        skip: Option<&'t HashSet<Key>>,
    ) -> Self {
        let language = app.files.len() - 1;
        let mut names: HashMap<&str, Vec<Id>> = HashMap::new();
        for (id, decl) in app.decls.iter().enumerate() {
            if decl.file == language {
                names.entry(&decl.name).or_default().push(id);
            }
        }
        let mut built: HashMap<Id, Vec<Id>> = HashMap::new();
        let mut default_looks: HashSet<Id> = HashSet::new();
        let mut language_ons: Vec<Id> = vec![];
        for (id, decl) in app.decls.iter().enumerate() {
            if decl.file == language && matches!(decl.kind, DeclKind::On(_)) {
                language_ons.push(id);
            }
            match &decl.kind {
                DeclKind::Look(look) if look.name.is_none() => {
                    if let Some(part) = look.part
                        && !matches!(app.decls[part].kind, DeclKind::Screen(_))
                    {
                        default_looks.insert(part);
                    }
                }
                DeclKind::Theme { views, looks, .. } => {
                    for &(view, own) in views {
                        built.entry(view).or_default().push(own);
                    }
                    for look in looks.iter().filter(|it| it.name.is_none()) {
                        if let Some(part) = look.part
                            && !matches!(app.decls[part].kind, DeclKind::Screen(_))
                        {
                            default_looks.insert(part);
                        }
                    }
                }
                _ => {}
            }
        }
        let mut words_at = HashMap::with_capacity(app.words.len());
        let mut word_messages = HashMap::new();
        for (at, word) in app.words.iter().enumerate() {
            words_at.entry((word.file, word.span)).or_insert(at);
            if word.message {
                word_messages.entry(word.words.as_str()).or_insert(at);
            }
        }
        let error = names["Error"][0];
        let first = |name: &str| names.get(name).and_then(|it| it.first().copied());
        let (screen, connected) = (first("Screen"), first("Connected"));
        let code = Code {
            file: 0,
            owner: 0,
            of: [].into(),
            locals: &[],
            slots: HashMap::new(),
            sources: HashMap::new(),
            scope: None,
        };
        Lower {
            app,
            language,
            names,
            built,
            types: Types::new(app, error, screen, connected),
            known: HashMap::new(),
            versions: HashMap::new(),
            made_for: HashMap::new(),
            jobs: VecDeque::new(),
            funcs: vec![],
            asked: vec![],
            errors: HashMap::new(),
            reports: HashMap::new(),
            answers: HashMap::new(),
            earlier: HashMap::new(),
            setups: HashMap::new(),
            stops: vec![],
            tables: Tables::default(),
            state_at: HashMap::new(),
            effect_at: HashMap::new(),
            tell_at: HashMap::new(),
            start_at: HashMap::new(),
            source_at: HashMap::new(),
            state_readers: seen::state_readers(app, roots),
            given: HashMap::new(),
            test: false,
            has,
            has_asset,
            has_cap,
            smalls: HashMap::new(),
            answered: HashSet::new(),
            source_answers: HashMap::new(),
            works: HashMap::new(),
            sites: HashMap::new(),
            drawn: HashMap::new(),
            others: vec![],
            heard: vec![],
            phones: vec![],
            followed: vec![],
            in_drip: vec![],
            moves: vec![],
            assets: vec![],
            lets: HashSet::new(),
            by_build: std::cell::Cell::new(false),
            default_looks,
            words_at,
            word_messages,
            language_ons,
            skip,
            shaders: vec![],
            used_joined: false,
            f: Frame::new(0, Place::default(), code),
        }
    }

    // Functions.

    fn reserve(&mut self) -> FuncId {
        self.funcs.push(None);
        self.asked.push(Some((self.f.id, self.f.place)));
        self.funcs.len() - 1
    }

    /// The function for this, which is made later when it's new.
    fn function(&mut self, key: Key) -> FuncId {
        if let Some(&id) = self.known.get(&key) {
            return id;
        }
        let id = self.reserve();
        self.known.insert(key.clone(), id);
        let skipped = self.skip.is_some_and(|skip| skip.contains(&key));
        let ends = match &key {
            Key::Decl(of, types) | Key::View(of, types) => {
                self.made_for.insert(id, (*of, types.clone()));
                types.is_empty() || self.ends(id, *of)
            }
            _ => true,
        };
        if ends && !skipped {
            self.jobs.push_back((id, Job::Key(key)));
        }
        id
    }

    /// Whether the functions of a declaration for any type come to an end, with this new one. Reports it once when they don't.
    fn ends(&mut self, id: FuncId, of: Id) -> bool {
        let versions = self.versions.entry(of).or_insert(Some(0));
        let Some(count) = versions else { return false };
        *count += 1;
        let asked = |id: &FuncId| self.asked.get(*id)?.map(|(by, _)| by);
        // One without types is only made once, so nothing goes on forever through it.
        let chain = successors(Some(id), asked)
            .filter_map(|id| self.made_for.get(&id))
            .take_while(|(_, types)| !types.is_empty())
            .filter(|(decl, _)| *decl == of);
        let types = chain.map(|(_, types)| &**types);
        let Some(grown) = growth::endless(types, *count > growth::MANY) else {
            return true;
        };
        let message = format!("{}, which never ends", growth::told(self.app, of, &grown));
        let fix = "call it with the same types that it was called with";
        *versions = None;
        self.error(TOO_LARGE, self.f.place.span, message, fix);
        false
    }

    fn make(&mut self, id: FuncId, job: Job<'t>) {
        let app = self.app;
        let code = |decl: Id, of: Rc<[Type]>, locals| Code {
            file: app.decls[decl].file,
            owner: decl,
            of,
            locals,
            slots: HashMap::new(),
            sources: HashMap::new(),
            scope: None,
        };
        match job {
            Job::Key(Key::Decl(decl, of)) => {
                let DeclKind::Fn(function) = &app.decls[decl].kind else {
                    unreachable!("only functions are called");
                };
                let body = function.body.as_ref().map(|body| body.core(app));
                let locals = body.map_or(&[][..], |body| &body.locals);
                self.start(id, code(decl, of, locals), app.decls[decl].span);
                self.f.single = function.kind == crate::tree::FnKind::Single;
                self.f.sure = function.kind == crate::tree::FnKind::Sure;
                self.runs_in(app.decls[decl].scope);
                let result = self.ty(&function.result);
                self.gives(&result);
                let inputs: Vec<Type> = function.inputs.iter().map(|it| self.ty(&it.ty)).collect();
                let slots: Vec<Vec<Slot>> = inputs.iter().map(|ty| self.input(ty)).collect();
                match body {
                    Some(body) => {
                        self.f.code.slots = slots.into_iter().enumerate().collect();
                        self.body(&body.block);
                    }
                    None => {
                        let given = self.built_in(decl, &inputs, slots, &result);
                        self.give(given);
                    }
                }
            }
            Job::Key(Key::Let(decl)) => {
                let DeclKind::Let(value) = &app.decls[decl].kind else {
                    unreachable!("only a `let` is asked for like this");
                };
                let body = value.body.core(app);
                let code = code(decl, [].into(), &body.locals);
                self.start(id, code, app.decls[decl].span);
                let result = self.ty(&value.ty);
                self.gives(&result);
                self.body(&body.block);
            }
            Job::Key(Key::Test(decl, part)) => {
                let (DeclKind::Test(body) | DeclKind::Always(body)) = &app.decls[decl].kind else {
                    unreachable!("only a test or always is asked for like this");
                };
                let body = body.core(app);
                self.start(
                    id,
                    code(decl, [].into(), &body.locals),
                    app.decls[decl].span,
                );
                self.test(decl, body, part);
            }
            Job::Key(Key::SimSetup(decl)) => {
                let DeclKind::Test(body) = &app.decls[decl].kind else {
                    unreachable!("only a test has sim setup");
                };
                let body = body.core(app);
                self.start(
                    id,
                    code(decl, [].into(), &body.locals),
                    app.decls[decl].span,
                );
                self.sim_setup_body(decl, body);
            }
            Job::Small {
                inputs,
                body,
                ty,
                code,
                outside,
            } => {
                let Type::Fn(types, result) = &ty else {
                    unreachable!("a small function has the type of one");
                };
                self.start(id, code, body.span);
                self.gives(result);
                self.takes(outside);
                for (local, ty) in inputs.iter().zip(types.iter()) {
                    let slots = self.input(ty);
                    if let Some(local) = local {
                        self.f.code.slots.insert(*local, slots);
                    }
                }
                self.body(body);
            }
            Job::Alone {
                value,
                ty,
                code,
                outside,
                first,
            } => {
                self.start(id, code, value.span);
                self.gives(&ty);
                self.takes(outside);
                for value in first {
                    let ty = self.ty(&value.ty);
                    let slots = self.input(&ty);
                    self.f.given.push((value, slots));
                }
                self.give_value(value, &ty);
            }
            Job::Key(Key::First(state)) => self.first(id, &state),
            Job::Key(Key::Turn(decl)) => self.turn_there(id, decl),
            Job::Key(Key::Default(decl, of, at)) => self.field_default(id, decl, of, at),
            Job::Key(Key::After(decl)) => self.after(id, decl),
            Job::Key(Key::On(decl)) => self.on(id, decl),
            Job::Key(Key::Changed(decl)) => self.changed(id, decl),
            Job::Key(Key::Hears(decl)) => self.hears(id, decl),
            Job::Key(Key::Fetch(decl)) => self.fetch(id, decl),
            Job::Key(Key::Give(decl)) => {
                self.start_own(id);
                self.give_body(decl);
            }
            Job::Key(Key::Age(decl, own)) => self.age(id, decl, own),
            Job::Key(Key::Word(decl)) => self.word_body(id, decl),
            Job::Key(Key::Runs(decl)) => self.runs_body(id, decl),
            Job::Key(Key::Worker(decl, of)) => self.worker_wrapper(id, decl, of),
            Job::Key(Key::Export(decl)) => self.export_wrapper(id, decl),
            Job::Key(Key::Event) => self.event_body(id),
            Job::Key(Key::Asked(asked)) => self.asked_body(id, &asked),
            Job::Key(Key::Add(state)) => self.add_body(id, &state),
            Job::Key(Key::Run(decl, part)) => self.run_body(id, decl, part),
            Job::Key(Key::Wrap(from, ty)) => self.answer_body(id, Some(&from), &ty),
            Job::Key(Key::Always(ty)) => self.answer_body(id, None, &ty),
            Job::Key(Key::View(decl, of)) => {
                let function = views::drawn(app, decl);
                let body = function.and_then(|it| it.body.as_ref());
                let body = body.map(|body| body.core(app));
                let locals = body.map_or(&[][..], |body| &body.locals);
                self.start(id, code(decl, of, locals), app.decls[decl].span);
                self.view_body(decl);
            }
            Job::Key(Key::OverBody(decl)) => {
                let function = views::drawn(app, decl);
                let body = function.and_then(|it| it.body.as_ref());
                let body = body.map(|body| body.core(app));
                let locals = body.map_or(&[][..], |body| &body.locals);
                self.start(id, code(decl, [].into(), locals), app.decls[decl].span);
                self.over_body(decl);
            }
            Job::Key(Key::CloseScreen) => {
                self.start_own(id);
                self.close_screen_body();
            }
            Job::Key(Key::Shows(decl, of)) => {
                self.start(id, code(decl, of.clone(), &[]), app.decls[decl].span);
                self.shows_body(decl, &of);
            }
            Job::Key(Key::Dress(decl)) => {
                self.start(id, code(decl, [].into(), &[]), app.decls[decl].span);
                self.dress_body(decl);
            }
            Job::Key(Key::Once) => {
                self.start_own(id);
                self.once_body();
            }
            Job::Key(Key::Again(source)) => {
                self.start_own(id);
                self.again_body(source);
            }
            Job::Key(Key::Calls(ty)) => {
                self.start_own(id);
                self.calls_body(&ty);
            }
            Job::Key(Key::Arranges(ty, owner, span)) => {
                self.start(id, code(owner, [].into(), &[]), span);
                self.arranges_body(&ty);
            }
            Job::Key(Key::Paints(ty, owner, span)) => {
                self.start(id, code(owner, [].into(), &[]), span);
                self.paints_body(&ty);
            }
            Job::Key(Key::Anchors(ty, owner, span)) => {
                self.start(id, code(owner, [].into(), &[]), span);
                self.anchors_body(&ty);
            }
            Job::Key(Key::Outlines(ty, owner, span)) => {
                self.start(id, code(owner, [].into(), &[]), span);
                self.outlines_body(&ty);
            }
            Job::Key(key) => self.make_own(id, key),
        }
        let func = std::mem::replace(&mut self.f.func, empty(Place::default()));
        self.funcs[id] = Some(func);
    }

    fn start(&mut self, id: FuncId, code: Code<'t>, span: Span) {
        let place = Place {
            file: code.file,
            span,
            site: 0,
        };
        // What the compiler made has no file of its own, and no name.
        let owner = (span != Span::default()).then_some(code.owner);
        self.f = Frame::new(id, place, code);
        self.f.func.owner = owner;
    }

    /// The first inputs of a function that was made out of a larger one: the scope, and what it uses from there.
    fn takes(&mut self, outside: Vec<LocalId>) {
        if let Some((scope, _)) = self.f.code.scope {
            // While it waits, the scope stays, also when its view is gone.
            self.runs_in(Some(scope));
        }
        for local in outside {
            if let Some(&source_id) = self.f.code.sources.get(&local) {
                let slots = match self.source_scope(source_id) {
                    Some(scope) => {
                        let kind = self.types.scope(scope);
                        let raw = self.raw(Raw::Scope(kind));
                        let slot = self.slot(raw);
                        self.f.func.inputs += 1;
                        self.f.taken.insert(slot);
                        vec![slot]
                    }
                    None => vec![],
                };
                self.f.code.slots.insert(local, slots);
                continue;
            }
            let ty = self.ty(&self.f.code.locals[local].ty);
            let slots = self.input(&ty);
            self.f.code.slots.insert(local, slots);
        }
    }

    /// Slots for one more input.
    fn input(&mut self, ty: &Type) -> Vec<Slot> {
        let types = self.slots(ty);
        let slots: Vec<Slot> = types.iter().map(|&ty| self.slot(ty)).collect();
        self.f.func.inputs += slots.len();
        self.f.taken.extend(&slots);
        slots
    }

    /// Says what the function gives.
    fn gives(&mut self, ty: &Type) {
        self.f.result = ty.clone();
        self.f.func.results = self.types.results(ty);
        self.report_type();
    }

    // Types.

    /// A type of the source as it's stored, with what the `T`s are here.
    fn ty(&self, ty: &Type) -> Type {
        self.types.stored(&self.filled(ty))
    }

    fn filled(&self, ty: &Type) -> Type {
        ty.fill(self.f.code.owner, &self.f.code.of)
    }

    fn slots(&mut self, ty: &Type) -> Rc<[u16]> {
        let slots = self.types.slots(ty);
        self.report_type();
        slots
    }

    fn item(&mut self, ty: &Type) -> u16 {
        let item = self.types.item(ty);
        self.report_type();
        item
    }

    fn report_type(&mut self) {
        if let Some(why) = self.types.cannot.take() {
            self.cannot(
                self.f.place.span,
                format!("{why}, and that can't run yet"),
                "",
            );
        }
    }

    fn raw(&mut self, raw: Raw) -> u16 {
        self.types.number(raw)
    }

    // Errors.

    fn error(
        &mut self,
        code: &'static str,
        span: Span,
        message: impl Into<String>,
        fix: impl Into<String>,
    ) {
        // A place in the language itself is no help, so this goes to who asked for it.
        let (mut place, mut id) = (
            Place {
                file: self.f.code.file,
                span,
                site: 0,
            },
            self.f.id,
        );
        while place.file == self.language
            && let Some(&Some((by, at))) = self.asked.get(id)
        {
            (place, id) = (at, by);
        }
        let fix = fix.into();
        let error = Error {
            code: code.into(),
            file: place.file,
            span: place.span,
            message: message.into(),
            fix: (!fix.is_empty()).then_some(fix),
            ..Error::default()
        };
        let errors = self.errors.entry(self.f.id).or_default();
        if !errors.contains(&error) {
            errors.push(error);
        }
    }

    /// Something that can't run yet.
    fn cannot(&mut self, span: Span, message: impl Into<String>, fix: impl Into<String>) {
        self.error(NOT_YET, span, message, fix);
    }

    // Slots, steps and blocks.

    fn slot(&mut self, ty: u16) -> Slot {
        self.f.func.slots.push(ty);
        self.f.func.slots.len() - 1
    }

    fn new_slots(&mut self, ty: &Type) -> Vec<Slot> {
        let types = self.slots(ty);
        types.iter().map(|&ty| self.slot(ty)).collect()
    }

    fn step(&mut self, what: What, out: impl IntoIterator<Item = Slot>, from: Vec<Slot>) {
        let step = Step {
            what,
            out: out.into_iter().collect(),
            from,
            place: self.f.place,
        };
        self.f.func.blocks[self.f.now].steps.push(step);
    }

    /// A step that gives one new value.
    fn fresh(&mut self, what: What, ty: u16, from: Vec<Slot>) -> Slot {
        let out = self.slot(ty);
        self.step(what, Some(out), from);
        out
    }

    fn act(&mut self, op: Op, ty: Raw, from: &[Slot]) -> Slot {
        let ty = self.raw(ty);
        self.fresh(What::Do(op), ty, from.to_vec())
    }

    fn int(&mut self, value: i64) -> Slot {
        let ty = self.raw(Raw::Int);
        self.fresh(What::Int(value), ty, vec![])
    }

    fn num(&mut self, value: f64) -> Slot {
        let ty = self.raw(Raw::Num);
        self.fresh(What::Num(value), ty, vec![])
    }

    fn bool(&mut self, value: bool) -> Slot {
        let ty = self.raw(Raw::Bool);
        self.fresh(What::Bool(value), ty, vec![])
    }

    fn text_of(&mut self, text: &str) -> Slot {
        let ty = self.raw(Raw::Text);
        self.fresh(What::Text(text.into()), ty, vec![])
    }

    /// The zero of a type of the module. There is one slot for each in a function.
    fn zero(&mut self, ty: u16) -> Slot {
        if let Some(&slot) = self.f.zeros.get(&ty) {
            return slot;
        }
        let slot = self.slot(ty);
        let place = self.f.place;
        self.f.func.blocks[0].steps.insert(
            0,
            Step {
                what: What::Zero,
                out: vec![slot],
                from: vec![],
                place,
            },
        );
        self.f.zeros.insert(ty, slot);
        self.f.taken.insert(slot);
        slot
    }

    fn zeros(&mut self, ty: &Type) -> Vec<Slot> {
        let types = self.slots(ty);
        types.iter().map(|&ty| self.zero(ty)).collect()
    }

    /// Puts a value in a slot. When the last step made it only for this, that step puts it there itself.
    fn copy(&mut self, from: Slot, to: Slot) {
        if from == to {
            return;
        }
        let last = self.f.func.blocks[self.f.now].steps.last_mut();
        if let Some(last) = last
            && let Some(out) = last.out.iter_mut().find(|out| **out == from)
            && !matches!(last.what, What::Zero | What::Change(_))
            && !self.f.taken.contains(&from)
        {
            *out = to;
            return;
        }
        self.step(What::Copy, Some(to), vec![from]);
    }

    fn copy_all(&mut self, from: &[Slot], to: &[Slot]) {
        // What a call gives goes right to its place, when nothing else has it.
        let last = self.f.func.blocks[self.f.now].steps.last_mut();
        if let Some(last) = last
            && last.out == from
            && (last.what.pauses()
                || matches!(
                    last.what,
                    What::Call(_) | What::CallValue(_) | What::State(_) | What::Now(_)
                ))
            && from.iter().all(|slot| !self.f.taken.contains(slot))
        {
            last.out = to.to_vec();
            return;
        }
        // From the end, because the last step made the last one.
        for (&from, &to) in from.iter().zip(to).rev() {
            self.copy(from, to);
        }
    }

    fn block(&mut self) -> BlockId {
        let place = self.f.place;
        self.f.func.blocks.push(new_block(place));
        self.f.func.blocks.len() - 1
    }

    /// Ends the block. What follows is never reached until another one begins.
    fn end(&mut self, end: End) {
        if matches!(end, End::Give(_)) && !self.f.always.is_empty() {
            // The last one first. Each is over before it runs, so a bug in it doesn't run it again.
            let blocks = std::mem::take(&mut self.f.always);
            let ty = Type::Fn([].into(), Type::Nil.into());
            for run in blocks.iter().rev() {
                self.tell("always.ends", vec![], vec![]);
                let at = self.types.function(&ty);
                self.call_value_of(at, run.clone(), &Type::Nil);
            }
            self.f.always = blocks;
        }
        let place = self.f.place;
        let block = &mut self.f.func.blocks[self.f.now];
        (block.end, block.place) = (end, place);
        self.f.now = self.block();
    }

    fn jump(&mut self, to: BlockId) {
        self.end(End::Jump(to));
    }

    fn begin(&mut self, block: BlockId) {
        self.f.now = block;
    }

    /// Ends with a bug.
    fn stop(&mut self, why: impl Into<Cow<'static, str>>) {
        self.stops.push(Stop { why: why.into() });
        self.end(End::Stop(self.stops.len() as i32 - 1));
    }

    /// Several slots as one record.
    fn pack(&mut self, slots: Vec<Slot>) -> Slot {
        let types: Vec<u16> = slots.iter().map(|&slot| self.f.func.slots[slot]).collect();
        let record = self.types.tuple(&types);
        let ty = self.raw(Raw::Record(record));
        self.fresh(What::New((0..types.len() as u16).collect()), ty, slots)
    }

    /// Some fields of a record.
    fn fields(&mut self, record: Slot, fields: &[u16], types: &[u16]) -> Vec<Slot> {
        fields
            .iter()
            .zip(types)
            .map(|(&at, &ty)| self.fresh(What::Get(at), ty, vec![record]))
            .collect()
    }

    /// A value as the one slot that it takes in a list or a map.
    fn one_slot(&mut self, slots: Vec<Slot>) -> Slot {
        match *slots {
            [] => self.int(0),
            [one] => one,
            _ => self.pack(slots),
        }
    }

    fn all_slots(&mut self, item: Slot, ty: &Type) -> Vec<Slot> {
        let types = self.slots(ty);
        match *types {
            [] => vec![],
            [_] => vec![item],
            _ => {
                let all: Vec<u16> = (0..types.len() as u16).collect();
                self.fields(item, &all, &types)
            }
        }
    }

    fn call_function(&mut self, id: FuncId, inputs: Vec<Slot>, result: &Type) -> Vec<Slot> {
        self.gives_all(What::Call(id), inputs, result)
    }

    /// Calls the first of these slots, which is a value of the function type with this number, with the others.
    fn call_value_of(&mut self, at: usize, slots: Vec<Slot>, result: &Type) -> Vec<Slot> {
        self.gives_all(What::CallValue(at), slots, result)
    }

    /// A step that gives a value of this type, the way a function does.
    fn gives_all(&mut self, what: What, from: Vec<Slot>, result: &Type) -> Vec<Slot> {
        let types = self.types.results(result);
        self.report_type();
        let out: Vec<Slot> = types.iter().map(|&ty| self.slot(ty)).collect();
        self.step(what, out.clone(), from);
        self.unpacked(out, result)
    }

    /// The slots of a value from the results that a function gives for it.
    fn unpacked(&mut self, given: Vec<Slot>, ty: &Type) -> Vec<Slot> {
        let mut given = given.into_iter();
        let mut all = vec![];
        for part in self.types.parts(ty) {
            if part.record.is_some() {
                let record = given.next().expect("each part has its result");
                let fields: Vec<u16> = (0..part.slots.len() as u16).collect();
                all.extend(self.fields(record, &fields, &part.slots));
            } else {
                all.extend(given.by_ref().take(part.slots.len()));
            }
        }
        all
    }

    /// The other way around.
    fn packed(&mut self, slots: Vec<Slot>, ty: &Type) -> Vec<Slot> {
        let mut slots = slots.into_iter();
        let mut all = vec![];
        for part in self.types.parts(ty) {
            let own: Vec<Slot> = slots.by_ref().take(part.slots.len()).collect();
            if part.record.is_some() {
                all.push(self.pack(own));
            } else {
                all.extend(own);
            }
        }
        all
    }

    /// Ends the function with a value of the type that it gives.
    fn give(&mut self, slots: Vec<Slot>) {
        let ty = self.f.result.clone();
        let slots = self.packed(slots, &ty);
        self.end(End::Give(slots));
    }
}

impl<'t> Frame<'t> {
    fn new(id: FuncId, place: Place, code: Code<'t>) -> Self {
        Frame {
            id,
            func: empty(place),
            now: 0,
            place,
            code,
            given: vec![],
            result: Type::Nil,
            loops: vec![],
            always: vec![],
            test: None,
            single: false,
            sure: false,
            view: false,
            keeping: None,
            told: 0,
            first: false,
            taken: HashSet::new(),
            changing: HashSet::new(),
            zeros: HashMap::new(),
        }
    }
}

pub(super) fn too_many_parts(ty: &Type) -> bool {
    let mut parts = 0;
    ty.any(&mut |_| {
        parts += 1;
        parts > MOST_PARTS
    })
}
