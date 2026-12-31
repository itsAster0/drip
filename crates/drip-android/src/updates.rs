//! The releases on this phone. The engine's thread asks which one runs and says how it goes, and the app's own code brings the next
//! one. Both can happen at once, and the download goes on when the engine has failed: a broken release must not stop its repair.

use crate::engine::lock;
use crate::values::{Say, Wants};
use drip_engine::release::{
    AirAsset, Channels, Download, Error, Facts, LastExit, List, Next, Release, Releases, Rule,
    StartInfo, Verify, is_in_by, sha256,
};
use drip_engine::saved::Since;
use std::collections::{BTreeMap, BTreeSet};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex, TryLockError};
use std::time::Duration;

/// An app that has run for so long didn't crash at its start.
const WELL: Duration = Duration::from_secs(10);
/// Default and bounds for how long a new release waits for `Updates.ready()` after its first screen.
const READY_WAIT_DEFAULT: Duration = Duration::from_secs(15);
const READY_WAIT_MIN: Duration = Duration::from_secs(1);
const READY_WAIT_MAX: Duration = Duration::from_secs(30);
/// After an error of the disk it's tried again so much later, and after a look at what the download is doing.
const AGAIN: Duration = Duration::from_secs(1);
const BUSY: Duration = Duration::from_millis(100);
/// How long an engine waits on its own thread for an ending process to release the folder lock.
pub(crate) const LOCK_WAIT: Duration = Duration::from_secs(2);

/// What `drip release` put into the app, and where the ones from the network are kept.
pub struct Inside {
    pub folder: PathBuf,
    pub module: Vec<u8>,
    pub list: Vec<u8>,
    /// The public half of the second key.
    pub second: Vec<u8>,
    pub verify: Box<Verify>,
    pub start: StartInfo,
}

struct Updates {
    releases: Releases,
    /// The look for an update that counts, with its number. An older one that is still on its way does nothing.
    look: Option<(i64, Download)>,
}

/// `None` when they can't be read.
type Held = Arc<Mutex<Option<Updates>>>;

/// The releases of each folder, since the first start of an engine. Only tests have more than one folder.
static ALL: Mutex<BTreeMap<PathBuf, Held>> = Mutex::new(BTreeMap::new());

fn find(folder: &Path) -> Held {
    let mut all = lock(&ALL);
    all.entry(folder.into()).or_default().clone()
}

const NOBODY: &str = "no engine has started with these releases";

/// What an engine runs, and how that goes.
pub struct Running {
    updates: Held,
    number: u64,
    made_for: String,
    data: String,
    is_new: bool,
    undone: Vec<u64>,
    step: Step,
    /// When the user opened the app. `None` while it only works for a job.
    opened: Option<Duration>,
    /// The start is known to have ended well.
    well: bool,
    /// When something that went wrong is tried again.
    again: Duration,
    /// Whether the running module calls `Updates.ready()`.
    waits_ready: bool,
    /// Whether `Updates.ready()` was called in this run.
    ready_called: bool,
    /// Maximum wait after first paint before promoting a release that uses `Updates.ready()`.
    ready_wait: Duration,
    ready_wait_set: bool,
    /// Pictures shipped over the air for the running release.
    air_assets: BTreeMap<String, AirAsset>,
    trouble: String,
}

/// What runs, unless the folder with the releases can't be used, then its module, and what its list says about saved values.
pub type Started = (Option<Running>, Arc<Vec<u8>>, Since);

/// What the store of saved values has to know about the release that runs.
fn since(list: &List, number: u64) -> Since {
    Since {
        release: number,
        is_new: false,
        names: list.saved.keys().cloned().collect(),
        restore: list.restore.clone(),
    }
}

/// How far the first screen is.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Step {
    Nothing,
    /// The renderer has it.
    Given,
    /// First screen is painted; holding `saved` until `Updates.ready()` or `ready_wait` elapses.
    DrawnWait {
        since: Duration,
    },
    /// The user sees it (and `Updates.ready()` arrived or elapsed, if used).
    Drawn,
    /// And it's on the disk that the release is good.
    Good,
}

impl Running {
    /// Picks what runs, and gives its module and what its list says about saved values. No other engine may still work with this folder.
    /// Without a `screen`, how it goes says nothing about the release until [`Running::opens`].
    pub fn start(
        inside: Inside,
        screen: bool,
        say: &mut dyn FnMut(&Say),
    ) -> Result<Started, String> {
        Self::start_with_wait(inside, screen, LOCK_WAIT, say)
    }

    fn start_with_wait(
        inside: Inside,
        screen: bool,
        wait: Duration,
        say: &mut dyn FnMut(&Say),
    ) -> Result<Started, String> {
        let list = List::for_phone(&inside.list);
        let list = list.map_err(|why| format!("the list in the app: {why}"))?;
        if list.to_app {
            return Err("the list in the app can't be back to the app".into());
        }
        // If the two don't belong together, nothing that the list promises is sure. Only what runs has to be looked at, because
        // this takes longer than anything else in a start.
        let name = match &list.files[..] {
            [file] => Some(file.name),
            _ => None,
        };
        let belongs = |module: &[u8]| {
            let same = name == Some(sha256(module));
            same.then_some(())
                .ok_or("the module in the app isn't the one of its list")
        };
        let (mut number, mut made_for) = (list.number, list.short_name());
        let mut data = list.data.clone();
        let mut air_assets = list.air_assets.clone();
        let mut since = since(&list, number);
        let updates = find(&inside.folder);
        let mut held = lock(&updates);
        // A download that is on its way is over. The next look goes on where it was.
        *held = None;
        let started = Releases::start_with_info(
            &inside.folder,
            list,
            inside.second,
            inside.verify,
            screen,
            wait,
            inside.start,
        );
        let (mut releases, release) = match started {
            Ok(started) => started,
            Err(Error::Disk(ErrorKind::WouldBlock)) => {
                // Never fall back to the older module inside the app while another process holds the releases folder.
                return Err("the releases folder is in use by another process".into());
            }
            Err(why) => {
                say(&Say::Trouble(&format!("the releases: {why}")));
                if !air_assets.is_empty() {
                    say(&Say::AirAssets(&air_assets));
                }
                belongs(&inside.module)?;
                return Ok((None, inside.module.into(), since));
            }
        };
        if let Some(why) = releases.trouble() {
            say(&Say::Trouble(&format!("the releases: {why}")));
        }
        let mut newer = None;
        if let Some(Release { list, files }) = release {
            number = releases.called(&list);
            since = self::since(&list, number);
            data = list.data;
            made_for = list.made_for;
            air_assets = list.air_assets;
            if !list.to_app && (list.files.is_empty() || !files.is_empty()) {
                newer = Some(files);
            }
        }
        let mut modules = match newer {
            Some(files) => files,
            None => {
                belongs(&inside.module)?;
                vec![inside.module]
            }
        };
        let module = modules.pop().filter(|_| modules.is_empty()).map(Arc::new);
        if let Some(module) = &module {
            // Before a look can begin, or it would find no base for a patch.
            releases.keep_module(module.clone());
        }
        let is_new = releases.is_new();
        since.is_new = is_new;
        let undone = releases.undone();
        *held = Some(Updates {
            releases,
            look: None,
        });
        drop(held);
        let running = Running {
            updates,
            number,
            made_for,
            data,
            is_new,
            undone,
            step: Step::Nothing,
            opened: screen.then_some(Duration::ZERO),
            well: false,
            again: Duration::ZERO,
            waits_ready: false,
            ready_called: false,
            ready_wait: READY_WAIT_DEFAULT,
            ready_wait_set: false,
            air_assets,
            trouble: String::new(),
        };
        running.tell(say);
        if !running.air_assets.is_empty() {
            say(&Say::AirAssets(&running.air_assets));
        }
        let module = module.ok_or_else(|| format!("release {number} hasn't one module"))?;
        Ok((Some(running), module, since))
    }

    /// Such as `3-1f0c`, as `drip release` calls its file with the lines.
    pub fn name(&self) -> String {
        format!("{}-{}", self.number, self.made_for)
    }

    /// Declared pixel sizes for the running release's over-the-air pictures, so `image` reserves its box before arrival.
    pub fn air_sizes(&self) -> BTreeMap<String, [i32; 2]> {
        self.air_assets
            .iter()
            .map(|(path, asset)| (path.clone(), [asset.width as i32, asset.height as i32]))
            .collect()
    }

    fn tell(&self, say: &mut dyn FnMut(&Say)) {
        say(&Say::Release {
            number: self.number,
            made_for: &self.made_for,
            data: &self.data,
            is_new: self.is_new,
            undone: &self.undone,
        });
    }

    /// Nobody has seen it, so what it saves may still go.
    pub fn is_unsure(&self) -> bool {
        self.is_new && self.step != Step::Good
    }

    /// Whether another release waits for the next start.
    pub fn has_ready(&self) -> bool {
        let held = lock(&self.updates);
        held.as_ref()
            .is_some_and(|it| it.releases.ready().is_some())
    }

    /// The user opens the app, `now` after a start for a job.
    pub fn opens(&mut self, now: Duration) {
        if self.opened.is_none() {
            self.opened = Some(now);
            if let Some(updates) = lock(&self.updates).as_mut() {
                updates.releases.opens();
            }
        }
    }

    /// The renderer has the first screen. It says when the user can see it.
    pub fn given(&mut self, say: &mut dyn FnMut(&Say)) {
        if self.step == Step::Nothing {
            self.step = Step::Given;
            say(&Say::First);
        }
    }

    /// Tells whether the loaded module calls `Updates.ready()`.
    pub fn set_waits_ready(&mut self, waits: bool) {
        self.waits_ready = waits;
    }

    /// Sets `ready_wait` from the first `Updates.setup(..)` call, clamped to 1..=30 seconds.
    pub fn set_ready_wait(&mut self, wait: Duration) {
        if !self.ready_wait_set {
            self.ready_wait_set = true;
            self.ready_wait = wait.clamp(READY_WAIT_MIN, READY_WAIT_MAX);
        }
    }

    /// Records that the script called `Updates.ready()`.
    pub fn mark_ready(&mut self) {
        self.ready_called = true;
        if matches!(self.step, Step::DrawnWait { .. }) {
            self.step = Step::Drawn;
        }
    }

    /// Whether a new release is currently waiting for `Updates.ready()` after its first screen.
    pub fn waiting_for_ready(&self) -> bool {
        matches!(self.step, Step::DrawnWait { .. })
    }

    /// Promotes a release that has painted its first screen right away, such as when leaving cleanly without a bug.
    pub fn promote_now(&mut self, say: &mut dyn FnMut(&Say)) -> Option<BTreeSet<String>> {
        if !matches!(self.step, Step::DrawnWait { .. } | Step::Drawn) {
            return None;
        }
        let mut held = lock(&self.updates);
        let releases = &mut held.as_mut()?.releases;
        let done = releases.shown();
        let mut keep_air = None;
        let gone = if done.is_ok() {
            let gone = releases.gone();
            keep_air = releases.needed_air_assets();
            self.undone = releases.undone();
            self.step = Step::Good;
            Some(gone)
        } else {
            None
        };
        drop(held);
        if let Err(why) = done {
            self.complain(&why, say);
        }
        if gone.is_some() {
            self.is_new = false;
            self.tell(say);
            if let Some(keep) = keep_air {
                say(&Say::KeepAirAssets(&keep));
            }
        }
        gone
    }

    pub fn drawn(&mut self, now: Duration) {
        if self.step == Step::Given {
            if self.is_new && self.waits_ready && !self.ready_called {
                self.step = Step::DrawnWait { since: now };
            } else {
                self.step = Step::Drawn;
            }
        }
    }

    /// Does what is due, `now` after the start. When the release has become good, this gives the saved values that may leave the phone.
    pub fn works(&mut self, now: Duration, say: &mut dyn FnMut(&Say)) -> Option<BTreeSet<String>> {
        if let Step::DrawnWait { since } = self.step
            && now >= since + self.ready_wait
        {
            // Promote on timeout when no script bug occurred so offline use does not roll back a working release.
            self.step = Step::Drawn;
        }
        let is_well = now >= self.opened? + WELL && !self.well;
        if now < self.again || self.step != Step::Drawn && !is_well {
            return None;
        }
        let mut held = match self.updates.try_lock() {
            Ok(held) => held,
            Err(TryLockError::Poisoned(held)) => held.into_inner(),
            // A file that has come is being checked, and no frame may wait for that.
            Err(TryLockError::WouldBlock) => {
                self.again = now + BUSY;
                return None;
            }
        };
        let releases = &mut held.as_mut()?.releases;
        let mut done = Ok(());
        let mut gone = None;
        let mut keep_air = None;
        if self.step == Step::Drawn {
            done = releases.shown();
            if done.is_ok() {
                gone = Some(releases.gone());
                keep_air = releases.needed_air_assets();
                self.undone = releases.undone();
                self.step = Step::Good;
            }
        }
        if done.is_ok() && is_well {
            done = releases.went_well();
            self.well = done.is_ok();
        }
        drop(held);
        if let Err(why) = done {
            self.again = now + AGAIN;
            self.complain(&why, say);
        }
        if gone.is_some() {
            self.is_new = false;
            self.tell(say);
            if let Some(keep) = keep_air {
                say(&Say::KeepAirAssets(&keep));
            }
        }
        gone
    }

    /// How long nothing is due. `None` is for ever.
    pub fn rests(&self, now: Duration) -> Option<Duration> {
        let opened = self.opened?;
        let due = match self.step {
            Step::Drawn => self.again,
            Step::DrawnWait { since } => {
                let wait_due = since + self.ready_wait;
                if !self.well {
                    wait_due.min(self.again.max(opened + WELL))
                } else {
                    wait_due
                }
            }
            _ if !self.well => self.again.max(opened + WELL),
            _ => return None,
        };
        Some(due.saturating_sub(now))
    }

    /// The app can't be seen any more, or the user has left it. So this start was no crash, whatever happens from here on.
    pub fn went_well(&mut self, say: &mut dyn FnMut(&Say)) {
        if self.well || self.opened.is_none() {
            return;
        }
        let ended = lock(&self.updates)
            .as_mut()
            .map(|it| it.releases.went_well());
        match ended {
            Some(Err(why)) => self.complain(&why, say),
            _ => self.well = true,
        }
    }

    /// The engine is over without a mistake. One that closes itself before it has shown anything is as bad as one that crashes.
    pub fn ended(&mut self, say: &mut dyn FnMut(&Say)) {
        if self.opened.is_none() {
            return;
        }
        if self.step == Step::Nothing {
            self.failed();
            return;
        }
        if !self.is_new || self.step == Step::Good {
            self.went_well(say);
        }
        if let Some(updates) = lock(&self.updates).as_mut() {
            updates.releases.ended_cleanly();
        }
    }

    /// The engine ended with a fatal error. Marks `releases/run` so the next start counts it even in the same process.
    pub fn failed(&mut self) {
        if self.opened.is_none() {
            return;
        }
        if let Some(updates) = lock(&self.updates).as_mut() {
            updates.releases.failed();
        }
    }

    /// The same trouble comes again each time that it's tried, and is said once.
    fn complain(&mut self, why: &Error, say: &mut dyn FnMut(&Say)) {
        let why = format!("release {}: {why}", self.number);
        if why != self.trouble {
            say(&Say::Trouble(&why));
            self.trouble = why;
        }
    }
}

/// The processor kind that this library was compiled for.
fn current_cpu() -> &'static str {
    #[cfg(target_arch = "aarch64")]
    {
        "arm64"
    }
    #[cfg(target_arch = "arm")]
    {
        "arm32"
    }
    #[cfg(any(target_arch = "x86_64", target_arch = "x86"))]
    {
        "x86"
    }
    #[cfg(not(any(
        target_arch = "aarch64",
        target_arch = "arm",
        target_arch = "x86_64",
        target_arch = "x86"
    )))]
    {
        ""
    }
}

/// Decodes the 13-byte process start info from Kotlin (`Updates.startInfo`).
pub fn start_info(bytes: &[u8]) -> Result<StartInfo, String> {
    let bytes: &[u8; 13] = bytes
        .try_into()
        .map_err(|_| "start info without thirteen bytes".to_string())?;
    let pid = u32::from_le_bytes(bytes[0..4].try_into().expect("4 bytes"));
    let started_at = u64::from_le_bytes(bytes[4..12].try_into().expect("8 bytes"));
    let last_exit = match bytes[12] {
        0 => LastExit::Unknown,
        1 => LastExit::Clean,
        2 => LastExit::Crash,
        _ => return Err("unknown exit kind".into()),
    };
    Ok(StartInfo {
        pid,
        started_at,
        last_exit,
    })
}

/// What `Channels.kt` gives: own channel, joined channel, chance number, and the phone's six local facts
/// (android major version, app language, cpu, maker, model, local group), each on a line. No bytes are an app without channels.
pub fn channels(bytes: &[u8]) -> Result<Option<Channels>, String> {
    if bytes.is_empty() {
        return Ok(None);
    }
    let text = str::from_utf8(bytes).map_err(|_| "channels that aren't text")?;
    let lines: Vec<&str> = text.split('\n').collect();
    let [
        own,
        joined,
        chance,
        android,
        language,
        cpu,
        maker,
        model,
        group,
    ] = lines[..]
    else {
        return Err("channels without nine lines".into());
    };
    let cpu = if cpu.is_empty() { current_cpu() } else { cpu };
    let group = group.trim().to_ascii_lowercase();
    let group = if drip_engine::release::is_group(&group) {
        group
    } else {
        String::new()
    };
    Ok(Some(Channels {
        own: own.into(),
        joined: Some(joined.into())
            .filter(|it: &String| !it.is_empty() && drip_engine::release::is_channel(it)),
        chance: chance.into(),
        facts: Facts {
            android: android.parse().unwrap_or(0),
            language: language.into(),
            cpu: cpu.into(),
            maker: maker.into(),
            model: model.into(),
            group,
        },
    }))
}

/// Like a release, but the plugin supplies a stable key in place of a release number.
pub fn fits(lines: &[u8], key: &[u8], share: i32, rule: &[u8]) -> bool {
    let (Ok(Some(phone)), Some(rule)) = (channels(lines), Rule::parse_wire(rule)) else {
        return false;
    };
    rule.fits(&phone.facts)
        && match share {
            100 => true,
            1..=99 => is_in_by(&phone.chance, key, share as u8),
            _ => false,
        }
}

/// Begins to look for an update, and gives its number and the first thing to ask for.
pub fn look(folder: &Path, channels: Option<&Channels>) -> Result<(i64, Wants), String> {
    static LAST: AtomicI64 = AtomicI64::new(0);
    let updates = find(folder);
    let mut held = lock(&updates);
    let updates = held.as_mut().ok_or(NOBODY)?;
    let number = LAST.fetch_add(1, Ordering::Relaxed) + 1;
    let (download, want) = Download::new(&updates.releases, channels);
    updates.look = Some((number, download));
    Ok((
        number,
        Wants::Get {
            want,
            loaded: 0,
            total: 0,
        },
    ))
}

/// Does something with the look that has this number. After a mistake it's over.
fn with<T>(
    folder: &Path,
    look: i64,
    work: impl FnOnce(&mut Download, &mut Releases) -> Result<T, Error>,
) -> Result<T, String> {
    let updates = find(folder);
    let mut held = lock(&updates);
    let updates = held.as_mut().ok_or(NOBODY)?;
    let current = updates.look.take_if(|it| it.0 == look);
    let (_, mut download) = current.ok_or("another start or another look has ended this one")?;
    let done = work(&mut download, &mut updates.releases).map_err(|why| why.to_string())?;
    updates.look = Some((look, download));
    Ok(done)
}

/// Some of the bytes, as [`Download::piece`] takes them.
pub fn piece(folder: &Path, look: i64, at: u64, bytes: &[u8]) -> Result<(), String> {
    with(folder, look, |download, releases| {
        download.piece(releases, at, bytes)
    })
}

/// Status codes passed to [`came`]: missing (`0`), full body (`1`), or `304 Not Modified` (`2`).
pub const MISSING: i32 = 0;
pub const BODY: i32 = 1;
pub const UNCHANGED: i32 = 2;

/// The server has sent all of them (`BODY`), hasn't what was asked for (`MISSING`), or said `304 Not Modified` (`UNCHANGED`).
/// Gives what to ask for next. Without a look, which is 0, it only says what waits for the next start.
pub fn came(folder: &Path, look: i64, status: i32, etag: Option<&str>) -> Result<Wants, String> {
    if look == 0 {
        let updates = find(folder);
        let held = lock(&updates);
        let ready = held.as_ref().and_then(|it| it.releases.ready());
        return Ok(ready.map_or(Wants::Nothing, Wants::Ready));
    }
    with(folder, look, |download, releases| {
        let next = match status {
            MISSING => download.missing(releases)?,
            BODY => download.ended(releases, etag)?,
            UNCHANGED => download.unchanged(releases)?,
            _ => return Err(Error::NotWanted),
        };
        Ok(match next {
            Next::Get(want) => {
                let (loaded, total) = download.progress();
                Wants::Get {
                    want,
                    loaded,
                    total,
                }
            }
            Next::Ready => releases.ready().map_or(Wants::Nothing, Wants::Ready),
            Next::Nothing => Wants::Nothing,
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Plugins;
    use crate::app::jobs::tests::MORE;
    use crate::app::tests::{Test, module_with};
    use crate::engine::{Came, Inbox, Phone, Runs, run};
    use crate::values::tests::job as job_news;
    use drip_engine::layout::Measure;
    use drip_engine::release::{File, Key, Type, Want, join, list_path};
    use drip_engine::saved::{Folders, Opened, ToyVault, Vault};
    use drip_engine::window::Window;
    use std::fs;
    use std::sync::mpsc::{Receiver, Sender, channel};

    /// Says whether the phone's secure store works now.
    type Seals = Arc<Mutex<Box<dyn FnMut() -> bool + Send>>>;

    struct TestVault(ToyVault, Seals);

    impl Vault for TestVault {
        fn seal(&mut self, value: &[u8]) -> Option<Vec<u8>> {
            let works = lock(&self.1)();
            works.then(|| self.0.seal(value)).flatten()
        }

        fn open(&mut self, sealed: &[u8]) -> Opened {
            self.0.open(sealed)
        }
    }

    /// A phone with one app. Its files go when the test is over.
    struct Place(PathBuf, Seals);

    impl Drop for Place {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    /// Stands for ECDSA.
    fn sign(list: &[u8]) -> Vec<u8> {
        sha256(list).0.into()
    }

    /// A module with its list. All are for the same builds.
    struct Made(List, Vec<u8>);

    fn release(number: u64, text: &str) -> Made {
        let module = module_with(text, MORE);
        let mut list = List {
            app: "in.example".into(),
            number,
            key: Key {
                turn: 0,
                public: b"first".into(),
            },
            files: vec![File {
                name: sha256(&module),
                size: module.len() as u32,
            }],
            ..List::default()
        };
        list.made_for = list.short_name();
        Made(list, module)
    }

    /// Tells what is on the screen after each block, and what the engine says.
    struct Hears {
        test: Test,
        shown: Sender<String>,
        inbox: Arc<Inbox>,
        /// Whether the user ever sees the first screen.
        draws: bool,
    }

    impl Measure for Hears {
        fn measure(&mut self, questions: &[u8]) -> Vec<u8> {
            self.test.measure(questions)
        }
    }

    impl Phone for Hears {
        fn present(&mut self, block: &[u8]) -> Result<(), String> {
            self.test.present(block)?;
            let _ = self.shown.send(self.test.window.screen.to_string());
            Ok(())
        }

        fn say(&mut self, say: &Say) {
            if matches!(say, Say::First) && self.draws {
                self.inbox.send(Came::News(vec![8]));
            }
            let told = match say {
                Say::Release { is_new: false, .. } => "good".into(),
                Say::Left => "left".into(),
                Say::Restart => "restart".into(),
                Say::Call { call, effect, .. } => format!("call {call} {effect}"),
                _ => String::new(),
            };
            if !told.is_empty() {
                let _ = self.shown.send(told);
            }
            self.test.say(say);
        }
    }

    struct Closes<'a>(&'a Inbox);

    impl Drop for Closes<'_> {
        fn drop(&mut self) {
            self.0.close();
        }
    }

    impl Place {
        fn new(name: &str) -> Self {
            let name = format!("drip-updates-{name}-{}", std::process::id());
            let folder = std::env::temp_dir().join(name);
            let _ = fs::remove_dir_all(&folder);
            Place(folder, Arc::new(Mutex::new(Box::new(|| true))))
        }

        fn releases(&self) -> PathBuf {
            self.0.join("releases")
        }

        fn inside(&self, app: &Made) -> Inside {
            Inside {
                folder: self.releases(),
                module: app.1.clone(),
                list: app.0.encode().unwrap(),
                second: b"second".into(),
                verify: Box::new(|key, list, signature| key == b"first" && sign(list) == signature),
                start: StartInfo::default(),
            }
        }

        /// Starts the app and closes it after `acts`. Gives how it ended and what it said.
        fn runs(
            &self,
            app: &Made,
            draws: bool,
            acts: impl FnOnce(&Inbox, &Receiver<String>),
        ) -> (Result<(), String>, Test) {
            self.starts(app, draws, vec![Came::Event(Window::begins())], acts)
        }

        /// The same, with what the engine finds when it begins. With a job first, it has no screen.
        fn starts(
            &self,
            app: &Made,
            draws: bool,
            first: Vec<Came>,
            acts: impl FnOnce(&Inbox, &Receiver<String>),
        ) -> (Result<(), String>, Test) {
            let screen = matches!(first[..], [Came::Event(_), ..]);
            let (shown, screens) = channel();
            let inbox = Arc::new(Inbox::default());
            let phone = Hears {
                test: Test::default(),
                shown,
                inbox: inbox.clone(),
                draws,
            };
            for came in first {
                inbox.send(came);
            }
            let files = self.0.join("saved");
            std::thread::scope(|scope| {
                let engine = scope.spawn(|| {
                    // It goes with the engine, so `acts` hears at once when that has ended.
                    let mut phone = phone;
                    let folders = Folders::one(&files);
                    let runs = Runs::Releases(self.inside(app));
                    let vault = TestVault(ToyVault::default(), self.1.clone());
                    let ended = run(
                        &inbox,
                        runs,
                        screen,
                        &folders,
                        vault,
                        Plugins::new,
                        &mut phone,
                    );
                    (ended, phone.test)
                });
                // Also when `acts` finds a mistake, or else the engine would go on for ever.
                let closes = Closes(&inbox);
                acts(&inbox, &screens);
                drop(closes);
                engine.join().unwrap()
            })
        }

        /// The same, until its first screen is good.
        fn shows(&self, app: &Made, text: &str) {
            let (ended, test) = self.runs(app, true, |_, screens| {
                sees(screens, text);
                sees(screens, "good");
            });
            assert_eq!((ended, test.troubles), (Ok(()), vec![]), "{text}");
        }

        /// Brings a release to the phone, as the app's own code does.
        fn brings(&self, new: &Made) -> Result<Wants, String> {
            let bytes = new.0.encode().unwrap();
            let bytes = join(&sign(&bytes), &bytes);
            let (look, mut wants) = look(&self.releases(), None)?;
            let mut asked = vec![];
            while let Wants::Get {
                want: Want { path, from, .. },
                ..
            } = &wants
            {
                let is_list = *path == list_path(&new.0.made_for, 0);
                let all = if is_list { &bytes } else { &new.1 };
                // In two pieces, and the first of them again.
                let from = *from as usize;
                let half = from + (all.len() - from) / 2;
                piece(&self.releases(), look, from as u64, &all[from..half])?;
                piece(&self.releases(), look, half as u64, &all[half..])?;
                asked.push(path.clone());
                wants = came(&self.releases(), look, BODY, None)?;
            }
            Ok(wants)
        }

        fn brings_ready(&self, new: &Made) -> drip_engine::release::Ready {
            match self.brings(new) {
                Ok(Wants::Ready(ready)) => ready,
                other => panic!("expected Ready, got {other:?}"),
            }
        }
    }

    fn sees(screens: &Receiver<String>, text: &str) {
        let mut last = String::new();
        while !last.contains(text) {
            let next = screens.recv_timeout(Duration::from_secs(20));
            last = next.unwrap_or_else(|_| panic!("no \"{text}\" but {last}"));
        }
    }

    #[test]
    fn plugins_match_the_same_local_facts_and_chance() {
        let facts = b"main\n\n0f3c\n14\nhi\narm64\nAcme\nPixel 8\nqa";
        let key = b"switch\0name";
        let rule = b"android 12.., language hi, group qa";
        assert!(fits(facts, key, 100, rule));
        assert!(!fits(facts, key, 100, b"group staff"));
        assert!(!fits(facts, key, 100, b"android 15.."));
        assert!(!fits(facts, key, 100, b"unknown hi"));
        assert!(!fits(facts, key, 100, b"\xff"));
        assert!(!fits(facts, key, 101, b""));
        assert!(!fits(facts, key, 0, b""));
        assert!(!fits(b"", key, 100, b""));
        let missing = b"main\n\n\n14\nhi\narm64\nAcme\nPixel 8\nqa";
        assert!(!fits(missing, key, 99, b""));
        assert!(fits(missing, key, 100, rule));
        for name in [key.as_slice(), b"switch\0other"] {
            let hash = sha256(&[b"0f3c", name].concat()).0;
            let bucket = u64::from_le_bytes(hash[..8].try_into().unwrap()) % 100;
            for share in 0..=100 {
                assert_eq!(fits(facts, name, share, rule), bucket < share as u64);
            }
        }
    }

    #[test]
    fn channels_come_as_nine_lines_with_local_group() {
        assert_eq!(channels(b""), Ok(None));
        let read = |text: &str| channels(text.as_bytes()).map(Option::unwrap);
        let all = read("main\nbeta\n0f3c\n14\nhi\narm64\nAcme\nPixel 8\nQA").unwrap();
        assert_eq!(all.joined.as_deref(), Some("beta"));
        assert_eq!((&*all.own, &*all.chance), ("main", &b"0f3c"[..]));
        assert_eq!(all.facts.android, 14);
        assert_eq!(all.facts.language, "hi");
        assert_eq!(all.facts.cpu, "arm64");
        assert_eq!(all.facts.maker, "Acme");
        assert_eq!(all.facts.model, "Pixel 8");
        assert_eq!(all.facts.group, "qa");
        let preview =
            read("main\npreview/login-fix\n0f3c\n14\nhi\narm64\nAcme\nPixel 8\n").unwrap();
        assert_eq!(preview.joined.as_deref(), Some("preview/login-fix"));
        assert_eq!(preview.facts.group, "");
        // Invalid joined channel or invalid group name is ignored safely.
        let bad_names =
            read("main\npreview/../x\n0f3c\n14\nhi\narm64\nAcme\nPixel 8\na/b").unwrap();
        assert_eq!(bad_names.joined, None);
        assert_eq!(bad_names.facts.group, "");
        let bare = read("main\n\n\n\n\n\n\n\n").unwrap();
        assert_eq!((bare.joined, bare.chance), (None, vec![]));
        assert_eq!(bare.facts.cpu, current_cpu());
        assert_eq!(bare.facts.group, "");
        for bad in [
            "main",
            "main\nbeta",
            "main\nbeta\n0f3c",
            "main\nbeta\n0f3c\n14\nhi\narm64\nAcme\nPixel 8",
            "a\nb\nc\nd\ne\nf\ng\nh\ni\nj",
        ] {
            assert!(read(bad).is_err(), "{bad}");
        }

        // The share isn't there, and the list is.
        let place = Place::new("channels");
        let app = release(1, COUNTS);
        place.shows(&app, "one 0");
        let (number, wants) = look(&place.releases(), Some(&all)).unwrap();
        let path = |wants: &Wants| match wants {
            Wants::Get { want, .. } => (want.path.clone(), want.spare),
            other => panic!("{other:?}"),
        };
        let short = &app.0.made_for;
        let at = |list: &str| format!("in.example/{list}").replace('S', short);
        assert_eq!(path(&wants), (at("beta/S/0.next"), true));
        let next = |there| {
            came(
                &place.releases(),
                number,
                if there { BODY } else { MISSING },
                None,
            )
            .unwrap()
        };
        assert_eq!(path(&next(false)), (at("beta/S/0.list"), true));
        assert_eq!(path(&next(false)), (at("main/S/0.next"), true));
        assert_eq!(path(&next(false)), (at("main/S/0.list"), false));
        assert_eq!(next(false), Wants::Nothing);
    }

    const COUNTS: &str = r#"
        saved visits = 0
        on App.background { visits += 1 }
        screen Home() { text("one {visits}") }
        fn main() { open(Home()) }
    "#;

    /// It adds ten before it shows anything.
    const ADDS: &str = r#"
        saved visits = 0
        screen Home() { text("two {visits}") }
        fn main() {
          visits += 10
          wait(1ms)
          open(Home())
        }
    "#;

    #[test]
    fn a_new_release_keeps_nothing_until_its_first_screen_was_seen() {
        let place = Place::new("holds");
        let app = release(1, COUNTS);
        let (ended, test) = place.runs(&app, true, |inbox, screens| {
            sees(screens, "one 0");
            sees(screens, "good");
            inbox.send(Came::News(vec![3]));
            sees(screens, "one 1");
            let ready = place.brings_ready(&release(2, ADDS));
            assert_eq!(ready.number, 2);
            // It's here now and waiting, so looking again still says Ready without taking an older one.
            assert_eq!(
                place.brings(&release(2, ADDS)),
                Ok(Wants::Ready(ready.clone()))
            );
            assert_eq!(place.brings(&app), Ok(Wants::Ready(ready.clone())));
            assert_eq!(
                came(&place.releases(), 0, BODY, None),
                Ok(Wants::Ready(ready))
            );
        });
        assert_eq!((ended, test.troubles), (Ok(()), vec![]));
        assert_eq!(test.releases, [(1, false); 2], "nothing is new about it");
        assert_eq!(test.firsts, 1);
        // The user never sees what the renderer got, so nobody may find what it saved.
        let (ended, test) = place.runs(&app, false, |inbox, screens| {
            sees(screens, "two 11");
            inbox.send(Came::News(vec![3]));
        });
        assert_eq!((ended, test.releases), (Ok(()), vec![(2, true)]));
        let (ended, test) = place.runs(&app, true, |_, screens| {
            sees(screens, "two 11");
            sees(screens, "good");
            assert_eq!(place.brings(&release(2, ADDS)), Ok(Wants::Nothing));
            assert_eq!(place.brings(&app), Ok(Wants::Nothing));
        });
        assert_eq!(ended, Ok(()));
        assert_eq!(test.releases, [(2, true), (2, false)]);
        place.shows(&app, "two 21");
    }

    #[test]
    fn nothing_without_a_signature_gets_in() {
        let place = Place::new("edit");
        let app = release(1, COUNTS);
        let (ended, test) = place.runs(&app, true, |inbox, screens| {
            sees(screens, "good");
            inbox.send(Came::News([&[9], &release(2, ADDS).1[..]].concat()));
            inbox.send(Came::News(vec![3]));
            sees(screens, "one 1");
        });
        assert_eq!(ended, Ok(()));
        assert_eq!(test.troubles, ["an app with updates takes no edit"]);
    }

    #[test]
    fn an_empty_screen_that_loads_may_have_a_bug_elsewhere() {
        let app = release(1, COUNTS);
        let elsewhere = r#"
            state all: [int] = []
            state name = ""
            on every(10ms) { log("{all[3]}") }
            on every(50ms) { name = "there" }
            screen Home() { if name != "" { text(name) } }
            fn main() { open(Home()) }
        "#;
        let first = r#"
            state none: [int] = []
            state bad = none[3]
            state name = ""
            screen Home() { if name != "" { text("{name} {bad}") } }
            fn main() {
              open(Home())
              wait(50ms)
              name = "there"
            }
        "#;
        // `main` still goes on when the view has its bug, and fills it.
        let view = r#"
            state all: [int] = []
            screen Home() { text("there {all[0]}") }
            fn main() {
              open(Home())
              wait(50ms)
              all = [7]
            }
        "#;
        for (at, code) in [elsewhere, first, view].into_iter().enumerate() {
            let place = Place::new(&format!("loads{at}"));
            place.shows(&app, "one 0");
            place.brings_ready(&release(2, code));
            let (ended, test) = place.runs(&app, true, |_, screens| sees(screens, "there"));
            assert_eq!(ended, Ok(()), "{at}: {:?}", test.troubles);
            assert!(
                test.troubles.iter().any(|it| it.starts_with("bug ")),
                "{at}"
            );
        }
    }

    #[test]
    fn one_that_shows_nothing_is_undone_by_itself() {
        let place = Place::new("blank");
        let app = release(1, COUNTS);
        place.shows(&app, "one 0");
        let bug = r#"
            state all: [int] = []
            screen Home() { text("{all.len}") }
            fn main() { if all[3] > 0 { open(Home()) } }
        "#;
        // A bug before the screen or in it, one that opens none, and one that the engine refuses. None of them may come again.
        let ends = "screen Home() { text(\"\") }\nfn main() { wait(1ms) }";
        let empty = r#"
            state all: [int] = []
            screen Home() { text("{all[3]}") }
            fn main() { open(Home()) }
        "#;
        let bug_with_every = r#"
            saved taps = 0
            state all: [int] = []
            on every(10s) { taps += 0 }
            screen Home() { text("{all.len}") }
            fn main() {
              taps += 100
              wait(1ms)
              if all[3] > 0 { open(Home()) }
            }
        "#;
        let mut refused = release(6, "fn main() {}");
        refused.1 = b"nothing".into();
        refused.0.files[0] = File {
            name: sha256(&refused.1),
            size: 7,
        };
        let mut seen_undone = Vec::new();
        for (bad, why) in [
            (release(2, bug), "no screen after a bug"),
            (release(3, ends), ""),
            (release(4, empty), "no screen after a bug"),
            (release(5, bug_with_every), "no screen after a bug"),
            (refused, "refused"),
        ] {
            let number = bad.0.number;
            assert_eq!(place.brings_ready(&bad).number, number);
            for _ in 0..2 {
                let (ended, test) = place.runs(&app, true, |_, screens| {
                    // Until the engine has ended by itself. One that only shows nothing goes on, and the user leaves.
                    if why.is_empty() {
                        let _ = screens.recv_timeout(Duration::from_millis(200));
                    } else {
                        while screens.recv_timeout(Duration::from_secs(20)).is_ok() {}
                    }
                });
                let ended = ended.err().unwrap_or_default();
                assert!(ended.contains(why), "{number}: {ended}");
                assert_eq!(test.releases, [(number, true)]);
            }
            seen_undone.push(number);
            let (ended, test) = place.runs(&app, true, |_, screens| sees(screens, "one 0"));
            assert_eq!(ended, Ok(()));
            assert_eq!(test.undone.first(), Some(&seen_undone));
            let again = place.brings(&bad).unwrap_err();
            assert!(again.contains("didn't work"), "{again}");
        }
    }

    #[test]
    fn a_bug_after_first_draw_never_undoes_and_keeps_saved_values() {
        let place = Place::new("after_draw");
        let app = release(1, COUNTS);
        place.shows(&app, "one 0");
        let good = r#"
            saved taps = 0
            state all: [int] = []
            screen Home() {
              text("two {taps}")
              button("Crash") { taps += all[3] }
              button("More") { taps += 1 }
            }
            fn main() { open(Home()) }
        "#;
        let v2 = release(2, good);
        assert_eq!(place.brings_ready(&v2).number, 2);
        let (ended, test) = place.runs(&app, true, |inbox, screens| {
            sees(screens, "two 0");
            inbox.send(Came::News(vec![8]));
            // Tap "More" then "Crash": the bug happens after drawing, so the release stays good.
            let _ = screens.recv_timeout(Duration::from_millis(50));
        });
        assert_eq!(ended, Ok(()));
        assert_eq!(test.releases, [(2, true), (2, false)]);
        // A broken release 3 with `on every` fails before draw and never touches release 2's saved values.
        let v3 = release(
            3,
            r#"
            saved taps = 0
            state all: [int] = []
            on every(10s) { taps += 0 }
            screen Home() { text("three {taps}") }
            fn main() {
              taps += 50
              wait(1ms)
              taps += all[3]
              open(Home())
            }
            "#,
        );
        assert_eq!(place.brings_ready(&v3).number, 3);
        for _ in 0..2 {
            let (ended, test) = place.runs(&app, true, |_, screens| {
                while screens.recv_timeout(Duration::from_secs(20)).is_ok() {}
            });
            assert!(ended.unwrap_err().contains("no screen after a bug"));
            assert_eq!(test.releases, [(3, true)]);
        }
        // Release 2 comes back with `taps = 0` (not 50) and `is_new = false`, so it never loops.
        let (ended, test) = place.runs(&app, true, |_, screens| sees(screens, "two 0"));
        assert_eq!(ended, Ok(()));
        assert!(!test.releases.is_empty() && test.releases.iter().all(|&r| r == (2, false)));
        assert_eq!(test.undone.first(), Some(&vec![3]));
    }

    #[test]
    fn one_that_crashes_later_is_undone_after_three_starts() {
        let place = Place::new("crashes");
        let app = release(1, COUNTS);
        place.shows(&app, "one 0");
        assert_eq!(place.brings_ready(&release(2, ADDS)).number, 2);
        place.shows(&app, "two 10");
        let crash = |background: bool, text: &str| {
            let (ended, _) = place.runs(&app, true, |inbox, screens| {
                sees(screens, text);
                sees(screens, "good");
                if background {
                    inbox.send(Came::News(vec![3]));
                }
                // Nothing the engine can go on with.
                inbox.send(Came::Event(vec![1, 2]));
                let end = std::time::Instant::now();
                while Arc::strong_count(&find(&place.releases())) > 2 {
                    assert!(end.elapsed() < Duration::from_secs(20));
                    std::thread::yield_now();
                }
            });
            assert!(ended.unwrap_err().contains("an event with a mistake"));
        };
        crash(false, "two 20");
        crash(false, "two 30");
        // Whoever closes the app sends it to the background before.
        crash(true, "two 40");
        for visits in [50, 60, 70] {
            crash(false, &format!("two {visits}"));
        }
        // What it saved stays.
        place.shows(&app, "one 70");
        assert!(place.brings(&release(2, ADDS)).is_err());
        let repaired = ADDS.replace("two", "three");
        assert_eq!(place.brings_ready(&release(3, &repaired)).number, 3);
        place.shows(&app, "three 80");
    }

    /// It counts what its job did, and has a bug in the job when it's told to.
    fn works(name: &str, more: &str) -> String {
        format!(
            r#"
            use more
            saved done = 0
            job Count(every: 1h) {{ done += 1  {more} }}
            screen Home() {{ text("{name} {{done}}") }}
            fn main() {{ open(Home()) }}
            "#
        )
    }

    #[test]
    fn a_job_neither_tries_a_release_nor_undoes_one() {
        let place = Place::new("jobs");
        let app = release(1, &works("one", ""));
        let job = |app: &Made, number: u64, why: Option<&str>| {
            let first = vec![Came::News(job_news(7, "main.Count", 60_000))];
            let (ended, test) = place.starts(app, true, first, |_, _| {});
            assert_eq!(ended, Ok(()));
            assert_eq!(test.releases, [(number, false)]);
            assert_eq!((test.blocks, test.firsts), (0, 0));
            assert_eq!(test.worked, [(7, why.map(str::to_owned))]);
        };
        job(&app, 1, None);
        place.shows(&app, "one 1");
        let bug = release(2, &works("two", "let all: [int] = []  done = all[done]"));
        assert_eq!(place.brings_ready(&bug).number, 2);
        job(&app, 1, None);
        place.shows(&app, "two 2");
        // The app itself works, so no number of bad jobs undoes it.
        for _ in 0..5 {
            job(&app, 2, Some("a bug"));
        }
        place.shows(&app, "two 2");
    }

    #[test]
    fn a_job_goes_on_when_the_app_opens() {
        let place = Place::new("opens");
        let app = release(1, &works("one", "wait(300ms)  done += 10"));
        let first = vec![Came::News(job_news(7, "main.Count", 60_000))];
        let (ended, test) = place.starts(&app, true, first, |inbox, screens| {
            inbox.send(Came::News(vec![7]));
            inbox.send(Came::Event(Window::begins()));
            sees(screens, "one 1");
            sees(screens, "one 11");
            // The engine stays, because it has a screen now.
            assert!(inbox.send(Came::News(vec![2])));
        });
        assert_eq!((ended, test.firsts), (Ok(()), 1));
        assert_eq!(test.worked, [(7, None)]);
    }

    /// The user closes the app, or goes back from the last screen.
    #[test]
    fn a_job_goes_on_when_the_user_leaves() {
        // Long enough that a busy computer brings the user back before it's over.
        let app = release(1, &works("one", "wait(1s)  done += 10"));
        let job = || Came::News(job_news(7, "main.Count", 60_000));
        for leaves in [|| Came::News(vec![11]), || Came::Event(vec![8])] {
            let place = Place::new("leaves");
            place.shows(&app, "one 0");
            // Nobody closes the engine. It ends by itself after the job, and not before.
            let (ended, test) = place.starts(&app, true, first(), |inbox, screens| {
                inbox.send(job());
                sees(screens, "one 1");
                inbox.send(leaves());
                ends(inbox);
            });
            assert_eq!((ended, test.lefts), (Ok(()), 1));
            assert_eq!(test.worked, [(7, None)]);
            // The user comes back before it's over, and it's all one engine.
            let (ended, test) = place.starts(&app, true, first(), |inbox, screens| {
                sees(screens, "one 11");
                inbox.send(job());
                sees(screens, "one 12");
                inbox.send(leaves());
                sees(screens, "left");
                inbox.send(Came::News(vec![7]));
                inbox.send(Came::Event(Window::begins()));
                sees(screens, "one 22");
                inbox.send(leaves());
                ends(inbox);
            });
            assert_eq!((ended, test.lefts, test.swaps), (Ok(()), 1, 1));
            assert_eq!(test.worked, [(7, None)]);
        }
    }

    /// What it saves isn't on the disk before its first screen was seen, so it can't tell that a job is done.
    #[test]
    fn a_job_of_a_release_that_nobody_has_seen_ends_with_its_screen() {
        let place = Place::new("unsure");
        let app = release(1, COUNTS);
        place.shows(&app, "one 0");
        let new = release(2, &works("two", "wait(300ms)"));
        assert_eq!(place.brings_ready(&new).number, 2);
        let (ended, test) = place.starts(&app, false, first(), |inbox, screens| {
            inbox.send(Came::News(job_news(7, "main.Count", 60_000)));
            sees(screens, "two 1");
            inbox.send(Came::News(vec![11]));
            ends(inbox);
        });
        assert_eq!((ended, test.lefts), (Ok(()), 0));
        assert_eq!(test.worked, []);
        assert_eq!(test.troubles, [""; 0]);
        place.shows(&app, "two 0");
    }

    fn first() -> Vec<Came> {
        vec![Came::Event(Window::begins())]
    }

    /// Waits until the engine takes nothing any more. It hears that the network is back until then, which changes nothing.
    fn ends(inbox: &Inbox) {
        let began = std::time::Instant::now();
        while inbox.send(Came::News(vec![4])) {
            assert!(began.elapsed() < Duration::from_secs(20), "it goes on");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    #[test]
    fn a_start_ends_well_after_ten_seconds() {
        let place = Place::new("well");
        let app = release(1, COUNTS);
        place.shows(&app, "one 0");
        assert_eq!(place.brings_ready(&release(2, ADDS)).number, 2);
        place.shows(&app, "two 10");
        let phase = || {
            let bytes = fs::read(place.releases().join("run")).ok()?;
            Some(drip_engine::release::Run::decode(&bytes)?.phase)
        };
        let start = || {
            let (running, ..) = Running::start(place.inside(&app), true, &mut |_| {}).unwrap();
            running.unwrap()
        };
        let mut running = start();
        assert_eq!(
            (phase(), running.rests(Duration::ZERO)),
            (Some(drip_engine::release::Phase::Early), Some(WELL))
        );
        let nearly = Duration::from_millis(9_999);
        running.works(nearly, &mut |_| {});
        assert_eq!(phase(), Some(drip_engine::release::Phase::Early));
        // The download checks something, and the engine doesn't wait for it.
        let held = find(&place.releases());
        let busy = lock(&held);
        running.works(WELL, &mut |_| {});
        assert_eq!(
            (phase(), running.rests(WELL)),
            (Some(drip_engine::release::Phase::Early), Some(BUSY))
        );
        drop(busy);
        running.works(WELL + BUSY, &mut |_| {});
        assert_eq!(
            (phase(), running.rests(WELL + BUSY)),
            (Some(drip_engine::release::Phase::Settled), None)
        );
        // One that began for a job counts from when the user came.
        let (running, ..) = Running::start(place.inside(&app), false, &mut |_| {}).unwrap();
        let mut running = running.unwrap();
        running.works(WELL, &mut |_| {});
        assert_eq!((phase(), running.rests(WELL)), (None, None));
        running.opens(WELL);
        assert_eq!(
            (phase(), running.rests(WELL)),
            (Some(drip_engine::release::Phase::Early), Some(WELL))
        );
        running.works(WELL * 2, &mut |_| {});
        assert_eq!(
            (phase(), running.rests(WELL * 2)),
            (Some(drip_engine::release::Phase::Settled), None)
        );
    }

    #[test]
    fn a_look_right_after_the_start_can_already_use_a_patch() {
        let place = Place::new("patch-at-once");
        let app = release(1, COUNTS);
        let _running = Running::start(place.inside(&app), true, &mut |_| {}).unwrap();
        let new = release(2, ADDS);
        let bytes = new.0.encode().unwrap();
        let (number, _) = look(&place.releases(), None).unwrap();
        piece(&place.releases(), number, 0, &join(&sign(&bytes), &bytes)).unwrap();
        let next = came(&place.releases(), number, BODY, None).unwrap();
        let Wants::Get { want, .. } = next else {
            panic!("nothing to ask for, but {next:?}");
        };
        let path = format!("patches/{}/{}.gz", app.0.files[0].name, new.0.files[0].name);
        assert_eq!(want.path, path);
    }

    #[test]
    fn a_repair_puts_back_what_a_bad_release_saved() {
        let made = |number, name: &str, first: &str| {
            let mut made = release(
                number,
                &format!(
                    r#"
                    saved visits = 0
                    saved notes = 0
                    on App.background {{ visits += 1  notes += 1 }}
                    screen Home() {{ text("{name} {{visits}} {{notes}}") }}
                    fn main() {{ {first}  open(Home()) }}
                    "#
                ),
            );
            for name in ["main.visits", "main.notes"] {
                made.0.saved.insert(name.into(), Type::Int);
            }
            made
        };
        let place = Place::new("restore");
        let app = made(1, "one", "");
        let leaves = |before: &str, after: &str| {
            let (ended, test) = place.runs(&app, true, |inbox, screens| {
                sees(screens, before);
                sees(screens, "good");
                inbox.send(Came::News(vec![3]));
                sees(screens, after);
            });
            assert_eq!((ended, test.troubles), (Ok(()), vec![]));
        };
        leaves("one 0 0", "one 1 1");
        place.brings_ready(&made(2, "two", "visits = 90"));
        leaves("two 90 1", "two 91 2");

        let mut repair = made(3, "three", "");
        repair.0.restore.insert("main.visits".into(), (2, 2));
        place.brings_ready(&repair);
        // Nobody sees its first screen, so it has changed nothing yet.
        let (_, test) = place.runs(&app, false, |_, screens| sees(screens, "three 1 2"));
        assert_eq!(test.releases, [(3, true)]);
        leaves("three 1 2", "three 2 3");
        leaves("three 2 3", "three 3 4");
        // The next one has the same line, and it was done already.
        repair = made(4, "four", "");
        repair.0.restore.insert("main.visits".into(), (2, 2));
        place.brings_ready(&repair);
        leaves("four 3 4", "four 4 5");
    }

    #[test]
    fn values_that_are_gone_leave_the_phone_with_a_good_release() {
        let place = Place::new("gone");
        let app = release(1, COUNTS);
        place.shows(&app, "one 0");
        assert_eq!(place.brings_ready(&release(2, ADDS)).number, 2);
        place.shows(&app, "two 10");
        let without = "screen Home() { text(\"three\") }\nfn main() { open(Home()) }";
        let mut without = release(3, without);
        without.0.gone = ["main.visits".to_string()].into();
        assert_eq!(place.brings_ready(&without).number, 3);
        // Not one that was never seen.
        let (_, test) = place.runs(&app, false, |_, screens| sees(screens, "three"));
        assert_eq!(test.releases, [(3, true)]);
        place.shows(&app, "three");
        let (ended, _) = place.runs(&app, true, |inbox, screens| {
            sees(screens, "good");
            // Two rounds without anything to do, so that it's cleaned.
            std::thread::sleep(Duration::from_millis(100));
            inbox.send(Came::News(vec![3]));
        });
        assert_eq!(ended, Ok(()));
        assert_eq!(place.brings_ready(&release(4, COUNTS)).number, 4);
        place.shows(&app, "one 0");
    }

    #[test]
    fn only_the_newest_look_counts() {
        let place = Place::new("looks");
        let app = release(1, COUNTS);
        assert!(
            look(&place.releases(), None)
                .unwrap_err()
                .contains("no engine")
        );
        place.shows(&app, "one 0");
        let (first, _) = look(&place.releases(), None).unwrap();
        let (second, _) = look(&place.releases(), None).unwrap();
        assert!(piece(&place.releases(), first, 0, b"a").is_err());
        piece(&place.releases(), second, 0, b"a").unwrap();
        // Another start picks anew.
        place.shows(&app, "one 0");
        assert!(came(&place.releases(), second, BODY, None).is_err());
        // One with a mistake is over too.
        let (third, _) = look(&place.releases(), None).unwrap();
        assert!(
            came(&place.releases(), third, BODY, None)
                .unwrap_err()
                .contains("signature")
        );
        assert!(piece(&place.releases(), third, 0, b"a").is_err());
    }

    #[test]
    fn a_list_of_another_module_is_refused() {
        let place = Place::new("other");
        let mut app = release(1, COUNTS);
        app.1 = module_with(ADDS, "");
        let (ended, _) = place.runs(&app, true, |_, _| {});
        assert!(ended.unwrap_err().contains("isn't the one of its list"));

        // It's only looked at when it runs, because that takes longer than anything else in a start.
        let place = Place::new("other_unused");
        let good = release(1, COUNTS);
        place.shows(&good, "one 0");
        place.brings_ready(&release(2, ADDS));
        place.shows(&good, "two 10");
        app.0 = good.0.clone();
        place.shows(&app, "two 20");
    }

    /// Its loading screen is there from the tap on, and goes when nothing was started.
    const UPDATES: &str = r#"
        saved count = 0
        saved pass: private text = ""
        state starts = false
        on App.active {
          count += 1
          pass = "secret {count}"
          starts = true
          Updates.restart()
          starts = false
        }
        on App.background { count += 100 }
        screen Home() {
          if starts { text("starts {count}") } else { text("one {count}") }
        }
        fn main() { open(Home()) }
    "#;

    const UPDATED: &str = r#"
        saved count = 0
        state starts = false
        screen Home() { text("two {count} {starts}") }
        fn main() { open(Home()) }
    "#;

    #[test]
    fn a_script_starts_the_ready_release_once() {
        let place = Place::new("restart");
        let app = release(1, UPDATES);
        let (ended, test) = place.runs(&app, true, |inbox, screens| {
            sees(screens, "good");
            // Nothing is ready, so the script goes on.
            inbox.send(Came::News(vec![2]));
            sees(screens, "starts 1");
            sees(screens, "one 1");
            assert!(inbox.send(Came::News(vec![4])));
        });
        assert_eq!((ended, test.restarts), (Ok(()), 0));
        let (ended, test) = place.runs(&app, true, |inbox, screens| {
            sees(screens, "good");
            place.brings_ready(&release(2, UPDATED));
            // Twice. The second waits behind the first, as in every `on`, so it never begins.
            inbox.send(Came::News(vec![2]));
            inbox.send(Came::News(vec![2]));
            sees(screens, "starts");
            sees(screens, "restart");
            ends(inbox);
        });
        assert_eq!((ended, test.restarts), (Ok(()), 1));
        let (ended, test) = place.runs(&app, true, |_, screens| {
            sees(screens, "two 2 false");
            sees(screens, "good");
        });
        // It's on trial, as after any other start.
        assert_eq!(
            (ended, test.releases),
            (Ok(()), vec![(2, true), (2, false)])
        );
    }

    /// As when a loading screen takes the place of the one with the button.
    #[test]
    fn a_restart_goes_on_when_what_asked_for_it_is_gone() {
        let place = Place::new("asked");
        let app = release(1, COUNTS);
        place.shows(&app, "one 0");
        let two = r#"
            saved visits = 0
            scope Page(key id: int) { state taps = 0 }
            fn update() in Page { taps += 1  Updates.restart() }
            on App.active { Page.open(1).update() }
            on App.background { Page.close()  visits += 1 }
            screen Home() { text("two {visits}") }
            fn main() { open(Home()) }
        "#;
        place.brings_ready(&release(2, two));
        let (ended, test) = place.runs(&app, false, |inbox, screens| {
            sees(screens, "two 0");
            place.brings_ready(&release(3, &COUNTS.replace("one", "three")));
            inbox.send(Came::News(vec![2]));
            inbox.send(Came::News(vec![3]));
            sees(screens, "two 1");
            inbox.send(Came::News(vec![8]));
            sees(screens, "restart");
        });
        assert_eq!((ended, test.restarts), (Ok(()), 1));
        place.shows(&app, "three 1");
    }

    #[test]
    fn what_comes_while_the_engine_ends_for_a_release_is_still_done() {
        let place = Place::new("late");
        let app = release(1, UPDATES);
        let (sealing, seals) = channel();
        let (works, waits) = channel();
        let (ended, _) = place.runs(&app, true, |inbox, screens| {
            sees(screens, "good");
            place.brings_ready(&release(2, UPDATED));
            *lock(&place.1) =
                Box::new(move || sealing.send(()).is_err() || waits.recv() != Ok(false));
            inbox.send(Came::News(vec![2]));
            sees(screens, "starts 1");
            // The engine waits for the disk here, and has looked at everything that came before.
            seals.recv().unwrap();
            inbox.send(Came::News(vec![3]));
            works.send(true).unwrap();
            drop((works, seals));
            sees(screens, "restart");
        });
        assert_eq!(ended, Ok(()));
        place.shows(&app, "two 101 false");
    }

    #[test]
    fn what_cannot_be_saved_holds_the_release_back() {
        let place = Place::new("full");
        let app = release(1, UPDATES);
        let (ended, test) = place.runs(&app, true, |inbox, screens| {
            sees(screens, "good");
            place.brings_ready(&release(2, UPDATED));
            *lock(&place.1) = Box::new(|| false);
            inbox.send(Came::News(vec![2]));
            sees(screens, "starts 1");
            sees(screens, "one 1");
            *lock(&place.1) = Box::new(|| true);
            inbox.send(Came::News(vec![2]));
            sees(screens, "restart");
        });
        assert_eq!((ended, test.restarts), (Ok(()), 1));
        assert!(
            test.troubles[0].starts_with("not saved: "),
            "{:?}",
            test.troubles
        );
        place.shows(&app, "two 2 false");
    }

    #[test]
    fn a_release_on_trial_starts_no_other_one_before_it_was_seen() {
        let place = Place::new("trial");
        let app = release(1, COUNTS);
        place.shows(&app, "one 0");
        let two = r#"
            saved visits = 0
            on App.active { visits += 10  Updates.restart()  visits += 100 }
            screen Home() { text("two {visits}") }
            fn main() { open(Home()) }
        "#;
        place.brings_ready(&release(2, two));
        let (ended, test) = place.runs(&app, false, |inbox, screens| {
            sees(screens, "two 0");
            let three = COUNTS.replace("one", "three");
            place.brings_ready(&release(3, &three));
            inbox.send(Came::News(vec![2]));
            sees(screens, "two 10");
            inbox.send(Came::News(vec![4]));
            assert!(screens.recv_timeout(Duration::from_millis(200)).is_err());
            // The user sees it.
            inbox.send(Came::News(vec![8]));
            sees(screens, "good");
            sees(screens, "restart");
        });
        assert_eq!((ended, test.restarts), (Ok(()), 1));
        place.shows(&app, "three 10");
    }

    /// Android would wake the app for it again and again, and each time it would end before it's done.
    #[test]
    fn a_job_without_a_screen_starts_no_release() {
        let place = Place::new("job-restart");
        let app = release(1, &works("one", "Updates.restart()  done += 10"));
        place.shows(&app, "one 0");
        place.brings_ready(&release(2, &works("two", "")));
        let job = vec![Came::News(job_news(7, "main.Count", 60_000))];
        let (ended, test) = place.starts(&app, true, job, |inbox, _| ends(inbox));
        assert_eq!((ended, test.restarts), (Ok(()), 0));
        assert_eq!(test.worked, [(7, None)]);
        place.shows(&app, "two 11");
    }

    #[test]
    fn a_return_starts_the_ready_release_unless_a_call_waits() {
        let place = Place::new("returns");
        let app = r#"
            effect Net { get() -> text }
            saved got = ""
            saved seen = 0
            on App.active { seen += 1 }
            on App.background { got = Net.get() }
            screen Home() { text("one {got} {seen}") }
            fn main() { open(Home()) }
        "#;
        let new = r#"
            saved got = ""
            saved seen = 0
            screen Home() { text("two {got} {seen}") }
            fn main() { open(Home()) }
        "#;
        let app = release(1, app);
        let (ended, test) = place.runs(&app, true, |inbox, screens| {
            sees(screens, "good");
            // Without a new release it's a return as any other.
            inbox.send(Came::News(vec![13]));
            sees(screens, "one  1");
            place.brings_ready(&release(2, new));
            // As when the user is in the phone's settings.
            inbox.send(Came::News(vec![3]));
            let call = loop {
                let line = screens.recv_timeout(Duration::from_secs(20)).unwrap();
                if let Some(call) = line.strip_prefix("call ") {
                    break call.split(' ').next().unwrap().parse().unwrap();
                }
            };
            inbox.send(Came::News(vec![13]));
            sees(screens, "one  2");
            let done = [drip_code::border::Value::Text("done".into())];
            inbox.send(Came::News(crate::values::tests::answer(call, &done)));
            sees(screens, "one done 2");
            inbox.send(Came::News(vec![13]));
            sees(screens, "restart");
            ends(inbox);
        });
        assert_eq!((ended, test.restarts), (Ok(()), 1));
        place.shows(&app, "two done 2");
    }

    /// `Server.kt` has only the text of a mistake, and tells the script by these words what it was.
    #[test]
    fn the_app_knows_some_mistakes_by_their_words() {
        assert!(Error::Failed.to_string().contains("didn't work"));
        let full = Error::from(std::io::Error::from(std::io::ErrorKind::StorageFull));
        assert!(full.to_string().contains("no space left"));
    }

    #[test]
    fn ready_is_visible_after_job_opens_screen() {
        let place = Place::new("job-ready");
        let app = release(1, &works("one", "wait(300ms)  done += 10"));
        place.shows(&app, "one 0");
        let mut next = release(2, &works("two", ""));
        next.0.important_at = 2;
        next.0.data = "42".into();
        assert_eq!(place.brings_ready(&next).number, 2);
        // A job starts on release 1 while release 2 waits in `next`, then the user opens the screen.
        let first = vec![Came::News(job_news(7, "main.Count", 60_000))];
        let (ended, test) = place.starts(&app, true, first, |inbox, screens| {
            inbox.send(Came::News(vec![7]));
            inbox.send(Came::Event(Window::begins()));
            sees(screens, "one 1");
            // `came(folder, 0)` reports release 2 immediately as Ready with weight and data.
            let ready = came(&place.releases(), 0, BODY, None).unwrap();
            match ready {
                Wants::Ready(it) => {
                    assert_eq!(it.number, 2);
                    assert_eq!(it.weight, drip_engine::release::Weight::Important);
                    assert_eq!(it.data, "42");
                }
                other => panic!("expected Ready after job opens screen, got {other:?}"),
            }
            sees(screens, "one 11");
        });
        assert_eq!(ended, Ok(()));
        assert!(test.releases.iter().all(|&it| it == (1, false)));
        assert_eq!(test.worked, [(7, None)]);
    }

    #[test]
    fn a_busy_releases_lock_never_falls_back_to_old_code() {
        let place = Place::new("busy-lock");
        let app = release(1, COUNTS);
        place.shows(&app, "one 0");
        assert_eq!(place.brings_ready(&release(2, ADDS)).number, 2);
        place.shows(&app, "two 10");

        // Drop the in-process holder so the OS lock is held only by another handle, as by another process.
        *lock(&find(&place.releases())) = None;
        let _held = drip_engine::saved::Folder::locked(&place.releases()).unwrap();
        let mut troubles = vec![];
        let started = Running::start_with_wait(
            place.inside(&app),
            true,
            Duration::from_millis(80),
            &mut |say| {
                if let Say::Trouble(why) = say {
                    troubles.push(why.to_string());
                }
            },
        );
        let err = started.err().expect("busy lock must not return old module");
        assert!(err.contains("in use"), "{err}");
        assert!(troubles.is_empty(), "{troubles:?}");
    }

    #[test]
    fn engine_waits_for_a_briefly_held_lock_on_releases_and_saved() {
        let place = Place::new("wait-lock");
        let app = release(1, COUNTS);
        place.shows(&app, "one 0");
        assert_eq!(place.brings_ready(&release(2, ADDS)).number, 2);
        place.shows(&app, "two 10");

        *lock(&find(&place.releases())) = None;
        let rel_lock = drip_engine::saved::Folder::locked(&place.releases()).unwrap();
        let saved_lock = drip_engine::saved::Folder::locked(&place.0.join("saved")).unwrap();
        // The saved values come free last, so the engine has to wait for each of the two.
        let releaser = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(100));
            drop(rel_lock);
            std::thread::sleep(Duration::from_millis(300));
            drop(saved_lock);
        });
        // `place.shows` runs `engine::run` -> `Running::start` and `Saved::open_for`, waiting up to 2s.
        place.shows(&app, "two 20");
        releaser.join().unwrap();
    }

    #[test]
    fn fast_restarts_and_unseen_then_seen_never_hit_the_lock() {
        let place = Place::new("fast-restarts");
        let app = release(1, &works("one", ""));
        // Rapid start/close/start in one process.
        for n in 0..8 {
            place.shows(&app, &format!("one {n}"));
            let first = vec![Came::News(job_news(n + 1, "main.Count", 60_000))];
            let (ended, test) = place.starts(&app, true, first, |_, _| {});
            assert_eq!((ended, test.troubles), (Ok(()), vec![]));
        }
        // `start_unseen` (background job) immediately followed by `start` (user opens the app).
        let first = vec![Came::News(job_news(99, "main.Count", 60_000))];
        let (ended, test) = place.starts(&app, true, first, |_, _| {});
        assert_eq!((ended, test.troubles), (Ok(()), vec![]));
        place.shows(&app, "one 9");
    }

    #[test]
    fn updates_ready_holds_saved_until_called() {
        let place = Place::new("ready-holds");
        let app = release(1, COUNTS);
        place.shows(&app, "one 0");
        let waits_ready = r#"
            saved visits = 0
            on App.active { Updates.ready() }
            screen Home() { text("two {visits}") }
            fn main() { visits += 10  open(Home()) }
        "#;
        assert_eq!(place.brings_ready(&release(2, waits_ready)).number, 2);

        // First run: first screen paints, `Updates.ready()` is not called, and the engine crashes
        // before going to the background or ending cleanly. Held `saved` writes do not touch disk.
        let (ended, test) = place.runs(&app, true, |inbox, screens| {
            sees(screens, "two 10");
            assert!(screens.recv_timeout(Duration::from_millis(250)).is_err());
            inbox.send(Came::Event(vec![255]));
            assert_eq!(
                screens.recv_timeout(Duration::from_secs(5)),
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected)
            );
        });
        assert!(ended.is_err(), "{ended:?}");
        assert_eq!(test.releases, vec![(2, true)]);

        // Second run: previous write was discarded (`visits` starts at 0 again -> "two 10").
        // Calling `Updates.ready()` promotes release 2 immediately and releases `saved`.
        let (ended, test) = place.runs(&app, true, |inbox, screens| {
            sees(screens, "two 10");
            assert!(screens.recv_timeout(Duration::from_millis(200)).is_err());
            inbox.send(Came::News(vec![2]));
            sees(screens, "good");
        });
        assert_eq!(
            (ended, test.releases),
            (Ok(()), vec![(2, true), (2, false)])
        );

        // Third run: `visits = 10` persisted, and release 2 is already good so it does not wait.
        place.shows(&app, "two 20");
    }

    #[test]
    fn updates_ready_background_saves_and_promotes() {
        let place = Place::new("ready-background");
        let app = release(1, COUNTS);
        place.shows(&app, "one 0");
        let waits_ready = r#"
            saved visits = 0
            on App.active { Updates.ready() }
            screen Home() { text("two {visits}") }
            fn main() {
              Updates.setup(UpdateSetup { ready_wait: 30s })
              visits += 10
              open(Home())
            }
        "#;
        assert_eq!(place.brings_ready(&release(2, waits_ready)).number, 2);

        // User opens the app, writes a saved value, leaves to the background during `ready_wait`,
        // and Android kills the process later without a clean shutdown.
        let (ended, test) = place.runs(&app, true, |inbox, screens| {
            sees(screens, "two 10");
            assert!(screens.recv_timeout(Duration::from_millis(200)).is_err());
            inbox.send(Came::News(vec![3]));
            sees(screens, "good");
            // Simulate an OS kill after going to the background.
            inbox.send(Came::Event(vec![255]));
            assert_eq!(
                screens.recv_timeout(Duration::from_secs(5)),
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected)
            );
        });
        assert!(ended.is_err(), "{ended:?}");
        assert_eq!(test.releases, vec![(2, true), (2, false)]);

        // Next start keeps release 2 and sees the value written during the wait.
        place.shows(&app, "two 20");
    }

    #[test]
    fn updates_ready_clean_restart_saves_and_promotes() {
        let place = Place::new("ready-restart");
        let app = release(1, COUNTS);
        place.shows(&app, "one 0");
        let waits_ready = r#"
            saved visits = 0
            on App.active { Updates.ready() }
            screen Home() { text("two {visits}") }
            fn main() {
              Updates.setup(UpdateSetup { ready_wait: 30s })
              visits += 10
              open(Home())
            }
        "#;
        assert_eq!(place.brings_ready(&release(2, waits_ready)).number, 2);

        // Engine ends cleanly during `ready_wait` (as on a language change): release passes and writes `saved`.
        let (ended, test) = place.runs(&app, true, |_, screens| {
            sees(screens, "two 10");
            assert!(screens.recv_timeout(Duration::from_millis(200)).is_err());
        });
        assert_eq!(
            (ended, test.releases),
            (Ok(()), vec![(2, true), (2, false)])
        );
        place.shows(&app, "two 20");

        // `Updates.restart()` during `ready_wait` also promotes, flushes `saved`, and starts the ready release.
        let restarts_in_wait = r#"
            saved visits = 0
            on App.active { Updates.restart() }
            on App.background { Updates.ready() }
            screen Home() { text("three {visits}") }
            fn main() {
              Updates.setup(UpdateSetup { ready_wait: 30s })
              visits += 10
              open(Home())
            }
        "#;
        assert_eq!(place.brings_ready(&release(3, restarts_in_wait)).number, 3);
        let (ended, test) = place.runs(&app, true, |inbox, screens| {
            sees(screens, "three 30");
            assert_eq!(
                place
                    .brings_ready(&release(4, &COUNTS.replace("one", "four")))
                    .number,
                4
            );
            inbox.send(Came::News(vec![2]));
            sees(screens, "good");
            sees(screens, "restart");
        });
        assert_eq!((ended, test.restarts), (Ok(()), 1));
        place.shows(&app, "four 30");
    }

    #[test]
    fn updates_ready_timeout_promotes_without_bug_and_fails_with_bug() {
        let place = Place::new("ready-timeout");
        let app = release(1, COUNTS);
        place.shows(&app, "one 0");

        // Clamps `ready_wait` below 1s up to 1s, ignores a second `Updates.setup` call, and
        // promotes cleanly after `ready_wait` when no script bug occurred.
        let timeout_release = r#"
            saved visits = 0
            on App.background { Updates.ready() }
            screen Home() { text("two {visits}") }
            fn main() {
              Updates.setup(UpdateSetup { ready_wait: 10ms })
              Updates.setup(UpdateSetup { ready_wait: 30s })
              visits += 10
              open(Home())
            }
        "#;
        assert_eq!(place.brings_ready(&release(2, timeout_release)).number, 2);
        let (ended, test) = place.runs(&app, true, |_, screens| {
            sees(screens, "two 10");
            // 10ms was clamped to 1s, so it must still be holding at 400ms.
            assert!(screens.recv_timeout(Duration::from_millis(400)).is_err());
            // Second `setup(30s)` was ignored, so it promotes once 1s elapses.
            let promoted = screens
                .recv_timeout(Duration::from_secs(3))
                .expect("release should promote after clamped 1s ready_wait");
            assert_eq!(promoted, "good");
        });
        assert_eq!(
            (ended, test.releases),
            (Ok(()), vec![(2, true), (2, false)])
        );
        place.shows(&app, "two 20");

        // Upper clamp check: values above 30s clamp to 30s.
        let mut running = Running {
            updates: find(&place.releases()),
            number: 2,
            made_for: String::new(),
            data: String::new(),
            is_new: true,
            undone: vec![],
            step: Step::Nothing,
            opened: Some(Duration::ZERO),
            well: true,
            again: Duration::ZERO,
            waits_ready: true,
            ready_called: false,
            ready_wait: READY_WAIT_DEFAULT,
            ready_wait_set: false,
            air_assets: BTreeMap::new(),
            trouble: String::new(),
        };
        running.set_ready_wait(Duration::from_secs(999));
        running.set_ready_wait(Duration::from_secs(2));
        running.step = Step::Given;
        running.drawn(Duration::ZERO);
        assert_eq!(running.rests(Duration::ZERO), Some(READY_WAIT_MAX));

        // Hostile: a release that calls `Updates.ready()` in another path but hits a script bug
        // while waiting fails immediately instead of waiting out `ready_wait`, and rolls back
        // after two tries.
        let buggy_release = r#"
            saved visits = 0
            on App.background { Updates.ready() }
            on App.active {
              let items = [1]
              visits += items[5]
            }
            screen Home() { text("three {visits}") }
            fn main() {
              Updates.setup(UpdateSetup { ready_wait: 30s })
              open(Home())
            }
        "#;
        assert_eq!(place.brings_ready(&release(3, buggy_release)).number, 3);
        for _ in 0..2 {
            let (ended, test) = place.runs(&app, true, |inbox, screens| {
                sees(screens, "three 20");
                inbox.send(Came::News(vec![2]));
                // Engine stops on its own with an error without waiting 30s.
                assert_eq!(
                    screens.recv_timeout(Duration::from_secs(5)),
                    Err(std::sync::mpsc::RecvTimeoutError::Disconnected)
                );
            });
            let why = ended.expect_err("bug before Updates.ready() must fail immediately");
            assert!(why.contains("Updates.ready()"), "{why}");
            assert_eq!(test.releases, vec![(3, true)]);
        }
        // After two failed tries, release 3 is undone and release 2 runs again.
        let (ended, test) = place.runs(&app, true, |_, screens| {
            sees(screens, "two 30");
            sees(screens, "good");
        });
        assert_eq!(ended, Ok(()));
        assert!(!test.releases.is_empty() && test.releases.iter().all(|&it| it == (2, false)));
    }

    #[test]
    fn to_app_runs_inside_module_with_new_release_number_and_zero_downloads() {
        let place = Place::new("to-app");
        let code = |word: &str| {
            format!(
                r#"
                saved visits = 0
                screen Home() {{ text("{word} {{visits}}") }}
                fn main() {{
                  visits += 1
                  open(Home())
                }}
                "#
            )
        };
        let app = release(1, &code("one"));
        let two = release(2, &code("two"));
        let four = release(4, &code("four"));
        place.shows(&app, "one 1");
        assert_eq!(place.brings_ready(&two).number, 2);
        place.shows(&app, "two 2");

        // Release 3 is `to_app`: empty `files` and `gone`, same `made_for`.
        let mut list = app.0.clone();
        list.number = 3;
        list.to_app = true;
        list.files.clear();
        list.gone.clear();
        let bytes = list.encode().unwrap();
        let signed_bytes = join(&sign(&bytes), &bytes);

        let (look_id, wants) = look(&place.releases(), None).unwrap();
        let Wants::Get { want, .. } = wants else {
            panic!("expected list request, got {wants:?}");
        };
        assert_eq!(want.path, list_path(&list.made_for, 0));
        piece(&place.releases(), look_id, 0, &signed_bytes).unwrap();
        // Zero file requests: immediately Ready!
        let next = came(&place.releases(), look_id, BODY, None).unwrap();
        match next {
            Wants::Ready(ready) => assert_eq!(ready.number, 3),
            other => panic!("expected Ready without file download, got {other:?}"),
        }

        // Next start runs the inside module ("one") under release number 3 and reads saved `visits`.
        let (ended, test) = place.runs(&app, true, |_, screens| {
            sees(screens, "one 3");
            sees(screens, "good");
        });
        assert_eq!(
            (ended, test.releases, test.troubles),
            (Ok(()), vec![(3, true), (3, false)], vec![])
        );

        // Older release 2 is refused, while release 4 goes forward as usual.
        assert_eq!(place.brings(&two), Ok(Wants::Nothing));
        assert_eq!(place.brings_ready(&four).number, 4);
        place.shows(&app, "four 4");
    }

    #[test]
    fn to_app_list_inside_app_is_refused() {
        let place = Place::new("to-app-inside-bad");
        let app = release(
            1,
            "screen Home() { text(\"one\") }\nfn main() { open(Home()) }",
        );
        let mut bad_list = app.0.clone();
        bad_list.to_app = true;
        bad_list.files.clear();
        bad_list.gone.clear();
        let bad = Made(bad_list, app.1);
        let (ended, _) = place.runs(&bad, true, |_, _| {});
        let why = ended.expect_err("a to_app list inside an app must be refused");
        assert!(
            why.contains("can't be back to the app"),
            "unexpected error: {why}"
        );
    }

    #[test]
    fn air_assets_emit_list_keep_set_and_reserve_image_box() {
        let place = Place::new("air-assets");
        let code = r#"
            screen Home() {
              column {
                image(picture("hero.png"))
                text("below")
              }
            }
            fn main() { open(Home()) }
        "#;
        let hero1 = sha256(b"hero1");
        let hero2 = sha256(b"hero2");
        let mut app = release(1, code);
        app.0.air_assets.insert(
            "pictures/hero.png".into(),
            AirAsset {
                name: hero1,
                size: 5,
                width: 320,
                height: 180,
            },
        );
        let mut two = release(2, code);
        two.0.air_assets.insert(
            "pictures/hero.png".into(),
            AirAsset {
                name: hero2,
                size: 5,
                width: 400,
                height: 200,
            },
        );

        let mut seen_air = vec![];
        let mut seen_keep = vec![];
        let folder = place.0.join("saved");
        fs::create_dir_all(&folder).unwrap();
        let saved_dir = folder.as_path();
        let (tx, rx) = channel();
        let inbox = Arc::new(Inbox::default());
        let mut hears = Hears {
            test: Test::default(),
            shown: tx,
            inbox: inbox.clone(),
            draws: true,
        };
        struct Watch<'a> {
            inner: &'a mut Hears,
            air: &'a mut Vec<BTreeMap<String, AirAsset>>,
            keep: &'a mut Vec<BTreeSet<drip_engine::release::Name>>,
            blocks: &'a mut Vec<String>,
        }
        impl Measure for Watch<'_> {
            fn measure(&mut self, questions: &[u8]) -> Vec<u8> {
                self.inner.measure(questions)
            }
        }
        impl Phone for Watch<'_> {
            fn present(&mut self, block: &[u8]) -> Result<(), String> {
                self.inner.present(block)?;
                self.blocks.push(self.inner.test.window.screen.to_string());
                Ok(())
            }
            fn say(&mut self, say: &Say) {
                if let Say::AirAssets(assets) = say {
                    self.air.push((*assets).clone());
                }
                if let Say::KeepAirAssets(names) = say {
                    self.keep.push((*names).clone());
                }
                self.inner.say(say);
            }
        }

        // First start runs `inside` (release 1) with hero1 (320x180).
        let mut blocks = vec![];
        std::thread::scope(|scope| {
            let inbox_run = inbox.clone();
            let inside = place.inside(&app);
            let mut watch = Watch {
                inner: &mut hears,
                air: &mut seen_air,
                keep: &mut seen_keep,
                blocks: &mut blocks,
            };
            scope.spawn(move || {
                run(
                    &inbox_run,
                    Runs::Releases(inside),
                    true,
                    &Folders::one(saved_dir),
                    ToyVault::default(),
                    Plugins::new,
                    &mut watch,
                )
                .unwrap();
            });
            inbox.send(Came::Event(Window::begins()));
            sees(&rx, "below");
            sees(&rx, "good");
            inbox.close();
        });
        assert_eq!(seen_air.len(), 1);
        assert_eq!(seen_air[0]["pictures/hero.png"].name, hero1);
        assert_eq!(seen_keep, vec![BTreeSet::from([hero1])]);
        // Frame 1 already reserves 320x180 for the image before any `Event::Pictured` arrives!
        assert!(
            blocks
                .iter()
                .any(|screen| screen.contains("pictures/hero.png") && screen.contains("320x180")),
            "expected reserved 320x180 image box on frame 1, got:\n{}",
            blocks.join("\n---\n")
        );

        // Bringing release 2 keeps BOTH `inside` (hero1) and `good` (hero2) in `KeepAirAssets`.
        assert_eq!(place.brings_ready(&two).number, 2);
        let mut seen_air2 = vec![];
        let mut seen_keep2 = vec![];
        let mut blocks2 = vec![];
        let (tx2, rx2) = channel();
        let inbox2 = Arc::new(Inbox::default());
        let mut hears2 = Hears {
            test: Test::default(),
            shown: tx2,
            inbox: inbox2.clone(),
            draws: true,
        };
        std::thread::scope(|scope| {
            let inbox_run = inbox2.clone();
            let inside = place.inside(&app);
            let mut watch = Watch {
                inner: &mut hears2,
                air: &mut seen_air2,
                keep: &mut seen_keep2,
                blocks: &mut blocks2,
            };
            scope.spawn(move || {
                run(
                    &inbox_run,
                    Runs::Releases(inside),
                    true,
                    &Folders::one(saved_dir),
                    ToyVault::default(),
                    Plugins::new,
                    &mut watch,
                )
                .unwrap();
            });
            inbox2.send(Came::Event(Window::begins()));
            sees(&rx2, "below");
            sees(&rx2, "good");
            inbox2.close();
        });
        assert_eq!(seen_air2.len(), 1);
        assert_eq!(seen_air2[0]["pictures/hero.png"].name, hero2);
        assert_eq!(seen_keep2, vec![BTreeSet::from([hero1, hero2])]);
        assert!(
            blocks2
                .iter()
                .any(|screen| screen.contains("pictures/hero.png") && screen.contains("400x200")),
            "expected reserved 400x200 image box on frame 1, got:\n{}",
            blocks2.join("\n---\n")
        );
    }
}
