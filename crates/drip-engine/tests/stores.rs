//! A store behind `saved` as a plugin would write it, with nothing but the public interface: it keeps every promise that the engine's
//! files keep, and an app runs on it.

#[path = "../examples/saved/items.rs"]
mod items;

use drip_code::border::{APP, Interpreter, Value};
use drip_engine::live::{Live, Out, Outside};
use drip_engine::saved::{
    Batch, Bytes, Disk, Error, Folder, Place, Saved, Store, ToyVault, Values, promises,
};
use drip_vm::{Limits, Vm};
use std::io::{self, ErrorKind};

/// Writes a whole new file for each place that changed, which is enough for a few hundred values. `whole` has those of `Files`, and names the
/// file of each other place by its number. Nothing counts before `whole` has its new content, so an event is there as a whole or not at all.
struct Whole<D> {
    disks: [D; 3],
    values: Values,
    /// Of `whole-7`, for `Device` and `Cache`. One that couldn't be written is never used again.
    numbers: [u64; 2],
    /// These places have changes that aren't on the disk, also after a write that failed.
    behind: [bool; 3],
    unread: usize,
}

const KEPT: &str = "whole";
const NEW: &str = "whole.new";
const OTHERS: [Place; 2] = [Place::Device, Place::Cache];

fn sum(bytes: &[u8]) -> u64 {
    let start = 0xcbf2_9ce4_8422_2325;
    let step = |sum: u64, byte: &u8| (sum ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3);
    bytes.iter().fold(start, step)
}

/// The numbers of the other files, and then each value.
fn bytes_of(numbers: [u64; 2], values: &Values, place: Place) -> Vec<u8> {
    let mut out = numbers.map(u64::to_le_bytes).concat();
    for (key, value) in values.in_place(place) {
        out.extend((key.len() as u32).to_le_bytes());
        out.extend((value.bytes.len() as u32).to_le_bytes());
        out.push(value.private.into());
        out.extend(&key[..]);
        out.extend(&value.bytes[..]);
    }
    let sum = sum(&out);
    out.extend(sum.to_le_bytes());
    out
}

/// Nothing when a single byte is another one.
fn read(bytes: &[u8], place: Place) -> Option<([u64; 2], Batch)> {
    let (bytes, checked) = bytes.split_last_chunk()?;
    if sum(bytes) != u64::from_le_bytes(*checked) {
        return None;
    }
    let (device, rest) = bytes.split_first_chunk()?;
    let (cache, mut rest) = rest.split_first_chunk()?;
    let mut batch = Batch::default();
    while !rest.is_empty() {
        let (key, after) = rest.split_first_chunk()?;
        let (value, after) = after.split_first_chunk()?;
        let (&[private], after) = after.split_first_chunk()?;
        let (key, after) = after.split_at_checked(u32::from_le_bytes(*key) as usize)?;
        let (value, after) = after.split_at_checked(u32::from_le_bytes(*value) as usize)?;
        let value = drip_engine::saved::Value {
            bytes: value.into(),
            place,
            private: private != 0,
        };
        batch.changes.insert(Bytes::from(key), Some(value));
        rest = after;
    }
    Some(([device, cache].map(|it| u64::from_le_bytes(*it)), batch))
}

impl<D: Disk> Whole<D> {
    fn open(disks: [D; 3]) -> Result<Self, Error> {
        let mut store = Whole {
            disks,
            values: Values::default(),
            numbers: [0; 2],
            behind: [false; 3],
            unread: 0,
        };
        if let Some(numbers) = store.take(Place::Files, KEPT)? {
            store.numbers = numbers;
            for (place, number) in OTHERS.into_iter().zip(numbers) {
                // One that is gone could come back after a loss of power, so the next write takes another number.
                let there = store.take(place, &format!("whole-{number}"))?;
                store.behind[place as usize] |= there.is_none();
            }
        }
        Ok(store)
    }

    /// Reads a file and takes its values. One that isn't there has none: the phone may have cleared it, or this is a backup.
    fn take(&mut self, place: Place, name: &str) -> Result<Option<[u64; 2]>, Error> {
        let bytes = match self.disks[place as usize].read(name) {
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
            bytes => bytes?,
        };
        let Some((numbers, batch)) = read(&bytes, place) else {
            self.unread += bytes.len();
            self.behind[place as usize] = true;
            return Ok(None);
        };
        self.values.apply(&batch.changes);
        Ok(Some(numbers))
    }

    fn write_file(&mut self, place: Place, name: &str) -> io::Result<()> {
        let bytes = bytes_of(self.numbers, &self.values, place);
        let disk = &mut self.disks[place as usize];
        disk.create(name)?;
        disk.append(name, &bytes)?;
        disk.sync(name)
    }

    /// Removes every file of a place but the one that counts.
    fn remove_old(&mut self, place: Place, current: Option<&str>) -> io::Result<()> {
        let disk = &mut self.disks[place as usize];
        for name in disk.names()? {
            if name.starts_with("whole-") && Some(&*name) != current {
                match disk.remove(&name) {
                    Err(error) if error.kind() == ErrorKind::NotFound => {}
                    result => result?,
                }
            }
        }
        match disk.sync_folder() {
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
            result => result,
        }
    }

    fn write_all(&mut self) -> io::Result<()> {
        if self.behind == [false; 3] {
            return Ok(());
        }
        for (at, place) in OTHERS.into_iter().enumerate() {
            if self.behind[place as usize] {
                self.numbers[at] += 1;
                self.write_file(place, &format!("whole-{}", self.numbers[at]))?;
                self.disks[place as usize].sync_folder()?;
            }
        }
        self.write_file(Place::Files, NEW)?;
        let disk = &mut self.disks[Place::Files as usize];
        disk.rename(NEW, KEPT)?;
        disk.sync_folder()?;
        // From here on nothing needs the old files. When they can't be removed, the next write tries all of it again.
        for (at, place) in OTHERS.into_iter().enumerate() {
            if self.behind[place as usize] {
                self.remove_old(place, Some(&format!("whole-{}", self.numbers[at])))?;
            }
        }
        self.behind = [false; 3];
        Ok(())
    }
}

impl<D: Disk> Store for Whole<D> {
    fn values(&self) -> &Values {
        &self.values
    }

    fn unread(&self) -> usize {
        self.unread
    }

    fn settle(&mut self) -> io::Result<()> {
        // The files were synced before anything counted. Only the last new name may not be safe yet.
        let result = self.disks[Place::Files as usize].sync_folder();
        if result.is_err() {
            self.behind = [true; 3];
        }
        result
    }

    fn write(&mut self, batch: &Batch) -> io::Result<()> {
        for (key, change) in &batch.changes {
            if self.values.has(key, change.as_ref()) {
                continue;
            }
            let old = self.values.find(key).map(|it| it.1);
            for place in old.into_iter().chain(change.as_ref().map(|it| it.place)) {
                self.behind[place as usize] = true;
            }
        }
        self.values.apply(&batch.changes);
        if batch.forget {
            self.behind = [true; 3];
        }
        if batch.clear_cache {
            self.behind[Place::Cache as usize] = true;
            // First of all, because the disk may be full.
            self.remove_old(Place::Cache, None)?;
        }
        self.write_all()
    }

    /// Each write is safe already.
    fn sync(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[test]
fn a_store_from_a_plugin_keeps_every_promise() {
    promises::check(Whole::open);
}

/// Keeps nothing that a crash would leave half done, or so it thinks: it writes over the only file.
struct Careless(Whole<drip_engine::saved::Pretend>);

impl Store for Careless {
    fn values(&self) -> &Values {
        self.0.values()
    }

    fn write(&mut self, batch: &Batch) -> io::Result<()> {
        self.0.values.apply(&batch.changes);
        self.0.write_file(Place::Files, KEPT)?;
        self.0.disks[0].sync_folder()
    }

    fn sync(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// The tests find it when a promise isn't kept.
#[test]
fn a_careless_store_is_found_out() {
    let open = |disks| Whole::open(disks).map(Careless);
    let result = std::panic::catch_unwind(|| promises::check(open));
    assert!(result.is_err());
}

struct Phone;

impl Outside for Phone {
    fn say(&mut self, _: Out) {}
}

/// An app on it, with real files, that is closed and opened again.
#[test]
fn an_app_runs_on_it() {
    let folder = std::env::temp_dir().join(format!("drip-stores-{}", std::process::id()));
    let limits = Limits {
        steps: 1_000_000,
        depth: 200,
        copies: 1_000_000,
        bytes: 64 << 20,
        event: 1 << 20,
    };
    let open = || {
        let disks = ["files", "device", "cache"].map(|it| Folder::new(&folder.join(it)).unwrap());
        Saved::with(Whole::open(disks).unwrap(), ToyVault::default()).unwrap()
    };
    let start = || Live::new(Vm::empty(limits), items::module(), Some(open()), &mut Phone);
    let mut live = start();
    let name = live.vm.name("fill");
    live.event(&mut Phone, APP, name, vec![Value::Int(10)]);
    live.saved().unwrap().flush().unwrap();
    drop(live);
    let kept = |saved: &Saved| -> Vec<(Vec<u8>, Vec<u8>)> {
        let all = saved
            .under(b"")
            .map(|(key, value)| (key.to_vec(), value.to_vec()));
        all.collect()
    };
    let before = kept(&open());
    assert!(before.len() > 10, "{} entries", before.len());
    // The next start finds all of it and changes nothing.
    let mut live = start();
    live.saved().unwrap().flush().unwrap();
    drop(live);
    assert!(kept(&open()) == before);
    std::fs::remove_dir_all(folder).unwrap();
}
