//! Where the server keeps everything: files by their path. A folder does it here, and a bucket can do it too, because it needs only one
//! promise: of several that [create](Store::create) the same path, exactly one hears that it did.

use std::fs::{self, File, OpenOptions};
use std::io::{self, ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::process;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

/// Paths are names with `/` between them, as [`is_plain`] says. When a call gives an error, what it does may have happened or not. When it
/// gives none, it stays after a loss of power.
pub trait Store: Send + Sync + 'static {
    fn read(&self, path: &str) -> io::Result<Option<Vec<u8>>>;
    /// Reads several, in the same order. A store that is far away can do them at once.
    fn read_all(&self, paths: &[String]) -> io::Result<Vec<Option<Vec<u8>>>> {
        paths.iter().map(|it| self.read(it)).collect()
    }
    /// Writes a file only if there is none, all of it or nothing. `false` when there is one.
    fn create(&self, path: &str, bytes: &[u8]) -> io::Result<bool>;
    /// Writes a file. Others read the old one or the new one, and never a part.
    fn replace(&self, path: &str, bytes: &[u8]) -> io::Result<()>;
    /// Only for what can be made again.
    fn remove(&self, path: &str) -> io::Result<()>;
    /// The names right in a folder. None when it isn't there.
    fn list(&self, folder: &str) -> io::Result<Vec<String>>;
    /// The paths of the files that lie so many folders deeper.
    fn list_deep(&self, folder: &str, deeper: usize) -> io::Result<Vec<String>> {
        let mut all = vec![];
        for name in self.list(folder)? {
            let path = format!("{folder}/{name}");
            match deeper {
                0 => all.push(path),
                _ => all.extend(self.list_deep(&path, deeper - 1)?),
            }
        }
        Ok(all)
    }
    /// Whether everybody on the internet can read this file without the program.
    fn is_public(&self, _path: &str) -> io::Result<bool> {
        Ok(false)
    }
}

/// Whether this is one name that means the same everywhere: it leads to no other folder, and hides nothing.
pub fn is_plain(name: &str) -> bool {
    let good = |c: u8| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'-' | b'_');
    (1..=200).contains(&name.len()) && !name.starts_with(['.', '-']) && name.bytes().all(good)
}

/// Stop reading untrusted files at the same limit as their decoder.
pub(crate) fn read_limit(path: &str) -> Option<usize> {
    if path.starts_with("counts/") {
        Some(crate::counts::FILE_LIMIT)
    } else if path.ends_with("/switches") {
        Some(crate::switches::LIMIT)
    } else {
        None
    }
}

/// Where half a file is while it's written.
const HALF: &str = "tmp";
/// No request takes nearly as long, so whoever wrote a half file that is older isn't there any more.
const OLD: Duration = Duration::from_secs(24 * 3600);

/// A folder on the disk. Several programs may use the same one.
pub struct Folder {
    path: PathBuf,
    count: AtomicU64,
    /// Steps until it stops, for tests.
    #[cfg(test)]
    pub stops: tests::Stops,
}

impl Folder {
    /// Makes it when it isn't there, and takes away the halves that a stop left behind.
    pub fn new(path: &Path) -> io::Result<Self> {
        fs::create_dir_all(path.join(HALF))?;
        for entry in fs::read_dir(path.join(HALF))? {
            let entry = entry?;
            let age = entry.metadata().and_then(|it| it.modified());
            let age = age.map(|it| it.elapsed().unwrap_or_default());
            if age.is_ok_and(|it| it > OLD) {
                let _ = fs::remove_file(entry.path());
            }
        }
        Ok(Folder {
            path: path.canonicalize()?,
            count: AtomicU64::new(0),
            #[cfg(test)]
            stops: tests::Stops::default(),
        })
    }

    fn at(&self, path: &str) -> io::Result<PathBuf> {
        if !path.split('/').all(is_plain) {
            return Err(ErrorKind::InvalidInput.into());
        }
        Ok(self.path.join(path))
    }

    /// One step that reaches the disk. A test can stop in the middle of it.
    fn step<T>(&self, step: impl FnOnce() -> io::Result<T>) -> io::Result<T> {
        #[cfg(test)]
        return self.stops.step(step);
        #[cfg(not(test))]
        step()
    }

    /// Writes all of it to a place where nobody looks, and makes the folder that it belongs in.
    fn half(&self, to: &Path, bytes: &[u8]) -> io::Result<PathBuf> {
        let count = self.count.fetch_add(1, Ordering::Relaxed);
        let name = format!("{}-{count}-{}", process::id(), crate::random()?);
        let half = self.path.join(HALF).join(name);
        let mut file = self.step(|| OpenOptions::new().write(true).create_new(true).open(&half))?;
        let (first, second) = bytes.split_at(bytes.len() / 2);
        self.step(|| file.write_all(first))?;
        self.step(|| file.write_all(second))?;
        self.step(|| file.sync_all())?;
        self.folder(to.parent().expect("it's in the folder"))?;
        Ok(half)
    }

    /// A new folder is only safe from a loss of power once the one around it was synced.
    fn folder(&self, path: &Path) -> io::Result<()> {
        if path.is_dir() {
            return Ok(());
        }
        let around = path.parent().ok_or(ErrorKind::NotFound)?;
        self.folder(around)?;
        self.step(|| match fs::create_dir(path) {
            Err(error) if error.kind() == ErrorKind::AlreadyExists => Ok(()),
            made => made,
        })?;
        self.sync(around)
    }

    fn sync(&self, folder: &Path) -> io::Result<()> {
        self.step(|| File::open(folder)?.sync_all())
    }
}

impl Store for Folder {
    fn read(&self, path: &str) -> io::Result<Option<Vec<u8>>> {
        let file = self.at(path)?;
        let read = if let Some(limit) = read_limit(path) {
            use std::io::Read;
            File::open(file).and_then(|f| {
                let mut bytes = Vec::new();
                f.take(limit as u64 + 1).read_to_end(&mut bytes)?;
                if bytes.len() > limit {
                    return Err(ErrorKind::InvalidData.into());
                }
                Ok(bytes)
            })
        } else {
            fs::read(file)
        };
        match read {
            Ok(bytes) => Ok(Some(bytes)),
            Err(error)
                if matches!(error.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) =>
            {
                Ok(None)
            }
            Err(error) => Err(error),
        }
    }

    fn create(&self, path: &str, bytes: &[u8]) -> io::Result<bool> {
        let to = self.at(path)?;
        let folder = to.parent().expect("it's in the folder");
        if to.exists() {
            // Whoever wrote it may have stopped before this.
            return self.sync(folder).map(|()| false);
        }
        let half = self.half(&to, bytes)?;
        // Unlike a new name for it, a second name is refused when there is a file, also between two computers. So this needs no lock.
        let made = self.step(|| fs::hard_link(&half, &to));
        let gone = self.step(|| fs::remove_file(&half));
        match made {
            Err(error) if error.kind() == ErrorKind::AlreadyExists => {
                return self.sync(folder).map(|()| false);
            }
            made => made?,
        }
        gone?;
        self.sync(folder).map(|()| true)
    }

    fn replace(&self, path: &str, bytes: &[u8]) -> io::Result<()> {
        let to = self.at(path)?;
        let half = self.half(&to, bytes)?;
        self.step(|| fs::rename(&half, &to))?;
        self.sync(to.parent().expect("it's in the folder"))
    }

    fn remove(&self, path: &str) -> io::Result<()> {
        let path = self.at(path)?;
        self.step(|| match fs::remove_file(&path) {
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
            done => done,
        })?;
        self.sync(path.parent().expect("it's in the folder"))
    }

    fn list(&self, folder: &str) -> io::Result<Vec<String>> {
        let entries = match fs::read_dir(self.at(folder)?) {
            Err(error)
                if matches!(error.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) =>
            {
                return Ok(vec![]);
            }
            entries => entries?,
        };
        let mut names = vec![];
        for entry in entries {
            // One that nobody here could have written, such as `.DS_Store`, isn't ours.
            let name = entry?.file_name().into_string().ok();
            names.extend(name.filter(|it| is_plain(it)));
        }
        names.sort();
        Ok(names)
    }
}

/// Tries on a file of its own whether the store keeps its promise. A server that isn't sure of that would lose changes.
pub fn try_out(store: &dyn Store) -> io::Result<()> {
    let path = format!("try/{}", crate::random()?);
    let one = |at: u8| {
        let path = &path;
        move || store.create(path, &[at; 3])
    };
    let made = std::thread::scope(|scope| {
        let all: Vec<_> = (0..8).map(|at| scope.spawn(one(at))).collect();
        let all = all.into_iter().map(|it| it.join().expect("it can't panic"));
        all.collect::<Vec<io::Result<bool>>>()
    });
    let count = |what: bool| {
        made.iter()
            .filter(move |it| matches!(it, Ok(it) if *it == what))
    };
    let first = made.iter().position(|it| matches!(it, Ok(true)));
    let first = first.unwrap_or(0) as u8;
    let once = count(true).count() == 1 && count(false).count() > 0;
    let read = store.read(&path)?;
    store.remove(&path)?;
    if once && read == Some(vec![first; 3]) && store.read(&path)?.is_none() {
        return Ok(());
    }
    // One that says that it can't isn't one that lies.
    let failed = made.into_iter().find_map(Result::err);
    if let Some(error) = failed.filter(|_| !once) {
        return Err(error);
    }
    Err(io::Error::other(
        "two programs could write the same file here, so changes would be lost",
    ))
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use std::sync::Mutex;

    /// Counts the steps, and stops at one of them: before it or right after it. Then nothing works any more, as after `kill -9`.
    #[derive(Default)]
    pub struct Stops(Mutex<Plan>);

    #[derive(Default, Clone, Copy)]
    struct Plan {
        steps: usize,
        at: Option<(usize, bool)>,
        stopped: bool,
    }

    impl Stops {
        pub fn at(&self, step: usize, after: bool) {
            *self.0.lock().unwrap() = Plan {
                at: Some((step, after)),
                ..Plan::default()
            };
        }

        /// Goes on, and says whether it had stopped and how many steps there were.
        pub fn end(&self) -> (bool, usize) {
            let plan = std::mem::take(&mut *self.0.lock().unwrap());
            (plan.stopped, plan.steps)
        }

        pub fn step<T>(&self, step: impl FnOnce() -> io::Result<T>) -> io::Result<T> {
            let mut plan = self.0.lock().unwrap();
            if plan.stopped {
                return Err(ErrorKind::StorageFull.into());
            }
            let now = plan.steps;
            plan.steps += 1;
            match plan.at {
                Some((at, after)) if at == now => {
                    plan.stopped = true;
                    if after {
                        step()?;
                    }
                    Err(ErrorKind::StorageFull.into())
                }
                _ => {
                    drop(plan);
                    step()
                }
            }
        }
    }

    /// A folder that goes away at the end.
    pub struct Temp(pub PathBuf);

    impl Temp {
        pub fn new(name: &str) -> Self {
            let name = format!("drip-server-{name}-{}", process::id());
            let path = std::env::temp_dir().join(name);
            let _ = fs::remove_dir_all(&path);
            fs::create_dir_all(&path).unwrap();
            Temp(path)
        }
    }

    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn of_many_that_write_the_same_path_one_does() {
        let temp = Temp::new("many");
        // Two programs with the same folder.
        let stores = [Folder::new(&temp.0).unwrap(), Folder::new(&temp.0).unwrap()];
        for round in 0..50 {
            let path = format!("apps/in.example/log/{round}");
            let made = std::thread::scope(|scope| {
                let all: Vec<_> = (0..8usize)
                    .map(|at| {
                        let (store, path) = (&stores[at % 2], &path);
                        scope.spawn(move || store.create(path, &vec![at as u8; 5000]).unwrap())
                    })
                    .collect();
                let all = all.into_iter().map(|it| it.join().unwrap());
                all.collect::<Vec<bool>>()
            });
            let who = made.iter().position(|it| *it).unwrap();
            assert_eq!(made.iter().filter(|it| **it).count(), 1);
            assert_eq!(stores[0].read(&path).unwrap(), Some(vec![who as u8; 5000]));
        }
        assert_eq!(stores[0].list("apps/in.example/log").unwrap().len(), 50);
        assert_eq!(fs::read_dir(temp.0.join(HALF)).unwrap().count(), 0);
        try_out(&stores[0]).unwrap();
    }

    #[test]
    fn a_stop_leaves_the_old_file_or_the_new_one() {
        let temp = Temp::new("stops");
        let store = Folder::new(&temp.0).unwrap();
        for new in [true, false] {
            for after in [false, true] {
                for step in 0.. {
                    let path = format!("a/{new}-{after}-{step}/file");
                    if !new {
                        assert!(store.create(&path, b"old one").unwrap());
                    }
                    store.stops.at(step, after);
                    let done = if new {
                        store
                            .create(&path, b"the new one")
                            .map(|made| assert!(made))
                    } else {
                        store.replace(&path, b"the new one")
                    };
                    let (stopped, _) = store.stops.end();
                    assert_eq!(done.is_err(), stopped);
                    let found = store.read(&path).unwrap();
                    let old = if new { None } else { Some(b"old one".to_vec()) };
                    let whole = found == Some(b"the new one".to_vec());
                    assert!(whole || stopped && found == old, "{step}: {found:?}");
                    if !stopped {
                        break;
                    }
                }
            }
        }
    }

    #[test]
    fn no_path_leads_out_of_the_folder() {
        let temp = Temp::new("paths");
        fs::write(temp.0.join("secret"), "secret").unwrap();
        let store = Folder::new(&temp.0.join("store")).unwrap();
        for path in [
            "../secret",
            "a/../../secret",
            "/etc/passwd",
            "",
            "a//b",
            "a/",
            ".",
            "..",
            "a/.hidden",
            "a\\b",
            "a%2e",
            "a\0",
            "-a",
            "ü",
        ] {
            assert!(store.read(path).is_err(), "{path}");
            assert!(store.create(path, b"x").is_err(), "{path}");
            assert!(store.replace(path, b"x").is_err(), "{path}");
            assert!(store.remove(path).is_err(), "{path}");
            assert!(store.list(path).is_err(), "{path}");
        }
        assert_eq!(fs::read(temp.0.join("secret")).unwrap(), b"secret");
    }

    /// One that says that it wrote although somebody else had.
    struct Careless(Folder);

    impl Store for Careless {
        fn read(&self, path: &str) -> io::Result<Option<Vec<u8>>> {
            self.0.read(path)
        }
        fn create(&self, path: &str, bytes: &[u8]) -> io::Result<bool> {
            self.0.replace(path, bytes).map(|()| true)
        }
        fn replace(&self, path: &str, bytes: &[u8]) -> io::Result<()> {
            self.0.replace(path, bytes)
        }
        fn remove(&self, path: &str) -> io::Result<()> {
            self.0.remove(path)
        }
        fn list(&self, folder: &str) -> io::Result<Vec<String>> {
            self.0.list(folder)
        }
    }

    #[test]
    fn a_store_without_the_promise_is_found_out() {
        let temp = Temp::new("careless");
        let store = Careless(Folder::new(&temp.0).unwrap());
        assert!(try_out(&store).is_err());
    }
}
