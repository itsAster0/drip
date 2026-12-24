//! From the tree with types to what the list of a release says about it.

use drip_compiler::typed::{self, App, DeclKind, EffectKind, Id, Input, opens};
use drip_engine::release::{Feature, Field, Kind, List, Look, Shape, Type};

/// Adds a part of an effect with what it looks like.
pub fn add_part(list: &mut List, app: &App, effect: Id, part: usize) {
    let DeclKind::Effect { calls, .. } = &app.decls[effect].kind else {
        return;
    };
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
            (kind, Look { inputs, result })
        }
        EffectKind::Event(sent) => {
            let result = ty(list, app, sent);
            let inputs = vec![];
            (Kind::Event, Look { inputs, result })
        }
    };
    let name = app.effect_name(effect, part);
    list.features.insert(Feature { kind, name }, look);
}

/// Something that only the engine knows about, by its name alone.
pub fn add_own(list: &mut List, kind: Kind, name: String) {
    let look = Look {
        inputs: vec![],
        result: Type::Nil,
    };
    list.features.insert(Feature { kind, name }, look);
}

/// Adds these `saved` with their types. Their names have all that the phone finds a value by.
pub fn add_saved(list: &mut List, app: &App, all: &[(Id, typed::Type)]) {
    for (id, of) in all {
        let ty = ty(list, app, of);
        list.saved.insert(saved_name(app, *id), ty);
    }
}

/// The names of each `saved source`.
pub fn all_sources(app: &App) -> impl Iterator<Item = String> {
    let all = (0..app.decls.len())
        .filter(|&id| matches!(app.decls[id].kind, DeclKind::Source { saved: true, .. }));
    all.map(|id| saved_name(app, id))
}

/// `main.pins in main.Account(text)`. The inputs of a source are a scope too: `main.seats in main.seats(int)`.
fn saved_name(app: &App, id: Id) -> String {
    let mut name = app.path(id);
    let mut inside = |scope, inputs: &[Input]| {
        let keys: Vec<&str> = inputs.iter().map(|it| key_of(app, &it.ty)).collect();
        name += &format!(" in {}({})", app.path(scope), keys.join(", "));
    };
    if let DeclKind::Source { inputs, .. } = &app.decls[id].kind
        && !inputs.is_empty()
    {
        inside(id, inputs);
    }
    let mut around = app.decls[id].scope;
    while let Some(scope) = around {
        let DeclKind::Scope { inputs, within } = &app.decls[scope].kind else {
            break;
        };
        inside(scope, inputs);
        around = *within;
    }
    name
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
