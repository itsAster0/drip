//! Check JSON without interpreting numbers, escapes or names. Preserve the exact spelling of each token.
use super::{Result, one};
use drip_engine::release::MAX_DATA_BYTES;

pub fn read(argument: Option<String>) -> Result<String> {
    let Some(value) = argument else {
        return Ok(String::new());
    };
    let source = if value.starts_with('{') {
        value
    } else {
        std::fs::read_to_string(&value).map_err(|why| one(format!("{value}: {why}")))?
    };
    let mut reader = Json {
        rest: source.as_bytes(),
        compact: Vec::new(),
    };
    if !reader.value() {
        let before = &source.as_bytes()[..source.len() - reader.rest.len()];
        let line = 1 + before.iter().filter(|&&b| b == b'\n').count();
        let column = 1 + before.rsplit(|&b| b == b'\n').next().unwrap().len();
        return Err(one(format!("Invalid JSON at line {line}, byte {column}")));
    }
    if reader.compact.len() > MAX_DATA_BYTES {
        return Err(one(format!("Release data exceeds {MAX_DATA_BYTES} bytes")));
    }
    Ok(String::from_utf8(reader.compact).unwrap())
}

struct Json<'a> {
    rest: &'a [u8],
    compact: Vec<u8>,
}

impl Json<'_> {
    fn space(&mut self) {
        while matches!(self.rest.first(), Some(b' ' | b'\t' | b'\r' | b'\n')) {
            self.rest = &self.rest[1..];
        }
    }

    fn take(&mut self, byte: u8) -> bool {
        if self.rest.first() != Some(&byte) {
            return false;
        }
        self.rest = &self.rest[1..];
        self.compact.push(byte);
        true
    }

    fn string(&mut self) -> bool {
        if !self.take(b'"') {
            return false;
        }
        while let Some(&b) = self.rest.first() {
            if b < 32 {
                return false;
            }
            self.take(b);
            if b == b'"' {
                return true;
            }
            if b == b'\\' {
                if self.take(b'u') {
                    for _ in 0..4 {
                        if !self.rest.first().is_some_and(|b| b.is_ascii_hexdigit()) {
                            return false;
                        }
                        self.take(self.rest[0]);
                    }
                } else if !br#""\/bfnrt"#.iter().any(|&c| self.take(c)) {
                    return false;
                }
            }
        }
        false
    }

    fn digits(&mut self) -> bool {
        let start = self.rest.len();
        while let Some(&b @ b'0'..=b'9') = self.rest.first() {
            self.take(b);
        }
        self.rest.len() < start
    }

    fn number(&mut self) -> bool {
        self.take(b'-');
        if !self.take(b'0') && !self.digits() {
            return false;
        }
        if self.take(b'.') && !self.digits() {
            return false;
        }
        if self.take(b'e') || self.take(b'E') {
            if !self.take(b'-') {
                self.take(b'+');
            }
            return self.digits();
        }
        true
    }

    fn key(&mut self) -> bool {
        self.space();
        if !self.string() {
            return false;
        }
        self.space();
        self.take(b':')
    }

    /// Keep closing brackets on the heap so even deeply nested data fits.
    fn value(&mut self) -> bool {
        let mut ends = Vec::new();
        loop {
            self.space();
            match self.rest.first() {
                Some(b'{' | b'[') => {
                    let end = if self.take(b'{') {
                        b'}'
                    } else {
                        self.take(b'[');
                        b']'
                    };
                    self.space();
                    if !self.take(end) {
                        if end == b'}' && !self.key() {
                            return false;
                        }
                        ends.push(end);
                        continue;
                    }
                }
                Some(b'"') => {
                    if !self.string() {
                        return false;
                    }
                }
                Some(b't' | b'f' | b'n') => {
                    let word: &[u8] = match self.rest[0] {
                        b't' => b"true",
                        b'f' => b"false",
                        _ => b"null",
                    };
                    if !word.iter().all(|&b| self.take(b)) {
                        return false;
                    }
                }
                _ => {
                    if !self.number() {
                        return false;
                    }
                }
            }
            loop {
                self.space();
                let Some(&end) = ends.last() else {
                    return self.rest.is_empty();
                };
                if self.take(end) {
                    ends.pop();
                    continue;
                }
                if !self.take(b',') || (end == b'}' && !self.key()) {
                    return false;
                }
                break;
            }
        }
    }
}

#[test]
fn only_spaces_between_json_tokens_go_away() {
    let check = |s: &str| read(Some(format!("{{\"v\": {s} }}")));
    for value in [
        r#""a  b\"\u0020""#,
        "-0.01e+9",
        "null",
        "[{},[],true,false]",
    ] {
        assert_eq!(check(value).unwrap(), format!("{{\"v\":{value}}}"));
    }
    for bad in [
        "00",
        "1 2",
        "1.",
        "1e",
        "-",
        "[1,]",
        "{,}",
        r#""\x""#,
        r#""\u0""#,
        "true false",
        "[",
        "",
    ] {
        assert!(check(bad).is_err(), "{bad}");
    }
}
