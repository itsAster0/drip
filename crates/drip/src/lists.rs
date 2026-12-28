//! From the tree with types to what the list of a release says about it.

use drip_code::caps::{LookDef, SettingDef, WhenDef};
use drip_compiler::SavedType;
use drip_compiler::native::Phone;
use drip_compiler::typed::{self, App, DeclKind, EffectKind, From, Id, Input, opens};
use drip_engine::release::{Feature, Field, Kind, List, Look, Shape, Type};
use std::iter;

fn cap_digest(key: &str) -> u64 {
    *drip_compiler::language_caps()
        .digests
        .get(key)
        .unwrap_or_else(|| panic!("engine capability `{key}` has no digest in language_caps()"))
}

/// Adds a part of an effect with what it looks like.
pub fn add_part(list: &mut List, app: &App, effect: Id, part: usize) {
    add_prefix(list, app, effect, part, usize::MAX);
}

pub fn add_prefix(list: &mut List, app: &App, effect: Id, part: usize, count: usize) {
    let DeclKind::Effect { calls, .. } = &app.decls[effect].kind else {
        return;
    };
    let name = app.effect_name(effect, part);
    if app.files[app.decls[effect].file].from == From::Language {
        let kind = match &calls[part].kind {
            EffectKind::Call { told: true, .. } => Kind::Tell,
            EffectKind::Call { told: false, .. } => Kind::Effect,
            EffectKind::Event(_) => Kind::Event,
        };
        list.features.insert(
            Feature {
                kind,
                name: name.clone(),
            },
            Look::with_digest(cap_digest(&name)),
        );
        return;
    }
    let (kind, look) = match &calls[part].kind {
        EffectKind::Call {
            inputs,
            result,
            told,
        } => {
            // What native code sees of one with a block: it only opens something.
            let (inputs, result) = match (result, &**inputs) {
                (typed::Type::OrError(_, kind), [rest @ .., block]) if opens(inputs) => {
                    let typed::Type::Fn(takes, _) = &block.ty else {
                        return;
                    };
                    let opened = typed::Type::OrError(takes[0].clone().into(), *kind);
                    (rest, opened)
                }
                _ => (&**inputs, result.clone()),
            };
            let inputs = inputs.iter().take(count);
            let inputs = inputs.map(|it| (it.name.clone(), ty(list, app, &it.ty)));
            let inputs = inputs.collect();
            let result = ty(list, app, &result);
            let kind = if *told { Kind::Tell } else { Kind::Effect };
            (kind, Look::plain(inputs, result))
        }
        EffectKind::Event(sent) => {
            let result = ty(list, app, sent);
            (Kind::Event, Look::plain(vec![], result))
        }
    };
    list.features.insert(Feature { kind, name }, look);
}

/// A native view with what it gets, so that one that gets something else counts as another one.
pub fn add_phone(list: &mut List, app: &App, phone: &Phone) {
    let inputs = phone.inputs.iter();
    let inputs = inputs.map(|(name, of)| (name.clone(), ty(list, app, of)));
    // No input can be called like that.
    let holds = phone.holds.then(|| ("{}".into(), Type::Nil));
    let look = Look::plain(inputs.chain(holds).collect(), Type::Nil);
    let (kind, name) = (Kind::Part, phone_name(app, phone));
    list.features.insert(Feature { kind, name }, look);
}

/// Such as `maps.Map`.
pub fn phone_name(app: &App, phone: &Phone) -> String {
    format!("{}.{}", app.files[phone.file].name, phone.name)
}

/// Something that only the engine knows about, by its name alone.
pub fn add_own(list: &mut List, kind: Kind, name: String) {
    let look = Look::empty();
    list.features.insert(Feature { kind, name }, look);
}

/// Records one VM instruction by permanent name.
pub fn add_op(list: &mut List, name: &str) {
    list.features.insert(
        Feature {
            kind: Kind::Op,
            name: name.into(),
        },
        Look::empty(),
    );
}

/// Records one permanent `Look` field or special look entry with its canonical shape digest.
pub fn add_look_def(list: &mut List, def: &LookDef) {
    let digest = cap_digest(&format!("look:{}", def.name));
    list.features.insert(
        Feature {
            kind: Kind::Look,
            name: def.name.into(),
        },
        Look::with_digest(digest),
    );
}

/// Records one `Whens` bit by permanent name with its canonical shape digest.
pub fn add_when_def(list: &mut List, def: &WhenDef) {
    let digest = cap_digest(&format!("when:{}", def.name));
    list.features.insert(
        Feature {
            kind: Kind::Look,
            name: format!("when.{}", def.name),
        },
        Look::with_digest(digest),
    );
}

/// Records one `Settings` field by permanent name with its canonical shape digest.
pub fn add_setting_def(list: &mut List, def: &SettingDef) {
    let digest = cap_digest(&format!("setting:{}", def.name));
    list.features.insert(
        Feature {
            kind: Kind::Setting,
            name: def.name.into(),
        },
        Look::with_digest(digest),
    );
}

/// Records an internal engine effect/part with its canonical shape digest.
pub fn add_engine_effect(list: &mut List, name: &str) {
    let digest = cap_digest(name);
    list.features.insert(
        Feature {
            kind: Kind::Effect,
            name: name.into(),
        },
        Look::with_digest(digest),
    );
}

/// Adds these `saved` with their types. Their names have all that the phone finds a value by. A name from before is there with the type
/// that this release reads there.
pub fn add_saved(list: &mut List, app: &App, all: &[SavedType]) {
    for saved in all {
        let types = std::iter::once(&saved.now).chain(&saved.was);
        let types: Vec<Type> = types.map(|of| ty(list, app, of)).collect();
        let names = saved_names(app, saved.id);
        // Each of its own names has as many in a row as there are names of the scopes around it.
        let each = names.len() / types.len();
        let types = types.iter().flat_map(|ty| std::iter::repeat_n(ty, each));
        list.saved.extend(names.into_iter().zip(types.cloned()));
    }
}

/// The names of each `saved source`.
pub fn all_sources(app: &App) -> impl Iterator<Item = String> {
    let all = (0..app.decls.len())
        .filter(|&id| matches!(app.decls[id].kind, DeclKind::Source { saved: Some(_), .. }));
    all.flat_map(|id| saved_names(app, id))
}

/// `main.pins in main.Account(text)`, and after it those from before. The inputs of a source are a scope too:
/// `main.seats in main.seats(int)`.
pub fn saved_names(app: &App, id: Id) -> Vec<String> {
    let keys = |inputs: &[Input]| {
        let keys: Vec<&str> = inputs.iter().map(|it| key_of(app, &it.ty)).collect();
        keys.join(", ")
    };
    let mut scopes = vec![];
    if let DeclKind::Source { inputs, .. } = &app.decls[id].kind
        && !inputs.is_empty()
    {
        scopes.push((id, keys(inputs)));
    }
    let mut around = app.decls[id].scope;
    while let Some(scope) = around {
        let DeclKind::Scope { inputs, within } = &app.decls[scope].kind else {
            break;
        };
        scopes.push((scope, keys(inputs)));
        around = *within;
    }
    let names = |id: Id| iter::once(app.path(id)).chain(app.decls[id].names_before(""));
    let scopes = scopes.into_iter();
    all_names(names(id), scopes.map(|(id, keys)| (names(id), keys)))
}

/// Every name that a value has with one of its own names and one of each scope around it, from the innermost. The first is that with
/// the first of each.
pub fn all_names<N: Iterator<Item = String>>(
    own: N,
    scopes: impl Iterator<Item = (N, String)>,
) -> Vec<String> {
    let mut all: Vec<String> = own.collect();
    for (names, keys) in scopes {
        let names: Vec<String> = names.collect();
        let with = |before: &String| {
            let all = names.iter();
            let all = all.map(|name| format!("{before} in {name}({keys})"));
            all.collect::<Vec<_>>()
        };
        all = all.iter().flat_map(with).collect();
    }
    all
}

/// What the key of a scope is in the files. Another `new text` is the same there.
fn key_of(app: &App, of: &typed::Type) -> &'static str {
    match of {
        typed::Type::Private(of) => key_of(app, of),
        typed::Type::Text => "text",
        typed::Type::Bool => "bool",
        typed::Type::Named(id, _) => match &app.decls[*id].kind {
            DeclKind::New(of) => key_of(app, of),
            _ => "int",
        },
        _ => "int",
    }
}

fn ty(list: &mut List, app: &App, from: &typed::Type) -> Type {
    let mut inner = |of: &typed::Type| Box::new(ty(list, app, of));
    match from {
        typed::Type::Nil => Type::Nil,
        typed::Type::Int => Type::Int,
        typed::Type::Num => Type::Num,
        typed::Type::Bool => Type::Bool,
        typed::Type::Text => Type::Text,
        typed::Type::Duration => Type::Duration,
        typed::Type::Time => Type::Time,
        typed::Type::Date => Type::Date,
        typed::Type::List(of) => Type::List(inner(of)),
        typed::Type::Maybe(of) => Type::Opt(inner(of)),
        typed::Type::Private(of) => Type::Private(inner(of)),
        typed::Type::Map(key, of) => Type::Map(inner(key), inner(of)),
        typed::Type::OrError(of, error) => {
            let error = typed::Type::Named(*error, [].into());
            Type::Fail(inner(of), inner(&error))
        }
        typed::Type::Fn(inputs, result) => {
            let inputs = inputs.iter().map(|it| ty(list, app, it)).collect();
            Type::Func(inputs, Box::new(ty(list, app, result)))
        }
        typed::Type::Named(id, of) => Type::Named(named(list, app, *id, of)),
        // Only what draws has these. The name is described nowhere, so a list with it is refused.
        _ => Type::Named("a view".into()),
    }
}

fn named(list: &mut List, app: &App, id: Id, of: &[typed::Type]) -> String {
    let mut name = app.path(id);
    if !of.is_empty() {
        let of: Vec<Type> = of.iter().map(|it| ty(list, app, it)).collect();
        name += &format!("{of:?}");
    }
    if list.types.contains_key(&name) {
        return name;
    }
    // A type can lead back to itself, so it's there before its fields are looked at.
    list.types.insert(name.clone(), Shape::Handle);
    let mut fields = |inputs: &[Input]| {
        let field = |it: &Input| Field {
            name: it.name.clone(),
            ty: ty(list, app, &it.ty.fill(id, of)),
            default: it.has_default,
        };
        Shape::Record(inputs.iter().map(field).collect())
    };
    let shape = match &app.decls[id].kind {
        DeclKind::Record { fields: all, .. } => fields(all),
        DeclKind::Scope { inputs, .. } => fields(inputs),
        DeclKind::New(inner) => Shape::New(ty(list, app, inner)),
        DeclKind::Enum { cases, .. } => {
            let cases = cases.iter().map(|case| {
                let values = case.values.iter();
                let values = values.map(|(_, it)| ty(list, app, &it.fill(id, of)));
                (case.name.clone(), values.collect())
            });
            Shape::Enum(cases.collect())
        }
        _ => Shape::Handle,
    };
    list.types.insert(name.clone(), shape);
    name
}

/// Settings already have their literal values here. Never drop a computation.
pub fn at_default(input: &Input, given: Option<&typed::Expr>) -> bool {
    let Some(body) = input.default.get() else {
        return false;
    };
    let Some(value) = body.block.value.as_deref() else {
        return false;
    };
    if !body.block.statements.is_empty() {
        return false;
    }
    same_plain(value, given.unwrap_or(value))
}

fn same_plain(value: &typed::Expr, other: &typed::Expr) -> bool {
    use typed::{
        ExprKind::{Bool, Case, Color, Duration, Int, List, Map, Nil, Num, Text},
        Piece,
    };
    match (&value.kind, &other.kind) {
        (typed::ExprKind::Some(a), typed::ExprKind::Some(b)) => same_plain(a, b),
        (Nil, Nil) => true,
        (Bool(a), Bool(b)) => a == b,
        (Int(a), Int(b)) | (Duration(a), Duration(b)) => a == b,
        (Num(a), Num(b)) => a.to_bits() == b.to_bits(),
        (Color(a), Color(b)) => a == b,
        (List(a), List(b)) => a.is_empty() && b.is_empty(),
        (Map(a), Map(b)) => a.is_empty() && b.is_empty(),
        (Text(a), Text(b)) => {
            a.len() == b.len()
                && a.iter()
                    .zip(b)
                    .all(|pair| matches!(pair, (Piece::Text(x), Piece::Text(y)) if x == y))
        }
        (Case { case: a, values: x }, Case { case: b, values: y }) => {
            a == b && x.is_empty() && y.is_empty()
        }
        _ => false,
    }
}
