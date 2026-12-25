//! What a `saved` in a screen or a view is kept by. Each one becomes a `saved` of its own in a scope that has the same key.
//! A view with a type to fill in gets one scope and one `saved` for each concrete set of types that the app uses.

use super::*;
use std::collections::{BTreeMap, BTreeSet, VecDeque};

/// A `saved` in a view, as it's written.
pub struct LocalSaved {
    pub name: String,
    pub span: Span,
    pub ty: Type,
    pub place: drip_code::Place,
    pub was: Vec<String>,
    /// For `saved x = first for y`: the type and span of `y`.
    pub restart: Option<(Type, Span)>,
}

/// By the screen or the view, and its name in there.
pub type AllSaved = BTreeMap<(Id, LocalId), LocalSaved>;

/// For each concrete use of a view and local `saved .. for`: the stored key type and optional record field.
pub type ViewRestarts = HashMap<(Id, Vec<Type>, LocalId), (Type, Option<usize>)>;

/// The most concrete instantiations of one generic view with `saved`, and the largest type allowed there.
const MOST_USES: usize = 1000;
const MOST_PARTS: usize = 100;
/// Cap on combined old names for one generic view scope when multiple type parameters have `was`.
const MOST_OLD_NAMES: usize = 64;

impl Checker<'_> {
    /// Finds what tells each screen and view with a `saved` in it apart from the same one with other inputs.
    pub(super) fn saved_in_views(&mut self) {
        let all: Vec<Id> = (self.local_saved.keys().map(|it| it.0))
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        let has_generic: HashSet<Id> = all
            .iter()
            .copied()
            .filter(|&id| !self.generics(id).is_empty())
            .collect();
        let uses = if has_generic.is_empty() {
            vec![]
        } else {
            self.collect_generic_views(&has_generic)
        };
        // Non-generic views once, plus every concrete use of a generic view.
        let mut targets = vec![];
        for &id in &all {
            if !has_generic.contains(&id) {
                targets.push((id, vec![], None));
            } else {
                // Validate non-generic explicit `key` inputs and `for` expressions at the declaration too.
                self.check_generic_decl(id);
            }
        }
        for (id, of, file, span) in uses {
            targets.push((id, of, Some((file, span))));
        }
        for (id, of, site) in targets {
            self.check_view_saved(id, of, site);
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

    /// Checks non-generic inputs of a generic view declaration so errors appear even if it isn't called yet.
    fn check_generic_decl(&mut self, id: Id) {
        let decl = &self.decls[id];
        let (file, name, screen) = match &decl.kind {
            DeclKind::Screen(_) => (decl.file, decl.name.clone(), true),
            DeclKind::View(_) | DeclKind::Behavior(_) => (decl.file, decl.name.clone(), false),
            _ => return,
        };
        let (DeclKind::Screen(function) | DeclKind::View(function) | DeclKind::Behavior(function)) =
            &decl.kind
        else {
            return;
        };
        let inputs = function.inputs.clone();
        for input in inputs.iter() {
            let ty = input.ty.open().0;
            if has_generic(ty) || matches!(ty, Type::Fn(..) | Type::View | Type::Wrong) {
                continue;
            }
            if self.key_of(ty).is_none() && (screen || input.key) {
                let plain = matches!(ty, Type::Bool) || self.has_ability(ty, Ability::Key);
                if !plain {
                    let shown = self.show(ty);
                    let is_record = matches!(ty, Type::Named(rec_id, _) if matches!(self.decls[*rec_id].kind, DeclKind::Record { .. }));
                    let (why, fix) = if is_record {
                        ("has no `key`", self.key_fix(ty, "a field of its type"))
                    } else {
                        (
                            "can't be one",
                            "make it an `int`, a `text` or a record with a `key`".to_string(),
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
                }
            }
        }
        let locals: Vec<(String, Type, Span)> = self
            .local_saved
            .range((id, 0)..=(id, LocalId::MAX))
            .filter_map(|(_, it)| {
                let (r_ty, r_span) = it.restart.as_ref()?;
                (!has_generic(r_ty)).then(|| (it.name.clone(), r_ty.clone(), *r_span))
            })
            .collect();
        for (saved_name, r_ty, r_span) in locals {
            self.within(id, |c| {
                c.can_be_saved_for(&saved_name, &r_ty, r_span);
            });
        }
    }

    fn check_view_saved(&mut self, id: Id, of: Vec<Type>, site: Option<(usize, Span)>) {
        if self.view_keys.contains_key(&(id, of.clone())) {
            return;
        }
        let decl = &self.decls[id];
        let (file, name, screen) = match &decl.kind {
            DeclKind::Screen(_) => (decl.file, decl.name.clone(), true),
            DeclKind::View(_) | DeclKind::Behavior(_) => (decl.file, decl.name.clone(), false),
            _ => return,
        };
        let (DeclKind::Screen(function) | DeclKind::View(function) | DeclKind::Behavior(function)) =
            &decl.kind
        else {
            return;
        };
        let inputs = function.inputs.clone();
        let mut keys = vec![];
        for (at, input) in inputs.iter().enumerate() {
            let filled = if of.is_empty() {
                input.ty.clone()
            } else {
                input.ty.fill(id, &of)
            };
            let ty = filled.open().0;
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
            let (err_file, err_span) = match site {
                Some((f, s)) if has_generic(&input.ty) => (f, s),
                _ => (file, input.span),
            };
            let Some(part) = part else {
                let shown = self.show(ty);
                let is_record = matches!(ty, Type::Named(id, _) if matches!(self.decls[*id].kind, DeclKind::Record { .. }));
                let (why, fix) = if is_record {
                    ("has no `key`", self.key_fix(ty, "a field of its type"))
                } else {
                    (
                        "can't be one",
                        "make it an `int`, a `text` or a record with a `key`".to_string(),
                    )
                };
                self.error_in(
                    err_file,
                    "E073",
                    err_span,
                    format!(
                        "`{name}` keeps a `saved` value by its key, but the `{shown}` in `{}` {why}",
                        input.name
                    ),
                    format!("{fix}, or keep the value in a `saved` of the file"),
                );
                continue;
            };
            if self.private_part(&filled).is_some() && self.private_part(&part.ty).is_some()
                || matches!(filled, Type::Private(_))
            {
                self.error_in(
                    err_file,
                    "E077",
                    err_span,
                    format!(
                        "`{name}` can't keep a `saved` value, because `{}` is private",
                        input.name
                    ),
                    "it says in the file which value it is, so it can't be sealed. Use `state`, or an input that isn't private",
                );
                continue;
            }
            keys.push(part);
        }
        self.view_keys.insert((id, of.clone()), keys);

        let locals: Vec<(LocalId, String, Type, Span)> = self
            .local_saved
            .range((id, 0)..=(id, LocalId::MAX))
            .filter_map(|(&(_, local), it)| {
                let (r_ty, r_span) = it.restart.as_ref()?;
                Some((local, it.name.clone(), r_ty.clone(), *r_span))
            })
            .collect();
        for (local, saved_name, r_ty, r_span) in locals {
            let filled = if of.is_empty() {
                r_ty.clone()
            } else {
                r_ty.fill(id, &of)
            };
            let (err_file, err_span) = match site {
                Some((f, s)) if has_generic(&r_ty) => (f, s),
                _ => (file, r_span),
            };
            let prev_file = std::mem::replace(&mut self.ctx.file, err_file);
            let info = self.can_be_saved_for(&saved_name, &filled, err_span);
            self.ctx.file = prev_file;
            self.view_restarts.insert((id, of.clone(), local), info);
        }
    }

    /// Finds every concrete set of types used for each generic view with `saved`, and marks all generic views that lead to one as `exact`.
    fn collect_generic_views(
        &mut self,
        has_generic: &HashSet<Id>,
    ) -> Vec<(Id, Vec<Type>, usize, Span)> {
        let mut edges: Vec<(Id, Id)> = vec![];
        for (id, decl) in self.decls.iter().enumerate() {
            if self.generics(id).is_empty() {
                continue;
            }
            each_decl_call(decl, &mut |call, _| {
                if let Target::Decl(to) = call.to
                    && call.of.iter().any(self::has_generic)
                {
                    edges.push((id, to));
                }
            });
        }
        let mut exact: HashSet<Id> = has_generic.clone();
        loop {
            let before = exact.len();
            for &(from, to) in &edges {
                if exact.contains(&to) {
                    exact.insert(from);
                }
            }
            if exact.len() == before {
                break;
            }
        }
        self.view_exact.extend(&exact);

        type Visit = (Id, Vec<Type>, Vec<(Id, usize)>);
        let mut left: VecDeque<Visit> = (0..self.decls.len())
            .filter(|id| self.generics(*id).is_empty())
            .map(|id| (id, vec![], vec![]))
            .collect();
        let mut seen: HashSet<(Id, Vec<Type>)> = HashSet::new();
        let mut counts: HashMap<Id, usize> = HashMap::new();
        let mut reported: HashSet<(usize, Span)> = HashSet::new();
        let mut found: Vec<(Id, Vec<Type>, usize, Span)> = vec![];
        while let Some((caller, caller_of, chain)) = left.pop_front() {
            let file = self.decls[caller].file;
            let mut calls = vec![];
            each_decl_call(&self.decls[caller], &mut |call, span| {
                if let Target::Decl(to) = call.to
                    && exact.contains(&to)
                    && !call.of.is_empty()
                {
                    calls.push((to, call.of.clone(), span));
                }
            });
            for (to, raw_of, span) in calls {
                let filled: Vec<Type> = raw_of
                    .iter()
                    .map(|ty| ty.fill(caller, &caller_of))
                    .collect();
                if filled.iter().any(|ty| {
                    ty.any(&mut |t| matches!(t, Type::Generic(..) | Type::Open(_) | Type::Wrong))
                }) {
                    continue;
                }
                let depends = raw_of.iter().any(self::has_generic);
                let parts: usize = filled.iter().map(type_parts).sum();
                if depends && chain.iter().any(|&(anc, prev)| anc == to && parts > prev) {
                    if reported.insert((file, span)) {
                        self.error_in(
                            file,
                            "E101",
                            span,
                            "This view needs itself for a new type each time, which never ends",
                            "call it with the same types that it was called with",
                        );
                    }
                    continue;
                }
                if !seen.insert((to, filled.clone())) {
                    continue;
                }
                let count = counts.entry(to).or_default();
                if *count >= MOST_USES || filled.iter().any(|t| type_parts(t) > MOST_PARTS) {
                    if reported.insert((file, span)) {
                        self.error_in(
                            file,
                            "E101",
                            span,
                            "This view is used with too many types",
                            "call it with fewer types, or split it into separate views",
                        );
                    }
                    continue;
                }
                *count += 1;
                if has_generic.contains(&to) {
                    found.push((to, filled.clone(), file, span));
                }
                let next_chain = if depends {
                    let mut next = chain.clone();
                    next.push((to, parts));
                    next
                } else {
                    vec![(to, parts)]
                };
                left.push_back((to, filled, next_chain));
            }
        }
        found
    }

    /// Whether nothing tells this non-generic view with a `saved` in it apart from the others.
    pub(super) fn is_kept_alone(&self, id: Id) -> bool {
        if !self.generics(id).is_empty() {
            return false;
        }
        self.view_keys.get(&(id, vec![])).is_none_or(Vec::is_empty)
    }

    /// Whether nothing tells this concrete use of a generic view with a `saved` apart from the others.
    pub(super) fn is_kept_alone_for(&self, id: Id, of: &[Type]) -> bool {
        if !self
            .local_saved
            .range((id, 0)..=(id, LocalId::MAX))
            .next()
            .is_some()
        {
            return false;
        }
        if of
            .iter()
            .any(|ty| ty.any(&mut |t| matches!(t, Type::Generic(..) | Type::Open(_) | Type::Wrong)))
        {
            return false;
        }
        self.view_keys
            .get(&(id, of.to_vec()))
            .is_none_or(Vec::is_empty)
    }
}

fn has_generic(ty: &Type) -> bool {
    ty.any(&mut |t| matches!(t, Type::Generic(..)))
}

fn type_parts(ty: &Type) -> usize {
    let mut parts = 0usize;
    ty.any(&mut |_| {
        parts += 1;
        false
    });
    parts
}

fn each_decl_call(decl: &Decl, f: &mut dyn FnMut(&Call, Span)) {
    crate::made::each_value(decl, &mut |expr| {
        if let ExprKind::Call(call) = &expr.kind {
            f(call, expr.span);
        }
    });
}

/// Stable type name for the key of a `saved` in a generic view: type paths only, never record fields or enum cases,
/// so adding a field with a default to a record keeps its saved key. Exhaustive over `Type` so no two distinct types collide.
fn stable_type(app: &App, ty: &Type) -> String {
    match ty {
        Type::Nil => "nil".into(),
        Type::Int => "int".into(),
        Type::Num => "num".into(),
        Type::Bool => "bool".into(),
        Type::Text => "text".into(),
        Type::Duration => "duration".into(),
        Type::Time => "time".into(),
        Type::Date => "date".into(),
        Type::View => "view".into(),
        Type::Never => "never".into(),
        Type::List(of) => format!("[{}]", stable_type(app, of)),
        Type::Map(k, v) => format!("[{}: {}]", stable_type(app, k), stable_type(app, v)),
        Type::Maybe(of) => format!("{}?", stable_type(app, of)),
        Type::OrError(of, err) => format!("({}!{})", stable_type(app, of), app.path(*err)),
        Type::Private(of) => format!("(private {})", stable_type(app, of)),
        Type::Fn(inputs, result) => {
            let args: Vec<String> = inputs.iter().map(|t| stable_type(app, t)).collect();
            format!("(fn({}) -> {})", args.join(", "), stable_type(app, result))
        }
        Type::Named(id, of) => {
            let name = app.path(*id);
            if of.is_empty() {
                name
            } else {
                let args: Vec<String> = of.iter().map(|t| stable_type(app, t)).collect();
                format!("{name}<{}>", args.join(", "))
            }
        }
        Type::Look(id) => format!("(look {})", app.path(*id)),
        Type::Wrong => "wrong".into(),
        Type::Generic(id, at) => format!("(generic {}#{at})", app.path(*id)),
        Type::Open(at) => format!("(open #{at})"),
    }
}

/// Current and older stable type names (index 0 is always [`stable_type`]), expanding `was` on renamed `type` and `enum` declarations.
fn stable_type_variants(app: &App, ty: &Type) -> Vec<String> {
    let mut out = match ty {
        Type::Nil
        | Type::Int
        | Type::Num
        | Type::Bool
        | Type::Text
        | Type::Duration
        | Type::Time
        | Type::Date
        | Type::View
        | Type::Never
        | Type::Look(_)
        | Type::Wrong
        | Type::Generic(..)
        | Type::Open(_) => vec![stable_type(app, ty)],
        Type::List(of) => stable_type_variants(app, of)
            .into_iter()
            .map(|s| format!("[{s}]"))
            .collect(),
        Type::Map(k, v) => join_two(
            stable_type_variants(app, k),
            stable_type_variants(app, v),
            |a, b| format!("[{a}: {b}]"),
        ),
        Type::Maybe(of) => stable_type_variants(app, of)
            .into_iter()
            .map(|s| format!("{s}?"))
            .collect(),
        Type::OrError(of, err) => join_two(
            stable_type_variants(app, of),
            decl_paths(app, *err),
            |a, b| format!("({a}!{b})"),
        ),
        Type::Private(of) => stable_type_variants(app, of)
            .into_iter()
            .map(|s| format!("(private {s})"))
            .collect(),
        Type::Fn(inputs, result) => {
            let arg_lists = combine_lists(
                inputs
                    .iter()
                    .map(|t| stable_type_variants(app, t))
                    .collect(),
                ", ",
            );
            join_two(arg_lists, stable_type_variants(app, result), |a, r| {
                format!("(fn({a}) -> {r})")
            })
        }
        Type::Named(id, of) => {
            let names = decl_paths(app, *id);
            if of.is_empty() {
                names
            } else {
                let arg_lists = combine_lists(
                    of.iter().map(|t| stable_type_variants(app, t)).collect(),
                    ", ",
                );
                join_two(names, arg_lists, |n, a| format!("{n}<{a}>"))
            }
        }
    };
    out.truncate(MOST_OLD_NAMES);
    out
}

fn decl_paths(app: &App, id: Id) -> Vec<String> {
    let mut all = vec![app.path(id)];
    for old in &app.decls[id].was {
        if !all.contains(&old.name) {
            all.push(old.name.clone());
        }
    }
    all
}

fn join_two(
    left: Vec<String>,
    right: Vec<String>,
    f: impl Fn(&str, &str) -> String,
) -> Vec<String> {
    let mut out = Vec::with_capacity((left.len() * right.len()).min(MOST_OLD_NAMES));
    for a in &left {
        for b in &right {
            if out.len() >= MOST_OLD_NAMES {
                return out;
            }
            out.push(f(a, b));
        }
    }
    out
}

fn combine_lists(parts: Vec<Vec<String>>, sep: &str) -> Vec<String> {
    let mut acc = vec![String::new()];
    for (at, group) in parts.into_iter().enumerate() {
        let mut next = Vec::with_capacity((acc.len() * group.len()).min(MOST_OLD_NAMES));
        for prefix in &acc {
            for item in &group {
                if next.len() >= MOST_OLD_NAMES {
                    break;
                }
                if at == 0 {
                    next.push(item.clone());
                } else {
                    next.push(format!("{prefix}{sep}{item}"));
                }
            }
            if next.len() >= MOST_OLD_NAMES {
                break;
            }
        }
        acc = next;
    }
    acc
}

fn view_label(app: &App, view: Id, of: &[Type]) -> String {
    let name = &app.decls[view].name;
    if of.is_empty() {
        name.clone()
    } else {
        let args: Vec<String> = of.iter().map(|t| stable_type(app, t)).collect();
        format!("{name}<{}>", args.join(", "))
    }
}

fn view_labels(app: &App, view: Id, of: &[Type]) -> Vec<String> {
    let name = &app.decls[view].name;
    if of.is_empty() {
        vec![name.clone()]
    } else {
        combine_lists(
            of.iter().map(|t| stable_type_variants(app, t)).collect(),
            ", ",
        )
        .into_iter()
        .map(|args| format!("{name}<{args}>"))
        .collect()
    }
}

/// Adds a scope for each view (and each concrete type of a generic view), whose key is what tells it apart, and in it each `saved`
/// as if the file had it there.
pub(super) fn add_places(
    app: &mut App,
    language: usize,
    saved: AllSaved,
    mut keys: HashMap<(Id, Vec<Type>), Vec<KeyPart>>,
    mut restarts: ViewRestarts,
) {
    let is = |name: &str| {
        app.decls
            .iter()
            .position(|it| it.file == language && it.name == name)
    };
    let (Some(kept), Some(kept_for)) = (is("InView"), is("InViewFor")) else {
        return;
    };
    // Group locals by view.
    let mut by_view: BTreeMap<Id, Vec<(LocalId, LocalSaved)>> = BTreeMap::new();
    for ((view, local), it) in saved {
        by_view.entry(view).or_default().push((local, it));
    }
    // Order all concrete (view, of) deterministically so decl IDs and module bytes never depend on HashMap order.
    let mut all_uses: Vec<(Id, Vec<Type>)> = keys.keys().cloned().collect();
    all_uses.sort_by(|a, b| {
        a.0.cmp(&b.0)
            .then_with(|| view_label(app, a.0, &a.1).cmp(&view_label(app, b.0, &b.1)))
    });
    for (view, of) in all_uses {
        let Some(locals) = by_view.get(&view) else {
            continue;
        };
        let labels = view_labels(app, view, &of);
        let label = &labels[0];
        let view_name = app.decls[view].name.clone();
        let file = app.decls[view].file;
        let span = app.decls[view].span;
        let scope = app.decls[view].scope;
        let (DeclKind::Screen(function) | DeclKind::View(function) | DeclKind::Behavior(function)) =
            &app.decls[view].kind
        else {
            continue;
        };
        let view_keys = keys.remove(&(view, of.clone())).unwrap_or_default();
        let inputs: Vec<Input> = view_keys
            .iter()
            .map(|part| {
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
            })
            .collect();
        let file_name = app.files[file].name.clone();
        let place_was: Vec<Old> = labels[1..]
            .iter()
            .map(|old| Old {
                name: format!("{file_name}.{old} saved"),
                turn: None,
            })
            .collect();
        let place = Decl {
            file,
            name: format!("{label} saved"),
            span,
            public: false,
            doc: None,
            scope,
            member: false,
            was: place_was,
            kind: DeclKind::Scope {
                inputs: inputs.into(),
                within: scope,
            },
        };
        let place_id = app.decls.len();
        app.decls.push(place);
        let mut states = HashMap::new();
        let mut restart_map = HashMap::new();
        for (local, it) in locals {
            let filled_ty = if of.is_empty() {
                it.ty.clone()
            } else {
                it.ty.fill(view, &of)
            };
            let restart_info = restarts.remove(&(view, of.clone(), *local));
            let ty = match &restart_info {
                Some((for_ty, _)) => {
                    Type::Maybe(Type::named(kept_for, &[filled_ty, for_ty.clone()]).into())
                }
                None => Type::Maybe(Type::named(kept, &[filled_ty]).into()),
            };
            if let Some(info) = restart_info {
                restart_map.insert(*local, info);
            }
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
            let was = it
                .was
                .iter()
                .map(|old| Old {
                    name: old.clone(),
                    turn: None,
                })
                .collect();
            let id = app.decls.len();
            states.insert(*local, id);
            let state = Decl {
                file,
                name: format!("{view_name}.{}", it.name),
                span: it.span,
                public: false,
                doc: None,
                scope: Some(place_id),
                member: true,
                was,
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
        app.in_views.insert(
            (view, of.into()),
            InView {
                place: place_id,
                keys: view_keys,
                states,
                restart: restart_map,
            },
        );
    }
}
