//! Warns about a loop that changes a list or map of a state or a record again and again. Each change copies all of it, because something else could
//! still have the old one. A `var` is changed in place.
//!
//! It only speaks up where that is clear: the loop itself changes one and the same list, more than a few times, and waits for nothing in between.

use super::does::Act;
use super::walk::{Part, in_block, in_expr, in_statement};
use super::{Checker, From};
use crate::error::Span;
use crate::tree::Binary;
use crate::typed::*;
use std::collections::HashMap;

/// So many copies take no time.
const FEW: u64 = 100;

/// How a block ends for sure after some place in it.
#[derive(Clone, Copy, PartialEq)]
enum Leaves {
    No,
    Loop,
    Function,
}

/// Something that can be named the same way in each round: a state or a local, and the fields and fixed places in it.
#[derive(Clone, PartialEq)]
struct Path {
    root: Root,
    /// Fields, and places of a list with [`PLACE`] added.
    parts: Vec<u64>,
    /// Those that say which one it is.
    locals: Vec<LocalId>,
}

#[derive(Clone, Copy, PartialEq)]
enum Root {
    Local(LocalId),
    Decl(Id),
}

const PLACE: u64 = 1 << 32;

struct Loop<'t> {
    span: Span,
    body: &'t Block,
    /// How often it runs, when that is written there.
    times: Option<u64>,
    /// What comes for sure after the place that is looked at.
    then: Leaves,
}

struct Found {
    /// The outermost loop that copies it again and again.
    around: Span,
    path: Path,
    list: Span,
    change: Span,
    how: &'static str,
}

struct Scan<'c, 'a, 't> {
    c: &'c Checker<'a>,
    locals: &'t [Local],
    lets: HashMap<LocalId, &'t Expr>,
    /// Those around the place that is looked at, the outermost first.
    loops: Vec<Loop<'t>>,
    found: Vec<Found>,
}

impl Checker<'_> {
    pub(super) fn copies_in_loops(&mut self) {
        let mut all = vec![];
        for decl in &self.decls {
            // In a test nobody waits.
            if self.files[decl.file].from != From::App
                || matches!(decl.kind, DeclKind::Test(_) | DeclKind::Always(_))
            {
                continue;
            }
            let body = match &decl.kind {
                DeclKind::Fn(it)
                | DeclKind::Screen(it)
                | DeclKind::View(it)
                | DeclKind::Behavior(it) => it.body.as_ref(),
                DeclKind::Source { fetch, .. } => Some(fetch),
                DeclKind::On(on) => Some(&on.body),
                _ => None,
            };
            let Some(body) = body else { continue };
            let mut scan = Scan {
                c: self,
                locals: &body.locals,
                lets: HashMap::new(),
                loops: vec![],
                found: vec![],
            };
            scan.block(&body.block);
            all.extend(scan.found.into_iter().map(|it| (decl.file, it)));
        }
        for (file, found) in all {
            let text = |span: Span| &self.texts[file][span.start..span.end];
            let (list, how) = (text(found.list), found.how);
            // One over several lines wouldn't fit into the message.
            let list = if list.contains('\n') { "it" } else { list }.to_string();
            self.error_in(
                file,
                "W08",
                found.change,
                format!("The loop copies all of `{list}` each time it changes it"),
                format!("change a `var` and put it back after the loop: `var now = {list}` before it, `now{how}` in it, and `{list} = now` after it"),
            );
        }
    }
}

impl<'t> Scan<'_, '_, 't> {
    fn part(&mut self, part: Part<'t>) {
        match part {
            Part::Block(block) => self.block(block),
            // It can run at another time, such as after a tap.
            Part::Expr(Expr {
                kind: ExprKind::Small { body, .. },
                ..
            }) => {
                let loops = std::mem::take(&mut self.loops);
                self.block(body);
                self.loops = loops;
            }
            Part::Expr(value) => {
                if let ExprKind::Call(call) = &value.kind
                    && let Some((list, how)) = self.changes(call)
                {
                    self.change(list, value.span, how);
                }
                in_expr(value, &mut |part| self.part(part));
            }
        }
    }

    fn block(&mut self, block: &'t Block) {
        let after = self.loops.last().map(|it| it.then);
        for (at, statement) in block.statements.iter().enumerate() {
            let mut rest = block.statements[at + 1..].iter();
            let leaves = rest.find_map(|it| match it.kind {
                StmtKind::Break | StmtKind::Continue => Some(match it.kind {
                    StmtKind::Break => Leaves::Loop,
                    // The next round comes, whatever stands after it.
                    _ => Leaves::No,
                }),
                StmtKind::Return(_) => Some(Leaves::Function),
                _ => None,
            });
            if let (Some(inner), Some(after)) = (self.loops.last_mut(), after) {
                inner.then = leaves.unwrap_or(after);
            }
            self.statement(statement);
        }
        if let (Some(inner), Some(after)) = (self.loops.last_mut(), after) {
            inner.then = after;
        }
        if let Some(value) = &block.value {
            self.part(Part::Expr(value));
        }
    }

    fn statement(&mut self, statement: &'t Stmt) {
        let (body, times) = match &statement.kind {
            StmtKind::For { over, body, .. } => {
                self.part(Part::Expr(over));
                (body, self.times(over))
            }
            StmtKind::While { condition, body } => {
                self.part(Part::Expr(condition));
                (body, None)
            }
            StmtKind::On { body, .. } => {
                let loops = std::mem::take(&mut self.loops);
                self.block(body);
                self.loops = loops;
                return;
            }
            kind => {
                if let StmtKind::Let { local, value, .. } = kind {
                    self.lets.insert(*local, value);
                }
                if let StmtKind::Set { to, .. } = kind
                    && let ExprKind::Index(list, _) = &to.kind
                {
                    self.change(list, statement.span, "[..] = ..");
                }
                in_statement(statement, &mut |part| self.part(part));
                return;
            }
        };
        self.loops.push(Loop {
            span: statement.span,
            body,
            times,
            then: Leaves::No,
        });
        self.block(body);
        self.loops.pop();
    }

    /// The list or map that this call changes, and how that is written.
    fn changes(&self, call: &'t Call) -> Option<(&'t Expr, &'static str)> {
        let Target::Decl(id) = call.to else {
            return None;
        };
        let decl = &self.c.decls[id];
        let how = match &*decl.name {
            "push" => ".push(..)",
            "insert" => ".insert(..)",
            "remove" => ".remove(..)",
            _ => return None,
        };
        let list = call.inputs.first()?.as_ref()?;
        (decl.file == self.c.language).then_some((list, how))
    }

    fn change(&mut self, list: &'t Expr, change: Span, how: &'static str) {
        let Some(path) = self.path(list) else { return };
        let is_state = match path.root {
            Root::Local(id) => matches!(self.locals[id].kind, LocalKind::State),
            Root::Decl(id) => {
                (self.c.decls.get(id)).is_some_and(|it| matches!(it.kind, DeclKind::State { .. }))
            }
        };
        // A `var` of the function is changed in place.
        if path.parts.is_empty() && !is_state {
            return;
        }
        let (mut around, mut times) = (None, Some(1_u64));
        for it in self.loops.iter().rev() {
            match it.then {
                Leaves::Function => break,
                Leaves::Loop => continue,
                Leaves::No => {}
            }
            if self.is_the_same(it, &path) && !self.waits(Part::Block(it.body)) {
                around = Some(it.span);
                times = times.zip(it.times).map(|(a, b)| a.saturating_mul(b));
            }
        }
        let Some(around) = around.filter(|_| times.is_none_or(|it| it > FEW)) else {
            return;
        };
        let known = |it: &Found| it.around == around && it.path == path;
        if !self.found.iter().any(known) {
            self.found.push(Found {
                around,
                path,
                list: list.span,
                change,
                how,
            });
        }
    }

    fn path(&self, value: &Expr) -> Option<Path> {
        let with = |of: &Expr, part| {
            let mut path = self.path(of)?;
            path.parts.push(part);
            Some(path)
        };
        match &value.kind {
            ExprKind::Local(id) => Some(Path {
                root: Root::Local(*id),
                parts: vec![],
                locals: vec![*id],
            }),
            ExprKind::Decl(id, scope) => {
                let locals = match scope {
                    // Which account it is has to be as clear.
                    Some(scope) => self.path(scope)?.locals,
                    None => vec![],
                };
                Some(Path {
                    root: Root::Decl(*id),
                    parts: vec![],
                    locals,
                })
            }
            ExprKind::Current(_) => Some(Path {
                root: Root::Decl(Id::MAX),
                parts: vec![],
                locals: vec![],
            }),
            ExprKind::Field(of, field) => with(of, *field as u64),
            ExprKind::Index(of, at) => match at.kind {
                ExprKind::Int(at) => with(of, PLACE + u64::try_from(at).ok()?),
                _ => None,
            },
            ExprKind::Open(of) | ExprKind::Raw(of) => self.path(of),
            _ => None,
        }
    }

    /// Whether each round of the loop means the same list, and goes on with what the one before made of it.
    fn is_the_same(&self, around: &Loop, path: &Path) -> bool {
        let within = |id: &LocalId| {
            let span = self.locals[*id].span;
            around.span.start <= span.start && span.end <= around.span.end
        };
        !path.locals.iter().any(within) && !self.sets(Part::Block(around.body), path)
    }

    /// Whether something in here puts another list, or another record, in its place.
    fn sets(&self, part: Part, path: &Path) -> bool {
        let is_it = |to: &Expr| {
            let above = |to: Path| {
                to.root == path.root && path.parts.starts_with(&to.parts)
                    || path
                        .locals
                        .iter()
                        .any(|&id| to.root == Root::Local(id) && to.parts.is_empty())
            };
            self.path(to).is_some_and(above)
        };
        let mut found = false;
        match part {
            Part::Expr(value) => {
                if let ExprKind::Call(call) = &value.kind
                    && let Target::Decl(id) = call.to
                    && let Some(Some(list)) = call.inputs.first()
                {
                    let decl = &self.c.decls[id];
                    found = decl.file == self.c.language && decl.name == "clear" && is_it(list);
                }
                in_expr(value, &mut |part| found |= self.sets(part, path));
            }
            Part::Block(block) => {
                let mut all = block.statements.iter();
                found = all.any(|it| matches!(&it.kind, StmtKind::Set { to, .. } if is_it(to)));
                in_block(block, &mut |part| found |= self.sets(part, path));
            }
        }
        found
    }

    /// Whether something can happen in here while it waits. Then the list is copied after each wait anyway, and people may want to see it grow. What
    /// a value does isn't known, so it counts too.
    fn waits(&self, part: Part) -> bool {
        let mut found = false;
        match part {
            Part::Expr(Expr {
                kind: ExprKind::Small { .. },
                ..
            }) => {}
            Part::Expr(value) => {
                if let ExprKind::Call(call) = &value.kind {
                    found = match call.to {
                        Target::Decl(id) => self.c.does(id, Act::Wait),
                        _ => true,
                    };
                }
                in_expr(value, &mut |part| found |= self.waits(part));
            }
            Part::Block(block) => in_block(block, &mut |part| found |= self.waits(part)),
        }
        found
    }

    /// How often a `for` over this runs, when it's written there.
    fn times(&self, over: &Expr) -> Option<u64> {
        match &over.kind {
            ExprKind::Binary(Binary::Range, from, to) => {
                let (from, to) = (self.int(from)?, self.int(to)?);
                Some(to.saturating_sub(from).max(0).cast_unsigned())
            }
            ExprKind::List(all) => Some(all.len() as u64),
            ExprKind::Map(all) => Some(all.len() as u64),
            _ => self.meant(over).and_then(|it| self.times(it)),
        }
    }

    fn int(&self, value: &Expr) -> Option<i64> {
        match &value.kind {
            ExprKind::Int(n) => Some(*n),
            _ => self.meant(value).and_then(|it| self.int(it)),
        }
    }

    /// What a `let` stands for, which nobody can change.
    fn meant(&self, value: &Expr) -> Option<&Expr> {
        let meant: Option<&Expr> = match &value.kind {
            ExprKind::Local(id) => {
                let is_let = matches!(self.locals[*id].kind, LocalKind::Let);
                match self.lets.get(id) {
                    Some(value) if is_let => Some(value),
                    _ => None,
                }
            }
            ExprKind::Decl(id, None) => match &self.c.decls[*id].kind {
                DeclKind::Let(it) => it.body.block.value.as_deref(),
                _ => None,
            },
            _ => None,
        };
        // Another name isn't followed, because two that need each other would have no end.
        meant.filter(|it| !matches!(it.kind, ExprKind::Local(_) | ExprKind::Decl(..)))
    }
}
