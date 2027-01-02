//! From the tree with types to the core tree. Shorthand ends here.

use super::*;
use crate::tree::{Binary, Unary};
use crate::typed::{self as typed, LocalKind};

impl typed::Body {
    pub fn new(locals: Vec<Local>, block: typed::Block) -> Self {
        typed::Body {
            locals,
            block,
            core: Default::default(),
        }
    }

    /// The same as a core tree, which is made once. Nothing may change this one after that.
    pub fn core(&self, app: &App) -> &Body {
        self.core.get_or_init(|| {
            let mut maker = Maker::new(app, &self.locals);
            let block = maker.block(&self.block);
            Body {
                locals: maker.locals,
                block,
            }
        })
    }
}

impl typed::On {
    pub fn core(&self, app: &App) -> &On {
        self.core.get_or_init(|| {
            let mut maker = Maker::new(app, &self.body.locals);
            let event = maker.event(&self.event);
            let block = maker.block(&self.body.block);
            let locals = maker.locals;
            On {
                event,
                body: Body { locals, block },
            }
        })
    }
}

impl typed::Look {
    pub fn core(&self, app: &App) -> &[Entry] {
        (self.core).get_or_init(|| Maker::new(app, &[]).entries(&self.entries))
    }
}

struct Maker {
    known: Known,
    locals: Vec<Local>,
}

fn sign(with: Binary) -> Option<Sign> {
    Some(match with {
        Binary::Mul => Sign::Mul,
        Binary::Div => Sign::Div,
        Binary::Rem => Sign::Rem,
        Binary::Add => Sign::Add,
        Binary::Sub => Sign::Sub,
        Binary::Less => Sign::Less,
        Binary::LessEqual => Sign::LessEqual,
        Binary::More => Sign::More,
        Binary::MoreEqual => Sign::MoreEqual,
        Binary::Equal => Sign::Equal,
        Binary::NotEqual => Sign::NotEqual,
        Binary::Range | Binary::And | Binary::Or | Binary::OrElse | Binary::Else => return None,
    })
}

fn is_nil(value: &typed::Expr) -> bool {
    matches!(value.kind, typed::ExprKind::Nil)
}

/// Whether this is a test, and its value only says how that went.
fn is_test(value: &typed::Expr) -> bool {
    match &value.kind {
        typed::ExprKind::Unary(Unary::Not, of) => is_test(of),
        typed::ExprKind::Binary(with, left, right) => match with {
            Binary::And | Binary::Or => true,
            Binary::Equal | Binary::NotEqual => is_nil(left) || is_nil(right),
            _ => false,
        },
        _ => false,
    }
}

fn expr(kind: ExprKind, ty: &Type, span: Span) -> Expr {
    let ty = ty.clone();
    Expr { kind, ty, span }
}

/// A block that is only a value.
fn only(value: Expr) -> Block {
    Block {
        statements: vec![],
        span: value.span,
        leaves: false,
        value: Some(Box::new(value)),
    }
}

/// The same for one that never gives it.
fn leaving(value: Expr) -> Block {
    Block {
        leaves: true,
        ..only(value)
    }
}

/// A block that is only a statement which leaves.
fn left(kind: StmtKind, span: Span) -> Block {
    Block {
        statements: vec![Stmt { kind, span }],
        value: None,
        span,
        leaves: true,
    }
}

impl Maker {
    fn new(app: &App, locals: &[Local]) -> Self {
        Maker {
            known: *app.known.get_or_init(|| Known::of(app)),
            locals: locals.to_vec(),
        }
    }

    /// A local that the source doesn't name.
    fn local(&mut self, ty: &Type, span: Span) -> LocalId {
        self.locals.push(Local {
            name: String::new(),
            span,
            ty: ty.clone(),
            kind: LocalKind::Let,
            depth: 0,
        });
        self.locals.len() - 1
    }

    fn block(&mut self, block: &typed::Block) -> Block {
        Block {
            statements: block.statements.iter().map(|it| self.stmt(it)).collect(),
            value: block.value.as_ref().map(|it| self.boxed(it)),
            span: block.span,
            leaves: false,
        }
    }

    fn stmt(&mut self, statement: &typed::Stmt) -> Stmt {
        let span = statement.span;
        let kind = match &statement.kind {
            typed::StmtKind::Let {
                local,
                value,
                handler,
            } => StmtKind::Let {
                local: *local,
                value: self.handled(value, handler.as_ref(), true),
            },
            typed::StmtKind::Together {
                locals,
                calls,
                handler,
            } => {
                let mut kinds = calls.iter().filter_map(|call| match call.ty.open().0 {
                    Type::OrError(_, kind) => Some(*kind),
                    _ => None,
                });
                let first = kinds.next().unwrap_or(self.known.error);
                let same = kinds.all(|kind| kind == first);
                let kind = if same { first } else { self.known.error };
                let (error, otherwise) = self.otherwise(handler, Some(kind));
                StmtKind::Together {
                    locals: locals.clone(),
                    calls: self.all(calls),
                    error: error.expect("there is a kind of error"),
                    otherwise,
                }
            }
            typed::StmtKind::State {
                local,
                saved,
                value,
                restart,
            } => StmtKind::State {
                local: *local,
                saved: saved.is_some(),
                value: self.expr(value),
                restart: restart.as_ref().map(|it| self.expr(it)),
            },
            typed::StmtKind::Source { .. } => {
                StmtKind::Expr(expr(ExprKind::Later("Sources in a view"), &Type::Nil, span))
            }
            typed::StmtKind::On { event, names, body } => StmtKind::On {
                event: self.event(event),
                names: names.clone(),
                body: self.block(body),
            },
            typed::StmtKind::Look(look) => StmtKind::Look(self.entries(&look.entries)),
            typed::StmtKind::Set {
                to,
                with,
                value,
                handler,
            } => StmtKind::Set {
                to: self.expr(to),
                with: with.map(|with| sign(with).expect("only a sign for numbers has a `=`")),
                value: self.handled(value, handler.as_ref(), true),
            },
            typed::StmtKind::Return(value) => {
                StmtKind::Return(value.as_ref().map(|value| self.expr(value)))
            }
            typed::StmtKind::Break => StmtKind::Break,
            typed::StmtKind::Continue => StmtKind::Continue,
            typed::StmtKind::For { names, over, body } => StmtKind::For {
                names: names.clone(),
                over: self.over(names, over),
                body: self.block(body),
            },
            typed::StmtKind::While { condition, body } => {
                let kind = ExprKind::If {
                    test: Box::new(self.test(condition)),
                    yes: self.block(body),
                    no: left(StmtKind::Break, condition.span),
                };
                let choice = StmtKind::Expr(expr(kind, &Type::Nil, span));
                StmtKind::Loop(Block {
                    statements: vec![Stmt { kind: choice, span }],
                    span: body.span,
                    ..Block::default()
                })
            }
            typed::StmtKind::Expr { value, handler } => {
                StmtKind::Expr(self.handled(value, handler.as_ref(), false))
            }
        };
        Stmt { kind, span }
    }

    fn over(&mut self, names: &[Option<LocalId>], over: &typed::Expr) -> Over {
        match &over.kind {
            typed::ExprKind::Binary(Binary::Range, from, to) => {
                return Over::Range(self.expr(from), self.expr(to));
            }
            typed::ExprKind::Call(call) if !matches!(names, [_, Some(_)]) => {
                if let typed::Target::Decl(id) = call.to
                    && Some(id) == self.known.down
                    && let [Some(from), Some(to)] = &*call.inputs
                    && from.span.start <= to.span.start
                {
                    return Over::Down(self.expr(from), self.expr(to));
                }
            }
            _ => {}
        }
        Over::Each(self.expr(over))
    }

    fn event(&mut self, event: &typed::Event) -> Event {
        match event {
            typed::Event::Open => Event::Open,
            typed::Event::Back => Event::Back,
            typed::Event::Effect(id, at) => Event::Effect(*id, *at),
            typed::Event::Value(value) => Event::Value(self.expr(value)),
        }
    }

    fn entries(&mut self, entries: &[typed::Entry]) -> Vec<Entry> {
        let one = |entry: &typed::Entry| match entry {
            typed::Entry::Value(at, value) => Entry::Value(*at, self.expr(value)),
            typed::Entry::When(name, entries) => Entry::When(name.clone(), self.entries(entries)),
        };
        entries.iter().map(one).collect()
    }

    // Choices.

    /// A value with what comes after its `else`: a choice between what is in it, and something that leaves.
    fn handled(
        &mut self,
        value: &typed::Expr,
        handler: Option<&typed::Handler>,
        wanted: bool,
    ) -> Expr {
        let Some(handler) = handler else {
            return self.expr(value);
        };
        let span = value.span;
        let (inner, kind) = match value.ty.open().0 {
            Type::OrError(of, kind) => ((**of).clone(), Some(*kind)),
            Type::Maybe(of) => ((**of).clone(), None),
            _ => return self.expr(value),
        };
        let of = self.expr(value);
        let name = wanted.then(|| self.local(&inner, span));
        let (error, no) = self.otherwise(handler, kind);
        let kind = match error {
            Some(error) => TestKind::Worked {
                of,
                value: name,
                error,
            },
            None => TestKind::There { of, name },
        };
        let (yes, ty) = match name {
            Some(name) => (only(expr(ExprKind::Local(name), &inner, span)), inner),
            None => (Block::default(), Type::Nil),
        };
        let test = Box::new(Test { kind, span });
        expr(ExprKind::If { test, yes, no }, &ty, span)
    }

    /// What comes after an `else`, which never goes on, and the name of its error. A `nil` has none.
    fn otherwise(
        &mut self,
        handler: &typed::Handler,
        kind: Option<Id>,
    ) -> (Option<LocalId>, Block) {
        let span = handler.span;
        let error = |maker: &mut Self| {
            let kind = kind.map(|kind| Type::named(kind, &[]));
            kind.map(|ty| (maker.local(&ty, span), ty))
        };
        match &handler.kind {
            typed::HandlerKind::Block { error: name, body } => {
                let error = name.or_else(|| error(self).map(|it| it.0));
                let block = self.block(body);
                (
                    error,
                    Block {
                        leaves: true,
                        ..block
                    },
                )
            }
            typed::HandlerKind::Undo(pass) => {
                let error = error(self).map(|it| it.0);
                let pass = *pass;
                (error, left(StmtKind::Undo { error, pass }, span))
            }
            typed::HandlerKind::Fail(pass) => {
                let Some((error, ty)) = error(self) else {
                    let stop = ExprKind::Stop("A `nil` can't be passed on as an error".into());
                    return (None, leaving(expr(stop, &Type::Never, span)));
                };
                let why = Box::new(expr(ExprKind::Local(error), &ty, span));
                let fail = ExprKind::Fail {
                    why,
                    pass: *pass,
                    message: None,
                };
                (Some(error), leaving(expr(fail, &Type::Never, span)))
            }
        }
    }

    /// What a choice asks for with this value.
    fn test(&mut self, value: &typed::Expr) -> Test {
        self.asks(value, false)
    }

    /// In a `check`, a comparison with `nil` stays one, because the report shows both of its sides.
    fn asks(&mut self, value: &typed::Expr, in_check: bool) -> Test {
        let kind = match &value.kind {
            typed::ExprKind::Unary(Unary::Not, of) => {
                TestKind::Not(Box::new(self.asks(of, in_check)))
            }
            typed::ExprKind::Binary(with @ (Binary::And | Binary::Or), left, right) => {
                let left = Box::new(self.asks(left, in_check));
                let right = Box::new(self.asks(right, in_check));
                match with {
                    Binary::And => TestKind::And(left, right),
                    _ => TestKind::Or(left, right),
                }
            }
            typed::ExprKind::Binary(with @ (Binary::Equal | Binary::NotEqual), left, right)
                if !in_check && (is_nil(left) || is_nil(right)) =>
            {
                let of = self.expr(if is_nil(left) { right } else { left });
                let there = TestKind::There { of, name: None };
                if *with == Binary::Equal {
                    let span = value.span;
                    TestKind::Not(Box::new(Test { kind: there, span }))
                } else {
                    there
                }
            }
            typed::ExprKind::Has(..)
            | typed::ExprKind::HasAsset(..)
            | typed::ExprKind::HasCap(_) => {
                TestKind::Has(has(&value.kind).expect("it's one of them"))
            }
            typed::ExprKind::Binary(with @ (Binary::Equal | Binary::NotEqual), left, right) => {
                let with = sign(*with).expect("it compares");
                let kind = ExprKind::Sign(with, self.boxed(left), self.boxed(right));
                TestKind::Is(expr(kind, &value.ty, value.span))
            }
            _ => TestKind::Is(self.expr(value)),
        };
        Test {
            kind,
            span: value.span,
        }
    }

    /// A `bool` for how a test went.
    fn truth(&mut self, value: &typed::Expr) -> ExprKind {
        let is = |yes| only(expr(ExprKind::Bool(yes), &Type::Bool, value.span));
        ExprKind::If {
            test: Box::new(self.test(value)),
            yes: is(true),
            no: is(false),
        }
    }

    fn condition(&mut self, condition: &typed::Condition) -> Test {
        let (kind, span) = match condition {
            typed::Condition::Is(value) => return self.test(value),
            typed::Condition::Let(local, value) => {
                let (of, name) = (self.expr(value), Some(*local));
                (TestKind::There { of, name }, value.span)
            }
            typed::Condition::Case(pattern, value) => {
                let of = self.expr(value);
                let kind = match pattern.case {
                    Some(case) => TestKind::Fits {
                        of,
                        case,
                        names: pattern.names.clone(),
                    },
                    // `_` fits everything, but the value is still worked out.
                    None => TestKind::Is(of),
                };
                (kind, value.span)
            }
        };
        let first = Test { kind, span };
        match condition {
            typed::Condition::Case(pattern, _) => match &pattern.test {
                Some(test) => {
                    let test = self.test(test);
                    let span = Span {
                        end: test.span.end,
                        ..span
                    };
                    let kind = TestKind::And(Box::new(first), Box::new(test));
                    Test { kind, span }
                }
                None => first,
            },
            _ => first,
        }
    }

    fn choice(
        &mut self,
        branches: &[typed::Branch],
        otherwise: Option<&typed::Block>,
        ty: &Type,
        span: Span,
    ) -> ExprKind {
        let [branch, rest @ ..] = branches else {
            unreachable!("an `if` has a branch");
        };
        let test = Box::new(self.condition(&branch.condition));
        let yes = self.block(&branch.body);
        let no = match (rest, otherwise) {
            ([], Some(block)) => self.block(block),
            ([], None) => Block::default(),
            _ => {
                let kind = self.choice(rest, otherwise, ty, span);
                only(expr(kind, ty, span))
            }
        };
        ExprKind::If { test, yes, no }
    }

    /// What is in a `T?`, or something else.
    fn there(&mut self, value: &typed::Expr, of: &typed::Expr, no: Block) -> ExprKind {
        let of = self.expr(of);
        let name = self.local(&value.ty, value.span);
        let kind = TestKind::There {
            of,
            name: Some(name),
        };
        let test = Test {
            kind,
            span: value.span,
        };
        ExprKind::If {
            test: Box::new(test),
            yes: only(expr(ExprKind::Local(name), &value.ty, value.span)),
            no,
        }
    }

    // Values.

    fn boxed(&mut self, value: &typed::Expr) -> Box<Expr> {
        Box::new(self.expr(value))
    }

    fn maybe(&mut self, value: &Option<Box<typed::Expr>>) -> Option<Box<Expr>> {
        value.as_ref().map(|value| self.boxed(value))
    }

    fn all(&mut self, values: &[typed::Expr]) -> Vec<Expr> {
        values.iter().map(|value| self.expr(value)).collect()
    }

    fn given(&mut self, values: &[Option<typed::Expr>]) -> Vec<Option<Expr>> {
        let values = values.iter();
        values
            .map(|value| value.as_ref().map(|value| self.expr(value)))
            .collect()
    }

    fn fields(&mut self, values: &[(usize, typed::Expr)]) -> Vec<(usize, Expr)> {
        let values = values.iter();
        values.map(|(at, value)| (*at, self.expr(value))).collect()
    }

    fn expr(&mut self, value: &typed::Expr) -> Expr {
        use typed::ExprKind as From;
        let kind = match &value.kind {
            _ if is_test(value) => self.truth(value),
            From::Wrong => ExprKind::Wrong,
            From::Nil => ExprKind::Nil,
            From::Bool(value) => ExprKind::Bool(*value),
            From::Int(value) | From::Duration(value) => ExprKind::Int(*value),
            From::Num(value) => ExprKind::Num(*value),
            From::Color(value) => ExprKind::Int(i64::from(*value)),
            From::Text(pieces) => {
                let pieces = pieces.iter().map(|piece| match piece {
                    typed::Piece::Text(text) => Piece::Text(text.clone()),
                    typed::Piece::Value(value) => Piece::Value(self.expr(value)),
                });
                ExprKind::Text(pieces.collect())
            }
            From::Local(local) => ExprKind::Local(*local),
            From::Decl(id, scope) => ExprKind::Decl(*id, self.maybe(scope)),
            From::Source { of, scope, inputs } => ExprKind::Source {
                of: *of,
                scope: self.maybe(scope),
                inputs: self.given(inputs),
            },
            From::LocalSource { .. } => ExprKind::Later("Sources in a view"),
            From::Fn(target) => ExprKind::Fn(self.target(target)),
            From::Field(of, at) => ExprKind::Field(self.boxed(of), *at),
            From::Raw(of) | From::New(of) | From::ToNum(of) | From::Some(of) => {
                ExprKind::As(self.boxed(of))
            }
            From::Message(of) => ExprKind::Message(self.boxed(of)),
            From::Index(of, at) => ExprKind::Index(self.boxed(of), self.boxed(at)),
            From::Call(call) => match (&call.to, &*call.inputs) {
                (typed::Target::Decl(id), [Some(good)]) if Some(*id) == self.known.check => {
                    ExprKind::Check(Box::new(self.asks(good, true)))
                }
                _ => ExprKind::Call(self.call(call)),
            },
            From::Record { of, from, fields } => ExprKind::Record {
                of: *of,
                from: self.maybe(from),
                fields: self.fields(fields),
            },
            From::Case { case, values } => ExprKind::Case {
                case: *case,
                values: self.all(values),
            },
            From::List(values) => ExprKind::List(self.all(values)),
            From::Map(entries) => {
                let entries = entries.iter();
                let both = entries.map(|(key, value)| (self.expr(key), self.expr(value)));
                ExprKind::Map(both.collect())
            }
            From::Unary(Unary::Not, of) => ExprKind::Not(self.boxed(of)),
            From::Unary(Unary::Minus, of) => ExprKind::Minus(self.boxed(of)),
            From::Binary(Binary::OrElse, of, other) => {
                let no = only(self.expr(other));
                self.there(value, of, no)
            }
            From::Binary(Binary::Else, of, other) => {
                let span = value.span;
                let Type::OrError(inner, kind) = of.ty.open().0 else {
                    return self.expr(other);
                };
                let inner = (**inner).clone();
                let error = self.local(&Type::named(*kind, &[]), span);
                let name = self.local(&inner, span);
                let test = Test {
                    kind: TestKind::Worked {
                        of: self.expr(of),
                        value: Some(name),
                        error,
                    },
                    span,
                };
                let good = expr(ExprKind::Local(name), &inner, span);
                let good = if inner == value.ty {
                    good
                } else {
                    expr(ExprKind::As(Box::new(good)), &value.ty, span)
                };
                ExprKind::If {
                    test: Box::new(test),
                    yes: only(good),
                    no: only(self.expr(other)),
                }
            }
            From::Binary(Binary::Range, from, to) => {
                ExprKind::Range(self.boxed(from), self.boxed(to))
            }
            From::Binary(with, left, right) => {
                let with = sign(*with).expect("the others are taken apart");
                ExprKind::Sign(with, self.boxed(left), self.boxed(right))
            }
            From::Small { inputs, body } => ExprKind::Small {
                inputs: inputs.clone(),
                body: self.block(body),
            },
            From::If {
                branches,
                otherwise,
            } => self.choice(branches, otherwise.as_ref(), &value.ty, value.span),
            From::Match { value, arms } => ExprKind::Match {
                value: self.boxed(value),
                arms: arms.iter().map(|arm| self.arm(arm)).collect(),
            },
            From::Has(..) | From::HasAsset(..) | From::HasCap(_) => {
                ExprKind::Has(has(&value.kind).expect("it's one of them"))
            }
            From::Fail { why, pass, message } => ExprKind::Fail {
                why: self.boxed(why),
                pass: *pass,
                message: self.maybe(message),
            },
            From::Look(part, name) => ExprKind::Look(*part, name.clone()),
            From::ThemeValue(group, name) => ExprKind::ThemeValue(group, name.clone()),
            From::Current(id) => ExprKind::Current(*id),
            From::ScopeInput(id, at, scope) => ExprKind::ScopeInput(*id, *at, self.maybe(scope)),
            From::Open(of) => {
                let stop = ExprKind::Stop("A value that was there is `nil`".into());
                let no = leaving(expr(stop, &Type::Never, value.span));
                self.there(value, of, no)
            }
            From::Shader(shader) => ExprKind::Shader(self.shader(shader)),
        };
        expr(kind, &value.ty, value.span)
    }

    fn arm(&mut self, arm: &typed::Arm) -> Arm {
        Arm {
            case: arm.pattern.case,
            names: arm.pattern.names.clone(),
            test: arm.pattern.test.as_ref().map(|test| self.test(test)),
            body: self.block(&arm.body),
        }
    }

    fn shader(&mut self, shader: &typed::ShaderCall) -> ShaderCall {
        let args = shader.args.iter().map(|arg| ShaderArg {
            input: arg.input,
            kind: arg.kind,
            value: arg.value.as_ref().map(|value| self.expr(value)),
        });
        ShaderCall {
            func: shader.func,
            args: args.collect(),
            fallback: self.boxed(&shader.fallback),
        }
    }

    fn call(&mut self, call: &typed::Call) -> Call {
        Call {
            to: self.target(&call.to),
            inputs: self.given(&call.inputs),
            names: call.names.clone(),
            of: call.of.clone(),
            scope: self.maybe(&call.scope),
            looks: self.fields(&call.looks),
            look: self.maybe(&call.look),
            shared: self.maybe(&call.shared),
            mark: self.maybe(&call.mark),
            above_flights: self.maybe(&call.above_flights),
            does: call.does,
        }
    }

    fn target(&mut self, target: &typed::Target) -> Target {
        match target {
            typed::Target::Decl(id) => Target::Decl(*id),
            typed::Target::Effect(id, at) => Target::Effect(*id, *at),
            typed::Target::Value(value) => Target::Value(self.boxed(value)),
            typed::Target::Scope(id, what) => Target::Scope(*id, *what),
            typed::Target::Answer => Target::Answer,
            typed::Target::Calls => Target::Calls,
            typed::Target::Happen(id, at) => Target::Happen(*id, *at),
            typed::Target::Follows(id, at) => Target::Follows(*id, *at),
            typed::Target::SimErrors(id, at) => Target::SimErrors(*id, *at),
            typed::Target::SimEvent(id, at) => Target::SimEvent(*id, *at),
            typed::Target::Back => Target::Back,
        }
    }
}

fn has(kind: &typed::ExprKind) -> Option<Has> {
    Some(match kind {
        typed::ExprKind::Has(id, part) => Has::Part(*id, *part),
        typed::ExprKind::HasAsset(kind, name) => Has::Asset(*kind, name.clone()),
        typed::ExprKind::HasCap(name) => Has::Cap(name.clone()),
        _ => return None,
    })
}
