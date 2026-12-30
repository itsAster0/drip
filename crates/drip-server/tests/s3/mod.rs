//! As much of S3 as the server asks for, for tests on this machine. It isn't a real one: it checks what is asked, but not the signature
//! itself. So with `DRIP_TRY_BUCKET` (an address such as `http://127.0.0.1:9000`), `DRIP_TRY_KEY` (`id:secret`) and `DRIP_TRY_REGION` the same
//! tests make their buckets on a real one.

use std::collections::{BTreeMap, BTreeSet};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use drip_engine::release::sha256;
use drip_server::curl::{basics, curl};
use drip_server::time::{format_http_date, format_iso_utc};

pub const SECRET: &str = "a+secret/that=nobody-may-see";

/// What becomes of one request.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[allow(dead_code)]
pub enum Act {
    Good,
    /// The connection ends before anything is done.
    Lost,
    /// It's done, and nobody hears it.
    Unheard,
    /// An answer with this status and code, and nothing is done.
    Says(u16, &'static str),
}

#[allow(dead_code)]
pub type Plan = Box<dyn Fn(usize, &str) -> Act + Send>;

pub struct Fake {
    pub address: SocketAddr,
    pub files: Mutex<BTreeMap<String, (Vec<u8>, u64)>>,
    /// When non-zero, PUTs stamp this UTC second; when 0, uses the wall clock.
    pub clock: AtomicU64,
    /// By the number of the request, and what it asks: `PUT /bucket/path`.
    pub plan: Mutex<Plan>,
    pub count: AtomicUsize,
    /// It writes over a file that is there, whatever it was asked.
    pub careless: AtomicBool,
    /// Anybody may read.
    pub public: AtomicBool,
    pub asked: Mutex<Vec<String>>,
    /// Request headers received on the last PUT to each bucket path.
    pub put_headers: Mutex<BTreeMap<String, BTreeMap<String, String>>>,
}

impl Fake {
    pub fn new() -> Arc<Fake> {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let fake = Arc::new(Fake {
            address: listener.local_addr().unwrap(),
            files: Mutex::default(),
            clock: AtomicU64::new(0),
            plan: Mutex::new(Box::new(|_, _| Act::Good)),
            count: AtomicUsize::new(0),
            careless: AtomicBool::new(false),
            public: AtomicBool::new(false),
            asked: Mutex::default(),
            put_headers: Mutex::default(),
        });
        let here = fake.clone();
        thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let here = here.clone();
                thread::spawn(move || while here.serve(&stream).is_some() {});
            }
        });
        fake
    }

    fn now(&self) -> u64 {
        match self.clock.load(Ordering::SeqCst) {
            0 => drip_server::clock(),
            at => at,
        }
    }

    /// Rewrites the LastModified timestamp of matching objects (e.g. `files/<sha>`), for prune tests.
    #[allow(dead_code)]
    pub fn set_modified(&self, suffix: &str, at: u64) {
        let needle = format!("/{suffix}");
        let mut files = self.files.lock().unwrap();
        for (key, (_, modified)) in files.iter_mut() {
            if key.ends_with(&needle) {
                *modified = at;
            }
        }
    }

    /// One request. `None` ends the connection.
    fn serve(&self, mut stream: &TcpStream) -> Option<()> {
        stream
            .set_read_timeout(Some(Duration::from_secs(20)))
            .ok()?;
        let mut from = BufReader::new(stream);
        let mut first = String::new();
        from.read_line(&mut first).ok()?;
        let mut words = first.split(' ');
        let (method, target) = (words.next()?.to_string(), words.next()?.to_string());
        let mut heads = BTreeMap::new();
        loop {
            let mut line = String::new();
            from.read_line(&mut line).ok()?;
            let Some((name, value)) = line.trim_end().split_once(':') else {
                break;
            };
            heads.insert(name.to_ascii_lowercase(), value.trim().to_string());
        }
        let length = heads
            .get("content-length")
            .map_or(0, |it| it.parse().unwrap());
        let mut body = vec![0; length];
        from.read_exact(&mut body).ok()?;
        let what = format!("{method} {target}");
        let act = {
            let number = self.count.fetch_add(1, Ordering::SeqCst);
            self.asked.lock().unwrap().push(what.clone());
            self.plan.lock().unwrap()(number, &what)
        };
        let (status, answer, modified) = match act {
            Act::Lost => return None,
            Act::Says(status, code) => (status, error(code), None),
            Act::Good | Act::Unheard => self.answer(&method, &target, &heads, body),
        };
        if act == Act::Unheard {
            return None;
        }
        let date_header = modified
            .map(|at| format!("Last-Modified: {}\r\n", format_http_date(at)))
            .unwrap_or_default();
        let head = format!(
            "HTTP/1.1 {status} x\r\n{date_header}Content-Length: {}\r\n\r\n",
            answer.len()
        );
        stream.write_all(&[head.as_bytes(), &answer].concat()).ok()
    }

    fn answer(
        &self,
        method: &str,
        target: &str,
        heads: &BTreeMap<String, String>,
        body: Vec<u8>,
    ) -> (u16, Vec<u8>, Option<u64>) {
        let signed = heads.get("authorization").is_some_and(|it| {
            let names = it.split_once("SignedHeaders=").map_or("", |it| it.1);
            let names = names.split(',').next().unwrap_or("");
            let none = heads.contains_key("if-none-match");
            it.starts_with("AWS4-HMAC-SHA256 Credential=tester/")
                && (!none || names.split(';').any(|it| it == "if-none-match"))
                && heads.get("x-amz-content-sha256") == Some(&sha256(&body).to_string())
        });
        if !signed && !(self.public.load(Ordering::SeqCst) && method == "GET") {
            return (403, error("AccessDenied"), None);
        }
        let (bucket, rest) = target[1..].split_once('/').unwrap_or((&target[1..], ""));
        let mut files = self.files.lock().unwrap();
        // A bucket is its own name in the map, so a wrong one is found out.
        if method == "PUT" && rest.is_empty() {
            files.insert(bucket.into(), (vec![], self.now()));
            return (200, vec![], None);
        }
        if !files.contains_key(bucket) {
            return (404, error("NoSuchBucket"), None);
        }
        if let Some(query) = rest.strip_prefix('?') {
            return (200, list(&files, bucket, query), None);
        }
        let path = format!("{bucket}/{rest}");
        match method {
            "GET" => match files.get(&path) {
                Some((bytes, modified)) => (200, bytes.clone(), Some(*modified)),
                None => (404, error("NoSuchKey"), None),
            },
            "DELETE" => {
                files.remove(&path);
                (204, vec![], None)
            }
            "PUT" => {
                let new = heads.get("if-none-match").is_some_and(|it| it == "*");
                if new && files.contains_key(&path) && !self.careless.load(Ordering::SeqCst) {
                    return (412, error("PreconditionFailed"), None);
                }
                self.put_headers
                    .lock()
                    .unwrap()
                    .insert(path.clone(), heads.clone());
                files.insert(path, (body, self.now()));
                (200, vec![], None)
            }
            _ => (400, error("NotImplemented"), None),
        }
    }
}

fn error(code: &str) -> Vec<u8> {
    // Real ones repeat more than this about who asked.
    format!("<?xml version=\"1.0\"?><Error><Code>{code}</Code><Message>x</Message><AWSAccessKeyId>tester</AWSAccessKeyId></Error>").into()
}

/// Only five names at a time, so that nobody forgets to ask for the rest.
fn list(files: &BTreeMap<String, (Vec<u8>, u64)>, bucket: &str, query: &str) -> Vec<u8> {
    let value = |name: &str| {
        let mut all = query.split('&').filter_map(|it| it.split_once('='));
        all.find(|it| it.0 == name)
            .map(|it| it.1.replace("%2F", "/").replace("%2B", "+"))
    };
    let prefix = value("prefix").unwrap();
    let delimiter = value("delimiter");
    let limit = value("max-keys")
        .and_then(|it| it.parse::<usize>().ok())
        .unwrap_or(5)
        .min(5);
    let names: BTreeSet<String> = files
        .keys()
        .filter_map(|it| it.strip_prefix(&format!("{bucket}/{prefix}")))
        .map(|it| match (delimiter.as_deref(), it.split_once('/')) {
            (Some("/"), Some((folder, _))) => format!("{folder}/"),
            _ => it.into(),
        })
        .collect();
    let after = value("continuation-token").map(|it| it[1..].to_string());
    let mut left = names.into_iter().filter(|it| Some(it) > after.as_ref());
    let some: Vec<String> = left.by_ref().take(limit).collect();
    let mut out = format!("<?xml version=\"1.0\"?><ListBucketResult><Prefix>{prefix}</Prefix>");
    if left.next().is_some() {
        out += &format!(
            "<IsTruncated>true</IsTruncated><NextContinuationToken>+{}</NextContinuationToken>",
            some.last().unwrap()
        );
    } else {
        out += "<IsTruncated>false</IsTruncated>";
    }
    for it in some {
        out += &if it.ends_with('/') {
            format!("<CommonPrefixes><Prefix>{prefix}{it}</Prefix></CommonPrefixes>")
        } else {
            let full = format!("{bucket}/{prefix}{it}");
            let (size, modified) = files
                .get(&full)
                .map_or((0, 0), |(bytes, at)| (bytes.len(), *at));
            format!(
                "<Contents><Key>{prefix}{it}</Key><LastModified>{}</LastModified><Size>{size}</Size></Contents>",
                format_iso_utc(modified)
            )
        };
    }
    (out + "</ListBucketResult>").into()
}

/// A new bucket on the fake, or on a real one when the tests got one. The lines for the settings of a server that uses it are written into
/// this folder, with the key.
pub fn bucket(fake: &Fake, home: &Path, name: &str) -> String {
    let real = std::env::var("DRIP_TRY_BUCKET").ok();
    let var = |name: &str, or: &str| std::env::var(name).unwrap_or(or.into());
    let base = real.clone().unwrap_or(format!("http://{}", fake.address));
    let key = var("DRIP_TRY_KEY", &format!("tester:{SECRET}"));
    let region = var("DRIP_TRY_REGION", "us-east-1");
    let name = format!("{name}-{}", &drip_server::random().unwrap()[..12]);
    let address = format!("{base}/{name}");
    let config = format!(
        "{}aws-sigv4 = \"aws:amz:{region}:s3\"\nuser = \"{key}\"\nrequest = \"PUT\"\nurl = \"{address}\"\nheader = \"x-amz-content-sha256: {}\"\n",
        basics(&base, 20),
        sha256(b"")
    );
    let made = curl(&config, 10_000).unwrap_or_else(|it| panic!("{}", it.why));
    assert_eq!(made.0, 200, "{}", String::from_utf8_lossy(&made.1));
    std::fs::create_dir_all(home).unwrap();
    let file = home.join("bucket.key");
    std::fs::write(&file, key + "\n").unwrap();
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600)).unwrap();
    format!("bucket {address}\nregion {region}\n")
}

/// Whether the tests run with a real one, where nothing can be made to fail.
#[allow(dead_code)]
pub fn is_real() -> bool {
    std::env::var("DRIP_TRY_BUCKET").is_ok()
}
