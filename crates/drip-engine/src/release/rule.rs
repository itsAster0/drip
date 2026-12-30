//! Which phones a release in `.next` is for: `android 12.., language hi en, maker acme`.
//! Both the server and the phone use this, and both are tested against the same table in `rule_cases.txt`.
//! `docs/release.md` and `docs/server.md` have the syntax and rules.

use std::fmt::{self, Write};

/// The most bytes of a rule in `.next`.
pub const MAX_RULE: usize = 1024;
/// The most bytes before the signed list in `.next`: share, length and rule.
pub const NEXT_HEAD: usize = 1 + 2 + MAX_RULE;
const MAX_CLAUSES: usize = 16;
const MAX_VALUES: usize = 32;
const MAX_VALUE: usize = 64;

/// Whether this is a valid single-part name for a channel, preview slug, or local group:
/// 1 to 30 of `a-z`, `0-9` and `-`, not starting with `-`.
pub fn is_slug(name: &str) -> bool {
    let good = |c: u8| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-';
    (1..=30).contains(&name.len()) && !name.starts_with('-') && name.bytes().all(good)
}

/// The slug of a preview channel `preview/<slug>`, or `None` for anything else.
pub fn preview_slug(name: &str) -> Option<&str> {
    name.strip_prefix("preview/").filter(|slug| is_slug(slug))
}

/// Whether a phone can have this as its channel: either a regular channel name (`[a-z0-9][a-z0-9-]{0,29}`)
/// or a preview channel `preview/<slug>`. No other `/` is allowed.
pub fn is_channel(name: &str) -> bool {
    is_slug(name) || preview_slug(name).is_some()
}

/// Whether this is a valid local group name (`Updates.set_group`).
pub fn is_group(name: &str) -> bool {
    is_slug(name)
}

/// What a phone knows about itself locally. None of this ever leaves the phone.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Facts {
    /// Major Android version, such as 14. 0 when unknown.
    pub android: u16,
    /// The language that the app is in, such as `hi` or `en-US`.
    pub language: String,
    /// Processor kind: `arm64`, `arm32` or `x86`.
    pub cpu: String,
    /// `Build.MANUFACTURER`.
    pub maker: String,
    /// `Build.MODEL`.
    pub model: String,
    /// Local group set by `Updates.set_group`, such as `qa`. Never leaves the phone.
    pub group: String,
}

/// One fact that a rule can ask about. Adding a new one is one case here and one field on [`Facts`].
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Fact {
    Android,
    Language,
    Cpu,
    Maker,
    Model,
    Group,
}

impl Fact {
    pub const ALL: [Fact; 6] = [
        Fact::Android,
        Fact::Language,
        Fact::Cpu,
        Fact::Maker,
        Fact::Model,
        Fact::Group,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Fact::Android => "android",
            Fact::Language => "language",
            Fact::Cpu => "cpu",
            Fact::Maker => "maker",
            Fact::Model => "model",
            Fact::Group => "group",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|it| it.name() == name)
    }

    fn known_names() -> String {
        let all: Vec<&str> = Self::ALL.iter().map(|it| it.name()).collect();
        all.join(", ")
    }
}

/// An inclusive range of major Android versions, from 1 to 99.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub struct VersionRange {
    pub from: Option<u8>,
    pub to: Option<u8>,
}

impl VersionRange {
    /// Matches nothing, for a value that an older phone doesn't recognize on the wire.
    const NEVER: Self = VersionRange {
        from: Some(255),
        to: Some(0),
    };

    fn fits(self, version: u16) -> bool {
        let Ok(v) = u8::try_from(version) else {
            return false;
        };
        v > 0 && self.from.is_none_or(|a| v >= a) && self.to.is_none_or(|b| v <= b)
    }

    fn parse(text: &str) -> Option<Self> {
        let num = |s: &str| -> Option<u8> {
            let ok = (1..=2).contains(&s.len())
                && s.bytes().all(|b| b.is_ascii_digit())
                && !s.starts_with('0');
            ok.then(|| s.parse().ok()).flatten()
        };
        if let Some((a, b)) = text.split_once("..") {
            if a.is_empty() && b.is_empty() {
                return None;
            }
            let from = if a.is_empty() { None } else { Some(num(a)?) };
            let to = if b.is_empty() { None } else { Some(num(b)?) };
            if let (Some(a), Some(b)) = (from, to)
                && a > b
            {
                return None;
            }
            Some(VersionRange { from, to })
        } else {
            let v = num(text)?;
            Some(VersionRange {
                from: Some(v),
                to: Some(v),
            })
        }
    }

    fn words(self) -> String {
        match (self.from, self.to) {
            (Some(a), Some(b)) if a == b => format!("{a}"),
            (Some(a), Some(b)) => format!("{a} to {b}"),
            (Some(a), None) => format!("{a} or later"),
            (None, Some(b)) => format!("{b} or earlier"),
            (None, None) => String::new(),
        }
    }
}

impl fmt::Display for VersionRange {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match (self.from, self.to) {
            (Some(a), Some(b)) if a == b => write!(f, "{a}"),
            (Some(a), Some(b)) => write!(f, "{a}..{b}"),
            (Some(a), None) => write!(f, "{a}.."),
            (None, Some(b)) => write!(f, "..{b}"),
            (None, None) => Ok(()),
        }
    }
}

#[derive(Clone, PartialEq, Eq, Debug)]
enum Clause {
    Android(Vec<VersionRange>),
    Language(Vec<String>),
    Cpu(Vec<String>),
    Maker(Vec<String>),
    Model(Vec<String>),
    Group(Vec<String>),
    /// A fact name from a newer server that this phone doesn't know. Always means "not me".
    Unknown,
}

impl Clause {
    fn fact(&self) -> Option<Fact> {
        match self {
            Clause::Android(_) => Some(Fact::Android),
            Clause::Language(_) => Some(Fact::Language),
            Clause::Cpu(_) => Some(Fact::Cpu),
            Clause::Maker(_) => Some(Fact::Maker),
            Clause::Model(_) => Some(Fact::Model),
            Clause::Group(_) => Some(Fact::Group),
            Clause::Unknown => None,
        }
    }

    fn fits(&self, facts: &Facts) -> bool {
        match self {
            Clause::Android(ranges) => ranges.iter().any(|it| it.fits(facts.android)),
            Clause::Language(tags) => {
                let phone = facts.language.trim().to_ascii_lowercase();
                !phone.is_empty()
                    && tags.iter().any(|tag| {
                        phone
                            .strip_prefix(tag.as_str())
                            .is_some_and(|rest| rest.is_empty() || rest.starts_with('-'))
                    })
            }
            Clause::Cpu(all) => {
                let phone = facts.cpu.trim();
                all.iter().any(|it| phone.eq_ignore_ascii_case(it))
            }
            Clause::Maker(all) => {
                let phone = facts.maker.trim();
                all.iter().any(|it| phone.eq_ignore_ascii_case(it))
            }
            Clause::Model(all) => {
                let phone = facts.model.trim();
                all.iter().any(|it| phone.eq_ignore_ascii_case(it))
            }
            Clause::Group(all) => {
                let phone = facts.group.trim();
                !phone.is_empty() && all.iter().any(|it| phone.eq_ignore_ascii_case(it))
            }
            Clause::Unknown => false,
        }
    }

    fn words(&self) -> String {
        let joined = |all: &[String]| all.join(" or ");
        match self {
            Clause::Android(ranges) => {
                let parts: Vec<String> = ranges.iter().map(|it| it.words()).collect();
                format!("Android {}", parts.join(" or "))
            }
            Clause::Language(tags) => format!("language {}", joined(tags)),
            Clause::Cpu(all) => joined(all),
            Clause::Maker(all) => format!("maker {}", joined(all)),
            Clause::Model(all) => format!("model {}", joined(all)),
            Clause::Group(all) => format!("group {}", joined(all)),
            Clause::Unknown => String::new(),
        }
    }
}

/// Which phones of a channel get a release in `.next`. Empty means all phones.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Rule {
    clauses: Vec<Clause>,
}

impl Rule {
    pub fn all() -> Self {
        Rule { clauses: vec![] }
    }

    pub fn is_empty(&self) -> bool {
        self.clauses.is_empty()
    }

    /// Reads a rule that a person typed: empty or `all` means all phones. Refuses unknown words and typos.
    pub fn read(text: &str) -> Result<Self, String> {
        let trimmed = text.trim();
        if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("all") {
            return Ok(Rule::all());
        }
        Self::parse(trimmed)
    }

    /// Reads a rule from the server log or a strict input. Empty means all phones.
    pub fn parse(text: &str) -> Result<Self, String> {
        let trimmed = text.trim();
        if trimmed.is_empty() {
            return Ok(Rule::all());
        }
        let raw_clauses = split_clauses(trimmed)?;
        if raw_clauses.len() > MAX_CLAUSES {
            return Err(format!("A rule has at most {MAX_CLAUSES} parts"));
        }
        let mut clauses: Vec<Clause> = Vec::with_capacity(raw_clauses.len());
        let mut seen: Vec<Fact> = Vec::with_capacity(raw_clauses.len());
        for raw in raw_clauses {
            let tokens = tokenize_clause(raw)?;
            let Some((head, values)) = tokens.split_first() else {
                return Err(format!("`{text}` has an empty part"));
            };
            if values.is_empty() {
                return Err(format!("`{head}` needs at least one value"));
            }
            if values.len() > MAX_VALUES {
                return Err(format!("`{head}` has at most {MAX_VALUES} values"));
            }
            let name = head.to_ascii_lowercase();
            let Some(fact) = Fact::from_name(&name) else {
                return Err(format!(
                    "There is no rule word `{head}`. Use {}",
                    Fact::known_names()
                ));
            };
            if seen.contains(&fact) {
                return Err(format!(
                    "`{name}` is in the rule twice. Put all its values after one `{name}`"
                ));
            }
            seen.push(fact);
            clauses.push(build_clause(fact, values, true)?);
        }
        clauses.sort_by_key(Clause::fact);
        let rule = Rule { clauses };
        if rule.to_string().len() > MAX_RULE {
            return Err(format!("The rule is longer than {MAX_RULE} bytes"));
        }
        Ok(rule)
    }

    /// Reads a rule from untrusted `.next` bytes on a phone. Never panics.
    /// Returns `None` on broken syntax or limits; an unknown word becomes "not me".
    pub fn parse_wire(bytes: &[u8]) -> Option<Self> {
        if bytes.len() > MAX_RULE {
            return None;
        }
        let text = str::from_utf8(bytes).ok()?;
        if text.is_empty() {
            return Some(Rule::all());
        }
        let raw_clauses = split_clauses(text).ok()?;
        if raw_clauses.len() > MAX_CLAUSES {
            return None;
        }
        let mut clauses = Vec::with_capacity(raw_clauses.len());
        let mut seen = Vec::with_capacity(raw_clauses.len());
        for raw in raw_clauses {
            let tokens = tokenize_clause(raw).ok()?;
            let (head, values) = tokens.split_first()?;
            if values.is_empty() || values.len() > MAX_VALUES {
                return None;
            }
            let name = head.to_ascii_lowercase();
            if let Some(fact) = Fact::from_name(&name) {
                if seen.contains(&fact) {
                    return None;
                }
                seen.push(fact);
                clauses.push(build_clause(fact, values, false).ok()?);
            } else {
                if !is_word(&name) {
                    return None;
                }
                clauses.push(Clause::Unknown);
            }
        }
        Some(Rule { clauses })
    }

    pub fn fits(&self, facts: &Facts) -> bool {
        self.clauses.iter().all(|it| it.fits(facts))
    }

    /// Plain English for `drip channel` and the dashboard: `Android 12 or later, language en or hi, maker acme`.
    pub fn words(&self) -> String {
        let parts: Vec<String> = self.clauses.iter().map(Clause::words).collect();
        parts.join(", ")
    }
}

impl fmt::Display for Rule {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        for (at, clause) in self.clauses.iter().enumerate() {
            if at > 0 {
                f.write_str(", ")?;
            }
            match clause {
                Clause::Android(ranges) => {
                    f.write_str("android")?;
                    for it in ranges {
                        write!(f, " {it}")?;
                    }
                }
                Clause::Language(all) => write_values(f, "language", all)?,
                Clause::Cpu(all) => write_values(f, "cpu", all)?,
                Clause::Maker(all) => write_values(f, "maker", all)?,
                Clause::Model(all) => write_values(f, "model", all)?,
                Clause::Group(all) => write_values(f, "group", all)?,
                Clause::Unknown => {}
            }
        }
        Ok(())
    }
}

fn write_values(f: &mut fmt::Formatter, name: &str, values: &[String]) -> fmt::Result {
    f.write_str(name)?;
    for it in values {
        f.write_char(' ')?;
        if it.contains([' ', ',']) {
            write!(f, "'{it}'")?;
        } else {
            f.write_str(it)?;
        }
    }
    Ok(())
}

/// Encodes `.next`: share byte, `u16` rule length, canonical rule bytes, then the signed list.
pub fn encode_next(share: u8, rule: &Rule, signed: &[u8]) -> Vec<u8> {
    let text = rule.to_string();
    let len = u16::try_from(text.len()).expect("rule fits u16");
    let mut out = Vec::with_capacity(3 + text.len() + signed.len());
    out.push(share);
    out.extend_from_slice(&len.to_le_bytes());
    out.extend_from_slice(text.as_bytes());
    out.extend_from_slice(signed);
    out
}

/// Decodes untrusted `.next` bytes. Returns `None` when anything in the header or rule is wrong.
pub fn decode_next(bytes: &[u8]) -> Option<(u8, Rule, &[u8])> {
    let [share, lo, hi, rest @ ..] = bytes else {
        return None;
    };
    if *share > 100 {
        return None;
    }
    let len = u16::from_le_bytes([*lo, *hi]) as usize;
    if len > MAX_RULE {
        return None;
    }
    let (rule_bytes, signed) = rest.split_at_checked(len)?;
    let rule = Rule::parse_wire(rule_bytes)?;
    Some((*share, rule, signed))
}

fn build_clause(fact: Fact, values: &[String], strict: bool) -> Result<Clause, String> {
    match fact {
        Fact::Android => {
            let mut ranges = Vec::with_capacity(values.len());
            for raw in values {
                match VersionRange::parse(raw) {
                    Some(range) => ranges.push(range),
                    None if !strict => ranges.push(VersionRange::NEVER),
                    None => {
                        return Err(format!(
                            "`{raw}` isn't an Android version. Write a number from 1 to 99 or a range such as `12..`, `..13` or `12..14`"
                        ));
                    }
                }
            }
            ranges.sort();
            ranges.dedup();
            Ok(Clause::Android(ranges))
        }
        Fact::Language => {
            let mut all = Vec::with_capacity(values.len());
            for raw in values {
                let tag = raw.to_ascii_lowercase();
                if strict && !is_language(&tag) {
                    return Err(format!(
                        "`{raw}` isn't a language tag, such as `en`, `hi` or `pt-br`"
                    ));
                }
                all.push(tag);
            }
            all.sort();
            all.dedup();
            Ok(Clause::Language(all))
        }
        Fact::Cpu => {
            let mut all = Vec::with_capacity(values.len());
            for raw in values {
                let kind = raw.to_ascii_lowercase();
                if strict && !matches!(kind.as_str(), "arm64" | "arm32" | "x86") {
                    return Err(format!(
                        "`{raw}` isn't a processor kind. Use `arm64`, `arm32` or `x86`"
                    ));
                }
                all.push(kind);
            }
            all.sort();
            all.dedup();
            Ok(Clause::Cpu(all))
        }
        Fact::Maker | Fact::Model => {
            let mut all: Vec<String> = values.iter().map(|it| it.to_ascii_lowercase()).collect();
            all.sort();
            all.dedup();
            Ok(match fact {
                Fact::Maker => Clause::Maker(all),
                _ => Clause::Model(all),
            })
        }
        Fact::Group => {
            let mut all = Vec::with_capacity(values.len());
            for raw in values {
                let name = raw.to_ascii_lowercase();
                if strict && !is_group(&name) {
                    return Err(format!(
                        "`{raw}` isn't a group name. Use 1 to 30 of a-z, 0-9 and `-`, not starting with `-`"
                    ));
                }
                if is_group(&name) {
                    all.push(name);
                }
            }
            all.sort();
            all.dedup();
            Ok(Clause::Group(all))
        }
    }
}

fn is_word(text: &str) -> bool {
    let mut bytes = text.bytes();
    let Some(first) = bytes.next() else {
        return false;
    };
    text.len() <= 32
        && first.is_ascii_lowercase()
        && bytes.all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'-' | b'_'))
}

fn is_language(text: &str) -> bool {
    let mut parts = text.split('-');
    let Some(first) = parts.next() else {
        return false;
    };
    let head = (2..=3).contains(&first.len()) && first.bytes().all(|b| b.is_ascii_lowercase());
    let rest = parts.all(|p| {
        (1..=8).contains(&p.len())
            && p.bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
    });
    head && rest
}

fn split_clauses(text: &str) -> Result<Vec<&str>, String> {
    let mut out = Vec::new();
    let mut start = 0;
    let mut in_quote = false;
    for (at, c) in text.char_indices() {
        if c.is_control() || c == '|' {
            return Err("A rule can't have line breaks, control characters or `|`".into());
        }
        if c == '"' {
            return Err(
                "Use single quotes for a value with spaces, such as `model 'pixel 8'`".into(),
            );
        }
        if c == '\'' {
            in_quote = !in_quote;
        } else if c == ',' && !in_quote {
            out.push(&text[start..at]);
            start = at + 1;
        }
    }
    if in_quote {
        return Err("A single quote in the rule isn't closed".into());
    }
    out.push(&text[start..]);
    Ok(out)
}

fn tokenize_clause(text: &str) -> Result<Vec<String>, String> {
    let mut tokens = Vec::new();
    let bytes = text.as_bytes();
    let mut at = 0;
    while at < bytes.len() {
        while at < bytes.len() && bytes[at] == b' ' {
            at += 1;
        }
        if at >= bytes.len() {
            break;
        }
        if bytes[at] == b'\'' {
            at += 1;
            let start = at;
            while at < bytes.len() && bytes[at] != b'\'' {
                at += 1;
            }
            if at >= bytes.len() {
                return Err("A single quote in the rule isn't closed".into());
            }
            let value = text[start..at].trim();
            at += 1;
            if at < bytes.len() && bytes[at] != b' ' {
                return Err("Put a space after a closing single quote".into());
            }
            if value.is_empty() {
                return Err("A quoted value can't be empty".into());
            }
            if value.len() > MAX_VALUE {
                return Err(format!("`{value}` is longer than {MAX_VALUE} bytes"));
            }
            tokens.push(value.to_string());
        } else {
            let start = at;
            while at < bytes.len() && bytes[at] != b' ' {
                if bytes[at] == b'\'' {
                    return Err("Put a space before a single quote".into());
                }
                at += 1;
            }
            let value = &text[start..at];
            if value.len() > MAX_VALUE {
                return Err(format!("`{value}` is longer than {MAX_VALUE} bytes"));
            }
            tokens.push(value.to_string());
        }
    }
    Ok(tokens)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn channel_and_preview_slug_validation_matches_one_rule() {
        for good in [
            "main",
            "beta",
            "0",
            "a-1",
            &"a".repeat(30),
            "preview/a",
            "preview/login-fix",
            &format!("preview/{}", "b".repeat(30)),
        ] {
            assert!(is_channel(good), "expected valid channel: {good}");
        }
        assert_eq!(preview_slug("preview/login-fix"), Some("login-fix"));
        assert_eq!(preview_slug("main"), None);
        assert_eq!(preview_slug("preview"), None);
        for bad in [
            "",
            "-a",
            "Main",
            "a_b",
            "a/b",
            &"a".repeat(31),
            "preview/",
            "preview//x",
            "preview/../x",
            "preview/x/y",
            "Preview/x",
            "preview/X",
            "preview/-x",
            "preview/x%20y",
            "preview/%2e%2e",
            "beta/x",
            &format!("preview/{}", "a".repeat(31)),
        ] {
            assert!(!is_channel(bad), "expected invalid channel: {bad}");
            assert_eq!(preview_slug(bad), None, "expected no slug: {bad}");
        }
        for bad_group in [
            "",
            "-qa",
            "QA",
            "a_b",
            "a/b",
            "preview/x",
            "qa%20",
            &"a".repeat(31),
        ] {
            assert!(!is_group(bad_group), "expected invalid group: {bad_group}");
        }
        assert!(is_group("qa") && is_group("qa-1") && is_group(&"g".repeat(30)));
    }
}
