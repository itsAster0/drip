//! A small JSON reader and writer for the switch edit endpoint.
use std::collections::BTreeMap;
use std::fmt::{self, Write};

const LIMIT: usize = 64 << 10;
const DEPTH: usize = 16;

#[derive(Clone, Debug, PartialEq)]
pub enum Json {
    Null,
    Bool(bool),
    Number(String),
    Text(String),
    Array(Vec<Json>),
    Object(BTreeMap<String, Json>),
}

impl Json {
    pub fn read(bytes: &[u8]) -> Option<Self> {
        if bytes.len() > LIMIT {
            return None;
        }
        let mut reader = Reader(str::from_utf8(bytes).ok()?);
        let value = reader.value(0)?;
        reader.space();
        reader.0.is_empty().then_some(value)
    }

    pub fn encode(&self) -> Vec<u8> {
        let mut out = Writer(String::new());
        out.value(self, 0).expect("bounded json");
        out.0.into_bytes()
    }

    pub fn unsigned(&self) -> Option<u64> {
        let Json::Number(raw) = self else {
            return None;
        };
        if raw.is_empty() || !raw.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        if raw.len() > 1 && raw.starts_with('0') {
            return None;
        }
        raw.parse().ok()
    }
}

pub fn object(fields: impl IntoIterator<Item = (String, Json)>) -> Json {
    Json::Object(fields.into_iter().collect())
}

pub fn text(value: impl Into<String>) -> Json {
    Json::Text(value.into())
}

pub fn number(value: u64) -> Json {
    Json::Number(value.to_string())
}

pub fn constant(value: &drip_code::exports::Constant) -> Json {
    match value {
        drip_code::exports::Constant::Bool(b) => Json::Bool(*b),
        drip_code::exports::Constant::Int(n) => Json::Number(n.to_string()),
        drip_code::exports::Constant::Num(bits) => {
            Json::Number(format!("{:?}", f64::from_bits(*bits)))
        }
        drip_code::exports::Constant::Text(s) => Json::Text(s.clone()),
        drip_code::exports::Constant::Choice { case, .. } => Json::Text(case.clone()),
    }
}

struct Reader<'a>(&'a str);

impl Reader<'_> {
    fn take(&mut self, prefix: &str) -> bool {
        if let Some(rest) = self.0.strip_prefix(prefix) {
            self.0 = rest;
            true
        } else {
            false
        }
    }

    fn space(&mut self) {
        self.0 = self.0.trim_start_matches([' ', '\n', '\r', '\t']);
    }

    fn character(&mut self) -> Option<char> {
        let c = self.0.chars().next()?;
        self.0 = &self.0[c.len_utf8()..];
        Some(c)
    }

    fn hex4(&mut self) -> Option<u32> {
        let digits = self.0.get(..4)?;
        if !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        self.0 = &self.0[4..];
        u32::from_str_radix(digits, 16).ok()
    }

    fn string(&mut self) -> Option<String> {
        if !self.take("\"") {
            return None;
        }
        let mut out = String::new();
        loop {
            out.push(match self.character()? {
                '"' => return Some(out),
                '\\' => match self.character()? {
                    c @ ('"' | '/' | '\\') => c,
                    'n' => '\n',
                    'r' => '\r',
                    't' => '\t',
                    'b' => '\x08',
                    'f' => '\x0c',
                    'u' => {
                        let mut n = self.hex4()?;
                        if (0xd800..=0xdbff).contains(&n) {
                            if !self.take("\\u") {
                                return None;
                            }
                            let low = self.hex4()?;
                            if !(0xdc00..=0xdfff).contains(&low) {
                                return None;
                            }
                            n = 0x10000 + ((n - 0xd800) << 10) + (low - 0xdc00);
                        }
                        if (0xdc00..=0xdfff).contains(&n) {
                            return None;
                        }
                        char::from_u32(n)?
                    }
                    _ => return None,
                },
                c if c < ' ' => return None,
                c => c,
            });
        }
    }

    fn number(&mut self) -> Option<String> {
        let bytes = self.0.as_bytes();
        let mut at = 0;
        if bytes.get(at) == Some(&b'-') {
            at += 1;
        }
        match bytes.get(at) {
            Some(b'0') => at += 1,
            Some(b) if b.is_ascii_digit() => {
                while bytes.get(at).is_some_and(u8::is_ascii_digit) {
                    at += 1;
                }
            }
            _ => return None,
        }
        if bytes.get(at) == Some(&b'.') {
            at += 1;
            let begin = at;
            while bytes.get(at).is_some_and(u8::is_ascii_digit) {
                at += 1;
            }
            if at == begin {
                return None;
            }
        }
        if matches!(bytes.get(at), Some(b'e' | b'E')) {
            at += 1;
            if matches!(bytes.get(at), Some(b'+' | b'-')) {
                at += 1;
            }
            let begin = at;
            while bytes.get(at).is_some_and(u8::is_ascii_digit) {
                at += 1;
            }
            if at == begin {
                return None;
            }
        }
        let token = self.0[..at].to_string();
        self.0 = &self.0[at..];
        Some(token)
    }

    fn value(&mut self, depth: usize) -> Option<Json> {
        if depth > DEPTH {
            return None;
        }
        self.space();
        Some(match *self.0.as_bytes().first()? {
            b'n' if self.take("null") => Json::Null,
            b't' if self.take("true") => Json::Bool(true),
            b'f' if self.take("false") => Json::Bool(false),
            b'"' => Json::Text(self.string()?),
            b'-' | b'0'..=b'9' => Json::Number(self.number()?),
            b'[' => {
                self.take("[");
                self.space();
                let mut items = vec![];
                if !self.take("]") {
                    loop {
                        items.push(self.value(depth + 1)?);
                        self.space();
                        if self.take("]") {
                            break;
                        }
                        if !self.take(",") {
                            return None;
                        }
                    }
                }
                Json::Array(items)
            }
            b'{' => {
                self.take("{");
                self.space();
                let mut fields = BTreeMap::new();
                if !self.take("}") {
                    loop {
                        self.space();
                        let key = self.string()?;
                        self.space();
                        if !self.take(":") || fields.insert(key, self.value(depth + 1)?).is_some() {
                            return None;
                        }
                        self.space();
                        if self.take("}") {
                            break;
                        }
                        if !self.take(",") {
                            return None;
                        }
                    }
                }
                Json::Object(fields)
            }
            _ => return None,
        })
    }
}

struct Writer(String);
impl Write for Writer {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        self.0.push_str(s);
        Ok(())
    }
}
impl Writer {
    fn string(&mut self, s: &str) -> fmt::Result {
        self.write_char('"')?;
        for c in s.chars() {
            match c {
                '"' | '\\' => write!(self, "\\{c}")?,
                c if c < ' ' => write!(self, "\\u{:04x}", c as u32)?,
                c => self.write_char(c)?,
            }
        }
        self.write_char('"')
    }

    fn value(&mut self, value: &Json, depth: usize) -> Result<(), ()> {
        if depth > DEPTH {
            return Err(());
        }
        match value {
            Json::Null => self.write_str("null").map_err(|_| ())?,
            Json::Bool(b) => write!(self, "{b}").map_err(|_| ())?,
            Json::Number(raw) => self.write_str(raw).map_err(|_| ())?,
            Json::Text(s) => self.string(s).map_err(|_| ())?,
            Json::Array(items) => {
                self.write_char('[').map_err(|_| ())?;
                for (at, item) in items.iter().enumerate() {
                    if at > 0 {
                        self.write_char(',').map_err(|_| ())?;
                    }
                    self.value(item, depth + 1)?;
                }
                self.write_char(']').map_err(|_| ())?;
            }
            Json::Object(fields) => {
                self.write_char('{').map_err(|_| ())?;
                for (at, (key, item)) in fields.iter().enumerate() {
                    if at > 0 {
                        self.write_char(',').map_err(|_| ())?;
                    }
                    self.string(key).map_err(|_| ())?;
                    self.write_char(':').map_err(|_| ())?;
                    self.value(item, depth + 1)?;
                }
                self.write_char('}').map_err(|_| ())?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_json_reader_refuses_ambiguous_and_bad_values() {
        for bad in [
            r#"{"a":1,"a":2}"#,
            "-",
            "01",
            "1.",
            "1e",
            ".5",
            "1 2",
            "\"\\ud800\"",
            "\"\\udc00\"",
            "\"a\nb\"",
            "{\"a\":1,}",
        ] {
            assert!(Json::read(bad.as_bytes()).is_none(), "{bad}");
        }
        let value = Json::read(br#"{"a":-7,"b":1.25e2,"c":"x\n","d":[true,null]}"#).unwrap();
        assert_eq!(Json::read(&value.encode()), Some(value));
    }
}
