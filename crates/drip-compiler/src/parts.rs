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

/// What the app fills in of Android: the `type` of each `Listener` that belongs to an effect that asks for a `part`. None for one that isn't
/// written as a whole text. The place is always there.
pub fn filled_in(app: &App) -> Vec<(Option<&str>, Said<'_>)> {
    let is_listener = |id: Id| {
        let decl = &app.decls[id];
        let DeclKind::Record { fields, .. } = &decl.kind else {
            return None;
        };
        let asks = |it: &Decl| it.file == decl.file && is_asking(it);
        let good = decl.name == LISTENER && app.decls.iter().any(asks);
        good.then(|| fields.iter().position(|it| it.name == "type"))?
    };
    let mut all = vec![];
    for decl in &app.decls {
        if matches!(decl.kind, DeclKind::Test(_) | DeclKind::Always(_)) {
            continue;
        }
        each_value(decl, &mut |value| {
            let ExprKind::Record { of, fields, .. } = &value.kind else {
                return;
            };
            let Some(at) = is_listener(*of) else {
                return;
            };
            if let Some((_, class)) = fields.iter().find(|it| it.0 == at) {
                all.push((written(class), said(app, decl.file, "", class.span)));
            }
        });
    }
    all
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
