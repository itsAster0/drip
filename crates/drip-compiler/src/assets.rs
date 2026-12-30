//! Bundled app files (`fonts/`, `pictures/` and `icons/`) named in source code.

use crate::core_tree::{Entry, Event, Expr, ExprKind, Part, Target, Test, each_expr, written};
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

/// The text that this is, when the source has it: written here, in a `let`, or in a choice whose test is known when the module is made.
pub(crate) fn const_text(
    app: &App,
    value: &Expr,
    known: &dyn Fn(&Test) -> Option<bool>,
    seen: &mut HashSet<Id>,
) -> Option<String> {
    if let Some(text) = written(value) {
        return Some(text.to_string());
    }
    match &value.kind {
        ExprKind::Decl(id, None) => {
            let DeclKind::Let(of) = &app.decls[*id].kind else {
                return None;
            };
            if !seen.insert(*id) {
                return None;
            }
            let of = of.body.core(app).block.value.as_ref();
            let result = of.and_then(|of| const_text(app, of, known, seen));
            seen.remove(id);
            result
        }
        ExprKind::If { test, yes, no } => {
            let taken = if known(test)? { yes } else { no };
            const_text(app, taken.value.as_ref()?, known, seen)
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
    let no_has = |_: &Test| None;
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
                        each_expr(Part::Block(&default.core(app).block), &mut check_expr);
                    }
                }
                if let Some(body) = &f.body {
                    each_expr(Part::Block(&body.core(app).block), &mut check_expr);
                }
            }
            DeclKind::Let(value) | DeclKind::State { value, .. } => {
                each_expr(Part::Block(&value.body.core(app).block), &mut check_expr);
            }
            DeclKind::Source { fetch, .. } => {
                each_expr(Part::Block(&fetch.core(app).block), &mut check_expr);
            }
            DeclKind::On(on) => {
                let on = on.core(app);
                if let Event::Value(value) = &on.event {
                    each_expr(Part::Expr(value), &mut check_expr);
                }
                each_expr(Part::Block(&on.body.block), &mut check_expr);
            }
            DeclKind::Look(look) => walk_entries(look.core(app), &mut check_expr),
            DeclKind::Theme { values, looks, .. } => {
                for value in values {
                    each_expr(Part::Block(&value.value.core(app).block), &mut check_expr);
                }
                for look in looks {
                    walk_entries(look.core(app), &mut check_expr);
                }
            }
            DeclKind::Record { fields, .. } => {
                for field in fields.iter() {
                    if let Some(default) = field.default.get() {
                        each_expr(Part::Block(&default.core(app).block), &mut check_expr);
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

/// One place where a named picture (`pictures/...`) is handed to something other than `image` on a screen,
/// such as an effect/plugin call, `still`, or `widget`.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct NonImagePicture {
    pub path: String,
    pub place: Place,
    pub where_used: String,
}

/// Finds statically visible places where `picture("...")` is passed to an effect/plugin, `still`, or `widget`.
pub fn non_image_pictures(app: &App) -> Vec<NonImagePicture> {
    let language = app.files.len() - 1;
    let find = |name: &str, pred: fn(&DeclKind) -> bool| {
        app.decls
            .iter()
            .enumerate()
            .find(|(_, d)| d.file == language && d.name == name && pred(&d.kind))
            .map(|(id, _)| id)
    };
    let picture_fn = find("picture", |k| matches!(k, DeclKind::Fn(_)));
    let still_fn = find("still", |k| matches!(k, DeclKind::Fn(_)));
    let widget_fn = app
        .decls
        .iter()
        .enumerate()
        .find(|(_, d)| {
            app.files[d.file].from == From::Plugin
                && app.files[d.file].name == "widgets"
                && d.name == "widget"
                && matches!(d.kind, DeclKind::Fn(_))
        })
        .map(|(id, _)| id);

    let no_has = |_: &Test| None;

    /// Resolves `picture("...")` directly or through a `let` binding.
    fn picture_of(
        app: &App,
        picture_fn: Option<Id>,
        expr: &Expr,
        no_has: &dyn Fn(&Test) -> Option<bool>,
        seen: &mut HashSet<Id>,
    ) -> Option<String> {
        match &expr.kind {
            ExprKind::Call(call) => {
                if let Target::Decl(id) = call.to
                    && Some(id) == picture_fn
                    && let Some(Some(first)) = call.inputs.first()
                {
                    let mut text_seen = HashSet::new();
                    let raw = const_text(app, first, no_has, &mut text_seen)?;
                    return Some(AssetKind::Picture.path(&raw));
                }
                None
            }
            ExprKind::Decl(id, None) => {
                let DeclKind::Let(of) = &app.decls[*id].kind else {
                    return None;
                };
                if !seen.insert(*id) {
                    return None;
                }
                let result = of
                    .body
                    .core(app)
                    .block
                    .value
                    .as_ref()
                    .and_then(|value| picture_of(app, picture_fn, value, no_has, seen));
                seen.remove(id);
                result
            }
            ExprKind::As(inner) => picture_of(app, picture_fn, inner, no_has, seen),
            _ => None,
        }
    }

    let mut out = Vec::new();

    /// Collects every `picture("...")` reachable inside `expr` (including inside called app views/functions when `follow_decls` is true).
    #[allow(clippy::too_many_arguments)]
    fn collect_in_expr(
        app: &App,
        picture_fn: Option<Id>,
        no_has: &dyn Fn(&Test) -> Option<bool>,
        file: usize,
        expr: &Expr,
        where_used: &str,
        follow_decls: bool,
        visited_decls: &mut HashSet<Id>,
        out: &mut Vec<NonImagePicture>,
    ) {
        let mut inspect = |inner: &Expr| {
            let mut seen = HashSet::new();
            if let Some(path) = picture_of(app, picture_fn, inner, no_has, &mut seen) {
                out.push(NonImagePicture {
                    path,
                    place: Place {
                        file,
                        span: inner.span,
                        ..Place::default()
                    },
                    where_used: where_used.to_string(),
                });
            }
            if follow_decls
                && let ExprKind::Call(call) = &inner.kind
                && let Target::Decl(id) = call.to
                && app.files[app.decls[id].file].from == From::App
                && visited_decls.insert(id)
            {
                let decl = &app.decls[id];
                let target_file = decl.file;
                if let DeclKind::Fn(f) | DeclKind::View(f) | DeclKind::Screen(f) = &decl.kind
                    && let Some(body) = &f.body
                {
                    let mut nested = Vec::new();
                    each_expr(Part::Block(&body.core(app).block), &mut |e| {
                        collect_in_expr(
                            app,
                            picture_fn,
                            no_has,
                            target_file,
                            e,
                            where_used,
                            true,
                            visited_decls,
                            &mut nested,
                        );
                    });
                    out.extend(nested);
                }
            }
        };
        each_expr(Part::Expr(expr), &mut inspect);
    }

    let mut check_top = |file: usize, expr: &Expr| {
        let ExprKind::Call(call) = &expr.kind else {
            return;
        };
        match call.to {
            Target::Effect(id, at) => {
                let effect = app.effect_name(id, at);
                for arg in call.inputs.iter().flatten() {
                    let mut visited = HashSet::new();
                    collect_in_expr(
                        app,
                        picture_fn,
                        &no_has,
                        file,
                        arg,
                        &format!("`{effect}`"),
                        false,
                        &mut visited,
                        &mut out,
                    );
                }
            }
            Target::Decl(id) if Some(id) == still_fn || Some(id) == widget_fn => {
                let label = if Some(id) == still_fn {
                    "`still`"
                } else {
                    "`widget`"
                };
                for arg in call.inputs.iter().flatten() {
                    let mut visited = HashSet::new();
                    collect_in_expr(
                        app,
                        picture_fn,
                        &no_has,
                        file,
                        arg,
                        label,
                        true,
                        &mut visited,
                        &mut out,
                    );
                }
            }
            _ => {}
        }
    };

    for decl in &app.decls {
        if app.files[decl.file].from != From::App {
            continue;
        }
        let file = decl.file;
        let mut check_expr = |expr: &Expr| check_top(file, expr);
        match &decl.kind {
            DeclKind::Fn(f) | DeclKind::View(f) | DeclKind::Screen(f) | DeclKind::Behavior(f) => {
                for input in f.inputs.iter() {
                    if let Some(default) = input.default.get() {
                        each_expr(Part::Block(&default.core(app).block), &mut check_expr);
                    }
                }
                if let Some(body) = &f.body {
                    each_expr(Part::Block(&body.core(app).block), &mut check_expr);
                }
            }
            DeclKind::Let(value) | DeclKind::State { value, .. } => {
                each_expr(Part::Block(&value.body.core(app).block), &mut check_expr);
            }
            DeclKind::Source { fetch, .. } => {
                each_expr(Part::Block(&fetch.core(app).block), &mut check_expr);
            }
            DeclKind::On(on) => {
                let on = on.core(app);
                if let Event::Value(value) = &on.event {
                    each_expr(Part::Expr(value), &mut check_expr);
                }
                each_expr(Part::Block(&on.body.block), &mut check_expr);
            }
            _ => {}
        }
    }
    out.sort_by_key(|it| (it.place.file, it.place.span.start));
    out.dedup_by(|a, b| a.place == b.place && a.path == b.path);
    out
}
