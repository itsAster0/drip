//! A disk in memory, for tests on a computer. It can stop at any step, lose power, be full and fail to sync.

use std::collections::BTreeMap;
use std::io::{self, ErrorKind};
use std::sync::{Arc, Mutex, MutexGuard};

use super::disk::Disk;

/// SplitMix64, as in drip-fuzz.
pub struct Rng(pub u64);

impl Rng {
    pub fn bits(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    pub fn below(&mut self, n: usize) -> usize {
        (self.bits() % n as u64) as usize
    }

    pub fn percent(&mut self, chance: usize) -> bool {
        self.below(100) < chance
    }
}

#[derive(Clone, Default)]
struct OneFile {
    /// What the app reads, and what is left after it crashes.
    now: Vec<u8>,
    /// What is certain to be left after a loss of power.
    safe: Vec<u8>,
    /// A sync failed. The next one says that it worked, but it doesn't: this is what Linux does.
    dropped: bool,
}

/// What is on the disk, and what goes wrong with it.
pub struct World {
    files: Vec<OneFile>,
    names: BTreeMap<String, usize>,
    safe_names: BTreeMap<String, usize>,
    /// Steps until it stops.
    pub left: usize,
    /// How much of the step at which it stops is still done, in percent.
    pub part: usize,
    /// How many there were.
    pub steps: usize,
    pub stopped: bool,
    /// Bytes that fit in all files together.
    pub space: usize,
    /// The chance that a sync fails, in percent.
    pub bad_sync: usize,
    pub rng: Rng,
}

impl World {
    /// Whether the step is done. The one at which it stops may be, but nobody hears about it.
    fn step(&mut self) -> io::Result<bool> {
        if self.stopped {
            return Err(ErrorKind::Other.into());
        }
        self.steps += 1;
        self.stopped = self.left == 0;
        self.left = self.left.saturating_sub(1);
        Ok(!self.stopped || self.part > 50)
    }

    fn end_step(&self) -> io::Result<()> {
        if self.stopped {
            return Err(ErrorKind::Other.into());
        }
        Ok(())
    }

    fn find(&self, name: &str) -> io::Result<usize> {
        let found = self.names.get(name).copied();
        found.ok_or_else(|| ErrorKind::NotFound.into())
    }

    /// Frees the bytes of files that no name leads to any more, now or after a loss of power.
    fn free(&mut self, files: impl IntoIterator<Item = usize>) {
        for file in files {
            let mut names = self.names.values().chain(self.safe_names.values());
            if !names.any(|it| *it == file) {
                self.files[file] = OneFile::default();
            }
        }
    }

    /// How much of `space` is taken.
    pub fn used(&self) -> usize {
        let files = self.names.values();
        files.map(|file| self.files[*file].now.len()).sum()
    }

    fn sync_fails(&mut self) -> bool {
        let chance = self.bad_sync;
        self.rng.percent(chance)
    }

    /// The app starts again. Everything it wrote is still there.
    pub fn restart(&mut self) {
        self.left = usize::MAX;
        self.stopped = false;
        self.space = usize::MAX;
        self.bad_sync = 0;
    }

    /// Of everything that wasn't synced, any part may be left, also with zeros or anything else in the middle. Each name is
    /// the old or the new one.
    pub fn lose_power(&mut self) {
        let rng = &mut self.rng;
        for file in &mut self.files {
            let base = if file.now.starts_with(&file.safe) {
                file.safe.len()
            } else if rng.percent(50) {
                file.now.clone_from(&file.safe);
                file.now.len()
            } else {
                0
            };
            let end = match rng.below(3) {
                0 => base,
                1 => file.now.len(),
                _ => base + rng.below(file.now.len() - base + 1),
            };
            file.now.truncate(end);
            if end > base && rng.percent(50) {
                let from = base + rng.below(end - base);
                let to = from + 1 + rng.below(end - from);
                let zeros = rng.percent(50);
                for byte in &mut file.now[from..to] {
                    *byte = if zeros { 0 } else { rng.bits() as u8 };
                }
            }
            file.safe.clone_from(&file.now);
            file.dropped = false;
        }
        let mut all: Vec<String> = self.names.keys().cloned().collect();
        all.extend(self.safe_names.keys().cloned());
        all.sort();
        all.dedup();
        for name in all {
            if rng.percent(50) {
                match self.names.get(&name) {
                    Some(file) => self.safe_names.insert(name, *file),
                    None => self.safe_names.remove(&name),
                };
            }
        }
        self.names.clone_from(&self.safe_names);
    }

    /// And nothing was written in the place of that file.
    pub fn a_sync_failed(&self) -> bool {
        self.names.values().any(|file| self.files[*file].dropped)
    }

    /// Everything that a name leads to, now or after a loss of power.
    pub fn all_bytes(&self) -> Vec<&[u8]> {
        let files = self.names.values().chain(self.safe_names.values());
        let files = files.map(|file| &self.files[*file]);
        files.flat_map(|f| [&f.now[..], &f.safe[..]]).collect()
    }

    pub fn file_names(&self) -> Vec<String> {
        self.names.keys().cloned().collect()
    }

    /// The phone is short of space, and says so to nobody.
    pub fn clear_cache(&mut self) {
        self.names.retain(|name, _| !name.starts_with("cache/"));
        self.safe_names
            .retain(|name, _| !name.starts_with("cache/"));
    }

    pub fn bytes(&mut self, name: &str) -> &mut Vec<u8> {
        let file = self.names[name];
        &mut self.files[file].now
    }

    /// A file that is on the disk already, so no loss of power takes it.
    pub fn put(&mut self, name: &str, bytes: &[u8]) {
        let file = self.new_file(name);
        self.files[file].now = bytes.to_vec();
        self.files[file].safe = bytes.to_vec();
        self.safe_names.insert(name.into(), file);
    }

    fn new_file(&mut self, name: &str) -> usize {
        self.names.insert(name.into(), self.files.len());
        self.files.push(OneFile::default());
        self.files.len() - 1
    }
}

/// One folder on that disk. The files stay for as long as a copy of this does.
#[derive(Clone)]
pub struct Pretend {
    world: Arc<Mutex<World>>,
    /// Starts the name of each of its files.
    folder: &'static str,
}

impl Pretend {
    /// `seed` decides what is left after a loss of power.
    pub fn new(seed: u64) -> Self {
        let world = World {
            files: Vec::new(),
            names: BTreeMap::new(),
            safe_names: BTreeMap::new(),
            left: usize::MAX,
            part: 0,
            steps: 0,
            stopped: false,
            space: usize::MAX,
            bad_sync: 0,
            rng: Rng(seed),
        };
        Pretend {
            world: Arc::new(Mutex::new(world)),
            folder: "",
        }
    }

    /// Another folder on the same disk. Syncing one doesn't sync the names in the other.
    pub fn folder(&self, folder: &'static str) -> Self {
        Pretend {
            world: self.world.clone(),
            folder,
        }
    }

    /// A folder for each place of a `saved`.
    pub fn places(&self) -> [Self; 3] {
        ["files/", "device/", "cache/"].map(|folder| self.folder(folder))
    }

    pub fn world(&self) -> MutexGuard<'_, World> {
        self.world
            .lock()
            .expect("no test failed while it held this")
    }

    fn path(&self, name: &str) -> String {
        format!("{}{name}", self.folder)
    }
}

impl Disk for Pretend {
    fn read(&self, name: &str) -> io::Result<Vec<u8>> {
        let world = self.world();
        Ok(world.files[world.find(&self.path(name))?].now.clone())
    }

    fn names(&self) -> io::Result<Vec<String>> {
        let names = self.world().file_names().into_iter();
        let ours = names.filter_map(|name| Some(name.strip_prefix(self.folder)?.to_string()));
        Ok(ours.collect())
    }

    fn create(&mut self, name: &str) -> io::Result<()> {
        let name = &self.path(name);
        let mut world = self.world();
        if world.step()? {
            if let Ok(file) = world.find(name) {
                world.files[file].now.clear();
                world.files[file].dropped = false;
            } else {
                world.new_file(name);
            }
        }
        world.end_step()
    }

    fn append(&mut self, name: &str, bytes: &[u8]) -> io::Result<()> {
        let name = &self.path(name);
        let mut world = self.world();
        let file = world.find(name)?;
        world.step()?;
        let mut count = bytes.len();
        if world.stopped {
            count = count * world.part / 100;
        }
        let room = world.space.saturating_sub(world.used());
        world.files[file].now.extend(&bytes[..count.min(room)]);
        world.end_step()?;
        if count > room {
            return Err(ErrorKind::StorageFull.into());
        }
        Ok(())
    }

    fn sync(&mut self, name: &str) -> io::Result<()> {
        let name = &self.path(name);
        let mut world = self.world();
        let file = world.find(name)?;
        if world.step()? {
            if world.sync_fails() {
                world.files[file].dropped = true;
                return Err(ErrorKind::Other.into());
            }
            let file = &mut world.files[file];
            if !file.dropped {
                file.safe.clone_from(&file.now);
            }
        }
        world.end_step()
    }

    fn sync_folder(&mut self) -> io::Result<()> {
        let mut world = self.world();
        if world.step()? {
            if world.sync_fails() {
                return Err(ErrorKind::Other.into());
            }
            let World {
                names, safe_names, ..
            } = &mut *world;
            let before: Vec<usize> = safe_names.values().copied().collect();
            safe_names.retain(|name, _| !name.starts_with(self.folder));
            let ours = names
                .iter()
                .filter(|(name, _)| name.starts_with(self.folder));
            safe_names.extend(ours.map(|(name, file)| (name.clone(), *file)));
            world.free(before);
        }
        world.end_step()
    }

    fn rename(&mut self, from: &str, to: &str) -> io::Result<()> {
        let (from, to) = (&self.path(from), self.path(to));
        let mut world = self.world();
        let file = world.find(from)?;
        if world.step()? {
            world.names.remove(from);
            world.names.insert(to, file);
        }
        world.end_step()
    }

    fn remove(&mut self, name: &str) -> io::Result<()> {
        let name = &self.path(name);
        let mut world = self.world();
        let file = world.find(name)?;
        if world.step()? {
            world.names.remove(name);
            world.free([file]);
        }
        world.end_step()
    }
}
