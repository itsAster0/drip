//! Counts sent by phones: taking them, keeping them in daily parts and snapshots, and handing them on.
mod disk;
mod report;
mod sketch;
#[cfg(test)]
mod tests;

pub(crate) use report::Starts;

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::io::{self, ErrorKind};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, SyncSender, TrySendError};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use drip_engine::release::{is_channel, sha256};
use drip_release::when;
use drip_server_core::{Action, Builder, Context, Core, Query, Response, Store, View, is_app};
use sketch::Sketch;

use crate::{Own, Setup};

pub(crate) const FILE_LIMIT: usize = 8 << 20;
const MESSAGE_LIMIT: usize = 4096;
const STARTS: usize = 0;
const BAD: usize = 1;
const BUGS: usize = 2;
const CRASH: usize = 3;
const CUT: usize = 4;
const WARN: usize = 5;
const OVER: usize = 6;
const LOWER: usize = 7;
const PEAK: usize = 8;
const KEYSTORE: usize = 13;
const RANDOM: usize = 14;
const OTHER: usize = 15;
const LATE_CRASH: usize = 16;
const BANDS: [&str; 5] = ["32", "64", "96", "128", "more"];
const FIELDS: [&str; 8] = [
    "starts",
    "bad",
    "bug_starts",
    "crashes",
    "cut",
    "mem_warn",
    "mem_over",
    "mem_lower",
];
const DAY: u64 = 86_400;
const GROUPS: usize = 256;
const MAX_LIVE: usize = 1024;
/// How many UTC days of counts stay, including today.
const DAYS: u64 = 90;
const FLUSH_EVERY: u64 = 300;
const MAINTAIN_EVERY: u64 = 3_600;
const HAND_QUEUE: usize = 1024;
static NEXT_COUNTS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
type Handler = Arc<dyn Fn(&Message) + Send + Sync>;

fn stamp(day: u64) -> String {
    when(day.saturating_mul(DAY))[..10].into()
}
fn date(text: &str) -> Option<u64> {
    if text.len() != 10 || !text.is_ascii() {
        return None;
    }
    let mut parts = text.split('-');
    let year: i32 = parts.next()?.parse().ok()?;
    let month: u8 = parts.next()?.parse().ok()?;
    let day: u8 = parts.next()?.parse().ok()?;
    if parts.next().is_some() {
        return None;
    }
    let seconds = crate::time::civil_to_unix(year, month, day, 0, 0)?;
    let day = seconds / DAY;
    (stamp(day) == text).then_some(day)
}
fn hash(text: &str) -> u64 {
    u64::from_le_bytes(sha256(text.as_bytes()).0[..8].try_into().unwrap())
}
fn number(s: &str) -> Option<u64> {
    s.bytes()
        .all(|b| b.is_ascii_digit())
        .then(|| s.parse().ok())?
}
fn hex(s: &str, n: usize) -> bool {
    s.len() == n
        && s.bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}
fn place(s: &str) -> bool {
    if s.len() > 256 || !s.starts_with(|c: char| c.is_ascii_alphabetic()) {
        return false;
    }
    let mut words = s.split(' ');
    let kind = words.next().unwrap_or_default();
    kind.bytes().all(|b| b.is_ascii_alphanumeric())
        && words.enumerate().all(|(i, w)| {
            i < 32
                && w.split_once(':')
                    .is_some_and(|(a, b)| number(a).is_some() && number(b).is_some())
        })
}

#[derive(Default, Clone)]
pub(super) struct Totals {
    pub(super) n: [u64; 17],
    pub(super) bugs: BTreeMap<String, u64>,
}

impl Totals {
    fn valid(&self) -> bool {
        let n = &self.n;
        n[BAD] <= n[STARTS]
            && n[CUT] <= n[STARTS] - n[BAD]
            && n[BUGS] <= n[BAD]
            && n[CRASH] <= n[BAD]
            && n[BAD] - n[BUGS] <= n[CRASH]
            && n[WARN..=LOWER].iter().all(|&v| v <= n[STARTS])
            && n[PEAK..KEYSTORE]
                .iter()
                .map(|&x| u128::from(x))
                .sum::<u128>()
                <= u128::from(n[STARTS])
            && self
                .bugs
                .values()
                .all(|&count| count > 0 && count <= n[BUGS])
    }

    fn join(&mut self, other: &Self) {
        for (x, y) in self.n.iter_mut().zip(other.n) {
            *x = x.saturating_add(y)
        }
        for (place, &n) in &other.bugs {
            let total = self.bugs.entry(place.clone()).or_default();
            *total = total.saturating_add(n);
            if self.bugs.len() > 64
                && let Some((key, &count)) = self.bugs.iter().min_by_key(|(_, v)| **v)
            {
                self.n[OTHER] = self.n[OTHER].saturating_add(count);
                self.bugs.remove(&key.clone());
            }
        }
    }
}

type Group = (u64, String, String);
type PersonKey = (u64, String);
type UndoneKey = (u64, String);

#[derive(Default, Clone)]
pub(super) struct Day {
    pub(super) rows: BTreeMap<Group, Totals>,
    /// Phones by release and channel.
    pub(super) people: BTreeMap<PersonKey, Sketch>,
    /// Those that had a bad start, or undid the release.
    pub(super) bad_people: BTreeMap<PersonKey, Sketch>,
    pub(super) undone: BTreeMap<UndoneKey, u64>,
}

/// One message from a phone that passed the checks and counted.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Message {
    pub app: String,
    pub id: String,
    pub build: String,
    pub release: u64,
    pub channel: String,
    /// UTC `YYYY-MM-DD`.
    pub day: String,
    pub starts: u64,
    pub bad: u64,
    pub bug_starts: u64,
    pub crashes: u64,
    pub late_crashes: u64,
    pub cut: u64,
    pub mem_warn: u64,
    pub mem_over: u64,
    pub mem_lower: u64,
    pub mem_peak_32: u64,
    pub mem_peak_64: u64,
    pub mem_peak_96: u64,
    pub mem_peak_128: u64,
    pub mem_peak_more: u64,
    pub bugs: BTreeMap<String, u64>,
    pub undone: Vec<u64>,
}

impl Message {
    pub fn memory_warnings(&self) -> u64 {
        self.mem_warn
    }
    pub fn memory_stops(&self) -> u64 {
        self.mem_over
    }
    pub fn memory_lowered(&self) -> u64 {
        self.mem_lower
    }
}

struct Incoming {
    day: u64,
    msg: u64,
    release: u64,
    build: String,
    channel: String,
    /// Hash of the id, for the daily limits of one id.
    id: Option<u64>,
    /// Set only for an id of the app's own.
    own_id: Option<String>,
    /// Whether the id is the phone's own random or Keystore id, which goes into the phone sketches.
    phone: bool,
    totals: Totals,
    undone: BTreeSet<u64>,
}

fn valid_own_id(text: &str) -> bool {
    (1..=64).contains(&text.chars().count()) && !text.chars().any(char::is_control)
}

impl Incoming {
    fn parse(app: &str, body: &[u8], today: u64) -> Option<Self> {
        if body.len() > MESSAGE_LIMIT || !is_app(app) {
            return None;
        }
        let text = std::str::from_utf8(body)
            .ok()?
            .strip_suffix('\n')?
            .strip_prefix("drip counts 1\n")?;
        let mut fields = BTreeMap::new();
        let mut undone = BTreeSet::new();
        let mut totals = Totals::default();
        let n = &mut totals.n;
        for line in text.split('\n') {
            let (key, value) = line.split_once(' ')?;
            match key {
                "bug" => {
                    let (count, name) = value.split_once(' ')?;
                    if totals.bugs.len() >= 16
                        || !place(name)
                        || totals.bugs.insert(name.into(), number(count)?).is_some()
                    {
                        return None;
                    }
                }
                "undone" => {
                    let release = number(value)?;
                    if release == 0 || undone.len() >= 16 || !undone.insert(release) {
                        return None;
                    }
                }
                "mem_peak" => {
                    let (band, count) = value.split_once(' ')?;
                    let i = PEAK + BANDS.iter().position(|&b| b == band)?;
                    if n[i] != 0 || number(count)? == 0 {
                        return None;
                    }
                    n[i] = number(count)?;
                }
                _ => {
                    if fields.insert(key, value).is_some() {
                        return None;
                    }
                }
            }
        }
        if fields.remove("app")? != app {
            return None;
        }
        let msg = fields.remove("msg")?;
        if !hex(msg, 16) {
            return None;
        }
        let msg = u64::from_str_radix(msg, 16).ok()?;
        let release = number(fields.remove("release")?)?;
        let build = fields.remove("build");
        let channel = fields.remove("channel");
        if build.is_some_and(|b| !hex(b, 16)) || channel.is_some_and(|c| !is_channel(c)) {
            return None;
        }
        let day = date(fields.remove("day")?)?;
        let day = if day + 7 < today || day > today + 1 {
            today
        } else {
            day
        };
        let (id, own_id, phone) = if let Some(id) = fields.remove("id") {
            match fields.remove("id_source")? {
                "keystore" => {
                    if !hex(id, 32) {
                        return None;
                    }
                    n[KEYSTORE] = 1;
                    (Some(hash(id)), None, true)
                }
                "random" => {
                    if !hex(id, 32) {
                        return None;
                    }
                    n[RANDOM] = 1;
                    (Some(hash(id)), None, true)
                }
                "own" => {
                    if !valid_own_id(id) {
                        return None;
                    }
                    (Some(hash(id)), Some(id.to_string()), false)
                }
                _ => return None,
            }
        } else {
            (None, None, false)
        };
        for (i, key) in FIELDS.iter().enumerate() {
            if let Some(value) = fields.remove(key) {
                n[i] = number(value)?
            } else if i < CUT {
                return None;
            }
        }
        if let Some(value) = fields.remove("late_crashes") {
            n[LATE_CRASH] = number(value)?;
        }
        if !fields.is_empty()
            || n[STARTS].saturating_add(n[LATE_CRASH]) > 50
            || (n[STARTS] == 0 && n[LATE_CRASH] == 0 && undone.is_empty())
            || !totals.valid()
            // A frozen batch this large can never fit, even after a retry.
            || totals.bugs.values().sum::<u64>() > 16
        {
            return None;
        }
        Some(Self {
            msg,
            day,
            release,
            build: build.unwrap_or("").into(),
            channel: channel.unwrap_or("").into(),
            id,
            own_id,
            phone,
            totals,
            undone,
        })
    }

    fn public(&self, app: &str, id: &str) -> Message {
        let n = &self.totals.n;
        Message {
            app: app.into(),
            id: id.into(),
            build: self.build.clone(),
            release: self.release,
            channel: self.channel.clone(),
            day: stamp(self.day),
            starts: n[STARTS],
            bad: n[BAD],
            bug_starts: n[BUGS],
            crashes: n[CRASH],
            late_crashes: n[LATE_CRASH],
            cut: n[CUT],
            mem_warn: n[WARN],
            mem_over: n[OVER],
            mem_lower: n[LOWER],
            mem_peak_32: n[PEAK],
            mem_peak_64: n[PEAK + 1],
            mem_peak_96: n[PEAK + 2],
            mem_peak_128: n[PEAK + 3],
            mem_peak_more: n[PEAK + 4],
            bugs: self.totals.bugs.clone(),
            undone: self.undone.iter().copied().collect(),
        }
    }
}

#[derive(Default)]
struct Live {
    days: BTreeMap<(String, u64), Day>,
    groups: usize,
    ring: VecDeque<u64>,
    recent: HashSet<u64>,
    limits: HashMap<u64, (u8, u8)>,
    order: VecDeque<u64>,
}

impl Live {
    fn take(&mut self, app: &str, msg: Incoming) -> Result<Option<Message>, u16> {
        let token = hash(&format!("{app}:{}", msg.msg));
        if self.recent.contains(&token) {
            return Ok(None);
        }
        let key = (app.to_string(), msg.day);
        let day = self.days.get(&key);
        let fresh = day.is_none_or(|d| {
            !d.rows
                .contains_key(&(msg.release, msg.build.clone(), msg.channel.clone()))
        });
        if fresh && (self.groups >= MAX_LIVE || day.is_some_and(|d| d.rows.len() >= GROUPS)) {
            return Err(429);
        }
        if day.is_some_and(|d| {
            d.undone.len()
                + msg
                    .undone
                    .iter()
                    .filter(|r| !d.undone.contains_key(&(**r, msg.channel.clone())))
                    .count()
                > GROUPS
        }) {
            return Err(429);
        }
        if let Some(id) = msg.id {
            let bugs = msg.totals.bugs.values().sum::<u64>();
            let key = hash(&format!("{app}:{}:{id}", msg.day));
            let (starts, places) = self.limits.get(&key).copied().unwrap_or_default();
            let events = (msg.totals.n[STARTS] + msg.totals.n[LATE_CRASH]) as u8;
            let used = (starts.saturating_add(events), places + bugs as u8);
            if used.0 > 50 || used.1 > 16 {
                return Err(429);
            }
            if self.limits.insert(key, used).is_none() {
                self.order.push_back(key);
                if self.order.len() > 100_000
                    && let Some(old) = self.order.pop_front()
                {
                    self.limits.remove(&old);
                }
            }
        }
        self.recent.insert(token);
        self.ring.push_back(token);
        if self.ring.len() > 65_536
            && let Some(old) = self.ring.pop_front()
        {
            self.recent.remove(&old);
        }
        self.groups += usize::from(fresh);
        let channel = msg.channel.clone();
        let release = msg.release;
        let phone = msg.id;
        let own = msg.own_id.clone();
        let day = self.days.entry(key).or_default();
        if msg.phone
            && let Some(id) = phone
            && msg.totals.n[STARTS] != 0
        {
            day.people
                .entry((release, channel.clone()))
                .or_default()
                .insert(id)
        }
        if msg.phone
            && let Some(id) = phone
        {
            let bad = (msg.totals.n[BAD] != 0 || msg.totals.n[LATE_CRASH] != 0).then_some(release);
            for r in bad.into_iter().chain(msg.undone.iter().copied()) {
                day.bad_people
                    .entry((r, channel.clone()))
                    .or_default()
                    .insert(id)
            }
        }
        day.rows
            .entry((release, msg.build.clone(), channel.clone()))
            .or_default()
            .join(&msg.totals);
        for r in &msg.undone {
            *day.undone.entry((*r, channel.clone())).or_default() += 1
        }
        let message = own.map(|id| msg.public(app, &id));
        Ok(message)
    }
}

/// How many bytes of joined days stay in memory for the next look at a report.
const SEEN: usize = 16 << 20;

/// Days as they were read. No file of counts ever changes, so the same names hold the same counts, and a page doesn't fetch 90 days again.
#[derive(Default)]
struct SeenDays(Mutex<(usize, SeenByDay)>);
type SeenByDay = HashMap<(String, u64), SeenDay>;

struct SeenDay {
    names: Vec<String>,
    size: usize,
    data: Day,
}

impl SeenDays {
    fn day(
        &self,
        app: &str,
        day: u64,
        names: &[String],
        read: impl FnOnce() -> io::Result<Day>,
    ) -> io::Result<Day> {
        let key = (app.to_string(), day);
        let lock = || self.0.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(it) = lock().1.get(&key)
            && it.names == names
        {
            return Ok(it.data.clone());
        }
        let data = read()?;
        let size = disk::encode(&data, &BTreeSet::new()).len()
            + names.iter().map(String::len).sum::<usize>();
        let mut seen = lock();
        if let Some(old) = seen.1.remove(&key) {
            seen.0 -= old.size;
        }
        if seen.0 + size > SEEN {
            *seen = Default::default();
        }
        if size <= SEEN {
            seen.0 += size;
            let names = names.to_vec();
            let data = data.clone();
            seen.1.insert(key, SeenDay { names, size, data });
        }
        Ok(data)
    }
}

pub(crate) struct Counts {
    id: u64,
    own: Own,
    live: Mutex<Live>,
    seen: SeenDays,
    writes: Mutex<Flush>,
    handler: Arc<Mutex<Option<Handler>>>,
    queue: Mutex<Option<SyncSender<Message>>>,
    queue_full: AtomicBool,
}

impl std::fmt::Debug for Counts {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Counts").finish_non_exhaustive()
    }
}

impl Counts {
    pub(crate) fn open(own: Own, handler: Option<Handler>) -> Result<Self, String> {
        let handler = Arc::new(Mutex::new(handler));
        let counts = Self {
            id: NEXT_COUNTS.fetch_add(1, Ordering::Relaxed),
            own,
            live: Mutex::new(Live::default()),
            seen: SeenDays::default(),
            writes: Mutex::new(Flush::default()),
            handler,
            queue: Mutex::new(None),
            queue_full: AtomicBool::new(false),
        };
        if counts
            .handler
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .is_some()
        {
            counts
                .start_worker()
                .map_err(|error| format!("counts worker: {error}"))?;
        }
        Ok(counts)
    }

    pub(crate) fn id(&self) -> u64 {
        self.id
    }

    fn start_worker(&self) -> io::Result<()> {
        let mut queue = self.queue.lock().unwrap_or_else(|error| error.into_inner());
        if queue.is_some() {
            return Ok(());
        }
        let (sender, receiver) = mpsc::sync_channel::<Message>(HAND_QUEUE);
        let handler = self.handler.clone();
        std::thread::Builder::new()
            .name("counts-hand".into())
            .spawn(move || {
                while let Ok(message) = receiver.recv() {
                    let handler = handler
                        .lock()
                        .unwrap_or_else(|error| error.into_inner())
                        .clone();
                    if let Some(handler) = handler {
                        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                            handler(&message)
                        }));
                    }
                }
            })?;
        *queue = Some(sender);
        Ok(())
    }

    pub(crate) fn take(
        &self,
        app: &str,
        body: &[u8],
        now: u64,
        known: impl FnOnce(u64, &BTreeSet<u64>) -> bool,
    ) -> Result<Option<Message>, u16> {
        let msg = Incoming::parse(app, body, now / DAY).ok_or(400u16)?;
        if !known(msg.release, &msg.undone) {
            return Err(404);
        }
        self.live
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take(app, msg)
    }

    pub(crate) fn hand(&self, message: Message) {
        let queue = self
            .queue
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let Some(sender) = queue.as_ref() else {
            return;
        };
        match sender.try_send(message) {
            Ok(()) => {}
            Err(TrySendError::Full(_)) => {
                if !self.queue_full.swap(true, Ordering::Relaxed) {
                    eprintln!(
                        "counts: the developer's function queue is full; some messages are counted but not handed on"
                    );
                }
            }
            Err(TrySendError::Disconnected(_)) => {}
        }
    }

    /// Writes the days in memory as parts and retries parts that a stopped write left pending.
    pub(crate) fn flush(&self) -> io::Result<()> {
        let mut state = self.writes.lock().unwrap_or_else(|e| e.into_inner());
        state.write(&self.own)?;
        let days = {
            let mut live = self.live.lock().unwrap_or_else(|e| e.into_inner());
            if live.days.is_empty() {
                return Ok(());
            }
            if state.node.is_empty() {
                state.node = crate::random()?[..16].to_string()
            }
            live.groups = 0;
            std::mem::take(&mut live.days)
        };
        let mut paths = vec![];
        for ((app, day), data) in days {
            state.seq += 1;
            let path = format!("{app}/{}/part-{}-{}", stamp(day), state.node, state.seq);
            paths.push((path, data));
        }
        state.pending.extend(paths);
        state.write(&self.own)
    }

    pub(crate) fn maintain(&self, now: u64) -> io::Result<()> {
        self.flush()?;
        disk::maintain(&self.own, oldest(now))
    }
}

impl Drop for Counts {
    fn drop(&mut self) {
        let _ = self.flush();
    }
}

pub(crate) fn oldest(now: u64) -> u64 {
    ((now / DAY) + 1).saturating_sub(DAYS)
}

impl Day {
    fn join(&mut self, other: &Self) {
        for (key, t) in &other.rows {
            if self.rows.len() < GROUPS || self.rows.contains_key(key) {
                self.rows.entry(key.clone()).or_default().join(t)
            }
        }
        for (to, from) in [
            (&mut self.people, &other.people),
            (&mut self.bad_people, &other.bad_people),
        ] {
            for (key, s) in from {
                if to.len() < GROUPS || to.contains_key(key) {
                    to.entry(key.clone()).or_default().join(s)
                }
            }
        }
        for (key, &n) in &other.undone {
            if self.undone.len() < GROUPS || self.undone.contains_key(key) {
                let total = self.undone.entry(key.clone()).or_default();
                *total = total.saturating_add(n)
            }
        }
    }
}

#[derive(Default)]
struct Flush {
    node: String,
    seq: u64,
    pending: Vec<(String, Day)>,
}

impl Flush {
    fn write(&mut self, store: &Own) -> io::Result<()> {
        while let Some((path, data)) = self.pending.last() {
            let bytes = disk::encode(data, &BTreeSet::new());
            if !store.create(path, &bytes)?
                && store.read(path, FILE_LIMIT)?.as_deref() != Some(bytes.as_slice())
            {
                return Err(ErrorKind::InvalidData.into());
            }
            self.pending.pop();
        }
        Ok(())
    }
}

/// Adds counts taking at `/ext/counts/<app>`.
pub fn counts(builder: Builder, setup: &Setup) -> Result<Builder, String> {
    counts_with_handler(builder, setup, None)
}

/// Like [`counts`], and hands each accepted message with an id of the app's own to `handler` after the answer.
pub fn counts_with<F>(handler: F) -> impl Fn(Builder, &Setup) -> Result<Builder, String>
where
    F: Fn(&Message) + Send + Sync + 'static,
{
    let handler: Handler = Arc::new(handler);
    move |builder, setup| counts_with_handler(builder, setup, Some(handler.clone()))
}

fn counts_with_handler(
    builder: Builder,
    setup: &Setup,
    handler: Option<Handler>,
) -> Result<Builder, String> {
    let counts = setup.counts_with(handler)?;
    let core = setup.core();
    let route = counts.clone();
    let flush = counts.clone();
    let maintain = counts.clone();
    let job = setup.job("the counts", &[Action::State]);
    let builder = builder
        .route("/ext/counts", move |request, caller| {
            take_route(&route, &core, request, caller)
        })
        .every(
            Duration::from_secs(FLUSH_EVERY),
            setup.job("the counts", &[Action::State]),
            move |_| {
                if let Err(why) = flush.flush() {
                    eprintln!("counts: saving failed ({})", why.kind());
                }
                Ok(())
            },
        )
        .every(Duration::from_secs(MAINTAIN_EVERY), job, move |caller| {
            let Some(now) = clock_now(caller) else {
                return Ok(());
            };
            if let Err(why) = maintain.maintain(now) {
                eprintln!("counts: joining failed ({})", why.kind());
            }
            Ok(())
        });
    Ok(builder)
}

/// The current time of the controlled clock, from any app the actor may read.
fn clock_now(caller: &Context<'_>) -> Option<u64> {
    let Ok(View::Apps(apps)) = caller.state(Query::Apps) else {
        return None;
    };
    let app = apps.first()?;
    match caller.state(Query::App(app)) {
        Ok(View::App { now, .. }) => Some(now),
        _ => None,
    }
}

fn response(status: u16, body: impl Into<Vec<u8>>) -> Response {
    Response::new(status, "text/plain; charset=utf-8", body)
}

fn take_route(
    counts: &Arc<Counts>,
    core: &Arc<Core>,
    request: drip_server_core::Request,
    caller: Option<&Context<'_>>,
) -> Result<Response, drip_server_core::Failed> {
    let path = request.path.as_slice();
    if path.len() != 3 {
        return Ok(response(404, "There is nothing here\n"));
    }
    let app = path[2].as_str();
    if !is_app(app) {
        return Ok(response(404, "There is nothing here\n"));
    }
    match request.method.as_str() {
        "POST" => {}
        "GET" | "HEAD" => return report_route(counts, core, app, caller),
        _ => return Ok(response(405, "Method not allowed\n")),
    }
    if request.body.len() > MESSAGE_LIMIT {
        return Ok(response(413, "It's too large\n"));
    }
    let reader = match core.context("the counts", &["*"], &["*"], &[Action::State]) {
        Ok(reader) => reader,
        Err(_) => return Ok(response(503, "Too many are here. Try again in a minute\n")),
    };
    let (state, now) = match reader.state(Query::App(app)) {
        Ok(View::App { state, now, .. }) => (state, now),
        Ok(_) => return Ok(response(500, "The server can't read its files\n")),
        Err(drip_server_core::Trouble::Missing(_)) => {
            return Ok(response(404, "There is nothing here\n"));
        }
        Err(_) => return Ok(response(500, "The server can't read its files\n")),
    };
    let result = counts.take(app, &request.body, now, |release, undone| {
        (release == 0 || state.slips.contains_key(&release))
            && undone.iter().all(|n| state.slips.contains_key(n))
    });
    match result {
        Ok(Some(message)) => {
            counts.hand(message);
            Ok(response(200, ""))
        }
        Ok(None) => Ok(response(200, "")),
        Err(status) => Ok(response(
            status,
            match status {
                400 => bad_request(),
                429 => "Too many counts. Try later\n",
                _ => "There is nothing here\n",
            },
        )),
    }
}

fn report_route(
    counts: &Arc<Counts>,
    core: &Arc<Core>,
    app: &str,
    caller: Option<&Context<'_>>,
) -> Result<Response, drip_server_core::Failed> {
    let Some(caller) = caller else {
        return Ok(response(401, "This needs a login with State for the app\n"));
    };
    if !caller.may_app(app, Action::State) {
        return Ok(response(403, "Permission denied\n"));
    }
    let reader = match core.context("the counts", &["*"], &["*"], &[Action::State]) {
        Ok(reader) => reader,
        Err(_) => return Ok(response(503, "Too many are here. Try again in a minute\n")),
    };
    let now = match reader.state(Query::App(app)) {
        Ok(View::App { now, .. }) => now,
        Ok(_) => return Ok(response(500, "The server can't read its files\n")),
        Err(drip_server_core::Trouble::Missing(_)) => {
            return Ok(response(404, "There is nothing here\n"));
        }
        Err(_) => return Ok(response(500, "The server can't read its files\n")),
    };
    let report = match counts.report(app, now, oldest(now)) {
        Ok(report) => report,
        Err(error) if error.kind() == ErrorKind::WouldBlock => {
            return Ok(response(
                503,
                "The counts are being saved. Try again soon\n",
            ));
        }
        Err(_) => return Ok(response(500, "The server can't read its files\n")),
    };
    let body = report.json(app, |channel| caller.may(app, channel, Action::State));
    Ok(Response::new(200, "application/json", body))
}

fn bad_request() -> &'static str {
    "This isn't a message this server reads\n"
}

impl Setup {
    pub(crate) fn counts_with(&self, handler: Option<Handler>) -> Result<Arc<Counts>, String> {
        let mut slot = self
            .counts
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if let Some(counts) = slot.as_ref().and_then(std::sync::Weak::upgrade) {
            if let Some(handler) = handler {
                *counts
                    .handler
                    .lock()
                    .unwrap_or_else(|error| error.into_inner()) = Some(handler);
                counts
                    .start_worker()
                    .map_err(|error| format!("counts worker: {error}"))?;
            }
            return Ok(counts);
        }
        let counts = Arc::new(Counts::open(self.own("counts")?, handler)?);
        *slot = Some(Arc::downgrade(&counts));
        Ok(counts)
    }
}
