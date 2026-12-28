//! Bundled app files (`fonts/`, `pictures/` and `icons/`) named in source code.

use crate::check::walk::{Part, each_expr};
use crate::ir::Place;
use crate::tree::AssetKind;
use crate::typed::*;
use std::collections::HashSet;

/// One place in the source that names a font, picture or icon of the app.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct AssetUse {
    pub kind: AssetKind,
    /// `None` when the name is worked out at runtime rather than written in the source.
    pub name: Option<String>,
    pub place: Place,
}

/// Resolves a text expression that is written directly in the source (or via a top-level `let`,
/// or a build-time `if has ...` branch).
pub(crate) fn const_text(
    app: &App,
    expr: &Expr,
    known_has: &dyn Fn(&Expr) -> Option<bool>,
    seen: &mut HashSet<Id>,
) -> Option<String> {
    if let Some(text) = written(expr) {
        return Some(text.to_string());
    }
    match &expr.kind {
        ExprKind::Decl(id, None) => {
            if !seen.insert(*id) {
                return None;
            }
            let result = match &app.decls[*id].kind {
                DeclKind::Let(value) => value
                    .body
                    .block
                    .value
                    .as_ref()
                    .and_then(|v| const_text(app, v, known_has, seen)),
                _ => None,
            };
            seen.remove(id);
            result
        }
        ExprKind::If {
            branches,
            otherwise,
        } => {
            for branch in branches {
                let Condition::Is(cond) = &branch.condition else {
                    return None;
                };
                match known_has(cond)? {
                    true => {
                        return branch
                            .body
                            .value
                            .as_ref()
                            .and_then(|v| const_text(app, v, known_has, seen));
                    }
                    false => continue,
                }
            }
            otherwise
                .as_ref()?
                .value
                .as_ref()
                .and_then(|v| const_text(app, v, known_has, seen))
        }
        _ => None,
    }
}

/// Every font, picture and icon written in the app's own non-test source files.
pub fn named_assets(app: &App) -> Vec<AssetUse> {
    let language = app.files.len() - 1;
    let find = |name: &str, pred: fn(&DeclKind) -> bool| {
        app.decls
            .iter()
            .enumerate()
            .find(|(_, d)| d.file == language && d.name == name && pred(&d.kind))
            .map(|(id, _)| id)
    };
    let font_fn = find("font", |k| matches!(k, DeclKind::Fn(_)));
    let font_ty = find("Font", |k| matches!(k, DeclKind::Record { .. }));
    let picture_fn = find("picture", |k| matches!(k, DeclKind::Fn(_)));
    let icon_view = find("icon", |k| matches!(k, DeclKind::View(_)));

    let mut out = vec![];
    let no_has = |_: &Expr| None;
    let mut inspect = |file: usize, expr: &Expr| {
        let mut record = |kind: AssetKind, arg: &Expr| {
            let mut seen = HashSet::new();
            let Some(name) = const_text(app, arg, &no_has, &mut seen) else {
                return;
            };
            if kind == AssetKind::Font && AssetKind::is_system_font(&name) {
                return;
            }
            out.push(AssetUse {
                kind,
                name: Some(name),
                place: Place {
                    file,
                    span: expr.span,
                    ..Place::default()
                },
            });
        };
        match &expr.kind {
            ExprKind::Call(call) => {
                let Some(Some(first)) = call.inputs.first() else {
                    return;
                };
                if let Target::Effect(id, at) = call.to
                    && app.effect_name(id, at) == "sounds.Sounds.play"
                {
                    record(AssetKind::Sound, first);
                }
                let Target::Decl(id) = call.to else { return };
                if Some(id) == font_fn {
                    record(AssetKind::Font, first);
                } else if Some(id) == picture_fn {
                    record(AssetKind::Picture, first);
                } else if Some(id) == icon_view {
                    record(AssetKind::Icon, first);
                }
            }
            ExprKind::Record { of, fields, .. } if Some(*of) == font_ty => {
                if let Some((_, value)) = fields.iter().find(|(at, _)| *at == 0) {
                    record(AssetKind::Font, value);
                }
            }
            _ => {}
        }
    };

    fn walk_entries(entries: &[Entry], f: &mut dyn FnMut(&Expr)) {
        for entry in entries {
            match entry {
                Entry::Value(_, value) => each_expr(Part::Expr(value), f),
                Entry::When(_, inner) => walk_entries(inner, f),
            }
        }
    }

    for decl in &app.decls {
        if app.files[decl.file].from != From::App {
            continue;
        }
        let file = decl.file;
        let mut check_expr = |expr: &Expr| inspect(file, expr);
        match &decl.kind {
            DeclKind::Fn(f) | DeclKind::View(f) | DeclKind::Screen(f) | DeclKind::Behavior(f) => {
                for input in f.inputs.iter() {
                    if let Some(default) = input.default.get() {
                        each_expr(Part::Block(&default.block), &mut check_expr);
                    }
                }
                if let Some(body) = &f.body {
                    each_expr(Part::Block(&body.block), &mut check_expr);
                }
            }
            DeclKind::Let(value) | DeclKind::State { value, .. } => {
                each_expr(Part::Block(&value.body.block), &mut check_expr);
            }
            DeclKind::Source { fetch, .. } => {
                each_expr(Part::Block(&fetch.block), &mut check_expr);
            }
            DeclKind::On(on) => {
                if let Event::Value(value) = &on.event {
                    each_expr(Part::Expr(value), &mut check_expr);
                }
                each_expr(Part::Block(&on.body.block), &mut check_expr);
            }
            DeclKind::Look(look) => walk_entries(&look.entries, &mut check_expr),
            DeclKind::Theme { values, looks, .. } => {
                for value in values {
                    each_expr(Part::Block(&value.value.block), &mut check_expr);
                }
                for look in looks {
                    walk_entries(&look.entries, &mut check_expr);
                }
            }
            DeclKind::Record { fields, .. } => {
                for field in fields.iter() {
                    if let Some(default) = field.default.get() {
                        each_expr(Part::Block(&default.block), &mut check_expr);
                    }
                }
            }
            _ => {}
        }
    }
    out.sort_by_key(|it| (it.place.file, it.place.span.start, it.kind));
    out.dedup();
    out
}
