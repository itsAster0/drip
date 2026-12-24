//! The files on the disk. `docs/saved.md` describes them and says why the steps are in this order.

use std::io::{self, ErrorKind};
use std::mem;

use super::Error;
use super::disk::Disk;
use super::format::{End, Reader, Records, VERSION, header, put_change};
use super::values::{Batch, Changes, Side, Values};
use drip_code::Place;

const KEPT: &str = "saved";
const NEW: &str = "saved.new";
/// What the names of the other files start with. Both are written before `saved`.
const OTHERS: [(Place, &str); 2] = [(Place::Cache, "cache-"), (Place::Device, "device-")];

/// Which file has the values of another place, and how much of it counts. With a size of 0 there is no such file.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
struct Link {
    number: u64,
    size: u64,
}

/// One for each of `OTHERS`. Every record of `saved` starts with them.
type Links = [Link; 2];

fn bytes_of(links: Links) -> Vec<u8> {
    let numbers = links.iter().flat_map(|link| [link.number, link.size]);
    numbers.flat_map(u64::to_le_bytes).collect()
}

fn links_in(r: &mut Reader) -> Option<Links> {
    let mut links = Links::default();
    for link in &mut links {
        (link.number, link.size) = (r.u64()?, r.u64()?);
    }
    Some(links)
}

/// A file that can be added to.
struct Open {
    end: End,
    /// It holds exactly what it should. If not, a new file takes its place at the next write.
    good: bool,
}

pub struct Files<D> {
    /// The folder of each place
    disks: [D; 3],
    /// Files are written in pieces of about this size. A file may also hold this much old data, and as much again as its
    /// values take, before it's written anew.
    piece: usize,
    /// What the files should hold. After a failed write they are behind, and `kept.good` is false.
    values: Values,
    kept: Open,
    others: [Open; 2],
    links: Links,
    /// The links in the last record of `saved`.
    written_links: Links,
    /// `saved` has records that a loss of power would lose.
    pub unsynced: bool,
    /// There may be files that nothing needs any more.
    litter: bool,
    /// Files of this place were removed, but its folder wasn't synced after that, so a loss of power could bring them back.
    removed: [bool; 3],
}

impl<D: Disk> Files<D> {
    /// Changes nothing on the disk. Also gives how many bytes at the end of the files couldn't be read.
    pub fn open(disks: [D; 3], piece: usize) -> Result<(Self, usize), Error> {
        let mut values = Values::default();
        let mut links = Links::default();
        let mut unread = 0;
        let mut kept = Open {
            end: End::EMPTY,
            good: false,
        };
        if let Some(bytes) = read(&disks[Place::Files as usize], KEPT)? {
            let mut records = Records::new(&bytes)?;
            let mut readable = records.good_header;
            let mut all = Vec::new();
            for body in &mut records {
                let mut r = Reader(body);
                let next = links_in(&mut r);
                let Some((next, changes)) = next.zip(r.changes()) else {
                    readable = false;
                    break;
                };
                links = next;
                all.extend(changes);
            }
            values.0[Place::Files as usize] = Side::after(all);
            kept.end = records.end;
            kept.good = readable && records.end.size == bytes.len();
            unread += bytes.len().saturating_sub(records.end.size);
        }

        let written_links = links;
        let mut others = [(); 2].map(|()| Open {
            end: End::EMPTY,
            good: true,
        });
        let all = OTHERS.into_iter().zip(&mut links).zip(&mut others);
        for (((place, front), link), file) in all.filter(|it| it.0.1.size > 0) {
            let name = format!("{front}{}", link.number);
            let Some(bytes) = read(&disks[place as usize], &name)? else {
                // The phone cleared it, or this came from a backup, which has only `saved`.
                link.size = 0;
                continue;
            };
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
            values.0[place as usize] = Side::after(all);
            file.end = records.end;
            file.good = readable && records.end.size == size && bytes.len() == size;
            unread += size.saturating_sub(records.end.size);
        }
        if !(kept.good && others.iter().all(|it| it.good)) {
            // A damaged file can miss that a key went to another one.
            let [kept, device, cache] = &mut values.0;
            kept.map.keys().for_each(|key| device.remove(key));
            let both = kept.map.keys().chain(device.map.keys());
            both.for_each(|key| cache.remove(key));
        }
        let files = Files {
            disks,
            piece,
            values,
            kept,
            others,
            links,
            written_links,
            unsynced: false,
            litter: true,
            removed: [false; 3],
        };
        Ok((files, unread))
    }

    pub fn values(&self) -> &Values {
        &self.values
    }

    fn disk(&mut self, place: Place) -> &mut D {
        &mut self.disks[place as usize]
    }

    /// Comes once, after `open`. What an app wrote before it crashed can be read, but may not be safe from a loss of power
    /// yet. Files that only an older `saved` needs may go once it is.
    pub fn settle(&mut self) -> io::Result<()> {
        let result = self.try_settle();
        self.kept.good &= result.is_ok();
        result
    }

    fn try_settle(&mut self) -> io::Result<()> {
        let disk = self.disk(Place::Files);
        if disk.names()?.iter().any(|name| name == KEPT) {
            disk.sync(KEPT)?;
            disk.sync_folder()?;
        }
        self.remove_litter()
    }

    /// `batch` is sealed. Writes all of it or, as far as `open` can see, nothing. After an error the changes are only in memory, and the next
    /// call writes them too, also when its own batch is empty.
    pub fn write(&mut self, batch: &Batch) -> io::Result<()> {
        let changes = self.split(&batch.changes);
        self.values.apply(&batch.changes);
        if batch.forget {
            // The app may have stopped between removing a file and syncing the folder, and nothing remembers that.
            self.removed = [true; 3];
        }
        let mut result = Ok(());
        for (at, (place, _)) in OTHERS.into_iter().enumerate() {
            let changes = &changes[place as usize];
            if result.is_ok() {
                result = self.write_other(batch, at, changes);
            } else {
                // It misses these changes from now on.
                self.others[at].good &= changes.is_empty() && !batch.forget;
            }
        }
        let kept = &changes[Place::Files as usize];
        let result = result.and_then(|()| self.write_kept(batch, kept));
        self.kept.good &= result.is_ok();
        result
    }

    /// Makes everything written so far safe from a loss of power.
    pub fn sync(&mut self) -> io::Result<()> {
        if mem::take(&mut self.unsynced) {
            let result = self.disk(Place::Files).sync(KEPT);
            // After a failed sync the system may have dropped the data, and a second one would say that all is well.
            self.kept.good &= result.is_ok();
            result?;
        }
        Ok(())
    }

    /// The changes as bytes, for the file of each place. One that the files have like this already is left out.
    fn split(&self, changes: &Changes) -> [Vec<u8>; 3] {
        let mut all = [(); 3].map(|()| Vec::new());
        for (key, change) in changes {
            if self.values.has(key, change.as_ref()) {
                continue;
            }
            let place = change.as_ref().map(|value| value.place);
            for (side, out) in Place::ALL.into_iter().zip(&mut all) {
                if let Some(value) = change
                    && place == Some(side)
                {
                    put_change(out, key, Some((&value.bytes, value.private)));
                } else if self.values.side(side).map.contains_key(key) {
                    put_change(out, key, None);
                }
            }
        }
        all
    }

    fn too_long(&self, file: &Open, changes: &[u8], place: Place) -> bool {
        file.end.size + changes.len() > 2 * self.values.side(place).size + self.piece
    }

    fn name(&self, at: usize) -> String {
        format!("{}{}", OTHERS[at].1, self.links[at].number)
    }

    /// The first step, for each of `OTHERS`. Until `saved` has the new link, none of this counts.
    fn write_other(&mut self, batch: &Batch, at: usize, changes: &[u8]) -> io::Result<()> {
        let place = OTHERS[at].0;
        // Stays false when a step fails.
        let good = mem::replace(&mut self.others[at].good, false);
        let clear = batch.clear_cache && place == Place::Cache;
        if clear {
            // First of all, and without writing anything, so that it also works on a full disk.
            self.litter = true;
            self.links[at].size = 0;
            self.remove_old(at)?;
        }
        let mut whole = batch.forget
            || clear
            || !good
            || (self.links[at].size == 0 && !changes.is_empty())
            || self.too_long(&self.others[at], changes, place);
        if !whole && !changes.is_empty() {
            whole = !self.add(at, changes)?;
        }
        if whole {
            self.litter = true;
            // Always a new number: an older `saved` may still need the file with the last one.
            self.links[at] = Link {
                number: self.links[at].number + 1,
                size: 0,
            };
            self.others[at].end = End::EMPTY;
            if !self.values.side(place).map.is_empty() {
                let name = self.name(at);
                let end = self.write_whole(place, &name, &[])?;
                self.disk(place).sync_folder()?;
                self.others[at].end = end;
                self.links[at].size = end.size as u64;
            }
        }
        self.others[at].good = true;
        Ok(())
    }

    /// Adds a record. Gives `false` when the file is gone, because the phone can clear its cache while the app runs.
    fn add(&mut self, at: usize, changes: &[u8]) -> io::Result<bool> {
        let mut record = Vec::new();
        let mut end = self.others[at].end;
        end.add_record(&mut record, changes);
        let name = self.name(at);
        let disk = self.disk(OTHERS[at].0);
        let added = disk.append(&name, &record).and_then(|()| disk.sync(&name));
        if let Err(error) = &added
            && error.kind() == ErrorKind::NotFound
        {
            return Ok(false);
        }
        added?;
        self.others[at].end = end;
        self.links[at].size = end.size as u64;
        Ok(true)
    }

    /// The second step. The batch counts from the moment its record or the new `saved` is there.
    fn write_kept(&mut self, batch: &Batch, changes: &[u8]) -> io::Result<()> {
        let links = bytes_of(self.links);
        let whole =
            batch.forget || !self.kept.good || self.too_long(&self.kept, changes, Place::Files);
        if whole {
            self.kept.end = self.write_whole(Place::Files, NEW, &links)?;
            let disk = self.disk(Place::Files);
            disk.rename(NEW, KEPT)?;
            disk.sync_folder()?;
            self.kept.good = true;
            self.unsynced = false;
        } else if !changes.is_empty() || self.links != self.written_links {
            let mut record = Vec::new();
            let mut end = self.kept.end;
            end.add_record(&mut record, &[&links, changes].concat());
            self.disk(Place::Files).append(KEPT, &record)?;
            self.kept.end = end;
            self.unsynced = true;
        }
        self.written_links = self.links;
        if self.litter {
            self.sync()?;
            self.remove_litter()?;
        }
        Ok(())
    }

    /// Writes a new file with everything in this place, and syncs it. `front` starts each record.
    fn write_whole(&mut self, place: Place, name: &str, front: &[u8]) -> io::Result<End> {
        let result = self.try_write_whole(place, name, front);
        if result.is_err() {
            // Half a file only takes up room. `remove_litter` finds it later if this fails too.
            self.removed[place as usize] = true;
            let _ = self.disk(place).remove(name);
        }
        result
    }

    fn try_write_whole(&mut self, place: Place, name: &str, front: &[u8]) -> io::Result<End> {
        let disk = &mut self.disks[place as usize];
        disk.create(name)?;
        let mut end = End::EMPTY;
        let mut out = header(VERSION).to_vec();
        let mut body = front.to_vec();
        let side = self.values.side(place);
        for (key, value) in &side.map {
            put_change(&mut body, key, Some((value, side.private.contains(key))));
            if body.len() >= self.piece {
                end.add_record(&mut out, &body);
                disk.append(name, &out)?;
                out.clear();
                body.truncate(front.len());
            }
        }
        end.add_record(&mut out, &body);
        disk.append(name, &out)?;
        disk.sync(name)?;
        Ok(end)
    }

    /// Removes every file of ours that `saved` doesn't need. Only once `saved` is safe on the disk, or else an older one
    /// could come back and miss its file.
    fn remove_litter(&mut self) -> io::Result<()> {
        self.remove_where(Place::Files, |name| name == NEW)?;
        for at in 0..OTHERS.len() {
            self.remove_old(at)?;
        }
        self.litter = false;
        Ok(())
    }

    /// Removes every file of this place but the one that counts now.
    fn remove_old(&mut self, at: usize) -> io::Result<()> {
        let current = (self.links[at].size > 0).then(|| self.name(at));
        let (place, front) = OTHERS[at];
        self.remove_where(place, |name| {
            name.starts_with(front) && Some(name) != current.as_deref()
        })
    }

    fn remove_where(&mut self, place: Place, goes: impl Fn(&str) -> bool) -> io::Result<()> {
        let disk = &mut self.disks[place as usize];
        let removed = &mut self.removed[place as usize];
        for name in disk.names()?.iter().filter(|name| goes(name)) {
            *removed = true;
            match disk.remove(name) {
                // The phone was faster.
                Err(error) if error.kind() == ErrorKind::NotFound => {}
                result => result?,
            }
        }
        if *removed {
            match disk.sync_folder() {
                // The phone took the whole folder.
                Err(error) if error.kind() == ErrorKind::NotFound => {}
                result => result?,
            }
            *removed = false;
        }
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
