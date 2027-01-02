//! JSON for the switch edit endpoint, with signed and fractional numbers kept as text.
use std::collections::BTreeMap;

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

impl Json {
    pub fn field(&self, key: &str) -> Option<&Json> {
        match self {
            Json::Object(fields) => fields.get(key),
            _ => None,
        }
    }
    pub fn string(&self, key: &str) -> Option<&str> {
        match self.field(key)? {
            Json::Text(text) => Some(text),
            _ => None,
        }
    }
    pub fn unsigned(&self, key: &str) -> Option<u64> {
        match self.field(key)? {
            Json::Number(raw) => raw.parse().ok().filter(|_| !raw.starts_with('-')),
            _ => None,
        }
    }
    pub fn array(&self, key: &str) -> Option<&[Json]> {
        match self.field(key)? {
            Json::Array(items) => Some(items),
            _ => None,
        }
    }
}
