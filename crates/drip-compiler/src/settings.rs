//! Check the limits as a group so defaults and diagnostics don't depend on line order.
use crate::{Error, Note, Read, Source, tree::ItemKind};
use drip_code::settings::{KB, MB, Settings};
use std::rc::Rc;

fn size(key: &str) -> bool {
    matches!(
        key,
        "memory" | "saved" | "saved each" | "saved warn at" | "workers memory"
    )
}

pub fn display(key: &str, value: u32) -> String {
    match key {
        "memory lower" => (value != 0).to_string(),
        "memory warn at" => format!("{value}%"),
        "workers" if value == 0 => "automatic".into(),
        _ if size(key) && value.is_multiple_of(MB) => format!("{} MB", value / MB),
        _ if size(key) => format!("{} KB", value / KB),
        _ => value.to_string(),
    }
}

fn parse(key: &str, value: &str, unit: &str) -> Option<u32> {
    let scale = match (key, unit) {
        ("memory lower", "") => return value.parse::<bool>().ok().map(u32::from),
        ("memory warn at", "%") => 1,
        ("memory lower" | "memory warn at", _) => return None,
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
            let Some(&(_, default, _, _)) = fields.iter().find(|f| f.0 == key) else {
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
                let example = if key == "workers" {
                    "2".into()
                } else {
                    display(key, default)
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
}
