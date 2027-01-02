//! The core tree: what is left of the tree with types when all shorthand is taken apart. `docs/ir.md` says more.
//!
//! There is one kind of choice, with a small [`Test`]. `if let`, `??`, each `else` after a value, `while`, `== nil`, `&&` and `||` are
//! that. So something new in the language that is short for this needs no change behind it.

mod from;
mod walk;

pub use walk::{Part, each_expr, in_block, in_expr, in_statement};

use crate::error::Span;
use crate::tree::AssetKind;
use crate::typed::{App, Does, Id, Local, LocalId, Pass, ScopeCall, ShaderUniformKind, Type};
use std::borrow::Cow;

/// All locals of a function, and what it does. The first ones are those that the source names, with the same numbers.
#[derive(Default)]
pub struct Body {
    pub locals: Vec<Local>,
    pub block: Block,
}

#[derive(Default)]
pub struct Block {
    pub statements: Vec<Stmt>,
    pub value: Option<Box<Expr>>,
    pub span: Span,
    /// It never gets to its end, so nothing waits for its value.
    pub leaves: bool,
}

pub struct Stmt {
    pub kind: StmtKind,
    pub span: Span,
}

pub enum StmtKind {
    Let {
        local: LocalId,
        value: Expr,
    },
    /// The calls run at once. When one fails, `otherwise` runs with its error, and leaves.
    Together {
        locals: Vec<LocalId>,
        calls: Vec<Expr>,
        error: LocalId,
        otherwise: Block,
    },
    State {
        local: LocalId,
        saved: bool,
        value: Expr,
        restart: Option<Expr>,
    },
    On {
        event: Event,
        names: Vec<LocalId>,
        body: Block,
    },
    Look(Vec<Entry>),
    /// `with` is there for `+=` and the like, where the place is worked out only once.
    Set {
        to: Expr,
        with: Option<Sign>,
        value: Expr,
    },
    /// Takes back all that the event changed, and ends it. A `single fn` gives this error to the others that wait for it.
    Undo {
        error: Option<LocalId>,
        pass: Option<Pass>,
    },
    Return(Option<Expr>),
    Break,
    Continue,
    For {
        names: Vec<Option<LocalId>>,
        over: Over,
        body: Block,
    },
    /// Again and again, until something leaves it.
    Loop(Block),
    Expr(Expr),
}

pub enum Over {
    /// `a..b`
    Range(Expr, Expr),
    /// `down(a, b)`
    Down(Expr, Expr),
    /// The items and places of a list, or the keys and values of a map.
    Each(Expr),
}

pub enum Event {
    Open,
    Back,
    Effect(Id, usize),
    Value(Expr),
}

pub struct On {
    pub event: Event,
    pub body: Body,
}

pub enum Entry {
    /// A field of `Look`, by its place.
    Value(usize, Expr),
    /// Only while this is so, such as `pressed`.
    When(String, Vec<Entry>),
}

pub struct Expr {
    pub kind: ExprKind,
    pub ty: Type,
    pub span: Span,
}

pub enum ExprKind {
    /// It has an error already.
    Wrong,
    /// Something that can't run yet, as in "Sources in a view".
    Later(&'static str),
    Nil,
    Bool(bool),
    /// Also a `duration` and a colour.
    Int(i64),
    Num(f64),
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
    /// A function as a value.
    Fn(Target),
    /// A field, counted from 0. `value` of a source is one too.
    Field(Box<Expr>, usize),
    /// The text of an error.
    Message(Box<Expr>),
    /// `xs[3]` or `m["a"]`
    Index(Box<Expr>, Box<Expr>),
    Call(Call),
    /// `check(..)`. It keeps its test, because a report shows the halves of it.
    Check(Box<Test>),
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
    List(Vec<Expr>),
    Map(Vec<(Expr, Expr)>),
    Not(Box<Expr>),
    Minus(Box<Expr>),
    /// Both sides have one type, except for a `time` or a `duration` with a number.
    Sign(Sign, Box<Expr>, Box<Expr>),
    Range(Box<Expr>, Box<Expr>),
    /// The same value as another type: a `new` type and what is in it, an `int` as a `num`, or a `T` as a `T?`.
    As(Box<Expr>),
    Small {
        inputs: Vec<Option<LocalId>>,
        body: Block,
    },
    If {
        test: Box<Test>,
        yes: Block,
        no: Block,
    },
    Match {
        value: Box<Expr>,
        arms: Vec<Arm>,
    },
    /// Whether the app build has something. Known when the module is made.
    Has(Has),
    /// Ends the function with an error, or with a text that becomes `.Failed`.
    Fail {
        why: Box<Expr>,
        pass: Pass,
        message: Option<Box<Expr>>,
    },
    /// Ends with a bug.
    Stop(Cow<'static, str>),
    /// The name of a look of a part.
    Look(Id, String),
    /// The name of a value of the theme, in this group.
    ThemeValue(&'static str, String),
    /// `Account.current`
    Current(Id),
    /// An input of a scope, such as its `key`: of the one that is open, unless there is a value for it.
    ScopeInput(Id, usize, Option<Box<Expr>>),
    Shader(ShaderCall),
}

#[derive(Clone)]
pub enum Has {
    /// An effect and one of its parts, or a view that shows a native one.
    Part(Id, Option<usize>),
    /// A bundled font, picture or icon.
    Asset(AssetKind, String),
    /// Something that the engine can do.
    Cap(String),
}

/// What a choice asks. The names that it gives are there only in the branch that it says.
pub struct Test {
    pub kind: TestKind,
    pub span: Span,
}

pub enum TestKind {
    Is(Expr),
    Has(Has),
    Not(Box<Test>),
    And(Box<Test>, Box<Test>),
    Or(Box<Test>, Box<Test>),
    /// A `T?` has a value, which gets this name.
    There {
        of: Expr,
        name: Option<LocalId>,
    },
    /// An `enum` is this case, and its values get these names.
    Fits {
        of: Expr,
        case: usize,
        names: Vec<Option<LocalId>>,
    },
    /// A `T!` didn't fail. Its value has a name when this is so, and its error when it isn't.
    Worked {
        of: Expr,
        value: Option<LocalId>,
        error: LocalId,
    },
}

/// The first one that fits is taken.
pub struct Arm {
    /// Any case, when there is none.
    pub case: Option<usize>,
    pub names: Vec<Option<LocalId>>,
    pub test: Option<Test>,
    pub body: Block,
}

/// A sign that needs both of its sides.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Sign {
    Mul,
    Div,
    Rem,
    Add,
    Sub,
    Less,
    LessEqual,
    More,
    MoreEqual,
    Equal,
    NotEqual,
}

impl Sign {
    pub fn compares(self) -> bool {
        !matches!(
            self,
            Sign::Mul | Sign::Div | Sign::Rem | Sign::Add | Sign::Sub
        )
    }
}

pub enum Piece {
    Text(String),
    Value(Expr),
}

/// As the one of the tree with types, which explains each part.
pub struct Call {
    pub to: Target,
    pub inputs: Vec<Option<Expr>>,
    pub names: Vec<String>,
    pub of: Vec<Type>,
    pub scope: Option<Box<Expr>>,
    pub looks: Vec<(usize, Expr)>,
    pub look: Option<Box<Expr>>,
    pub shared: Option<Box<Expr>>,
    pub mark: Option<Box<Expr>>,
    pub above_flights: Option<Box<Expr>>,
    pub does: Does,
}

/// As the one of the tree with types, which explains each one.
pub enum Target {
    Decl(Id),
    Effect(Id, usize),
    Value(Box<Expr>),
    Scope(Id, ScopeCall),
    Answer,
    Calls,
    Happen(Id, usize),
    Follows(Id, usize),
    SimErrors(Id, usize),
    SimEvent(Id, usize),
    Back,
}

pub struct ShaderArg {
    /// Which input of the function it is.
    pub input: usize,
    pub kind: ShaderUniformKind,
    pub value: Option<Expr>,
}

pub struct ShaderCall {
    pub func: Id,
    pub args: Vec<ShaderArg>,
    pub fallback: Box<Expr>,
}

/// The text that this is, when it's written without any value in it.
pub fn written(value: &Expr) -> Option<&str> {
    match &value.kind {
        ExprKind::Text(pieces) => match &**pieces {
            [] => Some(""),
            [Piece::Text(text)] => Some(text),
            _ => None,
        },
        _ => None,
    }
}

impl Body {
    /// Each `earlier { }` that a test begins with. `id` is the one of the language.
    pub fn earlier(&self, id: Id) -> impl Iterator<Item = &Block> {
        self.block.statements.iter().map_while(move |statement| {
            let StmtKind::Expr(Expr {
                kind: ExprKind::Call(call),
                ..
            }) = &statement.kind
            else {
                return None;
            };
            match &call.inputs.first()?.as_ref()?.kind {
                ExprKind::Small { body, .. } if matches!(call.to, Target::Decl(to) if to == id) => {
                    Some(body)
                }
                _ => None,
            }
        })
    }
}

/// What of the language the way into the core tree looks for.
#[derive(Clone, Copy)]
pub(crate) struct Known {
    check: Option<Id>,
    down: Option<Id>,
    error: Id,
}

impl Known {
    pub(crate) fn of(app: &App) -> Self {
        let language = app.files.len() - 1;
        let find = |name: &str| {
            let mut all = app.decls.iter();
            all.position(|decl| decl.file == language && decl.name == name)
        };
        Known {
            check: find("check"),
            down: find("down"),
            error: find("Error").expect("the language has `Error`"),
        }
    }
}
