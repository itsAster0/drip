//! Sources: their states, what fetches them, and how a new answer goes into the old one. `docs/sources.md` says it in words.

use super::*;
use crate::build::SavedType;

/// Which state of a source it is.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) enum Own {
    Value,
    Updated,
    Old,
    Loading,
    Error,
    Fresh,
    Keep,
    /// The copy of `updated` that `source.state` reads without showing the source.
    SeenUpdated,
    /// The copy of `loading` that `source.state` reads without showing the source.
    SeenLoading,
}

/// A source of the module, by the places of its states and starts in the other tables.
pub(crate) struct Source {
    pub fetch: usize,
    pub value: usize,
    pub updated: usize,
    pub old: usize,
    pub loading: usize,
    pub error: usize,
    pub fresh: Option<usize>,
    pub keep: Option<usize>,
    pub seen_updated: Option<usize>,
    pub seen_loading: Option<usize>,
    pub changed: Vec<usize>,
}

impl Source {
    pub fn states(&self) -> impl Iterator<Item = usize> {
        let all = [self.value, self.updated, self.old, self.loading, self.error];
        all.into_iter()
            .chain(self.fresh)
            .chain(self.keep)
            .chain(self.seen_updated)
            .chain(self.seen_loading)
    }
}

/// Which fields of which records a fetch gives.
#[derive(Default)]
pub(super) struct Given {
    /// Those that some `Course { .. }` names, or that are set. A record without an entry is made by somebody else.
    fields: HashMap<Id, HashSet<usize>>,
    /// Records that come whole, out of a plugin.
    whole: HashSet<Id>,
    seen: HashSet<Id>,
}

impl Given {
    fn gives(&self, record: Id, field: usize) -> bool {
        let fields = self.fields.get(&record);
        self.whole.contains(&record) || fields.is_none_or(|it| it.contains(&field))
    }
}

/// What a source is, out of its declaration.
struct Parts<'t> {
    saved: Option<drip_code::Place>,
    inputs: &'t [Input],
    ty: &'t Type,
    fetch: &'t Body,
    fresh: Option<&'t Body>,
    keep: Option<&'t Body>,
}

impl<'t> Lower<'t> {
    fn source_parts(&self, id: Id) -> Parts<'t> {
        let DeclKind::Source {
            saved,
            inputs,
            ty,
            fetch,
            fresh_for,
            keep_for,
        } = &self.app.decls[id].kind
        else {
            unreachable!("only a source is asked for like this");
        };
        Parts {
            saved: *saved,
            inputs,
            ty,
            fetch: fetch.core(self.app),
            fresh: fresh_for.as_ref().map(|it| it.core(self.app)),
            keep: keep_for.as_ref().map(|it| it.core(self.app)),
        }
    }

    // The states and starts of a source.

    /// Whoever uses one state of a source needs all of it, because the engine fetches it.
    pub(super) fn source(&mut self, id: Id) -> usize {
        let fetch = self.function(Key::Fetch(id));
        if let Some(&at) = self.source_at.get(&id) {
            return at;
        }
        let at = self.tables.sources.len();
        self.source_at.insert(id, at);
        let name = format!("fetch {}", self.types.path(id));
        let fetch = self.start_of(fetch, name);
        self.tables.sources.push(Source {
            fetch,
            value: 0,
            updated: 0,
            old: 0,
            loading: 0,
            error: 0,
            fresh: None,
            keep: None,
            seen_updated: None,
            seen_loading: None,
            changed: vec![],
        });
        let parts = self.source_parts(id);
        let seen = self.state_readers.contains(&id);
        let mut state = |own| self.state(&Hidden::Source(id, own));
        let all = [Own::Value, Own::Updated, Own::Old, Own::Loading, Own::Error].map(&mut state);
        let fresh = parts.fresh.map(|_| state(Own::Fresh));
        let keep = parts.keep.map(|_| state(Own::Keep));
        let seen_updated = seen.then(|| state(Own::SeenUpdated));
        let seen_loading = seen.then(|| state(Own::SeenLoading));
        let listeners = self.listeners(id).into_iter();
        let changed = listeners.map(|on| self.changed_start(on).0).collect();
        let source = &mut self.tables.sources[at];
        [
            source.value,
            source.updated,
            source.old,
            source.loading,
            source.error,
        ] = all;
        (source.fresh, source.keep, source.changed) = (fresh, keep, changed);
        source.seen_updated = seen_updated;
        source.seen_loading = seen_loading;
        at
    }

    /// The type of a state, its name, the scope that it's in, and where it's saved (if at all).
    pub(super) fn source_state(
        &self,
        id: Id,
        own: Own,
    ) -> (Type, String, Option<Id>, Option<drip_code::Place>) {
        let parts = self.source_parts(id);
        let (name, ty) = match own {
            Own::Value => ("", self.value_named(id)),
            // When the type of the value changes, the time doesn't count any more either.
            Own::Updated => (" updated", Type::maybe(Type::Int)),
            Own::Old => (" old", Type::Bool),
            Own::Loading => (" loading", Type::Bool),
            Own::Error => (" error", Type::maybe(Type::named(self.types.error, &[]))),
            Own::Fresh => (" fresh", Type::Int),
            Own::Keep => (" keep", Type::Int),
            Own::SeenUpdated => (" state updated", Type::maybe(Type::Int)),
            Own::SeenLoading => (" state loading", Type::Bool),
        };
        let kept = matches!(own, Own::Value | Own::Updated | Own::Old);
        let name = format!("{}{name}", self.types.path(id));
        (
            ty,
            name,
            self.source_scope(id),
            parts.saved.filter(|_| kept),
        )
    }

    /// Everything about the value counts for its time too, or an old time would make an empty value look fresh.
    pub(super) fn source_means(&self, id: Id, own: Own) -> String {
        let (ty, ..) = self.source_state(id, own);
        let means = self.types.means(&ty, &mut vec![]);
        if !matches!(own, Own::Updated | Own::SeenUpdated) {
            return means;
        }
        format!("{means} of {}", self.whole_type(&self.value_named(id)))
    }

    /// A type with the fields of all records in it.
    fn whole_type(&self, ty: &Type) -> String {
        let mut records = vec![];
        self.records_in(&self.types.stored(ty), &mut |id, of| {
            let one = (id, of.clone());
            let new = !records.contains(&one);
            if new {
                records.push(one);
            }
            new
        });
        let mut text = self.types.means(ty, &mut vec![]);
        for (id, of) in &records {
            text += &format!(", {}", self.types.name_of(*id, of));
        }
        text
    }

    /// What `value` holds.
    pub(super) fn value_type(&self, id: Id) -> Type {
        self.types.stored(&self.value_named(id))
    }

    /// The same as the source has it. A list and a map are never `nil`.
    fn value_named(&self, id: Id) -> Type {
        self.in_source(self.source_parts(id).ty)
    }

    /// What the state of a source holds that fetches this type.
    pub(super) fn in_source(&self, ty: &Type) -> Type {
        match self.types.stored(ty) {
            Type::List(_) | Type::Map(..) => ty.clone(),
            _ => Type::maybe(ty.clone()),
        }
    }

    /// The scope of the states of a source. With inputs, each set of them has one of its own.
    pub(super) fn source_scope(&self, id: Id) -> Option<Id> {
        if self.source_parts(id).inputs.is_empty() {
            self.app.decls[id].scope
        } else {
            Some(id)
        }
    }

    /// Starts a function in the scope of a source, with its inputs as the first locals.
    fn start_source(&mut self, id: FuncId, source: Id, body: &'t Body) {
        let decl = &self.app.decls[source];
        let code = Code {
            file: decl.file,
            owner: source,
            of: [].into(),
            locals: &body.locals,
            slots: HashMap::new(),
            sources: HashMap::new(),
            scope: None,
        };
        self.start(id, code, decl.span);
        self.runs_in(self.source_scope(source));
        for (at, input) in self.source_parts(source).inputs.iter().enumerate() {
            let slots = self.scope_input(source, at, None, &self.types.stored(&input.ty));
            self.f.code.slots.insert(at, slots);
        }
    }

    fn body_value(&mut self, body: &'t Body, want: &Type) -> Vec<Slot> {
        match &body.block.value {
            Some(value) => self.expr_as(value, want),
            None => self.zeros(want),
        }
    }

    /// The first value of one of the states.
    pub(super) fn source_first(&mut self, id: FuncId, source: Id, own: Own) {
        let parts = self.source_parts(source);
        let age = match own {
            Own::Fresh => parts.fresh,
            Own::Keep => parts.keep,
            _ => None,
        };
        self.start_source(id, source, age.unwrap_or(parts.fetch));
        self.f.first = true;
        let (ty, _, _, saved) = self.source_state(source, own);
        if saved.is_some() {
            let state = self.state_at[&Hidden::Source(source, own)];
            self.keep(state, &ty);
            if own == Own::Value {
                self.keep_older(state, source, true);
            }
        }
        let ty = self.types.stored(&ty);
        self.gives(&ty);
        let slots = match age {
            Some(age) => self.body_value(age, &ty),
            None => self.zeros(&ty),
        };
        self.give(slots);
    }

    /// What sets `fresh for` or `keep for` again, unless it's always the same.
    pub(super) fn age_start(&mut self, source: Id, own: Own) -> Option<usize> {
        let parts = self.source_parts(source);
        let (body, name) = match own {
            Own::Fresh => (parts.fresh?, "fresh"),
            Own::Keep => (parts.keep?, "keep"),
            _ => return None,
        };
        let value = body.block.value.as_ref()?;
        if matches!(value.kind, ExprKind::Int(_)) {
            return None;
        }
        let func = self.function(Key::Age(source, own));
        let name = format!("{} {name}", self.types.path(source));
        let at = self.start_of(func, name);
        self.tables.starts[at].after = true;
        Some(at)
    }

    pub(super) fn age(&mut self, id: FuncId, source: Id, own: Own) {
        let parts = self.source_parts(source);
        let body = if own == Own::Fresh {
            parts.fresh
        } else {
            parts.keep
        };
        self.start_source(id, source, body.expect("it was just there"));
        self.gives(&Type::Nil);
        let new = self.body_value(body.expect("it was just there"), &Type::Int);
        let scope = self.f.code.scope.map(|(_, slot)| slot);
        let state = Hidden::Source(source, own);
        let old = self.state_in(&state, scope);
        let same = self.same(&new, &Type::Int, &old, &Type::Int);
        let (yes, no) = (self.block(), self.block());
        self.end(End::If {
            test: same,
            yes,
            no,
        });
        self.begin(no);
        self.write_state(&state, scope, new);
        self.jump(yes);
        self.begin(yes);
        self.give(vec![]);
    }

    // What the language says about a source.

    /// The scope with the states of a source, for these inputs.
    pub(super) fn source_place(&mut self, value: &'t Expr) -> Option<(Id, Option<Slot>)> {
        if let ExprKind::Local(local) = value.kind
            && let Some(&id) = self.f.code.sources.get(&local)
        {
            let scope = self
                .f
                .code
                .slots
                .get(&local)
                .and_then(|slots| slots.first().copied());
            return Some((id, scope));
        }
        let ExprKind::Source { of, scope, inputs } = &value.kind else {
            self.cannot(
                value.span,
                "A source as a value can't run yet",
                "name the source itself here",
            );
            return None;
        };
        let id = *of;
        let parts = self.source_parts(id);
        if parts.inputs.is_empty() {
            return Some((id, self.scope_of(id, scope.as_deref())));
        }
        if self.f.first {
            self.cannot(
                value.span,
                "A first value can't use a source with inputs yet",
                "",
            );
        }
        let kind = self.types.scope(id);
        let mut from = vec![];
        from.extend(self.scope_of(id, scope.as_deref()));
        let types = self.input_types(id, parts.inputs, &[].into());
        let given = self.given(id, parts.inputs, inputs, &types, &[].into());
        for (slots, input) in given.iter().zip(parts.inputs) {
            from.push(self.scope_key(slots, input));
        }
        let ty = self.raw(Raw::Scope(kind));
        Some((id, Some(self.fresh(What::Place(kind), ty, from))))
    }

    /// Finds parameterized sources that have a catch-all `answer(source, ..)`.
    pub(super) fn find_source_answers(&mut self, roots: &[Id]) {
        let mut found: HashMap<Id, bool> = HashMap::new();
        let mut scan = |body: &'t Body| {
            each_expr(Part::Block(&body.block), &mut |value| {
                let ExprKind::Call(call) = &value.kind else {
                    return;
                };
                if !matches!(call.to, Target::Answer) {
                    return;
                }
                let [Some(of), Some(with), ..] = &*call.inputs else {
                    return;
                };
                let ExprKind::Source { of: id, inputs, .. } = &of.kind else {
                    return;
                };
                if inputs.is_empty() || !inputs.iter().all(Option::is_none) {
                    return;
                }
                let pure = self.answer_is_pure(with);
                found
                    .entry(*id)
                    .and_modify(|it| *it &= pure)
                    .or_insert(pure);
            });
        };
        for decl in &self.app.decls {
            match &decl.kind {
                DeclKind::Fn(f)
                | DeclKind::View(f)
                | DeclKind::Screen(f)
                | DeclKind::Behavior(f) => {
                    if let Some(body) = &f.body {
                        scan(body.core(self.app));
                    }
                }
                DeclKind::On(on) => scan(&on.core(self.app).body),
                _ => {}
            }
        }
        if self.test {
            for &id in roots {
                if let DeclKind::Test(body) | DeclKind::Always(body) = &self.app.decls[id].kind {
                    scan(body.core(self.app));
                }
            }
        }
        self.source_answers = found;
    }

    fn answer_is_pure(&self, with: &'t Expr) -> bool {
        if !matches!(self.ty(&with.ty), Type::Fn(..)) {
            return true;
        }
        let mut pure = true;
        match &with.kind {
            ExprKind::Fn(Target::Decl(id)) => {
                if let DeclKind::Fn(f) = &self.app.decls[*id].kind {
                    pure = !f.does.changes && !f.does.pauses;
                } else {
                    pure = false;
                }
            }
            ExprKind::Small { body, .. } => {
                fn check_block<'a>(lower: &Lower<'a>, block: &'a Block, pure: &mut bool) {
                    for stmt in &block.statements {
                        if matches!(stmt.kind, StmtKind::Set { .. }) {
                            *pure = false;
                        }
                        in_statement(stmt, &mut |part| match part {
                            Part::Block(b) => check_block(lower, b, pure),
                            Part::Expr(e) => check_expr(lower, e, pure),
                        });
                    }
                    if let Some(value) = &block.value {
                        check_expr(lower, value, pure);
                    }
                }
                fn check_expr<'a>(lower: &Lower<'a>, expr: &'a Expr, pure: &mut bool) {
                    if let ExprKind::Call(call) = &expr.kind {
                        match &call.to {
                            Target::Decl(id) => {
                                if let DeclKind::Fn(f) = &lower.app.decls[*id].kind {
                                    if f.does.changes || f.does.pauses || lower.is_change(*id) {
                                        *pure = false;
                                    }
                                } else {
                                    *pure = false;
                                }
                            }
                            _ => *pure = false,
                        }
                    }
                    in_expr(expr, &mut |part| match part {
                        Part::Block(b) => check_block(lower, b, pure),
                        Part::Expr(e) => check_expr(lower, e, pure),
                    });
                }
                check_block(self, body, &mut pure);
            }
            _ => pure = false,
        }
        pure
    }

    /// The function type of a catch-all answer for a parameterized source: `(inputs..) -> T!`.
    pub(super) fn source_answer_type(&self, id: Id) -> Type {
        let parts = self.source_parts(id);
        let inputs = self.input_types(id, parts.inputs, &[].into());
        let ty = self.types.stored(parts.ty);
        let result = Type::OrError(ty.into(), self.types.error);
        Type::Fn(inputs.into(), result.into())
    }

    /// Whether the current function may safely execute `SetS` (not drawing, not a first value, not a pure helper).
    fn can_write_state(&self) -> bool {
        if self.f.first || self.f.view {
            return false;
        }
        if self.f.test.is_some() {
            return true;
        }
        match &self.app.decls[self.f.code.owner].kind {
            DeclKind::Test(_) | DeclKind::On(_) | DeclKind::Source { .. } => true,
            DeclKind::Fn(f) => f.does.changes || f.does.pauses,
            _ => false,
        }
    }

    /// Evaluates and stores a catch-all answer into `scope` (a `many` scope of `id`), unless an exact
    /// answer (`updated == (false, 1)`) or the current catch-all version is already stored there.
    fn fill_catch_all(&mut self, id: Id, scope: Slot) {
        if !self.source_answers.contains_key(&id) {
            return;
        }
        let parent_scope = self.app.decls[id]
            .scope
            .and_then(|want| self.around(scope, id, want));
        let done = self.block();
        let ver = self.state_in(&Hidden::SourceAnswerVer(id), parent_scope)[0];
        let zero = self.int(0);
        let none = self.act(Op::EqI, Raw::Bool, &[ver, zero]);
        let has_ver = self.block();
        self.end(End::If {
            test: none,
            yes: done,
            no: has_ver,
        });
        self.begin(has_ver);

        let updated = self.state_in(&Hidden::Source(id, Own::Updated), Some(scope));
        let check_hand = self.block();
        let apply = self.block();
        // If updated[0] is true, it was fetched before the catch-all — overwrite with catch-all.
        self.end(End::If {
            test: updated[0],
            yes: apply,
            no: check_hand,
        });
        self.begin(check_hand);
        // Exact answer (`(false, 1)`) always takes priority over any catch-all.
        let one = self.int(1);
        let exact = self.act(Op::EqI, Raw::Bool, &[updated[1], one]);
        let check_same = self.block();
        self.end(End::If {
            test: exact,
            yes: done,
            no: check_same,
        });
        self.begin(check_same);
        let two = self.int(2);
        let want = self.act(Op::AddI, Raw::Int, &[ver, two]);
        let same_ver = self.act(Op::EqI, Raw::Bool, &[updated[1], want]);
        self.end(End::If {
            test: same_ver,
            yes: done,
            no: apply,
        });

        self.begin(apply);
        let two = self.int(2);
        let want = self.act(Op::AddI, Raw::Int, &[ver, two]);
        let fn_ty = self.source_answer_type(id);
        let answer = self.state_in(&Hidden::SourceAnswer(id), parent_scope);
        let has_fn = self.block();
        let closure = self.is_there(&answer, &Type::maybe(fn_ty.clone()), has_fn, done);
        self.begin(has_fn);
        let parts = self.source_parts(id);
        let types = self.input_types(id, parts.inputs, &[].into());
        let mut args = closure;
        for (at, ty) in types.iter().enumerate() {
            args.extend(self.key_in(scope, at, ty));
        }
        let ty = self.types.stored(parts.ty);
        let error = self.types.error;
        let result = Type::OrError(ty.clone().into(), error);
        let at = self.types.function(&fn_ty);
        self.report_type();
        let given = self.call_value_of(at, args, &result);
        let (failed, why, value) = self.parts(given, error);
        let (yes, no, finish) = (self.block(), self.block(), self.block());
        self.end(End::If {
            test: failed,
            yes,
            no,
        });
        self.begin(yes);
        let empty = self.zeros(&self.value_type(id));
        self.write_state(&Hidden::Source(id, Own::Value), Some(scope), empty);
        self.write_error(id, Some(scope), Some(why));
        self.jump(finish);
        self.begin(no);
        let value = self.adapt(value, &ty, &self.value_type(id));
        self.write_state(&Hidden::Source(id, Own::Value), Some(scope), value);
        self.write_error(id, Some(scope), None);
        self.jump(finish);
        self.begin(finish);
        let no_bool = self.bool(false);
        self.write_source(id, Some(scope), Own::Updated, vec![no_bool, want]);
        self.write_state(&Hidden::Source(id, Own::Old), Some(scope), vec![no_bool]);
        self.jump(done);
        self.begin(done);
    }

    /// Evaluates a pure catch-all answer without writing state, for pure helper functions reading `.value` / `.error`
    /// before any event has populated `scope`.
    fn pure_catch_all_field(
        &mut self,
        id: Id,
        scope: Slot,
        own: Own,
        stored: Vec<Slot>,
    ) -> Vec<Slot> {
        let field_ty = self.types.stored(&self.source_state(id, own).0);
        let parent_scope = self.app.decls[id]
            .scope
            .and_then(|want| self.around(scope, id, want));
        self.joined(&field_ty, |lower, out, done| {
            let keep_stored = lower.block();
            let ver = lower.state_in(&Hidden::SourceAnswerVer(id), parent_scope)[0];
            let zero = lower.int(0);
            let none = lower.act(Op::EqI, Raw::Bool, &[ver, zero]);
            let has_ver = lower.block();
            lower.end(End::If {
                test: none,
                yes: keep_stored,
                no: has_ver,
            });
            lower.begin(has_ver);

            let updated = lower.state_in(&Hidden::Source(id, Own::Updated), Some(scope));
            let check_hand = lower.block();
            let eval = lower.block();
            lower.end(End::If {
                test: updated[0],
                yes: eval,
                no: check_hand,
            });
            lower.begin(check_hand);
            let one = lower.int(1);
            let exact = lower.act(Op::EqI, Raw::Bool, &[updated[1], one]);
            let check_same = lower.block();
            lower.end(End::If {
                test: exact,
                yes: keep_stored,
                no: check_same,
            });
            lower.begin(check_same);
            let two = lower.int(2);
            let want = lower.act(Op::AddI, Raw::Int, &[ver, two]);
            let same_ver = lower.act(Op::EqI, Raw::Bool, &[updated[1], want]);
            lower.end(End::If {
                test: same_ver,
                yes: keep_stored,
                no: eval,
            });

            lower.begin(eval);
            match own {
                Own::Loading | Own::Old | Own::Updated => {
                    let zeros = lower.zeros(&field_ty);
                    lower.copy_all(&zeros, out);
                    lower.jump(done);
                }
                Own::Value | Own::Error => {
                    let fn_ty = lower.source_answer_type(id);
                    let answer = lower.state_in(&Hidden::SourceAnswer(id), parent_scope);
                    let has_fn = lower.block();
                    let closure =
                        lower.is_there(&answer, &Type::maybe(fn_ty.clone()), has_fn, keep_stored);
                    lower.begin(has_fn);
                    let parts = lower.source_parts(id);
                    let types = lower.input_types(id, parts.inputs, &[].into());
                    let mut args = closure;
                    for (at, ty) in types.iter().enumerate() {
                        args.extend(lower.key_in(scope, at, ty));
                    }
                    let ty = lower.types.stored(parts.ty);
                    let error = lower.types.error;
                    let result = Type::OrError(ty.clone().into(), error);
                    let at = lower.types.function(&fn_ty);
                    lower.report_type();
                    let given = lower.call_value_of(at, args, &result);
                    let (failed, why, value) = lower.parts(given, error);
                    let (yes, no) = (lower.block(), lower.block());
                    lower.end(End::If {
                        test: failed,
                        yes,
                        no,
                    });
                    lower.begin(yes);
                    let slots = if own == Own::Error {
                        lower.some(why, &field_ty)
                    } else {
                        lower.zeros(&field_ty)
                    };
                    lower.copy_all(&slots, out);
                    lower.jump(done);
                    lower.begin(no);
                    let slots = if own == Own::Value {
                        lower.adapt(value, &ty, &field_ty)
                    } else {
                        lower.zeros(&field_ty)
                    };
                    lower.copy_all(&slots, out);
                    lower.jump(done);
                }
                _ => {
                    lower.copy_all(&stored, out);
                    lower.jump(done);
                }
            }

            lower.begin(keep_stored);
            lower.copy_all(&stored, out);
            lower.jump(done);
        })
    }

    /// `courses.value` and the others, by the place of the field in `Source`.
    pub(super) fn source_field(&mut self, value: &'t Expr, field: usize) -> Option<Vec<Slot>> {
        let (id, scope) = self.source_place(value)?;
        if let Some(place) = scope
            && self.source_answers.contains_key(&id)
            && self.can_write_state()
        {
            self.fill_catch_all(id, place);
        }
        if field == 5 {
            let quiet = self.state_readers.contains(&id);
            debug_assert!(quiet, "`seen.rs` missed somebody who reads `.state`");
            // Without the quiet copies the values are still right, only the view counts as one that shows the source.
            let [loading, updated] = match quiet {
                true => [Own::SeenLoading, Own::SeenUpdated],
                false => [Own::Loading, Own::Updated],
            };
            let loading = self.state_in(&Hidden::Source(id, loading), scope);
            let updated = self.state_in(&Hidden::Source(id, updated), scope);
            let state_id = self.names["SourceState"][0];
            let of: Rc<[Type]> = [].into();
            let row = self.types.row(state_id, &of);
            self.report_type();
            let raw = self.raw(Raw::Record(row.record));
            let mut slots = loading;
            slots.extend(updated);
            let fields: Vec<u16> = (0..slots.len() as u16).collect();
            return Some(vec![self.fresh(What::New(fields), raw, slots)]);
        }
        let own = [Own::Value, Own::Loading, Own::Error, Own::Updated, Own::Old]
            .get(field)
            .copied()?;
        let stored = self.state_in(&Hidden::Source(id, own), scope);
        if let Some(place) = scope
            && !self.can_write_state()
            && !self.f.first
            && !self.f.view
            && self.source_answers.get(&id) == Some(&true)
        {
            return Some(self.pure_catch_all_field(id, place, own, stored));
        }
        Some(stored)
    }

    /// Sets a state of a source, and the quiet copy that `source.state` reads when it is loading or updated.
    fn write_source(&mut self, id: Id, scope: Option<Slot>, own: Own, slots: Vec<Slot>) {
        let mirror = match own {
            Own::Loading => Own::SeenLoading,
            Own::Updated => Own::SeenUpdated,
            _ => {
                self.write_state(&Hidden::Source(id, own), scope, slots);
                return;
            }
        };
        self.write_state(&Hidden::Source(id, own), scope, slots.clone());
        if self.state_readers.contains(&id) {
            self.write_state(&Hidden::Source(id, mirror), scope, slots);
        }
    }

    /// `courses.value` as something that can be set.
    pub(super) fn source_spot(&mut self, value: &'t Expr) -> Option<(Hidden, Option<Slot>)> {
        let (id, scope) = self.source_place(value)?;
        Some((Hidden::Source(id, Own::Value), scope))
    }

    /// `refresh`, `expire` and `get`. Nothing for any other function.
    pub(super) fn source_call(&mut self, id: Id, call: &'t Call) -> Option<(Vec<Slot>, Type)> {
        let Some(Some(of)) = call.inputs.first() else {
            return None;
        };
        if self.is_language(id, "give")
            && let [_, Some(value)] = &*call.inputs
        {
            let to = self.ty(&of.ty);
            let Type::Fn(takes, _) = &to else {
                unreachable!("`Connected` is a function");
            };
            let mut slots = self.expr(of);
            slots.extend(self.expr_as(value, &takes[0]));
            let at = self.types.function(&to);
            self.report_type();
            self.call_value_of(at, slots, &Type::Nil);
            return Some((vec![], Type::Nil));
        }
        let Type::Named(kind, _) = &of.ty else {
            return None;
        };
        let source = self.names["Source"].contains(kind);
        let name = ["refresh", "expire", "get"]
            .into_iter()
            .find(|name| source && self.is_language(id, name))?;
        let Some((source, scope)) = self.source_place(of) else {
            return Some((vec![], Type::Never));
        };
        if name == "get" {
            return Some(self.source_get(source, scope));
        }
        if let Some(place) = scope
            && self.source_answers.contains_key(&source)
        {
            self.fill_catch_all(source, place);
        }
        let own = if name == "refresh" {
            Own::Loading
        } else {
            Own::Old
        };
        let yes = self.bool(true);
        self.write_source(source, scope, own, vec![yes]);
        Some((vec![], Type::Nil))
    }

    pub(super) fn again_body(&mut self, source: Id) {
        self.runs_in(self.source_scope(source));
        self.gives(&Type::Nil);
        let scope = self.f.code.scope.map(|it| it.1);
        let yes = self.bool(true);
        self.write_source(source, scope, Own::Loading, vec![yes]);
        self.give(vec![]);
    }

    fn source_get(&mut self, id: Id, scope: Option<Slot>) -> (Vec<Slot>, Type) {
        if let Some(place) = scope
            && self.source_answers.contains_key(&id)
        {
            self.fill_catch_all(id, place);
        }
        let ty = self.types.stored(self.source_parts(id).ty);
        let kept = self.value_type(id);
        let result = Type::OrError(ty.clone().into(), self.types.error);
        let slots = self.joined(&result, |lower, out, done| {
            let fetch = lower.block();
            let test = |lower: &mut Self, slot, good: bool| {
                let next = lower.block();
                let (yes, no) = if good { (next, fetch) } else { (fetch, next) };
                lower.end(End::If {
                    test: slot,
                    yes,
                    no,
                });
                lower.begin(next);
            };
            let old = lower.state_in(&Hidden::Source(id, Own::Old), scope)[0];
            test(lower, old, false);
            let updated = lower.state_in(&Hidden::Source(id, Own::Updated), scope);
            let (there, by_hand) = (lower.block(), lower.block());
            lower.end(End::If {
                test: updated[0],
                yes: there,
                no: by_hand,
            });
            lower.begin(by_hand);
            let zero = lower.int(0);
            let never = lower.act(Op::EqI, Raw::Bool, &[updated[1], zero]);
            let check_err = lower.block();
            lower.end(End::If {
                test: never,
                yes: fetch,
                no: check_err,
            });
            lower.begin(check_err);
            let err_ty = Type::maybe(Type::named(lower.types.error, &[]));
            let err = lower.state_in(&Hidden::Source(id, Own::Error), scope);
            let has_err = lower.block();
            let why = lower.is_there(&err, &err_ty, has_err, there);
            lower.begin(has_err);
            let mut failed = vec![lower.bool(true)];
            failed.extend(why);
            failed.extend(lower.zeros(&ty));
            lower.copy_all(&failed, out);
            lower.jump(done);

            lower.begin(there);
            let value = lower.state_in(&Hidden::Source(id, Own::Value), scope);
            let value = if kept == ty {
                value
            } else {
                let there = lower.block();
                let inner = lower.is_there(&value, &kept, there, fetch);
                lower.begin(there);
                lower.inside(value, &kept, &ty, inner)
            };
            let value = lower.adapt(value, &ty, &result);
            lower.copy_all(&value, out);
            lower.jump(done);

            lower.begin(fetch);
            let at = lower.source(id);
            let start = lower.tables.sources[at].fetch;
            let from = scope.into_iter().collect();
            let given = lower.gives_all(What::Single(start), from, &result);
            lower.copy_all(&given, out);
            lower.jump(done);
        });
        (slots, result)
    }

    /// `answer(courses, ..)`: the value by hand. The engine never fetches it after that.
    pub(super) fn answer_source(&mut self, call: &'t Call, span: Span) {
        let [Some(of), Some(with), ..] = &*call.inputs else {
            return self.own_mistake(span, "an answer without a value");
        };
        if let ExprKind::Source {
            of: id,
            scope: given_scope,
            inputs,
        } = &of.kind
            && !inputs.is_empty()
            && inputs.iter().all(Option::is_none)
        {
            let id = *id;
            self.source(id);
            let parent_scope = self.scope_of(id, given_scope.as_deref());
            let fn_ty = self.source_answer_type(id);
            let Type::Fn(_, result) = &fn_ty else {
                unreachable!("a catch-all source answer is always a function");
            };
            let ty = self.types.stored(self.source_parts(id).ty);
            let own = self.ty(&with.ty);
            let function = if matches!(own, Type::Fn(..)) && !matches!(ty, Type::Fn(..)) {
                let value = self.expr(with);
                if own == fn_ty {
                    value[0]
                } else {
                    let wrap = self.function(Key::Wrap(own, fn_ty.clone()));
                    self.closure(wrap, &fn_ty, value, "wrap".into())
                }
            } else {
                let (func, takes) = self.alone(with, result, vec![]);
                let slots = self.call_function(func, takes, result);
                let always = self.function(Key::Always(fn_ty.clone()));
                self.closure(always, &fn_ty, slots, "always".into())
            };
            let kept = self.some(vec![function], &Type::maybe(fn_ty));
            self.write_state(&Hidden::SourceAnswer(id), parent_scope, kept);
            let old_ver = self.state_in(&Hidden::SourceAnswerVer(id), parent_scope)[0];
            let one = self.int(1);
            let new_ver = self.act(Op::AddI, Raw::Int, &[old_ver, one]);
            self.write_state(&Hidden::SourceAnswerVer(id), parent_scope, vec![new_ver]);
            return;
        }
        let Some((id, scope)) = self.source_place(of) else {
            return;
        };
        let ty = self.types.stored(self.source_parts(id).ty);
        let error = self.types.error;
        let result = Type::OrError(ty.clone().into(), error);
        let own = self.ty(&with.ty);
        let given = if let Type::Fn(_, gives) = &own
            && !matches!(ty, Type::Fn(..))
        {
            let value = self.expr(with);
            let at = self.types.function(&own);
            let slots = self.call_value_of(at, value, gives);
            self.adapt(slots, gives, &result)
        } else {
            // `fail` ends only the function that gives the answer.
            let (func, takes) = self.alone(with, &result, vec![]);
            self.call_function(func, takes, &result)
        };
        let (failed, why, value) = self.parts(given, error);
        let (yes, no, done) = (self.block(), self.block(), self.block());
        self.end(End::If {
            test: failed,
            yes,
            no,
        });
        self.begin(yes);
        self.write_error(id, scope, Some(why));
        self.jump(done);
        self.begin(no);
        let value = self.adapt(value, &ty, &self.value_type(id));
        self.write_state(&Hidden::Source(id, Own::Value), scope, value);
        self.write_error(id, scope, None);
        self.jump(done);
        self.begin(done);
        let (no, one) = (self.bool(false), self.int(1));
        self.write_source(id, scope, Own::Updated, vec![no, one]);
        self.write_state(&Hidden::Source(id, Own::Old), scope, vec![no]);
    }

    fn write_error(&mut self, id: Id, scope: Option<Slot>, why: Option<Vec<Slot>>) {
        let ty = Type::maybe(Type::named(self.types.error, &[]));
        let slots = match why {
            Some(why) => self.some(why, &ty),
            None => self.zeros(&ty),
        };
        self.write_state(&Hidden::Source(id, Own::Error), scope, slots);
    }

    // Changes.

    /// The source that `on courses.changed` is about.
    pub(super) fn listens(&self, event: &'t Event) -> Option<&'t Expr> {
        let Event::Value(Expr {
            kind: ExprKind::Call(call),
            ..
        }) = event
        else {
            return None;
        };
        let Target::Decl(id) = call.to else {
            return None;
        };
        let of = call.inputs.first()?.as_ref();
        of.filter(|_| self.is_language(id, "changed"))
    }

    /// Every `on` that hears of the changes of this source, in any scope.
    fn listeners(&self, source: Id) -> Vec<Id> {
        let decls = &self.app.decls;
        let hears = |on: &Id| {
            let DeclKind::On(it) = &decls[*on].kind else {
                return false;
            };
            let of = self.listens(&it.core(self.app).event).map(|of| &of.kind);
            matches!(of, Some(ExprKind::Source { of, .. }) if *of == source)
        };
        (0..decls.len()).filter(hears).collect()
    }

    /// Whether an `on` is about the scope and/or inputs that this place has. It gets its own scope and that of the source.
    pub(super) fn hears(&mut self, id: FuncId, on: Id) {
        let app = self.app;
        let DeclKind::On(it) = &app.decls[on].kind else {
            unreachable!("only an `on` hears of changes");
        };
        let it = it.core(app);
        self.start_decl(id, on, &it.body.locals);
        self.gives(&Type::Bool);
        let of = self.listens(&it.event).map(|of| &of.kind);
        let Some(ExprKind::Source { of, scope, inputs }) = of else {
            unreachable!("a source has it as a listener");
        };
        let parts = self.source_parts(*of);
        let place_scope = self
            .source_scope(*of)
            .expect("a filtered source has a scope");
        let place = self.input(&Type::named(place_scope, &[]))[0];
        if let Some(target_scope) = scope {
            let want_scope = app.decls[*of]
                .scope
                .expect("a scoped source has an enclosing scope");
            let actual = if parts.inputs.is_empty() {
                place
            } else {
                self.around(place, *of, want_scope)
                    .expect("a source's place is inside its scope")
            };
            let target = self.expr(target_scope);
            let scope_ty = Type::named(want_scope, &[]);
            self.need_same(&scope_ty, &target, &[actual], false);
        }
        if !parts.inputs.is_empty() {
            let types = self.input_types(*of, parts.inputs, &[].into());
            let given = self.given(*of, parts.inputs, inputs, &types, &[].into());
            for (at, (slots, ty)) in given.iter().zip(&types).enumerate() {
                let own = self.key_in(place, at, ty);
                self.need_same(ty, slots, &own, false);
            }
        }
        self.answer(true);
    }

    /// Puts the changes of the running fetch where an `on` finds them.
    fn tell_changes(&mut self, source: Id, on: Id, changes: Slot) {
        let done = self.block();
        let own = self.f.code.scope;
        let scope = self.app.decls[on].scope.map(|want| {
            let around = own.and_then(|(id, slot)| self.around(slot, id, want));
            around.unwrap_or_else(|| {
                // Nobody hears of it when that scope isn't open.
                let open = self.current(want);
                let yes = self.block();
                self.end(End::If {
                    test: open[0],
                    yes,
                    no: done,
                });
                self.begin(yes);
                open[1]
            })
        });
        let has_scope_filter = match &self.app.decls[on].kind {
            DeclKind::On(it) => matches!(
                self.listens(&it.core(self.app).event).map(|of| &of.kind),
                Some(ExprKind::Source { scope: Some(_), .. })
            ),
            _ => false,
        };
        if !self.source_parts(source).inputs.is_empty() || has_scope_filter {
            let hears = self.function(Key::Hears(on));
            let place = own.map(|(_, slot)| slot);
            let from = scope.into_iter().chain(place).collect();
            let test = self.call_function(hears, from, &Type::Bool)[0];
            let yes = self.block();
            self.end(End::If {
                test,
                yes,
                no: done,
            });
            self.begin(yes);
        }
        let pending = Hidden::Changes(on);
        let list = self.types.stored(&self.changes_type(on));
        if let Type::List(change) = &list {
            let before = self.state_in(&pending, scope);
            let both = [before, vec![changes]].concat();
            let all = self.call_language("both", &[(**change).clone()], both, &list);
            self.write_state(&pending, scope, all);
        }
        self.jump(done);
        self.begin(done);
    }

    /// The type of the changes that wait for an `on`.
    pub(super) fn changes_type(&self, on: Id) -> Type {
        let DeclKind::On(on) = &self.app.decls[on].kind else {
            return Type::Nil;
        };
        let event = &on.core(self.app).event;
        let Some(Type::Named(_, of)) = self.listens(event).map(|of| &of.ty) else {
            return Type::Nil;
        };
        match &of[0] {
            Type::List(of) => Type::list(Type::named(self.names["Change"][0], &[(**of).clone()])),
            _ => Type::Nil,
        }
    }

    pub(super) fn changed_start(&mut self, on: Id) -> (usize, FuncId) {
        let func = self.function(Key::Changed(on));
        let name = format!("{} changed", self.on_name(on));
        (self.start_of(func, name), func)
    }

    /// Takes the changes that wait, and gives them to the `on`.
    pub(super) fn changed(&mut self, id: FuncId, decl: Id) {
        let app = self.app;
        let DeclKind::On(on) = &app.decls[decl].kind else {
            unreachable!("only an `on` hears of changes");
        };
        let on = on.core(app);
        self.start_decl(id, decl, &on.body.locals);
        self.gives(&Type::Nil);
        let of = self.listens(&on.event).expect("it says so");
        let hears = match &of.kind {
            ExprKind::Source { of, .. } => self.listeners(*of).contains(&decl),
            _ => false,
        };
        if !hears {
            return self.cannot(
                of.span,
                "Changes of a source in a scope that isn't around this can't be heard yet",
                "write the `on` in the scope of the source, or in one inside of that",
            );
        }
        let pending = Hidden::Changes(decl);
        let ty = self.types.stored(&self.changes_type(decl));
        let scope = self.f.code.scope.map(|(_, slot)| slot);
        let all = self.state_in(&pending, scope);
        let zero = self.int(0);
        let len = self.act(Op::LenL, Raw::Int, &all);
        let none = self.act(Op::EqI, Raw::Bool, &[len, zero]);
        let (yes, no) = (self.block(), self.block());
        self.end(End::If {
            test: none,
            yes,
            no,
        });
        self.begin(yes);
        self.give(vec![]);
        self.begin(no);
        let empty = self.zeros(&ty);
        self.write_state(&pending, scope, empty);
        let named = on.body.locals.first();
        if named.is_some_and(|it| it.kind == LocalKind::Input) {
            self.f.code.slots.insert(0, all);
        }
        self.body(&on.body.block);
    }

    // Fetching.

    /// Fetches, and puts the answer into the last one. Gives the value too, for `get()`.
    pub(super) fn fetch(&mut self, id: FuncId, decl: Id) {
        let parts = self.source_parts(decl);
        self.start_source(id, decl, parts.fetch);
        let ty = self.types.stored(parts.ty);
        let error = self.types.error;
        self.gives(&Type::OrError(ty.clone().into(), error));
        if self.source_answers.contains_key(&decl)
            && let Some(place) = self.f.code.scope.map(|(_, slot)| slot)
        {
            let parent_scope = self.app.decls[decl]
                .scope
                .and_then(|want| self.around(place, decl, want));
            let ver = self.state_in(&Hidden::SourceAnswerVer(decl), parent_scope)[0];
            let zero = self.int(0);
            let none = self.act(Op::EqI, Raw::Bool, &[ver, zero]);
            let normal = self.block();
            let use_answer = self.block();
            self.end(End::If {
                test: none,
                yes: normal,
                no: use_answer,
            });
            self.begin(use_answer);
            self.fill_catch_all(decl, place);
            let err_ty = Type::maybe(Type::named(error, &[]));
            let err = self.state_in(&Hidden::Source(decl, Own::Error), Some(place));
            let has_err = self.block();
            let ok = self.block();
            let why = self.is_there(&err, &err_ty, has_err, ok);
            self.begin(has_err);
            let mut failed = vec![self.bool(true)];
            failed.extend(why);
            failed.extend(self.zeros(&ty));
            self.give(failed);
            self.begin(ok);
            let kept = self.value_type(decl);
            let value = self.state_in(&Hidden::Source(decl, Own::Value), Some(place));
            let slots = if kept == ty {
                value
            } else {
                let (there, missing) = (self.block(), self.block());
                let inner = self.is_there(&value, &kept, there, missing);
                self.begin(missing);
                self.stop("A value that was there is `nil`");
                self.begin(there);
                self.inside(value, &kept, &ty, inner)
            };
            let result = self.f.result.clone();
            let slots = self.adapt(slots, &ty, &result);
            self.give(slots);
            self.begin(normal);
        }
        if let Some(ExprKind::Call(call)) = parts.fetch.block.value.as_ref().map(|it| &it.kind)
            && matches!(call.to, Target::Decl(id) if self.is_language(id, "connected"))
            && let [Some(run)] = &*call.inputs
        {
            return self.stay(decl, run, &ty);
        }
        let gives = parts.fetch.block.value.as_ref().map(|value| &value.ty);
        let kind = match gives {
            Some(Type::OrError(_, kind)) => *kind,
            _ => error,
        };
        let given = self.body_value(parts.fetch, &Type::OrError(ty.clone().into(), kind));
        let (failed, why, new) = self.parts(given, kind);
        let scope = self.f.code.scope.map(|(_, slot)| slot);
        let (yes, no) = (self.block(), self.block());
        self.end(End::If {
            test: failed,
            yes,
            no,
        });
        self.begin(yes);
        let why = self.passed(why, kind, error, Pass::Plain);
        self.fetch_failed(decl, scope, why);
        self.begin(no);

        let kept = self.value_type(decl);
        let (new, twice) = self.take_answer(decl, scope, &ty, new);
        let slots = if kept == ty {
            new
        } else {
            let (there, missing) = (self.block(), self.block());
            let inner = self.is_there(&new, &kept, there, missing);
            self.begin(missing);
            self.stop("A value that was there is `nil`");
            self.begin(there);
            self.inside(new, &kept, &ty, inner)
        };
        let result = self.f.result.clone();
        let slots = self.adapt(slots, &ty, &result);
        self.give(slots);
        if let Some((block, why)) = twice {
            self.begin(block);
            self.fetch_failed(decl, scope, why);
        }
    }

    /// `connected { to => .. }`: runs the block with a function that takes each answer. When it's over, the source has failed, because
    /// nobody hears any more what changes.
    fn stay(&mut self, decl: Id, run: &'t Expr, ty: &Type) {
        let error = self.types.error;
        let scope = self.f.code.scope.map(|(_, slot)| slot);
        let func = self.function(Key::Give(decl));
        let called = format!("give {}", self.types.path(decl));
        let give = Type::Fn([ty.clone()].into(), Type::Nil.into());
        let mut slots = self.expr(run);
        slots.push(self.closure(func, &give, scope.into_iter().collect(), called));
        let own = self.ty(&run.ty);
        let at = self.types.function(&own);
        self.report_type();
        let given = self.call_value_of(at, slots, &Type::OrError(Type::Nil.into(), error));
        let (failed, why, _) = self.parts(given, error);
        let (yes, no) = (self.block(), self.block());
        self.end(End::If {
            test: failed,
            yes,
            no,
        });
        self.begin(yes);
        self.fetch_failed(decl, scope, why);
        self.begin(no);
        // The first case, `.Offline`.
        let why = self.zeros(&Type::named(error, &[]));
        self.fetch_failed(decl, scope, why);
    }

    /// One more answer. The engine sees by `loading` that there is one, although the fetch goes on.
    pub(super) fn give_body(&mut self, decl: Id) {
        self.runs_in(self.source_scope(decl));
        self.gives(&Type::Nil);
        let ty = self.types.stored(self.source_parts(decl).ty);
        let new = self.input(&ty);
        let scope = self.f.code.scope.map(|(_, slot)| slot);
        let (_, twice) = self.take_answer(decl, scope, &ty, new);
        let no = self.bool(false);
        self.write_source(decl, scope, Own::Loading, vec![no]);
        self.give(vec![]);
        if let Some((block, why)) = twice {
            self.begin(block);
            self.write_error(decl, scope, Some(why));
            self.give(vec![]);
        }
    }

    /// Puts an answer into the last one, and gives what the source holds then. When two records in it have the same key, it goes on in the
    /// block that comes with it, with the error.
    fn take_answer(
        &mut self,
        decl: Id,
        scope: Option<Slot>,
        ty: &Type,
        new: Vec<Slot>,
    ) -> (Vec<Slot>, Option<(usize, Vec<Slot>)>) {
        let value = Hidden::Source(decl, Own::Value);
        let kept = self.value_type(decl);
        let old = self.state_in(&value, scope);
        let mut twice = None;
        let new = match ty {
            Type::List(of) if self.keyed(of).is_some() => {
                let ons = self.listeners(decl);
                let tell = if ons.is_empty() {
                    self.bool(false)
                } else {
                    // The first answer isn't a change.
                    self.state_in(&Hidden::Source(decl, Own::Updated), scope)[0]
                };
                let merged = self.merged(decl, of, old[0], new[0], tell);
                let zero = self.int(0);
                let good = self.act(Op::LtI, Raw::Bool, &[merged.twice, zero]);
                let (yes, no, bad) = (self.block(), self.block(), self.block());
                self.end(End::If {
                    test: good,
                    yes,
                    no,
                });
                self.begin(no);
                twice = Some((bad, self.twice(of, merged.twice)));
                self.jump(bad);
                self.begin(yes);
                for on in ons {
                    self.tell_changes(decl, on, merged.changes);
                }
                vec![merged.all]
            }
            _ => {
                let new = self.adapt(new, ty, &kept);
                self.merge(decl, &kept, &old, &new).1
            }
        };
        self.write_state(&value, scope, new.clone());
        self.write_error(decl, scope, None);
        (new, twice)
    }

    fn fetch_failed(&mut self, decl: Id, scope: Option<Slot>, why: Vec<Slot>) {
        self.write_error(decl, scope, Some(why.clone()));
        let mut slots = vec![self.bool(true)];
        slots.extend(why);
        slots.extend(self.zeros(&self.types.stored(self.source_parts(decl).ty)));
        self.give(slots);
    }

    /// The error for two records with the same key. It doesn't say the key, because that can be private.
    fn twice(&mut self, of: &Type, at: Slot) -> Vec<Slot> {
        let name = match of {
            Type::Named(id, _) => self.app.decls[*id].name.clone(),
            _ => String::new(),
        };
        let one = self.int(1);
        let number = self.act(Op::AddI, Raw::Int, &[at, one]);
        let number = self.act(Op::IntT, Raw::Text, &[number]);
        let before = self.text_of(&format!("In the answer, `{name}` number "));
        let after = self.text_of(" has the same key as one before it");
        let text = self.act(Op::Join, Raw::Text, &[before, number]);
        let text = self.act(Op::Join, Raw::Text, &[text, after]);
        self.failed_with(text)
    }

    // Merging.

    /// The type of the key of a record that has one.
    fn keyed(&self, ty: &Type) -> Option<Type> {
        self.key_type(ty)
    }

    fn merged(&mut self, source: Id, of: &Type, old: Slot, new: Slot, tell: Slot) -> Merged {
        let key = self.keyed(of).expect("it has one");
        let put = Type::Fn([of.clone(), of.clone()].into(), Type::Bool.into());
        let func = self.function(Key::Put(source, of.clone()));
        let called = format!(
            "put {} {}",
            self.types.path(source),
            self.types.means(of, &mut vec![])
        );
        let put = self.closure(func, &put, vec![], called);
        let mut slots = vec![old, new];
        slots.extend(self.zeros(&key));
        slots.extend([tell, put]);
        let result = Type::named(self.names["Merged"][0], std::slice::from_ref(of));
        let merged = self.call_language("merged", &[of.clone(), key], slots, &result)[0];
        let Type::Named(id, types) = &result else {
            unreachable!("it was just made");
        };
        let row = self.types.row(*id, types);
        self.report_type();
        let parts: Vec<Slot> = (row.fields.iter())
            .flat_map(|(ty, places)| {
                let types = self.slots(ty);
                self.fields(merged, places, &types)
            })
            .collect();
        let [all, changed, twice, changes] = parts[..] else {
            unreachable!("`Merged` has four fields");
        };
        Merged {
            all,
            changed,
            twice,
            changes,
        }
    }

    /// The value to keep out of an old and a new one, and whether they differ. What has a key and was there gets the new fields.
    fn merge(&mut self, source: Id, ty: &Type, old: &[Slot], new: &[Slot]) -> (Slot, Vec<Slot>) {
        if let Type::List(of) = ty
            && self.keyed(of).is_some()
        {
            let tell = self.bool(false);
            let merged = self.merged(source, of, old[0], new[0], tell);
            return (merged.changed, vec![merged.all]);
        }
        // Whether they differ, and then the value.
        let changed = self.raw(Raw::Bool);
        let changed = self.slot(changed);
        let out = self.new_slots(ty);
        let done = self.block();
        let take = |lower: &mut Self, differ: bool, slots: &[Slot]| {
            let differ = lower.bool(differ);
            lower.copy(differ, changed);
            for (&from, &to) in slots.iter().zip(&out) {
                lower.step(What::Copy, Some(to), vec![from]);
            }
            lower.jump(done);
        };
        match ty {
            Type::Named(..) if self.keyed(ty).is_some() => {
                let key = self.keyed(ty).expect("it has one");
                let (a, b) = (self.key_of(old[0], ty), self.key_of(new[0], ty));
                let same = self.same(&a, &key, &b, &key);
                let (yes, no) = (self.block(), self.block());
                self.end(End::If {
                    test: same,
                    yes,
                    no,
                });
                self.begin(no);
                take(self, true, new);
                self.begin(yes);
                let func = self.function(Key::Put(source, ty.clone()));
                let differ = self.call_function(func, vec![old[0], new[0]], &Type::Bool)[0];
                self.step(What::Copy, Some(changed), vec![differ]);
                self.step(What::Copy, Some(out[0]), vec![old[0]]);
                self.jump(done);
            }
            Type::Maybe(of) if self.merges(of) => {
                let (one, none) = (self.block(), self.block());
                let a = self.is_there(old, ty, one, none);
                self.begin(none);
                // There was nothing. It's the same when there still is nothing, and either way the new one is right.
                let (some, still) = (self.block(), self.block());
                self.is_there(new, ty, some, still);
                self.begin(some);
                take(self, true, new);
                self.begin(still);
                take(self, false, new);
                self.begin(one);
                let (two, gone) = (self.block(), self.block());
                let b = self.is_there(new, ty, two, gone);
                self.begin(gone);
                take(self, true, new);
                self.begin(two);
                let (differ, slots) = self.merge(source, of, &a, &b);
                let slots = self.some(slots, ty);
                self.step(What::Copy, Some(changed), vec![differ]);
                for (&from, &to) in slots.iter().zip(&out) {
                    self.step(What::Copy, Some(to), vec![from]);
                }
                self.jump(done);
            }
            _ => {
                let same = self.alike(ty, old, new);
                let (yes, no) = (self.block(), self.block());
                self.end(End::If {
                    test: same,
                    yes,
                    no,
                });
                self.begin(yes);
                take(self, false, old);
                self.begin(no);
                take(self, true, new);
            }
        }
        self.begin(done);
        self.f.taken.insert(changed);
        self.f.taken.extend(&out);
        (changed, out)
    }

    /// Whether something in a value of this type keeps its place.
    fn merges(&self, ty: &Type) -> bool {
        match ty {
            Type::List(of) | Type::Maybe(of) => self.merges(of),
            _ => self.keyed(ty).is_some(),
        }
    }

    pub(super) fn key_of(&mut self, record: Slot, ty: &Type) -> Vec<Slot> {
        let Type::Named(id, of) = ty else {
            unreachable!("only a record has a key");
        };
        let DeclKind::Record { key: Some(at), .. } = self.app.decls[*id].kind else {
            unreachable!("it has one");
        };
        let row = self.types.row(*id, of);
        self.report_type();
        let (ty, places) = &row.fields[at];
        let types = self.slots(ty);
        self.fields(record, places, &types)
    }

    /// Puts the fields of a new record into the one that was there, and says whether one was different.
    ///
    /// Each one is set, also to what it was. So an `else undo` that comes later doesn't take back what the server said.
    pub(super) fn put_fields(&mut self, source: Id, ty: &Type) {
        self.gives(&Type::Bool);
        let (old, new) = (self.input(ty)[0], self.input(ty)[0]);
        let Type::Named(id, of) = ty else {
            unreachable!("only records are merged");
        };
        // A fetch can give the record that is there already.
        let same = self.act(Op::EqR, Raw::Bool, &[old, new]);
        let (yes, no) = (self.block(), self.block());
        self.end(End::If {
            test: same,
            yes,
            no,
        });
        self.begin(yes);
        let none = self.bool(false);
        self.give(vec![none]);
        self.begin(no);
        let row = self.types.row(*id, of);
        self.report_type();
        let given = self.given_by(source);
        let DeclKind::Record { key, .. } = &self.app.decls[*id].kind else {
            unreachable!("only records are merged");
        };
        let any = self.bool(false);
        self.f.taken.insert(any);
        for (at, (ty, places)) in row.fields.iter().enumerate() {
            if *key == Some(at) || !given.gives(*id, at) {
                continue;
            }
            let types = self.slots(ty);
            let a = self.fields(old, places, &types);
            let b = self.fields(new, places, &types);
            let (differ, slots) = self.merge(source, ty, &a, &b);
            for (slot, place) in slots.into_iter().zip(places) {
                self.step(What::Set(*place), None, vec![old, slot]);
            }
            let (yes, next) = (self.block(), self.block());
            self.end(End::If {
                test: differ,
                yes,
                no: next,
            });
            self.begin(yes);
            let one = self.bool(true);
            self.step(What::Copy, Some(any), vec![one]);
            self.jump(next);
            self.begin(next);
        }
        self.give(vec![any]);
    }

    /// Whether two values are the same down to the last field, also in records.
    pub(super) fn alike(&mut self, ty: &Type, a: &[Slot], b: &[Slot]) -> Slot {
        let mut holds = matches!(ty, Type::Fn(..));
        self.records_in(ty, &mut |_, _| {
            holds = true;
            false
        });
        if !holds {
            return self.same(a, ty, b, ty);
        }
        if let Type::Fn(..) = ty {
            // Nobody can compare two functions.
            return self.bool(false);
        }
        let id = self.function(Key::Alike(ty.clone()));
        self.call_function(id, [a, b].concat(), &Type::Bool)[0]
    }

    pub(super) fn alike_body(&mut self, ty: &Type) {
        self.gives(&Type::Bool);
        let (a, b) = (self.input(ty), self.input(ty));
        let of_items = |lower: &mut Self, name: &str, of: &[Type], item: &Type| {
            let by = Type::Fn([item.clone(), item.clone()].into(), Type::Bool.into());
            let func = lower.function(Key::Alike(item.clone()));
            let called = format!("alike {}", lower.types.means(item, &mut vec![]));
            let by = lower.closure(func, &by, vec![], called);
            let slots = [&a[..], &b[..], &[by]].concat();
            let same = lower.call_language(name, of, slots, &Type::Bool);
            lower.give(same);
        };
        match ty {
            Type::List(of) => of_items(self, "alike_list", &[(**of).clone()], of),
            Type::Map(key, of) => {
                let types = [(**key).clone(), (**of).clone()];
                of_items(self, "alike_map", &types, of);
            }
            Type::Named(id, of) if matches!(self.app.decls[*id].kind, DeclKind::Record { .. }) => {
                let same = self.act(Op::EqR, Raw::Bool, &[a[0], b[0]]);
                let (yes, no) = (self.block(), self.block());
                self.end(End::If {
                    test: same,
                    yes,
                    no,
                });
                self.begin(yes);
                self.answer(true);
                self.begin(no);
                let row = self.types.row(*id, of);
                self.report_type();
                for (ty, places) in &row.fields {
                    let types = self.slots(ty);
                    let a = self.fields(a[0], places, &types);
                    let b = self.fields(b[0], places, &types);
                    self.need_same(ty, &a, &b, true);
                }
                self.answer(true);
            }
            Type::Fn(..) => self.answer(false),
            // A list of these can ask for one without a record in it.
            Type::Maybe(_) | Type::Named(..) => self.same_body(ty, &a, &b, true),
            _ => {
                let same = self.same(&a, ty, &b, ty);
                self.give(vec![same]);
            }
        }
    }

    /// Calls `each` for the records in a type, also those inside of others for as long as it says so.
    fn records_in(&self, ty: &Type, each: &mut dyn FnMut(Id, &Rc<[Type]>) -> bool) {
        self.records_at(ty, each, &mut vec![]);
    }

    fn records_at(
        &self,
        ty: &Type,
        each: &mut dyn FnMut(Id, &Rc<[Type]>) -> bool,
        inside: &mut Vec<Type>,
    ) {
        match ty {
            Type::List(of) | Type::Maybe(of) | Type::Private(of) => {
                self.records_at(of, each, inside);
            }
            Type::OrError(of, kind) => {
                self.records_at(of, each, inside);
                self.records_at(&Type::named(*kind, &[]), each, inside);
            }
            Type::Map(key, of) => {
                self.records_at(key, each, inside);
                self.records_at(of, each, inside);
            }
            Type::Named(id, of) => {
                if inside.contains(ty) {
                    return;
                }
                inside.push(ty.clone());
                let filled = |ty: &Type| self.types.stored(&ty.fill(*id, of));
                match &self.app.decls[*id].kind {
                    DeclKind::Record { fields, .. } if each(*id, of) => {
                        for field in fields.iter() {
                            self.records_at(&filled(&field.ty), each, inside);
                        }
                    }
                    DeclKind::Enum { cases, .. } => {
                        for (_, ty) in cases.iter().flat_map(|case| &case.values) {
                            self.records_at(&filled(ty), each, inside);
                        }
                    }
                    _ => {}
                }
                inside.pop();
            }
            _ => {}
        }
    }

    // Which fields the answer gives.

    /// Whether merging leaves a field in a value of this type as it is. This goes the same way as `merge`.
    fn has_own(&self, ty: &Type, given: &Given, seen: &mut Vec<Type>) -> bool {
        match ty {
            Type::List(of) | Type::Maybe(of) => self.has_own(of, given, seen),
            Type::Named(id, of) if self.keyed(ty).is_some() && !seen.contains(ty) => {
                seen.push(ty.clone());
                let DeclKind::Record { fields, key, .. } = &self.app.decls[*id].kind else {
                    unreachable!("only a record has a key");
                };
                fields.iter().enumerate().any(|(at, field)| {
                    let ty = self.types.stored(&field.ty.fill(*id, of));
                    *key != Some(at) && (!given.gives(*id, at) || self.has_own(&ty, given, seen))
                })
            }
            _ => false,
        }
    }

    fn given_by(&mut self, source: Id) -> Rc<Given> {
        if let Some(given) = self.given.get(&source) {
            return given.clone();
        }
        let mut given = Given::default();
        let fetch = &self.source_parts(source).fetch.block;
        self.gives_in(Part::Block(fetch), &mut given);
        let given = Rc::new(given);
        self.given.insert(source, given.clone());
        given
    }

    fn gives_in(&self, part: Part<'t>, given: &mut Given) {
        match part {
            Part::Block(block) => {
                for statement in &block.statements {
                    if let StmtKind::Set { to, .. } = &statement.kind
                        && let ExprKind::Field(of, at) = &to.kind
                        && let Type::Named(id, _) = of.ty.open().0
                    {
                        given.fields.entry(*id).or_default().insert(*at);
                    }
                }
                in_block(block, &mut |part| self.gives_in(part, given));
            }
            Part::Expr(value) => {
                if let (ExprKind::Record { fields, .. }, Type::Named(id, _)) =
                    (&value.kind, value.ty.open().0)
                {
                    let own = given.fields.entry(*id).or_default();
                    own.extend(fields.iter().map(|(at, _)| *at));
                }
                let target = match &value.kind {
                    ExprKind::Call(call) => Some(&call.to),
                    ExprKind::Fn(target) => Some(target),
                    _ => None,
                };
                match target {
                    Some(Target::Decl(id)) => self.gives_from(*id, given),
                    Some(Target::Effect(id, at)) => {
                        let (_, result) = self.effect_parts(*id, *at);
                        self.records_in(&self.types.stored(result), &mut |id, _| {
                            given.whole.insert(id)
                        });
                    }
                    _ => {}
                }
                in_expr(value, &mut |part| self.gives_in(part, given));
            }
        }
    }

    fn gives_from(&self, id: Id, given: &mut Given) {
        if self.app.decls[id].file == self.language || !given.seen.insert(id) {
            return;
        }
        if let DeclKind::Fn(function) = &self.app.decls[id].kind {
            let defaults = function.inputs.iter().filter_map(|it| it.default.get());
            for body in defaults.chain(&function.body) {
                self.gives_in(Part::Block(&body.core(self.app).block), given);
            }
        }
    }
}

/// Every `saved` whose loss somebody would notice, with its type. A source is one when the app has a field of its own in it: the rest
/// of it is fetched again.
pub(crate) fn saved(app: &App) -> Vec<SavedType> {
    let mut lower = Lower::of(app, &[], ALL, &|_| true, &|_| true, None);
    let mut all = vec![];
    for (id, decl) in app.decls.iter().enumerate() {
        let (now, source) = match &decl.kind {
            DeclKind::State {
                saved: Some(_),
                value,
                ..
            } => {
                let in_view = app
                    .in_views
                    .values()
                    .any(|it| it.states.values().any(|&it| it == id));
                let ty = match &value.ty {
                    // The record around it is nobody's business.
                    Type::Maybe(of) if in_view => match &**of {
                        Type::Named(_, of) => of[0].clone(),
                        _ => value.ty.clone(),
                    },
                    ty => ty.clone(),
                };
                (ty, false)
            }
            DeclKind::Source { saved: Some(_), .. } => {
                let given = lower.given_by(id);
                let ty = lower.value_named(id);
                if !lower.has_own(&lower.types.stored(&ty), &given, &mut vec![]) {
                    continue;
                }
                (ty, true)
            }
            _ => continue,
        };
        let was = decl.was.iter().map(|old| {
            let Some(DeclKind::Fn(turn)) = old.turn.map(|turn| &app.decls[turn].kind) else {
                return now.clone();
            };
            let ty = &turn.inputs[0].ty;
            if source {
                lower.in_source(ty)
            } else {
                ty.clone()
            }
        });
        let was = was.collect();
        all.push(SavedType { id, now, was });
    }
    all
}

struct Merged {
    all: Slot,
    changed: Slot,
    /// The place of a record whose key was there before, or less than 0.
    twice: Slot,
    changes: Slot,
}
