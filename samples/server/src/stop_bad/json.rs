//! A small strict JSON reader for the stopping rule's change body.
use std::collections::BTreeMap;

#[derive(Debug, PartialEq)]
pub(super) enum Json {
    Null,
    Bool(bool),
    Number(u64),
    Text(String),
    Array(Vec<Json>),
    Object(BTreeMap<String, Json>),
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
        if depth > 16 {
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

pub(super) fn read(bytes: &[u8]) -> Option<Json> {
    if bytes.len() > 64 << 10 {
        return None;
    }
    let mut reader = Reader(std::str::from_utf8(bytes).ok()?);
    let value = reader.value(0)?;
    reader.space();
    reader.0.is_empty().then_some(value)
}
