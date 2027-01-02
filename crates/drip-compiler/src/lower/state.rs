//! State, scopes, effects and what the engine starts. `docs/events.md` says what each becomes.

use super::*;
use crate::check::PART;
use drip_code::host::Now;

const NO_ANSWER: &str = "This effect has no answer. Give it one with `answer(..)`";

impl<'t> Lower<'t> {
    // What the engine starts.

    /// Something that was asked for by its declaration, and what its start is called.
    pub(super) fn root(&mut self, id: Id) -> (FuncId, String) {
        let func = match &self.app.decls[id].kind {
            DeclKind::Test(_) | DeclKind::Always(_) => self.function(Key::Test(id, 0)),
            DeclKind::On(on) => match &on.core(self.app).event {
                Event::Effect(effect, at) => {
                    let effect_name = self.effect_name(*effect, *at);
                    let ty = self.sent(*effect, *at).clone();
                    let marks = self.types.marks(&ty);
                    let ty = self.types.means(&ty, &mut vec![]);
                    let name = if ["Window", "Lock"]
                        .iter()
                        .any(|it| self.is_language(*effect, it))
                    {
                        // The engine looks for it.
                        effect_name
                    } else {
                        format!("{} {effect_name}({ty}){marks}", self.on_name(id))
                    };
                    let func = self.function(Key::On(id));
                    self.start_of(func, name);
                    func
                }
                Event::Value(value) if self.changing(value).is_some() => self.after_start(id).1,
                event if self.listens(event).is_some() => self.changed_start(id).1,
                Event::Value(value) if self.repeating(value).is_some() => self.every_start(id),
                // It says so when it's made.
                _ => self.function(Key::On(id)),
            },
            DeclKind::Let(_) => self.function(Key::Let(id)),
            DeclKind::Screen(_) | DeclKind::View(_) => {
                self.dress();
                self.view_start(id, &[].into())[0]
            }
            _ => {
                let func = self.function(Key::Decl(id, [].into()));
                self.fn_start(id, &[].into(), func);
                func
            }
        };
        let at = self.start_at.get(&func);
        let name = at.map_or(String::new(), |&at| self.tables.starts[at].name.clone());
        (func, name)
    }

    /// The start that runs a function without inputs or a test, and tells what it gave.
    pub(super) fn run_start(&mut self, id: Id) -> Option<(FuncId, String)> {
        let decl = &self.app.decls[id];
        let name = match &decl.kind {
            DeclKind::Test(_) | DeclKind::Always(_) => {
                let is_always = matches!(decl.kind, DeclKind::Always(_));
                let same = |it: &&Decl| {
                    it.file == decl.file
                        && it.name == decl.name
                        && matches!(it.kind, DeclKind::Always(_)) == is_always
                        && matches!(it.kind, DeclKind::Test(_) | DeclKind::Always(_))
                };
                let before = self.app.decls[..id].iter().filter(same).count();
                let file = &self.app.files[decl.file].name;
                let prefix = if is_always { "always" } else { "run" };
                format!("{prefix} {file} {:?} {before}", decl.name)
            }
            DeclKind::Fn(function)
                if function.inputs.is_empty() || (self.app.sim && function.inputs.len() == 1) =>
            {
                format!("run {}", self.types.path(id))
            }
            DeclKind::Let(_) => format!("run {}", self.types.path(id)),
            _ => return None,
        };
        let func = self.function(Key::Run(id, 0));
        self.start_of(func, name.clone());
        Some((func, name))
    }

    /// The starts of each `earlier { }` of a test.
    pub(super) fn earlier_starts(&mut self, id: Id) -> Vec<String> {
        let DeclKind::Test(body) = &self.app.decls[id].kind else {
            return vec![];
        };
        let all = body
            .core(self.app)
            .earlier(self.names["earlier"][0])
            .count();
        let run = self.function(Key::Run(id, 0));
        let name = self.tables.starts[self.start_at[&run]].name.clone();
        let start = |part| {
            let func = self.function(Key::Run(id, part));
            self.others.push(func);
            let name = format!("{name} earlier {part}");
            self.start_of(func, name.clone());
            name
        };
        (1..=all).map(start).collect()
    }

    /// Only for `drip sim`: registers the test's leading `answer(..)` handlers on a restarted VM.
    pub(super) fn sim_setup_start(&mut self, id: Id) -> Option<String> {
        let DeclKind::Test(_) = &self.app.decls[id].kind else {
            return None;
        };
        let run = self.function(Key::Run(id, 0));
        let name = format!("{} sim_setup", self.tables.starts[self.start_at[&run]].name);
        let func = self.function(Key::SimSetup(id));
        self.others.push(func);
        self.start_of(func, name.clone());
        Some(name)
    }

    /// Every `on change`, `on every` and word of the app, which nothing in it starts. In a test also each `on` for an effect.
    pub(super) fn by_itself(&mut self) -> Vec<FuncId> {
        let app = self.app;
        let mut funcs = vec![];
        for (id, decl) in app.decls.iter().enumerate() {
            let DeclKind::On(on) = &decl.kind else {
                continue;
            };
            match &on.core(app).event {
                Event::Value(value) if self.changing(value).is_some() => {
                    funcs.push(self.after_start(id).1);
                }
                Event::Value(value) if self.repeating(value).is_some() => {
                    funcs.push(self.every_start(id));
                }
                // On a phone, `build` asks for those that the phone can send. A test makes them `happen`.
                // Those of the language ask the phone, which a test has only when `drip check --ui` changes its language.
                Event::Effect(..)
                    if self.test && (decl.file != self.language || self.asks_language()) =>
                {
                    funcs.push(self.root(id).0);
                }
                _ => {}
            }
        }
        funcs.extend(self.words());
        // Nothing in the app calls it. The engine does, when it finds a bug.
        let bugs = self.names["Bugs"][0];
        if !self.test
            && let Some(answer) = app.answer_of(bugs, 0)
        {
            let func = self.function(Key::Decl(answer, [].into()));
            self.start_of(func, self.told_start(bugs, 0, answer));
            funcs.push(func);
        }
        funcs
    }

    /// Whether a test has a phone that can change the language, as `drip check --ui` does.
    fn asks_language(&self) -> bool {
        self.app.looked_into && !self.app.languages.is_empty()
    }

    /// The start of an answer in Drip to what is only told. One for the language has the same name in every app.
    fn told_start(&self, effect: Id, at: usize, answer: Id) -> String {
        let name = if self.app.decls[effect].file == self.language {
            self.effect_name(effect, at)
        } else {
            self.types.path(answer)
        };
        drip_code::needs::ANSWER.to_string() + &name
    }

    pub(super) fn run_body(&mut self, id: FuncId, decl: Id, part: usize) {
        self.start_own(id);
        self.gives(&Type::Nil);
        if self.test && !self.app.sim {
            let yes = self.bool(true);
            self.write_state(&Hidden::Begun, None, vec![yes]);
        }
        let given = match &self.app.decls[decl].kind {
            DeclKind::Fn(function) => {
                let result = self.ty(&function.result);
                let mut from: Vec<Slot> = self.scope_of(decl, None).into_iter().collect();
                if self.app.sim && function.inputs.len() == 1 {
                    from.push(self.int(0));
                }
                let slots = if self.is_single(decl) {
                    self.single(decl, &[].into(), from, &result)
                } else if self.is_worker(decl) {
                    let stored = self.types.stored(&function.result);
                    self.worker_call(decl, &[].into(), from, &stored, &function.result)
                } else {
                    let func = self.function(Key::Decl(decl, [].into()));
                    self.call_function(func, from, &result)
                };
                self.packed(slots, &result)
            }
            DeclKind::Let(value) => {
                let ty = self.ty(&value.ty);
                let func = self.function(Key::Let(decl));
                let slots = self.call_function(func, vec![], &ty);
                if self.is_plain(&ty) { slots } else { vec![] }
            }
            _ => {
                let func = self.function(Key::Test(decl, part));
                // It's made before this one.
                let report = self.reports[&decl].record;
                let report = self.raw(Raw::Record(report));
                let ty = self.raw(Raw::Opt(report));
                vec![self.fresh(What::Call(func), ty, vec![])]
            }
        };
        self.ask(crate::GAVE.into(), given, &Type::Nil);
        self.give(vec![]);
    }

    pub(super) fn start_of(&mut self, func: FuncId, name: String) -> usize {
        if let Some(&at) = self.start_at.get(&func) {
            return at;
        }
        self.tables.starts.push(Start {
            name,
            func,
            after: false,
            every: false,
        });
        let at = self.tables.starts.len() - 1;
        self.start_at.insert(func, at);
        at
    }

    /// The start of a function that has a name.
    fn fn_start(&mut self, id: Id, of: &Rc<[Type]>, func: FuncId) -> usize {
        let DeclKind::Fn(function) = &self.app.decls[id].kind else {
            return self.start_of(func, self.types.path(id));
        };
        let shown = |types: &mut dyn Iterator<Item = Type>| {
            let all: Vec<String> = types.map(|ty| self.types.means(&ty, &mut vec![])).collect();
            all.join(", ")
        };
        let mut name = self.types.path(id);
        if !of.is_empty() {
            name += &format!("<{}>", shown(&mut of.iter().cloned()));
        }
        let inputs = &mut function.inputs.iter().map(|input| input.ty.fill(id, of));
        name += &format!("({})", shown(inputs));
        self.start_of(func, name)
    }

    /// What starts a state again, or an `on change`.
    fn after_start(&mut self, id: Id) -> (usize, FuncId) {
        let func = self.function(Key::After(id));
        let name = match self.app.decls[id].kind {
            DeclKind::On(_) => format!("{} change", self.on_name(id)),
            _ => format!("{} for", self.types.path(id)),
        };
        let at = self.start_of(func, name);
        self.tables.starts[at].after = true;
        (at, func)
    }

    /// An `on every`.
    fn every_start(&mut self, id: Id) -> FuncId {
        let func = self.function(Key::On(id));
        let name = format!("{} every", self.on_name(id));
        let at = self.start_of(func, name);
        self.tables.starts[at].every = true;
        func
    }

    /// Nothing in the source names an `on`, so its place among the others of its file does.
    pub(super) fn on_name(&self, id: Id) -> String {
        let decl = &self.app.decls[id];
        let same = |it: &&Decl| it.file == decl.file && matches!(it.kind, DeclKind::On(_));
        let before = self.app.decls[..id].iter().filter(same).count();
        if decl.file == self.language {
            format!("{}{before}", drip_code::needs::LANGUAGE_ON)
        } else {
            format!("{}.on {before}", self.app.files[decl.file].name)
        }
    }

    /// What `on change(value)` looks at.
    pub(super) fn changing(&self, event: &'t Expr) -> Option<&'t Expr> {
        self.event_input(event, "change", 0)
    }

    /// The time of `on every(time)`.
    pub(super) fn repeating(&self, event: &'t Expr) -> Option<&'t Expr> {
        self.event_input(event, "every", 0)
    }

    /// An input of an event that the language brings.
    pub(super) fn event_input(&self, event: &'t Expr, name: &str, at: usize) -> Option<&'t Expr> {
        let ExprKind::Call(call) = &event.kind else {
            return None;
        };
        let Target::Decl(id) = call.to else {
            return None;
        };
        let input = call.inputs.get(at)?.as_ref();
        input.filter(|_| self.is_language(id, name))
    }

    /// Gives the function the scope that it runs in, as its first input.
    pub(super) fn runs_in(&mut self, scope: Option<Id>) {
        if let Some(scope) = scope {
            let slot = self.input(&Type::named(scope, &[]))[0];
            self.f.code.scope = Some((scope, slot));
            self.f.func.inside = true;
        }
    }

    pub(super) fn start_decl(&mut self, id: FuncId, decl: Id, locals: &'t [Local]) {
        let own = &self.app.decls[decl];
        let code = Code {
            file: own.file,
            owner: decl,
            of: [].into(),
            locals,
            slots: HashMap::new(),
            sources: HashMap::new(),
            scope: None,
        };
        self.start(id, code, own.span);
        self.runs_in(own.scope);
    }

    pub(super) fn on(&mut self, id: FuncId, decl: Id) {
        let app = self.app;
        let DeclKind::On(on) = &app.decls[decl].kind else {
            unreachable!("only an `on` is asked for like this");
        };
        let on = on.core(app);
        self.start_decl(id, decl, &on.body.locals);
        self.gives(&Type::Nil);
        if let Event::Value(value) = &on.event
            && let Some(time) = self.repeating(value)
        {
            // Its name and its scope say which one it is, so that the time counts from its last turn.
            let mut from = self.expr(time);
            let name = format!("{} every", self.on_name(decl));
            from.push(self.text_of(&name));
            from.extend(self.f.code.scope.map(|(_, slot)| slot));
            self.ask("every".into(), from, &Type::Nil);
            return self.body(&on.body.block);
        }
        let Event::Effect(effect, at) = &on.event else {
            let what = match &on.event {
                Event::Value(value) => value.span,
                _ => app.decls[decl].span,
            };
            return self.cannot(what, "This event can't run yet", "");
        };
        let ty = self.sent(*effect, *at).clone();
        let ty = self.ty(&ty);
        let slots = self.input(&ty);
        // The name for what came is the first local.
        if on
            .body
            .locals
            .first()
            .is_some_and(|it| it.kind == LocalKind::Input)
        {
            self.f.code.slots.insert(0, slots);
        }
        if self.is_language(*effect, "Window")
            && let DeclKind::Effect { calls, .. } = &app.decls[*effect].kind
            && calls[*at].name == "edges"
        {
            self.tell("window.edges", vec![], vec![]);
        }
        self.body(&on.body.block);
    }

    /// What an effect sends with one of its events.
    pub(super) fn sent(&self, effect: Id, at: usize) -> &'t Type {
        match &self.app.decls[effect].kind {
            DeclKind::Effect { calls, .. } => match &calls[at].kind {
                EffectKind::Event(ty) => ty,
                EffectKind::Call { .. } => &Type::Nil,
            },
            _ => &Type::Nil,
        }
    }

    /// Compares what it depends on with the last time, and does the rest only when that is another value.
    pub(super) fn after(&mut self, id: FuncId, decl: Id) {
        let app = self.app;
        let last = Hidden::Last(decl);
        let ty = self.state_type(&last);
        self.start_decl(id, decl, &[]);
        self.gives(&Type::Nil);
        let own = self.ty(&ty);
        let new = self.last_value(decl, &own);
        let old = self.read_state(&last, None);
        let same = self.same(&new, &own, &old, &own);
        let (yes, no) = (self.block(), self.block());
        self.end(End::If {
            test: same,
            yes,
            no,
        });
        self.begin(yes);
        self.give(vec![]);
        self.begin(no);
        let scope = self.f.code.scope.map(|(_, slot)| slot);
        if let DeclKind::On(on) = &app.decls[decl].kind
            && let Event::Value(event) = &on.core(app).event
            && let Some(time) = self.event_input(event, "change", 1)
        {
            // It starts to wait again until the value stayed the same for this long.
            let (again, changed, done) = (self.block(), self.block(), self.block());
            self.jump(again);
            self.begin(again);
            let new = self.last_value(decl, &own);
            self.write_state(&last, scope, new);
            let time = self.expr(time);
            self.ask("wait".into(), time, &Type::Nil);
            let new = self.last_value(decl, &own);
            let old = self.read_state(&last, None);
            let test = self.same(&new, &own, &old, &own);
            self.end(End::If {
                test,
                yes: done,
                no: changed,
            });
            self.begin(changed);
            self.jump(again);
            self.begin(done);
        } else {
            self.write_state(&last, scope, new);
        }
        match &app.decls[decl].kind {
            DeclKind::State { value, .. } => {
                let ty = self.ty(&value.ty);
                let slots = self.default(&value.body, decl, &[].into(), &ty);
                self.write_state(&Hidden::Own(decl), scope, slots);
                self.give(vec![]);
            }
            DeclKind::On(on) => {
                let on = on.core(app);
                self.f.code.locals = &on.body.locals;
                self.body(&on.body.block);
            }
            _ => unreachable!("nothing else runs after an event"),
        }
    }

    /// If `ty` is a record with a `key`, gives the index and type of that key field.
    fn record_key(&self, ty: &Type) -> Option<(usize, Type)> {
        let (inner, is_private) = match ty {
            Type::Private(of) => (&**of, true),
            _ => (ty, false),
        };
        let Type::Named(id, of) = inner else {
            return None;
        };
        let DeclKind::Record { fields, .. } = &self.app.decls[*id].kind else {
            return None;
        };
        let at = fields.iter().position(|f| f.key)?;
        let key_ty = fields[at].ty.fill(*id, of);
        Some((
            at,
            if is_private {
                Type::Private(key_ty.into())
            } else {
                key_ty
            },
        ))
    }

    /// The value now of what starts a state again or of what an `on change` looks at.
    fn last_value(&mut self, decl: Id, want: &Type) -> Vec<Slot> {
        match &self.app.decls[decl].kind {
            DeclKind::State {
                saved,
                restart: Some(body),
                ..
            } => {
                if saved.is_some()
                    && let Some(value) = &body.block.value
                    && let Some((field, _)) = self.record_key(&value.ty)
                {
                    let full_ty = self.ty(&value.ty);
                    let slots = self.default(body, decl, &[].into(), &full_ty);
                    let Type::Named(id, of) = self.types.core(&full_ty).clone() else {
                        unreachable!("checked as a record with a key");
                    };
                    let row = self.types.row(id, &of);
                    let types = self.slots(want);
                    return self.fields(slots[0], &row.fields[field].1.clone(), &types);
                }
                self.default(body, decl, &[].into(), want)
            }
            DeclKind::On(on) => {
                let on = on.core(self.app);
                self.f.code.locals = &on.body.locals;
                match &on.event {
                    Event::Value(event) if self.changing(event).is_some() => {
                        let value = self.changing(event).expect("it was just there");
                        self.expr_as(value, want)
                    }
                    _ => self.zeros(want),
                }
            }
            _ => unreachable!("nothing else has a last value"),
        }
    }

    // States.

    /// The type of a state as the source has it.
    fn state_type(&self, state: &Hidden) -> Type {
        let body = |body: &crate::typed::Body| match &body.block.value {
            Some(value) => value.ty.clone(),
            None => Type::Nil,
        };
        match state {
            Hidden::Own(id) => match &self.app.decls[*id].kind {
                DeclKind::State { value, .. } | DeclKind::Word(value) | DeclKind::Let(value) => {
                    value.ty.clone()
                }
                _ => Type::Nil,
            },
            Hidden::Last(id) => match &self.app.decls[*id].kind {
                DeclKind::State {
                    saved,
                    restart: Some(restart),
                    ..
                } => {
                    let ty = body(restart);
                    if saved.is_some() {
                        self.record_key(&ty).map_or(ty, |(_, k)| k)
                    } else {
                        ty
                    }
                }
                DeclKind::On(on) => match &on.core(self.app).event {
                    Event::Value(event) => self
                        .changing(event)
                        .map_or(Type::Nil, |value| value.ty.clone()),
                    _ => Type::Nil,
                },
                _ => Type::Nil,
            },
            Hidden::Source(id, own) => self.source_state(*id, *own).0,
            Hidden::SourceAnswer(id) => Type::maybe(self.source_answer_type(*id)),
            Hidden::SourceAnswerVer(_) => Type::Int,
            Hidden::Changes(on) => self.changes_type(*on),
            Hidden::Count(_) | Hidden::Late(_) => Type::Int,
            Hidden::Event => Type::Fn([].into(), Type::Nil.into()),
            Hidden::Begun => Type::Bool,
            Hidden::Older(_, ty) => ty.clone(),
            Hidden::View(id, local, keeps) => self.kept_type(*id, *local, keeps).0,
            Hidden::Watched(id, at, last) => self.watched(*id, *at, last.as_ref()).0,
            Hidden::Answer(asked) => Type::maybe(self.asked_type(asked)),
            Hidden::Kept(_, _, holds) => match holds {
                kept::Holds::Good => Type::Bool,
                kept::Holds::Turn => Type::Int,
                kept::Holds::Answer(ty) | kept::Holds::From(_, ty) => ty.clone(),
            },
        }
    }

    pub(super) fn state(&mut self, state: &Hidden) -> usize {
        // Whoever uses a state also needs these.
        let first = self.function(Key::First(state.clone()));
        let (name, scope) = match state {
            // A new version of the app keeps the value and the records in it, as long as it would make the same ones.
            Hidden::Own(id) if matches!(self.app.decls[*id].kind, DeclKind::Let(_)) => {
                let mark = self.app.lets.get(id).map_or(0, |it| it.mark);
                (format!("{} {mark:x}", self.types.path(*id)), None)
            }
            Hidden::Own(id) => (self.types.path(*id), self.app.decls[*id].scope),
            Hidden::Last(id) => {
                let name = match self.app.decls[*id].kind {
                    DeclKind::On(_) => self.on_name(*id),
                    _ => self.types.path(*id),
                };
                (format!("{name} last"), self.app.decls[*id].scope)
            }
            Hidden::Count(asked) => (format!("calls of {}", self.asked_name(asked)), None),
            Hidden::Answer(asked) => (format!("answer for {}", self.asked_name(asked)), None),
            Hidden::Changes(on) => {
                let name = format!("{} changes", self.on_name(*on));
                (name, self.app.decls[*on].scope)
            }
            Hidden::Source(id, own) => {
                let (_, name, scope, _) = self.source_state(*id, *own);
                (name, scope)
            }
            Hidden::SourceAnswer(id) => (
                format!("{} answer", self.types.path(*id)),
                self.app.decls[*id].scope,
            ),
            Hidden::SourceAnswerVer(id) => (
                format!("{} answer ver", self.types.path(*id)),
                self.app.decls[*id].scope,
            ),
            Hidden::Late(asked) => (format!("time for {}", self.asked_name(asked)), None),
            Hidden::Event => ("event".into(), None),
            Hidden::Begun => ("begun".into(), None),
            // Two tests can give one name values of two types.
            Hidden::Older(name, ty) => {
                let means = self.types.means(ty, &mut vec![]);
                (format!("{}{name} {means}", crate::OLDER), None)
            }
            Hidden::View(id, local, keeps) => (self.kept_type(*id, *local, keeps).1, Some(*id)),
            Hidden::Watched(id, at, last) => (self.watched(*id, *at, last.as_ref()).1, Some(*id)),
            Hidden::Kept(id, at, holds) => {
                let name = format!("{} kept {at}", self.types.path(*id));
                // No state may have another type in the next version, and an answer often has one.
                let of = |ty| drip_code::views::number_of(&self.types.means(ty, &mut vec![]));
                let name = match holds {
                    // The engine looks for this one.
                    kept::Holds::Good => name,
                    kept::Holds::Turn => name + " turn",
                    kept::Holds::Answer(ty) => format!("{name} answer {:x}", of(ty)),
                    kept::Holds::From(at, ty) => format!("{name} from {at} {:x}", of(ty)),
                };
                (name, Some(*id))
            }
        };
        let heard = self.heard(state);
        let mut saved = None;
        let (mut after, mut source) = (None, None);
        if let Hidden::Source(id, own) = state {
            saved = self.source_state(*id, *own).3;
            after = self.age_start(*id, *own);
            source = Some(self.source(*id));
        }
        if let Hidden::Own(id) = state
            && let DeclKind::State {
                saved: own,
                restart,
                ..
            } = &self.app.decls[*id].kind
        {
            saved = *own;
            after = restart.is_some().then(|| self.after_start(*id).0);
        }
        if let Hidden::Last(id) = state
            && let DeclKind::State {
                saved: Some(place), ..
            } = &self.app.decls[*id].kind
        {
            saved = Some(*place);
        }
        if let Hidden::Older(..) = state {
            saved = Some(drip_code::Place::default());
        }
        if let Some(&at) = self.state_at.get(state) {
            return at;
        }
        if let Some(scope) = scope {
            self.types.scope(scope);
        }
        let means = match state {
            Hidden::Source(id, own) => self.source_means(*id, *own),
            _ => self.types.means(&self.state_type(state), &mut vec![]),
        };
        let ty = self.state_type(state);
        let means = means + &self.types.marks(&ty);
        let private = saved.is_some() && self.types.holds_private(&ty);
        let was = match state {
            Hidden::Own(id) => self.app.decls[*id].names_before(""),
            Hidden::Last(id) if saved.is_some() => self.app.decls[*id].names_before(" last"),
            Hidden::Source(id, _) if saved.is_some() => {
                let part = &name[self.types.path(*id).len()..];
                self.app.decls[*id].names_before(part)
            }
            _ => vec![],
        };
        let was = was.into_iter().map(|name| Old { name, turn: None });
        let is_let = matches!(state, Hidden::Own(id) if matches!(self.app.decls[*id].kind, DeclKind::Let(_)));
        self.tables.states.push(State {
            was: was.collect(),
            name,
            means,
            scope,
            is_let,
            saved: None,
            private,
            place: saved.unwrap_or_default(),
            first,
            defaults: vec![],
            after,
            source,
            heard,
        });
        let at = self.tables.states.len() - 1;
        self.state_at.insert(state.clone(), at);
        at
    }

    /// The function that gives a state its first values.
    pub(super) fn first(&mut self, id: FuncId, state: &Hidden) {
        let app = self.app;
        let ty = self.types.stored(&self.state_type(state));
        match state {
            Hidden::Source(decl, own) => return self.source_first(id, *decl, *own),
            Hidden::Own(decl)
            | Hidden::Last(decl)
            | Hidden::Changes(decl)
            | Hidden::SourceAnswer(decl)
            | Hidden::SourceAnswerVer(decl) => {
                self.start_decl(id, *decl, &[]);
            }
            Hidden::View(view, ..) | Hidden::Watched(view, ..) | Hidden::Kept(view, ..) => {
                self.start_own(id);
                self.runs_in(Some(*view));
            }
            _ => self.start_own(id),
        }
        self.f.first = true;
        self.gives(&ty);
        let slots = match state {
            Hidden::Own(decl) => match &app.decls[*decl].kind {
                DeclKind::State { value, saved, .. } => {
                    if saved.is_some() {
                        self.keep(self.state_at[state], &value.ty);
                        self.keep_older(self.state_at[state], *decl, false);
                    }
                    self.default(&value.body, *decl, &[].into(), &ty)
                }
                // Worked out once, so that it's the same record everywhere.
                DeclKind::Word(value) | DeclKind::Let(value) => {
                    self.default(&value.body, *decl, &[].into(), &ty)
                }
                _ => unreachable!("only a `state`, a `let` or a word is one"),
            },
            Hidden::Last(decl) => {
                if matches!(
                    self.app.decls[*decl].kind,
                    DeclKind::State { saved: Some(_), .. }
                ) {
                    let raw_ty = self.state_type(state);
                    self.keep(self.state_at[state], &raw_ty);
                }
                self.last_value(*decl, &ty)
            }
            Hidden::Older(_, ty) => {
                self.keep(self.state_at[state], ty);
                // Nobody reads it before it's set.
                self.zeros(ty)
            }
            _ => self.zeros(&ty),
        };
        self.give(slots);
    }

    /// The slot of the scope that a declaration belongs to.
    pub(super) fn scope_of(&mut self, decl: Id, given: Option<&'t Expr>) -> Option<Slot> {
        let scope = self.app.decls[decl].scope?;
        Some(self.scope_slot(scope, given))
    }

    /// The open scope of this kind: around a scope that is given, or around this function.
    pub(super) fn scope_slot(&mut self, want: Id, given: Option<&'t Expr>) -> Slot {
        if let Some(given) = given {
            let ty = self.ty(&given.ty);
            let slots = self.expr(given);
            if let (Type::Named(id, _), [slot]) = (&ty, &*slots)
                && let Some(slot) = self.around(*slot, *id, want)
            {
                return slot;
            }
        } else if let Some((id, slot)) = self.f.code.scope
            && let Some(slot) = self.around(slot, id, want)
        {
            return slot;
        }
        let slots = self.current(want);
        let (yes, no) = (self.block(), self.block());
        self.end(End::If {
            test: slots[0],
            yes,
            no,
        });
        self.begin(no);
        self.stop("The scope that this needs isn't open");
        self.begin(yes);
        slots[1]
    }

    /// From a scope outwards to one of this kind.
    pub(super) fn around(&mut self, mut slot: Slot, mut id: Id, want: Id) -> Option<Slot> {
        let mut steps = vec![];
        while id != want {
            id = self.types.outer(id)?;
            steps.push(id);
        }
        for id in steps {
            let kind = self.types.scope(id);
            slot = self.act(Op::Outer, Raw::Scope(kind), &[slot]);
        }
        Some(slot)
    }

    pub(super) fn read_state(&mut self, state: &Hidden, given: Option<&'t Expr>) -> Vec<Slot> {
        let at = self.state(state);
        let ty = self.types.stored(&self.state_type(state));
        let scope = match state {
            Hidden::Own(id) | Hidden::Last(id) => self.scope_of(*id, given),
            // Only what is in the view itself can name it.
            Hidden::View(..) | Hidden::Watched(..) | Hidden::Kept(..) => {
                self.f.code.scope.map(|(_, slot)| slot)
            }
            _ => None,
        };
        self.gives_all(What::State(at), scope.into_iter().collect(), &ty)
    }

    /// The same with a scope that is worked out already.
    pub(super) fn state_in(&mut self, state: &Hidden, scope: Option<Slot>) -> Vec<Slot> {
        let at = self.state(state);
        let ty = self.types.stored(&self.state_type(state));
        self.gives_all(What::State(at), scope.into_iter().collect(), &ty)
    }

    pub(super) fn write_state(&mut self, state: &Hidden, scope: Option<Slot>, slots: Vec<Slot>) {
        let at = self.state(state);
        let ty = self.types.stored(&self.state_type(state));
        let mut from = self.packed(slots, &ty);
        from.extend(scope);
        self.step(What::SetState(at), None, from);
    }

    /// `+=`, or `-=` when `less`, of the one number in a state.
    pub(super) fn add_state(&mut self, state: &Hidden, scope: Option<Slot>, by: Slot, less: bool) {
        let at = self.state(state);
        let from = [Some(by), scope].into_iter().flatten().collect();
        self.step(What::AddState { at, less }, None, from);
    }

    /// A state that can be set, and the scope it's in.
    pub(super) fn state_spot(
        &mut self,
        id: Id,
        given: Option<&'t Expr>,
    ) -> Option<(Hidden, Option<Slot>)> {
        matches!(self.app.decls[id].kind, DeclKind::State { .. })
            .then(|| (Hidden::Own(id), self.scope_of(id, given)))
    }

    // Scopes.

    /// Whether a scope of this kind is open, and which: the slots of an `Account?`.
    pub(super) fn current(&mut self, id: Id) -> Vec<Slot> {
        let kind = self.types.scope(id);
        let ty = Type::maybe(Type::named(id, &[]));
        let Some(outer) = self.types.outer(id) else {
            let out = self.new_slots(&ty);
            self.step(What::Current(kind), out.clone(), vec![]);
            return out;
        };
        let open = match self.f.code.scope {
            Some((own, slot)) => self.around(slot, own, outer),
            None => None,
        };
        if let Some(outer) = open {
            let out = self.new_slots(&ty);
            self.step(What::Current(kind), out.clone(), vec![outer]);
            return out;
        }
        self.joined(&ty, |lower, out, done| {
            let around = lower.current(outer);
            let (yes, no) = (lower.block(), lower.block());
            lower.end(End::If {
                test: around[0],
                yes,
                no,
            });
            lower.begin(yes);
            lower.step(What::Current(kind), out.to_vec(), vec![around[1]]);
            lower.jump(done);
            lower.begin(no);
            let nothing = lower.zeros(&ty);
            lower.copy_all(&nothing, out);
            lower.jump(done);
        })
    }

    /// An input of a scope, such as its `key`.
    pub(super) fn scope_input(
        &mut self,
        id: Id,
        at: usize,
        given: Option<&'t Expr>,
        ty: &Type,
    ) -> Vec<Slot> {
        let scope = self.scope_slot(id, given);
        self.key_in(scope, at, ty)
    }

    /// The same of a scope that is there already.
    pub(super) fn key_in(&mut self, scope: Slot, at: usize, ty: &Type) -> Vec<Slot> {
        let raw = self.slots(ty).first().copied();
        let raw = raw.unwrap_or_else(|| self.raw(Raw::Int));
        let slot = self.fresh(What::Key(at as u16), raw, vec![scope]);
        self.key_slots(slot, ty)
    }

    pub(super) fn scope_call(
        &mut self,
        id: Id,
        what: ScopeCall,
        call: &'t Call,
        span: Span,
    ) -> (Vec<Slot>, Type) {
        let DeclKind::Scope { inputs, .. } = &self.app.decls[id].kind else {
            self.own_mistake(span, "a call of a scope that isn't one");
            return (vec![], Type::Never);
        };
        match what {
            ScopeCall::Forget => {
                let kind = self.types.scope(id);
                let from = self.key_given(id, inputs, call);
                self.step(What::Forget(kind), None, from);
                (vec![], Type::Nil)
            }
            ScopeCall::Close => {
                let open = self.current(id);
                let (yes, done) = (self.block(), self.block());
                self.end(End::If {
                    test: open[0],
                    yes,
                    no: done,
                });
                self.begin(yes);
                self.step(What::Close, None, vec![open[1]]);
                self.jump(done);
                self.begin(done);
                (vec![], Type::Nil)
            }
            ScopeCall::Open => {
                let kind = self.types.scope(id);
                let from = self.key_given(id, inputs, call);
                let ty = Type::named(id, &[]);
                let out = self.new_slots(&ty);
                self.step(What::Open(kind), out.clone(), from);
                if let Some(Some(filled)) = call.inputs.get(inputs.len()) {
                    // The block is a function in the scope that was just opened.
                    let around = self.f.code.scope.replace((id, out[0]));
                    let block = self.expr(filled);
                    self.f.code.scope = around;
                    let ty = self.ty(&filled.ty);
                    let at = self.types.function(&ty);
                    self.call_value_of(at, block, &Type::Nil);
                }
                (out, ty)
            }
        }
    }

    /// The scope around, when there is one, and the parts of the key that a call gives.
    fn key_given(&mut self, id: Id, inputs: &'t [Input], call: &'t Call) -> Vec<Slot> {
        let mut from = vec![];
        if let Some(outer) = self.types.outer(id) {
            from.push(self.scope_slot(outer, None));
        }
        let types = self.input_types(id, inputs, &[].into());
        let given = &call.inputs[..call.inputs.len().min(inputs.len())];
        let given = self.given(id, inputs, given, &types, &[].into());
        for (slots, input) in given.iter().zip(inputs.iter()) {
            from.push(self.scope_key(slots, input));
        }
        from
    }

    /// An input as a part of the key of a scope.
    pub(super) fn scope_key(&mut self, slots: &[Slot], input: &Input) -> Slot {
        let key = self.key(slots);
        let raw = self.types.raw[usize::from(self.f.func.slots[key])];
        if slots.len() != 1 || !matches!(raw, Raw::Int | Raw::Bool | Raw::Text) {
            self.cannot(
                input.span,
                format!("`{}` can't tell two scopes apart", input.name),
                "use an `int`, a `text` or a plain `enum`",
            );
        }
        key
    }

    // Effects.

    pub(super) fn effect_name(&self, id: Id, at: usize) -> String {
        self.app.effect_name(id, at)
    }

    /// The effect with all of its parts, or only this one. A view has only itself.
    pub(super) fn has(&self, id: Id, part: Option<usize>) -> bool {
        self.by_build.set(true);
        let DeclKind::Effect { calls, .. } = &self.app.decls[id].kind else {
            return (self.has.part)(id, 0);
        };
        let mut parts = part.map_or(0..calls.len(), |at| at..at + 1);
        parts.all(|at| (self.has.part)(id, at))
    }

    /// Whether the target build carries this bundled font, picture or icon.
    pub(super) fn has_asset(&self, kind: AssetKind, name: &str) -> bool {
        self.by_build.set(true);
        if kind == AssetKind::Font && AssetKind::is_system_font(name) {
            return true;
        }
        (self.has_asset)(&kind.path(name))
    }

    /// Whether the target build supports this engine capability (`canvas`, `look.blur`, ..).
    pub(super) fn has_cap(&self, name: &str) -> bool {
        self.by_build.set(true);
        (self.has_cap)(name)
    }

    /// Records a bundled asset use at `span`, resolving constant text or marking it as dynamic.
    pub(super) fn note_asset(&mut self, kind: AssetKind, arg: Option<&Expr>, span: Span) {
        if self.f.code.file == self.language {
            return;
        }
        let name = arg.and_then(|expr| {
            let mut seen = HashSet::new();
            crate::assets::const_text(self.app, expr, &|test| self.known(test), &mut seen)
        });
        if kind == AssetKind::Font
            && let Some(ref family) = name
            && AssetKind::is_system_font(family)
        {
            return;
        }
        let place = Place {
            span,
            ..self.f.place
        };
        self.assets
            .push((AssetUse { kind, name, place }, self.f.id));
    }

    /// The name of an effect with the addresses that this file may reach with it. For what was made, its plugin says them.
    fn with_hosts(&mut self, name: &str, effect: Id, at: usize, span: Span) -> String {
        // What the effect has opened already needs none.
        if let DeclKind::Effect { calls, .. } = &self.app.decls[effect].kind
            && uses_opened(calls, self.effect_parts(effect, at).0)
        {
            return name.to_string();
        }
        let (web, wss) = match &self.app.decls[effect].kind {
            DeclKind::Effect { inputs, .. } => match &**inputs {
                [first] if first.name != PART => (true, first.name == "wss"),
                _ => (false, false),
            },
            _ => (false, false),
        };
        if !web {
            return name.to_string();
        }
        let hosts = self.hosts(effect);
        if hosts.is_empty() {
            // The engine takes a name without an address for an effect that has nothing to do with the web, and lets it through.
            self.cannot(
                span,
                "Nothing says which addresses this may reach",
                "write them with `needs` at the top of the file",
            );
        }
        if wss {
            drip_code::needs::with_wss(name, &hosts)
        } else {
            drip_code::needs::with_hosts(name, &hosts)
        }
    }

    fn hosts(&self, effect: Id) -> Vec<&'t str> {
        let of = |decl: &'t Decl| match &decl.kind {
            DeclKind::Needs { effect: of, inputs } if *of == effect => inputs.first(),
            _ => None,
        };
        let home = self.app.files[self.f.code.file].home;
        let here = self.app.decls.iter();
        let here = here.filter(|decl| decl.file == home).filter_map(of);
        let values = here.flatten().filter_map(|body| body.block.value.as_ref());
        let mut hosts: Vec<&str> = values
            .filter_map(|value| crate::typed::written(value))
            .collect();
        hosts.sort_unstable();
        hosts.dedup();
        hosts
    }

    pub(super) fn effect_parts(&self, id: Id, at: usize) -> (&'t [Input], &'t Type) {
        match &self.app.decls[id].kind {
            DeclKind::Effect { calls, .. } => match &calls[at].kind {
                EffectKind::Call { inputs, result, .. } => (inputs, result),
                EffectKind::Event(_) => (&[], &Type::Nil),
            },
            _ => (&[], &Type::Nil),
        }
    }

    /// Nobody waits for it.
    fn is_told(&self, id: Id, at: usize) -> bool {
        let DeclKind::Effect { calls, .. } = &self.app.decls[id].kind else {
            return false;
        };
        matches!(calls[at].kind, EffectKind::Call { told: true, .. })
    }

    /// Most inputs are constants checked at build time. Only ask for an adjustment when the phone could choose differently.
    fn bound_inputs(
        &mut self,
        id: Id,
        inputs: &[Input],
        call: &Call,
        span: Span,
        given: &mut [Vec<Slot>],
    ) {
        let file = self.app.decls[id].file;
        for ((input, value), slots) in inputs.iter().zip(&call.inputs).zip(given) {
            let Some(s) = self
                .app
                .plugin_settings
                .iter()
                .find(|s| s.file == file && s.inputs.contains(&input.span))
            else {
                continue;
            };
            let Some((low, high)) = s.bounds else {
                continue;
            };
            let [slot] = slots.as_mut_slice() else {
                continue;
            };
            let ceiling = match s.ceiling.as_deref() {
                Some("app.memory") => 1,
                Some("app.saved") => 2,
                _ => 0,
            };
            let constant = match value {
                None => s.value.number(),
                Some(expr) => match expr.kind {
                    ExprKind::Int(n) => Some(n),
                    _ => written(expr).map(|text| text.chars().count() as i64),
                },
            };
            let floor = match ceiling {
                1 => 32 << 20,
                2 => 1 << 20,
                _ => i64::MAX,
            };
            if constant.is_some_and(|n| n <= floor) {
                continue;
            }
            let site = format!(
                "{}.{} at {}:{}",
                self.app.files[file].name,
                s.name,
                self.app.files[self.f.code.file].name,
                span.start
            );
            let mut from = vec![
                *slot,
                self.int(low),
                self.int(high),
                self.int(ceiling),
                self.text_of(&site),
            ];
            let (name, ty) = if s.ty == "text" {
                let fallback = match &s.value {
                    crate::settings::Literal::Text(text) => text.as_str(),
                    _ => "",
                };
                from.push(self.text_of(fallback));
                ("Bounds.string", Type::Text)
            } else {
                ("Bounds.number", Type::Int)
            };
            *slot = self.ask(name.into(), from, &ty)[0];
        }
    }

    pub(super) fn effect_call(
        &mut self,
        id: Id,
        at: usize,
        call: &'t Call,
        span: Span,
    ) -> (Vec<Slot>, Type) {
        let (inputs, result) = self.effect_parts(id, at);
        if self.effect_name(id, at) == "sounds.Sounds.play" {
            self.note_asset(
                AssetKind::Sound,
                call.inputs.first().and_then(Option::as_ref),
                span,
            );
        }
        if opens(inputs) {
            return self.open_call(id, at, call, span);
        }
        // Pick the wire shape before evaluating defaults or computing slot counts.
        let count = if self.test || self.app.answer_of(id, at).is_some() {
            inputs.len()
        } else {
            (self.has.prefix)(
                id,
                at,
                call,
                Place {
                    span,
                    ..self.f.place
                },
            )
            .min(inputs.len())
        };
        let inputs = &inputs[..count];
        let args = &call.inputs[..count.min(call.inputs.len())];
        let types = self.input_types(id, inputs, &[].into());
        let mut given = self.given(id, inputs, args, &types, &[].into());
        self.bound_inputs(id, inputs, call, span, &mut given);
        let result = self.ty(result);
        if self.test && self.is_language(id, "Phone") {
            let name = self.effect_name(id, at);
            if self.asks_language() && name == "Phone.language" {
                return (self.ask(name, given.concat(), &result), result);
            }
            return (self.zeros(&result), result);
        }
        if self.test
            && matches!(
                &*self.effect_name(id, at),
                "Clock.wake" | "Memory.limit" | "Memory.warn_at"
            )
        {
            // Only whoever runs the test does it.
            let name = drip_code::needs::TELL.to_string() + &self.effect_name(id, at);
            self.tell(name, given.concat(), vec![]);
            return (vec![], result);
        }
        if self.test {
            let function = self.function(Key::Asked(Asked::Effect(id, at)));
            let slots = self.call_function(function, given.concat(), &result);
            return (slots, result);
        }
        let name = self.effect_name(id, at);
        if matches!(&*name, "Clock.move" | "Clock.wake") {
            self.cannot(span, format!("`{name}` works only in a test"), "");
        }
        if let Some(now) = Now::named(&name) {
            return (self.now(now, given.concat(), &result), result);
        }
        let answer = self.app.answer_of(id, at);
        let answer = answer.map(|it| {
            // All the arguments have run, including any the answer leaves out.
            if let DeclKind::Fn(f) = &self.app.decls[it].kind {
                given.truncate(f.inputs.len());
            }
            (it, self.function(Key::Decl(it, [].into())))
        });
        if answer.is_some() {
            let place = Place {
                span,
                ..self.f.place
            };
            self.in_drip.push(((id, at), place, self.f.id));
        }
        if self.is_told(id, at) {
            match answer {
                Some((decl, function)) => {
                    let name = self.told_start(id, at, decl);
                    self.start_of(function, name);
                    self.tell_start(vec![function], None, given.concat());
                }
                None => {
                    let name = drip_code::needs::TELL.to_string() + &name;
                    let name = self.with_hosts(&name, id, at, span);
                    self.tell(name, given.concat(), vec![]);
                }
            }
            return (vec![], result);
        }
        if let Some((_, function)) = answer {
            let slots = self.when_allowed(id, at, &result, |lower| {
                lower.call_function(function, given.concat(), &result)
            });
            return (slots, result);
        }
        let marks = self.types.marks(self.effect_parts(id, at).1);
        let name = self.with_hosts(&name, id, at, span) + &marks;
        let slots = self.when_allowed(id, at, &result, |lower| {
            lower.ask(name, given.concat(), &result)
        });
        (slots, result)
    }

    /// Reads the clock or a random number.
    fn now(&mut self, now: Now, from: Vec<Slot>, result: &Type) -> Vec<Slot> {
        let out = self.new_slots(result);
        self.step(What::Now(now), out.clone(), from);
        out
    }

    /// Lets the user say yes first where the phone wants that. A no is the failure of the call.
    fn when_allowed(
        &mut self,
        id: Id,
        at: usize,
        result: &Type,
        then: impl FnOnce(&mut Self) -> Vec<Slot>,
    ) -> Vec<Slot> {
        let of = self.app.asks_user.get(&(id, at));
        // An app build that can't ask doesn't get the question. The call fails there as it always did.
        let of = of.filter(|_| self.has(self.names["Permission"][0], None));
        let (Some(of), Type::OrError(value, kind)) = (of, result) else {
            return then(self);
        };
        let nothing = Type::OrError(Type::Nil.into(), *kind);
        let from = [of.clone(), crate::native::shown_part(self.app, id, at)];
        let from = from.map(|text| self.text_of(&text)).to_vec();
        let given = self.call_language("permission_for", &[], from, &nothing);
        let (failed, error, _) = self.parts(given, *kind);
        self.joined(result, |lower, slots, done| {
            let (no, yes) = (lower.block(), lower.block());
            lower.end(End::If {
                test: failed,
                yes: no,
                no: yes,
            });
            lower.begin(no);
            let mut from = vec![failed];
            from.extend(error);
            from.extend(lower.zeros(value));
            lower.copy_all(&from, slots);
            lower.jump(done);
            lower.begin(yes);
            let from = then(lower);
            lower.copy_all(&from, slots);
            lower.jump(done);
        })
    }

    /// `Camera.open() { camera => .. }`. The engine closes it when it's told `close`, or when the task ends before that.
    fn open_call(&mut self, id: Id, at: usize, call: &'t Call, span: Span) -> (Vec<Slot>, Type) {
        let (inputs, result) = self.effect_parts(id, at);
        let of: Rc<[Type]> = call.of.iter().map(|ty| self.ty(ty)).collect();
        let types = self.input_types(id, inputs, &of);
        let mut given = self.given(id, inputs, &call.inputs, &types, &of);
        self.bound_inputs(id, inputs, call, span, &mut given);
        let result = self.types.stored(&result.fill(id, &of));
        let (Some(block), Some(takes)) = (given.pop(), types.last()) else {
            unreachable!("the block is its last input");
        };
        let (Type::OrError(value, kind), Type::Fn(opened, _)) = (&result, takes) else {
            unreachable!("the check looked at that");
        };
        let block = self.fixed(block);
        let opened = if self.test {
            // Nothing is open in a test, so a number stands for it.
            let asked = Asked::Effect(id, at);
            let function = self.function(Key::Asked(asked.clone()));
            let nothing = Type::OrError(Type::Nil.into(), *kind);
            let mut slots = self.call_function(function, given.concat(), &nothing);
            slots.extend(self.read_state(&Hidden::Count(asked), None));
            slots
        } else {
            let name = drip_code::needs::with_block(&self.effect_name(id, at));
            let name = self.with_hosts(&name, id, at, span);
            let opened = Type::OrError(opened[0].clone().into(), *kind);
            self.when_allowed(id, at, &opened, |lower| {
                lower.ask(name, given.concat(), &opened)
            })
        };
        let (failed, error, handle) = self.parts(opened, *kind);
        let at = self.types.function(takes);
        self.report_type();
        let slots = self.joined(&result, |lower, slots, done| {
            let (yes, no) = (lower.block(), lower.block());
            lower.end(End::If {
                test: failed,
                yes,
                no,
            });
            lower.begin(yes);
            let mut from = vec![failed];
            from.extend(error);
            from.extend(lower.zeros(value));
            lower.copy_all(&from, slots);
            lower.jump(done);
            lower.begin(no);
            let from = [block, handle.clone()].concat();
            let given = lower.call_value_of(at, from, &result);
            lower.copy_all(&given, slots);
            lower.tell("close", handle, vec![]);
            lower.jump(done);
        });
        (slots, result.clone())
    }

    /// Asks the engine, and waits for the answer.
    pub(super) fn ask(&mut self, name: String, from: Vec<Slot>, result: &Type) -> Vec<Slot> {
        let results = self.types.results(result);
        let at = self.effect(name, false, &from, results);
        self.gives_all(What::Ask(at), from, result)
    }

    /// The place of an effect in the table.
    pub(super) fn effect(
        &mut self,
        name: String,
        tells: bool,
        from: &[Slot],
        results: Vec<u16>,
    ) -> usize {
        let inputs: Vec<u16> = from.iter().map(|&slot| self.f.func.slots[slot]).collect();
        let key = (name.clone(), inputs.clone(), results.clone());
        if let Some(&at) = self.effect_at.get(&key) {
            return at;
        }
        self.tables.effects.push(Effect {
            name,
            tells,
            inputs,
            results,
            starts: vec![],
        });
        let at = self.tables.effects.len() - 1;
        self.effect_at.insert(key, at);
        at
    }

    /// `wait`, which is an effect without looking like one. Nothing for any other function.
    pub(super) fn language_effect(&mut self, id: Id, call: &'t Call) -> Option<(Vec<Slot>, Type)> {
        if self.is_language(id, "wait") && !self.test {
            let time = self.in_order(&call.inputs, &[Type::Int]).concat();
            return Some((self.ask("wait".into(), time, &Type::Nil), Type::Nil));
        }
        if self.is_language(id, "wait_until") {
            if let Some(Some(until)) = call.inputs.first() {
                self.wait_until(until);
            }
            return Some((vec![], Type::Nil));
        }
        if self.is_language(id, "always") {
            if let Some(Some(run)) = call.inputs.first() {
                let run = self.expr(run);
                let start = self.call_start(&Type::Fn([].into(), Type::Nil.into()));
                self.tell("always.begins", run.clone(), vec![start]);
                self.f.always.push(run);
            }
            return Some((vec![], Type::Nil));
        }
        if self.is_language(id, "lock_take") {
            let name = self.in_order(&call.inputs, &[Type::Text]).concat();
            return Some((self.ask("lock.take".into(), name, &Type::Bool), Type::Bool));
        }
        if self.is_language(id, "measure") {
            let value = call.inputs.first()?.as_ref()?;
            let text = self.expr_as(value, &Type::Text);
            let width = match call.inputs.get(1).and_then(Option::as_ref) {
                Some(width) => self.expr_as(width, &Type::Num),
                None => vec![self.num(0.0)],
            };
            let name = match &call.look {
                Some(look) => self.expr(look)[0],
                None => self.int(-1),
            };
            let mut inputs = vec![
                (drip_code::told::measure::NAMED, Say::Slot(name)),
                (drip_code::told::measure::VALUE, Say::Slot(text[0])),
                (drip_code::told::measure::WIDTH, Say::Slot(width[0])),
            ];
            for (field, value) in &call.looks {
                inputs.extend(self.look_value(*field, value));
            }
            self.tell_at("text.measure", inputs, vec![]);
            let size = Type::Named(self.names["TextSize"][0], [].into());
            let answer = self.ask("text.measured".into(), vec![], &size);
            return Some((answer, size));
        }
        if self.is_language(id, "test_wait") || self.is_language(id, "test_wake") {
            let what = if self.is_language(id, "test_wait") {
                "test_wait"
            } else {
                "test_wake"
            };
            if !self.test {
                self.cannot(
                    self.f.place.span,
                    format!("`{what}` works only in a test"),
                    "",
                );
                return Some((vec![], Type::Nil));
            }
            let name = self.in_order(&call.inputs, &[Type::Text]).concat();
            let effect = if what == "test_wait" {
                "test.wait"
            } else {
                "test.wake"
            };
            return Some((self.ask(effect.into(), name, &Type::Nil), Type::Nil));
        }
        None
    }

    /// Looks at the condition, and again each time that the engine says that something changed.
    fn wait_until(&mut self, until: &'t Expr) {
        let bool = self.raw(Raw::Bool);
        let first = self.slot(bool);
        let yes = self.bool(true);
        self.step(What::Copy, Some(first), vec![yes]);
        let (head, sleep, done) = (self.block(), self.block(), self.block());
        self.jump(head);
        self.begin(head);
        self.test_in(until, done, sleep);
        self.begin(sleep);
        self.ask("wait.until".into(), vec![first], &Type::Nil);
        let no = self.bool(false);
        self.step(What::Copy, Some(first), vec![no]);
        self.jump(head);
        self.begin(done);
    }

    pub(super) fn single(
        &mut self,
        id: Id,
        of: &Rc<[Type]>,
        from: Vec<Slot>,
        result: &Type,
    ) -> Vec<Slot> {
        let func = self.function(Key::Decl(id, of.clone()));
        let at = self.fn_start(id, of, func);
        self.gives_all(What::Single(at), from, result)
    }

    /// Unique name without spaces for a `worker fn`'s effect and start, so `without_hosts` and replays keep it whole.
    pub(super) fn worker_name(&self, id: Id, of: &Rc<[Type]>) -> String {
        let DeclKind::Fn(function) = &self.app.decls[id].kind else {
            return format!("{}{}", drip_code::needs::WORKER, self.types.path(id));
        };
        let shown = |types: &mut dyn Iterator<Item = Type>| {
            let all: Vec<String> = types
                .map(|ty| self.types.means(&ty, &mut vec![]).replace(' ', ""))
                .collect();
            all.join(",")
        };
        let mut name = format!("{}{}", drip_code::needs::WORKER, self.types.path(id));
        if !of.is_empty() {
            name += &format!("<{}>", shown(&mut of.iter().cloned()));
        }
        let inputs = &mut function.inputs.iter().map(|input| input.ty.fill(id, of));
        name += &format!("({})", shown(inputs));
        name
    }

    /// Calls a `worker fn` via `Ask`, keeping its wrapper start alive through `Effect::starts`.
    pub(super) fn worker_call(
        &mut self,
        id: Id,
        of: &Rc<[Type]>,
        from: Vec<Slot>,
        result: &Type,
        raw_result: &Type,
    ) -> Vec<Slot> {
        let wrapper = self.function(Key::Worker(id, of.clone()));
        let start_name = self.worker_name(id, of);
        self.start_of(wrapper, start_name.clone());
        let marks = self.types.marks(raw_result);
        let results = self.types.results(result);
        let at = self.effect(start_name + &marks, false, &from, results);
        if !self.tables.effects[at].starts.contains(&wrapper) {
            self.tables.effects[at].starts.push(wrapper);
        }
        self.gives_all(What::Ask(at), from, result)
    }

    /// Wrapper start that runs a `worker fn` body on a worker thread and hands its packed results to `worker.gave`.
    pub(super) fn worker_wrapper(&mut self, id: FuncId, decl: Id, of: Rc<[Type]>) {
        let DeclKind::Fn(function) = &self.app.decls[decl].kind else {
            unreachable!("only a `worker fn` has a worker wrapper");
        };
        self.start_own(id);
        self.gives(&Type::Nil);
        let result = self.types.stored(&function.result.fill(decl, &of));
        let inputs = self.input_types(decl, &function.inputs, &of);
        let from: Vec<Slot> = inputs.iter().flat_map(|ty| self.input(ty)).collect();
        let body_fn = self.function(Key::Decl(decl, of));
        let given = self.call_function(body_fn, from, &result);
        let packed = self.packed(given, &result);
        self.ask(drip_code::needs::WORKER_GAVE.into(), packed, &Type::Nil);
        self.give(vec![]);
    }

    /// Creates the start wrapper for an exported pure function.
    pub(super) fn export_root(&mut self, decl: Id) -> (FuncId, String) {
        let wrapper = self.function(Key::Export(decl));
        let start_name = format!("export:{}", self.app.path(decl));
        self.start_of(wrapper, start_name.clone());
        (wrapper, start_name)
    }

    /// Wrapper start that runs an exported `pub fn` and hands its flat result slots to `worker.gave`.
    pub(super) fn export_wrapper(&mut self, id: FuncId, decl: Id) {
        let DeclKind::Fn(function) = &self.app.decls[decl].kind else {
            unreachable!("only a function can be exported");
        };
        self.start_own(id);
        self.gives(&Type::Nil);
        let result_raw = function.result.clone();
        let result = self.types.stored(&result_raw);
        let inputs = self.input_types(decl, &function.inputs, &[].into());
        let from: Vec<Slot> = inputs.iter().flat_map(|ty| self.input(ty)).collect();
        let body_fn = self.function(Key::Decl(decl, [].into()));
        let given = self.call_function(body_fn, from, &result);
        self.ask(drip_code::needs::WORKER_GAVE.into(), given, &Type::Nil);
        self.give(vec![]);

        let input_shapes = function
            .inputs
            .iter()
            .map(|inp| (inp.name.clone(), self.shape_for_export(&inp.ty)))
            .collect();
        let (result_shape, error_shape) = match result_raw.open().0 {
            Type::OrError(ok, err_id) => {
                let ok_plain = ok.open().0;
                let res = if *ok_plain == Type::Nil {
                    None
                } else {
                    Some(self.shape_for_export(ok))
                };
                let err = Some(self.shape_for_export(&Type::named(*err_id, &[])));
                (res, err)
            }
            Type::Nil => (None, None),
            _ => (Some(self.shape_for_export(&result_raw)), None),
        };
        let start = self.start_at[&id];
        self.tables.exports.push(Export {
            name: self.app.path(decl),
            start,
            inputs: input_shapes,
            result: result_shape,
            error: error_shape,
        });
    }

    // Several things at once.

    /// The parts of a `together` before any of them begins: for each its function, what that takes and what it gives.
    pub(super) fn prepared(&mut self, calls: &'t [Expr]) -> Vec<(FuncId, Vec<Slot>, Type)> {
        let mut all = vec![];
        for call in calls {
            let ty = self.ty(&call.ty);
            let (plain, first) = match &call.kind {
                ExprKind::Call(it) => (self.plain_call(it), self.inputs_of(it)),
                _ => (None, vec![]),
            };
            let (func, takes, gives) = match plain {
                Some(plain) => plain,
                None => {
                    let (func, takes) = self.alone(call, &ty, first);
                    (func, takes, ty)
                }
            };
            // Working out what a later one takes can't change this.
            all.push((func, self.fixed(takes), gives));
        }
        all
    }

    /// Runs these parts at once, and gives the value of each.
    pub(super) fn parts_at_once(
        &mut self,
        parts: Vec<(FuncId, Vec<Slot>, Type)>,
    ) -> Vec<Vec<Slot>> {
        let (mut group, mut from, mut types) = (vec![], vec![], vec![]);
        for (func, takes, gives) in parts {
            group.push(func);
            from.extend(takes);
            types.push(gives);
        }
        let results: Vec<Vec<u16>> = types.iter().map(|ty| self.types.results(ty)).collect();
        self.report_type();
        let out: Vec<Slot> = results.iter().flatten().map(|&ty| self.slot(ty)).collect();
        let at = match self.tables.groups.iter().position(|it| *it == group) {
            Some(at) => at,
            None => {
                self.tables.groups.push(group);
                self.tables.groups.len() - 1
            }
        };
        self.step(What::Together(at), out.clone(), from);
        let mut out = out.into_iter();
        let given: Vec<Vec<Slot>> = results
            .iter()
            .map(|types| out.by_ref().take(types.len()).collect())
            .collect();
        // What failed is looked at first: the values of a part that was stopped are zero.
        let given = given.into_iter().zip(&types);
        given.map(|(given, ty)| self.unpacked(given, ty)).collect()
    }

    /// What a part of `together` has to work out before it begins, when it isn't a plain call.
    fn inputs_of(&self, call: &'t Call) -> Vec<&'t Expr> {
        let own = match &call.to {
            Target::Effect(..) => true,
            Target::Decl(id) => self.is_single(*id) || self.is_worker(*id),
            _ => false,
        };
        let mut all = vec![];
        for input in call.inputs.iter().flatten() {
            match &input.kind {
                ExprKind::Source { inputs, .. } => all.extend(inputs.iter().flatten()),
                // These are the same later.
                ExprKind::Local(_) | ExprKind::Small { .. } | ExprKind::Fn(_) => {}
                _ if own => all.push(input),
                _ => {}
            }
        }
        all.extend(call.scope.as_deref().filter(|_| own));
        all
    }

    /// A function of its own for one value, and what it takes along. The values in `first` are worked out here, and not in it.
    pub(super) fn alone(
        &mut self,
        value: &'t Expr,
        ty: &Type,
        first: Vec<&'t Expr>,
    ) -> (FuncId, Vec<Slot>) {
        let (outside, mut takes) = self.outside(Part::Expr(value));
        for value in &first {
            let slots = self.expr(value);
            takes.extend(self.fixed(slots));
        }
        let id = self.reserve();
        let code = Code {
            slots: HashMap::new(),
            ..self.f.code.clone()
        };
        let job = Job::Alone {
            value,
            ty: ty.clone(),
            code,
            outside,
            first,
        };
        self.jobs.push_back((id, job));
        (id, takes)
    }

    /// What a part of this function uses from the rest of it: the scope, and these locals.
    pub(super) fn outside(&self, part: Part<'t>) -> (Vec<LocalId>, Vec<Slot>) {
        let mut outside = vec![];
        each_expr(part, &mut |value| {
            if let ExprKind::Local(local) = value.kind
                && self.f.code.slots.contains_key(&local)
                && !outside.contains(&local)
            {
                outside.push(local);
            }
        });
        let scope = self.f.code.scope.map(|(_, slot)| slot);
        let locals = outside.iter().flat_map(|local| &self.f.code.slots[local]);
        let takes = scope.into_iter().chain(locals.copied()).collect();
        (outside, takes)
    }

    // Tests: an effect is a function that counts, and gives what the test said.

    /// Looks through the tests being built for functions that one of them answers or counts.
    pub(super) fn find_answered(&mut self, roots: &[Id]) {
        let mut found = HashSet::new();
        for &id in roots {
            let (DeclKind::Test(body) | DeclKind::Always(body)) = &self.app.decls[id].kind else {
                continue;
            };
            each_expr(Part::Block(&body.core(self.app).block), &mut |value| {
                if let ExprKind::Call(call) = &value.kind
                    && matches!(call.to, Target::Answer | Target::Calls)
                    && let Some(Some(Expr {
                        kind: ExprKind::Fn(Target::Decl(id)),
                        ..
                    })) = call.inputs.first()
                {
                    found.insert(*id);
                }
            });
        }
        self.answered = found;
    }

    /// Whether a call of this function goes to what a test says about it.
    pub(super) fn is_answered(&self, id: Id) -> bool {
        self.test && (self.answered.contains(&id) || self.is_language(id, "wait"))
    }

    fn asked_name(&self, asked: &Asked) -> String {
        match asked {
            Asked::Effect(id, at) => self.effect_name(*id, *at),
            Asked::Decl(id, of) if of.is_empty() => self.types.path(*id),
            Asked::Decl(id, of) => {
                let of: Vec<String> = of
                    .iter()
                    .map(|ty| self.types.means(ty, &mut vec![]))
                    .collect();
                format!("{}<{}>", self.types.path(*id), of.join(", "))
            }
        }
    }

    /// The type of what can be asked, as a function.
    fn asked_type(&self, asked: &Asked) -> Type {
        let own;
        let (id, of, inputs, result) = match asked {
            Asked::Effect(id, at) => {
                let (inputs, result) = self.effect_parts(*id, *at);
                own = plain(inputs, result);
                (*id, &[][..], own.0, &own.1)
            }
            Asked::Decl(id, of) => match &self.app.decls[*id].kind {
                DeclKind::Fn(function) => (*id, &**of, &*function.inputs, &function.result),
                DeclKind::Screen(function) => {
                    own = (&[][..], Type::maybe(function.result.clone()));
                    (*id, &**of, &*function.inputs, &own.1)
                }
                _ => (*id, &**of, &[][..], &Type::Nil),
            },
        };
        let stored = |ty: &Type| self.types.stored(&ty.fill(id, of));
        Type::Fn(
            inputs.iter().map(|input| stored(&input.ty)).collect(),
            stored(result).into(),
        )
    }

    /// What `answer` and `calls` are about.
    fn asked(&mut self, call: &Call, span: Span) -> Option<Asked> {
        match call.inputs.first() {
            Some(Some(Expr {
                kind: ExprKind::Fn(target),
                ty,
                ..
            })) => match target {
                Target::Effect(id, at) => Some(Asked::Effect(*id, *at)),
                Target::Decl(id) if matches!(self.app.decls[*id].kind, DeclKind::Screen(_)) => {
                    Some(Asked::Decl(*id, [].into()))
                }
                Target::Decl(id) => {
                    let want = self.ty(ty);
                    self.types_of(*id, &want).map(|of| Asked::Decl(*id, of))
                }
                _ => None,
            },
            _ => {
                self.cannot(
                    span,
                    "How often a source was asked can't run yet",
                    "count the function that it calls",
                );
                None
            }
        }
    }

    pub(super) fn calls(&mut self, call: &'t Call, span: Span) -> Vec<Slot> {
        match self.asked(call, span) {
            // Whoever runs the test counts these, because reading them changes nothing.
            Some(asked) if self.reads(&asked).is_some() => {
                let name = crate::READS.to_string() + &self.asked_name(&asked);
                self.ask(name, vec![], &Type::Int)
            }
            Some(asked) => self.read_state(&Hidden::Count(asked), None),
            None => vec![self.int(0)],
        }
    }

    /// `answer(what, with)`. The answer is always kept as a function.
    pub(super) fn answer_with(&mut self, call: &'t Call, span: Span) {
        let of = call.inputs.first().and_then(Option::as_ref);
        if of.is_some_and(|of| matches!(of.kind, ExprKind::Source { .. })) {
            return self.answer_source(call, span);
        }
        let Some(asked) = self.asked(call, span) else {
            return;
        };
        let Some(Some(with)) = call.inputs.get(1) else {
            return self.own_mistake(span, "an answer without a value");
        };
        let ty = self.asked_type(&asked);
        let Type::Fn(_, result) = &ty else {
            unreachable!("whatever can be asked is a function");
        };
        let own = self.ty(&with.ty);
        let function = if matches!(own, Type::Fn(..)) && !matches!(**result, Type::Fn(..)) {
            let value = self.expr(with);
            if own == ty {
                value[0]
            } else {
                let wrap = self.function(Key::Wrap(own, ty.clone()));
                self.closure(wrap, &ty, value, "wrap".into())
            }
        } else {
            // `fail` ends only the function that gives the answer.
            let (func, takes) = self.alone(with, result, vec![]);
            let slots = self.call_function(func, takes, result);
            let always = self.function(Key::Always(ty.clone()));
            self.closure(always, &ty, slots, "always".into())
        };
        let kept = self.some(vec![function], &Type::maybe(ty));
        self.write_state(&Hidden::Answer(asked.clone()), None, kept);
        let time = match call.inputs.get(2) {
            Some(Some(after)) => self.expr(after),
            _ => vec![self.int(0)],
        };
        self.write_state(&Hidden::Late(asked), None, time);
    }

    /// In a test, whoever runs it gives it to each `on` and answers when all that comes of it is done. In the app only the plugin that answers the
    /// effect in Drip has it. It waits for nobody there, as native code doesn't either.
    pub(super) fn happen(&mut self, id: Id, at: usize, call: &'t Call, span: Span) {
        let is_own = self.app.sends(id, self.f.code.file);
        if !self.test && !is_own {
            let fix = "an event comes from the plugin that answers the effect, so only its file can send one";
            return self.cannot(span, "`happen` works only in a test", fix);
        }
        let given = call.inputs.iter().flatten();
        let given = given.flat_map(|value| self.expr(value)).collect();
        let name = crate::HAPPEN.to_string() + &self.effect_name(id, at);
        if !self.test {
            return self.tell(drip_code::needs::TELL.to_string() + &name, given, vec![]);
        }
        self.ask(name, given, &Type::Nil);
    }

    pub(super) fn sim_errors(&mut self, id: Id, at: usize, call: &'t Call) {
        if !self.app.sim {
            return;
        }
        let given: Vec<Slot> = call
            .inputs
            .iter()
            .flatten()
            .flat_map(|value| self.expr(value))
            .collect();
        let name =
            drip_code::needs::TELL.to_string() + crate::SIM_ERROR + &self.effect_name(id, at);
        self.tell(name, given, vec![]);
    }

    pub(super) fn sim_event(&mut self, id: Id, at: usize, call: &'t Call) {
        if !self.app.sim {
            return;
        }
        let given: Vec<Slot> = call
            .inputs
            .iter()
            .flatten()
            .flat_map(|value| self.expr(value))
            .collect();
        let name =
            drip_code::needs::TELL.to_string() + crate::SIM_EVENT + &self.effect_name(id, at);
        self.tell(name, given, vec![]);
    }

    pub(super) fn start_own(&mut self, id: FuncId) {
        let code = Code {
            file: self.language,
            owner: 0,
            of: [].into(),
            locals: &[],
            slots: HashMap::new(),
            sources: HashMap::new(),
            scope: None,
        };
        self.start(id, code, Span::default());
    }

    /// What an effect reads that answers at once.
    fn reads(&self, asked: &Asked) -> Option<Now> {
        match asked {
            Asked::Effect(..) => Now::named(&self.asked_name(asked)),
            Asked::Decl(..) => None,
        }
    }

    /// The clock or a random number in a test. The first value of a state can read it too, so this neither pauses nor changes anything.
    fn read_body(&mut self, asked: &Asked, now: Now, ty: &Type) {
        let Type::Fn(types, result) = ty else {
            unreachable!("whatever can be asked is a function");
        };
        self.gives(result);
        let inputs: Vec<Slot> = types.iter().flat_map(|ty| self.input(ty)).collect();
        // Also with an answer, because this is what counts it.
        let read = self.now(now, inputs.clone(), result);
        let answer = self.read_state(&Hidden::Answer(asked.clone()), None);
        let (there, missing) = (self.block(), self.block());
        let mut from = self.is_there(&answer, &Type::maybe(ty.clone()), there, missing);
        self.begin(there);
        let (name, shown) = self.told_of(asked, &inputs);
        self.tell(drip_code::needs::TELL.to_string() + &name, shown, vec![]);
        from.extend(&inputs);
        let at = self.types.function(ty);
        let slots = self.call_value_of(at, from, result);
        self.give(slots);

        self.begin(missing);
        // The time belongs to whoever runs the test, and `drip sim` has numbers of its own.
        if now != Now::Clock && !self.app.sim {
            // The states of the app get their first values before a test can answer.
            let (begun, before) = (self.block(), self.block());
            let test = self.read_state(&Hidden::Begun, None)[0];
            self.end(End::If {
                test,
                yes: begun,
                no: before,
            });
            self.begin(begun);
            self.stop(NO_ANSWER);
            self.begin(before);
        }
        self.give(read);
    }

    pub(super) fn asked_body(&mut self, id: FuncId, asked: &Asked) {
        self.start_own(id);
        if let Some(now) = self.reads(asked) {
            return self.read_body(asked, now, &self.asked_type(asked));
        }
        let screen = |id: Id| matches!(self.app.decls[id].kind, DeclKind::Screen(_));
        if let Asked::Decl(decl, _) = asked
            && !screen(*decl)
        {
            self.runs_in(self.app.decls[*decl].scope);
        }
        let ty = self.asked_type(asked);
        let Type::Fn(types, result) = &ty else {
            unreachable!("whatever can be asked is a function");
        };
        self.gives(result);
        let inputs: Vec<Slot> = types.iter().flat_map(|ty| self.input(ty)).collect();
        if !self.app.sim {
            let one = self.int(1);
            self.add_to(&Hidden::Count(asked.clone()), one);
        }

        let (name, shown) = self.told_of(asked, &inputs);
        let told = matches!(asked, Asked::Effect(id, at) if self.is_told(*id, *at));
        // Also without an answer, because nobody waits for one.
        if told {
            let name = drip_code::needs::TELL.to_string() + &name;
            self.tell(name, shown.clone(), vec![]);
        }
        let kept = Hidden::Answer(asked.clone());
        let answer = self.read_state(&kept, None);
        let (there, missing) = (self.block(), self.block());
        let mut from = self.is_there(&answer, &Type::maybe(ty.clone()), there, missing);
        self.begin(there);
        from.extend(&inputs);
        let mut number = vec![];
        if !told {
            // An answer is always a pause here too, so that a test finds what goes wrong when something else runs meanwhile.
            number = self.ask_test(asked, &name, &shown);
        }
        if self.app.sim
            && !told
            && let Type::OrError(of, kind) = result.as_ref()
            && let Some(&cmd) = number.first()
        {
            self.sim_fail_before(cmd, *kind, of, Some((asked, &name, &number)));
        }
        if self.app.sim {
            let one = self.int(1);
            self.add_to(&Hidden::Count(asked.clone()), one);
        }
        let at = self.types.function(&ty);
        let slots = self.call_value_of(at, from, result);
        if self.app.sim
            && !told
            && let Type::OrError(of, kind) = result.as_ref()
            && let Some(&cmd) = number.first()
        {
            self.sim_fail_after(cmd, *kind, of, Some((asked, &name, &number)));
        }
        self.tell_came(asked, &name, number, &slots);
        self.give(slots);

        self.begin(missing);
        match asked {
            Asked::Effect(id, at) if self.app.stand_in(*id, *at).is_some() => {
                let part = self.app.stand_in(*id, *at).expect("it's there");
                let mut number = vec![];
                if !told {
                    number = self.ask_test(asked, &name, &shown);
                }
                if self.app.sim
                    && !told
                    && let Type::OrError(of, kind) = result.as_ref()
                    && let Some(&cmd) = number.first()
                {
                    self.sim_fail_before(cmd, *kind, of, Some((asked, &name, &number)));
                }
                if self.app.sim {
                    let one = self.int(1);
                    self.add_to(&Hidden::Count(asked.clone()), one);
                }
                let function = self.function(Key::Decl(part, [].into()));
                let mut inputs = inputs;
                if let DeclKind::Fn(f) = &self.app.decls[part].kind {
                    let count = types[..f.inputs.len()]
                        .iter()
                        .map(|ty| self.slots(ty).len())
                        .sum();
                    inputs.truncate(count);
                }
                let slots = self.call_function(function, inputs, result);
                if self.app.sim
                    && !told
                    && let Type::OrError(of, kind) = result.as_ref()
                    && let Some(&cmd) = number.first()
                {
                    self.sim_fail_after(cmd, *kind, of, Some((asked, &name, &number)));
                }
                self.tell_came(asked, &name, number, &slots);
                self.give(slots);
            }
            Asked::Effect(..) => match &*self.asked_name(asked) {
                // The time belongs to whoever runs the test. So does the app itself, which has no update there and never starts anew.
                name @ ("Memory.used" | "Clock.move" | "Updates.check" | "Updates.restart"
                | "Updates.join") => {
                    let given = self.ask(name.into(), inputs, result);
                    self.give(given);
                }
                // Nobody waits for it, so a test only has to answer it to see what it was told.
                _ if told => self.give(vec![]),
                _ if self.app.sim => {
                    let missing_name = crate::SIM_MISSING.to_string() + &self.asked_name(asked);
                    let cmd = self.ask(missing_name, vec![], &Type::Int);
                    if let Type::OrError(of, kind) = result.as_ref() {
                        self.sim_fail_before(cmd[0], *kind, of, None);
                    }
                    self.stop(NO_ANSWER);
                }
                _ => self.stop(NO_ANSWER),
            },
            Asked::Decl(decl, _) if self.is_language(*decl, "wait") => {
                self.ask("wait".into(), inputs, &Type::Nil);
                self.give(vec![]);
            }
            // Another test answers for it, and this one presses its buttons.
            Asked::Decl(decl, of) if matches!(self.app.decls[*decl].kind, DeclKind::Screen(_)) => {
                let screen = self.screen_of(*decl, of, inputs);
                let slots = self.ask_screen(vec![screen], result);
                self.give(slots);
            }
            Asked::Decl(decl, of) => {
                let scope = self.f.code.scope.map(|(_, slot)| slot);
                let from = scope.into_iter().chain(inputs).collect();
                let slots = if self.is_single(*decl) {
                    self.single(*decl, of, from, result)
                } else {
                    let function = self.function(Key::Decl(*decl, of.clone()));
                    self.call_function(function, from, result)
                };
                self.give(slots);
            }
        }
    }

    /// Waits for the time of an answer. In an app that is looked into, whoever runs the test gives a number for [`tell_came`](Self::tell_came).
    /// In `drip sim`, it returns a command: `0` = normal, `> 0` = fail before with case `cmd - 1`, `< 0` = fail after with case `-cmd - 1`.
    fn ask_test(&mut self, asked: &Asked, name: &str, shown: &[Slot]) -> Vec<Slot> {
        let mut with = self.read_state(&Hidden::Late(asked.clone()), None);
        with.extend(shown);
        let gives = match self.app.looked_into || self.app.sim {
            true => Type::Int,
            false => Type::Nil,
        };
        self.ask(name.into(), with, &gives)
    }

    /// If `cmd > 0`, fails before the test's answer runs with error case `cmd - 1`.
    fn sim_fail_before(
        &mut self,
        cmd: Slot,
        kind: Id,
        of: &Type,
        came: Option<(&Asked, &str, &[Slot])>,
    ) {
        let zero = self.int(0);
        let bool_ty = self.raw(Raw::Bool);
        let test = self.fresh(What::Do(Op::LtI), bool_ty, vec![zero, cmd]);
        let (yes, no) = (self.block(), self.block());
        self.end(End::If { test, yes, no });
        self.begin(yes);
        let one = self.int(1);
        let int_ty = self.raw(Raw::Int);
        let case = self.fresh(What::Do(Op::SubI), int_ty, vec![cmd, one]);
        self.give_sim_error(case, kind, of, came);
        self.begin(no);
    }

    /// If `cmd < 0`, discards the test's answer and fails after it ran with error case `-cmd - 1`.
    fn sim_fail_after(
        &mut self,
        cmd: Slot,
        kind: Id,
        of: &Type,
        came: Option<(&Asked, &str, &[Slot])>,
    ) {
        let zero = self.int(0);
        let bool_ty = self.raw(Raw::Bool);
        let test = self.fresh(What::Do(Op::LtI), bool_ty, vec![cmd, zero]);
        let (yes, no) = (self.block(), self.block());
        self.end(End::If { test, yes, no });
        self.begin(yes);
        let int_ty = self.raw(Raw::Int);
        let neg = self.fresh(What::Do(Op::SubI), int_ty, vec![zero, cmd]);
        let one = self.int(1);
        let case = self.fresh(What::Do(Op::SubI), int_ty, vec![neg, one]);
        self.give_sim_error(case, kind, of, came);
        self.begin(no);
    }

    /// Builds and returns an `OrError` failure for error case `case` of enum `kind`.
    fn give_sim_error(
        &mut self,
        case: Slot,
        kind: Id,
        of: &Type,
        came: Option<(&Asked, &str, &[Slot])>,
    ) {
        let cases = self.types.cases(kind, &[].into());
        let bool_ty = self.raw(Raw::Bool);
        let count = cases.values.len();
        for at in 0..count {
            let last = at + 1 == count;
            let next = if last { None } else { Some(self.block()) };
            if let Some(no) = next {
                let want = self.int(at as i64);
                let test = self.fresh(What::Do(Op::EqI), bool_ty, vec![case, want]);
                let yes = self.block();
                self.end(End::If { test, yes, no });
                self.begin(yes);
            }
            let values: Vec<Vec<Slot>> = cases.values[at]
                .iter()
                .map(|(ty, _)| match ty {
                    Type::Text => vec![self.text_of("simulated failure")],
                    _ => self.zeros(ty),
                })
                .collect();
            let error = self.case(&cases, at, values);
            let mut all = vec![self.bool(true)];
            all.extend(error);
            all.extend(self.zeros(of));
            if let Some((asked, name, number)) = came {
                self.tell_came(asked, name, number.to_vec(), &all);
            }
            self.give(all);
            if let Some(no) = next {
                self.begin(no);
            }
        }
    }

    /// Tells what an answer gave, for `drip look` and `drip sim` replay files.
    fn tell_came(&mut self, asked: &Asked, name: &str, number: Vec<Slot>, slots: &[Slot]) {
        if number.is_empty() || !self.app.looked_into {
            return;
        }
        let gives = Some(self.exact_result(asked)).filter(|ty| self.types.is_whole(ty));
        let mut from = number;
        if gives.is_some() {
            from.extend(slots);
        }
        let answer = self.answers.get_mut(name).expect("it was just asked");
        answer.gives = gives;
        let name = drip_code::needs::TELL.to_string() + crate::CAME + name;
        self.tell(name, from, vec![]);
    }

    /// What it gives, as it's declared: that says what is private.
    fn exact_result(&self, asked: &Asked) -> Type {
        match asked {
            Asked::Effect(id, at) => self.effect_parts(*id, *at).1.clone(),
            Asked::Decl(id, of) => match &self.app.decls[*id].kind {
                DeclKind::Fn(function) | DeclKind::Screen(function) => {
                    function.result.fill(*id, of)
                }
                _ => Type::Nil,
            },
        }
    }

    /// The name by which a test tells that this was asked for, and the inputs that go with it.
    fn told_of(&mut self, asked: &Asked, inputs: &[Slot]) -> (String, Vec<Slot>) {
        let app = self.app;
        let (id, of, types) = match asked {
            Asked::Effect(id, at) => (*id, &[][..], self.effect_parts(*id, *at).0),
            Asked::Decl(id, of) => match &app.decls[*id].kind {
                DeclKind::Fn(function) | DeclKind::Screen(function) => {
                    (*id, &**of, &*function.inputs)
                }
                _ => (*id, &**of, &[][..]),
            },
        };
        let settings = types
            .iter()
            .enumerate()
            .filter_map(|(at, input)| {
                let index = app
                    .plugin_settings
                    .iter()
                    .position(|s| s.file == app.decls[id].file && s.inputs.contains(&input.span))?;
                Some((at, input.name.clone(), index))
            })
            .collect();
        let types: Vec<Type> = types.iter().map(|it| it.ty.fill(id, of)).collect();
        // An effect gets copies on a phone too. A function may get records that hold half of the app.
        let records = matches!(asked, Asked::Effect(..));
        let (mut told, mut given, mut from) = (vec![], vec![], 0);
        for ty in types {
            let stored = self.types.stored(&ty);
            let slots = self.types.slots(&stored).len();
            // For somebody who looks into the app, a record is there without its private fields.
            let whole = self.app.looked_into && records && !matches!(ty, Type::Private(_));
            if self.types.is_plain(&ty, records) || whole && self.types.is_whole(&ty) {
                given.extend(&inputs[from..from + slots]);
                told.push(Ok(ty));
            } else {
                let private = matches!(ty, Type::Private(_));
                told.push(Err(if private { "private" } else { ".." }));
            }
            from += slots;
        }
        let name = self.asked_name(asked);
        // A test writes it without its file.
        let shown = name.split_once('.').map_or(&*name, |it| it.1).to_string();
        let name = crate::ANSWERED.to_string() + &name;
        let answer = Answer {
            name: shown,
            inputs: told,
            settings,
            gives: None,
        };
        self.answers.insert(name.clone(), answer);
        (name, given)
    }

    /// `event { }` in a test. The engine starts an event of its own, which finds here what to do.
    pub(super) fn event(&mut self, call: &'t Call, span: Span) -> Vec<Slot> {
        let Some(Some(run)) = call.inputs.first() else {
            self.own_mistake(span, "an event without a block");
            return vec![self.bool(false)];
        };
        let run = self.expr(run);
        self.write_state(&Hidden::Event, None, run);
        let func = self.function(Key::Event);
        self.start_of(func, crate::EVENT.into());
        self.ask(crate::EVENT.into(), vec![], &Type::Bool)
    }

    /// `older(name, value)` sets a `saved` whose name says what it's for. Between two starts of the test it gets its real one.
    pub(super) fn older(&mut self, call: &'t Call, span: Span) {
        let [Some(name), Some(value)] = &*call.inputs else {
            return self.own_mistake(span, "an older value without a name");
        };
        let name = written(name).unwrap_or_default();
        let name = if name.contains('.') {
            name.into()
        } else {
            let file = &self.app.files[self.f.code.file].name;
            format!("{file}.{name}")
        };
        let ty = self.ty(&call.of[0]);
        let slots = self.expr_as(value, &ty);
        self.write_state(&Hidden::Older(name.into(), ty), None, slots);
    }

    pub(super) fn event_body(&mut self, id: FuncId) {
        self.start_own(id);
        self.gives(&Type::Nil);
        let run = self.read_state(&Hidden::Event, None);
        let at = self.types.function(&self.state_type(&Hidden::Event));
        self.call_value_of(at, run, &Type::Nil);
        self.give(vec![]);
    }

    pub(super) fn is_single(&self, id: Id) -> bool {
        matches!(&self.app.decls[id].kind, DeclKind::Fn(function) if function.kind == crate::tree::FnKind::Single)
    }

    pub(super) fn is_worker(&self, id: Id) -> bool {
        matches!(&self.app.decls[id].kind, DeclKind::Fn(function) if function.kind == crate::tree::FnKind::Worker)
    }

    /// Adds to a state in an event of its own, so that no `else undo` takes it back.
    fn add_to(&mut self, state: &Hidden, by: Slot) {
        let func = self.function(Key::Add(state.clone()));
        let at = self.state(state);
        let name = format!("add to {}", self.tables.states[at].name);
        let at = self.start_of(func, name);
        self.gives_all(What::Single(at), vec![by], &Type::Nil);
    }

    pub(super) fn add_body(&mut self, id: FuncId, state: &Hidden) {
        self.start_own(id);
        self.gives(&Type::Nil);
        let by = self.input(&Type::Int)[0];
        let before = self.read_state(state, None)[0];
        let sum = self.act(Op::AddI, Raw::Int, &[before, by]);
        self.write_state(state, None, vec![sum]);
        self.give(vec![]);
    }

    /// A function that takes its answer along, and one that makes the answer of another one fit.
    pub(super) fn answer_body(&mut self, id: FuncId, from: Option<&Type>, ty: &Type) {
        self.start_own(id);
        let Type::Fn(inputs, result) = ty else {
            unreachable!("an answer is kept as a function");
        };
        self.gives(result);
        let taken = self.input(from.unwrap_or(result));
        let mut slots: Vec<Slot> = inputs.iter().flat_map(|ty| self.input(ty)).collect();
        let Some(Type::Fn(takes, gives)) = from else {
            return self.give(taken);
        };
        let at = self.types.function(from.expect("it was just there"));
        slots.truncate(takes.iter().map(|ty| self.slots(ty).len()).sum());
        let slots = self.call_value_of(at, [taken, slots].concat(), gives);
        let slots = self.adapt(slots, gives, result);
        self.give(slots);
    }
}
