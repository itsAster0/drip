//! What a `saved` in a screen or a view is kept by. Each one becomes a `saved` of its own in a scope that has the same key.

use super::*;
use std::collections::BTreeMap;

/// A `saved` in a view, as it's written.
pub struct LocalSaved {
    pub name: String,
    pub span: Span,
    pub ty: Type,
    pub place: drip_code::Place,
    pub was: Vec<String>,
}

/// By the screen or the view, and its name in there.
pub type AllSaved = BTreeMap<(Id, LocalId), LocalSaved>;

impl Checker<'_> {
    /// Finds what tells each screen and view with a `saved` in it apart from the same one with other inputs.
    pub(super) fn saved_in_views(&mut self) {
        let all: Vec<Id> = (self.local_saved.keys().map(|it| it.0))
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .collect();
        for id in all {
            let decl = &self.decls[id];
            let (file, name, screen) = match &decl.kind {
                DeclKind::Screen(_) => (decl.file, decl.name.clone(), true),
                DeclKind::View(_) | DeclKind::Behavior(_) => (decl.file, decl.name.clone(), false),
                _ => continue,
            };
            let (DeclKind::Screen(function)
            | DeclKind::View(function)
            | DeclKind::Behavior(function)) = &decl.kind
            else {
                continue;
            };
            let inputs = function.inputs.clone();
            let mut keys = vec![];
            for (at, input) in inputs.iter().enumerate() {
                let ty = input.ty.open().0;
                if matches!(ty, Type::Fn(..) | Type::View | Type::Wrong) {
                    // It says what happens, and not what this is about.
                    continue;
                }
                let part = match self.key_of(ty) {
                    Some((field, ty)) => Some(KeyPart {
                        input: at,
                        field: Some(field),
                        ty,
                    }),
                    None if screen || input.key => {
                        let plain = matches!(ty, Type::Bool) || self.has_ability(ty, Ability::Key);
                        plain.then(|| KeyPart {
                            input: at,
                            field: None,
                            ty: ty.clone(),
                        })
                    }
                    None => continue,
                };
                let Some(part) = part else {
                    let shown = self.show(ty);
                    let is_record = matches!(ty, Type::Named(id, _) if matches!(self.decls[*id].kind, DeclKind::Record { .. }));
                    let (why, fix) = if is_record {
                        ("has no `key`", "write `key` before a field of its type")
                    } else {
                        (
                            "can't be one",
                            "make it an `int`, a `text` or a record with a `key`",
                        )
                    };
                    self.error_in(
                        file,
                        "E073",
                        input.span,
                        format!(
                            "`{name}` keeps a `saved` value by its key, but the `{shown}` in `{}` {why}",
                            input.name
                        ),
                        format!("{fix}, or keep the value in a `saved` of the file"),
                    );
                    continue;
                };
                if self.private_part(&input.ty).is_some() && self.private_part(&part.ty).is_some()
                    || matches!(input.ty, Type::Private(_))
                {
                    self.error_in(
                        file,
                        "E077",
                        input.span,
                        format!("`{name}` can't keep a `saved` value, because `{}` is private", input.name),
                        "it says in the file which value it is, so it can't be sealed. Use `state`, or an input that isn't private",
                    );
                    continue;
                }
                keys.push(part);
            }
            self.view_keys.insert(id, keys);
        }
        let mut twice = vec![];
        for (&(id, local), it) in &self.local_saved {
            let own = self.full_path(id);
            let others = self.local_saved.range((id, 0)..=(id, LocalId::MAX));
            let others: Vec<_> = others.filter(|other| other.0.1 != local).collect();
            let is_there = |name: &&String| {
                let is = |other: &LocalSaved| {
                    **name == format!("{own}.{}", other.name) || other.was.contains(name)
                };
                others.iter().any(|other| is(other.1))
            };
            if let Some(name) = it.was.iter().find(is_there) {
                twice.push((self.decls[id].file, it.span, name.clone()));
            }
        }
        for (file, span, name) in twice {
            self.error_in(
                file,
                "E078",
                span,
                format!("`{name}` is still there, so nothing can take its place"),
                "take the old line out, or leave out the `was`",
            );
        }
    }

    /// Whether nothing tells this view with a `saved` in it apart from the others.
    pub(super) fn is_kept_alone(&self, id: Id) -> bool {
        self.view_keys.get(&id).is_none_or(Vec::is_empty)
    }
}

/// Adds a scope for each view, whose key is what tells it apart, and in it each `saved` as if the file had it there.
pub(super) fn add_places(
    app: &mut App,
    language: usize,
    saved: AllSaved,
    mut keys: HashMap<Id, Vec<KeyPart>>,
) {
    let is = |it: &Decl| it.file == language && it.name == "InView";
    let Some(kept) = app.decls.iter().position(is) else {
        return;
    };
    for ((view, local), it) in saved {
        if !app.in_views.contains_key(&view) {
            let decl = &app.decls[view];
            let (DeclKind::Screen(function)
            | DeclKind::View(function)
            | DeclKind::Behavior(function)) = &decl.kind
            else {
                continue;
            };
            let keys = keys.remove(&view).unwrap_or_default();
            let inputs = keys.iter().map(|part| {
                let input = &function.inputs[part.input];
                Input {
                    name: input.name.clone(),
                    span: input.span,
                    ty: part.ty.clone(),
                    key: false,
                    outside: None,
                    has_default: false,
                    default: Default::default(),
                }
            });
            let place = Decl {
                file: decl.file,
                name: format!("{} saved", decl.name),
                span: decl.span,
                public: false,
                doc: None,
                scope: decl.scope,
                member: false,
                was: vec![],
                kind: DeclKind::Scope {
                    inputs: inputs.collect(),
                    within: decl.scope,
                },
            };
            let place_id = app.decls.len();
            app.decls.push(place);
            let states = HashMap::new();
            let place = place_id;
            app.in_views.insert(
                view,
                InView {
                    place,
                    keys,
                    states,
                },
            );
        }
        let ty = Type::Maybe(Type::named(kept, std::slice::from_ref(&it.ty)).into());
        // The view gives it its first value where it's written. Until then there is nothing.
        let nothing = Expr {
            kind: ExprKind::Nil,
            ty: ty.clone(),
            span: it.span,
        };
        let block = Block {
            statements: vec![],
            value: Some(nothing.into()),
            span: it.span,
        };
        let id = app.decls.len();
        let place = app.in_views.get_mut(&view).expect("it was just made");
        place.states.insert(local, id);
        let own = &app.decls[view];
        let state = Decl {
            file: own.file,
            name: format!("{}.{}", own.name, it.name),
            span: it.span,
            public: false,
            doc: None,
            scope: Some(place.place),
            member: true,
            was: (it.was.into_iter())
                .map(|name| Old { name, turn: None })
                .collect(),
            kind: DeclKind::State {
                saved: Some(it.place),
                value: Value {
                    ty,
                    body: Body {
                        locals: vec![],
                        block,
                    },
                },
                restart: None,
            },
        };
        app.decls.push(state);
    }
}
