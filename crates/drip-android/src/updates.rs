//! The releases on this phone. The engine's thread asks which one runs and says how it goes, and the app's own code brings the next
//! one. Both can happen at once, and the download goes on when the engine has failed: a broken release must not stop its repair.

use crate::engine::lock;
use crate::values::{Say, Wants};
use drip_engine::release::{Download, Error, List, Next, Release, Releases, Verify, sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex, TryLockError};
use std::time::Duration;

/// An app that has run for so long didn't crash at its start.
const WELL: Duration = Duration::from_secs(10);
/// After an error of the disk it's tried again so much later, and after a look at what the download is doing.
const AGAIN: Duration = Duration::from_secs(1);
const BUSY: Duration = Duration::from_millis(100);

/// What `drip release` put into the app, and where the ones from the network are kept.
pub struct Inside {
    pub folder: PathBuf,
    pub module: Vec<u8>,
    pub list: Vec<u8>,
    /// The public half of the second key.
    pub second: Vec<u8>,
    pub verify: Box<Verify>,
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
    is_new: bool,
    step: Step,
    /// When the user opened the app. `None` while it only works for a job.
    opened: Option<Duration>,
    /// The start is known to have ended well.
    well: bool,
    /// When something that went wrong is tried again.
    again: Duration,
    trouble: String,
}

/// How far the first screen is.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Step {
    Nothing,
    /// The renderer has it.
    Given,
    /// The user sees it.
    Drawn,
    /// And it's on the disk that the release is good.
    Good,
}

impl Running {
    /// Picks what runs, and gives its module. No other engine may still work with this folder. Without a `screen`, how it goes says
    /// nothing about the release until [`Running::opens`].
    pub fn start(
        inside: Inside,
        screen: bool,
        say: &mut dyn FnMut(&Say),
    ) -> Result<(Option<Self>, Vec<u8>), String> {
        let list = List::decode(&inside.list);
        let list = list.map_err(|why| format!("the list in the app: {why}"))?;
        // If the two don't belong together, nothing that the list promises is sure.
        if !matches!(&list.files[..], [file] if file.name == sha256(&inside.module)) {
            return Err("the module in the app isn't the one of its list".into());
        }
        let (mut number, mut made_for) = (list.number, list.short_name());
        let updates = find(&inside.folder);
        let mut held = lock(&updates);
        // A download that is on its way is over. The next look goes on where it was.
        *held = None;
        let start = if screen {
            Releases::start
        } else {
            Releases::start_unseen
        };
        let started = start(&inside.folder, list, inside.second, inside.verify);
        let (releases, release) = match started {
            Ok(started) => started,
            Err(why) => {
                say(&Say::Trouble(&format!("the releases: {why}")));
                return Ok((None, inside.module));
            }
        };
        if let Some(why) = releases.trouble() {
            say(&Say::Trouble(&format!("the releases: {why}")));
        }
        let mut modules = vec![inside.module];
        if let Some(Release { list, files }) = release {
            (number, made_for, modules) = (list.number, list.made_for, files);
        }
        let is_new = releases.is_new();
        *held = Some(Updates {
            releases,
            look: None,
        });
        drop(held);
        let running = Running {
            updates,
            number,
            made_for,
            is_new,
            step: Step::Nothing,
            opened: screen.then_some(Duration::ZERO),
            well: false,
            again: Duration::ZERO,
            trouble: String::new(),
        };
        running.tell(say);
        match (modules.pop(), modules.is_empty()) {
            (Some(module), true) => Ok((Some(running), module)),
            _ => Err(format!("release {number} hasn't one module")),
        }
    }

    /// Such as `3-1f0c`, as `drip release` calls its file with the lines.
    pub fn name(&self) -> String {
        format!("{}-{}", self.number, self.made_for)
    }

    fn tell(&self, say: &mut dyn FnMut(&Say)) {
        say(&Say::Release {
            number: self.number,
            made_for: &self.made_for,
            is_new: self.is_new,
        });
    }

    /// Nobody has seen it, so what it saves may still go.
    pub fn is_unsure(&self) -> bool {
        self.is_new && self.step != Step::Good
    }

    /// Nothing that it saves may be on the disk yet.
    pub fn is_new(&self) -> bool {
        self.is_new
    }

    /// Whether a newer release is whole on disk and waiting to start.
    pub fn has_ready(&self) -> bool {
        lock(&self.updates)
            .as_ref()
            .and_then(|it| it.releases.ready())
            .is_some()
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

    pub fn drawn(&mut self) {
        if self.step == Step::Given {
            self.step = Step::Drawn;
        }
    }

    /// Does what is due, `now` after the start. When the release has become good, this gives the saved values that may leave the phone.
    pub fn works(&mut self, now: Duration, say: &mut dyn FnMut(&Say)) -> Option<BTreeSet<String>> {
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
        if self.step == Step::Drawn {
            done = releases.shown();
            if done.is_ok() {
                gone = Some(releases.gone());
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
        }
        gone
    }

    /// How long nothing is due. `None` is for ever.
    pub fn rests(&self, now: Duration) -> Option<Duration> {
        let opened = self.opened?;
        let due = if self.step == Step::Drawn {
            self.again
        } else if !self.well {
            self.again.max(opened + WELL)
        } else {
            return None;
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
        if self.step != Step::Nothing {
            self.went_well(say);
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

/// Begins to look for an update, and gives its number and the first thing to ask for.
pub fn look(folder: &Path) -> Result<(i64, Wants), String> {
    static LAST: AtomicI64 = AtomicI64::new(0);
    let updates = find(folder);
    let mut held = lock(&updates);
    let updates = held.as_mut().ok_or(NOBODY)?;
    let number = LAST.fetch_add(1, Ordering::Relaxed) + 1;
    let (download, want) = Download::new(&updates.releases);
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

/// The server has sent all of them. Gives what to ask for next. With `look == 0`, checks whether a release is already waiting on disk.
pub fn came(folder: &Path, look: i64) -> Result<Wants, String> {
    if look == 0 {
        let updates = find(folder);
        let held = lock(&updates);
        let ready = held.as_ref().and_then(|it| it.releases.ready());
        return Ok(ready.map(Wants::Ready).unwrap_or(Wants::Nothing));
    }
    with(folder, look, |download, releases| {
        Ok(match download.ended(releases)? {
            Next::Get(want) => {
                let (loaded, total) = download.progress().unwrap_or((0, 0));
                Wants::Get {
                    want,
                    loaded,
                    total,
                }
            }
            Next::Ready => releases.ready().map(Wants::Ready).unwrap_or(Wants::Nothing),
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
    use drip_engine::release::{File, Key, Want, join, list_path};
    use drip_engine::saved::{Folders, ToyVault};
    use drip_engine::window::Window;
    use std::fs;
    use std::sync::mpsc::{Receiver, Sender, channel};

    /// A phone with one app. Its files go when the test is over.
    struct Place(PathBuf);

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
            Place(folder)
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
                    let vault = ToyVault::default();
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
            let (look, mut wants) = look(&self.releases())?;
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
                wants = came(&self.releases(), look)?;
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
            assert_eq!(came(&place.releases(), 0), Ok(Wants::Ready(ready)));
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
        let mut refused = release(5, "fn main() {}");
        refused.1 = b"nothing".into();
        refused.0.files[0] = File {
            name: sha256(&refused.1),
            size: 7,
        };
        for (bad, why) in [
            (release(2, bug), "no screen after a bug"),
            (release(3, ends), ""),
            (release(4, empty), ""),
            (refused, "refused"),
        ] {
            let number = bad.0.number;
            assert_eq!(place.brings_ready(&bad).number, number);
            for _ in 0..2 {
                let (ended, test) = place.runs(&app, true, |_, screens| {
                    // Until the engine has ended by itself. One that only shows nothing goes on, and the user leaves.
                    let most = if why.is_empty() { 200 } else { 20_000 };
                    let _ = screens.recv_timeout(Duration::from_millis(most));
                });
                let ended = ended.err().unwrap_or_default();
                assert!(ended.contains(why), "{number}: {ended}");
                assert_eq!(test.releases, [(number, true)]);
            }
            place.shows(&app, "one 0");
            let again = place.brings(&bad).unwrap_err();
            assert!(again.contains("didn't work"), "{again}");
        }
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
        let starts = || {
            let files = fs::read_dir(place.releases()).unwrap();
            let names = files.map(|it| it.unwrap().file_name().into_string().unwrap());
            names.filter(|it| it.ends_with(".starts")).count()
        };
        let start = || {
            let (running, _) = Running::start(place.inside(&app), true, &mut |_| {}).unwrap();
            running.unwrap()
        };
        let mut running = start();
        assert_eq!((starts(), running.rests(Duration::ZERO)), (1, Some(WELL)));
        let nearly = Duration::from_millis(9_999);
        running.works(nearly, &mut |_| {});
        assert_eq!(starts(), 1);
        // The download checks something, and the engine doesn't wait for it.
        let held = find(&place.releases());
        let busy = lock(&held);
        running.works(WELL, &mut |_| {});
        assert_eq!((starts(), running.rests(WELL)), (1, Some(BUSY)));
        drop(busy);
        running.works(WELL + BUSY, &mut |_| {});
        assert_eq!((starts(), running.rests(WELL + BUSY)), (0, None));
        // One that began for a job counts from when the user came.
        let (running, _) = Running::start(place.inside(&app), false, &mut |_| {}).unwrap();
        let mut running = running.unwrap();
        running.works(WELL, &mut |_| {});
        assert_eq!((starts(), running.rests(WELL)), (0, None));
        running.opens(WELL);
        assert_eq!((starts(), running.rests(WELL)), (1, Some(WELL)));
        running.works(WELL * 2, &mut |_| {});
        assert_eq!((starts(), running.rests(WELL * 2)), (0, None));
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
        assert!(look(&place.releases()).unwrap_err().contains("no engine"));
        place.shows(&app, "one 0");
        let (first, _) = look(&place.releases()).unwrap();
        let (second, _) = look(&place.releases()).unwrap();
        assert!(piece(&place.releases(), first, 0, b"a").is_err());
        piece(&place.releases(), second, 0, b"a").unwrap();
        // Another start picks anew.
        place.shows(&app, "one 0");
        assert!(came(&place.releases(), second).is_err());
        // One with a mistake is over too.
        let (third, _) = look(&place.releases()).unwrap();
        assert!(
            came(&place.releases(), third)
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
    }

    #[test]
    fn restart_presents_loading_flushes_saved_and_ignores_without_ready() {
        let place = Place::new("restart");
        let v1 = r#"
            saved count = 0
            state loading = false
            on App.active {
              if !loading {
                count += 1
                loading = true
              }
              Updates.restart()
            }
            screen Home() {
              if loading { text("updating {count}") } else { text("v1 {count}") }
            }
            fn main() { open(Home()) }
        "#;
        let v2 = r#"
            saved count = 0
            state loading = false
            screen Home() { text("v2 {count} {loading}") }
            fn main() { open(Home()) }
        "#;
        let app = release(1, v1);
        // Without a ready release, Updates.restart() does nothing.
        let (ended, test) = place.runs(&app, true, |inbox, screens| {
            sees(screens, "v1 0");
            sees(screens, "good");
            inbox.send(Came::News(vec![2]));
            sees(screens, "updating 1");
            // Still alive (not closed by restart).
            assert!(inbox.send(Came::News(vec![4])));
        });
        assert_eq!((ended, test.restarts), (Ok(()), 0));

        // With release 2 ready, Updates.restart() presents the loading screen, flushes saved, and emits Say::Restart once.
        let (ended, test) = place.runs(&app, true, |inbox, screens| {
            sees(screens, "v1 1");
            sees(screens, "good");
            assert_eq!(place.brings_ready(&release(2, v2)).number, 2);
            // Send Active twice (double trigger) — only one restart.
            inbox.send(Came::News(vec![2]));
            inbox.send(Came::News(vec![2]));
            sees(screens, "updating 2");
            sees(screens, "restart");
            ends(inbox);
        });
        assert_eq!((ended, test.restarts), (Ok(()), 1));
        // Next start runs v2 with saved count preserved and state reset to false.
        place.shows(&app, "v2 2 false");
    }

    #[test]
    fn restart_in_main_of_new_release_waits_for_shown_and_launches_next() {
        let place = Place::new("restart-main");
        let v1 = release(1, COUNTS);
        place.shows(&v1, "one 0");
        let v2 = r#"
            saved visits = 0
            screen Home() { text("v2 {visits}") }
            fn main() {
              visits += 10
              open(Home())
              Updates.restart()
            }
        "#;
        let v3 = r#"
            saved visits = 0
            screen Home() { text("v3 {visits}") }
            fn main() { open(Home()) }
        "#;
        assert_eq!(place.brings_ready(&release(2, v2)).number, 2);
        // Start v2 (on trial). While v2 is still unsure (draws=false), bring v3; restart must wait until Drawn -> shown!
        let (ended, test) = place.runs(&v1, false, |inbox, screens| {
            sees(screens, "v2 10");
            assert_eq!(place.brings_ready(&release(3, v3)).number, 3);
            // Not restarted yet while unsure.
            assert!(inbox.send(Came::News(vec![4])));
            // Now the user sees v2's first screen -> News::Drawn -> shown -> let_go -> Say::Restart!
            inbox.send(Came::News(vec![8]));
            sees(screens, "good");
            sees(screens, "restart");
            ends(inbox);
        });
        assert_eq!((ended, test.restarts), (Ok(()), 1));
        // Next start runs v3 (not a retry of v2!) with v2's saved visits = 10 intact!
        place.shows(&v1, "v3 10");
    }

    #[test]
    fn return_restart_waits_when_a_call_is_in_flight() {
        let place = Place::new("return-restart");
        let v1 = r#"
            effect Net { get() -> text }
            saved got = ""
            on App.background { got = Net.get() }
            screen Home() { text("v1 {got}") }
            fn main() { open(Home()) }
        "#;
        let v2 = r#"
            saved got = ""
            screen Home() { text("v2 {got}") }
            fn main() { open(Home()) }
        "#;
        let app = release(1, v1);
        let (ended, test) = place.runs(&app, true, |inbox, screens| {
            sees(screens, "v1 ");
            sees(screens, "good");
            // Start an effect call (like Permission.open_settings) that waits for an answer.
            inbox.send(Came::News(vec![3]));
            let call: u64 = loop {
                let line = screens
                    .recv_timeout(Duration::from_secs(5))
                    .expect("Net.get call");
                if let Some(rest) = line.strip_prefix("call ")
                    && let Some((id, effect)) = rest.split_once(' ')
                    && effect.ends_with("Net.get")
                {
                    break id.parse().unwrap();
                }
            };
            assert_eq!(place.brings_ready(&release(2, v2)).number, 2);
            // User returns (News::ReturnRestart = 13) while Net.get is still waiting: MUST NOT restart!
            inbox.send(Came::News(vec![13]));
            // Engine is still alive and delivers the answer to the waiting call!
            let answer = crate::values::tests::answer(
                call,
                &[drip_code::border::Value::Text("done".into())],
            );
            assert!(inbox.send(Came::News(answer)));
            sees(screens, "v1 done");
            // Now idle: News::ReturnRestart restarts cleanly!
            inbox.send(Came::News(vec![13]));
            sees(screens, "restart");
            ends(inbox);
        });
        assert_eq!((ended, test.restarts), (Ok(()), 1));
        place.shows(&app, "v2 done");
    }

    #[test]
    fn ready_is_visible_after_job_opens_screen() {
        let place = Place::new("job-ready");
        let app = release(1, &works("one", "wait(300ms)  done += 10"));
        place.shows(&app, "one 0");
        let mut next = release(2, &works("two", ""));
        next.0.important_at = 2;
        next.0.notes.insert("en".into(), "Important fix".into());
        assert_eq!(place.brings_ready(&next).number, 2);
        // A job starts on release 1 while release 2 waits in `next`, then the user opens the screen.
        let first = vec![Came::News(job_news(7, "main.Count", 60_000))];
        let (ended, test) = place.starts(&app, true, first, |inbox, screens| {
            inbox.send(Came::News(vec![7]));
            inbox.send(Came::Event(Window::begins()));
            sees(screens, "one 1");
            // `came(folder, 0)` reports release 2 immediately as Ready with weight and note.
            let ready = came(&place.releases(), 0).unwrap();
            match ready {
                Wants::Ready(it) => {
                    assert_eq!(it.number, 2);
                    assert_eq!(it.weight, drip_engine::release::Weight::Important);
                    assert_eq!(
                        it.notes.get("en").map(String::as_str),
                        Some("Important fix")
                    );
                }
                other => panic!("expected Ready after job opens screen, got {other:?}"),
            }
            sees(screens, "one 11");
        });
        assert_eq!(ended, Ok(()));
        assert!(test.releases.iter().all(|&it| it == (1, false)));
        assert_eq!(test.worked, [(7, None)]);
    }
}
