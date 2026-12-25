//! Checks of the screen from plugins: a `pub fn` that takes the parts of a screen and gives what to warn about. It runs only for
//! `drip check --ui`, in the same way as what is `checked by` a function.

use crate::build::build_fast;
use crate::check::{Seen, Source, Written, check_helper};
use crate::made::{Runs, Stopped, names_for, quoted, used_by};
use crate::typed::*;
use drip_code::border::Value;

/// What a check gets of a part, as `ScreenPart` in the file of the language says it.
pub struct ScreenPart {
    pub kind: String,
    pub text: String,
    pub label: String,
    /// x, y, width and height.
    pub place: [i32; 4],
    pub depth: usize,
    pub taps: bool,
    pub ink: Option<u32>,
    pub fill: Option<u32>,
    pub letters: f64,
}

/// What a check said about a part of a screen.
pub struct ScreenWarning {
    /// Which part it's about.
    pub part: usize,
    pub code: i64,
    pub message: String,
    pub fix: Option<String>,
}

/// What a check said about each screen, or why it stopped.
pub type Checked = Result<Vec<Vec<ScreenWarning>>, Stopped>;

/// The checks of the plugins and of the app itself.
pub fn screen_checks(app: &App) -> Vec<Id> {
    let is = |ty: &Type, name: &str| match ty {
        Type::List(of) => matches!(&**of, Type::Named(id, _) if {
            let decl = &app.decls[*id];
            decl.name == name && app.files[decl.file].from == From::Language
        }),
        _ => false,
    };
    let checks = app.decls.iter().enumerate().filter(|(_, decl)| {
        let DeclKind::Fn(function) = &decl.kind else {
            return false;
        };
        let takes = matches!(&*function.inputs, [one] if is(&one.ty, "ScreenPart"));
        decl.public && takes && is(&function.result, "ScreenWarning")
    });
    checks.map(|it| it.0).collect()
}

/// Asks one of them about all screens. It gets no name of a file, and nothing private is in a part.
pub fn check_screens(
    app: &App,
    sources: &[Source],
    made: &[Written],
    by: Id,
    screens: &[Vec<ScreenPart>],
    run: Runs,
) -> Checked {
    let stopped = |why: &str| Stopped {
        why: why.into(),
        place: None,
    };
    let home = app.decls[by].file;
    let module = sources[home].name;
    let files = used_by(sources, home);
    let name = &app.decls[by].name;
    let mut text = String::new();
    for (at, screen) in screens.iter().enumerate() {
        let parts: Vec<String> = screen.iter().map(written).collect();
        text += &format!(
            "fn check_{at}() -> [ScreenWarning] {{\n  return {module}.{name}([{}])\n}}\n",
            parts.join(", ")
        );
    }
    let alone = files.iter().position(|&at| at == home);
    let mut around = vec![Written {
        name: "check".into(),
        text,
        home: None,
        sees: vec![Seen {
            module: module.to_string(),
            name: name.clone(),
            file: alone.expect("it's the first of them"),
        }],
        of: String::new(),
        used_as: vec![],
    }];
    around.extend(names_for(&files, sources.len(), made));
    let own: Vec<Source> = files.iter().map(|&at| sources[at]).collect();
    let checked = check_helper(&own, &around);
    let Some(helper) = &checked.app else {
        let why = checked.errors.iter().find(|it| !it.warning);
        return Err(stopped(why.map_or("it can't run", |it| &it.message)));
    };
    let decls = helper.decls.iter().enumerate();
    let starts: Vec<Id> = decls
        .filter(|(_, it)| it.file == files.len() && it.name.starts_with("check_"))
        .map(|it| it.0)
        .collect();
    let built = build_fast(helper, &starts)
        .map_err(|errors| stopped(errors.first().map_or("it can't run", |it| &it.message)))?;
    let mut all = vec![];
    for start in &built.runs {
        let given = run(&built, &start.start)?;
        let [Value::List(warnings)] = &given[..] else {
            return Err(stopped("it gave no list"));
        };
        let warnings = warnings.iter().map(said).collect::<Option<Vec<_>>>();
        all.push(warnings.ok_or(stopped("it gave something else than a warning"))?);
    }
    Ok(all)
}

fn written(it: &ScreenPart) -> String {
    let color = |it: Option<u32>| it.map_or("nil".into(), |it| format!("#{:06X}", it & 0xff_ffff));
    let [x, y, width, height] = it.place;
    let below = |it: i32| {
        if it < 0 {
            format!("(0 - {})", -it)
        } else {
            it.to_string()
        }
    };
    format!(
        "ScreenPart {{ kind: {}, text: {}, label: {}, x: {}, y: {}, width: {width}, height: {height}, depth: {}, taps: {}, ink: {}, fill: {}, letters: {:?} }}",
        quoted(&it.kind),
        quoted(&it.text),
        quoted(&it.label),
        below(x),
        below(y),
        it.depth,
        it.taps,
        color(it.ink),
        color(it.fill),
        it.letters
    )
}

fn said(one: &Value) -> Option<ScreenWarning> {
    let Value::Record(fields) = one else {
        return None;
    };
    let [
        Value::Int(part),
        Value::Int(code),
        Value::Text(message),
        fix,
    ] = &fields[..]
    else {
        return None;
    };
    Some(ScreenWarning {
        part: usize::try_from(*part).ok()?,
        code: *code,
        message: message.clone(),
        fix: match fix {
            Value::Text(fix) => Some(fix.clone()),
            _ => None,
        },
    })
}
