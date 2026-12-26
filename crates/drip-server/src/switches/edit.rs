//! The command and the dashboard use the same input checks and preview.
use super::*;
use crate::{Hours, LocalZone, Shares, parse_moment, words::moment};
use drip_engine::release::Rule;

#[derive(Default)]
pub struct Edit<'a> {
    pub value: Option<&'a str>,
    pub share: Option<&'a str>,
    pub rule: Option<&'a str>,
    pub steps: Option<&'a str>,
    pub at: Option<&'a str>,
}

fn closest<'a>(raw: &str, options: impl Iterator<Item = &'a str>) -> String {
    // All the choices are identifiers with at most 64 bytes.
    let distance = |s: &&str| {
        let mut row: Vec<usize> = (0..=s.len()).collect();
        for (i, a) in raw.bytes().take(64).enumerate() {
            let mut before = i;
            row[0] = i + 1;
            for (j, b) in s.bytes().enumerate() {
                let cost = usize::from(!a.eq_ignore_ascii_case(&b));
                let next = (before + cost).min(1 + row[j].min(row[j + 1]));
                before = row[j + 1];
                row[j + 1] = next;
            }
        }
        row[s.len()]
    };
    options
        .min_by_key(distance)
        .map(|it| format!(". Did you mean `{it}`?"))
        .unwrap_or_default()
}

pub fn kind(value: &Constant) -> &str {
    match value {
        Constant::Bool(_) => "bool",
        Constant::Int(_) => "int",
        Constant::Num(_) => "num",
        Constant::Text(_) => "text",
        Constant::Choice { ty, .. } => ty,
    }
}

fn parse(default: &Constant, raw: &str) -> Result<Constant, String> {
    let wrong = || {
        format!(
            "Expected {} such as {}, got {raw:?}",
            kind(default),
            shown(default)
        )
    };
    Ok(match default {
        Constant::Bool(_) => match raw {
            "on" | "true" => Constant::Bool(true),
            "off" | "false" => Constant::Bool(false),
            _ => {
                return Err(format!(
                    "{}{}",
                    wrong(),
                    closest(raw, ["on", "off"].into_iter())
                ));
            }
        },
        Constant::Int(_) => Constant::Int(raw.parse().map_err(|_| wrong())?),
        Constant::Num(_) => Constant::Num(
            raw.parse::<f64>()
                .ok()
                .filter(|n| n.is_finite())
                .ok_or_else(wrong)?
                .to_bits(),
        ),
        Constant::Text(_) if raw.len() <= 1024 => Constant::Text(raw.into()),
        Constant::Text(_) => return Err("Text can have at most 1024 bytes".into()),
        Constant::Choice { ty, cases, .. } => {
            let case = raw.strip_prefix('.').unwrap_or(raw);
            if !cases.iter().any(|s| s == case) {
                return Err(format!(
                    "{}{}",
                    wrong(),
                    closest(case, cases.iter().map(String::as_str))
                ));
            }
            Constant::Choice {
                ty: ty.clone(),
                case: case.into(),
                cases: vec![],
            }
        }
    })
}

impl Switches {
    pub fn names(&self) -> BTreeSet<&str> {
        self.declarations
            .values()
            .flat_map(|fields| fields.keys().map(String::as_str))
            .collect()
    }

    pub fn check_name(&self, name: &str) -> Result<(), String> {
        let all = self.names();
        if all.contains(name) {
            return Ok(());
        }
        Err(format!(
            "No release declares switch {name:?}{}",
            closest(name, all.into_iter())
        ))
    }

    pub fn live(&self, name: &str) -> Option<&Value> {
        self.values.get(name)?.live.as_ref()
    }

    pub fn edit(
        &self,
        name: &str,
        edit: Edit<'_>,
        zone: &LocalZone,
        now: u64,
    ) -> Result<Change, String> {
        let export = self.latest(name).map_err(|mut why| {
            if let Some((_, fields)) = self.declarations.last_key_value()
                && !fields.contains_key(name)
            {
                why += &closest(name, fields.keys().map(String::as_str));
            }
            why
        })?;
        let current = self.live(name);
        let value = match edit.value {
            Some(raw) => parse(&export.value, raw)?,
            None => current
                .ok_or_else(|| {
                    format!(
                        "Give `{name}` a value first, such as {}",
                        shown(&export.value)
                    )
                })?
                .value
                .clone(),
        };
        // As for a release, an edit to the current value keeps its audience and hours.
        let old = current.filter(|v| v.value == value).map(|v| &v.plan);
        let shares = match edit.share {
            Some(raw) => Shares::read(raw)?,
            None => old.map_or_else(Shares::all, |p| p.shares.clone()),
        };
        let rule = match edit.rule {
            Some(raw) => Rule::read(raw)?,
            None => old.map_or_else(Rule::all, |p| p.rule.clone()),
        };
        let hours = match edit.steps {
            Some("") => None,
            Some(raw) => Hours::read(raw, zone.offset_at(now))?,
            None => old.and_then(|p| p.hours),
        };
        let at = edit.at.map(|raw| parse_moment(raw, zone)).transpose()?;
        Ok(Change::Switch(
            name.into(),
            Action::Set(
                value,
                Rollout {
                    shares,
                    rule,
                    hours,
                    at,
                },
            ),
        ))
    }

    /// The releases for which `what` says the same, newest first. One that says nothing ends a group.
    fn groups<T: PartialEq>(
        &self,
        name: &str,
        what: impl Fn(&[Export]) -> Option<T>,
    ) -> Vec<(String, T)> {
        let mut groups: Vec<(u64, u64, T)> = vec![];
        let mut open = false;
        for (&n, fields) in self.declarations.iter().rev() {
            let said = fields.get(name).and_then(|all| what(all));
            let before = open;
            open = said.is_some();
            match (said, groups.last_mut()) {
                (Some(said), Some((first, _, last))) if before && *last == said => *first = n,
                (Some(said), _) => groups.push((n, n, said)),
                (None, _) => {}
            }
        }
        let span = |first, last| match last - first {
            0 => format!("release {last}"),
            _ => format!("releases {first} to {last}"),
        };
        let groups = groups.into_iter();
        groups.map(|(a, b, it)| (span(a, b), it)).collect()
    }

    pub fn details(&self, name: &str) -> String {
        let mut out = String::new();
        for (releases, items) in self.groups(name, |all| Some(all.to_vec())) {
            for it in items {
                let cases = match &it.value {
                    Constant::Choice { cases, .. } => format!(" ({})", cases.join(", ")),
                    _ => String::new(),
                };
                let timing = if it.maker == "of" {
                    "next start"
                } else {
                    &it.maker
                };
                out += &format!(
                    "  {releases}: {}{cases}, default {}, {timing}\n",
                    kind(&it.value),
                    shown(&it.value)
                );
            }
        }
        if let Err(why) = self.latest(name) {
            out += &format!("  {why}\n");
        }
        out
    }

    pub fn status(&self, name: &str, zone: Option<&LocalZone>) -> String {
        let describe = |v: &Value| {
            let mut plan = v.plan.clone();
            let at = plan
                .at
                .take()
                .map(|at| format!(" from {}", moment(at, zone)))
                .unwrap_or_default();
            let next = if at.is_empty() {
                v.due()
                    .map(|t| format!(", next step {}", moment(t, zone)))
                    .unwrap_or_default()
            } else {
                String::new()
            };
            let differs = |all: &[Export]| all.iter().any(|it| !fits(&it.value, &v.value));
            let fallback: Vec<String> = self
                .groups(name, |all| differs(all).then_some(()))
                .into_iter()
                .map(|(releases, ())| releases)
                .collect();
            let fallback = fallback.join(", ");
            let fallback = if fallback.is_empty() {
                String::new()
            } else {
                format!(" (falls back to the default in {fallback})")
            };
            let share = plan.shares.now;
            let rest = plan.encode();
            let rest = rest.strip_prefix(&share.to_string()).unwrap_or(&rest);
            format!("{} at {share}%{rest}{at}{next}{fallback}", shown(&v.value))
        };
        let mut out = self
            .live(name)
            .map_or_else(|| "each release's default".into(), describe);
        if let Some(waiting) = self.values.get(name).and_then(|s| s.waiting.as_ref()) {
            out += &format!(", waiting: {}", describe(waiting));
        }
        out
    }
}

pub(crate) fn preview(
    before: &Switches,
    after: &Switches,
    name: &str,
    zone: Option<&LocalZone>,
) -> String {
    format!(
        "Now `{name}` uses {}\nAfter this `{name}` uses {}\n{}",
        before.status(name, zone),
        after.status(name, zone),
        after.details(name)
    )
}
