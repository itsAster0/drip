//! What goes between an editor and the server: messages with a length before them, JSON, files as URIs, and places in UTF-16.

use drip_compiler::Span;
use std::io::{self, BufRead, Write};
use std::path::{Path, PathBuf};

/// No editor sends more, and a wrong length can't take all memory.
const MOST: usize = 256 << 20;
/// How many lists and objects can be in each other.
const DEEPEST: usize = 100;

/// The next message. Nothing at the end, or when what comes is no message.
pub fn receive(from: &mut impl BufRead) -> Option<String> {
    let mut length = None;
    loop {
        let mut line = String::new();
        if from.read_line(&mut line).ok()? == 0 {
            return None;
        }
        let line = line.trim_end();
        if line.is_empty() {
            break;
        }
        let (name, value) = line.split_once(':')?;
        if name.eq_ignore_ascii_case("content-length") {
            length = value.trim().parse().ok();
        }
    }
    let mut bytes = vec![0; length.filter(|it| *it <= MOST)?];
    from.read_exact(&mut bytes).ok()?;
    String::from_utf8(bytes).ok()
}

pub fn send(message: &str) -> io::Result<()> {
    let mut out = io::stdout().lock();
    write!(out, "Content-Length: {}\r\n\r\n{message}", message.len())?;
    out.flush()
}

#[derive(Clone, PartialEq, Debug)]
pub enum Json {
    Null,
    Bool(bool),
    Num(f64),
    Text(String),
    List(Vec<Json>),
    Map(Vec<(String, Json)>),
}

impl Json {
    pub fn read(text: &str) -> Option<Json> {
        let mut reader = Reader { text, at: 0 };
        let value = reader.value(0)?;
        reader.space();
        (reader.at == text.len()).then_some(value)
    }

    /// What is under this name, or `Null`.
    pub fn get(&self, name: &str) -> &Json {
        let Json::Map(all) = self else {
            return &Json::Null;
        };
        all.iter()
            .find(|it| it.0 == name)
            .map_or(&Json::Null, |it| &it.1)
    }

    pub fn text(&self) -> Option<&str> {
        match self {
            Json::Text(text) => Some(text),
            _ => None,
        }
    }

    pub fn number(&self) -> Option<usize> {
        match self {
            Json::Num(it) if *it >= 0.0 && it.fract() == 0.0 => Some(*it as usize),
            _ => None,
        }
    }

    pub fn list(&self) -> &[Json] {
        match self {
            Json::List(all) => all,
            _ => &[],
        }
    }

    pub fn is_true(&self) -> bool {
        *self == Json::Bool(true)
    }

    /// The number of a message goes back as it came.
    pub fn write(&self) -> String {
        match self {
            Json::Num(it) => it.to_string(),
            Json::Text(it) => crate::json::text(it),
            _ => "null".into(),
        }
    }
}

struct Reader<'t> {
    text: &'t str,
    at: usize,
}

impl Reader<'_> {
    fn next(&self) -> Option<u8> {
        self.text.as_bytes().get(self.at).copied()
    }

    fn space(&mut self) {
        while matches!(self.next(), Some(b' ' | b'\t' | b'\n' | b'\r')) {
            self.at += 1;
        }
    }

    fn takes(&mut self, sign: u8) -> bool {
        self.space();
        let there = self.next() == Some(sign);
        self.at += usize::from(there);
        there
    }

    fn word(&mut self, word: &str, value: Json) -> Option<Json> {
        self.text[self.at..].starts_with(word).then(|| {
            self.at += word.len();
            value
        })
    }

    fn value(&mut self, deep: usize) -> Option<Json> {
        if deep > DEEPEST {
            return None;
        }
        self.space();
        match self.next()? {
            b'n' => self.word("null", Json::Null),
            b't' => self.word("true", Json::Bool(true)),
            b'f' => self.word("false", Json::Bool(false)),
            b'"' => Some(Json::Text(self.string()?)),
            b'[' => {
                self.at += 1;
                let mut all = vec![];
                if self.takes(b']') {
                    return Some(Json::List(all));
                }
                loop {
                    all.push(self.value(deep + 1)?);
                    if self.takes(b']') {
                        return Some(Json::List(all));
                    }
                    self.takes(b',').then_some(())?;
                }
            }
            b'{' => {
                self.at += 1;
                let mut all = vec![];
                if self.takes(b'}') {
                    return Some(Json::Map(all));
                }
                loop {
                    self.space();
                    let name = self.string()?;
                    self.takes(b':').then_some(())?;
                    all.push((name, self.value(deep + 1)?));
                    if self.takes(b'}') {
                        return Some(Json::Map(all));
                    }
                    self.takes(b',').then_some(())?;
                }
            }
            _ => {
                let rest = &self.text[self.at..];
                let is_part = |c: char| c.is_ascii_digit() || "+-.eE".contains(c);
                let end = rest.find(|c| !is_part(c)).unwrap_or(rest.len());
                self.at += end;
                rest[..end].parse().ok().map(Json::Num)
            }
        }
    }

    fn string(&mut self) -> Option<String> {
        (self.next() == Some(b'"')).then_some(())?;
        self.at += 1;
        let mut out = String::new();
        loop {
            let rest = &self.text[self.at..];
            let end = rest.find(['"', '\\'])?;
            out += &rest[..end];
            self.at += end + 1;
            if rest.as_bytes()[end] == b'"' {
                return Some(out);
            }
            let sign = self.next()?;
            self.at += 1;
            out.push(match sign {
                b'n' => '\n',
                b't' => '\t',
                b'r' => '\r',
                b'b' => '\u{8}',
                b'f' => '\u{c}',
                b'"' | b'\\' | b'/' => sign as char,
                b'u' => {
                    let first = self.unit()?;
                    // An emoji comes as two of them.
                    let second = (0xd800..0xdc00).contains(&first)
                        && self.text[self.at..].starts_with("\\u");
                    let mut units = vec![first];
                    if second {
                        self.at += 2;
                        units.push(self.unit()?);
                    }
                    out += &String::from_utf16_lossy(&units);
                    continue;
                }
                _ => return None,
            });
        }
    }

    fn unit(&mut self) -> Option<u16> {
        let four = self.text.get(self.at..self.at + 4)?;
        self.at += 4;
        u16::from_str_radix(four, 16).ok()
    }
}

/// The path of a `file://` URI.
pub fn path_of(uri: &str) -> Option<PathBuf> {
    let rest = uri.strip_prefix("file://")?;
    let rest = &rest[rest.find('/')?..];
    let mut bytes = vec![];
    let mut left = rest.bytes();
    while let Some(byte) = left.next() {
        if byte != b'%' {
            bytes.push(byte);
            continue;
        }
        let digit = |it: Option<u8>| (it? as char).to_digit(16);
        let (high, low) = (digit(left.next())?, digit(left.next())?);
        bytes.push((high * 16 + low) as u8);
    }
    Some(PathBuf::from(String::from_utf8(bytes).ok()?))
}

pub fn uri_of(path: &Path) -> String {
    let mut out = String::from("file://");
    for byte in path.to_string_lossy().bytes() {
        if byte.is_ascii_alphanumeric() || b"/-_.~".contains(&byte) {
            out.push(byte as char);
        } else {
            out += &format!("%{byte:02X}");
        }
    }
    out
}

/// The lines of a text, to count in them as an editor does: from 0, and a character in units of UTF-16.
pub struct Places<'t> {
    text: &'t str,
    /// Where each line begins.
    lines: Vec<usize>,
}

impl<'t> Places<'t> {
    pub fn new(text: &'t str) -> Self {
        let after = text.match_indices('\n').map(|(at, _)| at + 1);
        let lines = std::iter::once(0).chain(after).collect();
        Places { text, lines }
    }

    /// A place after the end of a line is that end, as the protocol has it.
    pub fn byte(&self, line: usize, character: usize) -> usize {
        let Some(&start) = self.lines.get(line) else {
            return self.text.len();
        };
        let mut left = character;
        for (at, c) in self.text[start..].char_indices() {
            if c == '\n' || left < c.len_utf16() {
                return start + at;
            }
            left -= c.len_utf16();
        }
        self.text.len()
    }

    pub fn byte_of(&self, position: &Json) -> Option<usize> {
        let line = position.get("line").number()?;
        Some(self.byte(line, position.get("character").number()?))
    }

    fn position(&self, byte: usize) -> String {
        let byte = byte.min(self.text.len());
        let line = self.lines.partition_point(|it| *it <= byte) - 1;
        let before = &self.text[self.lines[line]..byte];
        let character: usize = before.chars().map(char::len_utf16).sum();
        format!("{{\"line\":{line},\"character\":{character}}}")
    }

    pub fn range(&self, span: Span) -> String {
        let (start, end) = (self.position(span.start), self.position(span.end));
        format!("{{\"start\":{start},\"end\":{end}}}")
    }

    pub fn span(&self, range: &Json) -> Option<Span> {
        let start = self.byte_of(range.get("start"))?;
        let end = self.byte_of(range.get("end"))?.max(start);
        Some(Span { start, end })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_comes_as_it_was_written() {
        let text = r#" {"a": [1, -2.5e1, true, null], "b": {"c": "x\n\"\\ \u0928 \uD83D\uDE8C 🚌"}, "d": []} "#;
        let json = Json::read(text).unwrap();
        assert_eq!(json.get("a").list()[1], Json::Num(-25.0));
        assert_eq!(json.get("b").get("c").text(), Some("x\n\"\\ न 🚌 🚌"));
        assert_eq!(json.get("nothing").get("more"), &Json::Null);
        let deep = "[".repeat(100_000);
        for wrong in [
            "",
            "{",
            "[1,]",
            "[1 2]",
            "{\"a\" 1}",
            "\"\\u12\"",
            "\"a",
            "1 2",
            "nul",
            &deep,
        ] {
            assert_eq!(Json::read(wrong), None);
        }
    }

    #[test]
    fn a_place_is_counted_as_an_editor_does() {
        let text = "let a = \"🚌 बस\" + b\nnext";
        let places = Places::new(text);
        let b = text.find('b').unwrap();
        let unit = text[..b].encode_utf16().count();
        assert_eq!(places.byte(0, unit), b);
        assert_eq!(
            places.position(b),
            format!("{{\"line\":0,\"character\":{unit}}}")
        );
        // In the middle of the emoji, after the end of a line and after the last line.
        assert_eq!(places.byte(0, 10), 9);
        assert_eq!(places.byte(0, 999), text.find('\n').unwrap());
        assert_eq!(places.byte(9, 0), text.len());
    }

    #[test]
    fn a_file_has_one_uri() {
        let path = Path::new("/a b/बस/app-1.drip");
        assert_eq!(uri_of(path), "file:///a%20b/%E0%A4%AC%E0%A4%B8/app-1.drip");
        assert_eq!(path_of(&uri_of(path)).unwrap(), path);
        assert_eq!(path_of("untitled:one"), None);
        assert_eq!(path_of("file:///a%2"), None);
    }
}
