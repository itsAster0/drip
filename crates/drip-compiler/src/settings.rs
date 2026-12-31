//! Check the limits as a group so defaults and diagnostics don't depend on line order.
use crate::{Error, Note, Read, Source, tree::ItemKind};
use drip_code::settings::{KB, MB, Settings};
use std::rc::Rc;

pub fn help(key: &str) -> &'static str {
    match key {
        "memory" => "Lasting script values.",
        "memory warn at" => "Clean up and warn here.",
        "memory lower" => "Lower on small phones.",
        "saved" => "All saved values including their keys.",
        "saved each" => "One saved entry with its key.",
        "saved warn at" => "Trim cached answers here.",
        "workers" => "Worker calls at once.",
        "workers memory" => "All workers and queued copies.",
        "workers waiting" => "Calls allowed to wait.",
        "script steps" => "Steps in one event or worker call.",
        "source kept" => "Idle inputs kept across sources.",
        "display width" => "Target phone width in units.",
        "updates after" => "Longest wait for the first screen before looking.",
        "updates every" => "Time between looks.",
        "updates on_leave" => "Start a ready release on return.",
        "updates ready_wait" => "Longest wait for Updates.ready().",
        _ => "Max scale change from the phone's own display size.",
    }
}

fn size(key: &str) -> bool {
    matches!(
        key,
        "memory" | "saved" | "saved each" | "saved warn at" | "workers memory"
    )
}

pub fn display(key: &str, value: u32) -> String {
    match key {
        "memory lower" | "updates on_leave" => (value != 0).to_string(),
        key if key.starts_with("updates ") => format!("{value}ms"),
        "memory warn at" | "display limit" => format!("{value}%"),
        "workers" if value == 0 => "automatic".into(),
        "display width" if value == 0 => "phone's own".into(),
        _ if size(key) && value.is_multiple_of(MB) => format!("{} MB", value / MB),
        _ if size(key) => format!("{} KB", value / KB),
        _ => value.to_string(),
    }
}

fn parse(key: &str, value: &str, unit: &str) -> Option<u32> {
    let scale = match (key, unit) {
        ("memory lower", "") => return value.parse::<bool>().ok().map(u32::from),
        ("memory warn at" | "display limit", "%") => 1,
        ("memory lower" | "memory warn at" | "display limit", _) => return None,
        (_, "KB") if size(key) => KB,
        (_, "MB") if size(key) => MB,
        (_, "") if !size(key) => 1,
        _ => return None,
    };
    value
        .replace('_', "")
        .parse::<u32>()
        .ok()?
        .checked_mul(scale)
}

pub(crate) fn limits(
    sources: &[Source],
    trees: &[Rc<Read>],
    s: &mut Settings,
    at: &mut std::collections::HashMap<String, (usize, crate::Span)>,
    errors: &mut Vec<Error>,
) {
    let problem = |file, span, message: String, fix: String| Error {
        file,
        span,
        code: "E097".into(),
        message,
        fix: Some(fix),
        ..Error::default()
    };
    for (file, source) in sources.iter().enumerate() {
        for item in &trees[file].file.items {
            if let ItemKind::Settings(Some(owner), fields) = &item.kind
                && owner.text == "updates"
            {
                use crate::tree::ExprKind;
                for field in fields {
                    let key = format!("updates {}", field.name.text);
                    let span = field.name.span;
                    if at.insert(key.clone(), (file, span)).is_some() {
                        errors.push(problem(
                            file,
                            span,
                            format!("{} is set twice", field.name.text),
                            "keep one value".into(),
                        ));
                        continue;
                    }
                    let bounds = Settings::default().fields();
                    let Some((id, &(_, _, low, high))) =
                        bounds.iter().enumerate().find(|(_, f)| f.0 == key)
                    else {
                        errors.push(problem(
                            file,
                            span,
                            format!("Unknown update setting `{}`", field.name.text),
                            "use after, every, on_leave or ready_wait".into(),
                        ));
                        continue;
                    };
                    let flag = field.name.text == "on_leave";
                    let value = match field.value.kind {
                        ExprKind::Bool(value) if flag => u32::from(value),
                        ExprKind::Duration(ms) if !flag => {
                            ms.clamp(i64::from(low), i64::from(high)) as u32
                        }
                        _ => {
                            errors.push(problem(
                                file,
                                field.value.span,
                                format!("Wrong value for `{}`", field.name.text),
                                if flag {
                                    "write true or false"
                                } else {
                                    "write a duration"
                                }
                                .into(),
                            ));
                            continue;
                        }
                    };
                    s.set_by_id(id as u16, value).unwrap();
                }
                continue;
            }
            let ItemKind::Limit(key, raw, unit) = &item.kind else {
                continue;
            };
            let span = item.span;
            if source.name != "app" || source.plugin {
                errors.push(problem(
                    file,
                    span,
                    "Only app.drip sets limits".into(),
                    "move this line into app.drip".into(),
                ));
                continue;
            }
            let fields = Settings::default().fields();
            let Some(&(_, default, _, _)) = fields
                .iter()
                .find(|f| f.0 == key && !key.starts_with("updates "))
            else {
                let near = crate::check::closest(key, fields.iter().map(|f| f.0));
                let fix = near.map_or_else(
                    || "see drip settings app.drip".to_string(),
                    |name| format!("write `{name}`"),
                );
                errors.push(problem(file, span, format!("Unknown setting `{key}`"), fix));
                continue;
            };
            if let Some(&(first, where_)) = at.get(key) {
                let mut e = problem(
                    file,
                    span,
                    format!("`{key}` is set twice"),
                    "keep only one line".into(),
                );
                e.notes.push(Note {
                    file: first,
                    span: where_,
                    message: "first set here".into(),
                });
                errors.push(e);
                continue;
            }
            let Some(n) = parse(key, raw, unit) else {
                let example = match key.as_str() {
                    "workers" => "2".into(),
                    "display width" => "412".into(),
                    _ => display(key, default),
                };
                errors.push(problem(
                    file,
                    span,
                    format!("Wrong value or unit for `{key}`"),
                    format!("write for example `{key} {example}`"),
                ));
                continue;
            };
            at.insert(key.clone(), (file, span));
            match key.as_str() {
                "memory" => s.memory = n,
                "memory warn at" => s.warn = n,
                "memory lower" => s.lower = n != 0,
                "saved" => s.saved = n,
                "saved each" => s.each = n,
                "saved warn at" => s.trim = n,
                "workers" => s.workers = n,
                "workers memory" => s.pool = n,
                "workers waiting" => s.waiting = n,
                "script steps" => s.steps = n,
                "source kept" => s.kept = n,
                "display width" => s.display_width = n,
                "display limit" => s.display_limit = n,
                _ => unreachable!(),
            }
        }
    }
    if !at.contains_key("saved warn at") {
        s.trim = s.saved / 8 * 7;
    }
    if !at.contains_key("workers memory") {
        s.pool = s.pool.min(s.memory);
    }
    for (key, n, low, high) in s.fields() {
        let Some(&(file, span)) = at.get(key) else {
            continue;
        };
        if !(low..=high).contains(&n) {
            let mut e = problem(
                file,
                span,
                format!("`{key}` is outside its range"),
                format!("choose {} to {}", display(key, low), display(key, high)),
            );
            let total = match key {
                "saved each" | "saved warn at" => "saved",
                "saved" | "workers memory" => "memory",
                _ => "",
            };
            if let Some(&(other, where_)) = at.get(total) {
                e.notes.push(Note {
                    file: other,
                    span: where_,
                    message: format!("`{total}` is set here"),
                });
            }
            errors.push(e);
        }
    }
}

/// A plugin's public settings are checked even if it never reads one.
#[derive(Clone, Debug)]
pub struct PluginSetting {
    pub file: usize,
    pub span: crate::Span,
    pub name: String,
    pub doc: String,
    pub ty: String,
    pub shown: String,
    pub origin: Option<(usize, crate::Span)>,
    pub bounds: Option<(i64, i64)>,
    pub ceiling: Option<String>,
    pub value: Literal,
    pub inputs: Vec<crate::Span>,
}

#[derive(Clone, Debug)]
pub enum Literal {
    Number(i64),
    Bool(bool),
    Text(String),
    Case(usize),
}

impl PluginSetting {
    pub fn range(&self) -> String {
        let shown = |n| match &*self.ty {
            "size" if n % (1 << 20) == 0 => format!("{} MB", n / (1 << 20)),
            "size" => format!("{} KB", n / 1024),
            "duration" => crate::duration(n),
            _ => n.to_string(),
        };
        self.bounds.map_or_else(
            || self.ty.clone(),
            |(lo, hi)| format!("{} to {}", shown(lo), shown(hi)),
        )
    }
}

impl Literal {
    pub(crate) fn number(&self) -> Option<i64> {
        match self {
            Self::Number(n) => Some(*n),
            Self::Text(text) => Some(text.chars().count() as i64),
            _ => None,
        }
    }
}

fn literal(
    ty: &str,
    expr: &crate::tree::Expr,
    source: &str,
    items: &[crate::tree::Item],
) -> Option<Literal> {
    use crate::tree::{ExprKind as E, Piece};
    let raw = &source[expr.span.start..expr.span.end];
    let size = raw.ends_with("MB") || raw.ends_with("KB");
    match (ty, &expr.kind) {
        ("size", E::Int(n)) if size => Some(Literal::Number(*n)),
        ("int", E::Int(n)) if !size => Some(Literal::Number(*n)),
        ("duration", E::Duration(n)) => Some(Literal::Number(*n)),
        ("bool", E::Bool(b)) => Some(Literal::Bool(*b)),
        ("text", E::Text(parts)) => {
            let mut text = String::new();
            for part in parts {
                let Piece::Text(s) = part else { return None };
                text.push_str(s);
            }
            Some(Literal::Text(text))
        }
        (_, E::Dot(name)) => items.iter().find_map(|item| {
            let ItemKind::Enum(en) = &item.kind else {
                return None;
            };
            if en.name.text != ty || en.cases.iter().any(|case| !case.values.is_empty()) {
                return None;
            }
            en.cases
                .iter()
                .position(|case| case.name.text == name.text)
                .map(Literal::Case)
        }),
        _ => None,
    }
}

pub(crate) fn plugins(
    sources: &[Source],
    trees: &[Rc<Read>],
    app: Settings,
    errors: &mut Vec<Error>,
) -> Vec<PluginSetting> {
    use crate::tree::{EffectKind, ExprKind};
    use std::collections::BTreeMap;
    let mut fail = |file, span, message: String, fix: &str| {
        errors.push(Error {
            file,
            span,
            code: "E097".into(),
            message,
            fix: Some(fix.into()),
            ..Error::default()
        })
    };
    let mut overrides = BTreeMap::new();
    let mut result: Vec<PluginSetting> = vec![];
    for (file, source) in sources.iter().enumerate() {
        for item in &trees[file].file.items {
            let ItemKind::Settings(Some(owner), fields) = &item.kind else {
                continue;
            };
            if source.plugin || source.name != "app" || item.public {
                fail(
                    file,
                    item.span,
                    "Only app.drip chooses plugin settings".into(),
                    "move this block to app.drip without pub",
                );
            }
            if owner.text == "updates" {
                for field in fields {
                    if field.range.is_some() || field.ceiling.is_some() {
                        fail(
                            file,
                            field.name.span,
                            "Update settings take one value".into(),
                            "keep just the value",
                        );
                    }
                }
                continue;
            }
            let Some(plugin) = sources
                .iter()
                .position(|s| s.plugin && s.name == owner.text)
            else {
                let near = crate::check::closest(
                    &owner.text,
                    sources.iter().filter(|s| s.plugin).map(|s| s.name),
                );
                let fix = near.map_or("remove the block or use the plugin".into(), |n| {
                    format!("write `settings {n}`")
                });
                fail(
                    file,
                    owner.span,
                    format!("Unused plugin `{}`", owner.text),
                    &fix,
                );
                continue;
            };
            for field in fields {
                if field.range.is_some() || field.ceiling.is_some() {
                    fail(
                        file,
                        field.name.span,
                        "Only the plugin sets the range".into(),
                        "keep just the value",
                    );
                }
                if overrides
                    .insert((plugin, &*field.name.text), (file, field))
                    .is_some()
                {
                    fail(
                        file,
                        field.name.span,
                        format!("`{}` is set twice", field.name.text),
                        "keep one value",
                    );
                }
            }
        }
    }
    for (file, source) in sources.iter().enumerate() {
        let items = &trees[file].file.items;
        for item in items {
            let ItemKind::Settings(None, fields) = &item.kind else {
                continue;
            };
            if !source.plugin || !item.public {
                fail(
                    file,
                    item.span,
                    "Only a plugin declares settings".into(),
                    "write `pub settings { .. }` in the plugin",
                );
                continue;
            }
            for field in fields {
                let name = &field.name.text;
                let span = field.name.span;
                let ty = &field.ty.as_ref().unwrap().text;
                let doc = field.doc.as_deref().unwrap_or("");
                if doc.trim().is_empty() {
                    fail(
                        file,
                        span,
                        format!("`{name}` needs help"),
                        "write /// and a short explanation above it",
                    );
                }
                if result.iter().any(|s| s.file == file && s.name == *name) {
                    fail(
                        file,
                        span,
                        format!("`{name}` is declared twice"),
                        "keep one declaration",
                    );
                    continue;
                }
                let Some(default) = literal(ty, &field.value, source.text, items) else {
                    fail(
                        file,
                        field.value.span,
                        format!("Wrong default for `{name}`"),
                        &format!("give a literal of type {ty}"),
                    );
                    continue;
                };
                let (origin, value) = match overrides.remove(&(file, &**name)) {
                    Some((at, given)) => {
                        let val = literal(ty, &given.value, sources[at].text, items)
                            .unwrap_or_else(|| {
                                fail(
                                    at,
                                    given.value.span,
                                    format!("Wrong unit or type for `{name}`"),
                                    &format!("give a literal of type {ty}"),
                                );
                                default.clone()
                            });
                        (Some((at, given.value.span)), val)
                    }
                    None => (None, default.clone()),
                };
                let (at, where_) = origin.unwrap_or((file, field.value.span));
                let shown = sources[at].text[where_.start..where_.end].to_owned();
                let bounds = if let Some(n) = value.number() {
                    let types = if ty == "text" { "int" } else { ty };
                    let number = |e| literal(types, e, source.text, items)?.number();
                    let Some((low, high)) = field
                        .range
                        .as_ref()
                        .and_then(|(lo, hi)| Some((number(lo)?, number(hi)?)))
                    else {
                        fail(
                            file,
                            span,
                            format!("`{name}` needs a range"),
                            &format!("write `from .. to ..` with two {types} values"),
                        );
                        continue;
                    };
                    if ty == "text" && high > 65536 {
                        fail(
                            file,
                            span,
                            "Text setting too long".into(),
                            "allow at most 65536 letters",
                        );
                    }
                    if !(low..=high).contains(&default.number().unwrap()) {
                        fail(
                            file,
                            field.value.span,
                            format!("Default for `{name}` outside its range"),
                            "choose a default within the range",
                        );
                    }
                    let mut max = high;
                    if let Some(key) = &field.ceiling {
                        let allowed = match key.as_str() {
                            "app.memory" if ty == "size" && low <= i64::from(32 * MB) => {
                                Some(i64::from(app.memory))
                            }
                            "app.saved" if ty == "size" && low <= i64::from(MB) => {
                                Some(i64::from(app.saved))
                            }
                            _ => result
                                .iter()
                                .find(|s| s.file == file && s.name == *key && s.ty == *ty)
                                .and_then(|s| s.value.number()),
                        };
                        match allowed {
                            Some(limit) => max = max.min(limit),
                            None => fail(
                                file,
                                span,
                                format!("Unknown or incompatible limit `{key}`"),
                                "choose an earlier setting of the same type or a compatible app limit",
                            ),
                        }
                    }
                    if !(low..=max).contains(&n) {
                        fail(
                            at,
                            where_,
                            format!("`{name}` is outside its range"),
                            &format!("choose {low} to {max} in base units"),
                        );
                    }
                    Some((low, max))
                } else {
                    if field.range.is_some() || field.ceiling.is_some() {
                        fail(
                            file,
                            span,
                            "The type gives the choices".into(),
                            "leave the range out",
                        );
                    }
                    None
                };
                let mut inputs = vec![];
                for item in items {
                    let ItemKind::Effect(effect) = &item.kind else {
                        continue;
                    };
                    for part in &effect.parts {
                        let EffectKind::Call { inputs: args, .. } = &part.kind else {
                            continue;
                        };
                        for arg in args {
                            if let Some(ExprKind::Member { of, name: field }) =
                                arg.default.as_ref().map(|e| &e.kind)
                                && matches!(&of.kind,ExprKind::Name(n) if n=="settings")
                                && field.text == *name
                            {
                                inputs.push(arg.name.span);
                            }
                        }
                    }
                }
                result.push(PluginSetting {
                    file,
                    span,
                    name: name.clone(),
                    ty: ty.clone(),
                    doc: doc.into(),
                    shown,
                    origin,
                    bounds,
                    value,
                    ceiling: field.ceiling.clone(),
                    inputs,
                });
            }
        }
    }
    for ((plugin, name), (file, given)) in overrides {
        let near = crate::check::closest(
            name,
            result.iter().filter(|s| s.file == plugin).map(|s| &*s.name),
        );
        let fix = near.map_or_else(|| "see drip settings".into(), |n| format!("write `{n}`"));
        fail(
            file,
            given.name.span,
            format!("Unknown setting `{name}`"),
            &fix,
        );
    }
    result
}

#[cfg(test)]
mod tests {
    use crate::{Source, check, format};
    use drip_code::settings::MB;

    fn app(text: &str) -> crate::Checked {
        check(&[Source {
            name: "app",
            text,
            plugin: false,
        }])
    }

    #[test]
    fn update_times_are_bounded_and_belong_to_the_app() {
        let checked =
            app("settings updates { after: 0ms  every: 10m  on_leave: true  ready_wait: 10ms }");
        let settings = checked
            .app
            .unwrap_or_else(|| panic!("{:?}", checked.errors))
            .settings;
        assert_eq!(
            (
                settings.update_after,
                settings.update_every,
                settings.update_on_leave,
                settings.ready_wait
            ),
            (0, 600_000, true, 1000)
        );
        for bad in [
            "every: 3",
            "on_leave: 2s",
            "after: 1s  after: 2s",
            "unknown: 1s",
        ] {
            assert!(
                !app(&format!("settings updates {{ {bad} }}"))
                    .errors
                    .is_empty()
            );
        }
    }

    #[test]
    fn defaults_follow_the_total_and_names_stay_ordinary() {
        let text = "saved 8 MB\nmemory warn at 50%\nmemory 32 MB\nmemory lower false\nworkers 1\nsource kept 0\nstate settings = 1\nsaved each = 3\nsource kept: int = read()\nfn read() -> int! { settings }\n";
        let checked = app(text);
        let s = checked
            .app
            .unwrap_or_else(|| panic!("{:?}", checked.errors))
            .settings;
        assert_eq!(
            (s.trim, s.pool, s.kept, s.workers, s.warn, s.lower),
            (7 * MB, 32 * MB, 0, 1, 50, false)
        );
        assert_eq!(format(text).unwrap(), text);
    }

    #[test]
    fn memory_calls_check_constants_and_keep_remainders() {
        let text = "memory 96 MB\nfn use_it(n: int) { Memory.limit(64 MB)  Memory.warn_at(35%)  Memory.warn_at(n % 50) }\n";
        let checked = app(text);
        assert!(checked.app.is_some(), "{:?}", checked.errors);
        for arg in [
            "limit(128 MB)",
            "limit(1 KB)",
            "limit(90%)",
            "warn_at(100%)",
            "warn_at(0)",
            "warn_at(1 MB)",
        ] {
            let text = format!("memory 96 MB\nfn set_it() {{ Memory.{arg} }}");
            assert!(app(&text).errors.iter().any(|e| e.code == "E097"), "{text}");
        }
    }

    #[test]
    fn bad_settings_are_reported_together() {
        for line in [
            "memory 0 MB",
            "memory 65536 MB",
            "memory 500000000000000000000 MB",
            "memory 100",
            "workers 0",
            "workers 5",
            "workers 2 MB",
            "memory lower no",
            "memory warn at 100%",
            "memory warn at 0%",
            "saved 140 MB",
            "saved each 17 MB",
            "saved 2 MB\nsaved each 3 MB",
            "saved warn at 32 MB",
            "saved 1 MB\nsaved 1 MB",
            "script steps 1",
            "source kept 1025",
            "workers memory 129 MB",
            "display width 319",
            "display width 521",
            "display width 412%",
            "display limit 26%",
            "display limit 15",
        ] {
            assert!(app(line).app.is_none(), "{line}");
        }
        let checked = app("workers waitin 5\nscript steps 0");
        assert_eq!(checked.errors.len(), 2);
        assert!(
            checked.errors[0]
                .fix
                .as_deref()
                .unwrap()
                .contains("workers waiting")
        );
        let checked = app("saved 10 MB\nsaved each 11 MB");
        assert_eq!(checked.errors[0].notes.len(), 1);
    }

    const PLUGIN: &str = r#"pub settings {
  /// Time to wait.
  wait: duration = 15s from 1ms to 2m
  /// Size in bytes.
  answer: size = 8 MB from 1 KB to 128 MB at most app.memory
}
pub effect Wire { read(wait: duration = settings.wait, answer: int = settings.answer) -> int }
"#;

    #[test]
    fn a_plugin_declares_settings_and_one_call_can_change_them() {
        let check_with = |text: &str, plugin: &str| {
            check(&[
                Source {
                    name: "app",
                    text,
                    plugin: false,
                },
                Source {
                    name: "wire",
                    text: plugin,
                    plugin: true,
                },
            ])
        };
        let code = "use wire\nmemory 64 MB\nsettings wire { wait: 30s  answer: 4 MB }\nfn read() -> int { Wire.read(wait: 10s) }";
        let checked = check_with(code, PLUGIN);
        let app = checked
            .app
            .unwrap_or_else(|| panic!("{:?}", checked.errors));
        assert_eq!(app.plugin_settings[0].shown, "30s");
        for bad in [
            "wait: 0s",
            "wait: 40 MB",
            "wait: 5m",
            "answer: 65 MB",
            "answer: 4",
            "wait: 3s  wait: 4s",
            "waits: 2s",
        ] {
            let text = code.replace("wait: 30s  answer: 4 MB", bad);
            let checked = check_with(&text, PLUGIN);
            assert!(
                checked.errors.iter().any(|it| it.code == "E097"),
                "{bad} {:?}",
                checked.errors
            );
        }
        for arg in ["wait: 0s", "answer: 65 MB"] {
            let checked = check_with(&code.replace("wait: 10s", arg), PLUGIN);
            assert!(
                checked.errors.iter().any(|it| it.code == "E097"),
                "{arg} {:?}",
                checked.errors
            );
        }
        let plugin = format!(
            "{PLUGIN}\ntype Mine {{ wait: int }}\nfn mine() -> int {{ let settings = Mine {{ wait: 3 }}  return settings.wait }}"
        );
        let checked = check_with(code, &plugin);
        assert!(checked.app.is_some(), "{:?}", checked.errors);
    }

    #[test]
    fn names_ending_in_unit_letters_are_accepted_for_int_inputs() {
        let plugin = r#"pub settings {
  /// Number of retries.
  tries: int = 3 from 1 to 10
}
pub effect Wire { send(tries: int = settings.tries) -> int }
"#;
        let code = "use wire\nmemory 96 MB\nenv LIMIT_MB: int = 4\nenv LIMIT_KB: int = 5\nfn go(n: int) -> int {\n  Memory.warn_at(LIMIT_MB)\n  Memory.warn_at(LIMIT_KB)\n  let a = Wire.send(tries: LIMIT_MB)\n  let b = Wire.send(tries: LIMIT_KB)\n  return a + b + Wire.send(tries: n)\n}\n";
        let checked = check(&[
            Source {
                name: "app",
                text: code,
                plugin: false,
            },
            Source {
                name: "wire",
                text: plugin,
                plugin: true,
            },
        ]);
        assert!(checked.app.is_some(), "{:?}", checked.errors);

        let bad = "use wire\nfn go() -> int { Wire.send(tries: 1 MB) }\n";
        let checked = check(&[
            Source {
                name: "app",
                text: bad,
                plugin: false,
            },
            Source {
                name: "wire",
                text: plugin,
                plugin: true,
            },
        ]);
        assert!(
            checked.errors.iter().any(|it| it.code == "E097"),
            "{:?}",
            checked.errors
        );
    }

    #[test]
    fn saved_source_places_follow_nearest_wins_and_leave_plain_saved_alone() {
        use crate::typed::DeclKind;
        use drip_code::Place;
        let app_text = "use main\nuse extra\nsaved source in .device\n";
        let main_text = r#"fn load() -> int! { 1 }
saved plain = 0
saved source from_app: int = load()
saved(in: .cache) source cached_here: int = load()
saved(in: .device) source explicit_device: int = load()

scope Account(key id: text) {
  saved source in .cache
  saved note = ""
  saved source from_scope: int = load()
  saved(in: .device) source override_scope: int = load()
}

scope Trip(key code: text) in Account {
  saved source from_outer: int = load()
}

scope Offline(key code: text) in Account {
  saved source in .device
  saved source from_inner: int = load()
}
"#;
        let plugin_text = "fn load() -> int! { 1 }\npub saved source from_plugin: int = load()\n";
        let checked = check(&[
            Source {
                name: "app",
                text: app_text,
                plugin: false,
            },
            Source {
                name: "main",
                text: main_text,
                plugin: false,
            },
            Source {
                name: "extra",
                text: plugin_text,
                plugin: true,
            },
        ]);
        let built = checked
            .app
            .unwrap_or_else(|| panic!("{:?}", checked.errors));
        let place_of = |name: &str| {
            built
                .decls
                .iter()
                .find(|d| d.name == name)
                .and_then(|d| match &d.kind {
                    DeclKind::State { saved, .. } => *saved,
                    DeclKind::Source { saved, .. } => *saved,
                    _ => None,
                })
        };
        assert_eq!(place_of("plain"), Some(Place::Files));
        assert_eq!(place_of("note"), Some(Place::Files));
        assert_eq!(place_of("from_app"), Some(Place::Device));
        assert_eq!(place_of("cached_here"), Some(Place::Cache));
        assert_eq!(place_of("explicit_device"), Some(Place::Device));
        assert_eq!(place_of("from_scope"), Some(Place::Cache));
        assert_eq!(place_of("override_scope"), Some(Place::Device));
        assert_eq!(place_of("from_outer"), Some(Place::Cache));
        assert_eq!(place_of("from_inner"), Some(Place::Device));
        assert_eq!(place_of("from_plugin"), Some(Place::Cache));

        // Formatter preserves all three forms cleanly.
        assert_eq!(format(app_text).unwrap(), app_text);
        let fmt_src = "saved(in: .device) source a: int = f()\nsaved(in: .cache) source b: int = f()\n\nscope S(key id: text) {\n  saved source in .device\n  saved source c: int = f()\n}\n";
        assert_eq!(format(fmt_src).unwrap(), fmt_src);

        // Wrong placements and duplicates are refused with E097.
        let non_app = check(&[Source {
            name: "main",
            text: "saved source in .device\n",
            plugin: false,
        }]);
        assert!(non_app.errors.iter().any(|e| e.code == "E097"));

        let in_plugin = check(&[Source {
            name: "app",
            text: "saved source in .device\n",
            plugin: true,
        }]);
        assert!(in_plugin.errors.iter().any(|e| e.code == "E097"));

        let dup_app = app("saved source in .device\nsaved source in .cache\n");
        assert!(
            dup_app
                .errors
                .iter()
                .any(|e| e.code == "E097" && e.notes.len() == 1)
        );

        let dup_scope = app(
            "scope A(key id: text) {\n  saved source in .device\n  saved source in .cache\n}\n",
        );
        assert!(
            dup_scope
                .errors
                .iter()
                .any(|e| e.code == "E097" && e.notes.len() == 1)
        );
    }
}
