//! What saved values were before each of the last releases first changed them, so that a repair can put one back. `docs/saved.md` says what is in
//! the file, and why the steps are in this order.

use std::collections::{BTreeMap, BTreeSet};
use std::io::{self, ErrorKind};
use std::ops::Bound;

use super::disk::Disk;
use super::format::{End, Reader, Records, VERSION, header, put_change, size_of};
use super::values::{Batch, Bytes, Changes, Value, Values};
use crate::live::name_in_list;
use drip_code::Place;

#[cfg(test)]
mod tests;

const NAME: &str = "before";
const NEW: &str = "before.new";
/// The values from before so many releases are kept.
const RELEASES: usize = 3;
/// The most bytes that all of them may take.
const MOST: usize = 4 << 20;
/// Stands where the place of the values would be, in a part that is only a gap.
const GAP: u8 = 3;

/// The release that runs now, and what it puts back.
#[derive(Clone, Default, Debug)]
pub struct Since {
    pub release: u64,
    /// Its first screen isn't there yet, so everything is held.
    pub is_new: bool,
    /// The names of its saved values, as its list has them. No others are kept.
    pub names: BTreeSet<String>,
    /// What gets the value from before a bad release: its name, and the first and the last release that saved it wrongly.
    pub restore: BTreeMap<String, (u64, u64)>,
}

/// What one release changed first.
#[derive(Debug, PartialEq)]
struct Part {
    release: u64,
    /// Changes up to this release are missing, because something was forgotten, or it was too much. Only the first part can be one, and it's empty.
    is_gap: bool,
    /// The value from before, or `None` for one that wasn't there.
    old: BTreeMap<Bytes, Option<Value>>,
}

impl Part {
    fn new(release: u64) -> Self {
        Part {
            release,
            is_gap: false,
            old: BTreeMap::new(),
        }
    }

    fn size(&self) -> usize {
        let old = self.old.iter();
        old.map(|(key, old)| size_of(key, old.as_ref().map_or(&[], |it| &it.bytes)))
            .sum()
    }

    fn gap(release: u64) -> Self {
        Part {
            is_gap: true,
            ..Part::new(release)
        }
    }
}

/// Leaves a gap where the oldest part was.
fn drop_oldest(parts: &mut Vec<Part>) {
    let gap = parts.iter().position(|it| !it.is_gap).unwrap_or(0);
    // After a way back a later part can have a smaller number.
    let release = parts.drain(..=gap).map(|it| it.release).max();
    parts.insert(0, Part::gap(release.unwrap_or(0)));
}

/// All parts up to the first damaged byte, the oldest first. After a loss of power only the last record can be damaged, and what it was for was
/// never written. `None` for a file that this version of the engine didn't write.
fn parts_in(bytes: &[u8]) -> Option<(Vec<Part>, End)> {
    let mut records = Records::new(bytes).ok().filter(|it| it.good_header)?;
    let mut parts: Vec<Part> = vec![];
    for body in &mut records {
        let mut r = Reader(body);
        let release = r.u64()?;
        let place = r.u8()?;
        if parts.last().is_none_or(|it| it.release != release) {
            parts.push(Part::new(release));
        }
        let part = parts.last_mut()?;
        if place == GAP {
            part.is_gap = true;
            continue;
        }
        let place = *Place::ALL.get(usize::from(place))?;
        for (key, value) in r.changes()? {
            let value = value.map(|(bytes, private)| Value {
                bytes: bytes.into(),
                place,
                private,
            });
            part.old.insert(key.into(), value);
        }
    }
    Some((parts, records.end))
}

/// A record with old values that were in the same place.
fn body_of(release: u64, place: u8) -> Vec<u8> {
    let mut body = release.to_le_bytes().to_vec();
    body.push(place);
    body
}

fn records_of<'a>(
    release: u64,
    old: impl Iterator<Item = (&'a Bytes, Option<&'a Value>)>,
) -> Vec<Vec<u8>> {
    let mut all = Place::ALL.map(|place| body_of(release, place as u8));
    let empty = all[0].len();
    for (key, value) in old {
        // Where one that wasn't there would have been doesn't matter.
        let place = value.map_or(Place::Files, |it| it.place);
        let value = value.map(|it| (&*it.bytes, it.private));
        put_change(&mut all[place as usize], key, value);
    }
    all.into_iter().filter(|it| it.len() > empty).collect()
}

/// What `since` puts back: the oldest value of each entry since the first bad release that changed the saved value. Private ones are sealed.
/// Nothing for a value that this release has changed already, because then it was put back in an earlier start.
fn put_back(bytes: &[u8], since: &Since) -> Changes {
    let mut out = Changes::new();
    let Some((parts, _)) = parts_in(bytes) else {
        return out;
    };
    let gap = parts.first().filter(|it| it.is_gap).map(|it| it.release);
    // By the start of the keys of each saved value: the first part that counts.
    let mut first: BTreeMap<&[u8], usize> = BTreeMap::new();
    let mut done: BTreeSet<&[u8]> = BTreeSet::new();
    for (at, part) in parts.iter().enumerate() {
        for key in part.old.keys() {
            let Some((name, end)) = name_in_list(key) else {
                continue;
            };
            let Some(&(from, to)) = since.restore.get(&name) else {
                continue;
            };
            if gap.is_some_and(|it| it >= from) {
                // What is left may be from the middle of the bad releases.
                continue;
            }
            if part.release == since.release {
                done.insert(&key[..end]);
            } else if (from..=to).contains(&part.release) {
                first.entry(&key[..end]).or_insert(at);
            }
        }
    }
    for (start, at) in first {
        if done.contains(start) {
            continue;
        }
        for part in &parts[at..] {
            let from = (Bound::Included(start), Bound::Unbounded);
            for (key, old) in part.old.range::<[u8], _>(from) {
                if !key.starts_with(start) {
                    break;
                }
                out.entry(key.clone()).or_insert_with(|| old.clone());
            }
        }
    }
    out
}

pub(super) fn read_back(disk: &impl Disk, since: &Since) -> Changes {
    if since.restore.is_empty() {
        return Changes::new();
    }
    let bytes = disk.read(NAME).unwrap_or_default();
    put_back(&bytes, since)
}

/// The file, which belongs to the thread that writes.
pub(super) struct Before<D> {
    disk: D,
    release: u64,
    names: BTreeSet<String>,
    /// Nobody has looked into it since the app began.
    is_closed: bool,
    /// The last write went well, so more can come after it.
    is_good: bool,
    /// The first changes of this release aren't all here, so no more are kept.
    has_stopped: bool,
    end: End,
    /// The highest release in it, and whether this one is the last.
    highest: u64,
    is_last: bool,
    /// The keys of this release, and of those before it.
    seen: BTreeSet<Bytes>,
    older: BTreeSet<Bytes>,
}

impl<D: Disk> Before<D> {
    pub fn new(disk: D, since: Since) -> Self {
        Before {
            disk,
            release: since.release,
            names: since.names,
            is_closed: true,
            is_good: false,
            has_stopped: false,
            end: End::EMPTY,
            highest: 0,
            is_last: false,
            seen: BTreeSet::new(),
            older: BTreeSet::new(),
        }
    }

    /// Keeps what `batch` changes first in this release. `now` is what the files hold. It has to be done before the batch is written.
    pub fn keep(&mut self, now: &Values, batch: &Batch) -> io::Result<()> {
        if self.is_closed {
            self.open()?;
        }
        if batch.forget {
            // Nothing that was forgotten may stay, and the file doesn't say what that was.
            return self.stop();
        }
        if self.has_stopped {
            return Ok(());
        }
        let mut new: Vec<(&Bytes, Option<Value>)> = vec![];
        let mut gone = BTreeSet::new();
        let mut size = 0;
        for (key, change) in &batch.changes {
            if self.seen.contains(key) || now.has(key, change.as_ref()) {
                continue;
            }
            let is_ours = name_in_list(key).is_some_and(|it| self.names.contains(&it.0));
            if !is_ours {
                if change.is_none() && self.older.contains(key) {
                    gone.insert(key.clone());
                }
                continue;
            }
            let old = now.find(key).map(|(bytes, place)| Value {
                bytes: bytes.clone(),
                place,
                private: now.is_private(key),
            });
            // The phone may clear the cache, so nobody counts on what is there.
            let place = old.as_ref().or(change.as_ref()).map(|it| it.place);
            if place == Some(Place::Cache) {
                continue;
            }
            size += size_of(key, old.as_ref().map_or(&[], |it| &it.bytes));
            new.push((key, old));
        }
        if !gone.is_empty() {
            self.remove(&gone)?;
        }
        if new.is_empty() {
            return Ok(());
        }
        if self.end.size + size > MOST {
            self.write_whole(|parts| {
                while parts.iter().any(|it| !it.is_gap)
                    && parts.iter().map(Part::size).sum::<usize>() + size > MOST
                {
                    drop_oldest(parts);
                }
            })?;
            if self.end.size + size > MOST {
                self.stop()?;
            }
            if self.has_stopped {
                return Ok(());
            }
        }
        if !self.is_good || !self.is_last {
            let (release, is_last) = (self.release, self.is_last);
            self.write_whole(|parts| {
                if !is_last {
                    while parts.iter().filter(|it| !it.is_gap).count() >= RELEASES {
                        drop_oldest(parts);
                    }
                    parts.push(Part::new(release));
                }
                let last = parts.last_mut().expect("this release is the last");
                let new = new.iter().map(|(key, old)| ((*key).clone(), old.clone()));
                last.old.extend(new);
            })?;
            return Ok(());
        }
        let old = new.iter().map(|(key, old)| (*key, old.as_ref()));
        let mut out = vec![];
        let mut end = self.end;
        for body in records_of(self.release, old) {
            end.add_record(&mut out, &body);
        }
        self.is_good = false;
        self.disk.append(NAME, &out)?;
        self.disk.sync(NAME)?;
        self.is_good = true;
        self.end = end;
        self.seen.extend(new.into_iter().map(|it| it.0.clone()));
        Ok(())
    }

    /// Forgets the old values of these keys.
    pub fn remove(&mut self, keys: &BTreeSet<Bytes>) -> io::Result<()> {
        if self.is_closed {
            self.open()?;
        }
        if !keys
            .iter()
            .any(|it| self.seen.contains(it) || self.older.contains(it))
        {
            return Ok(());
        }
        self.write_whole(|parts| {
            for part in parts {
                part.old.retain(|key, _| !keys.contains(key));
            }
        })
    }

    fn open(&mut self) -> io::Result<()> {
        let bytes = match self.disk.read(NAME) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == ErrorKind::NotFound => {
                self.is_closed = false;
                return Ok(());
            }
            Err(error) => return Err(error),
        };
        match parts_in(&bytes) {
            Some((parts, end)) => {
                self.is_good = end.size == bytes.len();
                self.learn(&parts, end);
            }
            None => self.stop()?,
        }
        self.is_closed = false;
        Ok(())
    }

    fn learn(&mut self, parts: &[Part], end: End) {
        let last = parts.last().filter(|it| it.release == self.release);
        self.is_last = last.is_some();
        self.has_stopped = last.is_some_and(|it| it.is_gap);
        self.seen = last
            .map(|it| it.old.keys().cloned().collect())
            .unwrap_or_default();
        let older = &parts[..parts.len() - usize::from(self.is_last)];
        self.older = older.iter().flat_map(|it| it.old.keys().cloned()).collect();
        self.highest = parts.iter().map(|it| it.release).max().unwrap_or(0);
        self.end = end;
    }

    /// From here on nothing of this release is kept, and nothing older either: a value would come back without what changed now.
    fn stop(&mut self) -> io::Result<()> {
        if self.has_stopped && self.is_good {
            return Ok(());
        }
        self.write(&[Part::gap(self.release.max(self.highest))])
    }

    /// Reads the file, changes it, and puts a new one in its place.
    fn write_whole(&mut self, change: impl FnOnce(&mut Vec<Part>)) -> io::Result<()> {
        let bytes = match self.disk.read(NAME) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == ErrorKind::NotFound => vec![],
            Err(error) => return Err(error),
        };
        let mut parts = match parts_in(&bytes) {
            Some((parts, _)) => parts,
            None if bytes.is_empty() => vec![],
            None => return self.stop(),
        };
        change(&mut parts);
        parts.retain(|it| it.is_gap || !it.old.is_empty());
        self.write(&parts)
    }

    fn write(&mut self, parts: &[Part]) -> io::Result<()> {
        let mut out = header(VERSION).to_vec();
        let mut end = End::EMPTY;
        for part in parts {
            if part.is_gap {
                end.add_record(&mut out, &body_of(part.release, GAP));
            }
            let old = part.old.iter().map(|(key, old)| (key, old.as_ref()));
            for body in records_of(part.release, old) {
                end.add_record(&mut out, &body);
            }
        }
        self.is_good = false;
        self.disk.create(NEW)?;
        self.disk.append(NEW, &out)?;
        self.disk.sync(NEW)?;
        self.disk.rename(NEW, NAME)?;
        self.disk.sync_folder()?;
        self.learn(parts, end);
        self.is_good = true;
        Ok(())
    }
}
