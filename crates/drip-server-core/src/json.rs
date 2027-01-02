//! JSON for the seven operations. Numbers here are unsigned integers.
//! Only complete documents with distinct object keys are accepted.
use std::collections::BTreeMap;
use std::fmt::{self, Write};

pub const INPUT: usize = 64 << 10;
const OUTPUT: usize = 48 << 20;
const DEPTH: usize = 16;

#[derive(Debug, PartialEq)]
pub enum Json {
    Null,
    Bool(bool),
    Number(u64),
    Text(String),
    Array(Vec<Json>),
    Object(BTreeMap<String, Json>),
}

impl Json {
    pub fn read(bytes: &[u8]) -> Option<Self> {
        if bytes.len() > INPUT {
            return None;
        }
        Self::response(bytes)
    }

    /// Reads a reply, which may be larger than a request.
    pub fn response(bytes: &[u8]) -> Option<Self> {
        if bytes.len() > OUTPUT {
            return None;
        }
        let mut reader = Reader(str::from_utf8(bytes).ok()?);
        let value = reader.value(0)?;
        reader.space();
        reader.0.is_empty().then_some(value)
    }
    pub fn encode(&self) -> Option<Vec<u8>> {
        let mut output = Output(String::new());
        output.value(self, 0).ok()?;
        Some(output.0.into_bytes())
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
    fn hex(&mut self) -> Option<u32> {
        let digits = self.0.get(..4)?;
        if !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        self.0 = &self.0[4..];
        u32::from_str_radix(digits, 16).ok()
    }
    fn character(&mut self) -> Option<char> {
        let c = self.0.chars().next()?;
        self.0 = &self.0[c.len_utf8()..];
        Some(c)
    }
    fn string(&mut self) -> Option<String> {
        if !self.take("\"") {
            return None;
        }
        let mut text = String::new();
        loop {
            text.push(match self.character()? {
                '"' => return Some(text),
                '\\' => match self.character()? {
                    c @ ('"' | '/' | '\\') => c,
                    'n' => '\n',
                    'r' => '\r',
                    't' => '\t',
                    'b' => '\x08',
                    'f' => '\x0c',
                    'u' => {
                        let mut n = self.hex()?;
                        if (0xd800..=0xdbff).contains(&n) {
                            if !self.take("\\u") {
                                return None;
                            }
                            let low = self.hex()?;
                            if !(0xdc00..=0xdfff).contains(&low) {
                                return None;
                            }
                            n = 0x10000 + ((n - 0xd800) << 10) + (low - 0xdc00);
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
            b'0'..=b'9' => {
                let n = self.0.bytes().take_while(u8::is_ascii_digit).count();
                let (digits, rest) = self.0.split_at(n);
                if n > 1 && digits.starts_with('0') {
                    return None;
                }
                self.0 = rest;
                Json::Number(digits.parse().ok()?)
            }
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

struct Output(String);
impl Write for Output {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        if s.len() > OUTPUT - self.0.len() {
            return Err(fmt::Error);
        }
        self.0.push_str(s);
        Ok(())
    }
}
impl Output {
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
    fn value(&mut self, value: &Json, depth: usize) -> fmt::Result {
        if depth > DEPTH {
            return Err(fmt::Error);
        }
        match value {
            Json::Null => self.write_str("null"),
            Json::Bool(b) => write!(self, "{b}"),
            Json::Number(n) => write!(self, "{n}"),
            Json::Text(s) => self.string(s),
            Json::Array(items) => {
                self.write_char('[')?;
                for (i, item) in items.iter().enumerate() {
                    if i > 0 {
                        self.write_char(',')?
                    }
                    self.value(item, depth + 1)?;
                }
                self.write_char(']')
            }
            Json::Object(fields) => {
                self.write_char('{')?;
                for (i, (key, item)) in fields.iter().enumerate() {
                    if i > 0 {
                        self.write_char(',')?
                    }
                    self.string(key)?;
                    self.write_char(':')?;
                    self.value(item, depth + 1)?;
                }
                self.write_char('}')
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_reader_rejects_ambiguous_fields_bad_escapes_and_excess() {
        for bad in [
            r#"{"a":1,"\u0061":2}"#,
            "[1,]",
            "[1 2]",
            r#"{"a":true,}"#,
            "01",
            "+1",
            "-1",
            "1e2",
            "1.0",
            "18446744073709551616",
            "null null",
            "\"\n\"",
            r#""\udcff""#,
            r#""\ud800\u0000""#,
            r#""\x00""#,
        ] {
            assert!(Json::read(bad.as_bytes()).is_none(), "{bad}")
        }
        assert_eq!(
            Json::read(br#""\ud83d\udca7""#),
            Some(Json::Text("💧".into()))
        );
        assert!(Json::read(format!("{}0{}", "[".repeat(17), "]".repeat(17)).as_bytes()).is_none());
        assert!(Json::read(format!("{}0", " ".repeat(INPUT)).as_bytes()).is_none());
        assert!(Json::Text("\n".repeat(OUTPUT / 6 + 1)).encode().is_none());
    }
    #[test]
    fn a_reply_can_be_larger_than_a_request() {
        let bytes = vec![b' '; INPUT + 1];
        let reply = [bytes.as_slice(), b"{}"].concat();
        assert!(Json::read(&reply).is_none());
        assert!(Json::response(&reply).is_some());
    }

    #[test]
    fn random_bytes_are_refused_or_round_trip() {
        let mut random = drip_fuzz::Rng::new(9);
        let sample = br#"{"a":[true,false,null,18446744073709551615,"a\\\"b\u0000"]}"#;
        for _ in 0..100_000 {
            let mut bytes = sample.to_vec();
            for _ in 0..random.below(8) {
                let at = random.below(bytes.len());
                bytes[at] = random.below(256) as u8;
            }
            if let Some(value) = Json::read(&bytes) {
                assert_eq!(Json::read(&value.encode().unwrap()), Some(value))
            }
        }
    }
}
