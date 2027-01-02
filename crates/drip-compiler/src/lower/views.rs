//! Screens, views and what they draw, looks and themes. `docs/views.md` says what each becomes.

use super::sources::Own;
use super::*;
use crate::native::{content, named_inputs};
use drip_code::told::{
    self, EACH_VALUE, FILL_CASE, FILL_COLOR, FILL_SHADER, NAMED, SITE, VALUES, field,
};
use drip_code::views::{named, number_of};

/// The parts that the engine draws. The others are views of the language, or can't run yet.
const PARTS: [&str; 41] = [
    "arranged",
    "canvas",
    "labels",
    "paragraph",
    "link",
    "action",
    "carry",
    "takes",
    "strokes",
    "tip",
    "themed",
    "box",
    "text",
    "column",
    "row",
    "stack",
    "card",
    "space",
    "button",
    "input",
    "list",
    "tap",
    "tap_at",
    "touch",
    "tap_twice",
    "hold",
    "scroll",
    "grid",
    "icon",
    "says",
    "above",
    "behind_bars",
    "in_sight",
    "sized",
    "clipped",
    "phone",
    "swipe",
    "pages",
    "zooms",
    "image",
    "counting",
];

/// What a `state` of a view keeps.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub(crate) enum Keeps {
    Value,
    /// Whether it has begun.
    Begun,
    /// The last value after `for`, which has this type.
    Last(Type),
    /// The scope that holds what is `saved` in the view, whichever of its names asks.
    Place(Id),
}

/// The function of a screen, a view or a behaviour, which is a view that draws nothing.
pub(super) fn drawn(app: &App, id: Id) -> Option<&Function> {
    match &app.decls[id].kind {
        DeclKind::View(function) | DeclKind::Screen(function) | DeclKind::Behavior(function) => {
            Some(function)
        }
        _ => None,
    }
}

/// Whether nobody may see this value in a file. One can have a private type only because of what is around it.
pub(super) fn is_private(app: &App, file: usize, value: &Expr) -> bool {
    matches!(value.ty, Type::Private(_)) && !app.plain.contains(&(file, value.span))
}

impl<'t> Lower<'t> {
    /// What a screen or view needs a kind of scope for.
    fn has_state(&self, id: Id) -> bool {
        let body = drawn(self.app, id).and_then(|it| it.body.as_ref());
        body.is_some_and(|body| {
            let states = body.locals.iter().any(|it| it.kind == LocalKind::State);
            states || self.has_change(&body.core(self.app).block)
        })
    }

    /// The function that draws a screen or a view.
    pub(super) fn view_body(&mut self, id: Id) {
        let Some(function) = drawn(self.app, id) else {
            unreachable!("only a screen or a view is drawn");
        };
        if let Some((panel, _)) = function.over {
            return self.over_view_body(id, function, panel);
        }
        let keeps = self.may_keep(id);
        let state = keeps || self.has_state(id);
        let kind = if state {
            Some(self.own_kind())
        } else {
            self.app.decls[id].scope
        };
        self.runs_in(kind);
        self.f.view = true;
        self.f.keeping = keeps.then(Default::default);
        self.gives(&Type::Nil);
        let inputs: Vec<Type> = function.inputs.iter().map(|it| self.ty(&it.ty)).collect();
        for (at, ty) in inputs.iter().enumerate() {
            let slots = self.input(ty);
            self.f.code.slots.insert(at, slots);
        }
        match function.body.as_ref().map(|body| body.core(self.app)) {
            Some(body) => {
                self.statements(&body.block);
                if let Some(value) = &body.block.value {
                    self.expr(value);
                }
            }
            None => self.cannot(self.f.place.span, "This view can't run yet", ""),
        }
        self.give(vec![]);
    }

    /// A screen that opens `over` a panel tells `screen.over` and calls that panel with `true`, a close function and its body.
    fn over_view_body(&mut self, id: Id, function: &'t Function, panel: Id) {
        let state = self.has_state(id);
        let kind = if state {
            Some(self.own_kind())
        } else {
            self.app.decls[id].scope
        };
        self.runs_in(kind);
        self.f.view = true;
        self.gives(&Type::Nil);
        let inputs: Vec<Type> = function.inputs.iter().map(|it| self.ty(&it.ty)).collect();
        let mut captures = Vec::new();
        if let Some((_, slot)) = self.f.code.scope {
            captures.push(slot);
        }
        for (at, ty) in inputs.iter().enumerate() {
            let slots = self.input(ty);
            captures.extend(&slots);
            self.f.code.slots.insert(at, slots);
        }
        self.tell("screen.over", vec![], vec![]);
        let open = self.bool(true);
        let nothing = Type::Fn([].into(), Type::Nil.into());
        let close_fn = self.function(Key::CloseScreen);
        let close = self.closure(close_fn, &nothing, vec![], "close screen".into());
        let body_fn = self.function(Key::OverBody(id));
        let called = format!("over {}", self.types.path(id));
        let body = self.closure(body_fn, &nothing, captures, called);
        let over_span = function.over.expect("over panel").1;
        let path = self.types.path(id);
        let site_num = (number_of(&format!("over {path}")) & 0x3fff_ffff) << 1;
        self.drawn.insert(
            site_num,
            Drawn {
                place: Place {
                    file: self.f.place.file,
                    span: over_span,
                    site: 0,
                },
                private: false,
            },
        );
        let site = self.int(site_num);
        let dressed = self.has_look(panel);
        if dressed {
            let part = self.types.path(panel);
            let from = vec![site, self.int(-1), self.int(number_of(&part))];
            self.tell("draw.dressed", from, vec![]);
        }
        let funcs = self.view_start(panel, &[].into());
        self.tell_start(funcs, Some(site), vec![open, close, body]);
        if dressed {
            self.tell("draw.end", vec![], vec![]);
        }
        self.give(vec![]);
    }

    /// The body of an `over` screen, run inside its panel view with the screen's own scope and inputs.
    pub(super) fn over_body(&mut self, id: Id) {
        let Some(function) = drawn(self.app, id) else {
            unreachable!("only a screen has an over body");
        };
        let state = self.has_state(id);
        let kind = if state {
            Some(self.own_kind())
        } else {
            self.app.decls[id].scope
        };
        self.runs_in(kind);
        self.f.view = true;
        self.gives(&Type::Nil);
        let inputs: Vec<Type> = function.inputs.iter().map(|it| self.ty(&it.ty)).collect();
        for (at, ty) in inputs.iter().enumerate() {
            let slots = self.input(ty);
            self.f.code.slots.insert(at, slots);
        }
        match function.body.as_ref().map(|body| body.core(self.app)) {
            Some(body) => {
                self.statements(&body.block);
                if let Some(value) = &body.block.value {
                    self.expr(value);
                }
            }
            None => self.cannot(self.f.place.span, "This view can't run yet", ""),
        }
        self.give(vec![]);
    }

    /// Passed as `close` to the panel of an `over` screen.
    pub(super) fn close_screen_body(&mut self) {
        self.gives(&Type::Nil);
        self.tell("screen.back", vec![], vec![]);
        self.give(vec![]);
    }

    /// Tells the engine something. That gives nothing and is no pause. The inputs have their numbers in this order, from 0 on. `runs` are
    /// the functions that the engine runs because of it.
    pub(super) fn tell(&mut self, name: impl Into<String>, from: Vec<Slot>, runs: Vec<FuncId>) {
        let inputs = (0..).zip(from).map(|(at, it)| (at, Say::Slot(it)));
        self.tell_at(name, inputs.collect(), runs);
    }

    /// The same with the number of each input, by [`drip_code::told`].
    pub(super) fn tell_at(
        &mut self,
        name: impl Into<String>,
        inputs: Vec<(u16, Say)>,
        runs: Vec<FuncId>,
    ) {
        let to = Whom::Effect(self.effect(name.into(), true, &[], vec![]));
        self.tell_whom(to, inputs, runs);
    }

    /// Tells the engine to begin the start of the first function, now or later. The others have the names of starts that it can take instead.
    /// Without a `site` it's no view.
    pub(super) fn tell_start(&mut self, funcs: Vec<FuncId>, site: Option<Slot>, from: Vec<Slot>) {
        let to = Whom::Start(self.start_at[&funcs[0]]);
        let site = site.into_iter().map(|site| (0, Say::Slot(site)));
        let from = (1..).zip(from).map(|(at, it)| (at, Say::Slot(it)));
        self.tell_whom(to, site.chain(from).collect(), funcs[1..].to_vec());
    }

    fn tell_whom(&mut self, to: Whom, mut inputs: Vec<(u16, Say)>, runs: Vec<FuncId>) {
        inputs.sort_by_key(|it| it.0);
        let mut from = vec![];
        let inputs = inputs.into_iter().map(|(at, say)| {
            let said = match say {
                Say::Slot(slot) => {
                    from.push(slot);
                    Said::Value(self.f.func.slots[slot])
                }
                Say::Start(func) => Said::Start(self.start_at[&func]),
            };
            (at, said)
        });
        let inputs: Vec<_> = inputs.collect();
        debug_assert!(inputs.windows(2).all(|two| two[0].0 < two[1].0));
        let tell = Tell { to, inputs, runs };
        let next = self.tables.tells.len();
        let at = *self.tell_at.entry(tell).or_insert_with_key(|tell| {
            self.tables.tells.push(tell.clone());
            next
        });
        self.step(What::Tell(at), None, from);
    }

    /// The function that draws a screen or a view, and those that a theme has for it. Each has a start.
    pub(super) fn view_start(&mut self, id: Id, of: &Rc<[Type]>) -> Vec<FuncId> {
        let mut all = vec![self.one_view(id, of)];
        for at in 0..self.built.get(&id).map_or(0, Vec::len) {
            let built = self.built[&id][at];
            all.push(self.one_view(built, of));
        }
        all
    }

    fn one_view(&mut self, id: Id, of: &Rc<[Type]>) -> FuncId {
        let func = self.function(Key::View(id, of.clone()));
        // The engine finds the kind of scope for its state by this name.
        let kind = self.types.view(id, of);
        let name = format!("view {}", self.types.path(kind));
        self.start_of(func, name);
        func
    }

    /// The start that calls a function which the engine kept, with the other inputs of its type.
    pub(super) fn call_start(&mut self, ty: &Type) -> FuncId {
        let func = self.function(Key::Calls(ty.clone()));
        let name = format!("call {}", self.types.means(ty, &mut vec![]));
        self.start_of(func, name);
        func
    }

    pub(super) fn calls_body(&mut self, ty: &Type) {
        self.gives(&Type::Nil);
        let Type::Fn(inputs, result) = ty else {
            unreachable!("only a function is called");
        };
        let mut from = self.input(ty);
        for ty in inputs.iter() {
            // As it is in a list, so that the engine can take it from there.
            let types = [self.item(ty)];
            let one = self.slot(types[0]);
            self.f.func.inputs += 1;
            self.f.taken.insert(one);
            from.extend(self.all_slots(one, ty));
        }
        let at = self.types.function(ty);
        self.report_type();
        self.call_value_of(at, from, result);
        self.give(vec![]);
    }

    /// A function of an `arranged`, a `canvas` or a `labels` as the engine calls it: one that looks at what the other gives and tells it. And
    /// the one whose start calls it.
    fn checked_function(
        &mut self,
        part: &str,
        given: Option<&'t Expr>,
        ty: &Type,
        id: Id,
        span: Span,
    ) -> (Slot, FuncId) {
        let own = match given {
            Some(value) => self.expr_as(value, ty),
            None => self.zeros(ty),
        };
        let told = if part == "clipped" {
            let Type::Fn(inputs, _) = ty else {
                unreachable!("clipped draws with a function");
            };
            let mut with_most = inputs.to_vec();
            with_most.push(Type::Int);
            Type::Fn(with_most.into(), Type::Nil.into())
        } else {
            told_only(ty)
        };
        // It has a place of its own, for one that gives something that can't be used.
        let (ty, owner) = (ty.clone(), self.f.code.owner);
        let tells = self.function(match part {
            "arranged" => Key::Arranges(ty, owner, span),
            "canvas" => Key::Paints(ty, owner, span),
            "clipped" => Key::Outlines(ty, owner, span),
            _ => Key::Anchors(ty, owner, span),
        });
        let called = format!("{part} {}", self.types.path(id));
        (
            self.closure(tells, &told, own, called),
            self.call_start(&told),
        )
    }

    pub(super) fn arranges_body(&mut self, ty: &Type) {
        self.gives(&Type::Nil);
        let Type::Fn(inputs, result) = ty else {
            unreachable!("a layout is a function");
        };
        let mut from = self.input(ty);
        let area = self.input(&inputs[0]);
        from.extend(&area);
        let at = self.types.function(ty);
        self.report_type();
        let placed = self.call_value_of(at, from, result);
        for (test, why) in [
            (
                "places_each",
                "This layout has to give one `Place` for each part, in their order",
            ),
            (
                "places_are_numbers",
                "This layout gave a place that is no number",
            ),
        ] {
            let mut slots = placed.clone();
            slots.extend(&area);
            let good = self.call_language(test, &[], slots, &Type::Bool);
            let (yes, no) = (self.block(), self.block());
            let test = good[0];
            self.end(End::If { test, yes, no });
            self.begin(no);
            self.stop(why);
            self.begin(yes);
        }
        self.tell("draw.placed", placed, vec![]);
        self.give(vec![]);
    }

    pub(super) fn paints_body(&mut self, ty: &Type) {
        self.gives(&Type::Nil);
        let Type::Fn(inputs, result) = ty else {
            unreachable!("a canvas draws with a function");
        };
        let mut from = self.input(ty);
        for input in inputs.iter() {
            from.extend(self.input(input));
        }
        let at = self.types.function(ty);
        self.report_type();
        let figures = self.call_value_of(at, from, result);
        for (test, why) in [
            (
                "figures_count",
                "A canvas can draw at most 10,000 figures at once",
            ),
            (
                "figures_steps",
                "A canvas can draw at most 50,000 path steps at once",
            ),
        ] {
            let good = self.call_language(test, &[], figures.clone(), &Type::Bool);
            let (yes, no) = (self.block(), self.block());
            let test = good[0];
            self.end(End::If { test, yes, no });
            self.begin(no);
            self.stop(why);
            self.begin(yes);
        }
        self.tell("draw.shapes", figures, vec![]);
        self.give(vec![]);
    }

    pub(super) fn anchors_body(&mut self, ty: &Type) {
        self.gives(&Type::Nil);
        let Type::Fn(inputs, result) = ty else {
            unreachable!("labels places with a function");
        };
        let mut from = self.input(ty);
        for input in inputs.iter() {
            from.extend(self.input(input));
        }
        let at = self.types.function(ty);
        self.report_type();
        let anchors = self.call_value_of(at, from, result);
        let good = self.call_language("anchors_count", &[], anchors.clone(), &Type::Bool);
        let (yes, no) = (self.block(), self.block());
        let test = good[0];
        self.end(End::If { test, yes, no });
        self.begin(no);
        self.stop("A labels layout can place at most 10,000 labels at once");
        self.begin(yes);
        self.tell("draw.anchors", anchors, vec![]);
        self.give(vec![]);
    }

    pub(super) fn outlines_body(&mut self, ty: &Type) {
        self.gives(&Type::Nil);
        let Type::Fn(inputs, result) = ty else {
            unreachable!("clipped draws with a function");
        };
        let mut from = self.input(ty);
        for input in inputs.iter() {
            from.extend(self.input(input));
        }
        let most = self.input(&Type::Int);
        let at = self.types.function(ty);
        self.report_type();
        let steps = self.call_value_of(at, from, result);
        let mut check = steps.clone();
        check.extend(most.clone());
        let good = self.call_language("outline_steps", &[], check, &Type::Bool);
        let (yes, no) = (self.block(), self.block());
        let test = good[0];
        self.end(End::If { test, yes, no });
        self.begin(no);
        let moving = self.call_language("outline_is_moving", &[], most, &Type::Bool);
        let (moving_yes, moving_no) = (self.block(), self.block());
        self.end(End::If {
            test: moving[0],
            yes: moving_yes,
            no: moving_no,
        });
        self.begin(moving_yes);
        self.stop("A moving clip path can have at most 2,000 steps across both shapes");
        self.begin(moving_no);
        self.stop("A clip path can have at most 50,000 steps");
        self.begin(yes);
        self.tell("draw.outline", steps, vec![]);
        self.give(vec![]);
    }

    // Sites.

    /// Which call in the source this is. It stays the same when something else there changes.
    fn site(&mut self, span: Span) -> Slot {
        let owner = self.f.code.owner;
        if !self.sites.contains_key(&owner) {
            let mut counts: HashMap<String, usize> = HashMap::new();
            let mut sites = HashMap::new();
            let path = self.types.path(owner);
            let file = self.app.decls[owner].file;
            let mut parts = vec![];
            // Also those in the defaults of its inputs, which come last, so that a new one changes no other.
            let function = drawn(self.app, owner);
            let body = function.and_then(|it| it.body.as_ref());
            let inputs = function.iter().flat_map(|it| &*it.inputs);
            let defaults = inputs.filter_map(|it| it.default.get());
            for body in body.into_iter().chain(defaults) {
                each_expr(Part::Block(&body.core(self.app).block), &mut |value| {
                    if value.ty != Type::View {
                        return;
                    }
                    let ExprKind::Call(call) = &value.kind else {
                        return;
                    };
                    let name = match &call.to {
                        Target::Decl(id) => self.types.path(*id),
                        _ => String::new(),
                    };
                    let count = counts.entry(name.clone()).or_default();
                    *count += 1;
                    let is_private = |it: &Expr| is_private(self.app, file, it);
                    let mut private = call.inputs.iter().flatten().any(is_private);
                    if matches!(call.to, Target::Decl(id) if self.is_language(id, "paragraph")) {
                        // Its pieces are one text.
                        each_expr(Part::Expr(value), &mut |it| {
                            if let ExprKind::Call(piece) = &it.kind {
                                private |= piece.inputs.iter().flatten().any(is_private);
                            }
                        });
                    }
                    // Only the parts next to it matter, so it can be a short number, which the module has room for in the code. The last bit
                    // is for a recording of what a user did, which hides what someone types into a part with something private. What comes last in the
                    // name hardly changes the lower bits, so the count comes first.
                    let site = number_of(&format!("{count} {path} {name}")) & 0x3fff_ffff;
                    let site = site << 1 | i64::from(private);
                    sites.insert(value.span, site);
                    let drawn = Drawn {
                        place: Place {
                            file,
                            span: value.span,
                            site: 0,
                        },
                        private,
                    };
                    parts.push((site, drawn));
                });
            }
            self.drawn.extend(parts);
            self.sites.insert(owner, sites);
        }
        let site = self.sites[&owner].get(&span).copied();
        self.int(site.unwrap_or(0))
    }

    // Parts.

    /// A call that draws something.
    pub(super) fn draws(&mut self, call: &'t Call, span: Span) {
        let id = match &call.to {
            Target::Decl(id) => *id,
            // `body()` draws right here.
            _ => return drop(self.call(call, span)),
        };
        let decl = &self.app.decls[id];
        let (DeclKind::View(function) | DeclKind::Behavior(function)) = &decl.kind else {
            return self.cannot(span, "This can't run yet", "");
        };
        if decl.file == self.language && function.body.is_none() {
            return self.own_part(id, function, call, span);
        }
        let site = self.site(span);
        // Only a view that has a look, `shared`, `mark` or `above_flights` gets a box for it.
        let dressed = !call.looks.is_empty()
            || call.look.is_some()
            || call.shared.is_some()
            || call.mark.is_some()
            || call.above_flights.is_some()
            || self.has_look(id);
        if dressed {
            let look = match &call.look {
                Some(look) => self.expr(look)[0],
                None => self.int(-1),
            };
            let part = self.types.path(id);
            let part = self.int(number_of(&part));
            let mut inputs = vec![
                (SITE, Say::Slot(site)),
                (NAMED, Say::Slot(look)),
                (told::around::PART, Say::Slot(part)),
            ];
            self.looks_of(call, &mut inputs);
            self.tell_at("draw.dressed", inputs, vec![]);
        }
        self.view_told(id, function, call, site);
        if dressed {
            self.tell("draw.end", vec![], vec![]);
        }
    }

    /// Whether the app has a look without a name for this view, maybe in a theme.
    fn has_look(&self, id: Id) -> bool {
        self.default_looks.contains(&id)
    }

    /// Tells the engine that this view belongs here. It draws it later, or not at all when nothing in it changed.
    fn view_told(&mut self, id: Id, function: &'t Function, call: &'t Call, site: Slot) {
        let of: Rc<[Type]> = call.of.iter().map(|ty| self.view_type(id, ty)).collect();
        let types = self.input_types(id, &function.inputs, &of);
        let given = self.given(id, &function.inputs, &call.inputs, &types, &of);
        let funcs = self.view_start(id, &of);
        self.tell_start(funcs, Some(site), given.concat());
    }

    /// What a call says about the look of its part.
    fn looks_of(&mut self, call: &'t Call, inputs: &mut Vec<(u16, Say)>) {
        for (field, value) in &call.looks {
            inputs.extend(self.look_value(*field, value));
        }
        let keys = [(&call.shared, field::SHARED), (&call.mark, field::MARK)];
        for (value, field) in keys {
            if let Some(value) = value {
                let ty = self.types.stored(&value.ty);
                let slots = self.expr_as(value, &ty);
                inputs.extend(look_slots(field, slots));
            }
        }
        if let Some(value) = &call.above_flights {
            let slots = self.expr_as(value, &Type::Bool);
            inputs.extend(look_slots(field::ABOVE_FLIGHTS, slots));
        }
    }

    /// A view that holds `saved` values, or calls one with a type of its own, keeps its exact types (`date` vs `int`).
    fn view_type(&self, id: Id, ty: &Type) -> Type {
        if self.app.exact.contains(&id) {
            self.filled(ty)
        } else {
            self.ty(ty)
        }
    }

    /// A part that the engine draws.
    fn own_part(&mut self, id: Id, function: &'t Function, call: &'t Call, span: Span) {
        let name = &*self.app.decls[id].name;
        if name == "page" {
            return self.page(call, span);
        }
        if name == "key" {
            return self.keyed_view(call, span);
        }
        if !PARTS.contains(&name) {
            return self.cannot(span, format!("`{name}` can't run yet"), "");
        }
        let of: Rc<[Type]> = call.of.iter().map(|ty| self.ty(ty)).collect();
        let types = self.input_types(id, &function.inputs, &of);
        let body = function.inputs.iter().position(|it| it.ty == Type::View);
        let site = self.site(span);
        let look = match &call.look {
            Some(look) => self.expr(look)[0],
            None => self.int(-1),
        };
        let thing = told::thing(&format!("draw.{name}")).expect("the engine knows each part");
        let mut inputs = vec![(SITE, Say::Slot(site)), (NAMED, Say::Slot(look))];
        let mut runs = vec![];
        // What is written comes first, and then the defaults.
        let mut items = vec![];
        let mut counts = vec![];
        for (at, ty) in types.iter().enumerate() {
            let input = &function.inputs[at];
            // The body draws right after it. These two go as numbers and words.
            if Some(at) == body
                || matches!(
                    (name, &*input.name),
                    ("list" | "scroll" | "pages", "scroll")
                        | ("scroll", "clip_cross")
                        | ("scroll" | "list", "bars")
                        | ("list", "stays")
                        | ("input", "selection")
                )
            {
                continue;
            }
            let given = call.inputs.get(at).and_then(Option::as_ref);
            if given.is_none()
                && matches!((name, &*input.name), ("text" | "paragraph", "selectable"))
            {
                continue;
            }
            let place = thing
                .input(&input.name)
                .expect("the engine knows each input");
            if let Type::Fn(..) = ty {
                // The engine can't see that `nothing`, `touch_none`, or `no_outline` does nothing.
                if (matches!(name, "input" | "touch") || name == "clipped" && &*input.name == "to")
                    && given.is_none()
                    && input.default.get().is_some()
                {
                    continue;
                }
                match name {
                    "arranged" | "canvas" | "labels" | "clipped" => {
                        if self.app.stills
                            && given
                                .is_some_and(|value| is_private(self.app, self.f.code.file, value))
                        {
                            self.tell("draw.private", vec![], vec![]);
                        }
                        let (function, start) = self.checked_function(name, given, ty, id, span);
                        inputs.push((place, Say::Slot(function)));
                        let at = match name {
                            "arranged" => told::arranged::START,
                            "canvas" => told::canvas::START,
                            "clipped" => told::clipped::START,
                            _ => told::labels::START,
                        };
                        // Both of an `arranged` or `clipped` have the same one.
                        if inputs.iter().all(|it| it.0 != at) {
                            inputs.push((at, Say::Start(start)));
                        }
                        continue;
                    }
                    "list" => inputs.push((told::list::START, Say::Start(self.call_start(ty)))),
                    "sized" => inputs.push((told::sized::START, Say::Start(self.call_start(ty)))),
                    "tap_at" => inputs.push((told::tap_at::START, Say::Start(self.call_start(ty)))),
                    "tap_twice" => {
                        inputs.push((told::tap_twice::START, Say::Start(self.call_start(ty))))
                    }
                    "takes" => inputs.push((told::takes::START, Say::Start(self.call_start(ty)))),
                    "strokes" => {
                        inputs.push((told::strokes::START, Say::Start(self.call_start(ty))))
                    }
                    "input" if &*input.name == "select" => {
                        inputs.push((told::input::SELECT_START, Say::Start(self.call_start(ty))));
                    }
                    "touch" => {
                        if inputs.iter().all(|it| it.0 != told::touch::START) {
                            inputs.push((told::touch::START, Say::Start(self.call_start(ty))));
                        }
                    }
                    _ => runs.push(self.call_start(ty)),
                }
            }
            let slots = match given {
                Some(value) => {
                    let slots = if name == "clipped" && &*input.name == "at" {
                        self.with_finger(value, ty)
                            .unwrap_or_else(|| self.expr_as(value, ty))
                    } else {
                        self.expr_as(value, ty)
                    };
                    if self.app.stills && is_private(self.app, self.f.code.file, value) {
                        self.tell("draw.private", vec![], vec![]);
                    }
                    // A mark is for a text, and here `counting_words` gives it.
                    if name == "counting" {
                        slots
                    } else {
                        self.veiled(value, slots)
                    }
                }
                None => match input.default.get() {
                    Some(body) => self.default(body, id, &of, ty),
                    None => self.zeros(ty),
                },
            };
            match name {
                "list" if &*input.name == "items" => items.clone_from(&slots),
                "counting" if counts.len() < 4 => counts.extend(&slots),
                _ => {}
            }
            inputs.extend((place..).zip(slots.into_iter().map(Say::Slot)));
        }
        let first = call.inputs.first().and_then(Option::as_ref);
        if name == "counting" {
            let shown = self.call_language("counting_words", &[], counts, &Type::Text);
            let shown = match first {
                Some(value) => self.veiled(value, shown),
                None => shown,
            };
            inputs.push((told::counting::WORDS, Say::Slot(shown[0])));
        }
        if name == "icon" {
            self.note_asset(AssetKind::Icon, first, span);
        }
        if name == "phone" {
            // Two plugins can have a class with the same name.
            let class = first.and_then(written).unwrap_or_default();
            let class = format!("{}.{class}", self.app.files[self.f.code.file].name);
            inputs.retain(|it| it.0 != told::phone::CLASS);
            inputs.push((told::phone::CLASS, Say::Slot(self.text_of(&class))));
            let mut at = VALUES;
            for (_, value) in named_inputs(call) {
                let ty = self.ty(&value.ty);
                let calls = matches!(ty, Type::Fn(..)).then(|| {
                    let marks = self.types.input_marks(&self.filled(&value.ty));
                    (self.call_start(&ty), marks)
                });
                for slot in self.expr_as(value, &ty) {
                    inputs.push((at, Say::Slot(slot)));
                    if let Some((start, marks)) = &calls {
                        inputs.push((at + 1, Say::Start(*start)));
                        if !marks.is_empty() {
                            inputs.push((at + 2, Say::Slot(self.text_of(marks))));
                        }
                    }
                    at += EACH_VALUE;
                }
            }
            let place = Place {
                span,
                ..self.f.place
            };
            self.phones.push((class, place, self.f.place));
        }
        let named = |name| {
            let at = function.inputs.iter().position(|it| &*it.name == name);
            at.map(|at| (call.inputs.get(at).and_then(Option::as_ref), &types[at]))
        };
        if let ("list" | "scroll" | "pages", Some((given, ty))) = (name, named("scroll"))
            && (name != "pages" || given.is_some())
        {
            // The engine finds this number again in what follows it.
            let slots = match given {
                Some(value) => self.expr_as(value, ty),
                None => self.zeros(ty),
            };
            let number = self.call_language("scroll_number", &[], slots, &Type::Int);
            let at = match name {
                "list" => told::list::NUMBER,
                "pages" => told::pages::NUMBER,
                _ => told::scroll::NUMBER,
            };
            inputs.push((at, Say::Slot(number[0])));
        }
        if name == "scroll"
            && let Some((Some(value), ty)) = named("clip_cross")
            && !matches!(value.kind, ExprKind::Bool(true))
        {
            let slots = self.expr_as(value, ty);
            inputs.push((told::scroll::CLIP_CROSS, Say::Slot(slots[0])));
        }
        if matches!(name, "scroll" | "list")
            && let Some((Some(value), ty)) = named("bars")
            && !matches!(value.kind, ExprKind::Bool(false))
        {
            let slots = self.expr_as(value, ty);
            let at = if name == "list" {
                told::list::BARS
            } else {
                told::scroll::BARS
            };
            inputs.push((at, Say::Slot(slots[0])));
        }
        if let ("input", Some((Some(value), ty))) = (name, named("selection")) {
            let slots = self.expr_as(value, ty);
            let has = self.call_language("selection_has", &[], slots.clone(), &Type::Bool);
            let from = self.call_language("selection_from", &[], slots.clone(), &Type::Int);
            let to = self.call_language("selection_to", &[], slots, &Type::Int);
            inputs.push((told::input::HAS_SELECTION, Say::Slot(has[0])));
            inputs.push((told::input::FROM, Say::Slot(from[0])));
            inputs.push((told::input::TO, Say::Slot(to[0])));
        }
        if name == "list" {
            if let Some((Some(which), ty)) = named("stays") {
                let mut slots = items;
                slots.extend(self.expr_as(which, ty));
                let ty = Type::List(Type::Num.into());
                let rows = self.call_language("stays_rows", &of, slots, &ty);
                inputs.push((told::list::STAYS, Say::Slot(rows[0])));
            }
            let key = self.list_key_slot(&of[0]);
            inputs.push((told::list::KEY, Say::Slot(self.int(key))));
        }
        if name == "paragraph"
            && let Some(Some(inside)) = body.and_then(|at| call.inputs.get(at))
        {
            let mut has_pictures = false;
            each_expr(Part::Expr(inside), &mut |value| {
                if let ExprKind::Call(piece) = &value.kind
                    && let Target::Decl(target) = piece.to
                    && (self.is_language(target, "icon") || self.is_language(target, "image"))
                {
                    has_pictures = true;
                }
            });
            if has_pictures {
                inputs.push((told::paragraph::PICTURES, Say::Slot(self.bool(true))));
            }
        }
        self.looks_of(call, &mut inputs);
        let holds = name == "phone" && content(call).is_some();
        let name = if holds { "holder" } else { name };
        self.tell_at(format!("draw.{name}"), inputs, runs);
        let Some(body) = body.filter(|_| name != "phone") else {
            return;
        };
        match call.inputs.get(body) {
            Some(Some(Expr {
                kind: ExprKind::Small { body, .. },
                ..
            })) => {
                self.statements(body);
                if let Some(value) = &body.value {
                    self.expr(value);
                }
            }
            Some(Some(body_expr)) => {
                // One with a name draws here too.
                let from = self.expr(body_expr);
                let at = self.types.function(&types[body]);
                self.call_value_of(at, from, &Type::Nil);
            }
            _ => {}
        }
        self.tell("draw.end", vec![], vec![]);
    }

    /// `key(value) { .. }`: wraps its children in `draw.loop` / `draw.item` so changing `value` starts them anew.
    fn keyed_view(&mut self, call: &'t Call, span: Span) {
        let site = self.site(span);
        let Some(Some(value)) = call.inputs.first() else {
            return;
        };
        let ty = self.ty(&value.ty);
        let slots = self.expr(value);
        let has_record_key = matches!(
            &ty,
            Type::Named(id, _) if matches!(self.app.decls[*id].kind, DeclKind::Record { key: Some(_), .. })
        );
        let key = if has_record_key {
            self.key_of(slots[0], &ty)
        } else {
            slots
        };
        self.tell("draw.loop", vec![site], vec![]);
        self.tell("draw.item", key, vec![]);
        match call.inputs.get(1) {
            Some(Some(Expr {
                kind: ExprKind::Small { body, .. },
                ..
            })) => {
                self.statements(body);
                if let Some(value) = &body.value {
                    self.expr(value);
                }
            }
            Some(Some(body)) => {
                let from = self.expr(body);
                let at = self.types.function(&Type::Fn([].into(), Type::Nil.into()));
                self.call_value_of(at, from, &Type::Nil);
            }
            _ => {}
        }
        self.tell("draw.end", vec![], vec![]);
        self.tell("draw.end", vec![], vec![]);
    }

    /// A private text goes to the screen with a mark, when somebody looks into the app. Only the value of a `text` and of an `input` can be one.
    fn veiled(&mut self, value: &Expr, slots: Vec<Slot>) -> Vec<Slot> {
        if !self.app.looked_into || !is_private(self.app, self.f.code.file, value) {
            return slots;
        }
        let veil = self.text_of(&crate::VEIL.to_string());
        vec![self.act(Op::Join, Raw::Text, &[veil, slots[0]])]
    }

    /// `page(source) { value => .. }` is a choice right here: its body when there is something, and otherwise one of the views that the
    /// language has for this. It reads no more than that needs, because all that it reads draws it again.
    fn page(&mut self, call: &'t Call, span: Span) {
        let [Some(of), words, Some(body)] = &*call.inputs else {
            return self.own_mistake(span, "a page without a source");
        };
        let site = self.site(span);
        let Some((source, scope)) = self.source_place(of) else {
            return;
        };
        let state = |own| Hidden::Source(source, own);
        let kept = self.value_type(source);
        let ty = match &body.ty {
            Type::Fn(inputs, _) => self.ty(&inputs[0]),
            _ => return self.own_mistake(span, "a page whose body isn't a function"),
        };
        let (full, hollow, waits, done) = (self.block(), self.block(), self.block(), self.block());
        let value = self.state_in(&state(Own::Value), scope);
        let value = match &kept {
            Type::Maybe(_) => {
                let inner = self.is_there(&value, &kept, full, hollow);
                self.begin(hollow);
                self.jump(waits);
                self.begin(full);
                self.inside(value, &kept, &ty, inner)
            }
            _ => {
                let op = match &kept {
                    Type::Map(..) => Op::LenM,
                    _ => Op::LenL,
                };
                let (len, zero) = (self.act(op, Raw::Int, &value), self.int(0));
                let test = self.act(Op::EqI, Raw::Bool, &[len, zero]);
                self.end(End::If {
                    test,
                    yes: hollow,
                    no: full,
                });
                // An empty answer isn't the same as none.
                self.begin(hollow);
                let updated = self.state_in(&state(Own::Updated), scope);
                let (by_hand, answered) = (self.block(), self.block());
                self.end(End::If {
                    test: updated[0],
                    yes: answered,
                    no: by_hand,
                });
                self.begin(by_hand);
                let zero = self.int(0);
                let never = self.act(Op::EqI, Raw::Bool, &[updated[1], zero]);
                self.end(End::If {
                    test: never,
                    yes: waits,
                    no: answered,
                });
                self.begin(answered);
                match words {
                    Some(words) => {
                        let words = self.expr_as(words, &Type::Text);
                        self.page_view("page_empty", site, words);
                        self.jump(done);
                    }
                    None => self.jump(full),
                }
                self.begin(full);
                value
            }
        };
        let error = Type::maybe(Type::named(self.types.error, &[]));
        let failed = self.state_in(&state(Own::Error), scope);
        let (bad, good) = (self.block(), self.block());
        let why = self.is_there(&failed, &error, bad, good);
        self.begin(bad);
        let why = self.message(why, self.types.error);
        self.page_view("page_failed", site, vec![why]);
        self.jump(good);
        self.begin(good);
        match &body.kind {
            ExprKind::Small { inputs, body } => {
                if let [Some(local)] = &**inputs {
                    self.bind(*local, value);
                    self.page_in_view(*local, source, scope);
                }
                self.statements(body);
                if let Some(value) = &body.value {
                    self.expr(value);
                }
            }
            _ => {
                let mut from = self.expr(body);
                from.extend(value);
                let at = self.types.function(&self.ty(&body.ty));
                self.call_value_of(at, from, &Type::Nil);
            }
        }
        self.jump(done);

        self.begin(waits);
        let mut from = self.state_in(&state(Own::Error), scope);
        from.extend(self.state_in(&state(Own::Loading), scope));
        let again = self.function(Key::Again(source));
        let called = format!("again {}", self.types.path(source));
        let nothing = Type::Fn([].into(), Type::Nil.into());
        from.push(self.closure(again, &nothing, scope.into_iter().collect(), called));
        self.page_view("page_waits", site, from);
        self.jump(done);
        self.begin(done);
    }

    fn page_view(&mut self, name: &str, site: Slot, with: Vec<Slot>) {
        let id = self.names[name][0];
        let funcs = self.view_start(id, &[].into());
        self.tell_start(funcs, Some(site), with);
    }

    // Looks.

    /// Which slot of a `list` item holds its key for `scroll.show`: `-1` for the item itself, `>= 0` for a record's `key` slot, `-2` for none.
    fn list_key_slot(&mut self, item_ty: &Type) -> i64 {
        match self.types.stored(item_ty) {
            Type::Int | Type::Text => -1,
            Type::Named(id, of) => {
                let DeclKind::Record {
                    fields,
                    key: Some(key_at),
                    ..
                } = &self.app.decls[id].kind
                else {
                    return -2;
                };
                let field_ty = self.types.stored(&fields[*key_at].ty.fill(id, &of));
                if !matches!(field_ty, Type::Int | Type::Text) {
                    return -2;
                }
                let row = self.types.row(id, &of);
                match row.fields[*key_at].1.as_slice() {
                    [slot] => i64::from(*slot),
                    _ => -2,
                }
            }
            _ => -2,
        }
    }

    /// The value for a field of a look, with the numbers that it has there.
    pub(super) fn look_value(&mut self, field: usize, value: &'t Expr) -> Vec<(u16, Say)> {
        let look = self.names["Look"][0];
        let DeclKind::Record { fields, .. } = &self.app.decls[look].kind else {
            unreachable!("the language says what a look can set");
        };
        let field_name = &*fields[field].name;
        let at = told::field_named(field_name).expect("the engine knows each field");
        let at = told::slot(at.id, 0);
        if field_name == "fill" {
            // Plain colour: emit the single `Int` slot so apps without shaders pay 0 extra bytes.
            if let ExprKind::Case { case: 0, values } = &value.kind
                && values.len() == 1
            {
                let color = self.expr_as(&values[0], &Type::Int)[0];
                return vec![(at + FILL_COLOR, Say::Slot(color))];
            }
            if let ExprKind::Shader(shader) = &value.kind {
                let spec = self.lower_shader_spec(shader);
                return vec![(at + FILL_SHADER, Say::Slot(spec))];
            }
            let ty = self.types.stored(&fields[field].ty);
            let Type::Named(id, of) = &ty else {
                unreachable!("Look.fill is Brush");
            };
            let cases = self.types.cases(*id, of);
            self.report_type();
            let own = self.expr_as(value, &ty);
            let open = self.opened(&own, &cases);
            let color_at = usize::from(cases.values[0][0].1[0]);
            let spec_at = usize::from(cases.values[4][0].1[0]);
            return vec![
                (at + FILL_COLOR, Say::Slot(open[color_at])),
                (at + FILL_SHADER, Say::Slot(open[spec_at])),
                (at + FILL_CASE, Say::Slot(open[0])),
            ];
        }
        if field_name == "effects" {
            let ty = self.types.stored(&fields[field].ty);
            let list = self.expr_as(value, &ty);
            let nums_ty = Type::List(Type::Num.into());
            let packed = self.call_language("effect_numbers", &[], list, &nums_ty);
            return vec![(at, Say::Slot(packed[0]))];
        }
        let ty = self.types.stored(&fields[field].ty);
        let own = match self.with_finger(value, &ty) {
            Some(own) => own,
            None => self.expr_as(value, &ty),
        };
        let slots = match field_name {
            "font" => {
                let Type::Named(id, of) = &ty else {
                    unreachable!("a font is a record");
                };
                let row = self.types.row(*id, of);
                let all: Vec<u16> = row.fields.iter().flat_map(|it| it.1.clone()).collect();
                let types: Vec<u16> = all
                    .iter()
                    .map(|&at| self.types.records[usize::from(row.record)][usize::from(at)])
                    .collect();
                self.fields(own[0], &all, &types)
            }
            _ => own,
        };
        (at..).zip(slots.into_iter().map(Say::Slot)).collect()
    }

    /// `.title` where the look of a part goes.
    pub(super) fn look_name(&mut self, part: Id, name: &str) -> Slot {
        let name = format!("{}.{name}", self.types.path(part));
        self.int(number_of(&name))
    }

    /// `.accent` where a value of the theme goes. Which one that is depends on the theme, so only the engine knows.
    pub(super) fn theme_value(&mut self, group: &str, name: &str, ty: &Type) -> Vec<Slot> {
        let number = named(name);
        match (group, ty) {
            ("colors", _) => vec![self.int(number)],
            ("fonts", Type::Named(id, of)) => {
                let row = self.types.row(*id, of);
                self.report_type();
                let slots = vec![
                    self.text_of(""),
                    self.num(number as f64),
                    self.bool(false),
                    self.int(0),
                    self.num(0.0),
                    self.num(0.0),
                    self.bool(false),
                ];
                let raw = self.raw(Raw::Record(row.record));
                vec![self.fresh(What::New(vec![0, 1, 2, 3, 4, 5, 6]), raw, slots)]
            }
            _ => vec![self.num(number as f64)],
        }
    }

    /// The number of the name of a theme.
    pub(super) fn theme_number(&mut self, id: Id) -> Slot {
        let name = self.types.path(id);
        self.int(number_of(&name))
    }

    pub(super) fn shader_index(&mut self, func: Id) -> usize {
        if let Some(at) = self.shaders.iter().position(|(id, _)| *id == func) {
            return at;
        }
        let agsl = self.app.shaders.get(&func).cloned().unwrap_or_default();
        self.shaders.push((func, agsl));
        self.shaders.len() - 1
    }

    pub(super) fn once_body(&mut self) {
        self.gives(&Type::Nil);
        let all: Vec<String> = self.shaders.iter().map(|(_, s)| s.clone()).collect();
        for (idx, agsl) in all.into_iter().enumerate() {
            let id = self.int(idx as i64);
            let src = self.text_of(&agsl);
            self.tell("shader.def", vec![id, src], vec![]);
        }
        for (at, name) in std::mem::take(&mut self.moves).into_iter().enumerate() {
            let from = vec![self.int(at as i64), self.text_of(&name)];
            self.tell("event.def", from, vec![]);
        }
        if self.used_joined {
            self.tell("draw.joined", vec![], vec![]);
        }
        self.give(vec![]);
    }

    /// The numbers of a `shader(f, ..., else: c)`, as [`uniform`](told::uniform) says.
    pub(super) fn lower_shader_spec(&mut self, call: &'t ShaderCall) -> Slot {
        let nums = Type::List(Type::Num.into());
        let moving = Type::Named(self.names["Moving"][0], [].into());
        let moving = self.types.stored(&moving);
        let DeclKind::Fn(func) = &self.app.decls[call.func].kind else {
            unreachable!("shader target is a function");
        };
        let program = self.shader_index(call.func);
        let mut open = vec![self.num(program as f64)];
        let color = self.expr_as(&call.fallback, &Type::Int)[0];
        open.extend(self.color_parts(color));
        // What came before the last input that may be a track.
        let mut spec: Option<Slot> = None;
        for arg in &call.args {
            let ty = match arg.kind {
                ShaderUniformKind::Num => &Type::Num,
                ShaderUniformKind::Bool => &Type::Bool,
                ShaderUniformKind::Int | ShaderUniformKind::Color => &Type::Int,
            };
            let value = match (&arg.value, arg.kind) {
                (Some(value), ShaderUniformKind::Num) => match &value.kind {
                    // A number that doesn't move.
                    ExprKind::Case { case: 0, values } if self.finger_of(value).is_none() => {
                        self.expr_as(&values[0], ty)[0]
                    }
                    _ => {
                        let mut from = vec![self.nums(spec, std::mem::take(&mut open))];
                        from.extend(match self.with_finger(value, &moving) {
                            Some(own) => own,
                            None => self.expr_as(value, &moving),
                        });
                        spec = Some(self.call_language("with_moving", &[], from, &nums)[0]);
                        continue;
                    }
                },
                (Some(value), _) => self.expr_as(value, ty)[0],
                (None, _) => {
                    let default = func.inputs[arg.input].default.get();
                    let default = default.expect("the checker saw a default");
                    self.default(default, call.func, &[].into(), ty)[0]
                }
            };
            let (kind, values) = match arg.kind {
                ShaderUniformKind::Num => (told::uniform::FLOAT, vec![value]),
                ShaderUniformKind::Int => {
                    let value = self.act(Op::ToNum, Raw::Num, &[value]);
                    (told::uniform::INT, vec![value])
                }
                ShaderUniformKind::Bool => {
                    let value = self.joined(&Type::Num, |lower, out, done| {
                        let (yes, no) = (lower.block(), lower.block());
                        let test = value;
                        lower.end(End::If { test, yes, no });
                        for (block, num) in [(yes, 1.0), (no, 0.0)] {
                            lower.begin(block);
                            let num = lower.num(num);
                            lower.copy(num, out[0]);
                            lower.jump(done);
                        }
                    });
                    (told::uniform::FLOAT, value)
                }
                ShaderUniformKind::Color => (told::uniform::COLOR, self.color_parts(value)),
            };
            open.push(self.num(kind as f64));
            open.extend(values);
        }
        match spec {
            Some(spec) if open.is_empty() => spec,
            _ => self.nums(spec, open),
        }
    }

    /// The two numbers of a colour in a shader.
    fn color_parts(&mut self, color: Slot) -> Vec<Slot> {
        let part = self.int(told::uniform::PART);
        let parts = [Op::DivI, Op::RemI].map(|op| {
            let int = self.act(op, Raw::Int, &[color, part]);
            self.act(Op::ToNum, Raw::Num, &[int])
        });
        parts.to_vec()
    }

    /// A list of these numbers, after those of another one.
    fn nums(&mut self, before: Option<Slot>, nums: Vec<Slot>) -> Slot {
        let ty = Type::List(Type::Num.into());
        let raw = self.slots(&ty)[0];
        let list = self.fresh(What::Do(Op::NewL), raw, vec![]);
        for num in nums {
            self.step(What::Change(Op::Push), Some(list), vec![list, num]);
        }
        match before {
            Some(before) => self.call_language("with_nums", &[], vec![before, list], &ty)[0],
            None => list,
        }
    }

    /// Lowers `shader(f, ..., else: c)` to `Brush.Shader(spec)` (case 4 of `Brush`).
    pub(super) fn lower_shader(&mut self, call: &'t ShaderCall, brush_ty: &Type) -> Vec<Slot> {
        let spec = self.lower_shader_spec(call);
        let Type::Named(id, of) = brush_ty else {
            unreachable!("shader has type Brush or EffectShader");
        };
        if self.is_language(*id, "EffectShader") {
            let row = self.types.row(*id, of);
            self.report_type();
            let raw = self.slots(brush_ty)[0];
            return vec![self.fresh(What::New(row.fields[0].1.clone()), raw, vec![spec])];
        }
        let cases = self.types.cases(*id, of);
        self.report_type();
        self.case(&cases, 4, vec![vec![spec]])
    }

    /// The engine runs these once and keeps what they tell: all looks and themes, those of the language first and those of the app last.
    pub(super) fn dress(&mut self) {
        let app = self.app;
        let from = |id: &Id| match app.files[app.decls[*id].file].from {
            From::Language => 0,
            From::Plugin => 1,
            From::App => 2,
        };
        let is = |id: &Id| {
            matches!(
                app.decls[*id].kind,
                DeclKind::Theme { .. } | DeclKind::Look(_)
            )
        };
        let mut all: Vec<Id> = (0..app.decls.len()).filter(is).collect();
        all.sort_by_key(from);
        for (at, id) in all.into_iter().enumerate() {
            let func = self.function(Key::Dress(id));
            self.start_of(func, format!("look {at}"));
            if !self.others.contains(&func) {
                self.others.push(func);
            }
        }
    }

    pub(super) fn dress_body(&mut self, id: Id) {
        self.gives(&Type::Nil);
        match &self.app.decls[id].kind {
            DeclKind::Look(look) => {
                let theme = self.int(0);
                self.look(look, theme);
            }
            DeclKind::Theme {
                from,
                values,
                looks,
                views,
            } => {
                let theme = self.theme_number(id);
                let from = match from {
                    Some(from) => self.theme_number(*from),
                    None => self.int(0),
                };
                self.tell("theme", vec![theme, from], vec![]);
                for value in values {
                    self.told_value(id, value);
                }
                for look in looks {
                    self.look(look, theme);
                }
                for &(view, built) in views {
                    let names = [view, built].map(|it| self.types.path(it));
                    let from = names.iter().map(|name| self.text_of(name)).collect();
                    self.tell("theme.view", from, vec![]);
                }
            }
            _ => unreachable!("only a look or a theme"),
        }
        self.give(vec![]);
    }

    fn told_value(&mut self, id: Id, value: &'t ThemeValue) {
        let ty = self.types.stored(
            &value
                .value
                .block
                .value
                .as_ref()
                .map_or(Type::Nil, |it| it.ty.clone()),
        );
        let slots = self.default(&value.value, id, &[].into(), &ty);
        let name = self.int(named(&value.name));
        let mut from = vec![name];
        match (&*value.group, &ty) {
            ("colors" | "dark", _) => {
                from.extend(slots);
                from.push(self.bool(value.group == "dark"));
                self.tell("theme.color", from, vec![]);
            }
            ("fonts", Type::Named(kind, of)) => {
                let row = self.types.row(*kind, of);
                let all: Vec<u16> = row.fields.iter().flat_map(|it| it.1.clone()).collect();
                let types: Vec<u16> = all
                    .iter()
                    .map(|&at| self.types.records[usize::from(row.record)][usize::from(at)])
                    .collect();
                from.extend(self.fields(slots[0], &all, &types));
                self.tell("theme.font", from, vec![]);
            }
            (group, ty) => {
                from.extend(self.adapt(slots, ty, &Type::Num));
                let name = if group == "corners" {
                    "theme.corner"
                } else {
                    "theme.space"
                };
                self.tell(name, from, vec![]);
            }
        }
    }

    fn look(&mut self, look: &'t Look, theme: Slot) {
        let number = if look.screen {
            number_of("screen")
        } else {
            let part = look
                .part
                .map_or(String::new(), |part| self.types.path(part));
            match &look.name {
                Some(name) => number_of(&format!("{part}.{name}")),
                None => number_of(&part),
            }
        };
        let number = self.int(number);
        self.tell("look", vec![theme, number], vec![]);
        self.entries(look.core(self.app), 0);
    }

    fn entries(&mut self, entries: &'t [Entry], when: i64) {
        for entry in entries {
            match entry {
                Entry::Value(field, value) => {
                    let mut inputs = vec![(told::look_set::WHEN, Say::Slot(self.int(when)))];
                    inputs.extend(self.look_value(*field, value));
                    self.tell_at("look.set", inputs, vec![]);
                }
                Entry::When(name, entries) => {
                    let bit = told::when(name).expect("the checker knows the same names");
                    self.entries(entries, when | 1 << bit);
                }
            }
        }
    }

    // Screens.

    /// `Stops()` as a value: a function that tells the one view.
    pub(super) fn screen_value(&mut self, id: Id, call: &'t Call) -> Slot {
        let Some(function) = drawn(self.app, id) else {
            unreachable!("only a screen is opened");
        };
        let of: Rc<[Type]> = call.of.iter().map(|ty| self.view_type(id, ty)).collect();
        let types = self.input_types(id, &function.inputs, &of);
        let given = self.given(id, &function.inputs, &call.inputs, &types, &of);
        self.screen_of(id, &of, given.concat())
    }

    pub(super) fn screen_of(&mut self, id: Id, of: &Rc<[Type]>, given: Vec<Slot>) -> Slot {
        let func = self.function(Key::Shows(id, of.clone()));
        let of: Vec<String> = of
            .iter()
            .map(|ty| self.types.means(ty, &mut vec![]))
            .collect();
        let called = format!("screen {}<{}>", self.types.path(id), of.join(", "));
        let ty = Type::Fn([].into(), Type::Nil.into());
        self.closure(func, &ty, given, called)
    }

    /// The function behind such a value.
    pub(super) fn shows_body(&mut self, id: Id, of: &Rc<[Type]>) {
        let Some(function) = drawn(self.app, id) else {
            unreachable!("only a screen is opened");
        };
        self.gives(&Type::Nil);
        let types = self.input_types(id, &function.inputs, of);
        let given: Vec<Slot> = types.iter().flat_map(|ty| self.input(ty)).collect();
        let funcs = self.view_start(id, of);
        let site = self.int(0);
        self.tell_start(funcs, Some(site), given);
        if function.over.is_some() {
            self.tell("screen.over", vec![], vec![]);
        }
        self.give(vec![]);
    }

    /// What `go`, `open` and the like do. Nothing for any other function.
    pub(super) fn screen_effect(&mut self, id: Id, call: &'t Call) -> Option<(Vec<Slot>, Type)> {
        let name = [
            "go",
            "open",
            "ask",
            "toast",
            "still_drawn",
            "capture_drawn",
            "press",
            "press_long",
            "press_back",
            "write",
            "shows",
            "visible",
            "use",
            "resize",
            "show",
            "display_use",
        ]
        .into_iter()
        .find(|name| self.is_language(id, name))?;
        if name == "show" {
            let DeclKind::Fn(function) = &self.app.decls[id].kind else {
                return None;
            };
            let of = |name| {
                function.inputs.first().is_some_and(
                    |it| matches!(it.ty, Type::Named(s, _) if self.is_language(s, name)),
                )
            };
            if of("Slip") {
                let slip = call.inputs.first()?.as_ref()?;
                let ty = self.ty(&slip.ty);
                let slots = self.expr_as(slip, &ty);
                let number = self.call_language("slip_number", &[], slots, &Type::Int);
                self.tell("slip.show", number, vec![]);
                return Some((vec![], Type::Nil));
            }
            if !of("Scrolled") {
                return None;
            }
        }
        let input = |at: usize| call.inputs.get(at)?.as_ref();
        let screen = Type::Fn([].into(), Type::Nil.into());
        match name {
            "show" => {
                let scroll_arg = input(0)?;
                let key_arg = input(1)?;
                let scroll_ty = Type::maybe(self.ty(&scroll_arg.ty));
                let scroll_slots = self.expr_as(scroll_arg, &scroll_ty);
                let mut from = self.call_language("scroll_number", &[], scroll_slots, &Type::Int);
                let key_ty = self.types.stored(&key_arg.ty);
                from.extend(self.expr_as(key_arg, &key_ty));
                let at_slots = match input(2) {
                    Some(at) => {
                        let at_ty = self.types.stored(&at.ty);
                        self.expr_as(at, &at_ty)
                    }
                    None => vec![self.int(0)],
                };
                from.extend(at_slots);
                from.push(self.bool(is_private(self.app, self.f.code.file, key_arg)));
                if let Some(inset) = input(3).filter(|it| !is_zero_num(it)) {
                    from.extend(self.expr_as(inset, &Type::Num));
                }
                self.tell("scroll.show", from, vec![]);
                Some((vec![], Type::Nil))
            }
            "go" | "open" => {
                self.dress();
                let screen_at = self.expr_as(input(0)?, &screen);
                let start = self.call_start(&screen);
                self.tell(format!("screen.{name}"), screen_at, vec![start]);
                if name == "open" && self.test {
                    // The test goes on when it's drawn. On a phone nobody would answer.
                    self.ask("screen.drawn".into(), vec![], &Type::Nil);
                }
                Some((vec![], Type::Nil))
            }
            "ask" => {
                let result = Type::maybe(self.ty(call.of.first()?));
                // A test can say what comes back. Then nobody has to press anything, and the screen doesn't open.
                if let ExprKind::Call(own) = &input(0)?.kind
                    && let Target::Decl(id) = own.to
                    && self.is_answered(id)
                    && let DeclKind::Screen(function) = &self.app.decls[id].kind
                {
                    let of: Rc<[Type]> = [].into();
                    let types = self.input_types(id, &function.inputs, &of);
                    let given = self.given(id, &function.inputs, &own.inputs, &types, &of);
                    let asked = self.function(Key::Asked(Asked::Decl(id, of)));
                    return Some((self.call_function(asked, given.concat(), &result), result));
                }
                let screen_at = self.expr_as(input(0)?, &screen);
                Some((self.ask_screen(screen_at, &result), result))
            }
            "toast" => {
                self.dress();
                let shown = self.screen_value(self.names["toast_opened"][0], call);
                let start = self.call_start(&screen);
                self.tell("screen.toast", vec![shown], vec![start]);
                Some((vec![], Type::Nil))
            }
            "still_drawn" => {
                self.dress();
                let body = self.names["still_page"][0];
                let show = self.expr_as(input(0)?, &screen);
                let shown = self.screen_of(body, &[].into(), show);
                let start = self.call_start(&screen);
                let mut from = vec![shown];
                from.extend(self.expr_as(input(1)?, &Type::Num));
                from.extend(self.expr_as(input(2)?, &Type::Num));
                from.extend(self.expr_as(input(3)?, &Type::Bool));
                self.tell("screen.still", from, vec![start]);
                let drawn = Type::Named(self.names["StillDrawn"][0], [].into());
                Some((self.ask("screen.drawn_still".into(), vec![], &drawn), drawn))
            }
            "capture_drawn" => {
                let mark = self.expr_as(input(0)?, &Type::Text);
                self.tell("screen.capture", mark, vec![]);
                let drawn = Type::Named(self.names["StillDrawn"][0], [].into());
                Some((self.ask("screen.captured".into(), vec![], &drawn), drawn))
            }
            "use" => {
                let theme = self.expr(input(0)?);
                self.tell("theme.use", theme, vec![]);
                Some((vec![], Type::Nil))
            }
            "display_use" => {
                let size = input(0)?;
                let size_ty = self.types.stored(&size.ty);
                let from = self.expr_as(size, &size_ty);
                self.tell("display.size", from, vec![]);
                Some((vec![], Type::Nil))
            }
            "resize" => {
                let width = self.expr_as(input(0)?, &Type::Int);
                self.ask("screen.resize".into(), width, &Type::Nil);
                Some((vec![], Type::Nil))
            }
            "press" | "press_long" | "write" => {
                let mut from = self.expr_as(input(0)?, &Type::Text);
                from.extend(match input(1) {
                    Some(by) => self.expr_as(by, &Type::Text),
                    None => vec![self.text_of("")],
                });
                let good = self.ask(format!("screen.{name}"), from, &Type::Bool);
                let (yes, no) = (self.block(), self.block());
                let test = good[0];
                self.end(End::If { test, yes, no });
                self.begin(no);
                self.stop(match name {
                    "press" => "Nothing on the screen that can be pressed shows this text",
                    "press_long" => {
                        "Nothing on the screen that shows this text does something after a long press"
                    }
                    _ => "There is no such field on the screen to write into",
                });
                self.begin(yes);
                Some((vec![], Type::Nil))
            }
            "press_back" => {
                self.ask("screen.press_back".into(), vec![], &Type::Nil);
                Some((vec![], Type::Nil))
            }
            "visible" => {
                let what = self.expr_as(input(0)?, &Type::Text);
                Some((
                    self.ask("screen.visible".into(), what, &Type::Bool),
                    Type::Bool,
                ))
            }
            _ => {
                let what = self.expr_as(input(0)?, &Type::Text);
                Some((
                    self.ask("screen.shows".into(), what, &Type::Bool),
                    Type::Bool,
                ))
            }
        }
    }

    /// Opens a screen that is a value, and waits for its answer.
    pub(super) fn ask_screen(&mut self, screen: Vec<Slot>, result: &Type) -> Vec<Slot> {
        self.dress();
        let start = self.call_start(&Type::Fn([].into(), Type::Nil.into()));
        self.tell("screen.ask", screen, vec![start]);
        self.answer_of_screen(result)
    }

    /// Waits until the screen that was just asked closes. The answer is a record with the slots of a `T?`, because the engine keeps it for
    /// a moment and gives it on as it is. Without an answer, it's the record that reads as `nil`.
    fn answer_of_screen(&mut self, ty: &Type) -> Vec<Slot> {
        let types = self.slots(ty);
        let record = self.types.tuple(&types);
        let raw = self.raw(Raw::Record(record));
        let at = self.effect("screen.answer".into(), false, &[], vec![raw]);
        let answer = self.fresh(What::Ask(at), raw, vec![]);
        let all: Vec<u16> = (0..types.len() as u16).collect();
        self.fields(answer, &all, &types)
    }

    pub(super) fn back(&mut self, call: &'t Call) {
        let mut from = vec![];
        if let Some(Some(answer)) = call.inputs.first() {
            let owner = &self.app.decls[self.f.code.owner].kind;
            let DeclKind::Screen(function) = owner else {
                unreachable!("only a screen answers");
            };
            let ty = Type::maybe(self.ty(&function.result));
            let slots = self.expr_as(answer, &ty);
            from.push(self.pack(slots));
        }
        self.tell("screen.back", from, vec![]);
    }

    // State.

    /// The kind of scope of the view that this belongs to.
    pub(super) fn own_kind(&mut self) -> Id {
        self.types.view(self.f.code.owner, &self.f.code.of)
    }

    /// Which state a local is, when it's one of a view.
    pub(super) fn local_state(&mut self, local: LocalId) -> Option<Hidden> {
        let state = self.f.code.locals.get(local)?.kind == LocalKind::State;
        let state = state && self.saved_state(local).is_none();
        state.then(|| Hidden::View(self.own_kind(), local, Keeps::Value))
    }

    /// Where this view (for its concrete types) keeps its `saved` values.
    fn view_in_views(&self) -> Option<&'t InView> {
        self.app
            .in_views
            .get(&(self.f.code.owner, self.f.code.of.clone()))
    }

    /// The declaration behind a `saved` of a view.
    fn saved_state(&self, local: LocalId) -> Option<Id> {
        if self.f.code.locals.get(local)?.kind != LocalKind::State {
            return None;
        }
        let place = self.view_in_views()?;
        place.states.get(&local).copied()
    }

    /// The record that holds a `saved` of a view, and where its value is in there.
    pub(super) fn saved_record(&mut self, local: LocalId) -> Option<(Slot, Vec<u16>)> {
        let state = self.saved_state(local)?;
        let place = self.view_in_views()?.place;
        let around = self.f.code.scope.map(|(_, slot)| slot);
        let own = Hidden::View(self.own_kind(), 0, Keeps::Place(place));
        let scope = self.state_in(&own, around)[1];
        let kept = self.state_in(&Hidden::Own(state), Some(scope));
        let ty = self.kept_record(state);
        let (there, missing) = (self.block(), self.block());
        let record = self.is_there(&kept, &Type::Maybe(ty.clone().into()), there, missing);
        self.begin(missing);
        // The view gives it its first value before anything else can name it.
        self.stop("The view of this `saved` was never drawn");
        self.begin(there);
        let Type::Named(id, of) = &ty else {
            unreachable!("it's a record");
        };
        Some((record[0], self.types.row(*id, of).fields[0].1.clone()))
    }

    /// The type of the record around a `saved` of a view.
    fn kept_record(&mut self, state: Id) -> Type {
        let DeclKind::State { value, .. } = &self.app.decls[state].kind else {
            unreachable!("it was made as one");
        };
        match self.types.stored(&value.ty) {
            Type::Maybe(of) => (*of).clone(),
            _ => unreachable!("it can be missing"),
        }
    }

    /// `saved filter = Filter.All`, which has its first value until the phone or an event gives it another one. That it begins isn't
    /// written to the phone, so a later release can begin with something else. With `for`, it starts again when that value changes.
    fn view_saved(&mut self, local: LocalId, value: &'t Expr, restart: Option<&'t Expr>) {
        let state = self.saved_state(local).expect("the checker made one");
        let app = self.app;
        let view = self.view_in_views().expect("the checker made one");
        let kind = self.types.scope(view.place);
        let DeclKind::Scope { inputs, within } = &app.decls[view.place].kind else {
            unreachable!("it was made as one");
        };
        let mut from: Vec<Slot> = (within.iter())
            .map(|&outer| self.scope_slot(outer, None))
            .collect();
        let own = drawn(app, self.f.code.owner).expect("only a view has one");
        for (part, input) in view.keys.iter().zip(inputs.iter()) {
            let mut slots = self.f.code.slots[&part.input].clone();
            let ty = self.ty(&own.inputs[part.input].ty);
            if let (Some(field), Type::Named(id, of)) = (part.field, self.types.core(&ty).clone()) {
                let row = self.types.row(id, &of);
                let ty = self.ty(&part.ty);
                let types = self.slots(&ty);
                slots = self.fields(slots[0], &row.fields[field].1.clone(), &types);
            }
            from.push(self.scope_key(&slots, input));
        }
        let ty = self.raw(Raw::Scope(kind));
        let scope = self.fresh(What::Place(kind), ty, from);
        let around = self.f.code.scope.map(|(_, slot)| slot);
        let yes = self.bool(true);
        let place = Hidden::View(self.own_kind(), 0, Keeps::Place(view.place));
        self.write_state(&place, around, vec![yes, scope]);

        let state = Hidden::Own(state);
        let kept = self.state_in(&state, Some(scope));
        let Hidden::Own(id) = state else {
            unreachable!("it was just made");
        };
        let record = self.kept_record(id);
        let maybe = Type::Maybe(record.clone().into());
        let Some(restart) = restart else {
            let (done, begin) = (self.block(), self.block());
            self.is_there(&kept, &maybe, done, begin);
            self.begin(begin);
            let ty = self.ty(&self.f.code.locals[local].ty);
            let slots = self.expr_as(value, &ty);
            let Type::Named(id, of) = &record else {
                unreachable!("it's a record");
            };
            let row = self.types.row(*id, of);
            self.report_type();
            let raw = self.raw(Raw::Record(row.record));
            let new = self.fresh(What::New(row.fields[0].1.clone()), raw, slots);
            let new = self.adapt(vec![new], &record, &maybe);
            self.write_state(&state, Some(scope), new);
            self.jump(done);
            self.begin(done);
            return;
        };

        // `saved x = first for y`: kept in `InViewFor<T, K> { value: T, last: InView<K>? }`.
        let (for_ty_raw, key_field) = view.restart[&local].clone();
        let for_ty = self.types.stored(&for_ty_raw);
        let new_key = match key_field {
            Some(field) => {
                let raw_ty = self.ty(&restart.ty);
                let slots = self.expr(restart);
                let Type::Named(rec_id, rec_of) = self.types.core(&raw_ty).clone() else {
                    unreachable!("checked as a record with a key");
                };
                let row = self.types.row(rec_id, &rec_of);
                let types = self.slots(&for_ty);
                self.fields(slots[0], &row.fields[field].1.clone(), &types)
            }
            None => self.expr_as(restart, &for_ty),
        };
        let Type::Named(rec_id, rec_of) = &record else {
            unreachable!("it's `InViewFor`");
        };
        let rec_row = self.types.row(*rec_id, rec_of);
        let value_fields = rec_row.fields[0].1.clone();
        let last_fields = rec_row.fields[1].1.clone();
        let rec_record = rec_row.record;
        let in_view_id = self.names["InView"][0];
        let in_view_k = Type::named(in_view_id, std::slice::from_ref(&for_ty));
        let last_maybe = Type::Maybe(in_view_k.clone().into());
        let kv_row = self.types.row(in_view_id, &[for_ty.clone()].into());
        let kv_fields = kv_row.fields[0].1.clone();
        let kv_record = kv_row.record;
        self.report_type();

        let (has_rec, begin, done) = (self.block(), self.block(), self.block());
        let rec = self.is_there(&kept, &maybe, has_rec, begin);

        self.begin(has_rec);
        let last_types = self.slots(&last_maybe);
        let last_opt = self.fields(rec[0], &last_fields, &last_types);
        let (has_last, adopt) = (self.block(), self.block());
        let last_rec = self.is_there(&last_opt, &last_maybe, has_last, adopt);

        // An older release had `InView` without `for`, so `last` defaulted to `nil`: keep `value` and note `new_key`.
        self.begin(adopt);
        let ty = self.ty(&self.f.code.locals[local].ty);
        let old_types = self.slots(&ty);
        let old_val = self.fields(rec[0], &value_fields, &old_types);
        let kv_raw = self.raw(Raw::Record(kv_record));
        let kv = self.fresh(What::New(kv_fields.clone()), kv_raw, new_key.clone());
        let kv_opt = self.adapt(vec![kv], &in_view_k, &last_maybe);
        let mut adopt_fields = value_fields.clone();
        adopt_fields.extend(&last_fields);
        let mut adopt_slots = old_val;
        adopt_slots.extend(kv_opt);
        let rec_raw = self.raw(Raw::Record(rec_record));
        let adopted = self.fresh(What::New(adopt_fields), rec_raw, adopt_slots);
        let adopted = self.adapt(vec![adopted], &record, &maybe);
        self.write_state(&state, Some(scope), adopted);
        self.jump(done);

        self.begin(has_last);
        let key_types = self.slots(&for_ty);
        let old_key = self.fields(last_rec[0], &kv_fields, &key_types);
        let same = self.same(&new_key, &for_ty, &old_key, &for_ty);
        self.end(End::If {
            test: same,
            yes: done,
            no: begin,
        });

        self.begin(begin);
        let ty = self.ty(&self.f.code.locals[local].ty);
        let slots = self.expr_as(value, &ty);
        let kv_raw = self.raw(Raw::Record(kv_record));
        let kv = self.fresh(What::New(kv_fields), kv_raw, new_key);
        let kv_opt = self.adapt(vec![kv], &in_view_k, &last_maybe);
        let mut all_fields = value_fields;
        all_fields.extend(&last_fields);
        let mut all_slots = slots;
        all_slots.extend(kv_opt);
        let rec_raw = self.raw(Raw::Record(rec_record));
        let new = self.fresh(What::New(all_fields), rec_raw, all_slots);
        let new = self.adapt(vec![new], &record, &maybe);
        self.write_state(&state, Some(scope), new);
        self.jump(done);
        self.begin(done);
    }

    /// The type of what a view keeps, and what it's called.
    pub(super) fn kept_type(&self, id: Id, local: LocalId, keeps: &Keeps) -> (Type, String) {
        let (decl, of) = self.types.declared(id);
        let body = drawn(self.app, decl).and_then(|it| it.body.as_ref());
        let Some(body) = body else {
            unreachable!("only a view that was read has state");
        };
        let own = &body.locals[local];
        // Two in different blocks can have the same name.
        let same = body.locals[..local].iter();
        let same = same.filter(|it| it.kind == LocalKind::State && it.name == own.name);
        let mut name = format!("{}.{}", self.types.path(id), own.name);
        match same.count() {
            0 => {}
            before => name += &format!(" {}", before + 1),
        }
        match keeps {
            Keeps::Value => (own.ty.fill(decl, of), name),
            Keeps::Begun => (Type::Bool, name + " begun"),
            Keeps::Last(ty) => (ty.clone(), name + " last"),
            // The engine looks for this one.
            Keeps::Place(place) => {
                let name = self.types.path(id) + drip_code::views::PLACE;
                (Type::Maybe(Type::named(*place, &[]).into()), name)
            }
        }
    }

    /// `state open = false`, which begins here, and again when what is after `for` changes.
    pub(super) fn view_state(
        &mut self,
        local: LocalId,
        saved: bool,
        value: &'t Expr,
        restart: Option<&'t Expr>,
        span: Span,
    ) {
        if !self.f.view || !self.f.loops.is_empty() {
            return self.own_mistake(span, "state in a row or a loop");
        }
        if saved {
            return self.view_saved(local, value, restart);
        }
        let scope = self.f.code.scope.map(|(_, slot)| slot);
        let own = self.own_kind();
        let of = |keeps| Hidden::View(own, local, keeps);
        let (begin, done) = (self.block(), self.block());
        let begun = self.state_in(&of(Keeps::Begun), scope)[0];
        let mut last = None;
        match restart {
            None => self.end(End::If {
                test: begun,
                yes: done,
                no: begin,
            }),
            Some(restart) => {
                let ty = self.ty(&restart.ty);
                let new = self.expr(restart);
                let state = of(Keeps::Last(ty.clone()));
                let look = self.block();
                self.end(End::If {
                    test: begun,
                    yes: look,
                    no: begin,
                });
                self.begin(look);
                let old = self.state_in(&state, scope);
                let test = self.same(&new, &ty, &old, &ty);
                self.end(End::If {
                    test,
                    yes: done,
                    no: begin,
                });
                last = Some((state, new));
            }
        }
        self.begin(begin);
        let ty = self.ty(&self.f.code.locals[local].ty);
        let slots = self.expr_as(value, &ty);
        self.write_state(&of(Keeps::Value), scope, slots);
        if let Some((state, new)) = last {
            self.write_state(&state, scope, new);
        }
        let yes = self.bool(true);
        self.write_state(&of(Keeps::Begun), scope, vec![yes]);
        self.jump(done);
        self.begin(done);
    }
}

/// The numbers of the slots of a field.
fn look_slots(field: u16, slots: Vec<Slot>) -> impl Iterator<Item = (u16, Say)> {
    (told::slot(field, 0)..).zip(slots.into_iter().map(Say::Slot))
}

/// A function with the same inputs that gives nothing.
fn told_only(ty: &Type) -> Type {
    match ty {
        Type::Fn(inputs, _) => Type::Fn(inputs.clone(), Type::Nil.into()),
        _ => unreachable!("only a function is called"),
    }
}

fn is_zero_num(expr: &Expr) -> bool {
    match &expr.kind {
        ExprKind::Int(0) => true,
        ExprKind::Num(n) => *n == 0.0,
        ExprKind::As(inner) => is_zero_num(inner),
        _ => false,
    }
}
