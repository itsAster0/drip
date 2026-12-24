//! The few things the store asks of a disk, so that tests can put a pretend one in its place.

use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions};
use std::io::{self, ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

/// Files in one folder, by name. What was written is only safe from a loss of power after `sync`, and a new name, a
/// changed one or a removed one only after `sync_folder`.
pub trait Disk: Send + 'static {
    fn read(&self, name: &str) -> io::Result<Vec<u8>>;
    fn names(&self) -> io::Result<Vec<String>>;
    /// Makes an empty file, also when there is one already.
    fn create(&mut self, name: &str) -> io::Result<()>;
    /// After an error, a part of `bytes` may be there.
    fn append(&mut self, name: &str, bytes: &[u8]) -> io::Result<()>;
    fn sync(&mut self, name: &str) -> io::Result<()>;
    fn sync_folder(&mut self) -> io::Result<()>;
    /// Replaces `to`, which is always either the old file or the new one.
    fn rename(&mut self, from: &str, to: &str) -> io::Result<()>;
    fn remove(&mut self, name: &str) -> io::Result<()>;
}

/// For tests on a computer: the files are only in memory, and stay there for as long as a copy of this does.
#[derive(Clone, Default)]
pub struct Memory(Arc<Mutex<BTreeMap<String, Vec<u8>>>>);

impl Memory {
    fn files(&self) -> MutexGuard<'_, BTreeMap<String, Vec<u8>>> {
        self.0.lock().expect("nothing panics while it holds this")
    }
}

impl Disk for Memory {
    fn read(&self, name: &str) -> io::Result<Vec<u8>> {
        let bytes = self.files().get(name).cloned();
        bytes.ok_or_else(|| ErrorKind::NotFound.into())
    }

    fn names(&self) -> io::Result<Vec<String>> {
        Ok(self.files().keys().cloned().collect())
    }

    fn create(&mut self, name: &str) -> io::Result<()> {
        self.files().insert(name.into(), vec![]);
        Ok(())
    }

    fn append(&mut self, name: &str, bytes: &[u8]) -> io::Result<()> {
        match self.files().get_mut(name) {
            Some(file) => file.extend(bytes),
            None => return Err(ErrorKind::NotFound.into()),
        }
        Ok(())
    }

    fn sync(&mut self, _: &str) -> io::Result<()> {
        Ok(())
    }

    fn sync_folder(&mut self) -> io::Result<()> {
        Ok(())
    }

    fn rename(&mut self, from: &str, to: &str) -> io::Result<()> {
        let mut files = self.files();
        let file = files.remove(from).ok_or(ErrorKind::NotFound)?;
        files.insert(to.into(), file);
        Ok(())
    }

    fn remove(&mut self, name: &str) -> io::Result<()> {
        let file = self.files().remove(name);
        file.map(|_| ()).ok_or_else(|| ErrorKind::NotFound.into())
    }
}

pub struct Folder {
    path: PathBuf,
    /// The folder is new, so its own name isn't safe yet.
    new: bool,
}

impl Folder {
    pub fn new(path: &Path) -> io::Result<Self> {
        let new = !path.exists();
        fs::create_dir_all(path)?;
        let path = path.canonicalize()?;
        Ok(Folder { path, new })
    }
}

impl Disk for Folder {
    fn read(&self, name: &str) -> io::Result<Vec<u8>> {
        fs::read(self.path.join(name))
    }

    fn names(&self) -> io::Result<Vec<String>> {
        let mut names = Vec::new();
        let entries = match fs::read_dir(&self.path) {
            // The phone cleared all of its cache.
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(names),
            entries => entries?,
        };
        for entry in entries {
            // A name that isn't text isn't one of ours.
            names.extend(entry?.file_name().into_string().ok());
        }
        Ok(names)
    }

    fn create(&mut self, name: &str) -> io::Result<()> {
        let path = self.path.join(name);
        let made = File::create(&path);
        if let Err(error) = &made
            && error.kind() == ErrorKind::NotFound
        {
            fs::create_dir_all(&self.path)?;
            self.new = true;
            File::create(&path)?;
            return Ok(());
        }
        made.map(|_| ())
    }

    fn append(&mut self, name: &str, bytes: &[u8]) -> io::Result<()> {
        let path = self.path.join(name);
        OpenOptions::new().append(true).open(path)?.write_all(bytes)
    }

    fn sync(&mut self, name: &str) -> io::Result<()> {
        File::open(self.path.join(name))?.sync_all()
    }

    fn sync_folder(&mut self) -> io::Result<()> {
        File::open(&self.path)?.sync_all()?;
        if self.new
            && let Some(parent) = self.path.parent()
        {
            File::open(parent)?.sync_all()?;
        }
        self.new = false;
        Ok(())
    }

    fn rename(&mut self, from: &str, to: &str) -> io::Result<()> {
        fs::rename(self.path.join(from), self.path.join(to))
    }

    fn remove(&mut self, name: &str) -> io::Result<()> {
        fs::remove_file(self.path.join(name))
    }
}
