//! What may pause and what changes state, followed through every call.
//!
//! First each body says what it does itself and what it calls, and where: while drawing, in an event and so on. Then the
//! distance from each function to the nearest pause and the nearest change is worked out. So a forbidden call can show the
//! shortest way to what makes it forbidden.

use super::walk::{Part, PartMut, each_expr, each_expr_mut, in_block, in_expr};
use super::{Checker, Node};
use crate::error::{Note, Span};
use crate::tree::FnKind;
use crate::typed::*;
use std::collections::{HashMap, HashSet, VecDeque};

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) enum Act {
    Pause,
    /// A pause during which others can run.
    Wait,
    Change,
    /// Uses state or a source.
    Read,
    /// Keeps something `saved` in a view that nothing tells apart from the others of its kind.
    Save,
    /// Ends the whole event with `else undo`.
    Undo,
    /// Tells a plugin something, and waits for nothing.
    Tell,
    /// Opens, closes or forgets a scope, or navigates with `back()`.
    Scope,
    /// Reads the clock or a random number, which is no pause. But it's another value each time.
    Now,
}

const ACTS: [Act; 9] = [
    Act::Pause,
    Act::Wait,
    Act::Change,
    Act::Read,
    Act::Save,
    Act::Undo,
    Act::Tell,
    Act::Scope,
    Act::Now,
];

/// Where something happens, which decides what is allowed.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum Place {
    /// It counts towards the function around it.
    Here,
    /// An event, a test or a fetch, where everything is allowed.
    Event,
    Always,
    /// The answer of a test for the clock or a random number, which nobody waits for.
    AtOnce,
    OnChange,
    Draw,
    Let,
    Build,
    Theme,
    First,
    /// What starts a state again when it changes.
    Again,
    /// What makes a `saved` from one that had another type.
    Turn,
    /// A rule of a type, and its text, which is only made when the rule is broken.
    Rule,
    RuleText,
    Default,
    Age,
    Wait,
    /// What a `wait(until: ..)` waits for.
    Until,
    /// The block of an `always` in a function, which also runs when nobody waits for that any more.
    End,
    Kept,
    Word,
    Worker,
    /// The same as `Kept`, but only when this function keeps this input.
    IfKept(Id, usize),
}

impl Place {
    /// As in "it can't be used here".
    fn shown(self) -> &'static str {
        match self {
            Place::Draw => "while drawing",
            Place::Let => "in a `let` of a file, which the build works out",
            Place::Build => "here, because the build works this out",
            Place::Theme => "in a theme",
            Place::First => "in the first value of a state",
            Place::Again => "in what starts a state again",
            Place::Turn => "in what makes the new value from the old one",
            Place::Rule => "in a rule",
            Place::RuleText => "in the text of a rule",
            Place::Default => "in the default of an input or a field",
            Place::Age => "in `fresh for` or `keep for`",
            Place::Wait => "in what an `on` waits for",
            Place::Until => "in what `wait(until: ..)` waits for",
            Place::End => "in `always { }`",
            Place::Kept | Place::IfKept(..) => "in a kept function that gives a value",
            Place::OnChange => "in `on change`",
            Place::Always => "in an `always` block",
            Place::AtOnce => "in this answer, because the clock and random numbers answer at once",
            Place::Word => "in a `word fn`",
            Place::Worker => "in a `worker fn`, which runs on its own thread",
            Place::Here | Place::Event => "here",
        }
    }

    fn forbids(self, act: Act) -> bool {
        match (self, act) {
            (Place::Here | Place::Event, _) | (_, Act::Save | Act::Wait) => false,
            // The event is on another thread, so `else undo` has nothing here that it could end. Its own records may change, and what is
            // state is also read.
            (Place::Worker, act) => act != Act::Change,
            (Place::End, act) => matches!(act, Act::Pause | Act::Undo | Act::Scope),
            (Place::Until, act) => act != Act::Read,
            (Place::AtOnce, act) => act == Act::Pause,
            (_, Act::Undo) => false,
            (_, Act::Scope) => false,
            (Place::OnChange, act) => act == Act::Change,
            // It's worked out once, when the state begins.
            (Place::First, Act::Now) => false,
            (Place::Let | Place::Turn | Place::Rule, Act::Read) => true,
            (Place::Build | Place::Theme | Place::Word, Act::Read) => true,
            (_, act) => matches!(act, Act::Pause | Act::Change | Act::Tell | Act::Now),
        }
    }

    fn fix(self, act: Act) -> &'static str {
        match (self, act) {
            (Place::Draw, Act::Pause) => {
                "call it in an event, such as `on open { }`. To show what it gives, keep that in a `source` or a `state`"
            }
            (Place::Draw, Act::Now) => {
                "keep it in a `state`, which can start with it, and set that again in an event or `on every(..)`"
            }
            (Place::Draw, _) => "do it in an event, such as `button(..) { }` or `on open { }`",
            (Place::AtOnce, _) => "work the answer out before, and use the name of the value here",
            (Place::First, _) => {
                "pass the value into the screen when opening it, or start with `nil` and set it in `on open { }`"
            }
            // Nothing of the app is there yet when it runs.
            (Place::Turn, _) => {
                "work it out from the old value, with constants and functions that only do that"
            }
            // What is made once is never looked at again.
            (Place::Rule | Place::RuleText, _) => {
                "a rule is about the fields alone. Look at anything else where the record is made"
            }
            (Place::Let, Act::Now) => "use a `state`, which can start with it",
            (Place::Default, Act::Now) => "leave out the default, and give it where this is used",
            (Place::Again, Act::Now) => {
                "keep it in another `state` that an event sets, and use that"
            }
            (Place::Let, _) => {
                "use a `state` and set it in an event, or write a function that works it out"
            }
            (Place::Kept | Place::IfKept(..), _) => {
                "call it before, and keep what it gives. Only a function that gives nothing, such as `() -> nil`, may do this when it's kept"
            }
            (Place::OnChange, _) => {
                "work the value out where it's shown, or set it in the event that changes the other one"
            }
            (Place::Always, _) => {
                "an `always` block only checks state and the screen; it cannot pause or change state"
            }
            (Place::Wait, _) => "work it out before, and use the name of the value here",
            (Place::Until, _) => "work it out before, or keep it in a `state` that an event sets",
            (Place::End, _) => {
                "do it in the function itself. This block only cleans up: it can change state and tell plugins something"
            }
            (Place::Word, _) => "do it in the block that the word gets",
            (Place::Worker, Act::Pause) => {
                "do what waits before or after calling the worker, and pass the value in"
            }
            (Place::Worker, Act::Now) => {
                "the answer of a worker comes from its inputs alone. Read it before calling the worker, and pass it in"
            }
            (Place::Worker, Act::Undo) => {
                "give the error back with `else fail`, and use `else undo` where the worker is called"
            }
            (Place::Worker, _) => {
                "pass the values it needs as inputs, and return the result to change state in the caller"
            }
            _ => "use only constants and functions that work something out",
        }
    }
}

/// One thing that a body does, or one call.
struct Step {
    act: Option<Act>,
    to: Option<Id>,
    /// What stands in the code, such as `courses.refresh`.
    name: String,
    file: usize,
    span: Span,
    place: Place,
    /// The `state` or the `let` of a file that it uses.
    state: Option<Id>,
    /// It runs in a `single fn`, for which others can wait.
    single: bool,
    /// The calls around it that run it, by their address. The tree doesn't move until they get their answer.
    calls: Vec<usize>,
}

enum Need {
    Scope(Id),
    /// Whatever this function needs.
    Of(Id),
}

/// A name that works only in a scope.
struct ScopeNeed {
    need: Need,
    name: String,
    span: Span,
    /// The scopes that are opened around it.
    covered: Vec<Id>,
}

#[derive(Default)]
struct Unit {
    file: usize,
    steps: Vec<Step>,
    /// The parts of effects that it calls.
    asks: Vec<(Id, usize, Span)>,
    /// How many of them, from the start, belong to the first value of a state.
    first: usize,
    needs: Vec<ScopeNeed>,
    /// Inputs that hold functions and are kept in a value, or given to a function that does.
    keeps: Vec<(usize, Option<(Id, usize)>)>,
    /// Inputs that hold functions and are called, or given to a function that does.
    runs: Vec<(usize, Option<(Id, usize)>)>,
    /// What functions that give nothing take along of something that a plugin holds or that is connected.
    taken: Vec<Taken>,
}

/// A name in a function that runs later, for something from outside of it.
pub(super) struct Taken {
    pub span: Span,
    pub ty: Id,
}

/// What each function does, as the number of calls to the nearest place that does it.
#[derive(Default)]
pub(crate) struct Acts {
    units: Vec<Unit>,
    far: HashMap<(Id, Act), usize>,
    given: Given,
}

/// What becomes of the functions that a `fn` gets, also in another one that it gives them to.
#[derive(Default)]
pub(crate) struct Given {
    /// The inputs that are called before the call of their own function is over.
    runs: HashSet<(Id, usize)>,
    /// Those that end up in a value, or in a function that does.
    keeps: HashSet<(Id, usize)>,
}

impl Given {
    fn of<'u>(units: impl Iterator<Item = (Id, &'u Unit)> + Clone) -> Self {
        Given {
            runs: through(units.clone(), |unit| &unit.runs),
            keeps: through(units, |unit| &unit.keeps),
        }
    }
}

/// The place of `.Slider` among the cases of `Role`.
const SLIDER: usize = 8;

/// Every call in a block.
pub(crate) fn each_call<'t>(block: &'t Block, f: &mut dyn FnMut(&'t Call, Span)) {
    each_expr(Part::Block(block), &mut |value| {
        if let ExprKind::Call(call) = &value.kind {
            f(call, value.span);
        }
    });
}

/// The parts that a body draws itself, without those inside them.
fn each_direct<'t>(part: Part<'t>, f: &mut dyn FnMut(&'t Call, Span)) {
    match part {
        Part::Expr(value) => match &value.kind {
            ExprKind::Call(call) if value.ty == Type::View => f(call, value.span),
            _ => in_expr(value, &mut |part| each_direct(part, f)),
        },
        Part::Block(block) => in_block(block, &mut |part| each_direct(part, f)),
    }
}

/// Where an effect is called, and the function that answers it.
pub(super) type Asks = (usize, Span, Id);

impl Acts {
    fn of(units: Vec<Unit>) -> Self {
        Acts {
            far: distances(&units),
            given: Given::of(units.iter().enumerate()),
            units,
        }
    }

    /// What a function that is kept takes along, and the file.
    pub(super) fn taken(&self) -> impl Iterator<Item = (usize, &Taken)> {
        let all = self.units.iter();
        all.flat_map(|unit| unit.taken.iter().map(|it| (unit.file, it)))
    }

    /// Whether this function calls what it gets for this input. Otherwise it only keeps it.
    pub(super) fn runs(&self, id: Id, at: usize) -> bool {
        self.given.runs.contains(&(id, at))
    }

    pub(super) fn may_wait(&self, id: Id) -> bool {
        self.far.contains_key(&(id, Act::Wait))
            || self.units.get(id).is_some_and(|unit| {
                unit.steps.iter().any(|step| {
                    step.act == Some(Act::Wait)
                        || step
                            .to
                            .is_some_and(|to| self.far.contains_key(&(to, Act::Wait)))
                })
            })
    }

    /// What each declaration calls or hands on.
    pub(super) fn reached(&self) -> impl Iterator<Item = impl Iterator<Item = Id>> {
        self.units
            .iter()
            .map(|unit| unit.steps.iter().filter_map(|step| step.to))
    }

    /// Every part of an effect that this function calls, also through others: the effect, the part, the file and the place.
    pub(super) fn asked_by(&self, id: Id) -> Vec<(Id, usize, usize, Span)> {
        let (mut seen, mut now, mut all) = (HashSet::from([id]), vec![id], vec![]);
        while let Some(id) = now.pop() {
            let unit = &self.units[id];
            all.extend(unit.asks.iter().map(|it| (it.0, it.1, unit.file, it.2)));
            now.extend(
                unit.steps
                    .iter()
                    .filter_map(|step| step.to)
                    .filter(|&to| seen.insert(to)),
            );
        }
        all
    }
}

fn address(call: &Call) -> usize {
    std::ptr::from_ref(call).addr()
}

/// Whether what `to` stands for is state: a record can always be in a state too, so its fields count.
pub(crate) fn is_state(to: &Expr, locals: &[Local]) -> bool {
    match &to.kind {
        ExprKind::Local(id) => matches!(locals[*id].kind, LocalKind::State | LocalKind::Source),
        ExprKind::Decl(..) | ExprKind::ScopeInput(..) => true,
        ExprKind::Field(of, _) => matches!(of.ty.open().0, Type::Named(..)),
        ExprKind::Index(of, _) | ExprKind::Open(of) | ExprKind::Some(of) => is_state(of, locals),
        _ => false,
    }
}

struct Scan<'c, 'a, 't> {
    c: &'c Checker<'a>,
    id: Id,
    unit: Unit,
    locals: &'t [Local],
    /// Functions with a name of their own. What they do counts where they are called.
    bound: HashMap<LocalId, &'t Expr>,
    calls: Vec<usize>,
    covered: Vec<Id>,
    /// Inside something that runs in a `single fn`, and inside a function without a name.
    single: bool,
    small: bool,
    /// Calls with `else undo`.
    undone: Vec<(usize, usize, Span)>,
    /// `else undo` in a `single fn` whose error can't be handed on, and whether the function can fail at all.
    unsaid: Vec<(usize, Span, bool)>,
    /// Each `always` that is right in the body of a function, by the address of its call, and the places of the others.
    placed: HashSet<usize>,
    misplaced: Vec<(usize, Span)>,
    /// The functions around this place, from the one on that runs later.
    later: Option<Vec<Span>>,
    /// Nothing while not all bodies are known. Then a `fn` may do both with a function that it gets.
    given: Option<&'c Given>,
    /// What each `wait(until: ..)` waits for: its steps, and whether it looks at something that others can change.
    untils: Vec<(Id, std::ops::Range<usize>, Span, bool)>,
}

impl<'c, 'a> Scan<'c, 'a, 'c> {
    fn new(c: &'c Checker<'a>, id: Id) -> Self {
        Scan {
            c,
            id,
            unit: Unit {
                file: c.decls[id].file,
                ..Unit::default()
            },
            locals: &[],
            bound: HashMap::new(),
            calls: vec![],
            covered: vec![],
            undone: vec![],
            unsaid: vec![],
            placed: HashSet::new(),
            misplaced: vec![],
            untils: vec![],
            later: None,
            given: None,
            single: false,
            small: false,
        }
    }
}

impl<'t> Scan<'_, '_, 't> {
    fn name(&self, span: Span) -> String {
        let text = &self.c.texts[self.unit.file][span.start..span.end];
        let name = text.split(['(', '{']).next().unwrap_or("").trim();
        if name.is_empty() || name.contains('\n') {
            "this".into()
        } else {
            name.into()
        }
    }

    fn step(&mut self, act: Option<Act>, to: Option<Id>, span: Span, place: Place) {
        let step = Step {
            act,
            to,
            name: self.name(span),
            file: self.unit.file,
            span,
            place,
            state: None,
            single: self.single,
            calls: if matches!(place, Place::IfKept(..)) {
                vec![]
            } else {
                self.calls.clone()
            },
        };
        self.unit.steps.push(step);
    }

    fn need(&mut self, need: Need, span: Span) {
        let (name, covered) = (self.name(span), self.covered.clone());
        self.unit.needs.push(ScopeNeed {
            need,
            name,
            span,
            covered,
        });
    }

    fn body(&mut self, body: &'t Body, place: Place) {
        self.locals = &body.locals;
        self.bound.clear();
        self.function_body(&body.block, place);
    }

    /// A block that is a function, or runs like one. An `always` can stand in no other.
    fn function_body(&mut self, block: &'t Block, place: Place) {
        for statement in &block.statements {
            if let StmtKind::Expr { value, .. } = &statement.kind
                && let ExprKind::Call(call) = &value.kind
            {
                self.placed.insert(address(call));
            }
        }
        self.block(block, place);
    }

    fn block(&mut self, block: &'t Block, place: Place) {
        for statement in &block.statements {
            self.statement(statement, place);
        }
        if let Some(value) = &block.value {
            self.value(value, place);
        }
    }

    fn handler(&mut self, value: Option<&'t Expr>, handler: &'t Handler, place: Place) {
        match &handler.kind {
            HandlerKind::Block { body, .. } => self.block(body, place),
            HandlerKind::Undo(pass) => {
                // A `single fn` itself only takes back its own changes, and hands the error on.
                if !self.single || self.small {
                    self.step(Some(Act::Undo), None, handler.span, place);
                } else if pass.is_none()
                    && let DeclKind::Fn(function) = &self.c.decls[self.id].kind
                {
                    let fails = matches!(function.result, Type::OrError(..));
                    self.unsaid.push((self.unit.file, handler.span, fails));
                }
                if let Some(Expr {
                    kind: ExprKind::Call(call),
                    span,
                    ..
                }) = value
                {
                    self.undone.push((address(call), self.unit.file, *span));
                }
            }
            HandlerKind::Fail(_) => {}
        }
    }

    fn statement(&mut self, statement: &'t Stmt, place: Place) {
        match &statement.kind {
            StmtKind::Let {
                local,
                value,
                handler,
            } => {
                let named = matches!(
                    value.kind,
                    ExprKind::Small { .. }
                        | ExprKind::Fn(_)
                        | ExprKind::If { .. }
                        | ExprKind::Match { .. }
                ) && matches!(value.ty, Type::Fn(..));
                if named && self.locals[*local].kind == LocalKind::Let {
                    self.bound.insert(*local, value);
                } else {
                    self.value(value, place);
                }
                if let Some(handler) = handler {
                    self.handler(Some(value), handler, place);
                }
            }
            StmtKind::Together { calls, handler, .. } => {
                for call in calls {
                    self.value(call, place);
                }
                self.handler(calls.first(), handler, place);
            }
            StmtKind::State {
                saved,
                value,
                restart,
                ..
            } => {
                self.value(value, Place::First);
                if let Some(restart) = restart {
                    self.value(restart, Place::Draw);
                }
                if saved.is_some() && self.c.is_kept_alone(self.id) {
                    self.step(Some(Act::Save), None, value.span, place);
                }
            }
            StmtKind::Source {
                saved,
                fetch,
                fresh_for,
                keep_for,
                ..
            } => {
                self.value(fetch, Place::Event);
                for age in [fresh_for, keep_for].into_iter().flatten() {
                    self.value(age, Place::Age);
                }
                if *saved {
                    self.step(Some(Act::Save), None, fetch.span, place);
                }
            }
            StmtKind::On { event, body, .. } => self.on(event, body),
            StmtKind::Look(look) => self.look(&look.entries, Place::Draw),
            StmtKind::Set {
                to, value, handler, ..
            } => {
                self.value(value, place);
                if is_state(to, self.locals) {
                    self.step(Some(Act::Change), None, to.span, place);
                }
                self.value(to, place);
                if let Some(handler) = handler {
                    self.handler(Some(value), handler, place);
                }
            }
            StmtKind::Return(Some(value)) => self.value(value, place),
            StmtKind::Return(None) | StmtKind::Break | StmtKind::Continue => {}
            StmtKind::For { over, body, .. } => {
                self.value(over, place);
                self.block(body, place);
            }
            StmtKind::While { condition, body } => {
                self.value(condition, place);
                self.block(body, place);
            }
            StmtKind::Expr { value, handler } => {
                self.value(value, place);
                if let Some(handler) = handler {
                    self.handler(Some(value), handler, place);
                }
            }
        }
    }

    fn on(&mut self, event: &'t Event, body: &'t Block) {
        let mut place = Place::Event;
        if let Event::Value(value) = event {
            if let ExprKind::Call(call) = &value.kind
                && let Target::Decl(id) = call.to
                && self.c.decls[id].file == self.c.language
                && self.c.decls[id].name == "changed"
                && let Some(Some(Expr {
                    kind: ExprKind::Source { scope, inputs, .. },
                    ..
                })) = call.inputs.first()
            {
                if let Some(scope) = scope {
                    self.value(scope, Place::Wait);
                }
                for input in inputs.iter().flatten() {
                    self.value(input, Place::Wait);
                }
            } else {
                self.value(value, Place::Wait);
            }
            if matches!(&value.kind, ExprKind::Call(Call { to: Target::Decl(id), .. }) if *id == self.c.known.change)
            {
                place = Place::OnChange;
            }
        }
        self.function_body(body, place);
    }

    fn look(&mut self, entries: &'t [Entry], place: Place) {
        for entry in entries {
            match entry {
                Entry::Value(_, value) => self.value(value, place),
                Entry::When(_, entries) => self.look(entries, place),
            }
        }
    }

    /// A value that is worked out. A function in it is kept, and not called here.
    fn value(&mut self, value: &'t Expr, place: Place) {
        let span = value.span;
        match &value.kind {
            ExprKind::Call(call) => return self.call(value, call, place),
            // Only its name, for `Permission.ask`.
            ExprKind::Fn(Target::Effect(..)) if value.ty == Type::Text => {}
            // What a word makes is known to the engine, which runs its function later, as an event of its own. Any other one that gives
            // nothing may do as much, because whoever calls it needs a place for that.
            ExprKind::Small { .. } | ExprKind::Fn(_)
                if place == Place::Word || gives_nothing(&value.ty) =>
            {
                return self.later(value);
            }
            ExprKind::Small { .. } | ExprKind::Fn(_) => return self.function(value, Place::Kept),
            ExprKind::Local(id) if matches!(value.ty.open().0, Type::Fn(..)) => {
                if gives_nothing(&value.ty) && self.bound.contains_key(id) {
                    self.later(value);
                } else if self.bound.contains_key(id) {
                    self.function(value, Place::Kept);
                } else if let Some(at) = self.input(*id) {
                    self.unit.keeps.push((at, None));
                }
            }
            ExprKind::Local(id) => self.takes(*id, span),
            ExprKind::Decl(id, scope) => {
                if matches!(self.c.nodes[*id], Node::State(_)) {
                    self.step(Some(Act::Read), None, span, place);
                    if let Some(step) = self.unit.steps.last_mut() {
                        step.state = Some(*id);
                    }
                }
                if matches!(self.c.nodes[*id], Node::Let(_)) {
                    self.step(None, None, span, place);
                    if let Some(step) = self.unit.steps.last_mut() {
                        step.state = Some(*id);
                    }
                }
                if scope.is_none()
                    && self.c.decls[*id].member
                    && let Some(scope) = self.c.decls[*id].scope
                {
                    self.need(Need::Scope(scope), span);
                }
            }
            ExprKind::Source { of, scope, .. } => {
                self.step(Some(Act::Read), None, span, place);
                if scope.is_none()
                    && self.c.decls[*of].member
                    && let Some(scope) = self.c.decls[*of].scope
                {
                    self.need(Need::Scope(scope), span);
                }
            }
            ExprKind::ScopeInput(scope, _, of) => {
                self.step(Some(Act::Read), None, span, place);
                if of.is_none() {
                    self.need(Need::Scope(*scope), span);
                }
            }
            ExprKind::Current(_) => self.step(Some(Act::Read), None, span, place),
            _ => {}
        }
        in_expr(value, &mut |part| match part {
            Part::Expr(value) => self.value(value, place),
            Part::Block(block) => self.block(block, place),
        });
    }

    /// The place of an input of the function around this, whose locals start with its inputs.
    fn input(&self, id: LocalId) -> Option<usize> {
        let (DeclKind::Fn(function)
        | DeclKind::View(function)
        | DeclKind::Screen(function)
        | DeclKind::Behavior(function)) = &self.c.decls[self.id].kind
        else {
            return None;
        };
        (id < function.inputs.len()).then_some(id)
    }

    /// A function that runs later, as a part of an event. So it may do what an event may.
    fn later(&mut self, value: &'t Expr) {
        let calls = std::mem::take(&mut self.calls);
        let single = std::mem::replace(&mut self.single, false);
        let later = self.later.replace(vec![]);
        self.function(value, Place::Event);
        (self.calls, self.single, self.later) = (calls, single, later);
    }

    /// Notes what a function that runs later takes along.
    fn takes(&mut self, id: LocalId, span: Span) {
        let Type::Named(ty, _) = self.locals[id].ty else {
            return;
        };
        let given = self.locals[id].span;
        let from = |around: &Span| around.start <= given.start && given.end <= around.end;
        if self.later.as_ref().is_some_and(|it| !it.iter().any(from)) {
            self.unit.taken.push(Taken { span, ty });
        }
    }

    /// A call of a value whose type gives nothing. Nobody knows which function that is, so it counts as one that does all it may.
    fn anything(&mut self, span: Span, place: Place) {
        for act in [Act::Pause, Act::Wait, Act::Change] {
            self.step(Some(act), None, span, place);
        }
    }

    /// A function that is called, or may be called, at this place.
    fn function(&mut self, value: &'t Expr, place: Place) {
        match &value.kind {
            ExprKind::Small { body, .. } => {
                let small = std::mem::replace(&mut self.small, true);
                if let Some(around) = &mut self.later {
                    around.push(value.span);
                }
                self.function_body(body, place);
                if let Some(around) = &mut self.later {
                    around.pop();
                }
                self.small = small;
            }
            ExprKind::Fn(Target::Decl(id)) => self.reach(*id, value.span, place),
            ExprKind::Fn(Target::Effect(id, at)) => self.asks(*id, *at, value.span, place),
            ExprKind::Local(id) => {
                if let Some(bound) = self.bound.get(id).copied() {
                    return self.function(bound, place);
                }
                let nothing = gives_nothing(&value.ty);
                if let Some(at) = self.input(*id) {
                    // A kept function that calls this one keeps it too.
                    match place {
                        Place::IfKept(to, input) => {
                            self.unit.keeps.push((at, Some((to, input))));
                        }
                        Place::Event | Place::Kept => self.unit.keeps.push((at, None)),
                        _ => self.unit.runs.push((at, None)),
                    }
                }
                // For an input of a `fn` it counts at each call what the function there does.
                let is_fn = matches!(self.c.nodes[self.id], Node::Fn(_));
                let counts_there = is_fn && place == Place::Here && self.input(*id).is_some();
                if nothing && !counts_there {
                    self.anything(value.span, place);
                }
            }
            ExprKind::Some(of) | ExprKind::Open(of) => self.function(of, place),
            ExprKind::If {
                branches,
                otherwise,
            } => {
                for branch in branches {
                    match &branch.condition {
                        Condition::Is(value) | Condition::Let(_, value) => self.value(value, place),
                        Condition::Case(pattern, value) => {
                            self.value(value, place);
                            if let Some(test) = &pattern.test {
                                self.value(test, place);
                            }
                        }
                    }
                    self.function_block(&branch.body, place);
                }
                if let Some(block) = otherwise {
                    self.function_block(block, place);
                }
            }
            ExprKind::Match { value, arms } => {
                self.value(value, place);
                for arm in arms {
                    if let Some(test) = &arm.pattern.test {
                        self.value(test, place);
                    }
                    self.function_block(&arm.body, place);
                }
            }
            // It comes out of a value. What is kept there and gives a value only works something out.
            _ => {
                self.value(value, place);
                if gives_nothing(&value.ty) {
                    self.anything(value.span, place);
                }
            }
        }
    }

    fn function_block(&mut self, block: &'t Block, place: Place) {
        for statement in &block.statements {
            self.statement(statement, place);
        }
        if let Some(value) = &block.value {
            self.function(value, place);
        }
    }

    /// A function that gives nothing and goes to an input of a `fn`. That one calls it, keeps it, or does both.
    fn gives_away(&mut self, value: &'t Expr, to: (Id, usize), single: bool, place: Place) {
        let own = match &value.kind {
            ExprKind::Local(id) if !self.bound.contains_key(id) => self.input(*id),
            _ => None,
        };
        if let Some(own) = own {
            self.unit.runs.push((own, Some(to)));
            self.unit.keeps.push((own, Some(to)));
        }
        let runs = self.given.is_none_or(|it| it.runs.contains(&to));
        let keeps = self.given.is_none_or(|it| it.keeps.contains(&to));
        if runs && (own.is_none() || place != Place::Here) {
            let before = self.single;
            self.single |= single;
            self.function(value, place);
            self.single = before;
        }
        if keeps || !runs {
            self.value(value, place);
        }
    }

    /// A call of an effect.
    fn asks(&mut self, id: Id, at: usize, span: Span, place: Place) {
        self.unit.asks.push((id, at, span));
        if self.c.reads_now(id, at) {
            return self.step(Some(Act::Now), None, span, place);
        }
        if self.c.is_told(id, at) {
            return self.step(Some(Act::Tell), None, span, place);
        }
        self.step(Some(Act::Wait), None, span, place);
        self.step(Some(Act::Pause), None, span, place);
    }

    fn reach(&mut self, id: Id, span: Span, place: Place) {
        self.step(None, Some(id), span, place);
        if !matches!(self.c.nodes[id], Node::Screen(_)) {
            self.need(Need::Of(id), span);
        }
    }

    fn call(&mut self, value: &'t Expr, call: &'t Call, place: Place) {
        let span = value.span;
        self.calls.push(address(call));
        if let Some(scope) = &call.scope {
            self.value(scope, place);
        }
        match &call.to {
            Target::Decl(id) => self.call_decl(*id, call, span, place),
            Target::Effect(id, at) => {
                self.values(call, place);
                self.asks(*id, *at, span, place);
            }
            Target::Value(value) => {
                // Nobody knows what it does with a function that it gets, so that one has to be as good as one that is kept.
                for input in call.inputs.iter().flatten() {
                    self.value(input, place);
                }
                self.function(value, place);
            }
            Target::Scope(id, _) => {
                self.covered.push(*id);
                for input in call.inputs.iter().flatten() {
                    // The block that fills in sources runs right away.
                    if matches!(input.kind, ExprKind::Small { .. }) {
                        self.function(input, place);
                    } else {
                        self.value(input, place);
                    }
                }
                self.covered.pop();
                self.step(Some(Act::Change), None, span, place);
                self.step(Some(Act::Scope), None, span, place);
            }
            Target::Answer => {
                // The call that is answered doesn't happen here.
                if let Some(Some(with)) = call.inputs.get(1) {
                    if matches!(with.ty, Type::Fn(..)) {
                        let at_once = matches!(
                            call.inputs.first(),
                            Some(Some(Expr { kind: ExprKind::Fn(Target::Effect(id, at)), .. }))
                                if self.c.reads_now(*id, *at)
                        );
                        let place = if at_once { Place::AtOnce } else { Place::Event };
                        self.function(with, place);
                    } else {
                        self.value(with, place);
                    }
                }
                if let Some(Some(after)) = call.inputs.get(2) {
                    self.value(after, place);
                }
            }
            // Whoever runs the test counts how often these were read.
            Target::Calls => {
                if let Some(Some(of)) = call.inputs.first()
                    && let ExprKind::Fn(Target::Effect(id, at)) = &of.kind
                    && self.c.reads_now(*id, *at)
                {
                    self.step(Some(Act::Pause), None, span, place);
                }
            }
            // The test waits until all that comes of it is done.
            Target::Happen(..) => {
                self.values(call, place);
                self.step(Some(Act::Pause), None, span, place);
            }
            Target::Follows(..) | Target::SimErrors(..) | Target::SimEvent(..) => {
                self.values(call, place);
            }
            Target::Back => {
                self.values(call, place);
                self.step(Some(Act::Change), None, span, place);
                self.step(Some(Act::Scope), None, span, place);
            }
        }
        self.calls.pop();
    }

    /// Inputs of something that isn't a declaration with a body. Functions among them are called right there, as the block of
    /// `Camera.open` is.
    fn values(&mut self, call: &'t Call, place: Place) {
        for input in call.inputs.iter().flatten() {
            if matches!(input.ty.open().0, Type::Fn(..) | Type::View) {
                self.function(input, place);
            } else {
                self.value(input, place);
            }
        }
    }

    fn call_decl(&mut self, id: Id, call: &'t Call, span: Span, place: Place) {
        let c = self.c;
        let (DeclKind::Fn(function)
        | DeclKind::View(function)
        | DeclKind::Screen(function)
        | DeclKind::Behavior(function)) = &c.decls[id].kind
        else {
            return;
        };
        if let Some(Some(input)) = call.inputs.first() {
            if id == c.known.always {
                if !self.placed.contains(&address(call)) {
                    self.misplaced.push((self.unit.file, span));
                }
                let calls = std::mem::take(&mut self.calls);
                self.function(input, Place::End);
                self.calls = calls;
                return self.step(None, Some(id), span, place);
            }
            if id == c.known.wait_until {
                let first = self.unit.steps.len();
                self.value(input, Place::Until);
                let steps = first..self.unit.steps.len();
                let mut moves = false;
                each_expr(Part::Expr(input), &mut |value| {
                    moves |=
                        !matches!(value.kind, ExprKind::Decl(..)) && is_state(value, self.locals);
                });
                self.untils.push((self.id, steps, input.span, moves));
                return self.step(None, Some(id), span, place);
            }
        }
        let is_fn = matches!(c.nodes[id], Node::Fn(_));
        let is_word = function.kind == FnKind::Word;
        for (at, input) in call.inputs.iter().enumerate() {
            let Some(input) = input else { continue };
            let ty = function.inputs.get(at).map_or(&input.ty, |input| &input.ty);
            if *ty == Type::View {
                self.function(input, Place::Draw);
            } else if !matches!(ty.open().0, Type::Fn(..)) {
                self.value(input, place);
            } else if is_word {
                self.later(input);
            } else if gives_nothing(ty) {
                let own_event = id == c.known.own_event || id == c.known.earlier;
                if is_fn && !own_event {
                    self.gives_away(input, (id, at), function.kind == FnKind::Single, place);
                } else {
                    // It runs later, as an event of its own.
                    self.value(input, place);
                }
            } else {
                let single = self.single;
                self.single |= function.kind == FnKind::Single;
                self.function(input, place);
                self.single = single;
                // `() -> T` can be a function that gives nothing.
                if is_fn && !gives_nothing(&input.ty) {
                    self.function(input, Place::IfKept(id, at));
                }
            }
        }
        // A `T` that is nothing: inside, nobody sees that a `() -> T` in a value may do something.
        if call.of.contains(&Type::Nil) {
            let mut inputs = call.inputs.iter().flatten();
            if inputs.any(|input| c.holds_an_event(&input.ty)) {
                self.anything(span, place);
            }
        }
        for (_, value) in &call.looks {
            self.value(value, place);
        }
        if let Some(look) = &call.look {
            self.value(look, place);
        }
        if let Some(shared) = &call.shared {
            self.value(shared, place);
        }
        if let Some(mark) = &call.mark {
            self.value(mark, place);
        }
        if let Some(above_flights) = &call.above_flights {
            self.value(above_flights, place);
        }
        // `items.push(x)` changes what is before the dot.
        if c.decls[id].file == c.language && function.result == Type::Nil && is_fn {
            let first = function.inputs.first();
            if first.is_some_and(|input| matches!(input.ty, Type::List(_) | Type::Map(..)))
                && let Some(Some(items)) = call.inputs.first()
            {
                if is_state(items, self.locals) {
                    self.step(Some(Act::Change), None, span, place);
                }
                return;
            }
        }
        if !call.of.is_empty() && self.c.is_kept_alone_for(id, &call.of) {
            self.step(Some(Act::Save), None, span, place);
        }
        if !(place == Place::Always
            && c.decls[id].file == c.language
            && c.decls[id].name == "check")
        {
            self.step(None, Some(id), span, place);
        }
        if call.scope.is_none() && !matches!(c.nodes[id], Node::Screen(_)) {
            self.need(Need::Of(id), span);
        }
    }

    /// Everything of one declaration.
    fn decl(&mut self, decl: &'t Decl) {
        self.whole(decl);
        // What a word makes is known to the engine, which runs its function later.
        if matches!(&decl.kind, DeclKind::Fn(it) if it.kind == FnKind::Word) {
            self.unit.keeps.clear();
        }
    }

    fn whole(&mut self, decl: &'t Decl) {
        let one = |c: &mut Self, body: &'t Option<Body>, place| {
            if let Some(body) = body {
                c.body(body, place);
            }
        };
        match &decl.kind {
            DeclKind::Let(value) => self.body(&value.body, Place::Let),
            DeclKind::State { value, restart, .. } => {
                self.body(&value.body, Place::First);
                self.unit.first = self.unit.steps.len();
                // It's looked at again after each change.
                one(self, restart, Place::Again);
            }
            DeclKind::Source {
                inputs,
                fetch,
                fresh_for,
                keep_for,
                ..
            } => {
                self.defaults(inputs);
                self.body(fetch, Place::Event);
                one(self, fresh_for, Place::Age);
                one(self, keep_for, Place::Age);
            }
            DeclKind::Scope { inputs, .. } => self.defaults(inputs),
            DeclKind::Record { fields, .. } => self.defaults(fields),
            DeclKind::Effect { inputs, calls } => {
                self.defaults(inputs);
                for call in calls {
                    if let EffectKind::Call { inputs, .. } = &call.kind {
                        self.defaults(inputs);
                    }
                }
            }
            DeclKind::Fn(function) => {
                self.defaults(&function.inputs);
                // These have no body, but what they give changes with the language.
                let language = decl.file == self.c.language && function.body.is_none();
                if language && ["tr", "show"].contains(&&*decl.name) {
                    self.step(Some(Act::Read), None, decl.span, Place::Here);
                }
                let word = function.kind == FnKind::Word;
                self.single = function.kind == FnKind::Single;
                one(
                    self,
                    &function.body,
                    match self.c.nodes[self.id] {
                        _ if word => Place::Word,
                        _ if function.kind == FnKind::Worker => Place::Worker,
                        _ if function.kind == FnKind::Rule => Place::Rule,
                        _ if function.kind == FnKind::RuleText => Place::RuleText,
                        Node::Turn(..) => Place::Turn,
                        _ => Place::Here,
                    },
                );
                if let Some(maker) = function.maker {
                    self.step(
                        None,
                        Some(maker),
                        self.c.maker_of(self.id).map_or(decl.span, |it| it.span),
                        Place::Build,
                    );
                }
                // It does what each one that was made for a type does.
                for made in self.c.made_from(self.id) {
                    self.step(None, Some(made), decl.span, Place::Here);
                }
                // Whoever calls it waits for its run, also when that waits for nothing.
                if self.single {
                    self.step(Some(Act::Pause), None, decl.span, Place::Here);
                }
                if function.kind == FnKind::Worker {
                    self.step(Some(Act::Pause), None, decl.span, Place::Here);
                    self.step(Some(Act::Wait), None, decl.span, Place::Here);
                }
            }
            DeclKind::Screen(function)
            | DeclKind::View(function)
            | DeclKind::Behavior(function) => {
                if let Some((panel, span)) = function.over {
                    self.reach(panel, span, Place::Draw);
                }
                self.defaults(&function.inputs);
                one(self, &function.body, Place::Draw);
            }
            DeclKind::Theme { values, looks, .. } => {
                for value in values {
                    self.body(&value.value, Place::Theme);
                }
                for look in looks {
                    self.locals = &[];
                    self.look(&look.entries, Place::Theme);
                }
            }
            DeclKind::Look(look) => self.look(&look.entries, Place::Theme),
            DeclKind::On(on) => {
                self.locals = &on.body.locals;
                self.on(&on.event, &on.body.block);
            }
            DeclKind::Test(body) => self.body(body, Place::Event),
            DeclKind::Always(body) => self.body(body, Place::Always),
            DeclKind::Word(value) => self.body(&value.body, Place::Build),
            DeclKind::Needs { inputs, .. } => {
                for body in inputs {
                    one(self, body, Place::Build);
                }
            }
            DeclKind::New(_)
            | DeclKind::Handle(_)
            | DeclKind::Enum { .. }
            | DeclKind::Answer { .. }
            | DeclKind::Idle
            | DeclKind::StandIn { .. } => {}
        }
    }

    fn defaults(&mut self, inputs: &'t [Input]) {
        for input in inputs {
            if let Some(body) = input.default.get() {
                self.body(body, Place::Default);
            }
        }
    }
}

/// A function of this type may do what an event may: change state, pause and use effects. Any other one only works something out.
pub(super) fn gives_nothing(ty: &Type) -> bool {
    match ty.open().0 {
        Type::Fn(_, result) => match &**result {
            Type::OrError(of, _) => **of == Type::Nil,
            result => *result == Type::Nil,
        },
        _ => false,
    }
}

impl Checker<'_> {
    /// Whether a value of this type, which is no function itself, can have one in it that gives nothing.
    fn holds_an_event(&self, ty: &Type) -> bool {
        let (mut left, mut seen) = (vec![ty.clone()], HashSet::new());
        let mut first = true;
        while let Some(ty) = left.pop() {
            if gives_nothing(&ty) && !std::mem::take(&mut first) {
                return true;
            }
            first = false;
            match &ty {
                Type::List(of) | Type::Maybe(of) | Type::Private(of) | Type::Map(_, of) => {
                    left.push((**of).clone());
                }
                Type::Named(id, of) if seen.insert(*id) => {
                    left.extend(of.iter().cloned());
                    match &self.decls[*id].kind {
                        DeclKind::Record { fields, .. } => {
                            left.extend(fields.iter().map(|it| it.ty.fill(*id, of)));
                        }
                        DeclKind::Enum { cases, .. } => {
                            let values = cases.iter().flat_map(|case| &case.values);
                            left.extend(values.map(|(_, ty)| ty.fill(*id, of)));
                        }
                        _ => {}
                    }
                }
                _ => {}
            }
        }
        false
    }

    /// Works out what this function does, also when not all bodies were checked. Those that it reaches are checked now.
    pub fn does_alone(&mut self, id: Id) {
        let units = self.decls.iter().map(|it| Unit {
            file: it.file,
            ..Unit::default()
        });
        let mut units: Vec<Unit> = units.collect();
        let (mut left, mut seen) = (vec![id], HashSet::from([id]));
        while let Some(at) = left.pop() {
            self.body(at);
            let mut scan = Scan::new(self, at);
            scan.decl(&self.decls[at]);
            let unit = scan.unit;
            left.extend(
                unit.steps
                    .iter()
                    .filter_map(|it| it.to)
                    .filter(|it| seen.insert(*it)),
            );
            units[at] = unit;
        }
        self.acts = Acts::of(units);
        let (pauses, changes) = (self.does(id, Act::Pause), self.does(id, Act::Change));
        if let DeclKind::Fn(function) = &mut self.decls[id].kind {
            function.does.pauses = pauses;
            function.does.changes = changes;
        }
    }

    /// What each `fn` does with the functions that it gets. The others don't matter for that.
    fn what_is_given(&self) -> Given {
        let takes_one = |id: &Id| match &self.decls[*id].kind {
            DeclKind::Fn(it) => {
                let mut inputs = it.inputs.iter();
                inputs.any(|it| matches!(it.ty.open().0, Type::Fn(..)))
            }
            _ => false,
        };
        let units: Vec<(Id, Unit)> = (0..self.decls.len())
            .filter(takes_one)
            .map(|id| {
                let mut scan = Scan::new(self, id);
                scan.decl(&self.decls[id]);
                (id, scan.unit)
            })
            .collect();
        Given::of(units.iter().map(|(id, unit)| (*id, unit)))
    }

    pub(super) fn what_it_does(&mut self) {
        let mut undone = vec![];
        let mut unsaid = vec![];
        let (mut misplaced, mut untils) = (vec![], vec![]);
        let mut units = vec![];
        let given = self.what_is_given();
        for id in 0..self.decls.len() {
            let mut scan = Scan::new(self, id);
            scan.given = Some(&given);
            scan.decl(&self.decls[id]);
            undone.extend(scan.undone);
            unsaid.extend(scan.unsaid);
            misplaced.extend(scan.misplaced);
            untils.extend(scan.untils);
            units.push(scan.unit);
        }
        self.acts = Acts::of(units);
        self.forbidden();
        self.undone_for_others(unsaid);
        self.ends_and_waits(misplaced, untils);
        self.wait_circles();
        self.scopes_needed();
        let does = self.does_of_calls();
        for (call, file, span) in undone {
            if !does.get(&call).is_some_and(|does| does.pauses) {
                let name = self.texts[file][span.start..span.end]
                    .split('(')
                    .next()
                    .unwrap_or("")
                    .to_string();
                self.error_in(
                    file,
                    "E043",
                    span,
                    format!(
                        "`{name}` never uses an effect, so there is nothing to wait for and to undo"
                    ),
                    "write `else err { }` and say what happens then",
                );
            }
        }
        self.answered_can_pause();
        self.stand_ins_wait();
        self.saved_in_rows();
        self.same_drag();
        self.drawn_by_behaviors();
        self.pieces();
        self.selectable_private();
        self.taps_in_scrolls();
        self.held_twice();
        self.only_dragged();
        for id in 0..self.decls.len() {
            let own = Does {
                pauses: self.does(id, Act::Pause),
                changes: self.does(id, Act::Change),
                ..Does::default()
            };
            let mut kind = std::mem::replace(&mut self.decls[id].kind, DeclKind::New(Type::Nil));
            if let DeclKind::Fn(function) = &mut kind {
                function.does = Does {
                    fails: function.does.fails,
                    ..own
                };
            }
            each_body(&mut kind, &mut |body| {
                each_expr_mut(PartMut::Block(&mut body.block), &mut |value| {
                    if let ExprKind::Call(call) = &mut value.kind
                        && let Some(does) = does.get(&address(call))
                    {
                        call.does = Does {
                            fails: call.does.fails,
                            ..*does
                        };
                    }
                });
            });
            self.decls[id].kind = kind;
        }
    }

    pub(super) fn does(&self, id: Id, act: Act) -> bool {
        self.acts.far.contains_key(&(id, act))
    }

    /// What every call does, by its address.
    fn does_of_calls(&self) -> HashMap<usize, Does> {
        let mut all: HashMap<usize, Does> = HashMap::new();
        for step in self.acts.units.iter().flat_map(|unit| &unit.steps) {
            let has = |act| step.act == Some(act) || step.to.is_some_and(|to| self.does(to, act));
            for call in &step.calls {
                let does = all.entry(*call).or_default();
                does.pauses |= has(Act::Pause);
                does.changes |= has(Act::Change);
            }
        }
        all
    }

    // What isn't allowed.

    fn forbidden(&mut self) {
        let keeps = &self.acts.given.keeps;
        let mut found = vec![];
        for unit in &self.acts.units {
            // The language is right about itself, and in it empty bodies do the work.
            if unit.file == self.language {
                continue;
            }
            let mut seen = HashSet::new();
            for step in &unit.steps {
                if let Place::IfKept(id, at) = step.place
                    && !keeps.contains(&(id, at))
                {
                    continue;
                }
                let act = ACTS.into_iter().find(|&act| {
                    let has = step.act == Some(act) || step.to.is_some_and(|to| self.does(to, act));
                    has && step.place.forbids(act)
                });
                if let Some(act) = act
                    && seen.insert(step.span)
                {
                    found.push((
                        step.file,
                        step.span,
                        step.name.clone(),
                        step.to,
                        step.place,
                        act,
                        None,
                    ));
                }
            }
        }
        // One error for a place is enough.
        let mut told = found.iter().map(|it| (it.0, it.1)).collect();
        for (step, act, worker) in self.kept_for_workers(keeps, &mut told) {
            let name = step.name.clone();
            found.push((
                step.file,
                step.span,
                name,
                step.to,
                Place::Worker,
                act,
                Some(worker),
            ));
        }
        for (file, span, name, to, place, act, worker) in found {
            let code = match (place, act) {
                (Place::Draw, Act::Pause) => "E050",
                (Place::Draw, _) => "E052",
                (Place::Word, _) => "E054",
                (_, Act::Read) => "E055",
                (_, Act::Pause) => "E051",
                _ => "E053",
            };
            let does = match (act, to) {
                (Act::Pause | Act::Wait, _) => "may pause",
                (Act::Change, Some(_)) => "changes state",
                (Act::Change, None) => "is state that changes here",
                (Act::Scope, _) => "changes a scope or screen",
                (Act::Tell, _) => "tells a plugin something",
                (Act::Now, _) => "reads the clock or a random number",
                (Act::Undo, _) => "ends the whole event",
                _ if to.is_some() => "uses state",
                _ => "is state",
            };
            let message = match act {
                Act::Change if to.is_none() => format!("`{name}` can't change {}", place.shown()),
                _ => format!("`{name}` {does}, so it can't be used {}", place.shown()),
            };
            let mut notes = to.map_or(vec![], |to| self.way_to(to, act));
            if let Some(worker) = worker {
                let name = &self.decls[worker].name;
                notes.push(Note {
                    file: self.decls[worker].file,
                    span: self.decls[worker].span,
                    message: format!("`{name}` may call the function that this is in"),
                });
            }
            let number_show = to.is_some_and(|id| {
                let decl = &self.decls[id];
                decl.file == self.language
                    && decl.name == "show"
                    && matches!(
                        &decl.kind,
                        DeclKind::Fn(f) if matches!(
                            f.inputs.first().map(|it| &it.ty),
                            Some(Type::Int | Type::Num)
                        )
                    )
            });
            let fix = if code == "E055" && number_show {
                "write `.fixed(..)` instead, because `show` follows the phone's language"
            } else {
                place.fix(act)
            };
            self.error_in(file, code, span, message, fix).notes = notes;
        }
    }

    /// A kept function that gives a value may use state, since it's called while drawing or in an event. A worker gets to it through what it
    /// calls and each `let` of a file, and nobody knows which one it calls. So all of them have to be as good as the worker itself.
    fn kept_for_workers(
        &self,
        keeps: &HashSet<(Id, usize)>,
        told: &mut HashSet<(usize, Span)>,
    ) -> Vec<(&Step, Act, Id)> {
        let is_worker =
            |&id: &Id| matches!(self.nodes[id], Node::Fn(it) if it.kind == FnKind::Worker);
        let mut found = vec![];
        for worker in (0..self.decls.len()).filter(is_worker) {
            let (mut seen, mut left) = (HashSet::from([worker]), vec![worker]);
            while let Some(id) = left.pop() {
                let unit = &self.acts.units[id];
                // It can call no function that gives nothing.
                let runs = |it: &&Step| !matches!(it.place, Place::Build | Place::Event);
                for step in unit.steps.iter().filter(runs) {
                    let value = (step.state).filter(|&it| matches!(self.nodes[it], Node::Let(_)));
                    let next = step.to.into_iter().chain(value);
                    left.extend(next.filter(|&it| seen.insert(it)));
                    let is_kept = match step.place {
                        Place::Kept => true,
                        Place::IfKept(id, at) => keeps.contains(&(id, at)),
                        _ => false,
                    };
                    if !is_kept || unit.file == self.language {
                        continue;
                    }
                    let act = ACTS.into_iter().find(|&act| {
                        let has =
                            step.act == Some(act) || step.to.is_some_and(|to| self.does(to, act));
                        has && Place::Worker.forbids(act)
                    });
                    if let Some(act) = act
                        && told.insert((step.file, step.span))
                    {
                        found.push((step, act, worker));
                    }
                }
            }
        }
        found
    }

    /// The calls from a function to the nearest place that pauses or changes state.
    pub(super) fn way_to(&self, from: Id, act: Act) -> Vec<Note> {
        let mut notes = vec![];
        let mut next = Some(from);
        while let Some(id) = next.take() {
            let unit = &self.acts.units[id];
            // What the language does inside is no news.
            if unit.file == self.language {
                break;
            }
            let Some(left) = self.acts.far.get(&(id, act)) else {
                break;
            };
            let name = self.decls[id].name.clone();
            let step = unit
                .steps
                .iter()
                .filter(|step| counts(step, act))
                .find(|step| match step.to {
                    Some(to) => self
                        .acts
                        .far
                        .get(&(to, act))
                        .is_some_and(|far| far + 1 == *left),
                    None => step.act == Some(act) && *left == 0,
                });
            let Some(step) = step else { break };
            let ends = step
                .to
                .is_none_or(|to| self.acts.units[to].file == self.language);
            let message = match (act, ends) {
                _ if self.maker_of(id).is_some() => {
                    let file = step
                        .to
                        .map_or(self.decls[id].file, |to| self.decls[to].file);
                    format!("`{}` was made for it", self.files[file].name)
                }
                (Act::Pause, _) if step.span == self.decls[id].span => {
                    let kind = match self.nodes[id] {
                        Node::Fn(it) if it.kind == FnKind::Worker => "worker",
                        _ => "single",
                    };
                    format!("`{name}` is a `{kind} fn`, so whoever calls it waits for its run")
                }
                (Act::Pause | Act::Wait, true) => {
                    format!("`{name}` pauses here, at `{}`", step.name)
                }
                (Act::Change, true) => format!("`{name}` changes state here, at `{}`", step.name),
                (Act::Scope, true) => {
                    format!(
                        "`{name}` changes a scope or screen here, at `{}`",
                        step.name
                    )
                }
                (Act::Tell, true) => {
                    format!("`{name}` tells a plugin something here, at `{}`", step.name)
                }
                (Act::Now, true) => {
                    format!(
                        "`{name}` reads the clock or a random number here, at `{}`",
                        step.name
                    )
                }
                (Act::Read, true) => format!("`{name}` uses the state `{}` here", step.name),
                (Act::Save, true) => format!("`{name}` keeps a `saved` value here"),
                (Act::Undo, true) => format!("`{name}` ends the whole event here"),
                (_, false) => format!("`{name}` calls `{}` here", step.name),
            };
            notes.push(Note {
                file: step.file,
                span: step.span,
                message,
            });
            next = step.to;
        }
        notes
    }

    /// Where a function is used that forbids pausing, when there is such a place.
    pub fn why_not(&self, id: Id) -> Option<&'static str> {
        let mut seen = HashSet::from([id]);
        let mut now = vec![id];
        while let Some(id) = now.pop() {
            for (caller, unit) in self.acts.units.iter().enumerate() {
                for step in unit.steps.iter().filter(|step| step.to == Some(id)) {
                    if step.place.forbids(Act::Pause) && !matches!(step.place, Place::IfKept(..)) {
                        return Some(step.place.shown());
                    }
                    if step.place == Place::Here && seen.insert(caller) {
                        now.push(caller);
                    }
                }
            }
        }
        None
    }

    // Scopes.

    fn scopes_needed(&mut self) {
        let mut needed: HashMap<Id, Vec<Id>> = HashMap::new();
        for id in 0..self.decls.len() {
            // A function without `pub` that doesn't say so takes on what it uses.
            if let (Some(scope), Node::Fn(_) | Node::View(_) | Node::Built(..)) =
                (self.decls[id].scope, self.nodes[id])
            {
                needed.insert(id, vec![scope]);
            }
        }
        let worked_out = |c: &Self, id: Id| {
            matches!(c.nodes[id], Node::Fn(it) if it.kind != FnKind::Worker)
                && !c.decls[id].public
                && c.decls[id].scope.is_none()
        };
        let mut errors = vec![];
        loop {
            let mut more = false;
            errors.clear();
            for (id, unit) in self.acts.units.iter().enumerate() {
                let around = self.scopes_around(self.decls[id].scope);
                for need in &unit.needs {
                    let scopes = match need.need {
                        Need::Scope(scope) => vec![scope],
                        Need::Of(to) => needed.get(&to).cloned().unwrap_or_default(),
                    };
                    for scope in scopes {
                        let covered = need
                            .covered
                            .iter()
                            .any(|&c| self.scopes_around(Some(c)).contains(&scope));
                        if around.contains(&scope) || covered {
                            continue;
                        }
                        if worked_out(self, id) {
                            let all = needed.entry(id).or_default();
                            if !all.contains(&scope) {
                                all.push(scope);
                                more = true;
                            }
                        } else {
                            errors.push((id, need.name.clone(), need.span, scope));
                        }
                    }
                }
            }
            if !more {
                break;
            }
        }
        for (id, name, span, scope) in errors {
            let file = self.decls[id].file;
            let shown = self.within(id, |c| c.path_of(scope));
            let can_say = matches!(
                self.nodes[id],
                Node::Fn(it) if it.kind != FnKind::Worker
            ) || matches!(self.nodes[id], Node::Screen(_) | Node::View(_));
            let fix = match (can_say, self.decls[id].scope) {
                (true, None) => {
                    format!(
                        "write `in {shown}` before the `{{` of `{}`",
                        self.decls[id].name
                    )
                }
                _ => {
                    format!("ask for the open one: `if let one = {shown}.current {{ one.{name} }}`")
                }
            };
            self.error_in(
                file,
                "E060",
                span,
                format!("`{name}` works only in the scope `{shown}`"),
                fix,
            );
        }
        for (id, scopes) in needed {
            if self.decls[id].scope.is_none() {
                // The one inside the others.
                let inner = scopes
                    .iter()
                    .copied()
                    .max_by_key(|&scope| self.scopes_around(Some(scope)).len());
                self.decls[id].scope = inner;
            }
        }
    }

    // Undo and circles.

    fn is_single(&self, id: Id) -> bool {
        matches!(self.nodes[id], Node::Fn(it) if it.kind == FnKind::Single)
    }

    /// Others can wait for a `single fn`, so it may not end the whole event, and it has to say what went wrong.
    fn undone_for_others(&mut self, unsaid: Vec<(usize, Span, bool)>) {
        let mut found = vec![];
        for unit in &self.acts.units {
            for step in unit.steps.iter().filter(|step| step.single) {
                let undoes = step.to.is_some_and(|to| self.does(to, Act::Undo));
                if undoes || step.act == Some(Act::Undo) {
                    let notes = step.to.map_or(vec![], |to| self.way_to(to, Act::Undo));
                    found.push((step.file, step.span, step.name.clone(), step.to, notes));
                }
            }
        }
        for (file, span, name, to, notes) in found {
            let message = match to {
                Some(_) => format!(
                    "`{name}` can end the whole event with `else undo`, but others can wait for this `single fn`"
                ),
                None => "`else undo` ends the whole event here, but others can wait for this `single fn`".into(),
            };
            self.error_in(
                file,
                "E047",
                span,
                message,
                "write `else fail` there, and `else undo` in the `single fn` itself",
            )
            .notes = notes;
        }

        for (file, span, fails) in unsaid {
            let (message, fix) = if fails {
                (
                    "`else undo` hands the error on to those that wait for this `single fn`, but it's another kind of error",
                    "give the kind of error a case that holds it, such as `Other(Error)`",
                )
            } else {
                (
                    "Others can wait for this `single fn`, and `else undo` has no way to tell them that it failed",
                    "write a `!` after its result, or `-> nil!` when it has none",
                )
            };
            self.error_in(file, "E048", span, message, fix);
        }
    }

    /// Where an `always` can't stand, and a condition that stays as it is while somebody waits for it.
    fn ends_and_waits(
        &mut self,
        misplaced: Vec<(usize, Span)>,
        untils: Vec<(Id, std::ops::Range<usize>, Span, bool)>,
    ) {
        for (file, span) in misplaced {
            self.error_in(
                file,
                "E103",
                span,
                "`always` runs when a function ends, so it stands right in the body of one",
                "write it before the `if` or the loop, or move that part into a function of its own",
            );
        }
        for (id, steps, span, moves) in untils {
            let unit = &self.acts.units[id];
            let reads = unit.steps[steps].iter().any(|step| {
                step.act == Some(Act::Read) || step.to.is_some_and(|to| self.does(to, Act::Read))
            });
            let file = unit.file;
            if !moves && !reads {
                self.error_in(
                    file,
                    "E104",
                    span,
                    "This stays as it is while the function waits, because it uses no state",
                    "wait for a `state`, such as `wait(until: running < 3)`, or for some time with `wait(300ms)`",
                );
            }
        }
    }

    /// A `single fn` that waits for itself would wait for ever, and a first value that needs itself is never there.
    fn wait_circles(&mut self) {
        let mut found = vec![];
        for id in 0..self.decls.len() {
            let name = &self.decls[id].name;
            if self.is_single(id)
                && let Some(way) = self.way_back(id, |_, step| step.to)
            {
                found.push((
                    way,
                    "E049",
                    format!("`{name}` would wait for itself, because it never runs twice at once"),
                    "leave out this call, or put what both need into a plain `fn`",
                ));
            }
            let (message, fix) = match self.nodes[id] {
                Node::State(_) => (
                    format!("The first value of `{name}` needs `{name}` itself"),
                    "start with a plain value, and set it in an event",
                ),
                Node::Let(_) => (
                    format!("The value of `{name}` needs `{name}` itself"),
                    "work one of them out without the other",
                ),
                _ => continue,
            };
            if let Some(way) = self.way_back(id, |_, step| step.to.or(step.state)) {
                found.push((way, "E056", message, fix));
            }
        }
        // Each circle once, and not for each one that is in it.
        let mut seen: HashSet<(usize, Span)> = HashSet::new();
        for (way, code, message, fix) in found {
            let new = way
                .iter()
                .all(|note| !seen.contains(&(note.file, note.span)));
            seen.extend(way.iter().map(|note| (note.file, note.span)));
            let mut way = way.into_iter();
            if let Some(first) = way.next().filter(|_| new) {
                self.error_in(first.file, code, first.span, message, fix)
                    .notes = way.collect();
            }
        }
    }

    /// The shortest way from what a declaration does itself back to it.
    fn way_back(&self, start: Id, next: impl Fn(&Self, &Step) -> Option<Id>) -> Option<Vec<Note>> {
        let mut from: HashMap<Id, (Id, &Step)> = HashMap::new();
        let mut now = VecDeque::from([start]);
        while let Some(id) = now.pop_front() {
            let unit = &self.acts.units[id];
            let steps = match self.nodes[id] {
                Node::State(_) => &unit.steps[..unit.first],
                _ => &unit.steps[..],
            };
            let runs = |step: &&Step| matches!(step.place, Place::Here | Place::First | Place::Let);
            for step in steps.iter().filter(runs) {
                let Some(to) = next(self, step) else { continue };
                if from.contains_key(&to) {
                    continue;
                }
                from.insert(to, (id, step));
                now.push_back(to);
                if to != start {
                    continue;
                }
                let (mut way, mut at) = (vec![], start);
                loop {
                    let (id, step) = from[&at];
                    let does = if step.to.is_some() { "calls" } else { "uses" };
                    way.push(Note {
                        file: step.file,
                        span: step.span,
                        message: format!("`{}` {does} `{}` here", self.decls[id].name, step.name),
                    });
                    at = id;
                    if at == start {
                        way.reverse();
                        return Some(way);
                    }
                }
            }
        }
        None
    }

    // Checks that need to know what a function does.

    fn answered_can_pause(&mut self) {
        for (id, file, span) in std::mem::take(&mut self.answered) {
            if self.does(id, Act::Pause) {
                continue;
            }
            let name = self.decls[id].name.clone();
            self.error_in(
                file,
                "E081",
                span,
                format!("`{name}` never pauses, so a test can't answer for it"),
                "call it as it is, or answer the effect that it depends on",
            );
        }
    }

    /// Nobody waits for what is only told, also not in a test.
    fn stand_ins_wait(&mut self) {
        let mut found = vec![];
        for decl in &self.decls {
            let DeclKind::StandIn { effect, parts } = &decl.kind else {
                continue;
            };
            let DeclKind::Effect { calls, .. } = &self.decls[*effect].kind else {
                continue;
            };
            for (call, part) in calls.iter().zip(parts) {
                let told = matches!(call.kind, EffectKind::Call { told: true, .. });
                if let (true, &Some(part)) = (told, part)
                    && self.does(part, Act::Pause)
                {
                    found.push(part);
                }
            }
        }
        for id in found {
            let (decl, notes) = (&self.decls[id], self.way_to(id, Act::Pause));
            let (file, span) = (decl.file, decl.span);
            let message = format!("Nobody waits for `{}`, so it can't pause", decl.name);
            let fix = "do what takes no time here, or give the function of the effect a result";
            self.error_in(file, "E087", span, message, fix).notes = notes;
        }
    }

    fn saved_in_rows(&mut self) {
        for (id, of, file, span) in std::mem::take(&mut self.rows) {
            let direct = !of.is_empty() && self.is_kept_alone_for(id, &of);
            if !direct && !self.does(id, Act::Save) {
                continue;
            }
            let name = self.decls[id].name.clone();
            let notes = if direct {
                vec![]
            } else {
                self.way_to(id, Act::Save)
            };
            self.error_in(
                file,
                "E073",
                span,
                format!("`{name}` keeps a `saved` value, but none of its inputs has a `key` to keep it by, so all rows would share it"),
                "give it the record of the row, with `key` before the field that tells the records apart, or write `key` before an input",
            )
            .notes = notes;
        }
    }

    /// A behaviour adds to the part around it. A part of its own would lie next to what is in there, or anywhere.
    fn drawn_by_behaviors(&mut self) {
        let mut found = vec![];
        for decl in &self.decls {
            let DeclKind::Behavior(function) = &decl.kind else {
                continue;
            };
            let Some(body) = &function.body else { continue };
            each_expr(Part::Block(&body.block), &mut |value| {
                if let ExprKind::Call(call) = &value.kind
                    && let Target::Decl(to) = call.to
                    && matches!(self.decls[to].kind, DeclKind::View(_))
                    && !(self.decls[to].file == self.language
                        && [
                            "tap",
                            "tap_at",
                            "touch",
                            "tap_twice",
                            "hold",
                            "says",
                            "action",
                            "carry",
                            "takes",
                            "strokes",
                            "in_sight",
                            "clipped",
                        ]
                        .contains(&&*self.decls[to].name))
                {
                    found.push((decl.file, value.span, self.decls[to].name.clone()));
                }
            });
        }
        for (file, span, name) in found {
            self.error_in(
                file,
                "E071",
                span,
                format!("`{name}` draws something, and a behaviour draws nothing"),
                "make it a `view`, or draw this in the part that the behaviour is in",
            );
        }
    }

    /// A paragraph is one text, so nothing else has a place in it.
    fn pieces(&mut self) {
        let mut found = vec![];
        for decl in &self.decls {
            let (DeclKind::View(function) | DeclKind::Screen(function)) = &decl.kind else {
                continue;
            };
            let Some(body) = &function.body else { continue };
            let own = |to: Id, names: &[&str]| {
                self.decls[to].file == self.language && names.contains(&&*self.decls[to].name)
            };
            each_call(&body.block, &mut |call, _| {
                let (Target::Decl(to), Some(Some(inside))) = (&call.to, call.inputs.last()) else {
                    return;
                };
                if !own(*to, &["paragraph"]) {
                    return;
                }
                each_expr(Part::Expr(inside), &mut |value| {
                    let ExprKind::Call(call) = &value.kind else {
                        return;
                    };
                    let name = match &call.to {
                        Target::Decl(to) if own(*to, &["text", "link", "icon", "image"]) => return,
                        Target::Decl(to) => format!("`{}`", self.decls[*to].name),
                        _ => "This".into(),
                    };
                    if value.ty == Type::View {
                        found.push((decl.file, value.span, name));
                    }
                });
            });
        }
        for (file, span, name) in found {
            self.error_in(
                file,
                "E071",
                span,
                format!("{name} doesn't go into a `paragraph`"),
                "write only `text`, `link`, `icon` and `image` in it, and put this next to it",
            );
        }
    }

    /// A `private` value can't be marked and copied from the screen.
    fn selectable_private(&mut self) {
        let mut found = vec![];
        for decl in &self.decls {
            let (DeclKind::View(function) | DeclKind::Screen(function)) = &decl.kind else {
                continue;
            };
            let Some(body) = &function.body else { continue };
            let own = |to: Id, names: &[&str]| {
                self.decls[to].file == self.language && names.contains(&&*self.decls[to].name)
            };
            let may_be_selectable = |given: Option<&Expr>| {
                !matches!(
                    given,
                    None | Some(Expr {
                        kind: ExprKind::Bool(false),
                        ..
                    })
                )
            };
            each_call(&body.block, &mut |call, _| {
                let Target::Decl(to) = call.to else { return };
                if own(to, &["text"]) {
                    let selectable = call.inputs.get(2).and_then(Option::as_ref);
                    let value = call.inputs.first().and_then(Option::as_ref);
                    if may_be_selectable(selectable)
                        && let Some(value) = value
                        && self.private_part(&value.ty).is_some()
                        && !self.plain.contains(&(decl.file, value.span))
                    {
                        found.push((decl.file, value.span, "text"));
                    }
                } else if own(to, &["paragraph"]) {
                    let selectable = call.inputs.first().and_then(Option::as_ref);
                    let inside = call.inputs.last().and_then(Option::as_ref);
                    if may_be_selectable(selectable)
                        && let Some(inside) = inside
                    {
                        each_expr(Part::Expr(inside), &mut |value| {
                            let ExprKind::Call(piece) = &value.kind else {
                                return;
                            };
                            for input in piece.inputs.iter().flatten() {
                                if self.private_part(&input.ty).is_some()
                                    && !self.plain.contains(&(decl.file, input.span))
                                {
                                    found.push((decl.file, input.span, "paragraph"));
                                    break;
                                }
                            }
                        });
                    }
                }
            });
        }
        for (file, span, what) in found {
            self.error_in(
                file,
                "E071",
                span,
                format!("A `private` value can't be shown in a `selectable` {what}"),
                "leave `selectable` out, or show a value that isn't `private`",
            );
        }
    }

    /// What scrolls takes no taps itself, because the finger that begins one can also be about to scroll.
    fn taps_in_scrolls(&mut self) {
        let mut found = vec![];
        for decl in &self.decls {
            let (DeclKind::View(function) | DeclKind::Screen(function)) = &decl.kind else {
                continue;
            };
            let Some(body) = &function.body else { continue };
            let own = |to: Id, names: &[&str]| {
                self.decls[to].file == self.language && names.contains(&&*self.decls[to].name)
            };
            each_call(&body.block, &mut |call, _| {
                let (Target::Decl(to), Some(Some(inside))) = (&call.to, call.inputs.last()) else {
                    return;
                };
                if !own(*to, &["scroll"]) {
                    return;
                }
                each_direct(Part::Expr(inside), &mut |call, span| {
                    if let Target::Decl(to) = call.to
                        && own(
                            to,
                            &[
                                "tap",
                                "tap_at",
                                "touch",
                                "tap_twice",
                                "hold",
                                "action",
                                "carry",
                                "takes",
                                "strokes",
                            ],
                        )
                    {
                        found.push((decl.file, span, self.decls[to].name.clone()));
                    }
                });
            });
        }
        for (file, span, name) in found {
            self.error_in(
                file,
                "E071",
                span,
                format!("`{name}` does nothing in a `scroll`, which only scrolls"),
                "put a `column` into the `scroll`, and this and the rest into that",
            );
        }
    }

    /// Android shows the names of each `action` after a long press, and `carry` begins a drag on one too, so only one of them fits on one part.
    fn held_twice(&mut self) {
        // 0 is `hold`, 1 is `action`, 2 is `carry`, also in a behaviour on the part.
        let names = ["hold", "action", "carry"];
        let own = |to: Id| {
            let decl = &self.decls[to];
            let at = names.iter().position(|name| *name == &*decl.name);
            at.filter(|_| decl.file == self.language)
        };
        let mut wants: HashMap<Id, [bool; 3]> = HashMap::new();
        for (id, decl) in self.decls.iter().enumerate() {
            let DeclKind::Behavior(Function {
                body: Some(body), ..
            }) = &decl.kind
            else {
                continue;
            };
            each_call(&body.block, &mut |call, _| {
                if let Target::Decl(to) = call.to
                    && let Some(at) = own(to)
                {
                    wants.entry(id).or_default()[at] = true;
                }
            });
        }
        let mut found = vec![];
        for decl in &self.decls {
            let (DeclKind::View(function)
            | DeclKind::Screen(function)
            | DeclKind::Behavior(function)) = &decl.kind
            else {
                continue;
            };
            let Some(body) = &function.body else { continue };
            let mut look = |block: &Block| {
                let mut seen: [Option<Span>; 3] = [None; 3];
                each_direct(Part::Block(block), &mut |call, span| {
                    let Target::Decl(to) = call.to else { return };
                    let mut has = wants.get(&to).copied().unwrap_or_default();
                    if let Some(at) = own(to) {
                        has[at] = true;
                    }
                    for (place, _) in seen.iter_mut().zip(has).filter(|it| it.1) {
                        place.get_or_insert(span);
                    }
                });
                if let [Some(hold), Some(action)] = [seen[0], seen[1]] {
                    found.push((decl.file, 0, hold, 1, action));
                }
                if let [Some(carry), Some(hold)] = [seen[2], seen[0]] {
                    found.push((decl.file, 2, carry, 0, hold));
                }
                if let [Some(carry), Some(action)] = [seen[2], seen[1]] {
                    found.push((decl.file, 2, carry, 1, action));
                }
            };
            look(&body.block);
            each_expr(Part::Block(&body.block), &mut |value| {
                if let ExprKind::Small { body, .. } = &value.kind {
                    look(body);
                }
            });
        }
        for (file, first, first_span, second, second_span) in found {
            let first_name = names[first];
            let second_name = names[second];
            let fix = if first == 0 && second == 1 {
                "leave out the `hold`, and give what it does a name with another `action`"
            } else {
                "keep only one of `carry`, `hold` and `action` on this part"
            };
            self.error_in(
                file,
                "E072",
                first_span,
                format!("`{first_name}` and `{second_name}` want the same long press on one part"),
                fix,
            )
            .note(file, second_span, format!("the `{second_name}` is here"));
        }
    }

    /// Warns about what only a finger that moves can do.
    fn only_dragged(&mut self) {
        let mut found = vec![];
        for decl in &self.decls {
            let (DeclKind::View(function) | DeclKind::Behavior(function)) = &decl.kind else {
                continue;
            };
            let Some(body) = &function.body else { continue };
            if self.files[decl.file].from != From::App {
                continue;
            }
            let (mut drag, mut other) = (None, false);
            each_call(&body.block, &mut |call, span| {
                let Target::Decl(to) = call.to else { return };
                if to == self.known.drag {
                    drag.get_or_insert(span);
                }
                // A screen reader and the keyboard move a slider by themselves.
                let first = call.inputs.first().and_then(Option::as_ref);
                let slides = matches!(first, Some(Expr { kind: ExprKind::Case { case, .. }, .. }) if *case == SLIDER);
                let name = &*self.decls[to].name;
                other |= self.decls[to].file == self.language
                    && (name == "action" || name == "says" && slides);
            });
            found.extend(drag.filter(|_| !other).map(|span| (decl.file, span)));
        }
        for (file, span) in found {
            self.error_in(
                file,
                "W07",
                span,
                "Only a finger that moves can do this",
                "name it too, as in `action(\"Remove\") { away() }`, for everyone who can't swipe",
            );
        }
    }

    /// Two behaviours on one part can't both follow the finger the same way.
    fn same_drag(&mut self) {
        let mut ways: HashMap<Id, Vec<usize>> = HashMap::new();
        for id in 0..self.decls.len() {
            if let DeclKind::Behavior(Function {
                body: Some(body), ..
            }) = &self.decls[id].kind
            {
                each_call(&body.block, &mut |call, _| {
                    if let (
                        Target::Decl(to),
                        Some(Some(Expr {
                            kind: ExprKind::Case { case, .. },
                            ..
                        })),
                    ) = (&call.to, call.inputs.first())
                        && *to == self.known.drag
                    {
                        ways.entry(id).or_default().push(*case);
                    }
                });
            }
        }
        let mut found = vec![];
        for decl in &self.decls {
            let (DeclKind::View(function) | DeclKind::Screen(function)) = &decl.kind else {
                continue;
            };
            let Some(body) = &function.body else { continue };
            let mut look = |block: &Block| {
                let mut seen: Vec<(usize, Id, Span)> = vec![];
                for statement in &block.statements {
                    let StmtKind::Expr {
                        value:
                            Expr {
                                kind: ExprKind::Call(call),
                                span,
                                ..
                            },
                        ..
                    } = &statement.kind
                    else {
                        continue;
                    };
                    let Target::Decl(id) = call.to else { continue };
                    for way in ways.get(&id).into_iter().flatten() {
                        match seen
                            .iter()
                            .find(|(other, ..)| other == way || *other == 2 || *way == 2)
                        {
                            Some((_, first, place)) => {
                                found.push((decl.file, id, *span, *first, *place))
                            }
                            None => seen.push((*way, id, *span)),
                        }
                    }
                }
            };
            look(&body.block);
            each_expr(Part::Block(&body.block), &mut |value| {
                if let ExprKind::Small { body, .. } = &value.kind {
                    look(body);
                }
            });
        }
        for (file, second, span, first, place) in found {
            let (second, first) = (
                self.decls[second].name.clone(),
                self.decls[first].name.clone(),
            );
            self.error_in(
                file,
                "E072",
                span,
                format!("`{first}` and `{second}` want the same drag on one part"),
                "leave out one of them, or put it on a part inside this one",
            )
            .note(file, place, "the first one is here");
        }
    }
}

/// The inputs for which this happens, also in another function that gets them.
fn through<'u>(
    units: impl Iterator<Item = (Id, &'u Unit)> + Clone,
    own: impl Fn(&Unit) -> &[(usize, Option<(Id, usize)>)],
) -> HashSet<(Id, usize)> {
    let mut all = HashSet::new();
    loop {
        let before = all.len();
        for (id, unit) in units.clone() {
            for (at, via) in own(unit) {
                if via.is_none_or(|via| all.contains(&via)) {
                    all.insert((id, *at));
                }
            }
        }
        if before == all.len() {
            return all;
        }
    }
}

/// Whether a step says something about the function it's in. A view keeps what the views in it keep.
fn counts(step: &Step, act: Act) -> bool {
    matches!(step.place, Place::Here | Place::Word) || act == Act::Save
}

/// For each function and act, how many calls it takes to get there. Counted from the end, so each step is looked at once.
fn distances(units: &[Unit]) -> HashMap<(Id, Act), usize> {
    let mut callers: HashMap<Id, Vec<(Id, &Step)>> = HashMap::new();
    for (id, unit) in units.iter().enumerate() {
        for step in &unit.steps {
            if let Some(to) = step.to {
                callers.entry(to).or_default().push((id, step));
            }
        }
    }
    let mut far = HashMap::new();
    for act in ACTS {
        let mut now: Vec<Id> = (0..units.len())
            .filter(|&id| {
                units[id]
                    .steps
                    .iter()
                    .any(|step| step.act == Some(act) && counts(step, act))
            })
            .collect();
        let mut distance = 0;
        while !now.is_empty() {
            let mut next = vec![];
            for id in now {
                if far.contains_key(&(id, act)) {
                    continue;
                }
                far.insert((id, act), distance);
                for (caller, step) in callers.get(&id).into_iter().flatten() {
                    if counts(step, act) {
                        next.push(*caller);
                    }
                }
            }
            now = next;
            distance += 1;
        }
    }
    far
}

/// Every body of a declaration. Defaults can't call anything that pauses or changes state, so they are left out.
pub(super) fn each_body(kind: &mut DeclKind, f: &mut dyn FnMut(&mut Body)) {
    let mut one = |body: &mut Option<Body>| {
        if let Some(body) = body {
            f(body);
        }
    };
    match kind {
        DeclKind::Fn(it) | DeclKind::Screen(it) | DeclKind::View(it) | DeclKind::Behavior(it) => {
            one(&mut it.body);
        }
        DeclKind::Source { fetch, .. } => f(fetch),
        DeclKind::On(on) => f(&mut on.body),
        DeclKind::Test(body) | DeclKind::Always(body) => f(body),
        DeclKind::Word(value) => f(&mut value.body),
        _ => {}
    }
}
