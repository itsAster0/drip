//! The releases on the phone. `docs/release.md` says why the steps are in this order.

use std::collections::BTreeSet;
use std::io::{self, ErrorKind};
use std::path::Path;

use super::state::{Id, State};
use super::{Error, File, List, Name, Verify, accept, open, sha256};
use crate::saved::disk::{Disk, Folder};

const STATE: &str = "state";

/// What runs now: a release from the network, whole and checked.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Release {
    pub list: List,
    /// In the order of `list.files`.
    pub files: Vec<Vec<u8>>,
}

pub struct Releases {
    disk: Box<dyn Disk>,
    verify: Box<Verify>,
    /// The app build with the release inside it.
    inside: List,
    running: List,
    state: State,
    /// What the disk has, if that is known.
    written: Option<State>,
    /// What the disk has is also safe from a loss of power. Unknown after a start, because the app may have crashed.
    safe: bool,
    coming: Option<Coming>,
    trouble: Option<Error>,
}

/// A release that is being downloaded.
struct Coming {
    id: Id,
    signed: Vec<u8>,
    list: List,
    missing: BTreeSet<Name>,
    /// They were here already, but no kept release has them. A download that was cut off left them, and maybe not safe from
    /// a loss of power.
    unsafe_yet: BTreeSet<Name>,
}

impl Releases {
    /// Comes once, when the app starts, and picks what runs. `None` is the release inside the app. A release that
    /// was started before and never came to [`Releases::shown`] is undone here.
    ///
    /// The folder belongs to this alone. After an error nothing on the disk has changed, and the app runs what is
    /// inside it.
    pub fn start(
        folder: &Path,
        inside: List,
        verify: Box<Verify>,
    ) -> Result<(Self, Option<Release>), Error> {
        Self::start_on(Box::new(Folder::new(folder)?), inside, verify)
    }

    pub(super) fn start_on(
        disk: Box<dyn Disk>,
        inside: List,
        verify: Box<Verify>,
    ) -> Result<(Self, Option<Release>), Error> {
        // A damaged file counts as an empty one, but not yet as written.
        let written = match disk.read(STATE) {
            Ok(bytes) => State::decode(&bytes),
            Err(error) if error.kind() == ErrorKind::NotFound => Some(State::default()),
            Err(error) => return Err(error.into()),
        };
        let mut all = Releases {
            disk,
            verify,
            running: inside.clone(),
            inside,
            state: written.clone().unwrap_or_default(),
            written,
            safe: false,
            coming: None,
            trouble: None,
        };
        let release = all.pick();
        if let Some(release) = &release {
            all.running = release.list.clone();
        }
        Ok((all, release))
    }

    fn pick(&mut self) -> Option<Release> {
        self.state.undo();
        let mut picked = None;
        if let Some(next) = self.state.next.take()
            && let Some(release) = self.load(next)
        {
            self.state.tried = Some(next);
            // It has to be on the disk that this one was started, or else a bad one would be started for ever.
            if self.save().is_ok() {
                picked = Some(release);
            } else {
                self.state.tried = None;
                self.state.next = Some(next);
            }
        }
        if picked.is_none()
            && let Some(good) = self.state.good
        {
            picked = self.load(good);
            if picked.is_none() {
                self.state.good = None;
            }
        }
        // An error stays in `trouble`. The next save tries it again.
        let _ = self.save();
        picked
    }

    /// Reads a release and checks all of it again. `None` when something is damaged or gone, or when a new app build came
    /// from the store that has a newer one inside or can't run this one. Saved values were compared when it was offered.
    fn load(&self, id: Id) -> Option<Release> {
        let (name, list) = self.read_list(id).ok()??;
        if name != id.name || accept(&self.inside, &list, &list).is_err() {
            return None;
        }
        let files = list.files.iter().map(|file| self.read_file(file));
        let files = files.collect::<Option<_>>()?;
        Some(Release { list, files })
    }

    /// `None` when it's damaged or gone.
    fn read_list(&self, id: Id) -> io::Result<Option<(Name, List)>> {
        match self.disk.read(&list_file(id.name)) {
            Ok(signed) => Ok(open(&signed, &*self.verify).ok()),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error),
        }
    }

    fn read_file(&self, file: &File) -> Option<Vec<u8>> {
        let bytes = self.disk.read(&file.name.to_string()).ok()?;
        is(file, &bytes).then_some(bytes)
    }

    /// The first screen is there, so what runs now is good. Also fine to call when there is nothing new.
    pub fn shown(&mut self) -> Result<(), Error> {
        self.state.shown();
        self.save()?;
        if !self.safe {
            self.disk.sync_folder()?;
            self.safe = true;
        }
        Ok(())
    }

    /// Takes the signed list of a release and says which files are missing. Each goes to [`Releases::file`]. This forgets
    /// a list that was offered before, but not the files that came for it.
    pub fn offer(&mut self, signed: &[u8]) -> Result<Vec<File>, Error> {
        let (name, list) = open(signed, &*self.verify)?;
        accept(&self.inside, &self.running, &list)?;
        let id = Id {
            number: list.number,
            name,
        };
        if self.state.failed.contains(&id) {
            return Err(Error::Failed);
        }
        if self.state.kept().any(|kept| kept == id) {
            return Err(Error::Here);
        }
        let kept = self.state.kept().map(|kept| kept.number);
        let has = kept.fold(self.state.least, u64::max);
        // The same number is fine: it can be the same release, made for the build that the store has brought since.
        if id.number < has {
            return Err(Error::Older {
                offered: id.number,
                has,
            });
        }
        let mut files = list.files.clone();
        files.sort_unstable_by_key(|file| file.name);
        files.dedup_by_key(|file| file.name);
        let (here, missing): (Vec<_>, Vec<_>) = files
            .into_iter()
            .partition(|file| self.read_file(file).is_some());
        let safe = self.kept_files()?;
        let names = here.iter().map(|file| file.name);
        self.coming = Some(Coming {
            id,
            signed: signed.into(),
            list,
            missing: missing.iter().map(|file| file.name).collect(),
            unsafe_yet: names.filter(|name| !safe.contains(name)).collect(),
        });
        Ok(missing)
    }

    /// Takes one missing file, in any order. Don't read more from the network than its size in the list.
    pub fn file(&mut self, bytes: &[u8]) -> Result<(), Error> {
        let name = sha256(bytes);
        let coming = self.coming.as_mut().ok_or(Error::NotWanted)?;
        let file = File {
            name,
            size: u32::try_from(bytes.len()).map_err(|_| Error::NotWanted)?,
        };
        if !coming.missing.contains(&name) || !coming.list.files.contains(&file) {
            return Err(Error::NotWanted);
        }
        write_whole(&mut *self.disk, &name.to_string(), bytes)?;
        coming.missing.remove(&name);
        Ok(())
    }

    /// Once every file is here: from the next start on, this release runs. After an error of the disk, call it again.
    pub fn finish(&mut self) -> Result<(), Error> {
        let coming = self.coming.as_mut().ok_or(Error::NotWanted)?;
        if !coming.missing.is_empty() {
            return Err(Error::Missing(coming.missing.len()));
        }
        while let Some(name) = coming.unsafe_yet.first() {
            // Written anew, because a sync that failed before the crash makes the next one say that all is well.
            let name = name.to_string();
            let bytes = self.disk.read(&name)?;
            write_whole(&mut *self.disk, &name, &bytes)?;
            coming.unsafe_yet.pop_first();
        }
        write_whole(&mut *self.disk, &list_file(coming.id.name), &coming.signed)?;
        self.disk.sync_folder()?;
        self.state.next = Some(coming.id);
        self.save()?;
        self.coming = None;
        Ok(())
    }

    /// Why the last change of `state` failed, or `None` once it's written.
    pub fn trouble(&self) -> Option<&Error> {
        self.trouble.as_ref()
    }

    /// The one step that counts. Before it the old state is on the disk, and after it the new one.
    fn save(&mut self) -> Result<(), Error> {
        if self.written.as_ref() == Some(&self.state) {
            return Ok(());
        }
        self.written = None;
        self.safe = false;
        let result = write_whole(&mut *self.disk, STATE, &self.state.encode());
        let result = result.and_then(|()| self.disk.sync_folder());
        self.trouble = result.as_ref().err().map(|error| Error::Disk(error.kind()));
        result?;
        self.written = Some(self.state.clone());
        self.safe = true;
        // What stays behind only takes up room, and the next change of `state` tries again.
        let _ = self.remove_litter();
        Ok(())
    }

    /// The files of the releases in `state`.
    fn kept_files(&self) -> io::Result<BTreeSet<Name>> {
        let mut names = BTreeSet::new();
        for id in self.state.kept() {
            if let Some((_, list)) = self.read_list(id)? {
                names.extend(list.files.iter().map(|file| file.name));
            }
        }
        Ok(names)
    }

    /// Removes every file that no kept release needs. Only once `state` is safe on the disk, or else an older one could
    /// come back and miss its files.
    fn remove_litter(&mut self) -> io::Result<()> {
        let mut files = self.kept_files()?;
        let mut lists: Vec<Name> = self.state.kept().map(|id| id.name).collect();
        if let Some(coming) = &self.coming {
            files.extend(coming.list.files.iter().map(|file| file.name));
            lists.push(coming.id.name);
        }
        let mut needed = BTreeSet::from([STATE.to_string()]);
        needed.extend(files.iter().map(Name::to_string));
        needed.extend(lists.into_iter().map(list_file));
        for name in self.disk.names()? {
            if !needed.contains(&name) {
                self.disk.remove(&name)?;
            }
        }
        Ok(())
    }
}

fn list_file(name: Name) -> String {
    format!("{name}.list")
}

fn is(file: &File, bytes: &[u8]) -> bool {
    bytes.len() == file.size as usize && sha256(bytes) == file.name
}

/// Under this name there is either what was there before or all of `bytes`. The name itself is only safe from a loss of
/// power after `sync_folder`.
fn write_whole(disk: &mut dyn Disk, name: &str, bytes: &[u8]) -> io::Result<()> {
    let new = format!("{name}.new");
    let mut write = || {
        disk.create(&new)?;
        disk.append(&new, bytes)?;
        disk.sync(&new)?;
        disk.rename(&new, name)
    };
    let result = write();
    if result.is_err() {
        // Half a file only takes up room.
        let _ = disk.remove(&new);
    }
    result
}
