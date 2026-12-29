//! What effects look like to native code: their functions, and how each value goes over the border. `drip native` writes types and
//! interfaces from it, as in docs/native.md.

use crate::core_tree::{self, Expr, ExprKind, Part, Piece, Target, each_expr, written};
use crate::error::{Error, Span};
use crate::lower::types::Types;
use crate::typed::*;
use drip_code::Type as Raw;
use std::collections::{HashMap, HashSet};

/// The types and effects that native code needs, those of the plugins first.
#[derive(Default)]
pub struct Native {
    pub types: Vec<Named>,
    pub effects: Vec<Effect>,
    pub views: Vec<View>,
}

/// The class of a native view, and what it's shown with.
pub struct View {
    pub file: usize,
    pub name: String,
    pub inputs: Vec<(String, Input)>,
    /// Other views are in it.
    pub holds: bool,
}

pub enum Input {
    Value(Ty),
    /// A function that the view may call, with what it takes.
    Does(Vec<Ty>),
}

pub struct Effect {
    pub id: Id,
    pub calls: Vec<Call>,
    /// What an `on Camera.code` waits for, and what comes with it.
    pub events: Vec<(String, Ty)>,
}

pub struct Call {
    pub name: String,
    pub inputs: Vec<(String, Ty)>,
    pub result: Ty,
    pub how: How,
    /// What it opens is there until the call is cancelled.
    pub opens: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum How {
    /// Nobody waits for it.
    Told,
    Waits,
    /// `T!`
    Fails,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Ty {
    Nil,
    /// Also a duration, a time and a date.
    Int,
    Num,
    Bool,
    Text,
    List(Box<Ty>),
    Map(Box<Ty>, Box<Ty>),
    Maybe(Box<Ty>),
    /// One of [`Native::types`].
    Named(usize),
    /// Why something went wrong.
    Error,
    /// A picture in a file.
    Image,
}

pub struct Named {
    pub decl: Id,
    pub is: Is,
}

pub enum Is {
    /// Only its number.
    Handle,
    /// The slots of its fields, one after the other, in one record.
    Record(Vec<(String, Ty)>),
    /// First which case it is, and then values, for which cases share slots.
    Enum {
        /// All of its slots are in one record.
        boxed: bool,
        /// What each slot holds while no value is there.
        slots: Vec<Zero>,
        cases: Vec<Case>,
    },
}

/// Its name, and its values with the slots that they are in.
pub type Case = (String, Vec<(String, Ty, Vec<u16>)>);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Zero {
    Int,
    Num,
    Bool,
    Text,
    List,
    Map,
    Nil,
}

struct Reads<'t> {
    app: &'t App,
    types: Types<'t>,
    error: Id,
    native: Native,
    known: HashMap<Id, usize>,
    /// Where something was used that native code can't get, and why not.
    wrong: Vec<Error>,
    at: (usize, Span),
}

/// The effects that native code does in this app, with the plugin's file.
pub fn answered(app: &App) -> Vec<(Id, usize)> {
    let mut all = done(app);
    all.retain(|(id, _)| app.doer(*id).is_some_and(|it| it.parts.is_empty()));
    all
}

/// The effects that somebody does in this app, in native code or in Drip, with the plugin's file.
pub fn done(app: &App) -> Vec<(Id, usize)> {
    let effects = app.decls.iter().enumerate();
    let effects = effects.filter(|(_, decl)| matches!(decl.kind, DeclKind::Effect { .. }));
    effects
        .filter_map(|(id, _)| Some((id, app.doer(id)?.file)))
        .collect()
}

/// A native view that a plugin shows with `phone("Map", ..)`.
pub struct Phone {
    /// The view that shows it.
    pub decl: Id,
    pub file: usize,
    pub span: Span,
    /// The name of its class.
    pub name: String,
    /// What it gets.
    pub inputs: Vec<(String, Type)>,
    /// Other views are in it.
    pub holds: bool,
}

/// All native views of the app, and those that can't be found.
pub fn phones(app: &App) -> (Vec<Phone>, Vec<Error>) {
    let (mut all, mut wrong) = (vec![], vec![]);
    for (id, decl) in app.decls.iter().enumerate() {
        let body = match &decl.kind {
            DeclKind::Fn(it)
            | DeclKind::View(it)
            | DeclKind::Screen(it)
            | DeclKind::Behavior(it) => &it.body,
            _ => &None,
        };
        if let Some(body) = body {
            each_expr(Part::Block(&body.core(app).block), &mut |value| {
                let (to, name, inputs, holds) = match &value.kind {
                    ExprKind::Call(call) => (
                        &call.to,
                        call.inputs.first(),
                        named_inputs(call),
                        content(call).is_some(),
                    ),
                    ExprKind::Fn(to) => (to, None, vec![], false),
                    _ => return,
                };
                if !matches!(to, Target::Decl(id) if is_phone(app, *id)) {
                    return;
                }
                let name = name.and_then(Option::as_ref);
                let name = name.and_then(written).filter(|it| is_class(it));
                let mut refuse = |message, fix| {
                    wrong.push(mistake(decl.file, value.span, message, fix));
                };
                match name {
                    _ if app.files[decl.file].from != From::Plugin => refuse(
                        "Only a plugin can show a native view",
                        "put it into a plugin, as a view that calls `phone`",
                    ),
                    None => refuse(
                        "The build can't see which native view this is",
                        "write the name of its class here, such as `\"Map\"`",
                    ),
                    Some(name) => all.push(Phone {
                        decl: id,
                        file: decl.file,
                        span: value.span,
                        name: name.into(),
                        inputs: inputs
                            .into_iter()
                            .map(|(name, value)| (name.into(), value.ty.clone()))
                            .collect(),
                        holds,
                    }),
                }
            });
        }
    }
    (all, wrong)
}

/// The block of a `phone` that holds other views.
pub(crate) fn content(call: &core_tree::Call) -> Option<&Expr> {
    call.inputs.get(1)?.as_ref()
}

/// What a call gives besides the inputs that are declared.
pub(crate) fn named_inputs(call: &core_tree::Call) -> Vec<(&str, &Expr)> {
    let from = call.inputs.len() - call.names.len();
    let values = call.inputs[from..].iter().flatten();
    call.names.iter().map(String::as_str).zip(values).collect()
}

pub(crate) fn is_phone(app: &App, id: Id) -> bool {
    let decl = &app.decls[id];
    decl.file == app.files.len() - 1 && decl.name == "phone"
}

fn is_class(name: &str) -> bool {
    name.starts_with(|c: char| c.is_ascii_uppercase())
        && name.chars().all(|c| c.is_ascii_alphanumeric())
}

/// Everything in this app that has to do with native code and can't work. `views_asked` is where a `has` asks for a view.
pub(crate) fn mistakes(app: &App, views_asked: &[(usize, Span, Id)]) -> Vec<Error> {
    let (views, mut all) = phones(app);
    for (file, span, id) in views_asked {
        if !views.iter().any(|it| it.decl == *id) {
            all.push(mistake(
                *file,
                *span,
                &format!(
                    "`{}` shows no native view itself, so there is nothing to ask for",
                    app.path(*id)
                ),
                "ask for the view that calls `phone`, or leave the `has` out",
            ));
        }
    }
    let says = app.decls.iter().filter_map(|decl| match &decl.kind {
        DeclKind::Answer {
            effect,
            with,
            parts,
        } if *with == decl.file && parts.is_empty() => Some(*effect),
        _ => None,
    });
    let mut effects: Vec<Id> = says.collect();
    effects.sort_unstable();
    effects.dedup();
    all.extend(native(app, &effects, &views).err().into_iter().flatten());
    // One class is made for one kind of inputs.
    for (at, view) in views.iter().enumerate() {
        let is_it = |it: &&Phone| it.file == view.file && it.name == view.name;
        let first = views[..at].iter().find(is_it);
        if first.is_some_and(|it| it.holds != view.holds) {
            all.push(mistake(
                view.file,
                view.span,
                &format!(
                    "`{}` holds other views only in one of two places",
                    view.name
                ),
                "give it a block everywhere or nowhere, or make a second class",
            ));
        }
        if first.is_some_and(|it| it.inputs != view.inputs) {
            all.push(mistake(
                view.file,
                view.span,
                &format!("`{}` gets other inputs here than before", view.name),
                "give it the same names with the same types, in the same order",
            ));
        }
    }
    all
}

/// `Camera.scan`
pub fn shown_part(typed: &App, effect: Id, part: usize) -> String {
    let decl = &typed.decls[effect];
    match &decl.kind {
        DeclKind::Effect { calls, .. } => format!("{}.{}", decl.name, calls[part].name),
        _ => decl.name.clone(),
    }
}

fn mistake(file: usize, span: Span, message: &str, fix: &str) -> Error {
    Error {
        code: "E094".into(),
        file,
        span,
        message: message.into(),
        fix: Some(fix.into()),
        ..Error::default()
    }
}

/// What these effects and views look like, or what in them only a script can use. Of each class it takes the first view.
pub fn native(app: &App, effects: &[Id], views: &[Phone]) -> Result<Native, Vec<Error>> {
    let language = app.files.len() - 1;
    let named = |name: &str| {
        let mut decls = app.decls.iter();
        decls.position(|it| it.file == language && it.name == name)
    };
    let error = named("Error").expect("the language has it");
    let mut reads = Reads {
        app,
        types: Types::new(app, error, named("Screen"), named("Connected")),
        error,
        native: Native::default(),
        known: HashMap::new(),
        wrong: vec![],
        at: (0, Span::default()),
    };
    for &id in effects {
        reads.effect(id);
    }
    for view in views {
        reads.view(view);
    }
    if reads.wrong.is_empty() {
        Ok(reads.native)
    } else {
        Err(reads.wrong)
    }
}

impl Reads<'_> {
    fn effect(&mut self, id: Id) {
        let decl = &self.app.decls[id];
        let DeclKind::Effect { calls: all, .. } = &decl.kind else {
            return;
        };
        let (mut calls, mut events) = (vec![], vec![]);
        for call in all {
            self.at = (decl.file, call.span);
            match &call.kind {
                EffectKind::Event(ty) => {
                    self.makes(ty, &mut HashSet::new());
                    events.push((call.name.clone(), self.ty(ty)));
                }
                EffectKind::Call {
                    inputs,
                    result,
                    told,
                } => {
                    // The block of what opens something stays in the script, and its handle is the number of the call.
                    let (inputs, opens) = match inputs.split_last() {
                        Some((_, rest)) if opens(inputs) => (rest, true),
                        _ => (&**inputs, false),
                    };
                    let inputs = inputs.iter();
                    let inputs = inputs
                        .map(|it| (it.name.clone(), self.ty(&it.ty)))
                        .collect();
                    self.makes(result, &mut HashSet::new());
                    let (how, result) = match result {
                        Type::OrError(_, kind) if *kind != self.error => {
                            self.refuse(
                                "Native code can only fail with the reasons of `Error`",
                                "take the `enum` out after the `!`, or write the answer in Drip",
                            );
                            continue;
                        }
                        Type::OrError(..) if opens => (How::Fails, Ty::Nil),
                        Type::OrError(of, _) => (How::Fails, self.ty(of)),
                        _ if *told => (How::Told, Ty::Nil),
                        of => (How::Waits, self.ty(of)),
                    };
                    calls.push(Call {
                        name: call.name.clone(),
                        inputs,
                        result,
                        how,
                        opens,
                    });
                }
            }
        }
        self.native.effects.push(Effect { id, calls, events });
    }

    /// The rules of a type are looked at where a script makes a record of it.
    fn makes(&mut self, ty: &Type, seen: &mut HashSet<Id>) {
        let mut named = vec![];
        ty.any(&mut |ty| {
            if let Type::Named(id, _) = ty {
                named.push(*id);
            }
            false
        });
        for id in named {
            if !seen.insert(id) {
                continue;
            }
            match &self.app.decls[id].kind {
                DeclKind::Record { rules: Some(_), .. } => self.refuse(
                    "Native code can't make a record with rules, because only scripts look at them",
                    "let it give a `type` without the rules, and make this one from it",
                ),
                DeclKind::Record { fields, .. } => {
                    for field in fields.iter() {
                        self.makes(&field.ty, seen);
                    }
                }
                DeclKind::Enum { cases, .. } => {
                    let values = cases.iter().flat_map(|case| &case.values);
                    for (_, ty) in values {
                        self.makes(ty, seen);
                    }
                }
                _ => {}
            }
        }
    }

    fn view(&mut self, view: &Phone) {
        let mut all = self.native.views.iter();
        if all.any(|it| it.file == view.file && it.name == view.name) {
            return;
        }
        self.at = (view.file, view.span);
        let mut inputs = vec![];
        for (name, ty) in &view.inputs {
            let input = match ty.open().0 {
                Type::Fn(takes, result) => {
                    if **result != Type::Nil {
                        self.refuse(
                            &format!("Nobody could wait for what `{name}` gives"),
                            "pass a function that gives nothing",
                        );
                    }
                    takes
                        .iter()
                        .for_each(|ty| self.makes(ty, &mut HashSet::new()));
                    Input::Does(takes.iter().map(|ty| self.ty(ty)).collect())
                }
                _ => Input::Value(self.ty(ty)),
            };
            inputs.push((name.clone(), input));
        }
        self.native.views.push(View {
            file: view.file,
            name: view.name.clone(),
            inputs,
            holds: view.holds,
        });
    }

    fn refuse(&mut self, why: &str, fix: &str) {
        let (file, span) = self.at;
        self.wrong.push(mistake(file, span, why, fix));
    }

    fn ty(&mut self, ty: &Type) -> Ty {
        let mut of = |ty| Box::new(self.ty(ty));
        match ty {
            Type::Nil => Ty::Nil,
            Type::Int | Type::Duration | Type::Time | Type::Date => Ty::Int,
            Type::Num => Ty::Num,
            Type::Bool => Ty::Bool,
            Type::Text => Ty::Text,
            Type::Private(inner) => self.ty(inner),
            Type::List(item) => Ty::List(of(item)),
            Type::Map(key, item) => Ty::Map(of(key), of(item)),
            Type::Maybe(inner) => match *of(inner) {
                // `type A = new int?` in an `A?` is empty in only one way.
                Ty::Maybe(inner) => Ty::Maybe(inner),
                inner => Ty::Maybe(Box::new(inner)),
            },
            Type::Named(id, _) if *id == self.error => Ty::Error,
            Type::Named(id, _) if self.types.is_image(*id) => Ty::Image,
            Type::Named(id, of) if of.is_empty() => self.named(*id),
            _ => {
                self.refuse(
                    "Native code can't get a value of this type",
                    "use plain values, or a `type` without `<T>` that holds them",
                );
                Ty::Nil
            }
        }
    }

    fn named(&mut self, id: Id) -> Ty {
        if let DeclKind::New(inside) = &self.app.decls[id].kind {
            return self.ty(inside);
        }
        if let Some(&at) = self.known.get(&id) {
            return Ty::Named(at);
        }
        let at = self.native.types.len();
        self.known.insert(id, at);
        // A type can lead back to itself, so it's there before its fields are looked at.
        let is = Is::Handle;
        self.native.types.push(Named { decl: id, is });
        let is = match &self.app.decls[id].kind {
            // Those of the language belong to the engine.
            DeclKind::Handle(_)
                if self.app.files[self.app.decls[id].file].from != From::Language =>
            {
                Is::Handle
            }
            DeclKind::Record { fields, .. } => {
                let fields = fields.iter();
                Is::Record(
                    fields
                        .map(|it| (it.name.clone(), self.ty(&it.ty)))
                        .collect(),
                )
            }
            DeclKind::Enum { .. } if self.types.can_fail(id) => {
                // Its messages take a slot of their own, and a list of what an app build can do says nothing of messages.
                self.refuse(
                    "Native code can't get an `enum` that can be an error",
                    "take out the messages of its cases, or use `Error`",
                );
                Is::Handle
            }
            DeclKind::Enum { cases, .. } => {
                let kept = self.types.cases(id, &[].into());
                let slots = kept.slots.iter();
                let slots = slots.map(|&it| zero(&self.types.raw[usize::from(it)]));
                let slots = slots.collect();
                let both = cases.iter().zip(&kept.values);
                let cases = both.map(|(case, places)| {
                    let values = case.values.iter().zip(places);
                    let values =
                        values.map(|((name, ty), at)| (name.clone(), self.ty(ty), at.1.clone()));
                    (case.name.clone(), values.collect())
                });
                Is::Enum {
                    boxed: kept.record.is_some(),
                    slots,
                    cases: cases.collect(),
                }
            }
            _ => {
                self.refuse(
                    "Native code can't get a value of this type",
                    "use plain values, or a `type` that holds them",
                );
                Is::Handle
            }
        };
        self.native.types[at].is = is;
        Ty::Named(at)
    }
}

fn zero(raw: &Raw) -> Zero {
    match raw {
        Raw::Int => Zero::Int,
        Raw::Num => Zero::Num,
        Raw::Bool => Zero::Bool,
        Raw::Text => Zero::Text,
        Raw::List(_) => Zero::List,
        Raw::Map(..) => Zero::Map,
        _ => Zero::Nil,
    }
}

/// What the app made with a word, such as `widget NextClass("Next class")`, for what is written before a script runs.
pub struct Made {
    /// The word itself.
    pub word: Id,
    /// `main.NextClass`
    pub name: String,
    /// Each input with a plain value. It's `None` when that isn't written out.
    pub values: Vec<(String, Option<String>)>,
}

pub fn made_with(app: &App) -> Vec<Made> {
    let all = app.decls.iter().enumerate();
    let made = all.filter_map(|(id, decl)| {
        let DeclKind::Word(value) = &decl.kind else {
            return None;
        };
        let ExprKind::Call(call) = &value.body.core(app).block.value.as_ref()?.kind else {
            return None;
        };
        let Target::Decl(word) = call.to else {
            return None;
        };
        let DeclKind::Fn(function) = &app.decls[word].kind else {
            return None;
        };
        let values = function.inputs.iter().enumerate().map(|(at, input)| {
            let given = match call.inputs.get(at) {
                Some(Some(given)) => Some(given),
                _ => {
                    let default = input.default.get().map(|it| it.core(app));
                    default.and_then(|it| it.block.value.as_deref())
                }
            };
            (input.name.clone(), given.and_then(written_out))
        });
        Some(Made {
            word,
            name: app.path(id),
            values: values.collect(),
        })
    });
    made.collect()
}

fn written_out(value: &Expr) -> Option<String> {
    match &value.kind {
        ExprKind::Text(pieces) => {
            let text = pieces.iter().map(|it| match it {
                Piece::Text(text) => Some(&**text),
                Piece::Value(_) => None,
            });
            text.collect()
        }
        // A colour is a number too, but not one that anybody wrote.
        ExprKind::Int(it) if !matches!(value.ty, Type::Named(..)) => Some(it.to_string()),
        ExprKind::Num(it) => Some(it.to_string()),
        ExprKind::Bool(it) => Some(it.to_string()),
        ExprKind::As(of) => written_out(of),
        _ => None,
    }
}
