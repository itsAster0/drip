//! Warns (`W12`) when a function made inside a `view`, `screen` or `behavior` can pause or uses the
//! view's state, and is stored in a file-level or outer-scope `state`.
//!
//! A function made inside a view runs in that view's scope; if it outlives the view and is called
//! after the view closes, it stops silently when it pauses or touches the view's state. A `fn`
//! declared outside the view runs to completion.

use super::does::{Act, gives_nothing};
use super::walk::{Part, in_expr, in_statement};
use super::{Checker, From};
use crate::error::Span;
use crate::typed::*;
use std::collections::{HashMap, HashSet};

type Param = (Id, usize);

#[derive(Clone, Copy, Debug)]
struct Risk {
    closure: Span,
    pauses: bool,
    view_state: bool,
}

impl Risk {
    fn merge(a: Option<Risk>, b: Option<Risk>) -> Option<Risk> {
        match (a, b) {
            (Some(x), Some(y)) => Some(Risk {
                closure: x.closure,
                pauses: x.pauses || y.pauses,
                view_state: x.view_state || y.view_state,
            }),
            (Some(x), None) | (None, Some(x)) => Some(x),
            (None, None) => None,
        }
    }
}

struct Finding {
    file: usize,
    span: Span,
    view_name: String,
    state_name: String,
    risk: Risk,
}

impl Checker<'_> {
    /// Warns (`W12`) when a pausing or view-state-using closure made in a view/screen/behavior is
    /// stored into a file-level or outer-scope `state`.
    pub(super) fn view_closures_in_state(&mut self) {
        let has_app = self.files.iter().any(|f| f.from == From::App);
        let wanted = |from: From| from == From::App || (!has_app && from == From::Plugin);
        let fn_stores = self.fn_param_stores();
        let mut findings = vec![];

        for (id, decl) in self.decls.iter().enumerate() {
            if !wanted(self.files[decl.file].from) {
                continue;
            }
            let (DeclKind::View(it) | DeclKind::Screen(it) | DeclKind::Behavior(it)) = &decl.kind
            else {
                continue;
            };
            let Some(body) = &it.body else { continue };
            let has_local_state = body
                .locals
                .iter()
                .any(|l| matches!(l.kind, LocalKind::State | LocalKind::Source));
            let mut scan = Scan {
                c: self,
                fn_stores: &fn_stores,
                file: decl.file,
                view_name: &decl.name,
                decl_scope: decl.scope,
                has_local_state,
                locals: &body.locals,
                lets: HashMap::new(),
                tainted: HashMap::new(),
                state_aliases: HashMap::new(),
                seen: HashSet::new(),
                findings: &mut findings,
            };
            scan.block(&body.block);
            let _ = id;
        }

        for finding in findings {
            let view = &finding.view_name;
            let state = &finding.state_name;
            let message = if finding.risk.pauses {
                format!(
                    "This function made in `{view}` can pause and is kept in `{state}`, so it stops silently at its first pause once `{view}` closes"
                )
            } else {
                format!(
                    "This function made in `{view}` uses `{view}`'s state and is kept in `{state}`, so it stops silently once `{view}` closes"
                )
            };
            let fix = format!(
                "move this function to a `fn` outside `{view}`, or keep it in a `state` of `{view}` itself"
            );
            let err = self.error_in(finding.file, "W12", finding.span, message, fix);
            let closure = finding.risk.closure;
            if closure.start < finding.span.start || closure.end > finding.span.end {
                err.note(finding.file, closure, "this function is made here");
            }
        }
    }

    /// Computes for each `fn` which parameter indices flow into a file-level or scope `state`,
    /// returning `(fn_id, param_idx) -> state_decl_id`.
    fn fn_param_stores(&self) -> HashMap<Param, Id> {
        let mut direct: HashMap<Param, Id> = HashMap::new();
        let mut edges: Vec<(Param, Param)> = vec![];

        for (id, decl) in self.decls.iter().enumerate() {
            if self.files[decl.file].from == From::Language {
                continue;
            }
            let DeclKind::Fn(function) = &decl.kind else {
                continue;
            };
            if function.inputs.is_empty() {
                continue;
            }
            let Some(body) = &function.body else { continue };
            let mut collector = FnStoreScan {
                c: self,
                fn_id: id,
                locals: &body.locals,
                from_param: (0..function.inputs.len())
                    .map(|at| (at, HashSet::from([at])))
                    .collect(),
                state_aliases: HashMap::new(),
                direct: &mut direct,
                edges: &mut edges,
            };
            collector.block(&body.block);
        }

        let mut stores = direct;
        loop {
            let before = stores.len();
            for &(from, to) in &edges {
                if let Some(&state_id) = stores.get(&to) {
                    stores.entry(from).or_insert(state_id);
                }
            }
            if stores.len() == before {
                break;
            }
        }
        stores
    }

    /// The file-level or outer-scope `state` that `target` writes into, if any.
    fn state_root(
        &self,
        expr: &Expr,
        aliases: &HashMap<LocalId, Id>,
        via_member: bool,
    ) -> Option<Id> {
        match &expr.kind {
            ExprKind::Decl(id, _) if matches!(self.decls[*id].kind, DeclKind::State { .. }) => {
                Some(*id)
            }
            ExprKind::Local(local) if via_member => aliases.get(local).copied(),
            ExprKind::Field(of, _) | ExprKind::Index(of, _) => self.state_root(of, aliases, true),
            ExprKind::Open(of) | ExprKind::Raw(of) => self.state_root(of, aliases, via_member),
            _ => None,
        }
    }

    /// If `expr` reads a mutable (non-value) record from a file/scope `state`, returns that state's id.
    fn mutable_record_state(&self, expr: &Expr, aliases: &HashMap<LocalId, Id>) -> Option<Id> {
        let Type::Named(rec_id, _) = expr.ty.open().0 else {
            return None;
        };
        if !matches!(
            self.decls[*rec_id].kind,
            DeclKind::Record {
                is_value: false,
                ..
            }
        ) {
            return None;
        }
        self.state_root(expr, aliases, true)
    }

    /// If `call` is `list.push(value)` or `list.insert(at, value)`, returns `(list, value)`.
    fn list_add<'t>(&self, call: &'t Call) -> Option<(&'t Expr, &'t Expr)> {
        let Target::Decl(id) = call.to else {
            return None;
        };
        let decl = &self.decls[id];
        if decl.file != self.language {
            return None;
        }
        match &*decl.name {
            "push" => Some((
                call.inputs.first()?.as_ref()?,
                call.inputs.get(1)?.as_ref()?,
            )),
            "insert" => Some((
                call.inputs.first()?.as_ref()?,
                call.inputs.get(2)?.as_ref()?,
            )),
            _ => None,
        }
    }

    fn state_display_name(&self, view_file: usize, state_id: Id) -> String {
        let decl = &self.decls[state_id];
        if decl.member
            && let Some(scope_id) = decl.scope
        {
            let scope = &self.decls[scope_id];
            if decl.file == view_file {
                return format!("{}.{}", scope.name, decl.name);
            }
            return format!(
                "{}.{}.{}",
                self.files[decl.file].name, scope.name, decl.name
            );
        }
        if decl.file == view_file {
            decl.name.clone()
        } else {
            format!("{}.{}", self.files[decl.file].name, decl.name)
        }
    }
}

struct FnStoreScan<'c, 'a, 't> {
    c: &'c Checker<'a>,
    fn_id: Id,
    locals: &'t [Local],
    from_param: HashMap<LocalId, HashSet<usize>>,
    state_aliases: HashMap<LocalId, Id>,
    direct: &'c mut HashMap<Param, Id>,
    edges: &'c mut Vec<(Param, Param)>,
}

impl<'t> FnStoreScan<'_, '_, 't> {
    fn block(&mut self, block: &'t Block) {
        for stmt in &block.statements {
            self.statement(stmt);
        }
        if let Some(value) = &block.value {
            self.expr(value);
        }
    }

    fn statement(&mut self, stmt: &'t Stmt) {
        match &stmt.kind {
            StmtKind::Let {
                local,
                value,
                handler,
            } => {
                self.expr(value);
                let params = self.expr_params(value);
                if !params.is_empty() {
                    self.from_param.insert(*local, params);
                }
                if let Some(state_id) = self.c.mutable_record_state(value, &self.state_aliases) {
                    self.state_aliases.insert(*local, state_id);
                }
                if let Some(Handler {
                    kind: HandlerKind::Block { body, .. },
                    ..
                }) = handler
                {
                    self.block(body);
                }
            }
            StmtKind::Set {
                to,
                with,
                value,
                handler,
            } => {
                self.expr(to);
                self.expr(value);
                let params = self.expr_params(value);
                if let Some(state_id) = self.c.state_root(to, &self.state_aliases, false) {
                    for p in &params {
                        self.direct.entry((self.fn_id, *p)).or_insert(state_id);
                    }
                } else if let Some(local) = local_root(to) {
                    if matches!(to.kind, ExprKind::Local(_)) && with.is_none() {
                        if params.is_empty() {
                            self.from_param.remove(&local);
                        } else {
                            self.from_param.insert(local, params);
                        }
                        if let Some(state_id) =
                            self.c.mutable_record_state(value, &self.state_aliases)
                        {
                            self.state_aliases.insert(local, state_id);
                        } else {
                            self.state_aliases.remove(&local);
                        }
                    } else if !params.is_empty() {
                        self.from_param.entry(local).or_default().extend(params);
                    }
                }
                if let Some(Handler {
                    kind: HandlerKind::Block { body, .. },
                    ..
                }) = handler
                {
                    self.block(body);
                }
            }
            _ => in_statement(stmt, &mut |part| self.part(part)),
        }
    }

    fn part(&mut self, part: Part<'t>) {
        match part {
            Part::Block(block) => self.block(block),
            Part::Expr(value) => self.expr(value),
        }
    }

    fn expr(&mut self, value: &'t Expr) {
        if let ExprKind::Call(call) = &value.kind {
            if let Some((list, item)) = self.c.list_add(call) {
                let params = self.expr_params(item);
                if !params.is_empty() {
                    if let Some(state_id) = self.c.state_root(list, &self.state_aliases, false) {
                        for p in params {
                            self.direct.entry((self.fn_id, p)).or_insert(state_id);
                        }
                    } else if let Some(local) = local_root(list)
                        && matches!(self.locals[local].kind, LocalKind::Var)
                    {
                        self.from_param.entry(local).or_default().extend(params);
                    }
                }
            } else if let Target::Decl(callee) = call.to
                && matches!(self.c.decls[callee].kind, DeclKind::Fn(_))
            {
                for (at, arg) in call.inputs.iter().enumerate() {
                    let Some(arg) = arg else { continue };
                    for p in self.expr_params(arg) {
                        self.edges.push(((self.fn_id, p), (callee, at)));
                    }
                }
            }
        }
        in_expr(value, &mut |part| self.part(part));
    }

    fn expr_params(&self, value: &Expr) -> HashSet<usize> {
        let mut out = HashSet::new();
        self.collect_params(value, &mut out);
        out
    }

    fn collect_params(&self, value: &Expr, out: &mut HashSet<usize>) {
        match &value.kind {
            ExprKind::Local(id) => {
                if let Some(set) = self.from_param.get(id) {
                    out.extend(set);
                }
            }
            ExprKind::Some(of)
            | ExprKind::Open(of)
            | ExprKind::New(of)
            | ExprKind::Raw(of)
            | ExprKind::Field(of, _) => self.collect_params(of, out),
            ExprKind::Record { from, fields, .. } => {
                if let Some(from) = from {
                    self.collect_params(from, out);
                }
                for (_, v) in fields {
                    self.collect_params(v, out);
                }
            }
            ExprKind::Case { values, .. } | ExprKind::List(values) => {
                for v in values {
                    self.collect_params(v, out);
                }
            }
            ExprKind::Map(entries) => {
                for (_, v) in entries {
                    self.collect_params(v, out);
                }
            }
            ExprKind::If {
                branches,
                otherwise,
            } => {
                for branch in branches {
                    if let Some(v) = &branch.body.value {
                        self.collect_params(v, out);
                    }
                }
                if let Some(block) = otherwise
                    && let Some(v) = &block.value
                {
                    self.collect_params(v, out);
                }
            }
            ExprKind::Match { arms, .. } => {
                for arm in arms {
                    if let Some(v) = &arm.body.value {
                        self.collect_params(v, out);
                    }
                }
            }
            _ => {}
        }
    }
}

struct Scan<'c, 'a, 't> {
    c: &'c Checker<'a>,
    fn_stores: &'c HashMap<Param, Id>,
    file: usize,
    view_name: &'c str,
    decl_scope: Option<Id>,
    has_local_state: bool,
    locals: &'t [Local],
    lets: HashMap<LocalId, &'t Expr>,
    tainted: HashMap<LocalId, Risk>,
    state_aliases: HashMap<LocalId, Id>,
    seen: HashSet<(usize, usize)>,
    findings: &'c mut Vec<Finding>,
}

impl<'t> Scan<'_, '_, 't> {
    fn block(&mut self, block: &'t Block) {
        for stmt in &block.statements {
            self.statement(stmt);
        }
        if let Some(value) = &block.value {
            self.expr(value);
        }
    }

    fn statement(&mut self, stmt: &'t Stmt) {
        match &stmt.kind {
            StmtKind::Let {
                local,
                value,
                handler,
            } => {
                self.expr(value);
                if matches!(self.locals[*local].kind, LocalKind::Let) {
                    self.lets.insert(*local, value);
                }
                if let Some(risk) = self.expr_risk(value) {
                    self.tainted.insert(*local, risk);
                }
                if let Some(state_id) = self.c.mutable_record_state(value, &self.state_aliases) {
                    self.state_aliases.insert(*local, state_id);
                }
                if let Some(Handler {
                    kind: HandlerKind::Block { body, .. },
                    ..
                }) = handler
                {
                    self.block(body);
                }
            }
            StmtKind::Set {
                to,
                with,
                value,
                handler,
            } => {
                self.expr(to);
                self.expr(value);
                let risk = self.expr_risk(value);
                if let Some(state_id) = self.c.state_root(to, &self.state_aliases, false) {
                    if let Some(risk) = risk {
                        self.report(stmt.span, state_id, risk);
                    }
                } else if let Some(local) = local_root(to)
                    && matches!(self.locals[local].kind, LocalKind::Var)
                {
                    if matches!(to.kind, ExprKind::Local(_)) && with.is_none() {
                        match risk {
                            Some(risk) => {
                                self.tainted.insert(local, risk);
                            }
                            None => {
                                self.tainted.remove(&local);
                            }
                        }
                        if let Some(state_id) =
                            self.c.mutable_record_state(value, &self.state_aliases)
                        {
                            self.state_aliases.insert(local, state_id);
                        } else {
                            self.state_aliases.remove(&local);
                        }
                    } else if let Some(risk) = risk {
                        let merged = Risk::merge(self.tainted.get(&local).copied(), Some(risk));
                        if let Some(merged) = merged {
                            self.tainted.insert(local, merged);
                        }
                    }
                }
                if let Some(Handler {
                    kind: HandlerKind::Block { body, .. },
                    ..
                }) = handler
                {
                    self.block(body);
                }
            }
            StmtKind::On { event, body, .. } => {
                if let Event::Value(value) = event {
                    self.expr(value);
                }
                self.scoped_block(body);
            }
            _ => in_statement(stmt, &mut |part| self.part(part)),
        }
    }

    fn part(&mut self, part: Part<'t>) {
        match part {
            Part::Block(block) => self.block(block),
            Part::Expr(value) => self.expr(value),
        }
    }

    fn scoped_block(&mut self, body: &'t Block) {
        let tainted = self.tainted.clone();
        let aliases = self.state_aliases.clone();
        let lets = self.lets.clone();
        self.block(body);
        self.tainted = tainted;
        self.state_aliases = aliases;
        self.lets = lets;
    }

    fn expr(&mut self, value: &'t Expr) {
        match &value.kind {
            ExprKind::Small { body, .. } => {
                self.scoped_block(body);
                return;
            }
            ExprKind::If {
                branches,
                otherwise,
            } => {
                let before_tainted = self.tainted.clone();
                let before_aliases = self.state_aliases.clone();
                let mut merged_tainted = before_tainted.clone();
                for branch in branches {
                    self.tainted = before_tainted.clone();
                    self.state_aliases = before_aliases.clone();
                    match &branch.condition {
                        Condition::Is(cond) => self.expr(cond),
                        Condition::Let(local, cond) => {
                            self.expr(cond);
                            if let Some(risk) = self.expr_risk(cond) {
                                self.tainted.insert(*local, risk);
                            }
                            if let Some(state_id) =
                                self.c.mutable_record_state(cond, &self.state_aliases)
                            {
                                self.state_aliases.insert(*local, state_id);
                            }
                        }
                        Condition::Case(pattern, cond) => {
                            self.expr(cond);
                            if let Some(test) = &pattern.test {
                                self.expr(test);
                            }
                        }
                    }
                    self.block(&branch.body);
                    for (&local, &risk) in &self.tainted {
                        let next = Risk::merge(merged_tainted.get(&local).copied(), Some(risk));
                        if let Some(next) = next {
                            merged_tainted.insert(local, next);
                        }
                    }
                }
                if let Some(block) = otherwise {
                    self.tainted = before_tainted;
                    self.state_aliases = before_aliases.clone();
                    self.block(block);
                    for (&local, &risk) in &self.tainted {
                        let next = Risk::merge(merged_tainted.get(&local).copied(), Some(risk));
                        if let Some(next) = next {
                            merged_tainted.insert(local, next);
                        }
                    }
                }
                self.tainted = merged_tainted;
                self.state_aliases = before_aliases;
                return;
            }
            ExprKind::Call(call) => {
                if let Some((list, item)) = self.c.list_add(call) {
                    if let Some(risk) = self.expr_risk(item) {
                        if let Some(state_id) = self.c.state_root(list, &self.state_aliases, false)
                        {
                            self.report(value.span, state_id, risk);
                        } else if let Some(local) = local_root(list)
                            && matches!(self.locals[local].kind, LocalKind::Var)
                        {
                            let merged = Risk::merge(self.tainted.get(&local).copied(), Some(risk));
                            if let Some(merged) = merged {
                                self.tainted.insert(local, merged);
                            }
                        }
                    }
                } else if let Target::Decl(callee) = call.to {
                    for (at, arg) in call.inputs.iter().enumerate() {
                        let Some(arg) = arg else { continue };
                        if let Some(&state_id) = self.fn_stores.get(&(callee, at))
                            && let Some(risk) = self.expr_risk(arg)
                        {
                            self.report(arg.span, state_id, risk);
                        }
                    }
                }
            }
            _ => {}
        }
        in_expr(value, &mut |part| self.part(part));
    }

    fn report(&mut self, span: Span, state_id: Id, risk: Risk) {
        if !self.seen.insert((span.start, span.end)) {
            return;
        }
        let state_name = self.c.state_display_name(self.file, state_id);
        self.findings.push(Finding {
            file: self.file,
            span,
            view_name: self.view_name.to_string(),
            state_name,
            risk,
        });
    }

    /// Checks whether `value` evaluates to or contains a risky view-created closure.
    fn expr_risk(&self, value: &'t Expr) -> Option<Risk> {
        match &value.kind {
            ExprKind::Small { body, .. } => self.closure_risk(value.span, body),
            ExprKind::Local(id) => self.tainted.get(id).copied(),
            ExprKind::Some(of) | ExprKind::Open(of) | ExprKind::New(of) | ExprKind::Raw(of) => {
                self.expr_risk(of)
            }
            ExprKind::Record { from, fields, .. } => {
                let mut acc = from.as_deref().and_then(|of| self.expr_risk(of));
                for (_, v) in fields {
                    acc = Risk::merge(acc, self.expr_risk(v));
                }
                acc
            }
            ExprKind::Case { values, .. } | ExprKind::List(values) => {
                let mut acc = None;
                for v in values {
                    acc = Risk::merge(acc, self.expr_risk(v));
                }
                acc
            }
            ExprKind::Map(entries) => {
                let mut acc = None;
                for (_, v) in entries {
                    acc = Risk::merge(acc, self.expr_risk(v));
                }
                acc
            }
            ExprKind::If {
                branches,
                otherwise,
            } => {
                let mut acc = None;
                for branch in branches {
                    if let Some(v) = &branch.body.value {
                        acc = Risk::merge(acc, self.expr_risk(v));
                    }
                }
                if let Some(block) = otherwise
                    && let Some(v) = &block.value
                {
                    acc = Risk::merge(acc, self.expr_risk(v));
                }
                acc
            }
            ExprKind::Match { arms, .. } => {
                let mut acc = None;
                for arm in arms {
                    if let Some(v) = &arm.body.value {
                        acc = Risk::merge(acc, self.expr_risk(v));
                    }
                }
                acc
            }
            _ => None,
        }
    }

    fn closure_risk(&self, span: Span, body: &'t Block) -> Option<Risk> {
        let mut inner_lets = self.lets.clone();
        let pauses = self.block_may_pause(body, &mut inner_lets);
        let view_state = self.block_uses_view_state(body)
            || (self.has_local_state
                && self.decl_scope.is_some()
                && self.block_uses_implicit_outer_scope(body));
        (pauses || view_state).then_some(Risk {
            closure: span,
            pauses,
            view_state,
        })
    }

    fn block_may_pause(&self, block: &'t Block, lets: &mut HashMap<LocalId, &'t Expr>) -> bool {
        for stmt in &block.statements {
            if self.stmt_may_pause(stmt, lets) {
                return true;
            }
        }
        block
            .value
            .as_deref()
            .is_some_and(|v| self.expr_may_pause(v, lets))
    }

    fn stmt_may_pause(&self, stmt: &'t Stmt, lets: &mut HashMap<LocalId, &'t Expr>) -> bool {
        match &stmt.kind {
            StmtKind::Together { .. } => true,
            StmtKind::Let {
                local,
                value,
                handler,
            } => {
                if matches!(self.locals[*local].kind, LocalKind::Let) {
                    lets.insert(*local, value);
                }
                self.expr_may_pause(value, lets) || self.handler_may_pause(handler, lets)
            }
            _ => {
                let mut found = false;
                in_statement(stmt, &mut |part| {
                    if !found {
                        found = match part {
                            Part::Block(b) => self.block_may_pause(b, lets),
                            Part::Expr(e) => self.expr_may_pause(e, lets),
                        };
                    }
                });
                found
            }
        }
    }

    fn handler_may_pause(
        &self,
        handler: &'t Option<Handler>,
        lets: &mut HashMap<LocalId, &'t Expr>,
    ) -> bool {
        if let Some(Handler {
            kind: HandlerKind::Block { body, .. },
            ..
        }) = handler
        {
            self.block_may_pause(body, lets)
        } else {
            false
        }
    }

    fn expr_may_pause(&self, value: &'t Expr, lets: &mut HashMap<LocalId, &'t Expr>) -> bool {
        match &value.kind {
            // An uncalled nested closure literal does not itself pause when created.
            ExprKind::Small { .. } => return false,
            ExprKind::Call(call) => {
                match &call.to {
                    Target::Decl(id) => {
                        if self.c.does(*id, Act::Pause) {
                            return true;
                        }
                        for (at, arg) in call.inputs.iter().enumerate() {
                            let Some(arg) = arg else { continue };
                            if self.c.acts.runs(*id, at) && self.fn_expr_may_pause(arg, lets, 0) {
                                return true;
                            }
                        }
                    }
                    Target::Effect(id, at) => {
                        if !self.c.is_told(*id, *at) && !self.c.reads_now(*id, *at) {
                            return true;
                        }
                    }
                    Target::Value(callee) => {
                        if self.expr_may_pause(callee, lets) {
                            return true;
                        }
                        if gives_nothing(&callee.ty) && self.fn_expr_may_pause(callee, lets, 0) {
                            return true;
                        }
                    }
                    Target::Scope(_, ScopeCall::Open | ScopeCall::Forget) => return true,
                    _ => {}
                }
                if let Some(scope) = &call.scope
                    && self.expr_may_pause(scope, lets)
                {
                    return true;
                }
                for arg in call.inputs.iter().flatten() {
                    if self.expr_may_pause(arg, lets) {
                        return true;
                    }
                }
                return false;
            }
            _ => {}
        }
        let mut found = false;
        in_expr(value, &mut |part| {
            if !found {
                found = match part {
                    Part::Block(b) => self.block_may_pause(b, lets),
                    Part::Expr(e) => self.expr_may_pause(e, lets),
                };
            }
        });
        found
    }

    fn fn_expr_may_pause(
        &self,
        value: &'t Expr,
        lets: &mut HashMap<LocalId, &'t Expr>,
        depth: usize,
    ) -> bool {
        if depth > 8 {
            return true;
        }
        match &value.kind {
            ExprKind::Small { body, .. } => self.block_may_pause(body, lets),
            ExprKind::Fn(Target::Decl(id)) => self.c.does(*id, Act::Pause),
            ExprKind::Fn(Target::Effect(id, at)) => {
                !self.c.is_told(*id, *at) && !self.c.reads_now(*id, *at)
            }
            ExprKind::Local(id) => {
                if let Some(&bound) = lets.get(id) {
                    self.fn_expr_may_pause(bound, lets, depth + 1)
                } else {
                    gives_nothing(&value.ty)
                }
            }
            ExprKind::Some(of) | ExprKind::Open(of) => self.fn_expr_may_pause(of, lets, depth + 1),
            ExprKind::If {
                branches,
                otherwise,
            } => {
                branches.iter().any(|b| {
                    b.body
                        .value
                        .as_deref()
                        .is_some_and(|v| self.fn_expr_may_pause(v, lets, depth + 1))
                }) || otherwise.as_ref().is_some_and(|b| {
                    b.value
                        .as_deref()
                        .is_some_and(|v| self.fn_expr_may_pause(v, lets, depth + 1))
                })
            }
            ExprKind::Match { arms, .. } => arms.iter().any(|a| {
                a.body
                    .value
                    .as_deref()
                    .is_some_and(|v| self.fn_expr_may_pause(v, lets, depth + 1))
            }),
            _ => gives_nothing(&value.ty),
        }
    }

    fn block_uses_view_state(&self, block: &'t Block) -> bool {
        let mut found = false;
        super::walk::each_expr(Part::Block(block), &mut |expr| {
            if found {
                return;
            }
            match &expr.kind {
                ExprKind::Local(id)
                    if matches!(self.locals[*id].kind, LocalKind::State | LocalKind::Source) =>
                {
                    found = true;
                }
                ExprKind::LocalSource { .. } => found = true,
                _ => {}
            }
        });
        found
    }

    fn block_uses_implicit_outer_scope(&self, block: &'t Block) -> bool {
        let mut found = false;
        super::walk::each_expr(Part::Block(block), &mut |expr| {
            if found {
                return;
            }
            match &expr.kind {
                ExprKind::Decl(id, None)
                    if self.c.decls[*id].member && self.c.decls[*id].scope.is_some() =>
                {
                    found = true;
                }
                ExprKind::Source {
                    of, scope: None, ..
                } if self.c.decls[*of].member && self.c.decls[*of].scope.is_some() => {
                    found = true;
                }
                ExprKind::ScopeInput(_, _, None) => found = true,
                ExprKind::Call(call) if call.scope.is_none() => {
                    if let Target::Decl(id) = call.to
                        && self.c.decls[id].scope.is_some()
                    {
                        found = true;
                    }
                }
                _ => {}
            }
        });
        found
    }
}

fn local_root(expr: &Expr) -> Option<LocalId> {
    match &expr.kind {
        ExprKind::Local(id) => Some(*id),
        ExprKind::Field(of, _)
        | ExprKind::Index(of, _)
        | ExprKind::Open(of)
        | ExprKind::Raw(of) => local_root(of),
        _ => None,
    }
}
