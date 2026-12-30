//! Only aggregates cross the store boundary. The release log is never changed here.
mod disk;
pub(crate) mod report;
#[cfg(test)]
use report::Report;
mod sketch;
#[cfg(test)]
mod tests;

use crate::{Keeper, LocalZone, is_app, is_channel, parse_moment};
use drip_engine::release::sha256;
use drip_release::when;
use sketch::Sketch;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::sync::Mutex;

pub(crate) const FILE_LIMIT: usize = 8 << 20;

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

fn stamp(day: u64) -> String {
    when(day.saturating_mul(DAY))[..10].into()
}
fn date(text: &str) -> Option<u64> {
    if text.len() != 10 || !text.is_ascii() {
        return None;
    }
    let day = parse_moment(&format!("{text} 00:00 UTC"), &LocalZone::utc()).ok()? / DAY;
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
struct Totals {
    n: [u64; 17],
    bugs: BTreeMap<String, u64>,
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
#[derive(Default, Clone)]
struct Day {
    rows: BTreeMap<Group, Totals>,
    people: BTreeMap<u64, Sketch>,
    /// Those that had a bad start, or undid the release.
    bad_people: BTreeMap<u64, Sketch>,
    undone: BTreeMap<u64, u64>,
}

struct Message {
    day: u64,
    msg: u64,
    group: Group,
    id: Option<u64>,
    totals: Totals,
    undone: BTreeSet<u64>,
}

impl Message {
    fn parse(app: &str, body: &[u8], today: u64) -> Option<Self> {
        if body.len() > 4096 || !body.is_ascii() || !is_app(app) {
            return None;
        }
        let text = str::from_utf8(body)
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
        let id = if let Some(id) = fields.remove("id") {
            if !hex(id, 32) {
                return None;
            }
            n[match fields.remove("id_source")? {
                "keystore" => KEYSTORE,
                "random" => RANDOM,
                _ => return None,
            }] = 1;
            Some(hash(id))
        } else {
            None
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
            group: (
                release,
                build.unwrap_or("").into(),
                channel.unwrap_or("").into(),
            ),
            id,
            totals,
            undone,
        })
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
    fn take(&mut self, app: &str, msg: Message) -> Result<(), u16> {
        let token = hash(&format!("{app}:{}", msg.msg));
        if self.recent.contains(&token) {
            return Ok(());
        }
        let key = (app.to_string(), msg.day);
        let day = self.days.get(&key);
        let fresh = day.is_none_or(|d| !d.rows.contains_key(&msg.group));
        if fresh && (self.groups >= MAX_LIVE || day.is_some_and(|d| d.rows.len() >= GROUPS)) {
            return Err(429);
        }
        if day.is_some_and(|d| {
            d.undone.len()
                + msg
                    .undone
                    .iter()
                    .filter(|n| !d.undone.contains_key(n))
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
        let day = self.days.entry(key).or_default();
        if let Some(id) = msg.id
            && msg.totals.n[STARTS] != 0
        {
            day.people.entry(msg.group.0).or_default().insert(id)
        }
        if let Some(id) = msg.id {
            let bad =
                (msg.totals.n[BAD] != 0 || msg.totals.n[LATE_CRASH] != 0).then_some(msg.group.0);
            for release in bad.into_iter().chain(msg.undone.iter().copied()) {
                day.bad_people.entry(release).or_default().insert(id)
            }
        }
        day.rows.entry(msg.group).or_default().join(&msg.totals);
        for release in msg.undone {
            *day.undone.entry(release).or_default() += 1
        }
        Ok(())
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
        read: impl FnOnce() -> std::io::Result<Day>,
    ) -> std::io::Result<Day> {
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

#[derive(Default)]
pub(crate) struct Counts {
    live: Mutex<Live>,
    seen: SeenDays,
    writes: Mutex<Flush>,
}

impl Counts {
    pub fn take(&self, keeper: &Keeper, app: &str, body: &[u8]) -> Result<(), u16> {
        let msg = Message::parse(app, body, (keeper.now)() / DAY).ok_or(400u16)?;
        if !keeper.knows(app, msg.group.0, &msg.undone) {
            return Err(404);
        }
        self.live
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take(app, msg)
    }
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
            for (&r, s) in from {
                if to.len() < GROUPS || to.contains_key(&r) {
                    to.entry(r).or_default().join(s)
                }
            }
        }
        for (&r, &n) in &other.undone {
            if self.undone.len() < GROUPS || self.undone.contains_key(&r) {
                let total = self.undone.entry(r).or_default();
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
    fn write(&mut self, store: &dyn crate::Store) -> std::io::Result<()> {
        while let Some((path, data)) = self.pending.last() {
            let bytes = disk::encode(data, &BTreeSet::new());
            if !store.create(path, &bytes)? && store.read(path)?.as_ref() != Some(&bytes) {
                return Err(std::io::ErrorKind::InvalidData.into());
            }
            self.pending.pop();
        }
        Ok(())
    }
}

impl Counts {
    pub fn flush(&self, keeper: &Keeper) -> std::io::Result<()> {
        let mut state = self.writes.lock().unwrap_or_else(|e| e.into_inner());
        state.write(&*keeper.store)?;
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
        for ((app, day), data) in days {
            state.seq += 1;
            let path = format!(
                "counts/{app}/{}/part-{}-{}",
                stamp(day),
                state.node,
                state.seq
            );
            state.pending.push((path, data))
        }
        state.write(&*keeper.store)
    }
}

impl crate::Server {
    pub(crate) fn oldest(&self) -> u64 {
        ((self.keeper.now)() / DAY + 1).saturating_sub(self.settings.counts_days as u64)
    }

    pub(crate) fn keep_counts(&self, maintenance: bool) {
        if let Err(e) = self.counts.flush(&self.keeper) {
            self.say(&format!("Saving counts failed ({})", e.kind()))
        }
        if maintenance && let Err(e) = disk::maintain(&*self.keeper.store, self.oldest()) {
            self.say(&format!("Joining counts failed ({})", e.kind()))
        }
    }
}
