//! Plain Rust value tree for calling Drip functions and turning results into JSON.

use std::collections::BTreeMap;
use std::fmt::Write as _;

/// A value crossing the border between Rust and an exported Drip function.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Nil,
    Bool(bool),
    Int(i64),
    Num(f64),
    Text(String),
    /// Days since `1970-01-01` (no time zone).
    Date(i64),
    /// Milliseconds since `1970-01-01T00:00:00Z`.
    Time(i64),
    /// Signed length of time in milliseconds.
    Duration(i64),
    List(Vec<Value>),
    /// Preserves Drip's insertion order.
    Map(Vec<(Value, Value)>),
    /// Record fields addressed by their Drip field names.
    Record(BTreeMap<String, Value>),
    /// Enum case addressed by its Drip case name and positional payload values.
    Enum {
        case: String,
        values: Vec<Value>,
    },
}

impl Value {
    /// Builds a `Value::Record` from `(field_name, value)` pairs.
    pub fn record<K, V>(fields: impl IntoIterator<Item = (K, V)>) -> Self
    where
        K: Into<String>,
        V: Into<Value>,
    {
        Self::Record(
            fields
                .into_iter()
                .map(|(k, v)| (k.into(), v.into()))
                .collect(),
        )
    }

    /// Builds a `Value::Enum` with payload values.
    pub fn case(name: impl Into<String>, values: Vec<Value>) -> Self {
        Self::Enum {
            case: name.into(),
            values,
        }
    }

    /// Builds a `Value::Enum` with no payload values.
    pub fn unit_case(name: impl Into<String>) -> Self {
        Self::Enum {
            case: name.into(),
            values: Vec::new(),
        }
    }

    pub fn is_nil(&self) -> bool {
        matches!(self, Self::Nil)
    }

    pub fn as_bool(&self) -> Option<bool> {
        match *self {
            Self::Bool(b) => Some(b),
            _ => None,
        }
    }

    pub fn as_int(&self) -> Option<i64> {
        match *self {
            Self::Int(n) => Some(n),
            _ => None,
        }
    }

    pub fn as_num(&self) -> Option<f64> {
        match *self {
            Self::Num(n) => Some(n),
            _ => None,
        }
    }

    pub fn as_text(&self) -> Option<&str> {
        match self {
            Self::Text(s) => Some(s),
            _ => None,
        }
    }

    pub fn as_date(&self) -> Option<i64> {
        match *self {
            Self::Date(d) => Some(d),
            _ => None,
        }
    }

    pub fn as_time(&self) -> Option<i64> {
        match *self {
            Self::Time(ms) => Some(ms),
            _ => None,
        }
    }

    pub fn as_duration(&self) -> Option<i64> {
        match *self {
            Self::Duration(ms) => Some(ms),
            _ => None,
        }
    }

    pub fn as_list(&self) -> Option<&[Value]> {
        match self {
            Self::List(items) => Some(items),
            _ => None,
        }
    }

    pub fn as_map(&self) -> Option<&[(Value, Value)]> {
        match self {
            Self::Map(entries) => Some(entries),
            _ => None,
        }
    }

    pub fn as_record(&self) -> Option<&BTreeMap<String, Value>> {
        match self {
            Self::Record(fields) => Some(fields),
            _ => None,
        }
    }

    pub fn field(&self, name: &str) -> Option<&Value> {
        self.as_record()?.get(name)
    }

    pub fn as_enum(&self) -> Option<(&str, &[Value])> {
        match self {
            Self::Enum { case, values } => Some((case, values)),
            _ => None,
        }
    }

    /// Short human-readable kind name for shape error messages.
    pub(crate) fn kind_name(&self) -> &'static str {
        match self {
            Self::Nil => "nil",
            Self::Bool(_) => "bool",
            Self::Int(_) => "int",
            Self::Num(_) => "num",
            Self::Text(_) => "text",
            Self::Date(_) => "date",
            Self::Time(_) => "time",
            Self::Duration(_) => "duration",
            Self::List(_) => "list",
            Self::Map(_) => "map",
            Self::Record(_) => "record",
            Self::Enum { .. } => "enum",
        }
    }

    /// Serializes this value to a single-line JSON string matching Drip's `plugins/json.drip` format.
    pub fn to_json(&self) -> String {
        let mut out = String::new();
        self.write_json(&mut out);
        out
    }

    /// Appends this value as JSON into `out`.
    pub fn write_json(&self, out: &mut String) {
        match self {
            Self::Nil => out.push_str("null"),
            Self::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
            Self::Int(n) | Self::Duration(n) => {
                let _ = write!(out, "{n}");
            }
            Self::Num(n) => {
                if n.is_finite() {
                    if *n == 0.0 && n.is_sign_negative() {
                        out.push_str("-0");
                    } else {
                        let _ = write!(out, "{n}");
                    }
                } else {
                    out.push_str("null");
                }
            }
            Self::Text(s) => write_json_string(s, out),
            Self::Date(days) => write_json_string(&format_date(*days), out),
            Self::Time(ms) => write_json_string(&format_time(*ms), out),
            Self::List(items) => {
                out.push('[');
                for (i, item) in items.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    item.write_json(out);
                }
                out.push(']');
            }
            Self::Map(entries) => {
                out.push('{');
                for (i, (k, v)) in entries.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    write_json_key(k, out);
                    out.push(':');
                    v.write_json(out);
                }
                out.push('}');
            }
            Self::Record(fields) => {
                out.push('{');
                for (i, (k, v)) in fields.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    write_json_string(k, out);
                    out.push(':');
                    v.write_json(out);
                }
                out.push('}');
            }
            Self::Enum { case, values } => {
                if values.is_empty() {
                    write_json_string(case, out);
                } else {
                    out.push('{');
                    write_json_string(case, out);
                    out.push_str(":[");
                    for (i, v) in values.iter().enumerate() {
                        if i > 0 {
                            out.push(',');
                        }
                        v.write_json(out);
                    }
                    out.push_str("]}");
                }
            }
        }
    }
}

impl From<bool> for Value {
    fn from(v: bool) -> Self {
        Self::Bool(v)
    }
}

impl From<i64> for Value {
    fn from(v: i64) -> Self {
        Self::Int(v)
    }
}

impl From<f64> for Value {
    fn from(v: f64) -> Self {
        Self::Num(v)
    }
}

impl From<String> for Value {
    fn from(v: String) -> Self {
        Self::Text(v)
    }
}

impl From<&str> for Value {
    fn from(v: &str) -> Self {
        Self::Text(v.to_owned())
    }
}

impl From<Vec<Value>> for Value {
    fn from(v: Vec<Value>) -> Self {
        Self::List(v)
    }
}

impl<T: Into<Value>> From<Option<T>> for Value {
    fn from(v: Option<T>) -> Self {
        match v {
            Some(inner) => inner.into(),
            None => Self::Nil,
        }
    }
}

/// Formats days since `1970-01-01` as ISO-8601 (`YYYY-MM-DD`, or `±YYYYYY-MM-DD` outside `0..=9999`).
pub fn format_date(days: i64) -> String {
    let (year, month, day) = civil_from_days(days);
    if (0..=9999).contains(&year) {
        format!("{year:04}-{month:02}-{day:02}")
    } else if year < 0 {
        let abs = year.unsigned_abs();
        format!("-{abs:06}-{month:02}-{day:02}")
    } else {
        format!("+{year:06}-{month:02}-{day:02}")
    }
}

/// Formats milliseconds since Unix epoch as UTC ISO-8601 (`YYYY-MM-DDTHH:MM:SS[.mmm]Z`).
pub fn format_time(ms: i64) -> String {
    const DAY_MS: i64 = 86_400_000;
    let days = ms.div_euclid(DAY_MS);
    let rem = ms.rem_euclid(DAY_MS);
    let hours = rem / 3_600_000;
    let minutes = (rem / 60_000) % 60;
    let seconds = (rem / 1_000) % 60;
    let millis = rem % 1_000;
    let date = format_date(days);
    if millis == 0 {
        format!("{date}T{hours:02}:{minutes:02}:{seconds:02}Z")
    } else {
        format!("{date}T{hours:02}:{minutes:02}:{seconds:02}.{millis:03}Z")
    }
}

/// Howard Hinnant's civil-from-days algorithm using `i128` to avoid overflow across the full `i64` range.
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = i128::from(days) + 719_468;
    let era = z.div_euclid(146_097);
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = yoe as i128 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = y + i128::from(m <= 2);
    (year as i64, m as u32, d as u32)
}

fn write_json_key(key: &Value, out: &mut String) {
    match key {
        Value::Text(s) => write_json_string(s, out),
        Value::Int(n) | Value::Duration(n) => write_json_string(&n.to_string(), out),
        Value::Bool(b) => write_json_string(if *b { "true" } else { "false" }, out),
        Value::Date(days) => write_json_string(&format_date(*days), out),
        Value::Time(ms) => write_json_string(&format_time(*ms), out),
        Value::Enum { case, values } if values.is_empty() => write_json_string(case, out),
        other => write_json_string(&other.to_json(), out),
    }
}

fn write_json_string(s: &str, out: &mut String) {
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\u{08}' => out.push_str("\\b"),
            '\u{0C}' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
}
