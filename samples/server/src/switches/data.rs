//! The overrides of one app, their stored text and the bytes phones read.
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use drip_code::exports::{Constant, Export};
use drip_release::when;
use drip_engine::release::encode_next;
use drip_server_core::{Hours, Rollout, Rule, Shares};

use super::Declarations;

pub(crate) const LIMIT: usize = 65_536;
pub(crate) const MAX_FIELDS: usize = 128;
const HEADER: &str = "drip switches 1\n";
const MAX_TIME: u64 = 253_402_300_799;
const MAX_WAIT: u64 = 90 * 86_400;

/// One value with its plan. Time is in Unix seconds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Value {
    pub value: Constant,
    pub plan: Rollout,
    pub since: u64,
}

/// The live override and the one waiting for its moment.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Setting {
    pub live: Option<Value>,
    pub waiting: Option<Value>,
}

/// What somebody asks to do with one switch.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    Set(Constant, Rollout),
    Stop,
    Cancel,
    Begin,
    Step,
}

/// All overrides of an app, by switch name.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Switches {
    pub values: BTreeMap<String, Setting>,
}

pub(crate) fn identifier(s: &str) -> bool {
    s.as_bytes().first().is_some_and(u8::is_ascii_alphabetic)
        && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

pub(crate) fn name(s: &str) -> bool {
    s.len() <= 64 && identifier(s)
}

#[cfg(test)]
fn short(bytes: &mut &[u8]) -> Option<String> {
    let (len, body) = bytes.split_first()?;
    let (s, rest) = body.split_at_checked(usize::from(*len))?;
    *bytes = rest;
    Some(str::from_utf8(s).ok()?.into())
}

/// Reads one wire value `V`, the same bytes that phones read.
pub(crate) fn read_value(bytes: &mut &[u8]) -> Option<Constant> {
    let [kind, lo, hi, body @ ..] = *bytes else {
        return None;
    };
    let (data, rest) = body.split_at_checked(usize::from(u16::from_le_bytes([*lo, *hi])))?;
    *bytes = rest;
    Some(match (kind, data) {
        (1, [b @ 0..=1]) => Constant::Bool(*b == 1),
        (2, _) => Constant::Int(i64::from_le_bytes(data.try_into().ok()?)),
        (3, _) => {
            let bits = u64::from_le_bytes(data.try_into().ok()?);
            if !f64::from_bits(bits).is_finite() {
                return None;
            }
            Constant::Num(bits)
        }
        (4, _) if data.len() <= 1024 => Constant::Text(str::from_utf8(data).ok()?.into()),
        (5, mut body) => {
            let ty = short(&mut body)?;
            let case = short(&mut body)?;
            if !body.is_empty()
                || ty.len() > 255
                || !ty.contains('.')
                || !ty.split('.').all(identifier)
                || !name(&case)
            {
                return None;
            }
            Constant::Choice {
                ty,
                case,
                cases: vec![],
            }
        }
        _ => return None,
    })
}

/// Writes one wire value `V`.
pub(crate) fn wire(value: &Constant) -> Vec<u8> {
    let mut out = vec![0; 3];
    out[0] = match value {
        Constant::Bool(b) => {
            out.push(u8::from(*b));
            1
        }
        Constant::Int(n) => {
            out.extend(n.to_le_bytes());
            2
        }
        Constant::Num(n) => {
            out.extend(n.to_le_bytes());
            3
        }
        Constant::Text(s) => {
            out.extend(s.as_bytes());
            4
        }
        Constant::Choice { ty, case, .. } => {
            for s in [ty, case] {
                out.push(s.len() as u8);
                out.extend(s.as_bytes());
            }
            5
        }
    };
    let len = (out.len() - 3) as u16;
    out[1..3].copy_from_slice(&len.to_le_bytes());
    out
}

pub(crate) fn fits(default: &Constant, value: &Constant) -> bool {
    match (default, value) {
        (Constant::Bool(_), Constant::Bool(_)) | (Constant::Int(_), Constant::Int(_)) => true,
        (Constant::Num(_), Constant::Num(bits)) => f64::from_bits(*bits).is_finite(),
        (Constant::Text(_), Constant::Text(s)) => s.len() <= 1024,
        (
            Constant::Choice { ty, cases, .. },
            Constant::Choice {
                ty: other, case, ..
            },
        ) => ty == other && cases.contains(case),
        _ => false,
    }
}

pub(crate) fn shown(v: &Constant) -> String {
    match v {
        Constant::Bool(b) => if *b { "on" } else { "off" }.into(),
        Constant::Int(n) => n.to_string(),
        Constant::Num(bits) => format!("{:?}", f64::from_bits(*bits)),
        Constant::Text(s) => format!("{s:?}"),
        Constant::Choice { case, .. } => format!(".{case}"),
    }
}

pub(crate) fn kind(value: &Constant) -> &str {
    match value {
        Constant::Bool(_) => "bool",
        Constant::Int(_) => "int",
        Constant::Num(_) => "num",
        Constant::Text(_) => "text",
        Constant::Choice { ty, .. } => ty,
    }
}

fn check_start(at: u64, now: u64) -> Result<(), String> {
    if at <= now {
        return Err("That time has passed already. Leave out `--at` to begin now".into());
    }
    if at > now.saturating_add(MAX_WAIT) {
        return Err("`--at` can be at most 90 days ahead".into());
    }
    Ok(())
}

/// Every switch a release declares or an override names.
pub(crate) fn names(declarations: &Declarations, switches: &Switches) -> BTreeSet<String> {
    declarations
        .names()
        .into_iter()
        .map(String::from)
        .chain(switches.values.keys().cloned())
        .collect()
}

/// The releases for which `what` says the same, newest first. One that says nothing ends a group.
fn groups<T: PartialEq>(
    declarations: &Declarations,
    name: &str,
    what: impl Fn(&[Export]) -> Option<T>,
) -> Vec<(String, T)> {
    let mut groups: Vec<(u64, u64, T)> = vec![];
    let mut open = false;
    for (&number, fields) in declarations.releases.iter().rev() {
        let said = fields.get(name).map(Vec::as_slice).and_then(&what);
        let before = open;
        open = said.is_some();
        match (said, groups.last_mut()) {
            (Some(said), Some((first, _, last))) if before && *last == said => *first = number,
            (Some(said), _) => groups.push((number, number, said)),
            (None, _) => {}
        }
    }
    groups
        .into_iter()
        .map(|(first, last, it)| match last - first {
            0 => (format!("release {last}"), it),
            _ => (format!("releases {first} to {last}"), it),
        })
        .collect()
}

/// Declarations by release: the default, cases and timing of one switch.
pub(crate) fn details(declarations: &Declarations, name: &str) -> String {
    let mut out = String::new();
    for (releases, items) in groups(declarations, name, |all| Some(all.to_vec())) {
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
    if let Err(why) = declarations.latest(name) {
        out += &format!("  {why}\n");
    }
    out
}

/// What one switch does now: its value, plan, next step and where older releases fall back.
pub(crate) fn status(
    switches: &Switches,
    declarations: &Declarations,
    name: &str,
) -> String {
    let describe = |v: &Value| {
        let mut plan = v.plan.clone();
        let at = plan
            .at
            .take()
            .map(|at| format!(" from {}", when(at)))
            .unwrap_or_default();
        let next = if at.is_empty() {
            v.due()
                .map(|t| format!(", next step {}", when(t)))
                .unwrap_or_default()
        } else {
            String::new()
        };
        let differs = |all: &[Export]| all.iter().any(|it| !fits(&it.value, &v.value));
        let fallback: Vec<String> = groups(declarations, name, |all| differs(all).then_some(()))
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
        format!(
            "{} at {share}%{rest}{at}{next}{fallback}",
            shown(&v.value)
        )
    };
    let mut out = switches
        .values
        .get(name)
        .and_then(|setting| setting.live.as_ref())
        .map_or_else(|| "each release's default".into(), describe);
    if let Some(waiting) = switches
        .values
        .get(name)
        .and_then(|setting| setting.waiting.as_ref())
    {
        out += &format!(", waiting: {}", describe(waiting));
    }
    out
}

impl Value {
    /// When the next step of its plan is due, shifted into its hours.
    pub fn due(&self) -> Option<u64> {
        let first = self.plan.shares.then.first()?;
        let base = self.since.saturating_add(first.wait);
        Some(self.plan.hours.map_or(base, |h| h.next_at_or_after(base)))
    }

    fn bytes(&self) -> Vec<u8> {
        encode_next(self.plan.shares.now, &self.plan.rule, &wire(&self.value))
    }
}

impl Switches {
    /// The action that is due for a switch, if any.
    pub fn due(&self, name: &str, now: u64) -> Option<Action> {
        let setting = self.values.get(name)?;
        if setting
            .waiting
            .as_ref()
            .and_then(|v| v.plan.at)
            .is_some_and(|at| at <= now)
        {
            return Some(Action::Begin);
        }
        let live = setting.live.as_ref()?;
        (live.due()? <= now && live.plan.hours.is_none_or(|h| h.allows(now)))
            .then_some(Action::Step)
    }

    /// Applies one action against the newest declarations, or says why it can't.
    pub fn apply(
        &mut self,
        declarations: &Declarations,
        field: &str,
        action: &Action,
        now: u64,
    ) -> Result<(), String> {
        if now > MAX_TIME {
            return Err("Invalid switch timestamp".into());
        }
        let mut next = self.values.get(field).cloned().unwrap_or_default();
        match action {
            Action::Set(value, plan) => {
                let default = declarations.latest(field)?;
                if !fits(&default.value, value) {
                    return Err(format!(
                        "Wrong value for `{field}`. Its default is {}",
                        shown(&default.value)
                    ));
                }
                let value = Value {
                    value: value.clone(),
                    plan: plan.clone(),
                    since: now,
                };
                if let Some(at) = plan.at {
                    check_start(at, now)?;
                    next.waiting = Some(value);
                } else {
                    next.live = Some(value);
                    next.waiting = None;
                }
            }
            Action::Stop => {
                if self.values.remove(field).is_none() {
                    return Err(format!("No override to stop for `{field}`"));
                }
                return Ok(());
            }
            Action::Cancel => {
                next.waiting
                    .take()
                    .ok_or_else(|| format!("No waiting change for `{field}`"))?;
            }
            Action::Begin | Action::Step if self.due(field, now).as_ref() != Some(action) => {
                return Err("That change isn't due".into());
            }
            Action::Begin => {
                let mut value = next.waiting.take().ok_or("No waiting change")?;
                value.plan.at = None;
                value.since = now;
                next.live = Some(value);
            }
            Action::Step => {
                let live = next.live.as_mut().ok_or("No active plan")?;
                let shares = &mut live.plan.shares;
                shares.now = shares.then.remove(0).share;
                live.since = now;
            }
        }
        if next.live.is_none() && next.waiting.is_none() {
            self.values.remove(field);
            return Ok(());
        }
        // Reserve the larger of the active and waiting entry for each name.
        let size = |name: &str, s: &Setting| {
            1 + name.len()
                + s.live
                    .iter()
                    .chain(&s.waiting)
                    .map(|v| v.bytes().len())
                    .max()
                    .unwrap_or(0)
        };
        let others = self.values.iter().filter(|(key, _)| key.as_str() != field);
        if others.clone().count() >= MAX_FIELDS {
            return Err("At most 128 switches can be set at once".into());
        }
        if 6 + size(field, &next) + others.map(|(key, v)| size(key, v)).sum::<usize>() > LIMIT {
            return Err("These switches and waiting changes would take more than 64 KiB".into());
        }
        self.values.insert(field.into(), next);
        Ok(())
    }

    /// The complete public file `DSW1`.
    pub fn file(&self) -> Vec<u8> {
        let mut out = b"DSW1\0\0".to_vec();
        for (name, setting) in &self.values {
            if let Some(live) = &setting.live {
                let count = u16::from_le_bytes([out[4], out[5]]) + 1;
                out[4..6].copy_from_slice(&count.to_le_bytes());
                out.push(name.len() as u8);
                out.extend(name.as_bytes());
                out.extend(live.bytes());
            }
        }
        out
    }

    /// Writes the stored text with its version at the beginning.
    pub fn encode(&self) -> String {
        let mut out = String::from(HEADER);
        for (name, setting) in &self.values {
            for (waiting, value) in [(false, &setting.live), (true, &setting.waiting)] {
                let Some(value) = value else {
                    continue;
                };
                let slot = match (&value.value, waiting) {
                    (Constant::Bool(_), false) => 'b',
                    (Constant::Bool(_), true) => 'B',
                    (Constant::Int(_), false) => 'i',
                    (Constant::Int(_), true) => 'I',
                    (Constant::Num(_), false) => 'n',
                    (Constant::Num(_), true) => 'N',
                    (Constant::Text(_), false) => 't',
                    (Constant::Text(_), true) => 'T',
                    (Constant::Choice { .. }, false) => 'e',
                    (Constant::Choice { .. }, true) => 'E',
                };
                let _ = write!(out, "{name} {slot}");
                write_value(&mut out, &value.value);
                let since = (!waiting && !value.plan.shares.then.is_empty()).then_some(value.since);
                write_plan(&mut out, &value.plan, since);
                out.push('\n');
            }
        }
        out
    }

    /// Reads stored text strictly, refusing any other form.
    pub fn decode(text: &str) -> Result<Self, String> {
        let Some(rest) = text.strip_prefix(HEADER) else {
            return Err("The switches value has no version at its start".into());
        };
        if !rest.is_empty() && !rest.ends_with('\n') {
            return Err("The switches value is cut short".into());
        }
        let mut values: BTreeMap<String, Setting> = BTreeMap::new();
        for line in rest.split_terminator('\n') {
            if line.is_empty() {
                return Err("The switches value has an empty line".into());
            }
            let (field, token) = line
                .split_once(' ')
                .ok_or_else(|| "A switch line has no value".to_string())?;
            if !name(field) {
                return Err("A switch name isn't right".into());
            }
            let (token, suffix) = match token.split_once(';') {
                Some((token, suffix)) => (token, Some(suffix)),
                None => (token, None),
            };
            let mut chars = token.chars();
            let slot = chars
                .next()
                .ok_or_else(|| "A switch value has no kind".to_string())?;
            let body = chars.as_str();
            let waiting = slot.is_ascii_uppercase();
            let kind = slot.to_ascii_lowercase();
            let value = read_text_value(kind, body)?;
            let (plan, since) = read_plan(suffix, !waiting)?;
            if waiting && plan.at.is_none() {
                return Err("A waiting switch has no moment".into());
            }
            if !waiting && plan.at.is_some() {
                return Err("A live switch can't have a waiting moment".into());
            }
            let value = Value { value, plan, since };
            let setting = values.entry(field.into()).or_default();
            if waiting {
                if setting.waiting.replace(value).is_some() {
                    return Err("A switch has two waiting values".into());
                }
            } else if setting.live.replace(value).is_some() {
                return Err("A switch has two live values".into());
            }
        }
        let out = Self { values };
        if out.encode() != text {
            return Err("The switches value isn't in its one form".into());
        }
        Ok(out)
    }
}

fn escape_text(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if c.is_ascii() && (c <= ' ' || c == '\x7f' || c == '%' || c == ';') {
            let mut buffer = [0; 4];
            for byte in c.encode_utf8(&mut buffer).bytes() {
                let _ = write!(out, "%{byte:02x}");
            }
        } else {
            out.push(c);
        }
    }
    out
}

fn unescape_text(text: &str) -> Result<String, String> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        if bytes[at] == b'%' {
            let hex = text
                .get(at + 1..at + 3)
                .filter(|it| it.bytes().all(|b| b.is_ascii_hexdigit()))
                .ok_or_else(|| "A percent escape is damaged".to_string())?;
            let byte = u8::from_str_radix(hex, 16).map_err(|_| "A percent escape is damaged")?;
            out.push(byte);
            at += 3;
        } else {
            out.push(bytes[at]);
            at += 1;
        }
    }
    String::from_utf8(out).map_err(|_| "A switch text isn't UTF-8".into())
}

fn escape_plan_text(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '%' => out.push_str("%25"),
            ';' => out.push_str("%3b"),
            other => out.push(other),
        }
    }
    out
}

fn unescape_plan_text(text: &str) -> Result<String, String> {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '%' {
            out.push(c);
            continue;
        }
        let first = chars.next().ok_or("A plan escape is damaged")?;
        let second = chars.next().ok_or("A plan escape is damaged")?;
        let hex: String = [first, second].into_iter().collect();
        let byte = u8::from_str_radix(&hex, 16).map_err(|_| "A plan escape is damaged")?;
        if byte > 0x7f {
            return Err("A plan escape is damaged".into());
        }
        out.push(char::from(byte));
    }
    Ok(out)
}

fn write_value(out: &mut String, value: &Constant) {
    match value {
        Constant::Bool(b) => out.push(if *b { '1' } else { '0' }),
        Constant::Int(n) => {
            let _ = write!(out, "{n}");
        }
        Constant::Num(bits) => {
            let _ = write!(out, "{bits:016x}");
        }
        Constant::Text(s) => out.push_str(&escape_text(s)),
        Constant::Choice { ty, case, .. } => {
            let _ = write!(out, "{ty},{case}");
        }
    }
}

fn read_text_value(kind: char, body: &str) -> Result<Constant, String> {
    match kind {
        'b' => match body {
            "0" => Ok(Constant::Bool(false)),
            "1" => Ok(Constant::Bool(true)),
            _ => Err("A switch bool isn't 0 or 1".into()),
        },
        'i' => {
            let n = body
                .parse::<i64>()
                .map_err(|_| "A switch int isn't a whole number".to_string())?;
            if n.to_string() != body {
                return Err("A switch int isn't in its one form".into());
            }
            Ok(Constant::Int(n))
        }
        'n' => {
            if body.len() != 16 || !body.bytes().all(|b| b.is_ascii_hexdigit()) {
                return Err("A switch num isn't 16 hex digits".into());
            }
            let bits = u64::from_str_radix(body, 16).map_err(|_| "A switch num is damaged")?;
            if !f64::from_bits(bits).is_finite() {
                return Err("A switch num isn't finite".into());
            }
            Ok(Constant::Num(bits))
        }
        't' => {
            let text = unescape_text(body)?;
            if text.len() > 1024 {
                return Err("Switch text can have at most 1024 bytes".into());
            }
            Ok(Constant::Text(text))
        }
        'e' => {
            let (ty, case) = body.split_once(',').ok_or("A switch choice is damaged")?;
            if ty.len() > 255 || !ty.contains('.') || !ty.split('.').all(identifier) || !name(case)
            {
                return Err("A switch choice is damaged".into());
            }
            Ok(Constant::Choice {
                ty: ty.into(),
                case: case.into(),
                cases: vec![],
            })
        }
        _ => Err("A switch kind is unknown".into()),
    }
}

const DIGITS: &[u8] =
    b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz!#$&()*+,-./:<=>?@[]^_`";

fn base85(mut n: u64) -> String {
    if n == 0 {
        return "0".into();
    }
    let mut out = vec![];
    while n > 0 {
        out.push(DIGITS[(n % 85) as usize] as char);
        n /= 85;
    }
    out.reverse();
    out.into_iter().collect()
}

fn read_base85(text: &str) -> Result<u64, String> {
    if text.is_empty() {
        return Err("A plan number is empty".into());
    }
    let mut n = 0u64;
    for c in text.bytes() {
        let digit = DIGITS
            .iter()
            .position(|it| *it == c)
            .ok_or_else(|| "A plan number is damaged".to_string())?;
        n = n
            .checked_mul(85)
            .and_then(|it| it.checked_add(digit as u64))
            .ok_or_else(|| "A plan number is too large".to_string())?;
    }
    (base85(n) == text)
        .then_some(n)
        .ok_or_else(|| "A plan number isn't in its one form".into())
}

fn write_plan(out: &mut String, plan: &Rollout, since: Option<u64>) {
    let mut parts = vec![];
    if plan.shares != Shares::all() {
        parts.push(format!("s{}", plan.shares));
    }
    if !plan.rule.is_empty() {
        parts.push(format!("r{}", escape_plan_text(&plan.rule.to_string())));
    }
    if let Some(hours) = plan.hours {
        parts.push(format!("h{}", escape_plan_text(&hours.to_string())));
    }
    if let Some(at) = plan.at {
        parts.push(format!("a{}", base85(at)));
    }
    if let Some(since) = since {
        parts.push(format!("t{}", base85(since)));
    }
    if !parts.is_empty() {
        out.push(';');
        out.push_str(&parts.join(";"));
    }
}

fn read_plan(suffix: Option<&str>, live: bool) -> Result<(Rollout, u64), String> {
    let mut plan = Rollout {
        shares: Shares::all(),
        rule: Rule::all(),
        hours: None,
        at: None,
    };
    let mut since = None;
    if let Some(suffix) = suffix {
        if suffix.is_empty() {
            return Err("A switch plan is empty".into());
        }
        for part in suffix.split(';') {
            let (tag, value) = part.split_at_checked(1).ok_or("A switch plan is damaged")?;
            match tag {
                "s" => plan.shares = Shares::read(value)?,
                "r" => plan.rule = Rule::parse(&unescape_plan_text(value)?)?,
                "h" => {
                    plan.hours = Some(
                        Hours::decode(value)
                            .ok_or_else(|| "A switch step window is damaged".to_string())?,
                    )
                }
                "a" => plan.at = Some(read_base85(value)?),
                "t" => {
                    if since.replace(read_base85(value)?).is_some() {
                        return Err("A switch plan has two times".into());
                    }
                }
                _ => return Err("A switch plan has an unknown part".into()),
            }
        }
    }
    if plan.shares.then.is_empty() && since.is_some() {
        return Err("A switch without steps has no start time".into());
    }
    if !live && since.is_some() {
        return Err("A waiting switch has no start time".into());
    }
    Ok((plan, since.unwrap_or(0)))
}

/// Whether these bytes are a complete public switch file.
#[cfg(test)]
pub(crate) fn valid_file(bytes: &[u8]) -> bool {
    fn check(mut bytes: &[u8]) -> Option<()> {
        let [lo, hi, rest @ ..] = bytes.strip_prefix(b"DSW1")? else {
            return None;
        };
        let count = usize::from(u16::from_le_bytes([*lo, *hi]));
        if count > MAX_FIELDS {
            return None;
        }
        bytes = rest;
        let mut last = String::new();
        for _ in 0..count {
            let field = short(&mut bytes)?;
            if !name(&field) || field <= last {
                return None;
            }
            last = field;
            let (_, _, rest) = drip_engine::release::decode_next(bytes)?;
            bytes = rest;
            read_value(&mut bytes)?;
        }
        bytes.is_empty().then_some(())
    }
    bytes.len() <= LIMIT && check(bytes).is_some()
}
