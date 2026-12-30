//! What the files of an app say about Android: the parts that they need, and the names that they write.

use crate::check::PART;
use crate::error::Span;
use crate::made::each_value;
use crate::typed::*;

/// A text that stands in a file as it is.
pub struct Said<'t> {
    pub text: &'t str,
    /// The file that has it.
    pub file: usize,
    /// The one that says what this file needs.
    pub home: usize,
    pub span: Span,
}

/// Whether an effect of the app wants to know which parts of Android a file uses.
pub fn asks_for_parts(app: &App) -> bool {
    app.decls.iter().any(is_asking)
}

fn is_asking(decl: &Decl) -> bool {
    matches!(&decl.kind, DeclKind::Effect { inputs, .. } if inputs.first().is_some_and(|it| it.name == PART))
}

/// Each `needs Os("android.webkit")`, for an effect that asks for a `part`.
pub fn parts_needed(app: &App) -> Vec<Said<'_>> {
    let all = app.decls.iter().filter_map(|decl| {
        let DeclKind::Needs { effect, inputs } = &decl.kind else {
            return None;
        };
        let DeclKind::Effect { inputs: asks, .. } = &app.decls[*effect].kind else {
            return None;
        };
        let value = inputs.first()?.as_ref()?.block.value.as_ref()?;
        (asks.first()?.name == PART).then_some(())?;
        Some(said(app, decl.file, written(value)?, value.span))
    });
    all.collect()
}

/// Every text of the app that is written as a whole. What only a test has isn't one of them, because no phone gets it.
pub fn texts_said(app: &App) -> Vec<Said<'_>> {
    let mut all = vec![];
    for decl in &app.decls {
        let skip = matches!(decl.kind, DeclKind::Test(_) | DeclKind::Always(_));
        if skip || app.files[decl.file].from == From::Language {
            continue;
        }
        each_value(decl, &mut |value| {
            if let Some(text) = written(value) {
                all.push(said(app, decl.file, text, value.span));
            }
        });
    }
    all
}

/// What the app fills in of Android: a `Listener` that belongs to an effect that asks for a `part`.
pub struct Filled<'t> {
    /// Its `type`. None when it isn't written as a whole text.
    pub class: Option<&'t str>,
    /// The interfaces that it has besides. None when not all of them are written like that.
    pub also: Option<Vec<&'t str>>,
    /// What the constructor gets: the names of the cases that are written there, such as `Whole`, and None for what only the phone knows. None for
    /// all of it when nobody can count them.
    pub with: Option<Vec<Option<&'t str>>>,
    /// Where its `type` is written, without a text.
    pub place: Said<'t>,
    pub also_at: Span,
    pub with_at: Span,
}

/// Each `Listener` that the files of the app write.
pub fn filled_in(app: &App) -> Vec<Filled<'_>> {
    let is_listener = |id: Id| {
        let decl = &app.decls[id];
        let asks = |it: &Decl| it.file == decl.file && is_asking(it);
        let DeclKind::Record { fields, .. } = &decl.kind else {
            return None;
        };
        (decl.name == LISTENER && app.decls.iter().any(asks)).then_some(fields)
    };
    let mut all = vec![];
    for decl in &app.decls {
        if matches!(decl.kind, DeclKind::Test(_) | DeclKind::Always(_)) {
            continue;
        }
        each_value(decl, &mut |value| {
            let ExprKind::Record { of, fields, from } = &value.kind else {
                return;
            };
            let Some(names) = is_listener(*of) else {
                return;
            };
            let given = |name: &str| {
                let given = fields.iter().find(|it| names[it.0].name == name);
                given.map(|it| &it.1)
            };
            let (class, also, with) = (given("type"), given("also"), given("with"));
            // A copy with another name fills in the same.
            if class.is_none() && also.is_none() && with.is_none() {
                return;
            }
            let at = |it: Option<&Expr>| it.map_or(value.span, |it| it.span);
            let copied = from.is_some();
            all.push(Filled {
                class: class.and_then(written),
                also: listed(also, copied).and_then(|all| all.iter().map(written).collect()),
                with: listed(with, copied)
                    .map(|all| all.iter().map(|it| case_of(app, it)).collect()),
                place: said(app, decl.file, "", at(class)),
                also_at: at(also),
                with_at: at(with),
            });
        });
    }
    all
}

/// The values of a list that is written there, and none when nobody gave one. What the first one has, a copy doesn't show.
fn listed(it: Option<&Expr>, copied: bool) -> Option<&[Expr]> {
    match it.map(|it| &it.kind) {
        Some(ExprKind::List(all)) => Some(all),
        None if !copied => Some(&[]),
        _ => None,
    }
}

/// `Whole` of `.Whole(1)`
fn case_of<'t>(app: &'t App, it: &Expr) -> Option<&'t str> {
    let (ExprKind::Case { case, .. }, Type::Named(id, _)) = (&it.kind, &it.ty) else {
        return None;
    };
    match &app.decls[*id].kind {
        DeclKind::Enum { cases, .. } => cases.get(*case).map(|it| &*it.name),
        _ => None,
    }
}

/// The type in the file of such an effect that says what Android calls.
const LISTENER: &str = "Listener";

fn said<'t>(app: &App, file: usize, text: &'t str, span: Span) -> Said<'t> {
    let home = app.files[file].home;
    Said {
        text,
        file,
        home,
        span,
    }
}
