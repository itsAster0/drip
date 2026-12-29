//! The shape of each `saved`: its type as the source has it, with the names of fields and cases, and where each part is.

use super::*;
use drip_code::{Field, Is, Shape};

/// All shapes so far. A default is still the number of its function in the IR.
#[derive(Default)]
pub(crate) struct Shapes {
    pub all: Vec<Shape>,
    /// By type, whether it's the key of a map, and whether record field defaults are emitted.
    at: HashMap<(Type, bool, bool), u16>,
}

impl Shapes {
    /// This shape and all that it leads to, each once.
    pub fn reached(&self, root: u16) -> Vec<u16> {
        let (mut all, mut seen) = (vec![root], HashSet::from([root]));
        let mut at = 0;
        while let Some(&shape) = all.get(at) {
            at += 1;
            let mut shape = self.all[usize::from(shape)].clone();
            all.extend(
                inside(&mut shape.is)
                    .into_iter()
                    .filter(|of| seen.insert(**of))
                    .map(|of| *of),
            );
        }
        all
    }

    /// Other functions take the place of these.
    pub fn rename(&mut self, new: &HashMap<FuncId, FuncId>) {
        for default in self
            .all
            .iter_mut()
            .flat_map(|shape| defaults(&mut shape.is))
        {
            if let Some(&copy) = new.get(&(*default as FuncId)) {
                *default = copy as u32;
            }
        }
    }
}

/// The shapes that this one names.
pub(crate) fn inside(is: &mut Is) -> Vec<&mut u16> {
    match is {
        Is::Plain(_) => vec![],
        Is::List(of) | Is::Maybe(of) => vec![of],
        Is::Map(key, of) => vec![key, of],
        Is::Record { fields, .. } => fields.iter_mut().map(|field| &mut field.shape).collect(),
        Is::Enum { cases, .. } => {
            let values = cases.iter_mut().flat_map(|case| &mut case.values);
            values.map(|part| &mut part.shape).collect()
        }
    }
}

/// The functions for the fields of this one.
pub(crate) fn defaults(is: &mut Is) -> Vec<&mut u32> {
    match is {
        Is::Record { fields, .. } => {
            let all = fields.iter_mut();
            all.filter_map(|field| field.default.as_mut()).collect()
        }
        _ => vec![],
    }
}

/// Shapes that are only numbers so far: the type of each, whether it's a map key, and whether defaults are emitted.
type Left = Vec<(u16, Type, bool, bool)>;

impl<'t> Lower<'t> {
    /// Gives a `saved` its shape, and those that it had in older releases.
    pub(super) fn keep(&mut self, state: usize, ty: &Type) {
        let (root, defaults) = self.shape_of(ty);
        let state = &mut self.tables.states[state];
        (state.saved, state.defaults) = (Some(root), defaults);
    }

    /// The types that this `saved` had under older names. The state of a source holds more than what was fetched.
    pub(super) fn keep_older(&mut self, state: usize, saved: Id, source: bool) {
        let app = self.app;
        for (at, old) in app.decls[saved].was.iter().enumerate() {
            let Some(turn) = old.turn else { continue };
            let DeclKind::Fn(function) = &app.decls[turn].kind else {
                unreachable!("a turn is a function");
            };
            let (from, to) = (&function.inputs[0].ty, &function.result);
            let in_state = |c: &Self, ty: &Type| if source { c.in_source(ty) } else { ty.clone() };
            let (was, now) = (in_state(self, from), in_state(self, to));
            let key = if was == *from && now == *to {
                Key::Decl(turn, [].into())
            } else {
                Key::Turn(turn)
            };
            let func = self.function(key);
            let (shape, defaults) = self.shape_of(&was);
            let state = &mut self.tables.states[state];
            state.was[at].turn = Some((shape, func));
            state.defaults.extend(defaults);
            state.defaults.sort_unstable();
            state.defaults.dedup();
        }
    }

    /// The function of a turn takes and gives what was fetched. The state of a source also says that nothing was.
    pub(super) fn turn_there(&mut self, id: FuncId, turn: Id) {
        let DeclKind::Fn(function) = &self.app.decls[turn].kind else {
            unreachable!("a turn is a function");
        };
        self.start_own(id);
        let (from, to) = (self.ty(&function.inputs[0].ty), self.ty(&function.result));
        let (was, now) = (self.in_source(&from), self.in_source(&to));
        self.gives(&now);
        let given = self.input(&was);
        let call = self.function(Key::Decl(turn, [].into()));
        let (there, missing) = (self.block(), self.block());
        let old = if was == from {
            self.jump(there);
            given
        } else {
            let value = self.is_there(&given, &was, there, missing);
            self.inside(given, &was, &from, value)
        };
        self.begin(there);
        let new = self.call_function(call, old, &to);
        let new = self.adapt(new, &to, &now);
        self.give(new);
        self.begin(missing);
        let nothing = self.zeros(&now);
        self.give(nothing);
    }

    /// The shape of an exported parameter, result or error type, without record field defaults.
    pub(super) fn shape_for_export(&mut self, ty: &Type) -> u16 {
        self.shape_of_with(ty, false).0
    }

    /// The shape of a type, and the functions for its fields.
    fn shape_of(&mut self, ty: &Type) -> (u16, Vec<FuncId>) {
        self.shape_of_with(ty, true)
    }

    fn shape_of_with(&mut self, ty: &Type, with_defaults: bool) -> (u16, Vec<FuncId>) {
        // Types can lead to each other in a long chain, so this isn't done by calling itself.
        let mut left = vec![];
        let root = self.shape(ty, false, with_defaults, &mut left);
        while let Some((at, ty, key, emit_defaults)) = left.pop() {
            if too_many_parts(&ty) {
                self.types.cannot =
                    Some("A type in here needs itself for a new type each time".into());
                break;
            }
            let is = self.what_it_is(&ty, key, emit_defaults, &mut left);
            self.tables.shapes.all[usize::from(at)].is = is;
        }
        self.report_type();
        let mut all = vec![];
        if with_defaults {
            for shape in self.tables.shapes.reached(root) {
                let is = &mut self.tables.shapes.all[usize::from(shape)].is;
                all.extend(defaults(is).into_iter().map(|func| *func as FuncId));
            }
        }
        (root, all)
    }

    /// The number of a shape. A new one goes into `left` with its type, to say what it is.
    fn shape(&mut self, ty: &Type, key: bool, emit_defaults: bool, left: &mut Left) -> u16 {
        let ty = plain(ty);
        if let Some(&at) = self.tables.shapes.at.get(&(ty.clone(), key, emit_defaults)) {
            return at;
        }
        let stored = self.types.stored(&ty);
        let mut slots = self.slots(&stored).to_vec();
        if key {
            // Of an `enum` with a text for each case, a map only keeps which case it is.
            slots.truncate(1);
        }
        let Ok(at) = u16::try_from(self.tables.shapes.all.len()) else {
            self.types.cannot = Some("The app has too many types".into());
            return 0;
        };
        let is = Is::Plain(String::new());
        self.tables.shapes.all.push(Shape { slots, is });
        self.tables
            .shapes
            .at
            .insert((ty.clone(), key, emit_defaults), at);
        left.push((at, ty, key, emit_defaults));
        at
    }

    fn what_it_is(&mut self, ty: &Type, key: bool, emit_defaults: bool, left: &mut Left) -> Is {
        let name = match ty {
            Type::Named(id, _) => self.types.path(*id),
            _ => self.types.means(ty, &mut vec![]),
        };
        let app = self.app;
        match &self.types.core(ty).clone() {
            Type::List(of) => Is::List(self.shape(of, false, emit_defaults, left)),
            Type::Map(key, of) => Is::Map(
                self.shape(key, true, emit_defaults, left),
                self.shape(of, false, emit_defaults, left),
            ),
            Type::Maybe(of) => Is::Maybe(self.shape(of, false, emit_defaults, left)),
            Type::Named(id, of) => match &app.decls[*id].kind {
                DeclKind::Record { fields, .. } => {
                    let own: Rc<[Type]> = of.iter().map(|ty| self.types.stored(ty)).collect();
                    let fields = fields.iter().enumerate().map(|(at, field)| Field {
                        name: field.name.clone(),
                        shape: self.shape(&field.ty.fill(*id, of), false, emit_defaults, left),
                        default: (emit_defaults && field.has_default)
                            .then(|| self.function(Key::Default(*id, own.clone(), at)) as u32),
                    });
                    let fields = fields.collect();
                    let name = self.types.path(*id);
                    Is::Record { name, fields }
                }
                DeclKind::Enum { cases, .. } => {
                    let own = of.iter().map(|ty| self.types.stored(ty)).collect();
                    let places = self.types.cases(*id, &own);
                    let cases = cases.iter().zip(&places.values).map(|(case, places)| {
                        let values = case.values.iter().zip(places);
                        let values = values.map(|((_, ty), (_, slots))| drip_code::Part {
                            shape: self.shape(&ty.fill(*id, of), false, emit_defaults, left),
                            // With more slots than this the module is refused.
                            slots: slots.iter().map(|&slot| slot as u8).collect(),
                        });
                        drip_code::Case {
                            name: case.name.clone(),
                            values: values.collect(),
                        }
                    });
                    Is::Enum {
                        cases: cases.collect(),
                        error: !key && self.types.can_fail(*id),
                        name: self.types.path(*id),
                    }
                }
                _ => Is::Plain(name),
            },
            _ => Is::Plain(name),
        }
    }

    /// Gives the default of a field.
    pub(super) fn field_default(&mut self, id: FuncId, decl: Id, of: Rc<[Type]>, at: usize) {
        let app = self.app;
        let DeclKind::Record { fields, .. } = &app.decls[decl].kind else {
            unreachable!("only a record has fields");
        };
        let field = &fields[at];
        let code = Code {
            file: app.decls[decl].file,
            owner: decl,
            of: of.clone(),
            locals: &[],
            slots: HashMap::new(),
            sources: HashMap::new(),
            scope: None,
        };
        self.start(id, code, field.span);
        let ty = self.ty(&field.ty);
        self.gives(&ty);
        let slots = match field.default.get() {
            Some(body) => self.default(body, decl, &of, &ty),
            None => self.zeros(&ty),
        };
        self.give(slots);
    }
}

/// The type without `private`, which changes nothing about how a value is kept.
fn plain(ty: &Type) -> Type {
    let all = |types: &Rc<[Type]>| types.iter().map(plain).collect();
    match ty {
        Type::Private(of) => plain(of),
        Type::List(of) => Type::List(plain(of).into()),
        Type::Map(key, of) => Type::Map(plain(key).into(), plain(of).into()),
        Type::Maybe(of) => Type::maybe(plain(of)),
        Type::Named(id, of) => Type::Named(*id, all(of)),
        ty => ty.clone(),
    }
}
