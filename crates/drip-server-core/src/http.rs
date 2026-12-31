//! As much of HTTP/1.1 as this server needs, behind something that does HTTPS. Whatever could be read in two ways is refused, and each
//! connection has one request, so nothing can hide behind another one.

use std::io::{self, ErrorKind, Read, Write};
use std::net::{Shutdown, TcpStream};
use std::time::{Duration, Instant};

use crate::store::is_plain;

/// The most bytes of the line of a request with its headers.
const MAX_HEAD: usize = 8 << 10;
const MAX_HEADERS: usize = 64;
const MAX_PATH: usize = 700;
/// The most bytes of an `If-None-Match` header value.
const MAX_IF_NONE_MATCH: usize = 256;

/// The line of a request and its headers.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Head {
    pub method: String,
    /// The names between the `/`, each of them [plain](is_plain). None for `/` alone.
    pub path: Vec<String>,
    pub query: Option<String>,
    pub headers: Vec<(String, String)>,
    /// What follows `Authorization: `.
    pub permission: Option<String>,
    /// The first byte that is wanted.
    pub from: usize,
    pub length: usize,
    /// It takes a file packed with `gzip`.
    pub unpacks: bool,
    pub delivery: Option<String>,
    pub content_type: Option<String>,
    /// What follows `If-None-Match: `, for `304 Not Modified` on `.list`.
    pub if_none_match: Option<String>,
    /// It waits for a word before it sends the rest.
    waits: bool,
    pub watch: Option<String>,
}

pub struct Answer {
    pub status: u16,
    pub body: Vec<u8>,
    /// For a file whose name says what is in it, so that every copy stays right.
    pub forever: bool,
    /// The body is packed with `gzip`.
    pub packed: bool,
    pub from: usize,
    /// Quoted strong entity tag (e.g. `"<sha256>"`) emitted on `.list` responses only.
    pub etag: Option<String>,
    /// For what a browser shows: its headers, with what kind of file it is and how long it may be kept.
    pub headers: Option<String>,
}

impl Answer {
    pub fn new(status: u16, body: impl Into<Vec<u8>>) -> Self {
        Answer {
            status,
            body: body.into(),
            forever: false,
            packed: false,
            from: 0,
            etag: None,
            headers: None,
        }
    }
}

pub fn header_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&c))
}

pub fn header_value(value: &str) -> bool {
    !value.contains(|c: char| c.is_control() && c != '\t')
}

/// `None` when it isn't a request that this server reads.
fn parse(head: &[u8]) -> Option<Head> {
    let text = str::from_utf8(head).ok()?;
    let mut lines = text.split("\r\n");
    let mut first = lines.next()?.split(' ');
    let (method, target, version) = (first.next()?, first.next()?, first.next()?);
    let known = matches!(method, "GET" | "HEAD" | "PUT" | "POST" | "OPTIONS");
    if !known || first.next().is_some() || !matches!(version, "HTTP/1.1" | "HTTP/1.0") {
        return None;
    }
    // Keep the query out of path matching and never decode it here.
    let (target, query) = match target.split_once('?') {
        Some((path, query))
            if query.len() <= 2048 && query.bytes().all(|b| b.is_ascii_graphic() && b != b'#') =>
        {
            (path, Some(query.to_owned()))
        }
        Some(_) => return None,
        None => (target, None),
    };
    let path: Vec<String> = match target.strip_prefix('/')? {
        "" => vec![],
        names => names.split('/').map(Into::into).collect(),
    };
    if target.len() > MAX_PATH || !path.iter().all(|it| is_plain(it)) {
        return None;
    }
    let mut head = Head {
        method: method.into(),
        path,
        query,
        headers: vec![],
        permission: None,
        from: 0,
        length: 0,
        unpacks: false,
        delivery: None,
        content_type: None,
        if_none_match: None,
        waits: false,
        watch: None,
    };
    let (mut upgrade, mut connection, mut ws_version, mut host) = (None, None, None, None);
    let (mut length, mut range) = (None, None);
    for (at, line) in lines.enumerate() {
        let (name, value) = line.split_once(':')?;
        if at == MAX_HEADERS || !header_name(name) {
            return None;
        }
        let value = value.trim_matches([' ', '\t']);
        if !header_value(value) {
            return None;
        }
        if !name.eq_ignore_ascii_case("authorization") {
            head.headers.push((name.to_owned(), value.to_owned()));
        }
        let one = match name.to_ascii_lowercase().as_str() {
            "upgrade" => &mut upgrade,
            "connection" => &mut connection,
            "host" => &mut host,
            "sec-websocket-version" => &mut ws_version,
            "sec-websocket-key" => &mut head.watch,
            "content-length" => &mut length,
            "range" => &mut range,
            "authorization" => &mut head.permission,
            "drip-delivery" => &mut head.delivery,
            "content-type" => &mut head.content_type,
            "if-none-match" => {
                if !valid_if_none_match(value) {
                    return None;
                }
                &mut head.if_none_match
            }
            "accept-encoding" => {
                head.unpacks |= unpacks(value);
                continue;
            }
            "expect" if value.eq_ignore_ascii_case("100-continue") => {
                head.waits = true;
                continue;
            }
            "transfer-encoding" | "expect" => return None,
            _ => continue,
        };
        if one.replace(value.to_string()).is_some() {
            return None;
        }
    }
    let number = |text: &str| {
        let digits = !text.is_empty() && text.bytes().all(|it| it.is_ascii_digit());
        text.parse().ok().filter(|_| digits)
    };
    if let Some(length) = length {
        head.length = number(&length)?;
    }
    // Another kind of range gets the whole file, as a server may always do.
    let from = range.as_deref().and_then(|it| it.strip_prefix("bytes="));
    let from = from.and_then(|it| number(it.strip_suffix('-')?));
    head.from = from.unwrap_or(0);
    if method != "GET"
        || version != "HTTP/1.1"
        || head.length != 0
        || head.waits
        || host.is_none_or(|s| s.is_empty())
        || ws_version.as_deref() != Some("13")
        || !upgrade.is_some_and(|s| s.eq_ignore_ascii_case("websocket"))
        || !connection.is_some_and(|s| {
            s.split(',')
                .any(|v| v.trim().eq_ignore_ascii_case("upgrade"))
        })
    {
        head.watch = None;
    }
    Some(head)
}

/// Whether `value` is a syntactically valid `If-None-Match` header within [`MAX_IF_NONE_MATCH`].
/// Accepts `*` or comma-separated entity-tags (`"..."` or `W/"..."`) of printable ASCII without
/// quotes or backslashes inside.
fn valid_if_none_match(value: &str) -> bool {
    if value.is_empty() || value.len() > MAX_IF_NONE_MATCH {
        return false;
    }
    if value == "*" {
        return true;
    }
    value.split(',').all(|item| {
        let item = item.trim();
        let quoted = item.strip_prefix("W/").unwrap_or(item);
        let Some(inner) = quoted.strip_prefix('"').and_then(|it| it.strip_suffix('"')) else {
            return false;
        };
        inner
            .bytes()
            .all(|byte| matches!(byte, 0x21..=0x7e) && !matches!(byte, b'"' | b'\\'))
    })
}

/// Whether `if_none_match` matches `etag` (a quoted strong tag such as `"<sha256>"`) after
/// stripping any optional `W/` weak prefix.
pub fn etag_matches(if_none_match: &str, etag: &str) -> bool {
    if_none_match.split(',').any(|item| {
        let item = item.trim();
        let stripped = item.strip_prefix("W/").unwrap_or(item);
        stripped == etag
    })
}

/// Whether `gzip` is among what an `Accept-Encoding` takes. With `q=0` it's what somebody doesn't want.
fn unpacks(value: &str) -> bool {
    value.split(',').any(|one| {
        let mut parts = one.split(';').map(str::trim);
        let is_gzip = parts
            .next()
            .is_some_and(|it| it.eq_ignore_ascii_case("gzip"));
        let none = |it: &str| {
            let q = it.strip_prefix("q=").or(it.strip_prefix("Q="));
            q.is_some_and(|q| q.trim().parse().is_ok_and(|q: f32| q <= 0.0))
        };
        is_gzip && !parts.any(none)
    })
}

/// One connection, with an end for each part of it. So whoever sends a byte every now and then holds it no longer than anybody else.
pub struct Connection {
    stream: TcpStream,
    /// What came with the head and belongs to the rest.
    early: Vec<u8>,
}

impl Connection {
    pub fn new(stream: TcpStream) -> Self {
        Connection {
            stream,
            early: vec![],
        }
    }

    pub fn busy(self) {
        turn_away(self.stream)
    }

    pub fn upgrade(self) -> Option<TcpStream> {
        self.early.is_empty().then_some(self.stream)
    }

    fn read(&mut self, into: &mut [u8], end: Instant) -> io::Result<usize> {
        loop {
            let left = end.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(ErrorKind::TimedOut.into());
            }
            self.stream.set_read_timeout(Some(left))?;
            match self.stream.read(into) {
                Err(error) if error.kind() == ErrorKind::WouldBlock => {
                    return Err(ErrorKind::TimedOut.into());
                }
                Err(error) if error.kind() == ErrorKind::Interrupted => continue,
                read => return read,
            }
        }
    }

    /// The status to answer with when it isn't a request.
    pub fn head(&mut self, patience: Duration) -> Result<Head, u16> {
        let end = Instant::now() + patience;
        let mut bytes = vec![];
        let mut chunk = [0; 1024];
        loop {
            let read = self.read(&mut chunk, end);
            let read = read.map_err(|it| {
                if it.kind() == ErrorKind::TimedOut {
                    408
                } else {
                    0u16
                }
            })?;
            if read == 0 {
                return Err(0);
            }
            // The end can lie across two pieces.
            let look = bytes.len().saturating_sub(3);
            bytes.extend(&chunk[..read]);
            let found = bytes[look..].windows(4).position(|it| it == b"\r\n\r\n");
            if let Some(at) = found {
                if look + at > MAX_HEAD {
                    return Err(431);
                }
                self.early = bytes.split_off(look + at + 4);
                bytes.truncate(look + at);
                return parse(&bytes).ok_or(400);
            }
            if bytes.len() > MAX_HEAD + 3 {
                return Err(431);
            }
        }
    }

    /// The bytes after the head. Nobody calls this before it's clear who asks.
    pub fn body(&mut self, head: &Head, most: usize, patience: Duration) -> Result<Vec<u8>, u16> {
        self.prefix(head, most, head.length, patience)
    }

    /// Only the beginning is needed to answer a look when its data cannot be kept.
    pub fn prefix(
        &mut self,
        head: &Head,
        most: usize,
        take: usize,
        patience: Duration,
    ) -> Result<Vec<u8>, u16> {
        if head.length > most {
            return Err(413);
        }
        let end = Instant::now() + patience;
        if head.waits && self.early.is_empty() {
            let word = self.stream.write_all(b"HTTP/1.1 100 Continue\r\n\r\n");
            word.map_err(|_| 400u16)?;
        }
        let mut body = std::mem::take(&mut self.early);
        // More than it said would be a second request.
        if body.len() > head.length {
            return Err(400);
        }
        let length = take.min(head.length);
        if body.len() >= length {
            return Ok(body);
        }
        let early = body.len();
        body.resize(length, 0);
        let mut offset = early;
        while offset < length {
            match self.read(&mut body[offset..], end) {
                Ok(0) => return Err(400),
                Ok(read) => offset += read,
                Err(error) if error.kind() == ErrorKind::TimedOut => return Err(408),
                Err(_) => return Err(400),
            }
        }
        Ok(body)
    }

    /// Validate the rest of an over-budget look without keeping its private data.
    pub fn discard_text(
        &mut self,
        first: &[u8],
        mut left: usize,
        patience: Duration,
    ) -> Result<(), u16> {
        let end = Instant::now() + patience;
        let mut buffer = [0; 4096];
        let mut bytes = first;
        loop {
            let kept = match str::from_utf8(bytes) {
                Ok(_) => 0,
                Err(error) if error.error_len().is_none() => bytes.len() - error.valid_up_to(),
                Err(_) => return Err(400),
            };
            if left == 0 {
                return if kept == 0 { Ok(()) } else { Err(400) };
            }
            let mut tail = [0; 3];
            tail[..kept].copy_from_slice(&bytes[bytes.len() - kept..]);
            buffer[..kept].copy_from_slice(&tail[..kept]);
            let count = left.min(buffer.len() - kept);
            match self.read(&mut buffer[kept..kept + count], end) {
                Ok(0) => return Err(400),
                Ok(n) => {
                    left -= n;
                    bytes = &buffer[..kept + n];
                }
                Err(_) => return Err(408),
            }
        }
    }

    pub fn answer(
        mut self,
        answer: &Answer,
        only_head: bool,
        patience: Duration,
    ) -> io::Result<()> {
        let all = answer.body.len();
        let (status, from) = match answer.from {
            from if answer.status != 200 || from == 0 => (answer.status, 0),
            from if from < all => (206, from),
            _ => (416, all),
        };
        let mut head = format!(
            "HTTP/1.1 {status} {}\r\nConnection: close\r\nX-Content-Type-Options: nosniff\r\n",
            reason(status)
        );
        let empty = matches!(status, 204 | 205 | 304);
        if !matches!(status, 204 | 304) {
            let length = if empty { 0 } else { all - from };
            head += &format!("Content-Length: {length}\r\n");
        }
        if answer.from > 0 && answer.status == 200 {
            if status == 206 {
                head += &format!("Content-Range: bytes {from}-{}/{all}\r\n", all - 1);
            } else {
                head += &format!("Content-Range: bytes */{all}\r\n");
            }
        }
        if answer.packed {
            head += "Content-Encoding: gzip\r\n";
        }
        if let Some(etag) = &answer.etag {
            head += &format!("ETag: {etag}\r\n");
        }
        if let Some(headers) = &answer.headers {
            head += headers;
        } else {
            head += match (status, answer.forever) {
                (200 | 206, true) => {
                    "Cache-Control: public, max-age=31536000, immutable\r\nAccept-Ranges: bytes\r\nVary: Accept-Encoding\r\n"
                }
                _ => "Cache-Control: no-cache\r\n",
            };
            head += match status {
                200 | 206 => "Content-Type: application/octet-stream\r\n",
                _ => "Content-Type: text/plain; charset=utf-8\r\n",
            };
        }
        head += "\r\n";
        let end = Instant::now() + patience;
        self.write(head.as_bytes(), end)?;
        if !only_head && !empty {
            self.write(&answer.body[from..], end)?;
        }
        self.stream.shutdown(Shutdown::Write)?;
        // Closing with bytes that nobody read would take the answer away from whoever is still sending.
        let end = end.min(Instant::now() + Duration::from_secs(2));
        let mut chunk = [0; 16 << 10];
        for _ in 0..512 {
            if self.read(&mut chunk, end)? == 0 {
                break;
            }
        }
        Ok(())
    }

    fn write(&mut self, mut bytes: &[u8], end: Instant) -> io::Result<()> {
        while !bytes.is_empty() {
            let left = end.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(ErrorKind::TimedOut.into());
            }
            self.stream.set_write_timeout(Some(left))?;
            match self.stream.write(bytes) {
                Ok(0) => return Err(ErrorKind::WriteZero.into()),
                Ok(written) => bytes = &bytes[written..],
                Err(error) if error.kind() == ErrorKind::Interrupted => {}
                Err(error) => return Err(error),
            }
        }
        Ok(())
    }
}

/// When too many are here already. It mustn't take long, because the next one waits.
pub fn turn_away(mut stream: TcpStream) {
    let _ = stream.set_nonblocking(true);
    let _ = stream.write_all(
        b"HTTP/1.1 503 Too Busy\r\nContent-Type: application/json\r\nCache-Control: no-store\r\nContent-Length: 20\r\nRetry-After: 5\r\nConnection: close\r\n\r\n{\"error\":\"Too Busy\"}",
    );
    let _ = stream.shutdown(Shutdown::Write);
    // What has come already, so that closing takes the answer away less often. It never waits for more.
    let _ = stream.read(&mut [0; 8 << 10]);
}

pub fn reason(status: u16) -> &'static str {
    match status {
        200 => "OK",
        204 => "No Content",
        206 => "Partial Content",
        302 => "Found",
        303 => "See Other",
        304 => "Not Modified",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        408 => "Request Timeout",
        409 => "Conflict",
        410 => "Gone",
        413 => "Content Too Large",
        416 => "Range Not Satisfiable",
        422 => "Unprocessable Content",
        429 => "Too Many Requests",
        431 => "Request Header Fields Too Large",
        503 => "Too Busy",
        500 => "Server Error",
        _ => "",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn path(target: &str) -> Option<Vec<String>> {
        parse(format!("GET {target} HTTP/1.1\r\nHost: x").as_bytes()).map(|it| it.path)
    }

    #[test]
    fn only_plain_paths_are_read() {
        assert_eq!(path("/files/ab").unwrap(), ["files", "ab"]);
        assert_eq!(path("/").unwrap(), [""; 0]);
        for bad in [
            "",
            "files",
            "//",
            "/a//b",
            "/a/",
            "/..",
            "/a/../b",
            "/.env",
            "/a%2f..",
            "/a?b#fragment",
            "/a#b",
            "/a\\b",
            "http://x/a",
            "/a;b",
            "/ä",
            "*",
        ] {
            assert_eq!(path(bad), None, "{bad}");
        }
        assert_eq!(path(&format!("/{}", "a/".repeat(400) + "a")), None);
    }

    #[test]
    fn a_file_is_only_packed_for_who_says_gzip() {
        let takes = |value: &str| {
            let head = format!("GET /files/ab HTTP/1.1\r\nHost: a\r\nAccept-Encoding: {value}");
            parse(head.as_bytes()).unwrap().unpacks
        };
        for good in [
            "gzip",
            "GZIP",
            "br, gzip",
            "gzip;q=0.5",
            "gzip ; q=1",
            "identity\r\nAccept-Encoding: gzip",
        ] {
            assert!(takes(good), "{good}");
        }
        for bad in [
            "identity",
            "",
            "*",
            "br",
            "x-gzip",
            "gzip;q=0",
            "gzip; q=0.000",
            "gzipped",
        ] {
            assert!(!takes(bad), "{bad}");
        }
    }

    #[test]
    fn what_can_be_read_in_two_ways_is_refused() {
        let head = |rest: &str| parse(format!("POST /a HTTP/1.1\r\n{rest}").as_bytes());
        assert_eq!(head("Content-Length: 5").unwrap().length, 5);
        assert_eq!(head("content-length:5").unwrap().length, 5);
        assert_eq!(head("Range: bytes=7-").unwrap().from, 7);
        // A part in the middle isn't given, so it gets all.
        assert_eq!(head("Range: bytes=7-9").unwrap().from, 0);
        for bad in [
            "Content-Length: 5\r\nContent-Length: 5",
            "Content-Length: 5\r\ncontent-length: 6",
            "Content-Length: +5",
            "Content-Length: -1",
            "Content-Length: 5, 5",
            "Content-Length: 99999999999999999999999",
            "Content-Length:",
            "Transfer-Encoding: chunked",
            "Transfer-Encoding: identity",
            "Content-Length : 5",
            "Authorization: a\r\nAuthorization: b",
            "Content-Type: a\r\nContent-Type: b",
            "A: b\nContent-Length: 5",
            "A: b\rC: d",
            " folded: x",
            "no colon",
            "Expect: something",
        ] {
            assert_eq!(head(bad), None, "{bad}");
        }
        let many = "A: b\r\n".repeat(MAX_HEADERS + 1);
        assert_eq!(head(many.trim_end()), None);
        for first in [
            "GET /a",
            "GET  /a HTTP/1.1",
            "GET /a HTTP/2",
            "DELETE /a HTTP/1.1",
            "GET /a HTTP/1.1 x",
        ] {
            assert_eq!(
                parse(format!("{first}\r\nHost: x").as_bytes()),
                None,
                "{first}"
            );
        }
    }

    #[test]
    fn malformed_or_duplicate_if_none_match_is_refused() {
        let head = |rest: &str| parse(format!("GET /a HTTP/1.1\r\n{rest}").as_bytes());
        assert_eq!(
            head("If-None-Match: \"abc123\"")
                .unwrap()
                .if_none_match
                .as_deref(),
            Some("\"abc123\"")
        );
        assert_eq!(
            head("If-None-Match: W/\"abc123\"")
                .unwrap()
                .if_none_match
                .as_deref(),
            Some("W/\"abc123\"")
        );
        assert!(etag_matches("\"abc\"", "\"abc\""));
        assert!(etag_matches("W/\"abc\"", "\"abc\""));
        assert!(etag_matches("\"zzz\", W/\"abc\"", "\"abc\""));
        assert!(!etag_matches("*", "\"abc\""));
        assert!(!etag_matches("\"other\"", "\"abc\""));

        let too_long = format!("If-None-Match: \"{}\"", "a".repeat(MAX_IF_NONE_MATCH));
        for bad in [
            "If-None-Match:",
            "If-None-Match:   ",
            "If-None-Match: unquoted",
            "If-None-Match: \"unterminated",
            "If-None-Match: \"a\" \"b\"",
            "If-None-Match: \"a\\b\"",
            "If-None-Match: \"a\"\r\nIf-None-Match: \"b\"",
            "If-None-Match: \"a\"\r\nif-none-match: \"a\"",
            "If-None-Match: \"a\x07b\"",
            &too_long,
        ] {
            assert_eq!(head(bad), None, "{bad}");
        }
    }

    #[test]
    fn random_bytes_are_no_request_and_no_panic() {
        let mut rng = drip_fuzz::Rng::new(7);
        let good = b"PUT /api/in.example/files/00 HTTP/1.1\r\nHost: a\r\nContent-Length: 12\r\nRange: bytes=1-";
        for _ in 0..100_000 {
            let mut bytes = good.to_vec();
            for _ in 0..1 + rng.below(4) {
                let at = rng.below(bytes.len());
                bytes[at] = rng.below(256) as u8;
            }
            if let Some(head) = parse(&bytes) {
                assert!(head.path.iter().all(|it| is_plain(it)));
            }
        }
    }
}
