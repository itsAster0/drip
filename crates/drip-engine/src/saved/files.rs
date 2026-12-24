//! The two files on the disk. `docs/saved.md` describes them and says why the steps are in this order.

use std::io::{self, ErrorKind};
use std::mem;

use super::Error;
use super::disk::Disk;
use super::format::{End, Reader, Records, VERSION, header, put_change};
use super::values::{Batch, Changes, Side, Values};

const KEPT: &str = "saved";
const NEW: &str = "saved.new";
const FETCHED: &str = "fetched-";

/// Which file has the fetched values, and how much of it counts. Every record of `saved` starts with this. With a size
/// of 0 there is no such file.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
struct Link {
    number: u64,
    size: u64,
}

impl Link {
    fn bytes(self) -> [u8; 16] {
        (u128::from(self.size) << 64 | u128::from(self.number)).to_le_bytes()
    }

    fn name(self) -> String {
        format!("{FETCHED}{}", self.number)
    }
}

/// A file that can be added to.
struct Open {
    end: End,
    /// It holds exactly what it should. If not, a new file takes its place at the next write.
    good: bool,
}

pub struct Files<D> {
    disk: D,
    /// Files are written in pieces of about this size. A file may also hold this much old data, and as much again as its
    /// values take, before it's written anew.
    piece: usize,
    /// What the files should hold. After a failed write they are behind, and `kept.good` is false.
    values: Values,
    kept: Open,
    fetched: Open,
    link: Link,
    /// The link in the last record of `saved`.
    written_link: Link,
    /// `saved` has records that a loss of power would lose.
    pub unsynced: bool,
    /// There may be files that nothing needs any more.
    litter: bool,
}

impl<D: Disk> Files<D> {
    /// Changes nothing on the disk. Also gives how many bytes at the end of the files couldn't be read.
    pub fn open(disk: D, piece: usize) -> Result<(Self, usize), Error> {
        let mut values = Values::default();
        let mut link = Link::default();
        let mut unread = 0;
        let mut kept = Open {
            end: End::EMPTY,
            good: false,
        };
        if let Some(bytes) = read(&disk, KEPT)? {
            let mut records = Records::new(&bytes)?;
            let mut readable = records.good_header;
            let mut all = Vec::new();
            for body in &mut records {
                let mut r = Reader(body);
                let next = r.u64().zip(r.u64());
                let Some(((number, size), changes)) = next.zip(r.changes()) else {
                    readable = false;
                    break;
                };
                link = Link { number, size };
                all.extend(changes);
            }
            values.kept = Side::after(all);
            kept.end = records.end;
            kept.good = readable && records.end.size == bytes.len();
            unread += bytes.len().saturating_sub(records.end.size);
        }

        let written_link = link;
        let mut fetched = Open {
            end: End::EMPTY,
            good: true,
        };
        if link.size > 0 {
            if let Some(bytes) = read(&disk, &link.name())? {
                let size = usize::try_from(link.size).unwrap_or(usize::MAX);
                let mut records = Records::new(&bytes[..size.min(bytes.len())])?;
                let mut readable = records.good_header;
                let mut all = Vec::new();
                for body in &mut records {
                    let Some(changes) = Reader(body).changes() else {
                        readable = false;
                        break;
                    };
                    all.extend(changes);
                }
                values.fetched = Side::after(all);
                fetched.end = records.end;
                fetched.good = readable && records.end.size == size && bytes.len() == size;
                unread += size.saturating_sub(records.end.size);
            } else {
                // The phone cleared it.
                link.size = 0;
            }
        }
        if !(kept.good && fetched.good) {
            // A damaged file can miss that a key went to the other one.
            for key in values.kept.map.keys() {
                values.fetched.remove(key);
            }
        }
        let files = Files {
            disk,
            piece,
            values,
            kept,
            fetched,
            link,
            written_link,
            unsynced: false,
            litter: true,
        };
        Ok((files, unread))
    }

    pub fn values(&self) -> &Values {
        &self.values
    }

    /// Comes once, after `open`. What an app wrote before it crashed can be read, but may not be safe from a loss of power
    /// yet. Files that only an older `saved` needs may go once it is.
    pub fn settle(&mut self) -> io::Result<()> {
        let result = self.try_settle();
        self.kept.good &= result.is_ok();
        result
    }

    fn try_settle(&mut self) -> io::Result<()> {
        if self.disk.names()?.iter().any(|name| name == KEPT) {
            self.disk.sync(KEPT)?;
            self.disk.sync_folder()?;
        }
        self.remove_litter()
    }

    /// `batch` is sealed. Writes all of it or, as far as `open` can see, nothing. After an error the changes are only in memory, and the next
    /// call writes them too, also when its own batch is empty.
    pub fn write(&mut self, batch: &Batch) -> io::Result<()> {
        let (kept, fetched) = self.split(&batch.changes);
        self.values.apply(&batch.changes);
        let result = self.write_fetched(batch, &fetched);
        let result = result.and_then(|()| self.write_kept(batch, &kept));
        self.kept.good &= result.is_ok();
        result
    }

    /// Makes everything written so far safe from a loss of power.
    pub fn sync(&mut self) -> io::Result<()> {
        if mem::take(&mut self.unsynced) {
            let result = self.disk.sync(KEPT);
            // After a failed sync the system may have dropped the data, and a second one would say that all is well.
            self.kept.good &= result.is_ok();
            result?;
        }
        Ok(())
    }

    /// The changes as bytes, for each of the two files. One that the files have like this already is left out.
    fn split(&self, changes: &Changes) -> (Vec<u8>, Vec<u8>) {
        let (mut kept, mut fetched) = (Vec::new(), Vec::new());
        for (key, change) in changes {
            if self.values.has(key, change.as_ref()) {
                continue;
            }
            let to_fetched = change.as_ref().map(|value| value.fetched);
            if to_fetched != Some(false) && self.values.kept.map.contains_key(key) {
                put_change(&mut kept, key, None);
            }
            if to_fetched != Some(true) && self.values.fetched.map.contains_key(key) {
                put_change(&mut fetched, key, None);
            }
            if let Some(value) = change {
                let out = if value.fetched {
                    &mut fetched
                } else {
                    &mut kept
                };
                put_change(out, key, Some((&value.bytes, value.private)));
            }
        }
        (kept, fetched)
    }

    fn too_long(&self, file: &Open, changes: &[u8], values: &Side) -> bool {
        file.end.size + changes.len() > 2 * values.size + self.piece
    }

    /// The first step. Until `saved` has the new link, none of this counts.
    fn write_fetched(&mut self, batch: &Batch, changes: &[u8]) -> io::Result<()> {
        // Stays false when a step fails.
        let good = mem::replace(&mut self.fetched.good, false);
        if batch.clear_fetched {
            // First of all, and without writing anything, so that it also works on a full disk.
            self.litter = true;
            self.link.size = 0;
            self.remove_litter()?;
        }
        let whole = batch.forget
            || batch.clear_fetched
            || !good
            || (self.link.size == 0 && !changes.is_empty())
            || self.too_long(&self.fetched, changes, &self.values.fetched);
        if whole {
            self.litter = true;
            // Always a new number: an older `saved` may still need the file with the last one.
            self.link = Link {
                number: self.link.number + 1,
                size: 0,
            };
            self.fetched.end = End::EMPTY;
            if !self.values.fetched.map.is_empty() {
                let name = self.link.name();
                self.fetched.end = self.write_whole(&name, &[], |values| &values.fetched)?;
                self.disk.sync_folder()?;
                self.link.size = self.fetched.end.size as u64;
            }
        } else if !changes.is_empty() {
            let mut record = Vec::new();
            let mut end = self.fetched.end;
            end.add_record(&mut record, changes);
            let name = self.link.name();
            self.disk.append(&name, &record)?;
            self.disk.sync(&name)?;
            self.fetched.end = end;
            self.link.size = end.size as u64;
        }
        self.fetched.good = true;
        Ok(())
    }

    /// The second step. The batch counts from the moment its record or the new `saved` is there.
    fn write_kept(&mut self, batch: &Batch, changes: &[u8]) -> io::Result<()> {
        let link = self.link.bytes();
        let whole = batch.forget
            || !self.kept.good
            || self.too_long(&self.kept, changes, &self.values.kept);
        if whole {
            self.kept.end = self.write_whole(NEW, &link, |values| &values.kept)?;
            self.disk.rename(NEW, KEPT)?;
            self.disk.sync_folder()?;
            self.kept.good = true;
            self.unsynced = false;
        } else if !changes.is_empty() || self.link != self.written_link {
            let mut record = Vec::new();
            let mut end = self.kept.end;
            end.add_record(&mut record, &[&link, changes].concat());
            self.disk.append(KEPT, &record)?;
            self.kept.end = end;
            self.unsynced = true;
        }
        self.written_link = self.link;
        if self.litter {
            self.sync()?;
            self.remove_litter()?;
        }
        Ok(())
    }

    /// Writes a new file with everything that `side` picks, and syncs it. `front` starts each record.
    fn write_whole(
        &mut self,
        name: &str,
        front: &[u8],
        side: fn(&Values) -> &Side,
    ) -> io::Result<End> {
        let result = self.try_write_whole(name, front, side);
        if result.is_err() {
            // Half a file only takes up room. `remove_litter` finds it later if this fails too.
            let _ = self.disk.remove(name);
        }
        result
    }

    fn try_write_whole(
        &mut self,
        name: &str,
        front: &[u8],
        side: fn(&Values) -> &Side,
    ) -> io::Result<End> {
        self.disk.create(name)?;
        let mut end = End::EMPTY;
        let mut out = header(VERSION).to_vec();
        let mut body = front.to_vec();
        let side = side(&self.values);
        for (key, value) in &side.map {
            put_change(&mut body, key, Some((value, side.private.contains(key))));
            if body.len() >= self.piece {
                end.add_record(&mut out, &body);
                self.disk.append(name, &out)?;
                out.clear();
                body.truncate(front.len());
            }
        }
        end.add_record(&mut out, &body);
        self.disk.append(name, &out)?;
        self.disk.sync(name)?;
        Ok(end)
    }

    /// Removes every file of ours that `saved` doesn't need. Only once `saved` is safe on the disk, or else an older one
    /// could come back and miss its file.
    fn remove_litter(&mut self) -> io::Result<()> {
        let mut any = false;
        for name in self.disk.names()? {
            let current = self.link.size > 0 && name == self.link.name();
            if name == NEW || (name.starts_with(FETCHED) && !current) {
                self.disk.remove(&name)?;
                any = true;
            }
        }
        if any {
            self.disk.sync_folder()?;
        }
        self.litter = false;
        Ok(())
    }
}

fn read(disk: &impl Disk, name: &str) -> Result<Option<Vec<u8>>, Error> {
    match disk.read(name) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error.into()),
    }
}
