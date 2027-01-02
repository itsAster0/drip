//! What a view or a behaviour does besides drawing: `look { }`, `on` and `drag`. Each is told like a part, so it's there as long as the
//! place where it's written is. `docs/views.md` says what the engine does with them.

use super::*;
use drip_code::told::{
    SITE, drag, on_change, on_drag, on_every, on_first, on_open, on_past, on_sent, on_turned,
    slip as slip_told, track, wears, when as when_bit,
};
use drip_code::views::number_of;

/// What an `on drag.end` and the like hear, in the order in which the engine counts them.
const DRAGS: [&str; 4] = ["began", "moved", "end", "rested"];

impl<'t> Lower<'t> {
    /// A number that this line has in every version, as the site of a part.
    pub(super) fn own_site(&mut self, what: &str) -> Slot {
        self.f.told += 1;
        let path = self.types.path(self.f.code.owner);
        let name = format!("{path} {what} {}", self.f.told);
        self.int(number_of(&name) & 0x7fff_ffff)
    }

    /// The `look { }` of a behaviour, for the part around it.
    pub(super) fn wears(&mut self, entries: &'t [Entry], when: i64) {
        for entry in entries {
            match entry {
                Entry::Value(field, value) => {
                    let (site, when) = (self.own_site("look"), self.int(when));
                    let mut inputs = vec![(SITE, Say::Slot(site)), (wears::WHEN, Say::Slot(when))];
                    inputs.extend(self.look_value(*field, value));
                    self.tell_at("draw.wears", inputs, vec![]);
                }
                Entry::When(name, entries) => {
                    let bit = when_bit(name).expect("the checker knows the same names");
                    self.wears(entries, when | 1 << bit);
                }
            }
        }
    }

    /// Whether something in a view is an `on change`, which has to know the value from the last time.
    pub(super) fn has_change(&self, body: &'t Block) -> bool {
        let mut found = false;
        each_expr(Part::Block(body), &mut |value| {
            found |= self.changing(value).is_some();
        });
        found
    }

    /// The call of `drag` that this value is.
    pub(super) fn drag_call(&self, value: &'t Expr) -> Option<&'t Call> {
        let ExprKind::Call(call) = &value.kind else {
            return None;
        };
        let is = matches!(call.to, Target::Decl(id) if self.is_language(id, "drag"));
        is.then_some(call)
    }

    /// `let drag = drag(.Across)`. Only the renderer knows where the finger is, so there is no value while drawing.
    pub(super) fn drag(&mut self, local: LocalId, call: &'t Call, span: Span) {
        if !self.f.view {
            return self.cannot(
                span,
                "A `drag` in a row can't run yet",
                "put it into a view or a behaviour of its own",
            );
        }
        let number = self.drag_number(local);
        let site = self.own_site("drag");
        let number = self.int(number);
        let mut inputs = vec![(SITE, vec![site]), (drag::NUMBER, vec![number])];
        if let Some(Some(way)) = call.inputs.first() {
            inputs.push((drag::WAY, self.expr(way)));
        }
        if let Some(Some(rest)) = call.inputs.get(1) {
            if let ExprKind::List(items) = &rest.kind
                && items
                    .iter()
                    .all(|it| matches!(it.kind, ExprKind::Case { case: 0, .. }))
            {
                let nums = Type::List(Type::Num.into());
                let types = self.slots(&nums);
                let list = self.fresh(What::Do(Op::NewL), types[0], vec![]);
                for item in items {
                    let ExprKind::Case { values, .. } = &item.kind else {
                        unreachable!()
                    };
                    let slots = self.expr_as(&values[0], &Type::Num);
                    let value = self.one_slot(slots);
                    self.step(What::Change(Op::Push), Some(list), vec![list, value]);
                }
                inputs.push((drag::REST, vec![list]));
            } else {
                let rest_ty = Type::List(Type::Named(self.names["Rest"][0], [].into()).into());
                let raw = self.expr_as(rest, &rest_ty);
                let encoded =
                    self.call_language("drag_rests", &[], raw, &Type::List(Type::Num.into()));
                inputs.push((drag::STOPS, encoded));
            }
            if let Some(Some(place)) = call.inputs.get(2) {
                let place = self.expr_as(place, &Type::maybe(Type::Num));
                inputs.push((drag::PLACED, place));
            }
            if let Some(Some(tick)) = call.inputs.get(3) {
                inputs.push((drag::TICK, self.expr_as(tick, &Type::Bool)));
            }
            if let Some(Some(settle)) = call.inputs.get(4) {
                inputs.push((drag::SETTLE, self.expr(settle)));
            }
        }
        let inputs = inputs.into_iter();
        let inputs = inputs.flat_map(|(at, all)| (at..).zip(all.into_iter().map(Say::Slot)));
        self.tell_at("draw.drag", inputs.collect(), vec![]);
    }

    /// `slip(74)`. Its value only has the number that the engine finds it by, because where it is only the renderer knows.
    pub(super) fn slip(&mut self, call: &'t Call, span: Span) -> (Vec<Slot>, Type) {
        let ty = Type::Named(self.names["Slip"][0], [].into());
        if !self.f.view {
            self.cannot(
                span,
                "A `slip` can't run here",
                "put `let away = slip(..)` into the screen or the view around the pages and the bar",
            );
            return (self.zeros(&ty), ty);
        }
        let path = self.types.path(self.f.code.owner);
        let number = number_of(&format!("{path} slip {span:?}")) & 0x7fff_ffff | 1;
        let mut inputs = vec![
            (SITE, Say::Slot(self.own_site("slip"))),
            (slip_told::NUMBER, Say::Slot(self.int(number))),
        ];
        let add = |at: u16, slots: Vec<Slot>, inputs: &mut Vec<(u16, Say)>| {
            for (at, slot) in (at..).zip(slots) {
                inputs.push((at, Say::Slot(slot)));
            }
        };
        if let Some(Some(height)) = call.inputs.first() {
            add(
                slip_told::HEIGHT,
                self.expr_as(height, &Type::Num),
                &mut inputs,
            );
        }
        if let Some(Some(first)) = call.inputs.get(1) {
            add(
                slip_told::FIRST,
                self.expr_as(first, &Type::Bool),
                &mut inputs,
            );
        }
        if let Some(Some(stay)) = call.inputs.get(2) {
            add(
                slip_told::STAY,
                self.expr_as(stay, &Type::Bool),
                &mut inputs,
            );
        }
        self.tell_at("draw.slip", inputs, vec![]);
        let number = vec![self.int(number)];
        (self.call_language("slip_as", &[], number, &ty), ty)
    }

    /// What the engine finds a drag by. It's the same for a behaviour on several parts, and what follows it takes the closest one.
    fn drag_number(&self, local: LocalId) -> i64 {
        let path = self.types.path(self.f.code.owner);
        number_of(&format!("{path} drag {local}")) & 0x7fff_ffff | 1
    }

    fn drag_local(&self, value: &'t Expr) -> Option<LocalId> {
        let ExprKind::Local(local) = value.kind else {
            return None;
        };
        matches!(&value.ty, Type::Named(id, _) if self.is_language(*id, "Drag")).then_some(local)
    }

    /// `drag.follow(points)`. It goes the way of its drag.
    pub(super) fn follows_drag(
        &mut self,
        id: Id,
        call: &'t Call,
        span: Span,
    ) -> Option<(Vec<Slot>, Type)> {
        if !self.is_language(id, "follow") {
            return None;
        }
        let [Some(drag), Some(points)] = &call.inputs[..] else {
            return None;
        };
        if !matches!(&drag.ty, Type::Named(id, _) if self.is_language(*id, "Drag")) {
            return None;
        }
        let ty = Type::Named(self.names["Moving"][0], [].into());
        let Some(local) = self.drag_local(drag) else {
            self.cannot(span, "This drag can't run yet", "name it with `let`");
            return Some((self.zeros(&ty), ty));
        };
        let number = self.drag_number(local);
        let points_ty = self.ty(&points.ty);
        let mut from = vec![self.int(number), self.int(track::FINGER)];
        from.extend(self.expr_as(points, &points_ty));
        Some((self.call_language("finger", &[], from, &ty), ty))
    }

    /// `Sensors.roll.follow(points)`. The engine hears the event for the renderer while something in sight follows it.
    pub(super) fn follows_event(
        &mut self,
        effect: Id,
        at: usize,
        call: &'t Call,
        span: Span,
    ) -> (Vec<Slot>, Type) {
        // Without anybody who sends it, it stays at 0.
        if self.has(effect, Some(at)) {
            let place = Place {
                span,
                ..self.f.place
            };
            self.followed.push(((effect, at), place, self.f.id));
        }
        let ty = Type::Named(self.names["Moving"][0], [].into());
        let name = self.effect_name(effect, at);
        let number = self.moves.iter().position(|it| *it == name);
        let number = number.unwrap_or_else(|| {
            self.moves.push(name);
            self.moves.len() - 1
        });
        let mut from = vec![self.int(number as i64)];
        for points in call.inputs.iter().flatten() {
            let points_ty = self.ty(&points.ty);
            from.extend(self.expr_as(points, &points_ty));
        }
        (self.call_language("along_event", &[], from, &ty), ty)
    }

    /// `drag.x` alone in a look, which the renderer moves without a script.
    pub(super) fn with_finger(&mut self, value: &'t Expr, want: &Type) -> Option<Vec<Slot>> {
        let (local, field) = self.finger_of(value)?;
        if !matches!(want, Type::Named(id, _) if self.is_language(*id, "Moving")) {
            return None;
        }
        let number = self.drag_number(local);
        let none = Type::Map(Type::Int.into(), Type::Num.into());
        let way = [track::FINGER_ACROSS, track::FINGER_DOWN][field];
        let mut from = vec![self.int(number), self.int(way)];
        from.extend(self.zeros(&none));
        Some(self.call_language("finger", &[], from, want))
    }

    /// The drag and which of its two numbers, for a `drag.x` alone.
    pub(super) fn finger_of(&mut self, value: &'t Expr) -> Option<(LocalId, usize)> {
        // The checker has made a `Moving.Is` of the number.
        let ExprKind::Case { case: 0, values } = &value.kind else {
            return None;
        };
        let ExprKind::Field(of, field) = &values.first()?.kind else {
            return None;
        };
        let local = self.drag_local(of)?;
        (*field < 2).then_some((local, *field))
    }

    /// An `on` in a view or a behaviour. The engine gets its block as a function, and says when to call it.
    pub(super) fn view_on(
        &mut self,
        event: &'t Event,
        names: &'t [LocalId],
        body: &'t Block,
        span: Span,
    ) {
        let name = names.first().copied();
        let value = match event {
            Event::Open => {
                let site = self.own_site("open");
                return self.tell_on("on.open", site, vec![], vec![], &[], body, "");
            }
            Event::Back => {
                let site = self.own_site("back");
                return self.tell_on("on.back", site, vec![], vec![], &[], body, "");
            }
            Event::Effect(effect, at) => {
                if !self.has(*effect, Some(*at)) {
                    return;
                }
                let place = Place {
                    span,
                    ..self.f.place
                };
                self.heard.push(((*effect, *at), place, self.f.place));
                let whole = self.sent(*effect, *at).clone();
                let ty = self.ty(&whole);
                let site = self.own_site("sent");
                let called = self.effect_name(*effect, *at);
                let own = vec![(on_sent::EVENT, self.text_of(&called))];
                let (names, types): (&[_], Vec<_>) = if ty == Type::Nil {
                    (&[], vec![])
                } else {
                    (&[name], vec![ty])
                };
                let gives = Type::Fn([whole].into(), Type::Nil.into());
                let marks = self.types.input_marks(&gives);
                return self.tell_on("on.sent", site, own, types, names, body, &marks);
            }
            Event::Value(value) => value,
        };
        if let Some(time) = self.repeating(value) {
            let site = self.own_site("every");
            let own = vec![(on_every::TIME, self.expr(time)[0])];
            return self.tell_on("on.every", site, own, vec![], &[], body, "");
        }
        if let Some(of) = self.changing(value) {
            return self.on_change(value, of, body, span);
        }
        if let Some(scrolled) = self.event_input(value, "past", 0)
            && let Some(at) = self.event_input(value, "past", 1)
        {
            let scroll_ty = Type::maybe(self.ty(&scrolled.ty));
            let scroll_slots = self.expr_as(scrolled, &scroll_ty);
            let number = self.call_language("scroll_number", &[], scroll_slots, &Type::Int);
            let at_slots = self.expr_as(at, &Type::Num);
            let site = self.own_site("past");
            let own = vec![(on_past::NUMBER, number[0]), (on_past::AT, at_slots[0])];
            return self.tell_on("on.past", site, own, vec![Type::Bool], &[name], body, "");
        }
        if let Some(scrolled) = self.event_input(value, "turned", 0) {
            let scroll_ty = Type::maybe(self.ty(&scrolled.ty));
            let scroll_slots = self.expr_as(scrolled, &scroll_ty);
            let number = self.call_language("scroll_number", &[], scroll_slots, &Type::Int);
            let site = self.own_site("turned");
            let own = vec![(on_turned::NUMBER, number[0])];
            return self.tell_on("on.turned", site, own, vec![Type::Bool], &[name], body, "");
        }
        if let Some(scrolled) = self.event_input(value, "first", 0) {
            let scroll_ty = Type::maybe(self.ty(&scrolled.ty));
            let scroll_slots = self.expr_as(scrolled, &scroll_ty);
            let number = self.call_language("scroll_number", &[], scroll_slots, &Type::Int);
            let site = self.own_site("first");
            let own = vec![(on_first::NUMBER, number[0])];
            let key = Type::named(self.names["ScrollKey"][0], &[]);
            let gives = Type::maybe(key);
            return self.tell_on("on.first", site, own, vec![gives], &[name], body, "");
        }
        for (which, called) in DRAGS.iter().enumerate() {
            let Some(drag) = self.event_input(value, called, 0) else {
                continue;
            };
            let ExprKind::Local(local) = drag.kind else {
                return self.cannot(drag.span, "This drag can't run yet", "name it with `let`");
            };
            let ty = self.ty(&drag.ty);
            let site = self.own_site("drag");
            let number = self.drag_number(local);
            let own = vec![
                (on_drag::NUMBER, self.int(number)),
                (on_drag::WHICH, self.int(which as i64)),
            ];
            let names = [Some(local), name];
            return self.tell_on("on.drag", site, own, vec![ty, Type::Num], &names, body, "");
        }
        self.cannot(
            value.span,
            "This event in a view can't run yet",
            "write the `on` at the top of the file",
        );
    }

    /// Tells an `on` with its block, which takes values of these types. `marks` say what is private in them. All of these have the same
    /// numbers for what they have in common.
    #[allow(clippy::too_many_arguments)]
    fn tell_on(
        &mut self,
        name: &str,
        site: Slot,
        own: Vec<(u16, Slot)>,
        types: Vec<Type>,
        names: &[Option<LocalId>],
        body: &'t Block,
        marks: &str,
    ) {
        let ty = Type::Fn(types.into(), Type::Nil.into());
        let start = self.call_start(&ty);
        let mut inputs = vec![(SITE, Say::Slot(site)), (on_open::START, Say::Start(start))];
        if !marks.is_empty() {
            inputs.push((on_open::PRIVATE, Say::Slot(self.text_of(marks))));
        }
        let run = self.small(names.to_vec(), body, &ty);
        inputs.push((on_open::RUN, Say::Slot(run)));
        inputs.extend(own.into_iter().map(|(at, slot)| (at, Say::Slot(slot))));
        self.tell_at(name, inputs, vec![]);
    }

    /// Counts how often the value was another one while drawing. The engine runs the block when that number changes.
    fn on_change(&mut self, event: &'t Expr, of: &'t Expr, body: &'t Block, span: Span) {
        if !self.f.view || !self.f.loops.is_empty() {
            return self.cannot(
                span,
                "An `on change` in a row or a loop can't run yet",
                "put it into a view of its own",
            );
        }
        let site = self.own_site("change");
        let owner = self.own_kind();
        let at = self.f.told;
        let scope = self.f.code.scope.map(|(_, slot)| slot);
        let ty = self.ty(&of.ty);
        let new = self.expr(of);
        let last = Hidden::Watched(owner, at, Some(ty.clone()));
        let times = Hidden::Watched(owner, at, None);
        let (first, look, other, done) = (self.block(), self.block(), self.block(), self.block());
        let had = self.state_in(&times, scope);
        let zero = self.int(0);
        let test = self.act(Op::EqI, Raw::Bool, &[had[0], zero]);
        self.end(End::If {
            test,
            yes: first,
            no: look,
        });
        self.begin(look);
        let old = self.state_in(&last, scope);
        let test = self.same(&new, &ty, &old, &ty);
        self.end(End::If {
            test,
            yes: done,
            no: other,
        });
        self.begin(first);
        self.jump(other);
        self.begin(other);
        self.write_state(&last, scope, new);
        let one = self.int(1);
        let more = self.act(Op::AddI, Raw::Int, &[had[0], one]);
        self.write_state(&times, scope, vec![more]);
        self.jump(done);
        self.begin(done);
        let mut own = vec![(on_change::TIMES, self.state_in(&times, scope)[0])];
        if let Some(after) = self.event_input(event, "change", 1) {
            own.push((on_change::AFTER, self.expr(after)[0]));
        }
        self.tell_on("on.change", site, own, vec![], &[], body, "");
    }

    /// The type of what an `on change` in a view keeps, and what it's called.
    pub(super) fn watched(&self, id: Id, at: usize, last: Option<&Type>) -> (Type, String) {
        let name = format!("{} on change {at}", self.types.path(id));
        match last {
            Some(ty) => (ty.clone(), name + " last"),
            None => (Type::Int, name + " times"),
        }
    }
}
