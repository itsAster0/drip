//! A bucket as the store: whatever speaks as S3 does. `curl` does the HTTPS and the signature. Not every bucket keeps the promise that a
//! [`Store`] needs, so the program [tries](drip_server_core::try_out) it at each start.

use std::collections::BTreeSet;
use std::fs;
use std::io::{self, ErrorKind};
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::thread;
use std::time::Duration;

use drip_engine::release::sha256;

use crate::curl::{Aside, Broken, basics, curl, run};
use crate::settings::Settings;
use crate::time::{parse_http_date, parse_iso_utc};
use drip_server_core::{Dated, Meta, Store, is_plain};
use std::sync::{Condvar, Mutex};

/// The kind of error when the bucket is away, or has too much to do. Everything else that a bucket says needs a person.
pub const AWAY: ErrorKind = ErrorKind::NotConnected;
/// The most bytes of a file. The changes of ten thousand releases fit.
const MOST: usize = 64 << 20;
/// Each has up to a thousand names.
const MAX_PAGES: usize = 10_000;
/// Before the one more try.
const PAUSE: Duration = Duration::from_millis(300);
/// The file with the key, in the folder of the server.
pub const KEY: &str = "bucket.key";

pub struct Bucket {
    address: String,
    /// The lines that sign a request. The secret is in them.
    signs: String,
    /// In seconds.
    call: u64,
    calls: usize,
    gate: Gate,
}

enum Method {
    Get(usize),
    Delete,
    Put,
    /// Only if there is none.
    New,
}

impl Bucket {
    pub fn new(address: &str, settings: &Settings) -> Result<Self, String> {
        let (id, secret) = read_key(&settings.home.join(KEY))?;
        let region = &settings.region;
        Ok(Bucket {
            address: address.into(),
            signs: format!("aws-sigv4 = \"aws:amz:{region}:s3\"\nuser = \"{id}:{secret}\"\n"),
            call: settings.call.as_secs(),
            calls: settings.calls,
            gate: Gate::new(settings.calls, settings.call),
        })
    }

    /// The lines of a request that has no address yet.
    fn lines(&self, method: &str, body: &[u8]) -> String {
        // Over HTTPS the bucket would believe the length alone. With this it refuses what was changed or cut on its way.
        format!(
            "{}{}request = \"{method}\"\nheader = \"x-amz-content-sha256: {}\"\n",
            basics(&self.address, self.call as f64),
            self.signs,
            sha256(body)
        )
    }

    fn once(
        &self,
        method: &Method,
        target: &str,
        body: &[u8],
        headers_out: Option<&Path>,
    ) -> io::Result<Result<(u16, Vec<u8>), Broken>> {
        let name = match method {
            Method::Get(_) => "GET",
            Method::Delete => "DELETE",
            Method::Put | Method::New => "PUT",
        };
        let mut config = self.lines(name, body);
        config += &format!("url = \"{}/{target}\"\n", self.address);
        if let Some(path) = headers_out {
            config += &format!("dump-header = \"{}\"\n", path.display());
        }
        let aside;
        if matches!(method, Method::Put | Method::New) {
            aside = Aside::new()?;
            config += &aside.body(body)?;
            // Immutable downloads may be cached. Keep the bucket private.
            let keep = if target.starts_with("files/") || target.starts_with("patches/") {
                "public, max-age=31536000, immutable"
            } else {
                "no-cache"
            };
            config += &format!(
                "header = \"Cache-Control: {keep}\"\nheader = \"Content-Type: application/octet-stream\"\n"
            );
        }
        if matches!(method, Method::New) {
            config += "header = \"If-None-Match: *\"\n";
        }
        let busy = || io::Error::new(AWAY, "too many wait for the bucket");
        let _inside = self.gate.enter().ok_or_else(busy)?;
        let most = match method {
            Method::Get(limit) => (*limit).max(4096),
            _ => MOST,
        };
        Ok(curl(&config, most))
    }

    /// One call, and one more when that can do no harm. An answer that says that something is wrong is an error, but for the two that a
    /// caller asks for: that there is no such file, and that there is one.
    fn call(&self, method: Method, target: &str, body: &[u8]) -> io::Result<(u16, Vec<u8>)> {
        let (status, body, _) = self.call_with_date(method, target, body, false)?;
        Ok((status, body))
    }

    fn call_with_date(
        &self,
        method: Method,
        target: &str,
        body: &[u8],
        capture_date: bool,
    ) -> io::Result<(u16, Vec<u8>, Option<u64>)> {
        let mut first = true;
        loop {
            let aside = if capture_date {
                Some(Aside::new()?)
            } else {
                None
            };
            let head_path = aside.as_ref().map(|it| it.0.join("head"));
            let said = self.once(&method, target, body, head_path.as_deref())?;
            // Asking for a new file twice could find the own one there, and say that somebody else was faster.
            let twice = !matches!(method, Method::New);
            let again = match &said {
                // With these it says that it did nothing.
                Ok((429, _)) => true,
                Ok((409, _)) => !twice,
                Ok((503, body)) if !twice => code(body) == "SlowDown",
                Ok((status, _)) => twice && *status >= 500,
                Err(broken) => twice || broken.unsent,
            };
            if again && first {
                first = false;
                thread::sleep(PAUSE);
                continue;
            }
            let (status, body) = said.map_err(|broken| {
                if broken.why == "the answer is too long" {
                    return io::Error::from(ErrorKind::InvalidData);
                }
                io::Error::new(AWAY, format!("the bucket doesn't answer: {}", broken.why))
            })?;
            let code = code(&body);
            let date = head_path.as_deref().and_then(last_modified_header);
            return match status {
                200..=299 => Ok((status, body, date)),
                412 if matches!(method, Method::New) => Ok((status, body, None)),
                // Without a bucket there is no file either, and then everything would seem to be new.
                404 if code == "NoSuchKey" => Ok((status, body, None)),
                _ => Err(refused(status, &code)),
            };
        }
    }

    /// Everything that begins so, in its order. With a delimiter a folder counts as one, and ends with a `/`.
    fn names(&self, prefix: &str, delimiter: &str) -> io::Result<BTreeSet<String>> {
        let prefix = prefix.replace('/', "%2F");
        let mut names = BTreeSet::new();
        let mut next = String::new();
        for _ in 0..MAX_PAGES {
            // In the order of their names, because that is what is signed.
            let target = format!("?{next}{delimiter}list-type=2&prefix={prefix}");
            let (_, body) = self.call(Method::Get(MOST), &target, &[])?;
            let text = String::from_utf8_lossy(&body);
            let odd = || io::Error::other("the bucket gave something that isn't a list of files");
            if !text.contains("<ListBucketResult") {
                return Err(odd());
            }
            let folders = between(&text, "<CommonPrefixes>", "</CommonPrefixes>");
            let folders = folders.flat_map(|it| between(it, "<Prefix>", "</Prefix>"));
            let all = between(&text, "<Key>", "</Key>").chain(folders);
            names.extend(all.map(String::from));
            if !text.contains("<IsTruncated>true</IsTruncated>") {
                return Ok(names);
            }
            let open = "<NextContinuationToken>";
            let token = between(&text, open, "</NextContinuationToken>").next();
            next = format!("continuation-token={}&", encoded(token.ok_or_else(odd)?));
        }
        Err(io::Error::other(
            "the list of files in the bucket never ends",
        ))
    }
}

/// What a bucket says in an error, without the rest: there it repeats who asked and what was signed.
fn code(body: &[u8]) -> String {
    let text = String::from_utf8_lossy(&body[..body.len().min(4096)]).into_owned();
    let code = between(&text, "<Code>", "</Code>").next().unwrap_or("");
    let plain = |it: &char| it.is_ascii_alphanumeric();
    code.chars().filter(plain).take(60).collect()
}

fn refused(status: u16, code: &str) -> io::Error {
    let (kind, why) = match status {
        429 | 500.. => (AWAY, "the bucket can't do it now"),
        401 | 403 => (
            ErrorKind::PermissionDenied,
            "the bucket doesn't let this key do it",
        ),
        409 => (AWAY, "somebody else writes the same file"),
        _ => (
            ErrorKind::Other,
            "the bucket says something else than expected",
        ),
    };
    io::Error::new(
        kind,
        format!(
            "{why}: {status} {}",
            match code {
                "NoSuchBucket" | "AccessDenied" | "SlowDown" | "SignatureDoesNotMatch" => code,
                _ => "",
            }
        ),
    )
}

fn between<'a>(text: &'a str, open: &str, close: &str) -> impl Iterator<Item = &'a str> {
    let all = text.split(open).skip(1);
    all.filter_map(move |it| it.split_once(close).map(|it| it.0))
}

/// The id and the secret from the file. It's refused when others can read it, because whoever has them can change what the server has.
fn read_key(path: &Path) -> Result<(String, String), String> {
    let at = |why: &dyn std::fmt::Display| format!("{}: {why}", path.display());
    let fix = "\n  Fix: write the id of the key, a `:` and its secret into it, and let nobody else read it (`chmod 600`)";
    let about = fs::metadata(path).map_err(|error| at(&error) + fix)?;
    if about.permissions().mode() & 0o077 != 0 {
        return Err(at(&"others on this computer can read it") + fix);
    }
    let text = fs::read_to_string(path).map_err(|error| at(&error) + fix)?;
    let plain = |it: &str| {
        let good = |c: u8| c.is_ascii_graphic() && !matches!(c, b'"' | b'\\');
        !it.is_empty() && it.bytes().all(good)
    };
    let key = text.trim().split_once(':');
    // Never what it holds.
    let key = key.filter(|(id, secret)| plain(id) && plain(secret));
    let (id, secret) = key.ok_or_else(|| at(&"this isn't a key") + fix)?;
    Ok((id.into(), secret.into()))
}

fn plain(path: &str) -> io::Result<&str> {
    let good = path.split('/').all(is_plain);
    good.then_some(path)
        .ok_or_else(|| ErrorKind::InvalidInput.into())
}

impl Store for Bucket {
    fn read(&self, path: &str, limit: usize) -> io::Result<Option<Vec<u8>>> {
        let (status, body) = self.call(Method::Get(limit), plain(path)?, &[])?;
        if status != 404 && body.len() > limit {
            return Err(ErrorKind::InvalidData.into());
        }
        Ok((status != 404).then_some(body))
    }

    fn read_dated(&self, path: &str, limit: usize) -> io::Result<Option<Dated>> {
        let (status, body, date) =
            self.call_with_date(Method::Get(limit), plain(path)?, &[], true)?;
        if status != 404 && body.len() > limit {
            return Err(ErrorKind::InvalidData.into());
        }
        Ok((status != 404).then_some((body, date)))
    }

    /// One `curl` for all of them, which keeps its connections. Only what went wrong is asked for alone.
    fn read_all(&self, paths: &[String], limit: usize) -> io::Result<Vec<Option<Vec<u8>>>> {
        Ok(self
            .read_all_dated(paths, limit)?
            .into_iter()
            .map(|it| it.map(|(body, _)| body))
            .collect())
    }

    fn read_all_dated(&self, paths: &[String], limit: usize) -> io::Result<Vec<Option<Dated>>> {
        if paths.len() < 2 {
            return paths.iter().map(|it| self.read_dated(it, limit)).collect();
        }
        let aside = Aside::new()?;
        let maximum = limit.max(4096);
        let base = self.lines("GET", &[]);
        let mut config = format!("parallel\nparallel-max = {}\n", self.calls);
        for (at, path) in paths.iter().enumerate() {
            if at > 0 {
                config += "next\n";
            }
            let file = aside.0.join(at.to_string());
            let head = aside.0.join(format!("h-{at}"));
            config += &base;
            config += &format!(
                "max-filesize = {maximum}\nwrite-out = \"{at} %{{http_code}} %{{exitcode}}\\n\"\nurl = \"{}/{}\"\noutput = \"{}\"\ndump-header = \"{}\"\n",
                self.address,
                plain(path)?,
                file.display(),
                head.display()
            );
        }
        let said = {
            let busy = || io::Error::new(AWAY, "too many wait for the bucket");
            let _inside = self.gate.enter().ok_or_else(busy)?;
            run(&config, MOST).0
        };
        let said = String::from_utf8_lossy(&said).into_owned();
        let good: BTreeSet<&str> = said.lines().collect();
        let read = paths.iter().enumerate().map(|(at, path)| {
            let there = good.contains(&*format!("{at} 200 0"));
            if !there && !good.contains(&*format!("{at} 404 0")) {
                return self.read_dated(path, limit);
            }
            let body = match fs::read(aside.0.join(at.to_string())) {
                Err(error) if error.kind() == ErrorKind::NotFound => vec![],
                body => body?,
            };
            if there && body.len() > limit {
                return Err(ErrorKind::InvalidData.into());
            }
            if there {
                let date = last_modified_header(&aside.0.join(format!("h-{at}")));
                return Ok(Some((body, date)));
            }
            if code(&body) == "NoSuchKey" {
                return Ok(None);
            }
            self.read_dated(path, limit)
        });
        read.collect()
    }

    fn create(&self, path: &str, bytes: &[u8]) -> io::Result<bool> {
        let (status, _) = self.call(Method::New, plain(path)?, bytes)?;
        Ok(status != 412)
    }

    fn replace(&self, path: &str, bytes: &[u8]) -> io::Result<()> {
        self.call(Method::Put, plain(path)?, bytes).map(|_| ())
    }

    fn remove(&self, path: &str) -> io::Result<()> {
        self.call(Method::Delete, plain(path)?, &[]).map(|_| ())
    }

    fn list(&self, folder: &str) -> io::Result<Vec<String>> {
        let folder = format!("{}/", plain(folder)?);
        let all = self.names(&folder, "delimiter=%2F&")?;
        let names = all.iter().filter_map(|it| it.strip_prefix(&folder));
        // One that nobody here could have written isn't ours.
        let names = names.map(|it| it.strip_suffix('/').unwrap_or(it));
        Ok(names.filter(|it| is_plain(it)).map(Into::into).collect())
    }

    /// Without asking for each folder on the way.
    fn list_deep(&self, folder: &str, deeper: usize) -> io::Result<Vec<String>> {
        let depth = plain(folder)?.split('/').count() + 1 + deeper;
        let all = self.names(&format!("{folder}/"), "")?;
        let good = |it: &String| it.split('/').count() == depth && plain(it).is_ok();
        Ok(all.into_iter().filter(good).collect())
    }

    fn meta(&self, path: &str) -> io::Result<Option<Meta>> {
        let path = plain(path)?;
        let prefix = path.replace('/', "%2F");
        let target = format!("?list-type=2&max-keys=1&prefix={prefix}");
        let (_, body) = self.call(Method::Get(MOST), &target, &[])?;
        let text = String::from_utf8_lossy(&body);
        if !text.contains("<ListBucketResult") {
            return Err(io::Error::other(
                "the bucket gave something that isn't a list of files",
            ));
        }
        let Some(block) = between(&text, "<Contents>", "</Contents>").next() else {
            return Ok(None);
        };
        let (key, meta) = parse_contents(block)?;
        Ok((key == path).then_some(meta))
    }

    fn list_meta(&self, folder: &str) -> io::Result<Vec<(String, Meta)>> {
        let prefix_raw = format!("{}/", plain(folder)?);
        let prefix = prefix_raw.replace('/', "%2F");
        let mut all: Vec<(String, Meta)> = vec![];
        let mut next = String::new();
        for _ in 0..MAX_PAGES {
            let target = format!("?{next}delimiter=%2F&list-type=2&prefix={prefix}");
            let (_, body) = self.call(Method::Get(MOST), &target, &[])?;
            let text = String::from_utf8_lossy(&body);
            let odd = || io::Error::other("the bucket gave something that isn't a list of files");
            if !text.contains("<ListBucketResult") {
                return Err(odd());
            }
            for block in between(&text, "<Contents>", "</Contents>") {
                let (key, meta) = parse_contents(block)?;
                if let Some(name) = key.strip_prefix(&prefix_raw)
                    && is_plain(name)
                {
                    all.push((name.into(), meta));
                }
            }
            if !text.contains("<IsTruncated>true</IsTruncated>") {
                all.sort_by(|a, b| a.0.cmp(&b.0));
                return Ok(all);
            }
            let open = "<NextContinuationToken>";
            let token = between(&text, open, "</NextContinuationToken>").next();
            next = format!("continuation-token={}&", encoded(token.ok_or_else(odd)?));
        }
        Err(io::Error::other(
            "the list of files in the bucket never ends",
        ))
    }

    fn touch(&self, path: &str, bytes: &[u8]) -> io::Result<()> {
        // Putting the same bytes again gives the object a fresh LastModified date in S3.
        self.replace(path, bytes)
    }

    fn is_public(&self, path: &str) -> io::Result<bool> {
        let config = basics(&self.address, self.call as f64);
        let config = format!("{config}url = \"{}/{}\"\n", self.address, plain(path)?);
        Ok(curl(&config, MOST).is_ok_and(|it| it.0 == 200))
    }
}

fn last_modified_header(path: &Path) -> Option<u64> {
    let bytes = fs::read(path).ok()?;
    let text = String::from_utf8_lossy(&bytes);
    for line in text.lines() {
        let Some((name, value)) = line.split_once(':') else {
            continue;
        };
        if name.trim().eq_ignore_ascii_case("last-modified") {
            return parse_http_date(value.trim());
        }
    }
    None
}

fn parse_contents(block: &str) -> io::Result<(String, Meta)> {
    let odd = || io::Error::other("the bucket gave something that isn't a list of files");
    let key = between(block, "<Key>", "</Key>").next().ok_or_else(odd)?;
    let size = between(block, "<Size>", "</Size>")
        .next()
        .and_then(|it| it.parse::<u64>().ok())
        .ok_or_else(|| io::Error::other("the bucket gave an unreadable file size"))?;
    let modified = between(block, "<LastModified>", "</LastModified>")
        .next()
        .and_then(parse_iso_utc)
        .ok_or_else(|| io::Error::other("the bucket gave an unreadable file date"))?;
    Ok((key.into(), Meta { size, modified }))
}

/// As a part of an address, from XML.
fn encoded(text: &str) -> String {
    let text = text.replace("&#34;", "\"").replace("&quot;", "\"");
    let text = text.replace("&lt;", "<").replace("&gt;", ">");
    let text = text.replace("&amp;", "&");
    let mut out = String::new();
    for it in text.bytes() {
        if it.is_ascii_alphanumeric() || b"-._~".contains(&it) {
            out.push(char::from(it));
        } else {
            out += &format!("%{it:02X}");
        }
    }
    out
}
struct Gate {
    free: Mutex<usize>,
    more: Condvar,
    /// How long somebody waits for a place.
    patience: Duration,
}

impl Gate {
    fn new(free: usize, patience: Duration) -> Self {
        Gate {
            free: Mutex::new(free),
            more: Condvar::new(),
            patience,
        }
    }

    fn enter(&self) -> Option<Inside<'_>> {
        let free = self.free.lock().unwrap_or_else(|it| it.into_inner());
        let left = self
            .more
            .wait_timeout_while(free, self.patience, |free| *free == 0);
        let (mut free, waited) = left.unwrap_or_else(|it| it.into_inner());
        if waited.timed_out() {
            return None;
        }
        *free -= 1;
        Some(Inside(self))
    }
}

struct Inside<'a>(&'a Gate);

impl Drop for Inside<'_> {
    fn drop(&mut self) {
        *self.0.free.lock().unwrap_or_else(|it| it.into_inner()) += 1;
        self.0.more.notify_one();
    }
}
