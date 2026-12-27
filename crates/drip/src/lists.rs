//! From the tree with types to what the list of a release says about it.

use drip_code::caps::{
    ENGINE_EFFECT_DEPS, LANGUAGE_EFFECT_PROTOS, LookDef, SettingDef, WhenDef, effect_meaning,
    mini_protocol_version,
};
use drip_compiler::SavedType;
use drip_compiler::native::Phone;
use drip_compiler::typed::{self, App, DeclKind, EffectKind, From, Id, Input, opens};
use drip_engine::release::{Feature, Field, Kind, List, Look, Shape, Type};
use std::iter;

fn combine_meaning(base: u16, protos: &[&str]) -> u16 {
    let mut meaning = base.max(1);
    for &proto in protos {
        let v = mini_protocol_version(proto).unwrap_or(1);
        meaning = meaning.saturating_add(v.saturating_sub(1));
    }
    meaning
}

/// Adds a part of an effect with what it looks like.
pub fn add_part(list: &mut List, app: &App, effect: Id, part: usize) {
    let DeclKind::Effect { calls, .. } = &app.decls[effect].kind else {
        return;
    };
    let name = app.effect_name(effect, part);
    let protos = LANGUAGE_EFFECT_PROTOS
        .iter()
        .find(|&&(k, _)| k == name)
        .map_or(&[][..], |&(_, p)| p);
    let meaning = combine_meaning(effect_meaning(&name), protos);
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
            let inputs = inputs.iter();
            let inputs = inputs.map(|it| (it.name.clone(), ty(list, app, &it.ty)));
            let inputs = inputs.collect();
            let result = ty(list, app, &result);
            let kind = if *told { Kind::Tell } else { Kind::Effect };
            (
                kind,
                Look {
                    inputs,
                    result,
                    meaning,
                },
            )
        }
        EffectKind::Event(sent) => {
            let result = ty(list, app, sent);
            let inputs = vec![];
            (
                Kind::Event,
                Look {
                    inputs,
                    result,
                    meaning,
                },
            )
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
    let look = Look {
        inputs: inputs.chain(holds).collect(),
        result: Type::Nil,
        meaning: 1,
    };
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
        Look::versioned(1),
    );
}

/// Records one permanent `Look` field or special look entry with its typed shape and meaning version.
pub fn add_look_def(list: &mut List, app: &App, def: &LookDef) {
    let mut inputs = vec![];
    let mut protos: Vec<&str> = vec![];
    match def.name {
        // Plain colour fill is independent of `Brush` / shaders.
        "fill" => {
            if let Some(color_id) = lang_decl(app, "Color", |k| matches!(k, DeclKind::New(_))) {
                inputs.push((
                    "fill".into(),
                    engine_ty(list, app, &typed::Type::Named(color_id, [].into())),
                ));
            }
        }
        "shader_fill" | "dynamic_fill" => {
            protos.push("shader_spec");
            if let Some(brush_id) = lang_decl(app, "Brush", |k| matches!(k, DeclKind::Enum { .. }))
            {
                inputs.push((
                    def.name.into(),
                    engine_ty(list, app, &typed::Type::Named(brush_id, [].into())),
                ));
            }
        }
        "shared" | "mark" => {}
        field_name => {
            if let Some(look_id) = lang_decl(app, "Look", |k| matches!(k, DeclKind::Record { .. }))
                && let DeclKind::Record { fields, .. } = &app.decls[look_id].kind
                && let Some(field) = fields.iter().find(|it| it.name == field_name)
            {
                inputs.push((field.name.clone(), engine_ty(list, app, &field.ty)));
            }
        }
    }
    let meaning = combine_meaning(def.meaning, &protos);
    list.features.insert(
        Feature {
            kind: Kind::Look,
            name: def.name.into(),
        },
        Look {
            inputs,
            result: Type::Nil,
            meaning,
        },
    );
}

/// Records one `Whens` bit by permanent name and meaning version.
pub fn add_when_def(list: &mut List, def: &WhenDef) {
    list.features.insert(
        Feature {
            kind: Kind::Look,
            name: format!("when.{}", def.name),
        },
        Look::versioned(def.meaning),
    );
}

/// Records one `Settings` field by permanent name and meaning version.
pub fn add_setting_def(list: &mut List, def: &SettingDef) {
    list.features.insert(
        Feature {
            kind: Kind::Setting,
            name: def.name.into(),
        },
        Look::versioned(def.meaning),
    );
}

/// Records an internal engine effect/part with the real typed shapes of its `language.drip`
/// declarations and its meaning/mini-protocol version.
pub fn add_engine_effect(list: &mut List, app: &App, name: &str) {
    let deps = ENGINE_EFFECT_DEPS
        .iter()
        .find(|&&(k, _)| k == name)
        .map_or(&[][..], |&(_, d)| d);
    let mut inputs = vec![];
    let mut result = Type::Nil;
    let mut protos = vec![];
    for &dep in deps {
        if let Some(vname) = dep.strip_prefix("view:") {
            if let Some(id) = lang_decl(
                app,
                vname,
                |k| matches!(k, DeclKind::View(f) if f.body.is_none()),
            ) && let DeclKind::View(func) = &app.decls[id].kind
            {
                for input in func.inputs.iter() {
                    inputs.push((input.name.clone(), engine_ty(list, app, &input.ty)));
                }
            }
        } else if let Some(fname) = dep.strip_prefix("fn:") {
            for (id, decl) in app.decls.iter().enumerate() {
                if app.files[decl.file].from == From::Language
                    && decl.name == fname
                    && let DeclKind::Fn(func) = &decl.kind
                    && func.body.is_none()
                {
                    for input in func.inputs.iter() {
                        inputs.push((input.name.clone(), engine_ty(list, app, &input.ty)));
                    }
                    if func.result != typed::Type::Nil {
                        result = engine_ty(list, app, &func.result);
                    }
                    let _ = id;
                }
            }
        } else if let Some(tname) = dep.strip_prefix("type:") {
            if let Some(id) = lang_decl(app, tname, |k| {
                matches!(
                    k,
                    DeclKind::Record { .. } | DeclKind::Enum { .. } | DeclKind::New(_)
                )
            }) {
                inputs.push((
                    tname.into(),
                    engine_ty(list, app, &typed::Type::Named(id, [].into())),
                ));
            }
        } else if let Some(proto) = dep.strip_prefix("proto:") {
            protos.push(proto);
        }
    }
    let meaning = combine_meaning(effect_meaning(name), &protos);
    list.features.insert(
        Feature {
            kind: Kind::Effect,
            name: name.into(),
        },
        Look {
            inputs,
            result,
            meaning,
        },
    );
}

fn lang_decl(app: &App, name: &str, pred: impl Fn(&DeclKind) -> bool) -> Option<Id> {
    app.decls.iter().enumerate().find_map(|(id, decl)| {
        (app.files[decl.file].from == From::Language && decl.name == name && pred(&decl.kind))
            .then_some(id)
    })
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

/// Like `ty`, but represents engine-only view/generic types as described handles so every
/// `language.drip` declaration encodes into a valid `DREL` `List`.
fn engine_ty(list: &mut List, app: &App, from: &typed::Type) -> Type {
    let mut inner = |of: &typed::Type| Box::new(engine_ty(list, app, of));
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
            let inputs = inputs.iter().map(|it| engine_ty(list, app, it)).collect();
            Type::Func(inputs, Box::new(engine_ty(list, app, result)))
        }
        typed::Type::Named(id, of) => Type::Named(named_with(list, app, *id, of, true)),
        typed::Type::View => {
            list.types.entry("@view".into()).or_insert(Shape::Handle);
            Type::Named("@view".into())
        }
        typed::Type::Look(_) => {
            list.types.entry("@look".into()).or_insert(Shape::Handle);
            Type::Named("@look".into())
        }
        typed::Type::Generic(_, index) => {
            let name = format!("@T{index}");
            list.types.entry(name.clone()).or_insert(Shape::Handle);
            Type::Named(name)
        }
        _ => Type::Nil,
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
        typed::Type::Named(id, of) => Type::Named(named_with(list, app, *id, of, false)),
        // Only what draws has these. The name is described nowhere, so a list with it is refused.
        _ => Type::Named("a view".into()),
    }
}

fn named_with(list: &mut List, app: &App, id: Id, of: &[typed::Type], engine: bool) -> String {
    let conv = |list: &mut List, t: &typed::Type| {
        if engine {
            engine_ty(list, app, t)
        } else {
            ty(list, app, t)
        }
    };
    let mut name = app.path(id);
    if !of.is_empty() {
        let of: Vec<Type> = of.iter().map(|it| conv(list, it)).collect();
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
            ty: conv(list, &it.ty.fill(id, of)),
            default: it.has_default,
        };
        Shape::Record(inputs.iter().map(field).collect())
    };
    let shape = match &app.decls[id].kind {
        DeclKind::Record { fields: all, .. } => fields(all),
        DeclKind::Scope { inputs, .. } => fields(inputs),
        DeclKind::New(inner) => Shape::New(conv(list, inner)),
        DeclKind::Enum { cases, .. } => {
            let cases = cases.iter().map(|case| {
                let values = case.values.iter();
                let values = values.map(|(_, it)| conv(list, &it.fill(id, of)));
                (case.name.clone(), values.collect())
            });
            Shape::Enum(cases.collect())
        }
        _ => Shape::Handle,
    };
    list.types.insert(name.clone(), shape);
    name
}
