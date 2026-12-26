//! Switch declarations come from checked release lists. Keep distinct sets in the log so
//! replay, the dashboard and the command all check a change against the same release.
use std::collections::{BTreeMap, BTreeSet};

use drip_code::exports::{self, Constant, Export};
use drip_engine::release::{decode_next, encode_next};

use crate::{Change, Rollout, hex, state, unhex};

mod edit;
pub(crate) use edit::preview;
pub use edit::{Edit, kind};

pub(crate) const LIMIT: usize = 65536;

pub(crate) fn defaults(lists: Vec<Vec<Export>>) -> Vec<Vec<u8>> {
    let mut sets = BTreeSet::new();
    for mut list in lists {
        list.retain(|it| it.plugin == "switches");
        if !list.is_empty() {
            sets.insert(exports::encode(&list).expect("subset of a checked list"));
        }
    }
    sets.into_iter().collect()
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Switches {
    pub declarations: BTreeMap<u64, BTreeMap<String, Vec<Export>>>,
    pub values: BTreeMap<String, Setting>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Setting {
    pub live: Option<Value>,
    pub waiting: Option<Value>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Value {
    pub value: Constant,
    pub plan: Rollout,
    pub since: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    Set(Constant, Rollout),
    Stop,
    Cancel,
    Begin,
    Step,
}

fn identifier(s: &str) -> bool {
    s.as_bytes().first().is_some_and(u8::is_ascii_alphabetic)
        && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

fn name(s: &str) -> bool {
    s.len() <= 64 && identifier(s)
}

fn short(bytes: &mut &[u8]) -> Option<String> {
    let (len, body) = bytes.split_first()?;
    let (s, rest) = body.split_at_checked(usize::from(*len))?;
    *bytes = rest;
    Some(str::from_utf8(s).ok()?.into())
}

// A choice on the wire carries its type and case. The list alone supplies the allowed cases.
fn read_value(bytes: &mut &[u8]) -> Option<Constant> {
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

fn wire(value: &Constant) -> Vec<u8> {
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

pub fn fits(default: &Constant, value: &Constant) -> bool {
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

pub(crate) fn decode(rest: &str) -> Option<Change> {
    if rest.len() > 6144 {
        return None;
    }
    let mut fields = rest.split(' ');
    let field = fields.next()?;
    if !name(field) {
        return None;
    }
    let action = match (fields.next()?, fields.next()?, fields.next()?) {
        ("set", v, p) if v.len() <= 2054 => {
            let bytes = unhex(v)?;
            let mut bytes = bytes.as_slice();
            let value = read_value(&mut bytes)?;
            if !bytes.is_empty() {
                return None;
            }
            let plan = Rollout::decode(str::from_utf8(&unhex(p)?).ok()?)?;
            Action::Set(value, plan)
        }
        ("stop", "-", "-") => Action::Stop,
        ("cancel", "-", "-") => Action::Cancel,
        ("begin", "-", "-") => Action::Begin,
        ("step", "-", "-") => Action::Step,
        _ => return None,
    };
    Some(Change::Switch(field.into(), action))
}

impl Action {
    pub(crate) fn encode(&self) -> String {
        match self {
            Self::Set(v, p) => format!("set {} {}", hex(&wire(v)), hex(p.encode().as_bytes())),
            Self::Stop => "stop - -".into(),
            Self::Cancel => "cancel - -".into(),
            Self::Begin => "begin - -".into(),
            Self::Step => "step - -".into(),
        }
    }

    pub(crate) fn describe(&self, name: &str) -> String {
        match self {
            Self::Set(v, p) => format!("set switch `{name}` to {} ({})", shown(v), p.encode()),
            Self::Stop => format!("stopped switch `{name}`"),
            Self::Cancel => format!("took back the waiting change to switch `{name}`"),
            Self::Begin => format!("began the waiting change to switch `{name}`"),
            Self::Step => format!("advanced the plan for switch `{name}`"),
        }
    }
}

pub fn shown(v: &Constant) -> String {
    match v {
        Constant::Bool(b) => if *b { "on" } else { "off" }.into(),
        Constant::Int(n) => n.to_string(),
        Constant::Num(bits) => format!("{:?}", f64::from_bits(*bits)),
        Constant::Text(s) => format!("{s:?}"),
        Constant::Choice { case, .. } => format!(".{case}"),
    }
}

impl Value {
    pub fn due(&self) -> Option<u64> {
        state::due(self.since, &self.plan.shares.then, self.plan.hours)
    }

    fn bytes(&self) -> Vec<u8> {
        encode_next(self.plan.shares.now, &self.plan.rule, &wire(&self.value))
    }
}

impl Switches {
    pub(crate) fn record(&mut self, n: u64, sets: &[Vec<u8>], count: usize) -> Result<(), String> {
        if sets.len() > count || sets.windows(2).any(|p| p[0] >= p[1]) {
            return Err("Invalid switch declarations".into());
        }
        let mut names = BTreeMap::<String, Vec<Export>>::new();
        for bytes in sets {
            let all = exports::decode(bytes)?;
            if all.is_empty() || exports::encode(&all)? != *bytes {
                return Err("Invalid switch defaults".into());
            }
            for it in all {
                if it.plugin != "switches" {
                    return Err("Not a switch".into());
                }
                let items = names.entry(it.name.clone()).or_default();
                if !items.contains(&it) {
                    items.push(it);
                }
            }
        }
        self.declarations.insert(n, names);
        Ok(())
    }

    pub fn latest(&self, field: &str) -> Result<&Export, String> {
        let Some((_, names)) = self.declarations.last_key_value() else {
            return Err("No release yet".into());
        };
        match names.get(field).map(Vec::as_slice) {
            Some([one]) if matches!(one.maker.as_str(), "of" | "live") => Ok(one),
            Some(_) => Err(format!(
                "The newest builds disagree about `{field}` or use an unknown timing"
            )),
            None => Err(format!("The newest release has no switch `{field}`")),
        }
    }

    pub(crate) fn due(&self, name: &str, now: u64) -> Option<Action> {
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

    pub(crate) fn apply(&mut self, field: &str, action: &Action, now: u64) -> Result<(), String> {
        // A damaged log must not pass an arbitrary u64 into local calendar arithmetic.
        if now > 253_402_300_799 {
            return Err("Invalid switch timestamp".into());
        }
        let mut next = self.values.get(field).cloned().unwrap_or_default();
        match action {
            Action::Set(value, plan) => {
                let default = self.latest(field)?;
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
                    state::check_start(at, now)?;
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
        // Steps only change a single byte. Reserve the larger of the current and scheduled
        // entries for each name, even if several timers run in a different order after a restart.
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
        if others.clone().count() >= 128 {
            return Err("At most 128 switches can be set at once".into());
        }
        if 6 + size(field, &next) + others.map(|(key, v)| size(key, v)).sum::<usize>() > LIMIT {
            return Err("These switches and waiting changes would take more than 64 KiB".into());
        }
        self.values.insert(field.into(), next);
        Ok(())
    }

    pub fn file(&self) -> Vec<u8> {
        let mut out = b"DSW1\0\0".to_vec();
        for (name, s) in &self.values {
            if let Some(live) = &s.live {
                out[4] += 1;
                out.push(name.len() as u8);
                out.extend(name.as_bytes());
                out.extend(live.bytes());
            }
        }
        out
    }
}

pub(crate) fn valid_file(bytes: &[u8]) -> bool {
    fn check(mut bytes: &[u8]) -> Option<()> {
        let [count, 0, rest @ ..] = bytes.strip_prefix(b"DSW1")? else {
            return None;
        };
        if *count > 128 {
            return None;
        }
        bytes = rest;
        let mut last = String::new();
        for _ in 0..*count {
            let field = short(&mut bytes)?;
            if !name(&field) || field <= last {
                return None;
            }
            last = field;
            let (_, _, rest) = decode_next(bytes)?;
            bytes = rest;
            read_value(&mut bytes)?;
        }
        bytes.is_empty().then_some(())
    }
    bytes.len() <= LIMIT && check(bytes).is_some()
}
