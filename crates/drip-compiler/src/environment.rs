//! Build-time environment names (`env` and `test env`) and `.env` parsing.
//! Values never appear in diagnostics, logs, JSON or reports.

use crate::tree::{Expr, ExprKind, ItemKind, Name, Piece, Ty, TyKind, Unary};
use crate::{Error, Note, Read, Source, Span, read_once};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

/// Largest decoded value allowed for an environment entry.
const MAX_BYTES: usize = 64 * 1024;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Mode {
    /// Normal build/check/run/release: process environment wins over `.env`, then defaults.
    #[default]
    Build,
    /// Test mode: only `test env` and declared defaults. Never reads process environment or `.env`.
    Test,
}

#[derive(Clone, Debug)]
pub enum DotEnv {
    Text(String),
    InvalidUtf8,
    Unreadable(String),
}

#[derive(Clone, Debug, Default)]
pub struct Inputs {
    pub mode: Mode,
    /// Process environment entries. `None` marks a non-UTF-8 value.
    pub process: BTreeMap<String, Option<String>>,
    /// Contents of `.env` beside `app.drip`, if present.
    pub dotenv: Option<DotEnv>,
    /// Promote `W09` (missing optional env) to an error.
    pub deny_missing: bool,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct DotEnvError {
    pub line: Option<usize>,
    pub reason: String,
}

impl std::fmt::Display for DotEnvError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.line {
            Some(line) => write!(f, ".env:{line}: {}", self.reason),
            None => write!(f, ".env: {}", self.reason),
        }
    }
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Origin {
    Environment,
    DotEnv(usize),
    Default,
    Test,
    MissingOptional,
    Missing,
    InvalidEnvironment,
    InvalidDotEnv(usize),
}

impl std::fmt::Display for Origin {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Origin::Environment => write!(f, "environment"),
            Origin::DotEnv(line) => write!(f, ".env:{line}"),
            Origin::Default => write!(f, "default"),
            Origin::Test => write!(f, "test env"),
            Origin::MissingOptional => write!(f, "missing (nil)"),
            Origin::Missing => write!(f, "missing"),
            Origin::InvalidEnvironment => write!(f, "invalid (environment)"),
            Origin::InvalidDotEnv(line) => write!(f, "invalid (.env:{line})"),
        }
    }
}

#[derive(Clone, Debug)]
pub struct Entry {
    pub file: usize,
    pub span: Span,
    pub name: String,
    pub ty: String,
    pub optional: bool,
    pub has_default: bool,
    pub doc: Option<String>,
    pub origin: Origin,
    /// Canonical typed value kept private to this module so callers can only hash it.
    canonical: Option<String>,
}

impl Entry {
    /// Whether this entry resolved to a concrete non-nil value.
    pub fn is_present(&self) -> bool {
        self.canonical.is_some()
    }

    /// Computes a salted fingerprint without exposing the raw value to callers.
    pub fn fingerprint(
        &self,
        salt: &[u8],
        hash: impl FnOnce(&[u8]) -> [u8; 32],
    ) -> Option<[u8; 32]> {
        let canonical = self.canonical.as_deref()?;
        let mut bytes = Vec::with_capacity(salt.len() + self.name.len() + canonical.len() + 2);
        bytes.extend_from_slice(salt);
        bytes.push(0);
        bytes.extend_from_slice(self.name.as_bytes());
        bytes.push(0);
        bytes.extend_from_slice(canonical.as_bytes());
        Some(hash(&bytes))
    }
}

thread_local! {
    static INPUTS: RefCell<Option<Inputs>> = const { RefCell::new(None) };
}

/// Runs `work` with the given environment inputs scoped to this thread.
pub fn with_inputs<R>(inputs: Inputs, work: impl FnOnce() -> R) -> R {
    struct Guard(Option<Inputs>);
    impl Drop for Guard {
        fn drop(&mut self) {
            INPUTS.with(|cell| *cell.borrow_mut() = self.0.take());
        }
    }
    let previous = INPUTS.with(|cell| cell.borrow_mut().replace(inputs));
    let _guard = Guard(previous);
    work()
}

fn current_inputs() -> Inputs {
    INPUTS.with(|cell| cell.borrow().clone().unwrap_or_default())
}

/// Parses `.env` text. Errors carry line numbers alone, never values.
pub fn parse_dotenv(text: &str) -> Result<BTreeMap<String, (usize, String)>, Vec<DotEnvError>> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut map = BTreeMap::new();
    let mut errors = vec![];
    for (index, raw_line) in text.split('\n').enumerate() {
        let line_no = index + 1;
        let line = raw_line.strip_suffix('\r').unwrap_or(raw_line);
        if line.trim().is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((name, raw)) = line.split_once('=') else {
            errors.push(DotEnvError {
                line: Some(line_no),
                reason: "expected NAME=value".into(),
            });
            continue;
        };
        if !is_ascii_ident(name) {
            errors.push(DotEnvError {
                line: Some(line_no),
                reason: "invalid name".into(),
            });
            continue;
        }
        if map.contains_key(name) {
            errors.push(DotEnvError {
                line: Some(line_no),
                reason: "duplicate name".into(),
            });
            continue;
        }
        let mut decoded = String::with_capacity(raw.len());
        let mut chars = raw.chars();
        let mut bad_escape = false;
        while let Some(c) = chars.next() {
            if c == '\\' {
                match chars.next() {
                    Some('\\') => decoded.push('\\'),
                    Some('n') => decoded.push('\n'),
                    _ => {
                        bad_escape = true;
                        break;
                    }
                }
            } else {
                decoded.push(c);
            }
        }
        if bad_escape {
            errors.push(DotEnvError {
                line: Some(line_no),
                reason: "unknown escape".into(),
            });
            continue;
        }
        if decoded.len() > MAX_BYTES {
            errors.push(DotEnvError {
                line: Some(line_no),
                reason: "value exceeds 64 KB".into(),
            });
            continue;
        }
        map.insert(name.to_string(), (line_no, decoded));
    }
    if errors.is_empty() {
        Ok(map)
    } else {
        Err(errors)
    }
}

fn is_ascii_ident(name: &str) -> bool {
    let mut bytes = name.bytes();
    let Some(first) = bytes.next() else {
        return false;
    };
    (first.is_ascii_alphabetic() || first == b'_')
        && bytes.all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

fn looks_secret(name: &str) -> bool {
    let upper = name.to_ascii_uppercase();
    ["SECRET", "TOKEN", "PASSWORD", "PRIVATE"]
        .iter()
        .any(|word| upper.contains(word))
}

#[derive(Clone, Debug)]
enum EnvKind {
    Text,
    Int,
    Num,
    Bool,
    Enum { name: String, cases: Vec<String> },
}

#[derive(Clone, Debug)]
enum Parsed {
    Nil,
    Text(String),
    Int(i64),
    Num(f64),
    Bool(bool),
    Case(String),
}

impl Parsed {
    fn to_expr(&self, span: Span) -> Expr {
        let kind = match self {
            Parsed::Nil => ExprKind::Nil,
            Parsed::Text(s) => ExprKind::Text(vec![Piece::Text(s.clone())]),
            Parsed::Int(n) => ExprKind::Int(*n),
            Parsed::Num(f) => ExprKind::Num(*f),
            Parsed::Bool(b) => ExprKind::Bool(*b),
            Parsed::Case(case) => ExprKind::Dot(Name {
                text: case.clone(),
                span,
            }),
        };
        Expr { kind, span }
    }

    fn canonical(&self) -> Option<String> {
        match self {
            Parsed::Nil => None,
            Parsed::Text(s) => Some(format!("text:{s}")),
            Parsed::Int(n) => Some(format!("int:{n}")),
            Parsed::Num(f) => {
                // Normalize -0.0 so hashes match Drip numeric equality.
                let f = if *f == 0.0 { 0.0 } else { *f };
                Some(format!("num:{:016x}", f.to_bits()))
            }
            Parsed::Bool(b) => Some(format!("bool:{b}")),
            Parsed::Case(c) => Some(format!("case:{c}")),
        }
    }
}

fn placeholder(kind: &EnvKind, optional: bool, span: Span) -> Expr {
    if optional {
        return Expr {
            kind: ExprKind::Nil,
            span,
        };
    }
    let expr_kind = match kind {
        EnvKind::Text => ExprKind::Text(vec![Piece::Text(String::new())]),
        EnvKind::Int => ExprKind::Int(0),
        EnvKind::Num => ExprKind::Num(0.0),
        EnvKind::Bool => ExprKind::Bool(false),
        EnvKind::Enum { cases, .. } => match cases.first() {
            Some(first) => ExprKind::Dot(Name {
                text: first.clone(),
                span,
            }),
            None => ExprKind::Nil,
        },
    };
    Expr {
        kind: expr_kind,
        span,
    }
}

fn parse_raw(kind: &EnvKind, raw: &str) -> Result<Parsed, String> {
    match kind {
        EnvKind::Text => Ok(Parsed::Text(raw.to_string())),
        EnvKind::Int => raw
            .parse::<i64>()
            .map(Parsed::Int)
            .map_err(|_| "give a whole number".into()),
        EnvKind::Num => raw
            .parse::<f64>()
            .ok()
            .filter(|f| f.is_finite())
            .map(Parsed::Num)
            .ok_or_else(|| "give a finite number".into()),
        EnvKind::Bool => match raw {
            "true" => Ok(Parsed::Bool(true)),
            "false" => Ok(Parsed::Bool(false)),
            _ => Err("give `true` or `false`".into()),
        },
        EnvKind::Enum { cases, .. } => {
            if cases.iter().any(|c| c == raw) {
                Ok(Parsed::Case(raw.to_string()))
            } else {
                Err(format!("choose one of: {}", cases.join(", ")))
            }
        }
    }
}

fn parse_literal(kind: &EnvKind, optional: bool, expr: &Expr) -> Option<Parsed> {
    if optional && matches!(expr.kind, ExprKind::Nil) {
        return Some(Parsed::Nil);
    }
    match (kind, &expr.kind) {
        (EnvKind::Text, ExprKind::Text(parts)) => {
            let mut text = String::new();
            for part in parts {
                let Piece::Text(s) = part else {
                    return None;
                };
                text.push_str(s);
            }
            Some(Parsed::Text(text))
        }
        (EnvKind::Int, ExprKind::Int(n)) => Some(Parsed::Int(*n)),
        (EnvKind::Int, ExprKind::Unary(Unary::Minus, inner)) => match inner.kind {
            ExprKind::Int(n) => n.checked_neg().map(Parsed::Int),
            _ => None,
        },
        (EnvKind::Num, ExprKind::Num(f)) if f.is_finite() => Some(Parsed::Num(*f)),
        (EnvKind::Num, ExprKind::Int(n)) => Some(Parsed::Num(*n as f64)),
        (EnvKind::Num, ExprKind::Unary(Unary::Minus, inner)) => match inner.kind {
            ExprKind::Num(f) if f.is_finite() => Some(Parsed::Num(-f)),
            ExprKind::Int(n) => Some(Parsed::Num(-(n as f64))),
            _ => None,
        },
        (EnvKind::Bool, ExprKind::Bool(b)) => Some(Parsed::Bool(*b)),
        (EnvKind::Enum { cases, .. }, ExprKind::Dot(case))
            if cases.iter().any(|c| c == &case.text) =>
        {
            Some(Parsed::Case(case.text.clone()))
        }
        (EnvKind::Enum { cases, .. }, ExprKind::Member { name: case, .. })
            if cases.iter().any(|c| c == &case.text) =>
        {
            Some(Parsed::Case(case.text.clone()))
        }
        _ => None,
    }
}

fn classify_type(
    ty: &Ty,
    file: usize,
    sources: &[Source],
    trees: &[Rc<Read>],
) -> Result<(EnvKind, bool), &'static str> {
    let mut optional = false;
    let mut current = ty;
    loop {
        match &current.kind {
            TyKind::Private(_) => return Err("private"),
            TyKind::Maybe(inner) => {
                if optional {
                    return Err("unsupported");
                }
                optional = true;
                current = inner;
            }
            _ => break,
        }
    }
    let TyKind::Named { path, of } = &current.kind else {
        return Err("unsupported");
    };
    if !of.is_empty() {
        return Err("unsupported");
    }
    match path.names.as_slice() {
        [name] => match name.text.as_str() {
            "text" => Ok((EnvKind::Text, optional)),
            "int" => Ok((EnvKind::Int, optional)),
            "num" => Ok((EnvKind::Num, optional)),
            "bool" => Ok((EnvKind::Bool, optional)),
            other => find_plain_enum(file, other, false, trees)
                .map(|cases| {
                    (
                        EnvKind::Enum {
                            name: other.to_string(),
                            cases,
                        },
                        optional,
                    )
                })
                .ok_or("unsupported"),
        },
        [owner, name] => {
            let Some(other_file) = sources.iter().position(|s| s.name == owner.text) else {
                return Err("unsupported");
            };
            find_plain_enum(other_file, &name.text, other_file != file, trees)
                .map(|cases| {
                    (
                        EnvKind::Enum {
                            name: format!("{}.{}", owner.text, name.text),
                            cases,
                        },
                        optional,
                    )
                })
                .ok_or("unsupported")
        }
        _ => Err("unsupported"),
    }
}

fn find_plain_enum(
    file: usize,
    name: &str,
    need_pub: bool,
    trees: &[Rc<Read>],
) -> Option<Vec<String>> {
    let read = trees.get(file)?;
    for item in &read.file.items {
        if need_pub && !item.public {
            continue;
        }
        if let ItemKind::Enum(en) = &item.kind
            && en.name.text == name
        {
            if !en.generics.is_empty() || en.cases.iter().any(|c| !c.values.is_empty()) {
                return None;
            }
            return Some(en.cases.iter().map(|c| c.name.text.clone()).collect());
        }
    }
    None
}

fn kind_name(kind: &EnvKind) -> &str {
    match kind {
        EnvKind::Text => "text",
        EnvKind::Int => "int",
        EnvKind::Num => "num",
        EnvKind::Bool => "bool",
        EnvKind::Enum { name, .. } => name.as_str(),
    }
}

fn err(file: usize, span: Span, code: &'static str, message: String, fix: String) -> Error {
    Error {
        file,
        span,
        code: code.into(),
        warning: false,
        message,
        fix: Some(fix),
        ..Error::default()
    }
}

struct Declared {
    file: usize,
    item_idx: usize,
    span: Span,
    name: String,
    ty_str: String,
    kind: Option<EnvKind>,
    optional: bool,
    has_default: bool,
    doc: Option<String>,
    default_canonical: Option<String>,
}

struct Resolved {
    entries: Vec<Entry>,
    dotenv_errors: Vec<DotEnvError>,
    errors: Vec<Error>,
    replacements: Vec<(usize, usize, Expr)>,
}

fn resolve(sources: &[Source], trees: &[Rc<Read>], inputs: &Inputs) -> Resolved {
    let has_any = trees.iter().take(sources.len()).any(|read| {
        read.file.items.iter().any(|item| match &item.kind {
            ItemKind::Env { .. } | ItemKind::TestEnv(..) => true,
            ItemKind::Scope(scope) => scope
                .items
                .iter()
                .any(|it| matches!(it.kind, ItemKind::Env { .. } | ItemKind::TestEnv(..))),
            _ => false,
        })
    });
    if !has_any {
        return Resolved {
            entries: vec![],
            dotenv_errors: vec![],
            errors: vec![],
            replacements: vec![],
        };
    }

    let mut errors = vec![];
    let mut dotenv_errors = vec![];
    let mut dotenv_map = BTreeMap::new();

    if inputs.mode == Mode::Build
        && let Some(dotenv) = &inputs.dotenv
    {
        match dotenv {
            DotEnv::InvalidUtf8 => {
                let e = DotEnvError {
                    line: None,
                    reason: "not valid UTF-8".into(),
                };
                errors.push(err(
                    0,
                    Span::default(),
                    "E098",
                    e.to_string(),
                    "save `.env` as UTF-8".into(),
                ));
                dotenv_errors.push(e);
            }
            DotEnv::Unreadable(msg) => {
                let e = DotEnvError {
                    line: None,
                    reason: format!("could not read ({msg})"),
                };
                errors.push(err(
                    0,
                    Span::default(),
                    "E098",
                    e.to_string(),
                    "make `.env` a readable file".into(),
                ));
                dotenv_errors.push(e);
            }
            DotEnv::Text(text) => match parse_dotenv(text) {
                Ok(map) => dotenv_map = map,
                Err(list) => {
                    for e in &list {
                        errors.push(err(
                            0,
                            Span::default(),
                            "E098",
                            e.to_string(),
                            "fix this line in `.env`".into(),
                        ));
                    }
                    dotenv_errors = list;
                }
            },
        }
    }

    let mut declared: Vec<Declared> = vec![];
    let mut by_name: BTreeMap<String, usize> = BTreeMap::new();

    for (file, source) in sources.iter().enumerate() {
        let allowed = !source.plugin && source.name == "app";
        for (item_idx, item) in trees[file].file.items.iter().enumerate() {
            if let ItemKind::Scope(scope) = &item.kind {
                for inner in &scope.items {
                    if matches!(inner.kind, ItemKind::Env { .. }) {
                        errors.push(err(
                            file,
                            inner.span,
                            "E098",
                            "An environment name belongs at the top of app.drip".into(),
                            "move this line outside the scope".into(),
                        ));
                    }
                }
                continue;
            }
            let ItemKind::Env {
                binding,
                has_default,
            } = &item.kind
            else {
                continue;
            };
            let name = &binding.names[0];
            if !allowed {
                let fix = if source.plugin {
                    "use `pub settings { .. }` in a plugin".into()
                } else {
                    "move this line into app.drip".into()
                };
                errors.push(err(
                    file,
                    item.span,
                    "E098",
                    "Only app.drip declares environment names".into(),
                    fix,
                ));
            }
            if let Some(&prev_idx) = by_name.get(&name.text) {
                let prev = &declared[prev_idx];
                let mut e = err(
                    file,
                    name.span,
                    "E098",
                    format!("Environment name `{}` is declared twice", name.text),
                    "keep only one declaration".into(),
                );
                e.notes.push(Note {
                    file: prev.file,
                    span: prev.span,
                    message: "first declared here".into(),
                });
                errors.push(e);
                continue;
            }
            if looks_secret(&name.text) {
                errors.push(Error {
                    file,
                    span: name.span,
                    code: "W10".into(),
                    warning: true,
                    message: format!(
                        "`{}` looks like a secret, and every environment value is readable in the APK",
                        name.text
                    ),
                    fix: Some("keep secrets on a server, not in app build values".into()),
                    ..Error::default()
                });
            }
            let ty = binding.ty.as_ref().expect("env always has a type");
            let ty_str = source.text[ty.span.start..ty.span.end].trim().to_string();
            let (kind, optional) = match classify_type(ty, file, sources, trees) {
                Ok((k, opt)) => (Some(k), opt),
                Err("private") => {
                    errors.push(err(
                        file,
                        ty.span,
                        "E098",
                        "An environment value in an app is public".into(),
                        "keep secrets on a server".into(),
                    ));
                    (None, false)
                }
                Err(_) => {
                    errors.push(err(
                        file,
                        ty.span,
                        "E098",
                        format!(
                            "Environment name `{}` can't have type `{ty_str}`",
                            name.text
                        ),
                        "use `text`, `int`, `num`, `bool`, a plain enum, or `?` after one".into(),
                    ));
                    (None, false)
                }
            };
            let default_canonical = if *has_default {
                kind.as_ref()
                    .and_then(|k| parse_literal(k, optional, &binding.value))
                    .and_then(|p| p.canonical())
            } else {
                None
            };
            let idx = declared.len();
            by_name.insert(name.text.clone(), idx);
            declared.push(Declared {
                file,
                item_idx,
                span: name.span,
                name: name.text.clone(),
                ty_str,
                kind,
                optional,
                has_default: *has_default,
                doc: item.doc.clone(),
                default_canonical,
            });
        }
    }

    // Collect and validate `test env` items across all non-plugin files.
    let mut test_values: BTreeMap<usize, (usize, Span, Option<Parsed>)> = BTreeMap::new();
    for (file, source) in sources.iter().enumerate() {
        for item in &trees[file].file.items {
            let ItemKind::TestEnv(name, expr) = &item.kind else {
                continue;
            };
            if source.plugin {
                errors.push(err(
                    file,
                    item.span,
                    "E098",
                    "Only the app sets test environment values".into(),
                    "move this line to a test file of the app".into(),
                ));
                continue;
            }
            let Some(&decl_idx) = by_name.get(&name.text) else {
                let near = crate::check::closest(&name.text, by_name.keys().map(String::as_str));
                let fix = near.map_or_else(
                    || format!("declare `env {}: text` in app.drip", name.text),
                    |n| format!("write `test env {n} = ...`"),
                );
                errors.push(err(
                    file,
                    name.span,
                    "E098",
                    format!("Unknown environment name `{}`", name.text),
                    fix,
                ));
                continue;
            };
            if let Some(&(first_file, first_span, _)) = test_values.get(&decl_idx) {
                let mut e = err(
                    file,
                    name.span,
                    "E098",
                    format!("`test env {}` is set twice", name.text),
                    "keep only one test value".into(),
                );
                e.notes.push(Note {
                    file: first_file,
                    span: first_span,
                    message: "first set here".into(),
                });
                errors.push(e);
                continue;
            }
            let decl = &declared[decl_idx];
            let parsed = if let Some(kind) = &decl.kind {
                match parse_literal(kind, decl.optional, expr) {
                    Some(val) => Some(val),
                    None => {
                        errors.push(err(
                            file,
                            expr.span,
                            "E098",
                            format!(
                                "`test env {}` must be a literal of type `{}`",
                                name.text, decl.ty_str
                            ),
                            format!("give a literal of type `{}`", decl.ty_str),
                        ));
                        None
                    }
                }
            } else {
                None
            };
            test_values.insert(decl_idx, (file, name.span, parsed));
        }
    }

    let mut entries = Vec::with_capacity(declared.len());
    let mut replacements = vec![];

    for (idx, decl) in declared.iter().enumerate() {
        let Some(kind) = &decl.kind else {
            entries.push(Entry {
                file: decl.file,
                span: decl.span,
                name: decl.name.clone(),
                ty: decl.ty_str.clone(),
                optional: decl.optional,
                has_default: decl.has_default,
                doc: decl.doc.clone(),
                origin: Origin::Missing,
                canonical: None,
            });
            continue;
        };

        let (origin, replacement, canonical) = match inputs.mode {
            Mode::Test => {
                if let Some((_, _, parsed)) = test_values.get(&idx) {
                    match parsed {
                        Some(val) => (Origin::Test, Some(val.to_expr(decl.span)), val.canonical()),
                        None => (
                            Origin::Test,
                            Some(placeholder(kind, decl.optional, decl.span)),
                            None,
                        ),
                    }
                } else if decl.has_default {
                    (Origin::Default, None, decl.default_canonical.clone())
                } else if decl.optional {
                    errors.push(Error {
                        file: decl.file,
                        span: decl.span,
                        code: "W09".into(),
                        warning: !inputs.deny_missing,
                        message: format!(
                            "Optional environment name `{}` is not set and will be `nil`",
                            decl.name
                        ),
                        fix: Some(format!(
                            "write `test env {} = ...`, or add a default",
                            decl.name
                        )),
                        ..Error::default()
                    });
                    (
                        Origin::MissingOptional,
                        Some(Expr {
                            kind: ExprKind::Nil,
                            span: decl.span,
                        }),
                        None,
                    )
                } else {
                    errors.push(err(
                        decl.file,
                        decl.span,
                        "E098",
                        format!("Missing test environment name `{}`", decl.name),
                        format!("write `test env {} = ...` in a test file", decl.name),
                    ));
                    (
                        Origin::Missing,
                        Some(placeholder(kind, false, decl.span)),
                        None,
                    )
                }
            }
            Mode::Build => {
                // Process names win, even when empty. Empty means missing.
                enum SourceVal<'a> {
                    FromEnv(&'a str),
                    FromDotEnv(usize, &'a str),
                    EnvNonUtf8,
                    EnvTooLong,
                    Absent,
                }
                let raw = match inputs.process.get(&decl.name) {
                    Some(None) => SourceVal::EnvNonUtf8,
                    Some(Some(val)) if val.is_empty() => SourceVal::Absent,
                    Some(Some(val)) if val.len() > MAX_BYTES => SourceVal::EnvTooLong,
                    Some(Some(val)) => SourceVal::FromEnv(val),
                    None => match dotenv_map.get(&decl.name) {
                        Some((line, val)) if !val.is_empty() => SourceVal::FromDotEnv(*line, val),
                        _ => SourceVal::Absent,
                    },
                };
                match raw {
                    SourceVal::EnvNonUtf8 => {
                        errors.push(err(
                            decl.file,
                            decl.span,
                            "E098",
                            format!("Environment name `{}` is not valid UTF-8", decl.name),
                            format!("set `{}` to valid UTF-8 text", decl.name),
                        ));
                        (
                            Origin::InvalidEnvironment,
                            Some(placeholder(kind, decl.optional, decl.span)),
                            None,
                        )
                    }
                    SourceVal::EnvTooLong => {
                        errors.push(err(
                            decl.file,
                            decl.span,
                            "E098",
                            format!("Environment name `{}` exceeds 64 KB", decl.name),
                            format!("shorten `{}` to at most 64 KB", decl.name),
                        ));
                        (
                            Origin::InvalidEnvironment,
                            Some(placeholder(kind, decl.optional, decl.span)),
                            None,
                        )
                    }
                    SourceVal::FromEnv(val) => match parse_raw(kind, val) {
                        Ok(parsed) => (
                            Origin::Environment,
                            Some(parsed.to_expr(decl.span)),
                            parsed.canonical(),
                        ),
                        Err(fix) => {
                            errors.push(err(
                                decl.file,
                                decl.span,
                                "E098",
                                format!(
                                    "Environment name `{}` is not a valid `{}`",
                                    decl.name,
                                    kind_name(kind)
                                ),
                                fix,
                            ));
                            (
                                Origin::InvalidEnvironment,
                                Some(placeholder(kind, decl.optional, decl.span)),
                                None,
                            )
                        }
                    },
                    SourceVal::FromDotEnv(line, val) => match parse_raw(kind, val) {
                        Ok(parsed) => (
                            Origin::DotEnv(line),
                            Some(parsed.to_expr(decl.span)),
                            parsed.canonical(),
                        ),
                        Err(fix) => {
                            errors.push(err(
                                decl.file,
                                decl.span,
                                "E098",
                                format!(
                                    "Environment name `{}` (.env:{line}) is not a valid `{}`",
                                    decl.name,
                                    kind_name(kind)
                                ),
                                fix,
                            ));
                            (
                                Origin::InvalidDotEnv(line),
                                Some(placeholder(kind, decl.optional, decl.span)),
                                None,
                            )
                        }
                    },
                    SourceVal::Absent => {
                        if decl.has_default {
                            (Origin::Default, None, decl.default_canonical.clone())
                        } else if decl.optional {
                            errors.push(Error {
                                file: decl.file,
                                span: decl.span,
                                code: "W09".into(),
                                warning: !inputs.deny_missing,
                                message: format!(
                                    "Optional environment name `{}` is not set and will be `nil`",
                                    decl.name
                                ),
                                fix: Some(format!(
                                    "set `{}` in the environment or `.env`, or add a default",
                                    decl.name
                                )),
                                ..Error::default()
                            });
                            (
                                Origin::MissingOptional,
                                Some(Expr {
                                    kind: ExprKind::Nil,
                                    span: decl.span,
                                }),
                                None,
                            )
                        } else {
                            errors.push(err(
                                decl.file,
                                decl.span,
                                "E098",
                                format!("Missing environment name `{}`", decl.name),
                                format!("set `{}` in the environment or `.env`", decl.name),
                            ));
                            (
                                Origin::Missing,
                                Some(placeholder(kind, false, decl.span)),
                                None,
                            )
                        }
                    }
                }
            }
        };

        if let Some(expr) = replacement {
            replacements.push((decl.file, decl.item_idx, expr));
        }
        entries.push(Entry {
            file: decl.file,
            span: decl.span,
            name: decl.name.clone(),
            ty: decl.ty_str.clone(),
            optional: decl.optional,
            has_default: decl.has_default,
            doc: decl.doc.clone(),
            origin,
            canonical,
        });
    }

    Resolved {
        entries,
        dotenv_errors,
        errors,
        replacements,
    }
}

/// Applies environment bindings to parsed trees before type checking.
pub(crate) fn bind(sources: &[Source], trees: &mut [Rc<Read>], errors: &mut Vec<Error>) {
    let inputs = current_inputs();
    let resolved = resolve(sources, trees, &inputs);
    errors.extend(resolved.errors);
    for (file, item_idx, value) in resolved.replacements {
        let read = Rc::make_mut(&mut trees[file]);
        if let ItemKind::Env { binding, .. } = &mut read.file.items[item_idx].kind {
            binding.value = value;
        }
    }
}

/// Match values in the same spelling that a failed test uses. Text may be part of a longer URL.
pub(crate) fn hidden(trees: &[Rc<Read>]) -> Vec<String> {
    fn shown(expr: &Expr) -> Option<String> {
        match &expr.kind {
            ExprKind::Text(parts) => {
                let mut text = String::new();
                for part in parts {
                    let Piece::Text(s) = part else { return None };
                    text.push_str(s);
                }
                Some(crate::quoted(&text))
            }
            ExprKind::Int(n) => Some(n.to_string()),
            ExprKind::Num(n) => Some(n.to_string()),
            ExprKind::Bool(b) => Some(b.to_string()),
            ExprKind::Unary(Unary::Minus, inner) => Some(format!("-{}", shown(inner)?)),
            ExprKind::Dot(name) | ExprKind::Member { name, .. } => Some(format!(".{}", name.text)),
            _ => None,
        }
    }
    trees
        .iter()
        .flat_map(|t| &t.file.items)
        .filter_map(|item| {
            let ItemKind::Env { binding, .. } = &item.kind else {
                return None;
            };
            shown(&binding.value)
        })
        .collect()
}

/// Inspects declared environment names, their origins, and any `.env` errors without printing values.
pub fn inspect(sources: &[Source], inputs: &Inputs) -> (Vec<Entry>, Vec<DotEnvError>, Vec<Error>) {
    let trees: Vec<Rc<Read>> = sources.iter().map(|s| read_once(s.text)).collect();
    let resolved = resolve(sources, &trees, inputs);
    (resolved.entries, resolved.dotenv_errors, resolved.errors)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Source, build, check, format};

    fn inputs(process: &[(&str, &str)], dotenv: Option<&str>) -> Inputs {
        Inputs {
            mode: Mode::Build,
            process: process
                .iter()
                .map(|(k, v)| ((*k).to_string(), Some((*v).to_string())))
                .collect(),
            dotenv: dotenv.map(|s| DotEnv::Text(s.to_string())),
            deny_missing: false,
        }
    }

    fn check_env(code: &str, inp: Inputs) -> crate::Checked {
        with_inputs(inp, || {
            check(&[Source {
                name: "app",
                text: code,
                plugin: false,
            }])
        })
    }

    #[test]
    fn parses_dotenv_lines_and_rejects_bad_ones_without_leaking_values() {
        let text = "\n# comment\r\nAPI_URL=https://in.example/a?x=1#frag\r\nQUOTED=\"  hi  \" # kept\nESCAPED=line1\\nline2\\\\end\nEMPTY=\n";
        let map = parse_dotenv(text).unwrap();
        assert_eq!(map["API_URL"], (3, "https://in.example/a?x=1#frag".into()));
        assert_eq!(map["QUOTED"], (4, "\"  hi  \" # kept".into()));
        assert_eq!(map["ESCAPED"], (5, "line1\nline2\\end".into()));
        assert_eq!(map["EMPTY"], (6, "".into()));

        let secret = "SUPER_SECRET_DO_NOT_LEAK";
        let bad = format!(
            "NO_EQUALS_{secret}\n1BAD={secret}\nDUP=1\nDUP={secret}\nESC=\\t{secret}\nBIG={}\n",
            "x".repeat(MAX_BYTES + 1)
        );
        let errs = parse_dotenv(&bad).unwrap_err();
        assert_eq!(errs.len(), 5);
        assert_eq!(
            errs.iter().map(|e| e.line).collect::<Vec<_>>(),
            vec![Some(1), Some(2), Some(4), Some(5), Some(6)]
        );
        for e in &errs {
            let shown = e.to_string();
            assert!(!shown.contains(secret), "leaked value: {shown}");
        }
    }

    #[test]
    fn process_wins_even_when_empty_and_missing_names_report_together() {
        let code = "env A: text\nenv B: text\nenv C: text?\nenv D: int = 20\nfn f() -> int { D }\n";
        let inp = inputs(&[("A", "")], Some("A=from_dotenv\n"));
        let checked = check_env(code, inp);
        assert!(checked.app.is_none());
        let msgs: Vec<_> = checked
            .errors
            .iter()
            .map(|e| (e.code.as_ref(), e.warning, e.message.as_str()))
            .collect();
        assert!(
            msgs.iter()
                .any(|m| m.0 == "E098" && !m.1 && m.2.contains("`A`"))
        );
        assert!(
            msgs.iter()
                .any(|m| m.0 == "E098" && !m.1 && m.2.contains("`B`"))
        );
        assert!(
            msgs.iter()
                .any(|m| m.0 == "W09" && m.1 && m.2.contains("`C`"))
        );
        assert!(!msgs.iter().any(|m| m.2.contains("`D`")));
        assert!(!msgs.iter().any(|m| m.2.contains("from_dotenv")));
    }

    #[test]
    fn accepts_all_supported_types_and_rejects_bad_values_without_printing_them() {
        let code = r#"enum Mode { Dev, Prod }
env HOST: text
env PORT: int
env RATIO: num
env DEBUG: bool
env MODE: Mode
env OPT: text?
fn main() -> text { "{HOST}:{PORT}:{RATIO}:{DEBUG}" }
"#;
        let ok = inputs(
            &[
                ("HOST", "in.example"),
                ("PORT", "-42"),
                ("RATIO", "1.25"),
                ("DEBUG", "false"),
                ("MODE", "Prod"),
            ],
            None,
        );
        let checked = check_env(code, ok);
        assert!(checked.app.is_some(), "{:?}", checked.errors);
        assert_eq!(checked.errors.len(), 1);
        assert_eq!(checked.errors[0].code, "W09");
        assert!(checked.errors[0].warning);

        // Promote W09 to error.
        let mut strict = inputs(
            &[
                ("HOST", "in.example"),
                ("PORT", "42"),
                ("RATIO", "1.25"),
                ("DEBUG", "false"),
                ("MODE", "Prod"),
            ],
            None,
        );
        strict.deny_missing = true;
        let checked = check_env(code, strict);
        assert!(checked.app.is_none());
        assert!(checked.errors.iter().any(|e| e.code == "W09" && !e.warning));

        // Bad typed values must never appear in messages.
        let secret = "SECRET_BAD_VALUE_999";
        let bad = inputs(
            &[
                ("HOST", "in.example"),
                ("PORT", secret),
                ("RATIO", "NaN"),
                ("DEBUG", secret),
                ("MODE", secret),
            ],
            None,
        );
        let checked = check_env(code, bad);
        assert!(checked.app.is_none());
        for e in &checked.errors {
            assert!(!e.message.contains(secret), "leaked: {}", e.message);
            assert!(
                !e.fix.as_deref().unwrap_or("").contains(secret),
                "leaked fix: {:?}",
                e.fix
            );
        }
    }

    #[test]
    fn warns_on_secret_names_and_rejects_private_env() {
        let checked = check_env("private env API_KEY: text\n", Inputs::default());
        assert!(checked.app.is_none());
        assert!(checked.errors[0].message.contains("public"));

        let checked = check_env(
            "env API_KEY: private text\n",
            inputs(&[("API_KEY", "x")], None),
        );
        assert!(checked.app.is_none());
        assert!(
            checked
                .errors
                .iter()
                .any(|e| e.code == "E098" && e.message.contains("public"))
        );

        for name in ["API_SECRET", "AUTH_TOKEN", "DB_PASSWORD", "PRIVATE_KEY"] {
            let code = format!("env {name}: text\nfn f() -> text {{ {name} }}\n");
            let checked = check_env(&code, inputs(&[(name, "val")], None));
            assert!(checked.app.is_some(), "{name}: {:?}", checked.errors);
            assert!(
                checked.errors.iter().any(|e| e.code == "W10" && e.warning),
                "{name}: {:?}",
                checked.errors
            );
        }
    }

    #[test]
    fn dead_bool_branch_is_removed_from_module() {
        let code = r#"env ENABLE_BETA: bool
fn main() -> text {
  if ENABLE_BETA {
    return "BETA_ONLY_MARKER"
  } else {
    return "PROD_MARKER"
  }
}
"#;
        let checked = check_env(code, inputs(&[("ENABLE_BETA", "false")], None));
        let app = checked.app.unwrap();
        let main = app.decls.iter().position(|d| d.name == "main").unwrap();
        let built = build(&app, &[main]).unwrap();
        let bytes = drip_code::encode(&built.module);
        assert!(!bytes.windows(16).any(|w| w == b"BETA_ONLY_MARKER"));
        assert!(bytes.windows(11).any(|w| w == b"PROD_MARKER"));
    }

    #[test]
    fn needs_http_accepts_env_host_and_hides_bad_value() {
        let http = include_str!("../tests/plugins/http.drip");
        let code = "use http\nenv API_HOST: text\nneeds Http(API_HOST)\nfn f() -> text! { let p = Http.get(\"/\") else fail\n  return p.body }\n";
        let run = |host: &str| {
            with_inputs(inputs(&[("API_HOST", host)], None), || {
                check(&[
                    Source {
                        name: "app",
                        text: code,
                        plugin: false,
                    },
                    Source {
                        name: "http",
                        text: http,
                        plugin: true,
                    },
                ])
            })
        };
        let ok = run("api.in.example");
        assert!(ok.app.is_some(), "{:?}", ok.errors);

        let bad_host = "https://secret-host.in.example/path";
        let bad = run(bad_host);
        assert!(bad.app.is_none());
        assert!(bad.errors.iter().any(|e| e.code == "E084"));
        for e in &bad.errors {
            assert!(!e.message.contains(bad_host), "leaked host: {}", e.message);
        }
    }

    #[test]
    fn test_mode_ignores_process_and_dotenv_and_uses_test_env_only() {
        let app_code = "env API_URL: text\nenv PAGE_SIZE: int = 20\npub fn f() -> text { \"{API_URL}:{PAGE_SIZE}\" }\n";
        let test_code = "use app\ntest env API_URL = \"test.in.example\"\ntest \"ok\" { check(app.f() == \"test.in.example:20\") }\n";

        let test_inputs = Inputs {
            mode: Mode::Test,
            process: [("API_URL".into(), Some("prod.in.example".into()))].into(),
            dotenv: Some(DotEnv::Text(
                "API_URL=dotenv.in.example\nPAGE_SIZE=99\n".into(),
            )),
            deny_missing: false,
        };
        // With test env present: uses test.in.example and default 20.
        let checked = with_inputs(test_inputs.clone(), || {
            check(&[
                Source {
                    name: "app",
                    text: app_code,
                    plugin: false,
                },
                Source {
                    name: "app_test",
                    text: test_code,
                    plugin: false,
                },
            ])
        });
        assert!(checked.app.is_some(), "{:?}", checked.errors);

        // Without test env: fails naming missing test input even though process & .env have it!
        let checked = with_inputs(test_inputs, || {
            check(&[Source {
                name: "app",
                text: app_code,
                plugin: false,
            }])
        });
        assert!(checked.app.is_none());
        assert!(
            checked
                .errors
                .iter()
                .any(|e| e.code == "E098" && e.message.contains("API_URL"))
        );
    }

    #[test]
    fn formats_env_and_test_env_cleanly() {
        let text = "env API_URL: text\nenv MAPS_ID: text?\nenv PAGE_SIZE: int = 20\ntest env API_URL = \"in.example\"\n";
        assert_eq!(format(text).unwrap(), text);
    }
}
