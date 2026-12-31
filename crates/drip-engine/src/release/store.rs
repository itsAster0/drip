//! The releases on the phone. `docs/release.md` says why the steps are in this order.

use std::collections::BTreeSet;
use std::io::{self, ErrorKind};
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use super::etags::{self, Etags};
use super::state::{Id, Phase, Run, State};
use super::{
    Error, File, List, Name, Signer, Verify, WayBack, Weight, accept, can_run, list_path,
    open_with, sha256,
};
use crate::saved::disk::{Disk, Folder};

const STATE: &str = "state";
const RUN: &str = "run";
/// So many real or unknown (< API 30) starts without a first screen, and a release isn't tried again.
const TRIES: u8 = 2;
/// Hard ceiling on total starts without a first screen, even when Android reports a clean exit.
const MAX_UNCONFIRMED: u8 = 8;
/// So many early crashes in a row, and a release that was good is undone.
const BAD_STARTS: u8 = 3;
/// So many real crashes in a row after settling, and a release that was good is undone.
const LATE_CRASHES: u8 = 5;

/// How the previous process ended, as Android 11+ reports it.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum LastExit {
    /// Android 8–10, same process, power loss, missing history, or reused PID.
    #[default]
    Unknown,
    /// Process ended without a crash (user swipe, low memory, exit self, etc.).
    Clean,
    /// Process crashed (Java crash, native crash, ANR, or init failure).
    Crash,
}

/// Process information passed by the host at engine start.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct StartInfo {
    pub pid: u32,
    /// Milliseconds since Unix epoch when this start began.
    pub started_at: u64,
    pub last_exit: LastExit,
}

/// What runs now: a release from the network, whole and checked.
/// For a return to the app or a refresh of its bundled module the host uses the verified app copy.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Release {
    pub list: List,
    /// In list order. Empty for the verified app copy.
    pub files: Vec<Vec<u8>>,
}

/// A release that is whole on the phone and waiting to start.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Ready {
    pub number: u64,
    /// The highest of all releases after the one that runs.
    pub weight: Weight,
    /// Only the newest release's data.
    pub data: String,
}

pub struct Releases {
    disk: Box<dyn Disk>,
    verify: Box<Verify>,
    /// The public half of the second key.
    second: Vec<u8>,
    /// The app build with the release inside it.
    inside: List,
    running: List,
    module: Arc<Vec<u8>>,
    state: State,
    /// What the disk has, if that is known.
    written: Option<State>,
    /// What the disk has is also safe from a loss of power. Unknown after a start, because the app may have crashed.
    safe: bool,
    /// What runs, when it has never shown its first screen.
    trying: Option<Id>,
    /// What runs can still be undone without a trace, until `shown` went well.
    is_new: bool,
    /// The previous `shown` may have renamed `state` without syncing the folder, so sync before writing `saved`.
    needs_sync: bool,
    /// Information about this start from the host.
    start_info: StartInfo,
    /// Current `releases/run` record for an OTA release, when this start is seen.
    run: Option<Run>,
    ended_well: bool,
    coming: Option<Coming>,
    trouble: Option<Error>,
    /// The user can see what runs.
    seen: bool,
}

/// A signed list that this phone would take.
pub(super) struct Offer {
    id: Id,
    signed: Vec<u8>,
    list: List,
}

impl Offer {
    pub(super) fn number(&self) -> u64 {
        self.id.number
    }

    pub(super) fn is_way_back(&self) -> bool {
        self.list.way_back.is_some()
    }

    /// The higher one is newer. A new key may begin with low numbers again.
    pub(super) fn age(&self) -> (u32, u64) {
        (self.list.key.turn, self.id.number)
    }
}

/// A release that is being downloaded.
struct Coming {
    id: Id,
    signed: Vec<u8>,
    list: List,
    missing: BTreeSet<Name>,
    /// The file that comes in pieces, and how much of it is here.
    part: Option<(Name, u64)>,
}

impl Releases {
    /// Comes once, when the app starts, and picks what runs. `None` is the release inside the app. A release that
    /// didn't work is undone here: it was started twice and never came to [`Releases::shown`], or three times in a row and
    /// never came to [`Releases::went_well`].
    ///
    /// The first key is in `inside`, and `second` is the public half of the other one. The folder belongs to this alone.
    /// After an error nothing on the disk has changed, and the app runs what is inside it.
    pub fn start(
        folder: &Path,
        inside: List,
        second: Vec<u8>,
        verify: Box<Verify>,
    ) -> Result<(Self, Option<Release>), Error> {
        Self::start_for(folder, inside, second, verify, true, Duration::ZERO)
    }

    /// For work without a screen, which nobody sees. That says nothing about a release: a new one isn't tried here, and the start of a good
    /// one isn't counted.
    pub fn start_unseen(
        folder: &Path,
        inside: List,
        second: Vec<u8>,
        verify: Box<Verify>,
    ) -> Result<(Self, Option<Release>), Error> {
        Self::start_for(folder, inside, second, verify, false, Duration::ZERO)
    }

    /// As [`Releases::start`] or [`Releases::start_unseen`], waiting up to `wait` while another process finishes releasing the folder lock.
    pub fn start_for(
        folder: &Path,
        inside: List,
        second: Vec<u8>,
        verify: Box<Verify>,
        seen: bool,
        wait: Duration,
    ) -> Result<(Self, Option<Release>), Error> {
        Self::start_with_info(
            folder,
            inside,
            second,
            verify,
            seen,
            wait,
            StartInfo::default(),
        )
    }

    /// As [`Releases::start_for`], with process and exit reason info from the host.
    pub fn start_with_info(
        folder: &Path,
        inside: List,
        second: Vec<u8>,
        verify: Box<Verify>,
        seen: bool,
        wait: Duration,
        info: StartInfo,
    ) -> Result<(Self, Option<Release>), Error> {
        Self::start_on_with_info(
            Box::new(Folder::locked_for(folder, wait)?),
            inside,
            second,
            verify,
            seen,
            info,
        )
    }

    #[cfg(test)]
    pub(super) fn start_on(
        disk: Box<dyn Disk>,
        inside: List,
        second: Vec<u8>,
        verify: Box<Verify>,
        seen: bool,
    ) -> Result<(Self, Option<Release>), Error> {
        Self::start_on_with_info(disk, inside, second, verify, seen, StartInfo::default())
    }

    pub(super) fn start_on_with_info(
        disk: Box<dyn Disk>,
        inside: List,
        second: Vec<u8>,
        verify: Box<Verify>,
        seen: bool,
        info: StartInfo,
    ) -> Result<(Self, Option<Release>), Error> {
        let fresh = State::new(inside.key.clone());
        // A damaged file counts as an empty one, but not yet as written.
        let written = match disk.read(STATE) {
            Ok(bytes) => State::decode(&bytes),
            Err(error) if error.kind() == ErrorKind::NotFound => Some(fresh.clone()),
            Err(error) => return Err(error.into()),
        };
        // The key that came with a new app build wins, unless this phone knows of a later turn.
        let still_counts =
            |state: &State| state.key == fresh.key || state.key.turn > fresh.key.turn;
        let state = written.clone().filter(still_counts).unwrap_or(fresh);
        let mut all = Releases {
            disk,
            verify,
            second,
            running: inside.clone(),
            module: Arc::default(),
            inside,
            state,
            written,
            safe: false,
            trying: None,
            is_new: false,
            needs_sync: false,
            start_info: info,
            run: None,
            ended_well: false,
            coming: None,
            trouble: None,
            seen,
        };
        let release = all.pick();
        if let Some(release) = &release {
            all.running = release.list.clone();
        }
        Ok((all, release))
    }

    /// Returns `(had_previous_run, state_changed_from_run)`.
    fn evaluate_previous_run(&mut self) -> (bool, bool) {
        let previous = self
            .disk
            .read(RUN)
            .ok()
            .and_then(|bytes| Run::decode(&bytes));
        let Some(previous) = previous else {
            return (false, false);
        };
        let before = self.state.clone();
        let info = self.start_info;
        let crashed = previous.engine_fatal || info.last_exit == LastExit::Crash;
        let clean =
            !previous.engine_fatal && (previous.clean_end || info.last_exit == LastExit::Clean);
        if let Some(tried) = self.state.tried
            && previous.release_name == tried.code
            && previous.phase == Phase::Trying
        {
            // Only a known clean exit refunds a try; unknown and crash both count against `TRIES`.
            if clean {
                self.state.tries = self.state.tries.saturating_sub(1);
            }
            return (true, self.state != before);
        }
        if let Some(good) = self.state.good
            && previous.release_name == good.code
        {
            match previous.phase {
                Phase::Trying => {
                    // `shown()` renamed `state` to `good` before updating `run` to `Early`, so the
                    // folder rename might not have synced yet before the crash.
                    self.needs_sync = true;
                    if clean {
                        self.state.early_crashes = 0;
                    } else {
                        self.state.early_crashes = self.state.early_crashes.saturating_add(1);
                    }
                }
                Phase::Early => {
                    if clean {
                        self.state.early_crashes = 0;
                    } else {
                        self.state.early_crashes = self.state.early_crashes.saturating_add(1);
                    }
                }
                Phase::Settled => {
                    self.state.early_crashes = 0;
                    if crashed {
                        self.state.late_crashes = self.state.late_crashes.saturating_add(1);
                    } else if clean {
                        self.state.late_crashes = 0;
                    }
                }
            }
        }
        (true, self.state != before)
    }

    fn pick(&mut self) -> Option<Release> {
        let (had_previous_run, run_changed_state) = self.evaluate_previous_run();
        if self
            .state
            .tried
            .is_some_and(|id| self.state.is_taken_back(id))
        {
            self.state.tried = None;
            self.state.tries = 0;
            self.state.unconfirmed = 0;
        }
        if (self.state.tries >= TRIES || self.state.unconfirmed >= MAX_UNCONFIRMED)
            && let Some(tried) = self.state.tried.take()
        {
            self.state.tries = 0;
            self.state.unconfirmed = 0;
            self.state.fail(tried);
        }
        let new = if self.seen { self.pick_new() } else { None };
        if new.is_some() {
            return new;
        }
        let new_trouble = self.trouble.clone();
        let mut picked = None;
        while let Some(good) = self.state.good {
            if self.state.is_taken_back(good) {
                // Its way back didn't work here either. What came before it is still better.
            } else if self.state.early_crashes >= BAD_STARTS
                || self.state.late_crashes >= LATE_CRASHES
            {
                self.state.fail(good);
            } else {
                picked = self.load(good);
            }
            if picked.is_some() {
                break;
            }
            self.state.good = self.state.before.take();
            self.state.early_crashes = 0;
            self.state.late_crashes = 0;
            self.needs_sync = false;
        }
        // An error stays in `trouble`. The next save tries it again.
        let saved = self.save();
        if self.trouble.is_none() {
            self.trouble = new_trouble;
        }
        if picked.is_some()
            && let Some(good) = self.state.good
        {
            // The app may have crashed right after it wrote that this one is good. Without a sync, a loss of power could
            // still make it a new one, and then nothing that it saves may be on the disk.
            if (self.needs_sync || self.state.early_crashes > 0) && !self.safe {
                self.safe = self.disk.sync_folder().is_ok();
                self.is_new = !self.safe;
            }
            if self.seen {
                if saved.is_ok() {
                    if run_changed_state {
                        // Sync the new `run` so power loss cannot resurrect the consumed one and double-count it.
                        self.begin_run_synced(good.code, Phase::Early);
                    } else {
                        self.begin_run(good.code, Phase::Early);
                    }
                }
            } else if saved.is_ok() && had_previous_run {
                // Consume `run` durably so a second job or reboot never counts the same crash twice.
                // When `save()` failed, `run` stays on disk so the crash is not lost.
                self.remove_run_synced();
            }
        } else if saved.is_ok() && had_previous_run {
            self.remove_run_synced();
        }
        picked
    }

    /// The user opens the app that began with [`Releases::start_unseen`]. From here on this is a start as any other.
    pub fn opens(&mut self) {
        if self.seen {
            return;
        }
        self.seen = true;
        if let Some(good) = self.state.good {
            self.begin_run(good.code, Phase::Early);
        }
    }

    /// The second try of a release comes before any newer one.
    fn pick_new(&mut self) -> Option<Release> {
        while let Some(id) = self.state.tried.or(self.state.next) {
            let before = self.state.clone();
            if self.state.tried.is_none() {
                self.state.tried = self.state.next.take();
                self.state.tries = 0;
                self.state.unconfirmed = 0;
            }
            let Some(release) = self.load(id) else {
                self.state.tried = None;
                self.state.tries = 0;
                self.state.unconfirmed = 0;
                continue;
            };
            self.state.tries = self.state.tries.saturating_add(1);
            self.state.unconfirmed = self.state.unconfirmed.saturating_add(1);
            let run = self.make_run(id.code, Phase::Trying);
            // Write `run` before `state` so `self.save()` syncs both in one folder sync. If power
            // goes before `state` renames, `run` matches neither `tried` nor `good` and is ignored.
            match write_whole(&mut *self.disk, RUN, &run.encode()) {
                Ok(()) => {
                    self.run = Some(run);
                    // It has to be on the disk that this one was started, or else a bad one would be started for ever.
                    if self.save().is_ok() {
                        self.trying = Some(id);
                        self.is_new = true;
                        return Some(release);
                    }
                    self.run = None;
                }
                Err(error) => {
                    self.trouble = Some(Error::Disk(error.kind()));
                }
            }
            self.state = before;
            break;
        }
        None
    }

    fn make_run(&self, release_name: Name, phase: Phase) -> Run {
        Run {
            pid: self.start_info.pid,
            started_at: self.start_info.started_at,
            release_name,
            phase,
            engine_fatal: false,
            clean_end: false,
        }
    }

    /// Writes `releases/run` with an unsynced atomic rename so normal starts don't wait for the disk.
    fn begin_run(&mut self, release_name: Name, phase: Phase) {
        let run = self.make_run(release_name, phase);
        let bytes = run.encode();
        let _ = write_run_fast(&mut *self.disk, &bytes);
        self.run = Some(run);
    }

    /// Writes and syncs `releases/run` after a crash or state change so power loss cannot restore the old `run`.
    fn begin_run_synced(&mut self, release_name: Name, phase: Phase) {
        let run = self.make_run(release_name, phase);
        let bytes = run.encode();
        if write_whole(&mut *self.disk, RUN, &bytes).is_ok() {
            let _ = self.disk.sync_folder();
        }
        self.run = Some(run);
    }

    /// Removes `releases/run` and syncs the folder so power loss cannot resurrect a consumed crash marker.
    fn remove_run_synced(&mut self) {
        match self.disk.remove(RUN) {
            Ok(()) => {
                let _ = self.disk.sync_folder();
            }
            Err(error) if error.kind() == ErrorKind::NotFound => {
                // Already removed by `remove_litter()` during `save()`, make the removal durable.
                let _ = self.disk.sync_folder();
            }
            Err(_) => {}
        }
    }

    /// Reads a release and checks all of it again. `None` when something is damaged or gone, or when a new app build came
    /// from the store that has a newer one inside or can't run this one. Saved values were compared when it was offered.
    fn load(&self, id: Id) -> Option<Release> {
        let (name, list) = self.read_list(id).ok()??;
        if name != id.name || list.key != self.state.key || can_run(&self.inside, &list).is_err() {
            return None;
        }
        // Android verified the bundled module before opening this folder. A refresh
        // of the app's own list need not have a second copy of that module here.
        let files = if list.files == self.inside.files {
            Vec::new()
        } else {
            list.files
                .iter()
                .map(|file| self.read_file(file))
                .collect::<Option<_>>()?
        };
        Some(Release { list, files })
    }

    fn open(&self, signed: &[u8]) -> Result<(Signer, Name, List), Error> {
        open_with(
            signed,
            &self.state.key.public,
            &self.second,
            &*self.verify,
            List::for_phone,
        )
    }

    /// `None` when it's damaged or gone.
    fn read_list(&self, id: Id) -> io::Result<Option<(Name, List)>> {
        match self.disk.read(&list_file(id.name)) {
            Ok(signed) => Ok(self.open(&signed).ok().map(|(_, name, list)| (name, list))),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error),
        }
    }

    /// Shares the module that the engine is about to load, also when it came from the app.
    /// A patch checks its hash again before copying any bytes.
    pub fn keep_module(&mut self, bytes: Arc<Vec<u8>>) {
        if bytes.len() <= super::MAX_FILE as usize {
            self.module = bytes;
        }
    }

    pub(super) fn base(&self) -> Option<(Name, &[u8])> {
        let list = if self.running.to_app {
            &self.inside
        } else {
            &self.running
        };
        let [file] = list.files.as_slice() else {
            return None;
        };
        (self.module.len() == file.size as usize && !self.module.is_empty())
            .then_some((file.name, &self.module))
    }

    fn read_file(&self, file: &File) -> Option<Vec<u8>> {
        let bytes = self.disk.read(&file.name.to_string()).ok()?;
        is(file, &bytes).then_some(bytes)
    }

    /// Until [`Releases::shown`] went well, what runs may be undone, and then nothing of what it saved may be on the disk.
    /// `Saved::hold` and `Saved::let_go` do that.
    pub fn is_new(&self) -> bool {
        self.is_new
    }

    /// The number that a release is known by. After a way back it's that of the release whose code runs, because the lines of a bug, the
    /// counts and the script are about that one.
    pub fn called(&self, list: &List) -> u64 {
        match list.way_back {
            Some(back) if back.to == 0 => self.inside.number,
            Some(back) => back.to,
            None => list.number,
        }
    }

    /// Whether this phone may have a release that a server can take back.
    pub(super) fn has_release(&self) -> bool {
        self.state.good.is_some() || self.state.tried.is_some() || self.state.next.is_some()
    }

    /// Release numbers that were tried and undone on this phone.
    pub fn undone(&self) -> Vec<u64> {
        self.state.failed.iter().map(|id| id.number).collect()
    }

    /// The first screen is there, so what runs now is good. Also fine to call when there is nothing new. After an error,
    /// call it again.
    pub fn shown(&mut self) -> Result<(), Error> {
        let was_trying = self.trying.is_some() && self.state.tried == self.trying;
        if was_trying {
            self.state.shown();
        }
        self.save()?;
        if !self.safe {
            self.disk.sync_folder()?;
            self.safe = true;
        }
        self.is_new = false;
        if was_trying && let Some(good) = self.state.good {
            // Only after `state` is synced: if power went before `sync_folder`, `run` still says
            // `Trying`, which tells the next start to sync the folder before writing `saved`.
            self.begin_run(good.code, Phase::Early);
        }
        if self.ended_well {
            self.went_well()?;
        }
        Ok(())
    }

    /// This start has settled past its first ten seconds or gone to the background. Early crashes reset,
    /// and `run` moves to `Settled` so later real crashes still count toward the five-crash rollback.
    pub fn went_well(&mut self) -> Result<(), Error> {
        self.ended_well = true;
        if self.trying.is_some() && self.state.tried == self.trying {
            return Ok(());
        }
        if self.state.early_crashes > 0 {
            self.state.early_crashes = 0;
            self.save()?;
        }
        if let Some(run) = &mut self.run
            && run.phase != Phase::Settled
        {
            let mut settled = *run;
            settled.phase = Phase::Settled;
            // Sync so power loss after `went_well` cannot revert `run` back to `Early` or `Trying`.
            write_whole(&mut *self.disk, RUN, &settled.encode())?;
            self.disk.sync_folder()?;
            self.safe = true;
            *run = settled;
        }
        Ok(())
    }

    /// Records a fatal engine failure in `run` (synced) so the next start counts it even in the same process.
    pub fn failed(&mut self) {
        if let Some(run) = &mut self.run {
            let mut failed = *run;
            failed.engine_fatal = true;
            failed.clean_end = false;
            if write_whole(&mut *self.disk, RUN, &failed.encode()).is_ok() {
                let _ = self.disk.sync_folder();
                *run = failed;
            }
        }
    }

    /// Records a clean engine shutdown in `run` so the next start resets the late-crash streak.
    pub fn ended_cleanly(&mut self) {
        if let Some(run) = &mut self.run
            && !run.engine_fatal
        {
            run.clean_end = true;
            let bytes = run.encode();
            let _ = write_run_fast(&mut *self.disk, &bytes);
        }
    }

    /// Every air_asset hash referenced by `inside`, `good`, `before`, `tried` or `next`.
    /// Returns `None` if a kept list couldn't be read, so callers skip eviction rather than deleting a needed file.
    pub fn needed_air_assets(&self) -> Option<BTreeSet<Name>> {
        let mut needed: BTreeSet<Name> = self
            .inside
            .air_assets
            .values()
            .map(|asset| asset.name)
            .collect();
        for id in self.state.kept() {
            match self.read_list(id) {
                Ok(Some((_, list))) => {
                    needed.extend(list.air_assets.values().map(|asset| asset.name));
                }
                Ok(None) => {}
                Err(_) => return None,
            }
        }
        Some(needed)
    }

    /// The [saved values](List::gone) that nothing on this phone reads any more, for `Live::remove_gone`. One that another release here
    /// still has isn't among them, because that release can come back. Call it when the first screen is there.
    pub fn gone(&self) -> BTreeSet<String> {
        let mut gone = self.running.gone.clone();
        if gone.is_empty() || self.is_new {
            return BTreeSet::new();
        }
        let mut keep = |other: &List| {
            // What runs now may read them itself, by their names from before.
            if *other != self.running {
                gone.retain(|name| !other.saved.contains_key(name));
            }
        };
        keep(&self.inside);
        for id in self.state.kept() {
            match self.read_list(id) {
                Ok(Some((_, list))) => keep(&list),
                // It's damaged, so it never runs again.
                Ok(None) => {}
                Err(_) => return BTreeSet::new(),
            }
        }
        gone
    }

    /// The release that the next start would try.
    pub fn ready(&self) -> Option<Ready> {
        let id = self.state.next?;
        let (name, list) = self.read_list(id).ok()??;
        if name != id.name || list.key != self.state.key || can_run(&self.inside, &list).is_err() {
            return None;
        }
        Some(Ready {
            number: self.called(&list),
            weight: list.weight_since(self.running.number),
            data: list.data,
        })
    }

    /// How many seconds ago the newest list was made that this phone could take, when it's `now` in seconds since 1970.
    /// Only for telling the user: the phone's clock can be wrong, so nothing is ever refused because of it.
    pub fn age(&self, now: u64) -> u64 {
        now.saturating_sub(self.state.seen.max(self.inside.made_at))
    }

    /// Whether this phone would take the release with this signed list now. `preview` is the name of the preview whose channel gave it.
    /// Changes nothing.
    pub(super) fn check(&self, signed: &[u8], preview: Option<&str>) -> Result<Offer, Error> {
        let (signer, name, list) = self.open(signed)?;
        // Or a server that somebody broke into could give a preview to everybody.
        if list.preview.as_deref() != preview {
            return Err(Error::OtherPreview(list.preview));
        }
        if list.way_back.is_some() && signer != Signer::First {
            return Err(Error::Key);
        }
        accept(&self.inside, &self.running, &self.state.key, signer, &list)?;
        let id = Id {
            number: list.number,
            name,
            code: list.code(&self.inside),
        };
        // With a new key everything starts anew, because the old one may have used up the numbers.
        if signer == Signer::First {
            self.is_newer(id)
                .map_err(|why| match (why, list.way_back) {
                    // Nothing went wrong now: the phone stays on what it has.
                    (Error::Failed, Some(back)) => Error::NotFrom(back.from),
                    (why, _) => why,
                })?;
        }
        if let Some(back) = list.way_back
            && self.taken_back_by(back, id).is_empty()
        {
            return Err(Error::NotFrom(back.from));
        }
        Ok(Offer {
            id,
            signed: signed.into(),
            list,
        })
    }

    /// The releases here that this way back takes back. None when this phone never had that release, when it went back from it already,
    /// or when it would go on with the same code. The app's own code is never among them.
    fn taken_back_by(&self, back: WayBack, id: Id) -> Vec<Id> {
        let own = self.inside.code(&self.inside);
        let here = [self.state.good, self.state.tried, self.state.next];
        let mut here: Vec<Id> = here.into_iter().flatten().collect();
        here.dedup();
        here.retain(|it| {
            it.number == back.from
                && it.code != id.code
                && it.code != own
                // Another way back has this number too, such as the one for the app build before a new one came.
                && matches!(self.read_list(*it), Ok(Some((_, list))) if list.way_back.is_none())
        });
        here
    }

    /// Only the running list changes. In particular the name in `run` stays
    /// valid on either side of the rename of `state`, even during a try.
    fn refreshes(&self, id: Id, list: &List) -> bool {
        list.key == self.state.key
            && list.key == self.running.key
            && id.number > self.running.number
            && id.code == self.running.code(&self.inside)
    }

    pub(super) fn refresh(&self, offer: &Offer) -> bool {
        self.refreshes(offer.id, &offer.list)
    }

    /// Takes the signed list of a release and says which files are missing. Each goes to [`Releases::file`]. This forgets
    /// a list that was offered before, but not the files that came for it.
    pub fn offer(&mut self, signed: &[u8]) -> Result<Vec<File>, Error> {
        let offer = self.check(signed, None)?;
        Ok(self.take(offer))
    }

    pub(super) fn take(&mut self, offer: Offer) -> Vec<File> {
        let Offer { id, signed, list } = offer;
        let made_at = list.made_at;
        let refresh = self.refreshes(id, &list);
        let mut files = if refresh {
            Vec::new()
        } else {
            list.files.clone()
        };
        files.sort_unstable_by_key(|file| file.name);
        files.dedup_by_key(|file| file.name);
        // One that a cut-off download left here is as good as any: it only got its name once it was whole and synced.
        files.retain(|file| self.read_file(file).is_none());

        self.coming = Some(Coming {
            id,
            signed,
            list,
            missing: files.iter().map(|file| file.name).collect(),
            part: None,
        });
        if !refresh {
            // The date can wait for the next save, and an error is in `trouble`.
            self.state.seen = self.state.seen.max(made_at);
            let _ = self.save();
        }
        files
    }

    fn is_newer(&self, id: Id) -> Result<(), Error> {
        if self.state.is_bad(id) {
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
        Ok(())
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

    pub(super) fn app(&self) -> &str {
        &self.inside.app
    }

    /// The non-private part of a look. A bundled release has no server number.
    pub fn question(&self) -> String {
        let build = self.inside.short_name();
        let turn = self.state.key.turn;
        let runs = if self.running == self.inside {
            0
        } else {
            self.called(&self.running)
        };
        let ready = self.ready().map_or(0, |release| release.number);
        format!("{}\n{build}\n{turn}\n{runs}\n{ready}", self.app())
    }

    /// Where the server has the newest release for this phone.
    pub(super) fn list_path(&self) -> String {
        list_path(&self.inside.short_name(), self.state.key.turn)
    }

    pub(super) fn etags(&self) -> Etags {
        etags::load(
            &*self.disk,
            etags::context(&self.inside, &self.state, self.trying),
        )
    }

    pub(super) fn save_etags(&mut self, cache: &Etags) {
        etags::save(&mut *self.disk, cache);
    }

    /// Whether this signed list, which is here already, is the way back from a release.
    pub(super) fn is_way_back(&self, signed: &[u8]) -> bool {
        let list = self.open(signed);
        list.is_ok_and(|(_, _, list)| list.way_back.is_some())
    }

    /// True when `name` is the list currently running or ready for the next start (not `before`).
    pub(super) fn is_here_now(&self, name: Name) -> bool {
        self.trying
            .or(self.state.good)
            .is_some_and(|it| it.name == name)
            || self.state.next.is_some_and(|it| it.name == name)
    }

    /// How many bytes of a missing file came before, also before a restart.
    pub(super) fn begun(&mut self, file: &File) -> u64 {
        let name = part_file(file.name);
        let here = self.disk.read(&name).map_or(0, |bytes| bytes.len() as u64);
        // One that is whole, but was never checked, comes again.
        let here = if here < file.size.into() { here } else { 0 };
        if let Some(coming) = &mut self.coming {
            coming.part = Some((file.name, here));
        }
        here
    }

    /// Takes the next bytes of a file. Nothing is synced: after a loss of power they can be wrong, and then the hash of the
    /// file is too.
    pub(super) fn piece(&mut self, file: &File, at: u64, bytes: &[u8]) -> Result<(), Error> {
        let part = self.coming.as_mut().and_then(|it| it.part.as_mut());
        let (name, here) = part.ok_or(Error::NotWanted)?;
        let end = at.saturating_add(bytes.len() as u64);
        if *name != file.name || end > file.size.into() || at != *here && at != 0 {
            return Err(Error::NotWanted);
        }
        let name = part_file(file.name);
        if at == 0 {
            self.disk.create(&name)?;
        }
        // Until it's known how much of a piece got there, no other one fits.
        *here = u64::MAX;
        self.disk.append(&name, bytes)?;
        *here = end;
        Ok(())
    }

    /// Discards any partial download for `file`, such as after a broken `.gz` falls back to plain.
    pub(super) fn abandon_part(&mut self, file: &File) {
        let _ = self.disk.remove(&part_file(file.name));
        if let Some(coming) = &mut self.coming {
            coming.part = None;
        }
    }

    /// Checks a file that came in pieces.
    pub(super) fn whole(&mut self, file: &File) -> Result<(), Error> {
        let name = part_file(file.name);
        let bytes = match self.disk.read(&name) {
            Err(error) if error.kind() == ErrorKind::NotFound => Vec::new(),
            bytes => bytes?,
        };
        if bytes.len() < file.size as usize {
            let missing = self.coming.as_ref().map_or(0, |it| it.missing.len());
            return Err(Error::Missing(missing));
        }
        let result = if is(file, &bytes) {
            self.file(&bytes)
        } else {
            Err(Error::Damaged)
        };
        if !matches!(result, Err(Error::Disk(_))) {
            // What stays behind only takes up room.
            let _ = self.disk.remove(&name);
        }
        result
    }

    /// Once every file is here: from the next start on, this release runs. After an error of the disk, call it again.
    pub fn finish(&mut self) -> Result<(), Error> {
        let coming = self.coming.as_ref().ok_or(Error::NotWanted)?;
        if !coming.missing.is_empty() {
            return Err(Error::Missing(coming.missing.len()));
        }
        write_whole(&mut *self.disk, &list_file(coming.id.name), &coming.signed)?;
        // All of this goes into one write of `state`, so a phone has either the old release or the way back from it.
        let back = coming.list.way_back;
        let taken_back = back.map_or(vec![], |back| self.taken_back_by(back, coming.id));
        if self.refreshes(coming.id, &coming.list) {
            // Keep both lists until the new name is durable. Then one rename
            // advances the number and date without resetting any crash counter.
            self.disk.sync_folder()?;
            let old = self.state.clone();
            let id = coming.id;
            let trying = self.trying.is_some() && self.trying == self.state.tried;
            if trying {
                self.state.tried = Some(id);
            } else {
                self.state.good = Some(id);
            }
            self.state.next = None;
            for id in taken_back {
                self.state.take_back(id);
            }
            self.state.least = self.state.least.max(id.number);
            self.state.seen = self.state.seen.max(coming.list.made_at);
            if let Err(error) = self.save() {
                self.state = old;
                return Err(error);
            }
            if trying {
                self.trying = Some(id);
            }
            self.running = self.coming.take().expect("the offered list").list;
            return Ok(());
        }
        if coming.list.key != self.state.key {
            // In one step with `next`, so the old key counts until the first release with the new one is here. After that
            // there is no older release to go back to, so the names of the files have to be safe first.
            self.disk.sync_folder()?;
            self.state = State {
                seen: coming.list.made_at,
                ..State::new(coming.list.key.clone())
            };
        }
        // This makes the names of the files safe too. If only `state` gets there, `load` finds that they are gone.
        self.state.next = Some(coming.id);
        for id in taken_back {
            self.state.take_back(id);
        }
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

    /// Removes every file that no kept release needs. Only once `state` is safe on the disk, or else an older one could
    /// come back and miss its files.
    fn remove_litter(&mut self) -> io::Result<()> {
        let mut needed = BTreeSet::from([STATE.to_string(), etags::FILE.to_string()]);
        if self.run.is_some() {
            needed.insert(RUN.to_string());
        }
        let mut need = |name: Name, list: &List| {
            needed.insert(list_file(name));
            needed.extend(list.files.iter().map(|file| file.name.to_string()));
        };
        for id in self.state.kept() {
            // A damaged list leads to no files, and `load` won't take it either.
            if let Some((_, list)) = self.read_list(id)? {
                need(id.name, &list);
            }
        }
        if let Some(coming) = &self.coming {
            need(coming.id.name, &coming.list);
            needed.extend(coming.missing.iter().map(|name| part_file(*name)));
        }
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

fn part_file(name: Name) -> String {
    format!("{name}.part")
}

fn is(file: &File, bytes: &[u8]) -> bool {
    bytes.len() == file.size as usize && sha256(bytes) == file.name
}

/// Atomic rename without `sync` so normal starts and clean ends don't wait for the disk.
/// After a loss of power either the old `run`, the new `run`, or an unreadable file (ignored) is there.
fn write_run_fast(disk: &mut dyn Disk, bytes: &[u8]) -> io::Result<()> {
    let new = format!("{RUN}.new");
    let mut write = || {
        disk.create(&new)?;
        disk.append(&new, bytes)?;
        disk.rename(&new, RUN)
    };
    let result = write();
    if result.is_err() {
        let _ = disk.remove(&new);
    }
    result
}

/// Under this name there is either what was there before or all of `bytes`. The name itself is only safe from a loss of
/// power after `sync_folder`.
pub(super) fn write_whole(disk: &mut dyn Disk, name: &str, bytes: &[u8]) -> io::Result<()> {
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
