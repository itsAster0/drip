//! The release server: keeps every release of every app, and gives phones what their channel has. `docs/server.md` says what it does, why,
//! and who can do what. The signing keys never come here.

mod bucket;
mod counts;
pub mod curl;
mod dashboard;
mod guard;
mod http;
mod keeper;
pub mod pack;
pub mod patches;
pub mod prune;
mod settings;
mod state;
mod store;
pub mod switches;
mod watch;
#[cfg(test)]
extern crate self as drip_server;
#[cfg(test)]
#[path = "../tests/s3/mod.rs"]
mod s3;
#[cfg(test)]
mod tests;
pub mod time;
pub mod words;

use std::collections::BTreeSet;
use std::io::{self, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use drip_engine::release::{Key, MAX_FILE, Name, sha256};
use drip_release::{MAX_SLIP, signed_by, when};
use http::{Answer, Connection, Head};
use keeper::Done;

pub use bucket::Bucket;
pub use guard::{COUNTS, Guard, read_guard};
pub use keeper::{Check, Keeper, OPEN, PLAN, Part, Trouble};
pub use prune::{PruneDone, PruneOptions, PrunePlan};
pub use settings::{Log, Logins, Settings, new, random};
pub use state::{
    Book, Change, Channel, DEFAULT_PREVIEW_TTL, DEFAULT_REMIND, Entry, Going, Landed, MAIN,
    MAX_PREVIEW_TTL, MAX_PREVIEWS, MAX_REMIND, MIN_PREVIEW_TTL, Rollout, Shares, State, Step,
    Waiting, hex, is_app, is_channel, is_slug, preview_slug, read_preview_ttl, read_remind,
    shown_span, span, unhex,
};
pub use store::{Dated, Folder, Meta, Store, try_out};
pub use time::{Hours, LocalZone, format_offset, parse_moment};

/// How long somebody with the key may do what a [permission] says.
pub const PERMITTED: u64 = 5 * 60;
/// How long somebody waits for a place among those whose signature is checked.
const QUEUE: Duration = Duration::from_secs(5);
/// The clocks of two computers never agree.
const CLOCKS: u64 = 5 * 60;
/// The most bytes of a question. The names of all modules of a release fit.
const MAX_QUESTION: usize = 256 << 10;

/// A server that runs until this is dropped or [stopped](Running::stop).
pub struct Running {
    pub address: SocketAddr,
    ends: Arc<AtomicBool>,
    threads: Vec<JoinHandle<()>>,
}

impl Running {
    /// Waits for as long as it runs.
    pub fn wait(mut self) {
        for it in self.threads.drain(..) {
            let _ = it.join();
        }
    }

    pub fn stop(self) {}
}

impl Drop for Running {
    fn drop(&mut self) {
        self.ends.store(true, Ordering::SeqCst);
        // It waits for a connection, so it gets one.
        let _ = TcpStream::connect_timeout(&self.address, Duration::from_secs(1));
        for it in self.threads.drain(..) {
            it.thread().unpark();
            let _ = it.join();
        }
    }
}

struct Server {
    watches: watch::Watches,
    counts: counts::Counts,
    keeper: Keeper,
    logins: Logins,
    settings: Settings,
    /// How many requests are here.
    busy: AtomicUsize,
    checks: Gate,
    /// Wrong logins that wait for their answer.
    tries: Gate,
}

/// Lets only so many in at once: anybody can send a wrong signature, and each check takes a process of `openssl`.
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

/// Starts it. Everything that a stop left half done is made right before the first request.
pub fn start(keeper: Keeper, logins: Logins, settings: Settings) -> Result<Running, String> {
    try_out(&*keeper.store).map_err(|error| format!("The store can't be used: {error}"))?;
    keeper.begin().map_err(|why| why.to_string())?;
    let listener = TcpListener::bind(settings.listen);
    let listener = listener.map_err(|error| format!("{}: {error}", settings.listen))?;
    let address = listener.local_addr().map_err(|error| error.to_string())?;
    let ends = Arc::new(AtomicBool::new(false));
    let checks = Gate::new(settings.checks, QUEUE);
    let server = Arc::new(Server {
        watches: watch::Watches::default(),
        counts: counts::Counts::default(),
        keeper,
        logins,
        settings,
        busy: AtomicUsize::new(0),
        checks,
        tries: Gate::new(dashboard::TRIES, Duration::ZERO),
    });
    let clock = {
        let (server, ends) = (server.clone(), ends.clone());
        thread::spawn(move || {
            loop {
                thread::park_timeout(server.settings.look);
                if ends.load(Ordering::SeqCst) {
                    return;
                }
                if let Err(why) = server.keeper.tick() {
                    server.say(&why.to_string());
                }
            }
        })
    };
    let flush = {
        let (server, ends) = (server.clone(), ends.clone());
        thread::spawn(move || {
            let mut next = Instant::now();
            loop {
                thread::park_timeout(Duration::from_secs(300));
                if ends.load(Ordering::SeqCst) {
                    return;
                }
                let maintenance = Instant::now() >= next;
                server.keep_counts(maintenance);
                server.stop_bad();
                if maintenance {
                    next = Instant::now() + Duration::from_secs(3600);
                }
            }
        })
    };
    let watches = {
        let (server, ends) = (server.clone(), ends.clone());
        thread::spawn(move || {
            while !ends.load(Ordering::SeqCst) {
                server.watches.tick(&server.keeper);
                thread::park_timeout(Duration::from_millis(250));
            }
        })
    };
    let door = {
        let ends = ends.clone();
        thread::spawn(move || {
            for stream in listener.incoming() {
                if ends.load(Ordering::SeqCst) {
                    return;
                }
                match stream {
                    Ok(stream) => server.clone().let_in(stream),
                    // Too many files are open. Those that are here end soon.
                    Err(_) => thread::sleep(Duration::from_millis(50)),
                }
            }
        })
    };
    Ok(Running {
        address,
        ends,
        threads: vec![clock, door, flush, watches],
    })
}

/// What everybody may hear when the bucket is away.
const BUCKET: &str = "The server can't reach its bucket, so nothing can be changed now. Phones that read from the bucket or a cache go on. Try again in a minute";

/// Why a request ends without what it wanted: the status, and a word for a person.
struct Stop(u16, String);

impl From<Trouble> for Stop {
    fn from(trouble: Trouble) -> Self {
        let status = match &trouble {
            Trouble::Missing(_) => 404,
            Trouble::Signature => 401,
            Trouble::Refused(_) => 422,
            Trouble::Changed(_) => 409,
            // Most of what it does is done again by itself, and the program says every minute why it can't.
            Trouble::Disk(error) if error.kind() == bucket::AWAY => {
                return Stop(503, BUCKET.into());
            }
            Trouble::Damaged(_) | Trouble::Disk(_) => 500,
        };
        // What a disk says can have the path of a folder in it.
        let why = match trouble {
            Trouble::Disk(error) => Trouble::Disk(error.kind().into()).to_string(),
            other => other.to_string(),
        };
        Stop(status, why)
    }
}

impl From<u16> for Stop {
    fn from(status: u16) -> Self {
        let why = match status {
            400 => "This isn't a request that this server reads",
            401 => "This needs the key of the app or a login",
            405 => "This can't be done here",
            408 => "It took too long",
            410 => "This preview has ended",
            413 => "It's too large",
            429 => "Too many counts. Try later",
            431 => "Its headers are too long",
            503 => "Too many are here. Try again in a minute",
            _ => "There is nothing here",
        };
        Stop(status, why.into())
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.keep_counts(false);
    }
}

impl Server {
    fn let_in(self: Arc<Self>, stream: TcpStream) {
        if self.busy.fetch_add(1, Ordering::SeqCst) >= self.settings.connections {
            self.busy.fetch_sub(1, Ordering::SeqCst);
            http::turn_away(stream);
            return;
        }
        /// Counts it out again, also after a bug.
        struct Out(Arc<Server>);
        impl Drop for Out {
            fn drop(&mut self) {
                self.0.busy.fetch_sub(1, Ordering::SeqCst);
            }
        }
        let here = Out(self);
        let done = thread::Builder::new().spawn(move || {
            let here = here;
            here.0.serve(stream);
        });
        // Without a thread it's gone, and so is the connection.
        drop(done);
    }

    fn serve(&self, stream: TcpStream) {
        let begin = Instant::now();
        let mut connection = Connection::new(stream);
        let head = match connection.head(self.settings.head) {
            Ok(head) => head,
            // It left, or never was one that speaks HTTP. What it sent isn't written down, because nobody knows what it is.
            Err(status) => {
                if status != 0 {
                    let Stop(status, why) = status.into();
                    let answer = Answer::new(status, why + "\n");
                    let _ = connection.answer(&answer, false, self.settings.head);
                }
                return;
            }
        };
        if let [app, path] = &head.path[..]
            && path == "watch"
            && is_app(app)
            && let Some(key) = &head.watch
            && self.keeper.published(app).is_some()
        {
            if let Some(stream) = connection.upgrade() {
                self.watches.open(stream, app, key);
            }
            return;
        }
        let answer = match &head.path[..] {
            [first, rest @ ..] if first == dashboard::PATH && self.settings.dashboard => {
                self.dashboard(&head, rest, &mut connection)
            }
            // Who types only the address of the server means the pages.
            [] if self.settings.dashboard => Ok(dashboard::from_above()),
            _ => self.route(&head, &mut connection),
        };
        let patch = head.path.first().is_some_and(|it| it == "patches");
        let answer = match answer {
            Ok(answer) => answer,
            Err(Stop(0, _)) => return,
            Err(Stop(status, why)) => {
                if status == 500 && !patch {
                    self.say(&format!("/{}: {why}", head.path.join("/")));
                }
                Answer::new(status, why + "\n")
            }
        };
        let status = answer.status;
        let only_head = head.method == "HEAD";
        let _ = connection.answer(&answer, only_head, self.settings.body);
        if self.settings.log == Log::All && !patch {
            // The path is made of plain names, and a permission is never in it.
            let (path, took) = (head.path.join("/"), begin.elapsed().as_millis());
            self.say(&format!("{} /{path} {status} {took}ms", head.method));
        }
    }

    fn say(&self, what: &str) {
        (self.keeper.tell)(what);
    }

    fn route(&self, head: &Head, connection: &mut Connection) -> Result<Answer, Stop> {
        let path: Vec<&str> = head.path.iter().map(String::as_str).collect();
        let (gets, body) = (
            matches!(head.method.as_str(), "GET" | "HEAD"),
            |connection: &mut Connection, most| connection.body(head, most, self.settings.body),
        );
        match (&path[..], head.method.as_str()) {
            // What phones ask for. Everybody may.
            (["files", name], _) if gets => self.file(head, "files", name),
            (["patches", from, name], _) if gets => {
                let from = Name::read(from).ok_or(404)?;
                self.file(head, &format!("patches/{from}"), name)
            }
            (["ext", "switches", app], _) if gets && is_app(app) => {
                let path = format!("ext/switches/{app}");
                let bytes = self
                    .keeper
                    .store
                    .read(&path)
                    .map_err(Trouble::Disk)?
                    .ok_or(404)?;
                if !switches::valid_file(&bytes) {
                    return Err(500.into());
                }
                Ok(Answer::new(200, bytes))
            }
            ([app, "preview", slug], _) if gets && is_app(app) => Ok(self.preview_page(app, slug)),
            ([app, "preview", slug, short_name, list], _) if gets && path[0] != "api" => {
                self.list(head, app, &format!("preview/{slug}"), short_name, list)
            }
            ([app, channel, short_name, list], _) if gets && path[0] != "api" => {
                self.list(head, app, channel, short_name, list)
            }
            ([app, "counts"], "POST") if is_app(app) => {
                self.counts
                    .take(&self.keeper, app, &body(connection, 4096)?)?;
                Ok(Answer::new(200, ""))
            }
            // What developers ask for.
            (["api", app, "counts"], "GET") => {
                self.permitted(head, app)?;
                Ok(Answer::new(200, self.count_report(app)?.text()))
            }
            (["api", app], "GET") => {
                self.permitted(head, app)?;
                Ok(Answer::new(200, self.keeper.book(app)?.bytes()))
            }
            (["api", app, "papers", name], "GET") => {
                self.permitted(head, app)?;
                let name = Name::read(name).ok_or(404)?;
                Ok(Answer::new(200, self.keeper.part(app, Part::Paper(name))?))
            }
            (["api", app, "lacks"], "POST") => {
                self.permitted(head, app)?;
                let asked = body(connection, MAX_QUESTION)?;
                let parts = read_parts(&asked).ok_or(400)?;
                let lacks = self.keeper.lacks(app, &parts)?;
                Ok(Answer::new(200, shown_parts(&lacks)))
            }
            (["api", app, kind @ ("files" | "papers"), name], "PUT") => {
                self.permitted(head, app)?;
                let name = Name::read(name).ok_or(404)?;
                let part = match *kind {
                    "files" => Part::File(name),
                    _ => Part::Paper(name),
                };
                self.keeper
                    .put(app, part, &body(connection, MAX_FILE as usize)?)?;
                Ok(Answer::new(200, ""))
            }
            (["api", app, "releases"], "POST") => {
                // The signature of the slip is the permission. It's looked at before anything else.
                let signed = body(connection, MAX_SLIP)?;
                let _inside = self.checks.enter().ok_or(503)?;
                let before = self.keeper.book(app)?.count();
                let done = self.keeper.take(app, &signed)?;
                self.changed(before, done)
            }
            (["api", app, "releases", "with"], "POST") => {
                // Overriding the channel's defaults needs a login as well as the signed slip.
                let _by = self.login(head)?;
                let raw = body(connection, MAX_SLIP + 2048)?;
                let (rollout, signed) = read_release_with(&raw).ok_or(400)?;
                let _inside = self.checks.enter().ok_or(503)?;
                let before = self.keeper.book(app)?.count();
                let done = self.keeper.take_with(app, signed, Some(rollout))?;
                self.changed(before, done)
            }
            (["api", app, "releases", "preview"], "POST") => {
                // Creating or extending a preview channel needs a login as well as the signed preview slip.
                let _by = self.login(head)?;
                let raw = body(connection, MAX_SLIP + 256)?;
                let (ttl, signed) = read_release_preview(&raw).ok_or(400)?;
                let _inside = self.checks.enter().ok_or(503)?;
                let before = self.keeper.book(app)?.count();
                let done = self.keeper.take_preview(app, signed, ttl)?;
                self.changed(before, done)
            }
            (["api", app, "changes"], "POST") => {
                let by = self.login(head)?;
                let asked = body(connection, MAX_QUESTION)?;
                let (seen, change) = read_ask(&asked).ok_or(400)?;
                self.changed(seen, self.keeper.ask(app, seen, &change, &by)?)
            }
            (["api", app], "POST") => {
                let by = self.login(head)?;
                let asked = body(connection, MAX_QUESTION)?;
                let asked = str::from_utf8(&asked).ok().and_then(Change::decode);
                let Some(Change::App {
                    app: name,
                    key,
                    second,
                }) = asked.filter(|it| matches!(it, Change::App { .. }))
                else {
                    return Err(400.into());
                };
                if name != *app {
                    return Err(400.into());
                }
                self.changed(0, self.keeper.add_app(app, key, second, &by)?)
            }
            _ if gets || path.first() != Some(&"api") => Err(404.into()),
            _ => Err(405.into()),
        }
    }

    fn file(&self, head: &Head, folder: &str, name: &str) -> Result<Answer, Stop> {
        // Pre-packed `.gz` is served straight from the store without `Content-Encoding: gzip`,
        // and never packed on the fly for a request.
        if let Some(stem) = name.strip_suffix(".gz") {
            let hash = Name::read(stem).ok_or(404)?;
            let body = self
                .keeper
                .store
                .read(&format!("{folder}/{hash}.gz"))
                .map_err(Trouble::Disk)?
                .ok_or(404)?;
            return Ok(Answer {
                status: 200,
                body,
                forever: true,
                packed: false,
                from: head.from,
                etag: None,
                headers: None,
            });
        }
        let hash = Name::read(name).ok_or(404)?;
        // The places in a packed file are others, so the rest of one always comes plain.
        if head.unpacks
            && head.from == 0
            && let Some(packed) = self
                .keeper
                .store
                .read(&format!("{folder}/{hash}.gz"))
                .map_err(Trouble::Disk)?
        {
            return Ok(Answer {
                status: 200,
                body: packed,
                forever: true,
                packed: true,
                from: 0,
                etag: None,
                headers: None,
            });
        }
        // No app has to be named, because a module is under its own hash.
        let body = if folder == "files" {
            self.keeper
                .part("", Part::File(hash))
                .map_err(|why| match why {
                    Trouble::Missing(_) => Stop::from(404),
                    other => other.into(),
                })?
        } else {
            self.keeper
                .store
                .read(&format!("{folder}/{hash}"))
                .map_err(Trouble::Disk)?
                .ok_or(404)?
        };
        Ok(Answer {
            status: 200,
            body,
            forever: true,
            packed: false,
            from: head.from,
            etag: None,
            headers: None,
        })
    }

    /// Straight from the store, so a damaged `state` keeps no phone from what it had.
    /// Emits `ETag` and honors `If-None-Match` (`304 Not Modified`) for `.list` only;
    /// `.next` is always served whole with no `ETag`.
    fn list(
        &self,
        head: &Head,
        app: &str,
        channel: &str,
        short_name: &str,
        list: &str,
    ) -> Result<Answer, Stop> {
        let turn = list.strip_suffix(".list").or(list.strip_suffix(".next"));
        let turn = turn.filter(|it| it.parse().is_ok_and(|turn: u32| turn.to_string() == **it));
        let short = short_name.len() == 16 && short_name.bytes().all(|it| it.is_ascii_hexdigit());
        if !is_app(app) || !is_channel(channel) || !short || turn.is_none() {
            return Err(404.into());
        }
        let path = format!("{app}/{channel}/{short_name}/{list}");
        let body = match self.keeper.store.read(&path).map_err(Trouble::Disk)? {
            Some(body) => body,
            None => {
                if preview_slug(channel).is_some()
                    && list.ends_with(".list")
                    && let Ok(book) = self.keeper.book(app)
                    && !book.state.channels.contains_key(channel)
                    && book.state.expired_previews.contains(channel)
                {
                    return Err(410.into());
                }
                return Err(404.into());
            }
        };
        if list.ends_with(".list") {
            let etag = format!("\"{}\"", sha256(&body));
            if head
                .if_none_match
                .as_deref()
                .is_some_and(|value| http::etag_matches(value, &etag))
            {
                return Ok(Answer {
                    etag: Some(etag),
                    ..Answer::new(304, Vec::new())
                });
            }
            return Ok(Answer {
                etag: Some(etag),
                ..Answer::new(200, body)
            });
        }
        Ok(Answer::new(200, body))
    }

    fn changed(&self, before: u64, done: Done) -> Result<Answer, Stop> {
        for it in done.book.entries().skip(before as usize) {
            // The slip and its signature are long, and nobody can read them.
            let what = match &it.change {
                Change::Release(_) => {
                    let slip = done.book.state.slips.last_key_value().map(|it| &it.1.1);
                    slip.map_or(String::new(), |it| {
                        format!("release {} {}", it.number, it.version)
                    })
                }
                Change::App { app, .. } => format!("app {app}"),
                other => other.encode().trim_end().to_string(),
            };
            let line = format!("{}: {} by {}", done.book.state.app, what, it.by);
            self.say(&line);
        }
        Ok(Answer::new(200, done.late.unwrap_or_default()))
    }

    /// Whose login it is. Every wrong one hears the same.
    fn login(&self, head: &Head) -> Result<String, Stop> {
        let given = head.permission.as_deref();
        let login = given.and_then(|it| it.strip_prefix("Drip-Login "));
        let whose = self.logins.whose(login.unwrap_or(""));
        let whose = whose.map_err(|why| {
            self.say(&why);
            Stop(500, "The server can't read its logins".into())
        })?;
        whose.ok_or_else(|| Stop(401, "This login isn't right".into()))
    }

    /// Whoever has the key of the app or a login.
    fn permitted(&self, head: &Head, app: &str) -> Result<(), Stop> {
        let given = head.permission.as_deref().ok_or(401)?;
        let Some(signed) = given.strip_prefix("Drip-Key ") else {
            return self.login(head).map(|_| ());
        };
        let (until, signature) = signed.split_once('.').ok_or(401)?;
        let until: u64 = until.parse().map_err(|_| 401)?;
        let now = (self.keeper.now)();
        // Before the signature, because this costs nothing.
        if until < now || until > now + PERMITTED + CLOCKS {
            let why = format!(
                "The permission was until {}, and here it's {}. The clock of one of the two computers is wrong",
                when(until),
                when(now)
            );
            return Err(Stop(401, why));
        }
        let state = self.keeper.book(app)?.state;
        let signature = unhex(signature).ok_or(401)?;
        let bytes = drip_engine::release::join(&signature, permission(app, until).as_bytes());
        let _inside = self.checks.enter().ok_or(503)?;
        let verify = self.keeper.verify.clone();
        let verify: Box<drip_engine::release::Verify> = Box::new(move |a, b, c| verify(a, b, c));
        let by = signed_by(&bytes, &state.key.public, &state.second, &*verify);
        by.map(|_| ()).ok_or_else(|| Trouble::Signature.into())
    }
}

/// What somebody with the key signs to read the releases of an app and to send parts of a new one, until this time.
fn permission(app: &str, until: u64) -> String {
    format!("drip permission 1\napp {app}\nuntil {until}\n")
}

/// The names of parts, one in a line.
pub fn shown_parts(parts: &[Part]) -> String {
    let line = |it: &Part| match it {
        Part::File(name) => format!("file {name}\n"),
        Part::Paper(name) => format!("paper {name}\n"),
    };
    parts.iter().map(line).collect()
}

pub fn read_parts(bytes: &[u8]) -> Option<BTreeSet<Part>> {
    let line = |line: &str| {
        let (what, name) = line.split_once(' ')?;
        let name = Name::read(name)?;
        match what {
            "file" => Some(Part::File(name)),
            "paper" => Some(Part::Paper(name)),
            _ => None,
        }
    };
    str::from_utf8(bytes).ok()?.lines().map(line).collect()
}

/// Encodes a release with a rollout override: one rollout line, `\n`, then the raw signed slip bytes.
pub fn encode_release_with(rollout: &Rollout, signed: &[u8]) -> Vec<u8> {
    let head = format!("{}\n", rollout.encode());
    let mut out = Vec::with_capacity(head.len() + signed.len());
    out.extend_from_slice(head.as_bytes());
    out.extend_from_slice(signed);
    out
}

fn read_release_with(bytes: &[u8]) -> Option<(Rollout, &[u8])> {
    let nl = bytes.iter().position(|it| *it == b'\n')?;
    let head = str::from_utf8(&bytes[..nl]).ok()?;
    let rollout = Rollout::decode(head)?;
    Some((rollout, &bytes[nl + 1..]))
}

/// Encodes a preview release with its lifetime: `ttl <span\n>` followed by the raw signed slip bytes.
pub fn encode_release_preview(ttl: u64, signed: &[u8]) -> Vec<u8> {
    let head = format!("ttl {}\n", shown_span(ttl));
    let mut out = Vec::with_capacity(head.len() + signed.len());
    out.extend_from_slice(head.as_bytes());
    out.extend_from_slice(signed);
    out
}

fn read_release_preview(bytes: &[u8]) -> Option<(u64, &[u8])> {
    let nl = bytes.iter().position(|it| *it == b'\n')?;
    let head = str::from_utf8(&bytes[..nl]).ok()?;
    let ttl = read_preview_ttl(head.strip_prefix("ttl ")?).ok()?;
    Some((ttl, &bytes[nl + 1..]))
}

/// A change that somebody with a login asks for, with the number of the last change that they have seen.
pub fn shown_ask(seen: u64, change: &Change) -> String {
    let text = change.encode();
    let body = if matches!(change, Change::Switch(..)) {
        text.trim_end()
    } else {
        &text
    };
    format!("seen {seen}\n{body}")
}

fn read_ask(bytes: &[u8]) -> Option<(u64, Change)> {
    let (seen, change) = str::from_utf8(bytes).ok()?.split_once('\n')?;
    let seen = seen.strip_prefix("seen ")?.parse().ok()?;
    let change = if change.starts_with("switch ") {
        Change::decode(&format!("{change}\n"))?
    } else {
        Change::decode(change)?
    };
    Some((seen, change))
}

/// The change that adds an app.
pub fn new_app(app: &str, key: Key, second: Vec<u8>) -> Change {
    Change::App {
        app: app.into(),
        key,
        second,
    }
}

/// The time now, in seconds since 1970.
pub fn clock() -> u64 {
    let time = std::time::SystemTime::now().duration_since(std::time::SystemTime::UNIX_EPOCH);
    time.map_or(0, |it| it.as_secs())
}

/// The server of a folder, as `drip-server run` starts it.
pub fn open(settings: &Settings) -> Result<Keeper, String> {
    let store: Box<dyn Store> = if let Some(address) = &settings.bucket {
        Box::new(Bucket::new(address, settings)?)
    } else {
        let folder = Folder::new(&settings.store);
        let at = |error: io::Error| format!("{}: {error}", settings.store.display());
        Box::new(folder.map_err(at)?)
    };
    Ok(Keeper {
        store,
        now: Box::new(clock),
        seen: Mutex::default(),
        verify: Arc::new(drip_release::verify),
        tell: match settings.log {
            Log::Off => Box::new(|_| {}),
            // Whoever reads it may go away. That's no reason to end.
            _ => Box::new(|line| {
                let _ = writeln!(io::stdout(), "{} {line}", when(clock()));
            }),
        },
    })
}
