//! The tree of a file, as it was written. Types and names aren't worked out yet.

use crate::error::Span;
use drip_code::Place;

#[derive(Clone, Debug)]
pub struct File {
    pub items: Vec<Item>,
}

#[derive(Clone, Debug)]
pub struct Name {
    pub text: String,
    pub span: Span,
}

/// `Course` or `vtop.Course`.
#[derive(Clone, Debug)]
pub struct Path {
    pub names: Vec<Name>,
    pub span: Span,
}

/// Something at the top of a file or in a scope.
#[derive(Clone, Debug)]
pub struct Item {
    /// The `///` lines above it.
    pub doc: Option<String>,
    pub public: bool,
    pub kind: ItemKind,
    /// The function that looks at how this is used, as in `checked by pattern`.
    pub checker: Option<Name>,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub enum ItemKind {
    Use(Name),
    UseMade(UseMade),
    /// `ignore http/1`: the app doesn't want this warning of a plugin.
    Ignore(Ignore),
    /// `targets android-arm64, android-arm32`: what the app is built for.
    Targets(Vec<Name>),
    Limit(String, String, String),
    /// `saved source in .device` in `app.drip` or inside a `scope`.
    SourcePlace(Place),
    Settings(Option<Name>, Vec<Setting>),
    Env {
        binding: Let,
        has_default: bool,
    },
    TestEnv(Name, Expr),
    /// `needs Http("example.com")`
    Needs(Expr),
    /// `answer Http with http_android` in the app, or `answer Http` in the plugin that does it.
    Answer {
        effect: Path,
        with: Option<Path>,
        /// The functions of the effect, when the plugin does them in Drip and not in native code.
        parts: Vec<Fn>,
        /// `test answer Http { .. }`: only what tests get that don't answer themselves.
        test: bool,
    },
    Let(Let),
    State(State),
    Source(Source),
    Scope(Scope),
    Fn(Fn),
    Type(Type),
    Enum(Enum),
    Effect(Effect),
    Screen(Screen),
    View(View),
    Look(Look),
    Theme(Theme),
    Behavior(Behavior),
    On(On),
    Test(Test),
    Always(Test),
    Word(Word),
    /// Only from `read_fragment`.
    Statement(Stmt),
}

/// `use form.of(Outing) as outing`: names that a plugin writes for these types and screens.
#[derive(Clone, Debug)]
pub struct UseMade {
    pub file: Name,
    /// The function that writes them.
    pub maker: Name,
    pub of: Vec<Ty>,
    pub name: Name,
}

#[derive(Clone, Debug)]
pub struct Ignore {
    pub plugin: Name,
    pub code: i64,
}

/// `let` or `var`, at the top of a file or in a function.
#[derive(Clone, Debug)]
pub struct Let {
    pub var: bool,
    /// `let { attended, total } = course`
    pub apart: bool,
    /// More than one only with `together`, or when it takes a record apart.
    pub names: Vec<Name>,
    pub ty: Option<Ty>,
    pub value: Expr,
    pub handler: Option<Handler>,
}

/// `state` or `saved`.
#[derive(Clone, Debug)]
pub struct State {
    /// Where, for a `saved`.
    pub saved: Option<Place>,
    pub name: Name,
    pub ty: Option<Ty>,
    pub value: Expr,
    /// `for query`: starts again when this changes.
    pub restart: Option<Expr>,
    pub was: Vec<Was>,
}

#[derive(Clone, Debug)]
pub struct Source {
    pub saved: bool,
    /// Explicit place on `saved(in: ..) source`, if written.
    pub place: Option<Place>,
    pub name: Name,
    pub inputs: Vec<Field>,
    pub ty: Option<Ty>,
    pub value: Expr,
    pub fresh_for: Option<Expr>,
    pub keep_for: Option<Expr>,
    pub was: Vec<Was>,
}

/// `was app.dark: bool => if dark { .Dark } else { .Light }`: a name from before, and what makes the value of now when it had another type.
#[derive(Clone, Debug)]
pub struct Was {
    pub path: Path,
    pub turn: Option<Turn>,
}

#[derive(Clone, Debug)]
pub struct Turn {
    /// The old value. There is always one, with the last part of the old name.
    pub inputs: Vec<Field>,
    pub body: Block,
}

#[derive(Clone, Debug)]
pub struct Scope {
    pub name: Name,
    pub inputs: Vec<Field>,
    pub within: Option<Path>,
    /// `was User, app.Login`: names from before, for what is `saved` in it. The last one comes first.
    pub was: Vec<Was>,
    /// `State`, `Source`, `On` and `Word`.
    pub items: Vec<Item>,
}

/// An input of a function, or a field of a type.
#[derive(Clone, Debug)]
pub struct Setting {
    pub name: Name,
    pub doc: Option<String>,
    pub ty: Option<Name>,
    pub value: Expr,
    pub range: Option<(Expr, Expr)>,
    pub ceiling: Option<String>,
    pub ceiling_names: Vec<Name>,
}

#[derive(Clone, Debug)]
pub struct Field {
    pub doc: Option<String>,
    pub key: bool,
    pub name: Name,
    pub ty: Ty,
    /// The text after `as`: its name outside of the app, such as in JSON.
    pub outside: Option<Expr>,
    pub default: Option<Expr>,
    pub span: Span,
}

/// `T: Key`
#[derive(Clone, Debug)]
pub struct Generic {
    pub name: Name,
    pub ability: Option<Name>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum FnKind {
    Plain,
    /// [`Rule::test`]
    Rule,
    /// [`Rule::broken`]
    RuleText,
    /// [`Rules::sure`], where `fail` is a bug
    Sure,
    /// `single fn`
    Single,
    /// `word fn`
    Word,
    /// `worker fn`
    Worker,
}

#[derive(Clone, Debug)]
pub struct Fn {
    pub kind: FnKind,
    pub name: Name,
    pub generics: Vec<Generic>,
    pub inputs: Vec<Field>,
    pub result: Option<Ty>,
    pub within: Option<Path>,
    /// The function that writes the body, as in `made by decoder`. The block is empty then.
    pub maker: Option<Name>,
    pub body: Block,
}

#[derive(Clone, Debug)]
pub struct Type {
    pub name: Name,
    pub generics: Vec<Generic>,
    /// `was Todo, old.Todo`: names from before, for `saved` in generic views filled with this type.
    pub was: Vec<Was>,
    pub kind: TypeKind,
    /// `value` stands before `type`: two of them are equal when all in them is, and none ever changes.
    pub is_value: bool,
    /// What each of its records keeps to.
    pub rules: Option<Box<Rules>>,
    /// Each gives the default of a field that has one, for what is made for the type. Nobody can call them by their names.
    pub defaults: Vec<(usize, Fn)>,
}

/// The `tr` of the language, for texts that the compiler wraps in it. The app can have something else with that name.
pub const TRANSLATED: &str = "the tr";

/// The rules of a type, and the functions that the reader writes for them. Nobody can call those by their names.
#[derive(Clone, Debug)]
pub struct Rules {
    pub each: Vec<Rule>,
    /// Takes a new record, and gives it or the text of the first rule that it breaks.
    pub keeps: Fn,
    /// The same for a `let` of a file, where a broken rule is a mistake that the build tells.
    pub sure: Fn,
}

/// `rule back > leave, "Come back after you leave"`
#[derive(Clone, Debug)]
pub struct Rule {
    pub span: Span,
    /// Its text, as it's written
    pub text: String,
    /// The places of the fields that it names, in its order. Its text belongs to the first one.
    pub fields: Vec<usize>,
    /// Takes these fields, and gives whether they keep to it. It's apart from the text, which depends on the language of the user.
    pub test: Fn,
    /// Takes these fields, and gives the text when the rule is broken.
    pub broken: Fn,
}

#[derive(Clone, Debug)]
pub enum TypeKind {
    Record(Vec<Field>),
    /// `= new text`
    New(Ty),
}

#[derive(Clone, Debug)]
pub struct Enum {
    pub name: Name,
    /// Only in the language's own file, for `Change<T>`.
    pub generics: Vec<Generic>,
    /// `was OldName`: names from before, for `saved` in generic views filled with this enum.
    pub was: Vec<Was>,
    pub cases: Vec<Case>,
}

#[derive(Clone, Debug)]
pub struct Case {
    pub doc: Option<String>,
    pub name: Name,
    pub values: Vec<CaseValue>,
    /// The text of an error.
    pub message: Option<Expr>,
    /// As for a [`Field`].
    pub outside: Option<Expr>,
    pub span: Span,
}

/// `session: Session` or only `Error`.
#[derive(Clone, Debug)]
pub struct CaseValue {
    pub name: Option<Name>,
    pub ty: Ty,
}

#[derive(Clone, Debug)]
pub struct Effect {
    pub name: Name,
    pub inputs: Vec<Field>,
    pub parts: Vec<EffectPart>,
}

#[derive(Clone, Debug)]
pub struct EffectPart {
    pub doc: Option<String>,
    pub name: Name,
    pub generics: Vec<Generic>,
    pub kind: EffectKind,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub enum EffectKind {
    Call {
        inputs: Vec<Field>,
        result: Option<Ty>,
    },
    /// `on opened: Note`
    Event(Ty),
}

#[derive(Clone, Debug)]
pub struct Screen {
    pub name: Name,
    pub inputs: Vec<Field>,
    pub result: Option<Ty>,
    pub within: Option<Path>,
    pub over: Option<Path>,
    pub needs: Option<Path>,
    pub body: Block,
}

#[derive(Clone, Debug)]
pub struct View {
    pub name: Name,
    /// `design.page`, for one of another file that a theme builds.
    pub of: Option<Path>,
    pub generics: Vec<Generic>,
    pub inputs: Vec<Field>,
    pub within: Option<Path>,
    pub body: Block,
}

#[derive(Clone, Debug)]
pub struct Behavior {
    pub name: Name,
    pub inputs: Vec<Field>,
    pub body: Block,
}

#[derive(Clone, Debug)]
pub struct Look {
    /// `button.main`. Nothing for the `look { }` in a behaviour.
    pub of: Option<Path>,
    pub entries: Vec<Entry>,
}

/// `pad: 12`, or `pressed { scale: 0.97 }`.
#[derive(Clone, Debug)]
pub struct Entry {
    pub name: Name,
    pub value: EntryValue,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub enum EntryValue {
    Value(Expr),
    Group(Vec<Entry>),
}

#[derive(Clone, Debug)]
pub struct Theme {
    pub name: Name,
    pub from: Option<Path>,
    pub parts: Vec<ThemePart>,
}

#[derive(Clone, Debug)]
pub enum ThemePart {
    /// `colors { }`, `dark { }` and so on.
    Values(Entry),
    Look(Look),
    View(View),
}

#[derive(Clone, Debug)]
pub struct On {
    /// A name, a member or a call.
    pub event: Expr,
    pub body: Block,
}

#[derive(Clone, Debug)]
pub struct Test {
    pub name: String,
    pub body: Block,
}

/// `job CheckForChanges(every: 2h) { }`
#[derive(Clone, Debug)]
pub struct Word {
    pub word: Path,
    pub name: Name,
    pub inputs: Vec<Arg>,
    pub body: Block,
}

#[derive(Clone, Debug)]
pub struct Ty {
    pub kind: TyKind,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub enum TyKind {
    Nil,
    Named {
        path: Path,
        of: Vec<Ty>,
    },
    List(Box<Ty>),
    Map(Box<Ty>, Box<Ty>),
    /// `T?`
    Maybe(Box<Ty>),
    /// `T!` or `T!LoginError`
    OrError(Box<Ty>, Option<Path>),
    Fn {
        inputs: Vec<Ty>,
        result: Box<Ty>,
    },
    Private(Box<Ty>),
    Paren(Box<Ty>),
}

/// `{ a, b => .. }`. The names are only in a block after a call or an event.
#[derive(Clone, Debug)]
pub struct Block {
    pub names: Vec<Name>,
    pub statements: Vec<Stmt>,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub struct Stmt {
    pub kind: StmtKind,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub enum StmtKind {
    Let(Let),
    /// Only right inside a screen, a view or a behaviour, as are `Source` and `On`.
    State(State),
    Source(Source),
    On(On),
    /// Only right inside a behaviour.
    Look(Look),
    Set {
        to: Expr,
        /// `Add` for `+=`.
        with: Option<Binary>,
        value: Expr,
        handler: Option<Handler>,
    },
    Return(Option<Expr>),
    Break,
    Continue,
    For {
        names: Vec<Name>,
        over: Expr,
        body: Block,
    },
    While {
        condition: Expr,
        body: Block,
    },
    /// Only a call has a handler.
    Expr {
        value: Expr,
        handler: Option<Handler>,
    },
}

/// What comes after `else` when something is `nil` or fails.
#[derive(Clone, Debug)]
pub struct Handler {
    pub kind: HandlerKind,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub enum HandlerKind {
    Fail,
    Undo,
    Block { error: Option<Name>, body: Block },
}

#[derive(Clone, Debug)]
pub struct Expr {
    pub kind: ExprKind,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub enum ExprKind {
    Nil,
    Bool(bool),
    Int(i64),
    Num(f64),
    /// In milliseconds.
    Duration(i64),
    /// `0xRRGGBB`
    Color(u32),
    Text(Vec<Piece>),
    Name(String),
    /// `.small`: a case, a look or a field of something that is known from around it.
    Dot(Name),
    Member {
        of: Box<Expr>,
        name: Name,
    },
    /// `a?.b.c`: `then` is all that comes after the `?`, and is worked out only when `of` is there.
    IfThere {
        of: Box<Expr>,
        then: Box<Expr>,
    },
    /// What is there: where the `then` of the closest `IfThere` around this begins.
    There,
    Index {
        of: Box<Expr>,
        index: Box<Expr>,
    },
    Call {
        of: Box<Expr>,
        inputs: Vec<Arg>,
        block: Option<Block>,
    },
    /// `Item { }` also when it turns out to be a behaviour with an empty block.
    Record {
        path: Path,
        from: Option<Box<Expr>>,
        fields: Vec<RecordField>,
    },
    List(Vec<Expr>),
    Map(Vec<(Expr, Expr)>),
    Unary(Unary, Box<Expr>),
    Binary(Binary, Box<Expr>, Box<Expr>),
    Small {
        names: Vec<Name>,
        body: SmallBody,
    },
    If {
        branches: Vec<Branch>,
        otherwise: Option<Block>,
    },
    Match {
        value: Box<Expr>,
        arms: Vec<Arm>,
    },
    /// `has Camera.scan`
    Has(Path),
    /// `has font("Inter")`, `has picture("logo.png")` or `has icon("bell")`
    HasAsset(AssetKind, String),
    /// `fail("why")`, `fail(err)` or `fail(err, "why")`
    Fail(Box<Expr>, Option<Box<Expr>>),
    Paren(Box<Expr>),
}

/// A bundled file that lives inside the APK's `assets/` folder.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub enum AssetKind {
    Font,
    Picture,
    Sound,
    Icon,
}

impl AssetKind {
    /// Path inside the app folder and inside the APK's `assets/`.
    pub fn path(self, name: &str) -> String {
        match self {
            AssetKind::Font => format!("fonts/{name}.ttf"),
            AssetKind::Picture => format!("pictures/{name}"),
            AssetKind::Sound => format!("sounds/{name}"),
            AssetKind::Icon => format!("icons/{name}.png"),
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            AssetKind::Font => "font",
            AssetKind::Picture => "picture",
            AssetKind::Sound => "sound",
            AssetKind::Icon => "icon",
        }
    }

    pub fn has_example(self, name: &str) -> String {
        format!("has {}({name:?})", self.label())
    }

    /// Standard phone font families that do not need a file in `fonts/`.
    pub fn is_system_font(name: &str) -> bool {
        matches!(
            name.to_ascii_lowercase().as_str(),
            "" | "sans"
                | "serif"
                | "monospace"
                | "sans-serif"
                | "sans-serif-condensed"
                | "sans-serif-medium"
                | "sans-serif-light"
                | "sans-serif-thin"
                | "sans-serif-black"
                | "cursive"
                | "casual"
        )
    }
}

#[derive(Clone, Debug)]
pub enum Piece {
    Text(String),
    Value(Expr),
}

#[derive(Clone, Debug)]
pub struct Arg {
    pub name: Option<Name>,
    /// For `Row(name:)`, which is short for `name: name`, it's at the place of the name.
    pub value: Expr,
}

#[derive(Clone, Debug)]
pub struct RecordField {
    pub name: Name,
    /// For `Item { id }`, which is short for `id: id`, it's at the place of the name.
    pub value: Expr,
}

impl Name {
    /// The value of what is written with only its name.
    pub fn as_value(&self) -> Expr {
        Expr {
            kind: ExprKind::Name(self.text.clone()),
            span: self.span,
        }
    }

    /// Whether this value is only the name before it, as in `Item { id }` and `Row(name:)`.
    pub fn is_all(&self, value: &Expr) -> bool {
        value.span == self.span
    }
}

/// The right side of `=>`.
#[derive(Clone, Debug)]
pub enum SmallBody {
    Expr(Box<Expr>),
    Block(Block),
}

#[derive(Clone, Debug)]
pub struct Branch {
    pub condition: Condition,
    pub body: Block,
}

#[derive(Clone, Debug)]
pub enum Condition {
    Is(Expr),
    /// `if let name = value`
    Let(Name, Expr),
    /// `if let .AtRisk(n) = value`
    Case(Pattern, Expr),
}

#[derive(Clone, Debug)]
pub struct Arm {
    pub pattern: Pattern,
    /// `.AtRisk(n) if n > 10`
    pub test: Option<Expr>,
    pub body: SmallBody,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub enum Pattern {
    /// `.Failed(why)`
    Case { name: Name, values: Vec<Held> },
    /// `_`
    Any,
}

/// What stands for a value of a case.
#[derive(Clone, Debug)]
pub enum Held {
    /// It can be `_`.
    Name(Name),
    /// `.Page(0)`: it has to be this one.
    Value(Expr),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Unary {
    Not,
    Minus,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Binary {
    Mul,
    Div,
    Rem,
    Add,
    Sub,
    Range,
    Less,
    LessEqual,
    More,
    MoreEqual,
    Equal,
    NotEqual,
    And,
    Or,
    /// `??`
    OrElse,
    /// `else value`
    Else,
}
