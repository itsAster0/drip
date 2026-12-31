//! The engine's thread: takes what happened from the queue, and shows what that changed.

use crate::app::{self, App, LIMITS, Now, Rust, load};
use crate::replay::{Files, Recorder, Replays, To};
use crate::updates::{Inside, Running};
use crate::values::{News, Say, read};
use drip_engine::layout::{MOST_STROKE_POINTS, Measure};
use drip_engine::live::Paper;
use drip_engine::release::sha256;
use drip_engine::saved::{Folders, Saved, Vault};
use drip_plugin::{Plugins, Told};
use drip_vm::workers::{self, Workers};
use std::collections::BTreeSet;
use std::hash::{BuildHasher, RandomState};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant, SystemTime};

/// What the engine hasn't seen yet. The other threads only ever hold the lock to add one.
#[derive(Default)]
pub struct Inbox {
    waiting: Mutex<Waiting>,
    wake: Condvar,
}

#[derive(Default)]
struct Waiting {
    all: Vec<Came>,
    closed: bool,
}

/// Bytes from outside.
pub enum Came {
    /// An event of the renderer, as in docs/screen.md.
    Event(Vec<u8>),
    /// [`News`]
    News(Vec<u8>),
    /// From a plugin in Rust.
    Told(Told),
    /// From a `worker fn`.
    Worker(workers::Done),
}

impl From<Told> for News {
    fn from(told: Told) -> Self {
        match told {
            Told::Answer { call, results } => News::Answer { call, results },
            Told::Happened { event, inputs } => News::Happened { event, inputs },
            Told::Trouble(why) => News::Trouble(why),
        }
    }
}

pub fn lock<T>(of: &Mutex<T>) -> MutexGuard<'_, T> {
    of.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Inbox {
    /// Says whether an engine still takes it.
    pub fn send(&self, came: Came) -> bool {
        let mut waiting = lock(&self.waiting);
        if waiting.closed {
            return false;
        }
        if let Came::Event(incoming) = &came
            && let Some(Came::Event(previous)) = waiting.all.last_mut()
            && merge_strokes(previous, incoming)
        {
            self.wake.notify_one();
            return true;
        }
        waiting.all.push(came);
        self.wake.notify_one();
        true
    }

    /// Closes it when nothing waits. So whoever sends something knows for sure whether this engine or the next one has to do it.
    fn ends(&self) -> bool {
        let mut waiting = lock(&self.waiting);
        waiting.closed |= waiting.all.is_empty();
        waiting.closed
    }

    pub fn close(&self) {
        lock(&self.waiting).closed = true;
        self.wake.notify_one();
    }

    /// Waits for something to happen, but at most this long, and gives all there is, and whether it was closed.
    fn take(&self, most: Option<Duration>) -> (Vec<Came>, bool) {
        let quiet = |it: &mut Waiting| it.all.is_empty() && !it.closed;
        let waiting = lock(&self.waiting);
        let mut waiting = match most {
            None => (self.wake.wait_while(waiting, quiet)).unwrap_or_else(PoisonError::into_inner),
            Some(most) => {
                let woken = self.wake.wait_timeout_while(waiting, most, quiet);
                woken.unwrap_or_else(PoisonError::into_inner).0
            }
        };
        (std::mem::take(&mut waiting.all), waiting.closed)
    }

    /// Kotlin answers the language and zone on this thread. Leave every other message in order.
    pub fn answer(&self, call: u64) -> Option<News> {
        let mut waiting = lock(&self.waiting);
        let at = waiting.all.iter().position(|item| {
            matches!(item, Came::News(bytes)
            if bytes.first() == Some(&1) && bytes.get(1..9) == Some(&call.to_le_bytes()))
        })?;
        let Came::News(bytes) = &waiting.all[at] else {
            unreachable!()
        };
        let news = read(bytes).ok()?;
        waiting.all.remove(at);
        Some(news)
    }

    /// What has come since.
    fn more(&self) -> Vec<Came> {
        std::mem::take(&mut lock(&self.waiting).all)
    }
}

/// Combines two queued `strokes` events (nr 25) for the same node so the engine gets one batch when it catches up.
/// Uses the same thinning rule as `Strokes.kt` and `docs/screen.md`: when the batch is full (256 points) before adding a point,
/// every pinned point (first, last, every stroke start `time == 0`, and every point right before a `time == 0`) stays, and every
/// second interior point between them (starting with the first) is dropped.
pub fn merge_strokes(previous: &mut Vec<u8>, incoming: &[u8]) -> bool {
    const HEADER: usize = 7;
    const POINT: usize = 16;
    if previous.first() != Some(&25)
        || incoming.first() != Some(&25)
        || previous.len() < HEADER
        || incoming.len() < HEADER
        || previous[1..5] != incoming[1..5]
    {
        return false;
    }
    let old_count = u16::from_le_bytes([previous[5], previous[6]]) as usize;
    let new_count = u16::from_le_bytes([incoming[5], incoming[6]]) as usize;
    if old_count == 0
        || new_count == 0
        || previous.len() != HEADER + old_count * POINT
        || incoming.len() != HEADER + new_count * POINT
    {
        return false;
    }
    let mut count = old_count;
    for at in 0..new_count {
        if count == MOST_STROKE_POINTS {
            count = thin_stroke_bytes(previous, count);
        }
        let from = HEADER + at * POINT;
        previous.extend_from_slice(&incoming[from..from + POINT]);
        count += 1;
    }
    previous[5..7].copy_from_slice(&(count as u16).to_le_bytes());
    true
}

fn thin_stroke_bytes(buffer: &mut Vec<u8>, count: usize) -> usize {
    const HEADER: usize = 7;
    const POINT: usize = 16;
    let time_of = |buf: &[u8], index: usize| -> i32 {
        let at = HEADER + index * POINT + 12;
        i32::from_le_bytes([buf[at], buf[at + 1], buf[at + 2], buf[at + 3]])
    };
    let mut written = 0usize;
    let mut drop_next = false;
    for at in 0..count {
        let pinned =
            at == 0 || at == count - 1 || time_of(buffer, at) == 0 || time_of(buffer, at + 1) == 0;
        if pinned {
            drop_next = true;
        } else if drop_next {
            drop_next = false;
            continue;
        } else {
            drop_next = true;
        }
        if written != at {
            let src = HEADER + at * POINT;
            let dst = HEADER + written * POINT;
            buffer.copy_within(src..src + POINT, dst);
        }
        written += 1;
    }
    if written == count {
        written = 0;
        for at in 0..count {
            if at == 0 || at == count - 1 || at % 2 == 0 {
                if written != at {
                    let src = HEADER + at * POINT;
                    let dst = HEADER + written * POINT;
                    buffer.copy_within(src..src + POINT, dst);
                }
                written += 1;
            }
        }
    }
    buffer.truncate(HEADER + written * POINT);
    written
}

/// The app around the engine, as the engine's thread sees it.
pub trait Phone: Measure {
    fn observes(&self) -> bool {
        false
    }

    fn memory_cap(&self) -> u32 {
        u32::MAX
    }
    /// Shows a block of docs/screen.md.
    fn present(&mut self, block: &[u8]) -> Result<(), String>;
    /// An exception in it comes out at the next `present` or `is_well`.
    fn say(&mut self, say: &Say);
    /// What a picture off the screen is drawn on. Nothing where nobody can draw.
    fn paper(&mut self) -> Option<&mut dyn Paper> {
        None
    }
    /// For an engine that shows nothing.
    fn is_well(&mut self) -> Result<(), String> {
        Ok(())
    }
}

/// The folders whose files some engine has open. An activity can start again before the engine of the last one has written
/// everything, and two of them would damage the files.
static USED: Mutex<BTreeSet<PathBuf>> = Mutex::new(BTreeSet::new());
static FREE: Condvar = Condvar::new();

struct Using(PathBuf);

impl Using {
    fn new(folder: &Path) -> Self {
        let taken = |used: &mut BTreeSet<PathBuf>| used.contains(folder);
        let used = FREE.wait_while(lock(&USED), taken);
        let mut used = used.unwrap_or_else(PoisonError::into_inner);
        used.insert(folder.into());
        Using(folder.into())
    }
}

impl Drop for Using {
    fn drop(&mut self) {
        lock(&USED).remove(&self.0);
        FREE.notify_all();
    }
}

/// Closes what the plugins still have open, however the engine ends.
struct Ends(drip_plugin::App);

impl Drop for Ends {
    fn drop(&mut self) {
        self.0.ended();
    }
}

/// What an engine works with.
pub enum Runs<'a> {
    /// One module and never another one.
    Module(&'a [u8]),
    /// While developing: one module with its `.lines` table (`DRIPLINE\x01`).
    #[cfg(any(test, feature = "edits"))]
    Dev { module: &'a [u8], lines: Vec<u8> },
    /// The newest good release, or the one inside the app.
    Releases(Inside),
}

/// Works until the inbox is closed, or until it has neither a screen nor a job. What came before the close is still done, but not shown: Android
/// tells of the background and closes the app right after it, and a script may save something then. An error says why it can't go on. All that
/// waits is answered with one block, so an engine that is behind catches up. `folders` hold the `saved` values.
///
/// Without a `screen` it's here for the jobs that wait in the inbox. The screen goes when the user leaves, and comes when the app opens
/// meanwhile: then its renderer takes over.
pub fn run<P: Plugins + 'static>(
    inbox: &Arc<Inbox>,
    runs: Runs,
    mut screen: bool,
    folders: &Folders,
    vault: impl Vault,
    plugins: impl FnOnce(drip_plugin::App) -> P,
    phone: &mut dyn Phone,
) -> Result<(), String> {
    let began = Instant::now();
    let now = || {
        let clock = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH);
        Now {
            clock: clock.map_or(0, |it| it.as_millis() as i64),
            run: began.elapsed(),
        }
    };
    // It goes after the app, which writes the last values when it goes.
    let _using = Using::new(folders.files);
    #[cfg_attr(not(any(test, feature = "edits")), allow(unused_mut))]
    let mut dev_lines: Option<Vec<u8>> = None;
    let started;
    let mut since = None;
    let (mut release, bytes): (_, &[u8]) = match runs {
        Runs::Module(module) => (None, module),
        #[cfg(any(test, feature = "edits"))]
        Runs::Dev { module, lines } => {
            dev_lines = Some(lines);
            (None, module)
        }
        Runs::Releases(inside) => {
            let (release, module, its) = Running::start(inside, screen, &mut |it| phone.say(it))?;
            since = Some(its);
            started = module;
            (release, &started)
        }
    };
    let module = match load(bytes) {
        Ok(module) => module,
        Err(why) => {
            if let Some(release) = &mut release {
                release.failed();
            }
            return Err(why);
        }
    };
    let wait = crate::updates::LOCK_WAIT;
    let saved = match since {
        Some(since) => Saved::open_since(folders, vault, wait, since),
        None => Saved::open_for(folders, vault, wait),
    };
    let saved = match saved {
        Ok(saved) => saved,
        Err(drip_engine::saved::Error::Disk(std::io::ErrorKind::WouldBlock)) => {
            return Err("the saved values folder is in use by another process".into());
        }
        Err(other) => {
            if let Some(release) = &mut release {
                release.failed();
            }
            return Err(format!("the saved values: {other}"));
        }
    };
    let outside = inbox.clone();
    let own = drip_plugin::App::new(move |told| {
        outside.send(Came::Told(told));
    });
    let _ends = Ends(own.clone());
    let rust = Rust {
        inbox: inbox.clone(),
        plugins: Box::new(plugins(own.clone())),
        app: own,
    };
    let name = release.as_ref().map(Running::name).unwrap_or_default();
    let files = Files::new(folders.device);
    let to = files.begin().map(|(file, before)| (To::File(file), before));
    let asks_lately = || module.effects.iter().any(|it| it.name == app::LATELY);
    let to = to.or_else(|| asks_lately().then_some((To::Memory, false)));
    let recorder = to.map(|(to, before)| {
        let sha = sha256(bytes).to_string();
        let random = RandomState::new().hash_one(began);
        Recorder::new(&module, &sha, &name, now(), random, to, before)
    });
    let replays = Replays {
        files: Some(files),
        recorder,
    };

    let mut app = App::with_lines(
        module,
        Some(saved),
        now(),
        Some(rust),
        name,
        replays,
        dev_lines.as_deref(),
        phone,
    );
    if let Some(release) = &mut release {
        let sizes = release.air_sizes();
        if !sizes.is_empty() {
            app.set_air_sizes(sizes);
        }
        release.set_waits_ready(app.uses_updates_ready());
        if let Some(wait) = app.ready_wait() {
            release.set_ready_wait(wait);
        }
        if app.updates_ready() {
            release.mark_ready();
        }
    }
    let outside = inbox.clone();
    let config = workers::Config {
        begins: crate::priority::in_background,
        ..workers::Config::for_app(LIMITS, app.settings())
    };
    let sink = move |done| {
        outside.send(Came::Worker(done));
    };
    app.work_beside(Workers::new(config, Arc::new(sink)));
    let mut most = None;
    // The screen is gone, and the phone doesn't know yet whether the engine goes on.
    let mut left = false;
    // A ready release starts after this one. It ends as when it's closed, so what came before is still done.
    let mut restarts = false;
    let observes = phone.observes();
    let mut last = None;
    let mut sample = |app: &App, phone: &mut dyn Phone| {
        let flags = app.usage().flags();
        if last.replace(flags) != Some(flags) {
            phone.say(&Say::Memory(flags));
        }
    };
    let ended: Result<(), String> = (|| {
        loop {
            let (mut all, closed) = inbox.take(most);
            if closed && all.is_empty() {
                break;
            }
            let idle = all.is_empty();
            app.at(now(), phone);
            // What the phone answers at once, such as its language, has come by now and belongs into the same frame. Only one more look,
            // so nobody who tells something all the time holds a frame back.
            for look in 0..2 {
                if look == 1 {
                    all = inbox.more();
                }
                for came in all.drain(..) {
                    match came {
                        Came::Event(bytes) => app
                            .deliver(&bytes, phone)
                            .map_err(|wrong| format!("an event with a mistake: {wrong:?}"))?,
                        Came::News(bytes) => {
                            let news = read(&bytes)
                                .map_err(|at| format!("news with a mistake at {at}"))?;
                            if news == News::Returns {
                                let ready = (release.as_ref())
                                    .is_some_and(|it| it.has_ready() && !it.is_unsure());
                                restarts |= screen && ready && app.is_idle() && app.flush(phone);
                                if !restarts {
                                    app.hear(News::Active, phone);
                                }
                                continue;
                            }
                            if release.is_some() && matches!(news, News::Edit(_)) {
                                // Whoever comes that far in an app with updates must not get around the signature.
                                phone.say(&Say::Trouble("an app with updates takes no edit"));
                                continue;
                            }
                            let leaves = news == News::Background;
                            if let (News::Drawn, Some(release)) = (&news, &mut release) {
                                release.drawn(began.elapsed());
                            }
                            if news == News::Leaves && screen {
                                (screen, left) = (false, true);
                            }
                            if news == News::Renderer && !screen {
                                (screen, left) = (true, false);
                                if let Some(release) = &mut release {
                                    release.opens(began.elapsed());
                                }
                            }
                            app.hear(news, phone);
                            if leaves {
                                if let Some(release) = &mut release {
                                    if app.updates_ready() {
                                        release.mark_ready();
                                    }
                                    if release.waiting_for_ready()
                                        && let Some(bug) = app.bug()
                                    {
                                        return Err(format!(
                                            "the release had a bug before Updates.ready(): {bug}"
                                        ));
                                    }
                                    if app.bug().is_none()
                                        && let Some(gone) =
                                            release.promote_now(&mut |it| phone.say(it))
                                    {
                                        app.stays(gone);
                                    }
                                }
                                app.flush(phone);
                                if let Some(release) = &mut release {
                                    release.went_well(&mut |it| phone.say(it));
                                }
                            }
                        }
                        Came::Told(told) => app.hear(told.into(), phone),
                        Came::Worker(done) => app.worked(done, phone),
                    }
                }
            }
            app.work(phone);
            app.draw_stills(phone);
            if std::mem::take(&mut app.done) && screen {
                (screen, left) = (false, true);
                app.leaves(phone);
            }
            if left
                && let Some(release) = &mut release
                && release.waiting_for_ready()
            {
                if let Some(bug) = app.bug() {
                    return Err(format!(
                        "the release had a bug before Updates.ready(): {bug}"
                    ));
                }
                if let Some(gone) = release.promote_now(&mut |it| phone.say(it)) {
                    app.stays(gone);
                }
            }
            // A release that nobody has seen is held back, so what a job saves would be lost. It ends with its screen.
            if closed || left && release.as_ref().is_some_and(Running::is_unsure) {
                // Whoever sends something from now on needs another engine.
                inbox.close();
                break;
            }
            if screen {
                if observes {
                    sample(&app, phone);
                }
                app.present(phone)?;
            } else {
                #[cfg(any(test, feature = "edits"))]
                app.cancel_slow();
                phone.is_well()?;
                app.note(None);
                if !app.has_jobs() && inbox.ends() {
                    break;
                }
                if std::mem::take(&mut left) {
                    app.flush(phone);
                    if let Some(release) = &mut release {
                        release.ended(&mut |it| phone.say(it));
                    }
                    phone.say(&Say::Left);
                }
            }
            if let Some(release) = &mut release {
                if let Some(wait) = app.ready_wait() {
                    release.set_ready_wait(wait);
                }
                if app.updates_ready() {
                    release.mark_ready();
                }
                if app.shows_something() {
                    release.given(&mut |it| phone.say(it));
                }
                if release.waiting_for_ready()
                    && let Some(bug) = app.bug()
                {
                    return Err(format!(
                        "the release had a bug before Updates.ready(): {bug}"
                    ));
                }
                if let Some(gone) = release.works(began.elapsed(), &mut |it| phone.say(it)) {
                    app.stays(gone);
                }
            }
            if app.wants_restart() {
                if screen
                    && let Some(release) = &mut release
                    && release.has_ready()
                    && release.waiting_for_ready()
                    && app.bug().is_none()
                    && let Some(gone) = release.promote_now(&mut |it| phone.say(it))
                {
                    app.stays(gone);
                }
                // A job has no screen, and a new release is never tried without one.
                let ready = release.as_ref().filter(|it| screen && it.has_ready());
                // What nobody has seen may still be undone, and holds back what it saves. So this waits until it's good.
                if !ready.is_some_and(Running::is_unsure) {
                    restarts |= ready.is_some() && app.flush(phone);
                    if !restarts {
                        app.no_restart(phone);
                        most = Some(Duration::ZERO);
                        continue;
                    }
                }
            }
            if restarts {
                inbox.close();
                continue;
            }
            // The first round only shows. Cleanup waits until nothing else came.
            let more = if idle { app.clean(phone) } else { true };
            if observes && idle && screen {
                sample(&app, phone);
            }
            most = if more {
                Some(Duration::ZERO)
            } else {
                let release = release.as_ref().and_then(|it| it.rests(began.elapsed()));
                app.rests(now()).into_iter().chain(release).min()
            };
        }
        Ok(())
    })();
    app.stop_listening(phone);
    if let Err(why) = ended {
        if let Some(release) = &mut release {
            release.failed();
        }
        return Err(why);
    }
    if let Some(release) = &mut release {
        if release.waiting_for_ready() {
            if let Some(bug) = app.bug() {
                release.failed();
                return Err(format!(
                    "the release had a bug before Updates.ready(): {bug}"
                ));
            }
            if let Some(gone) = release.promote_now(&mut |it| phone.say(it)) {
                app.stays(gone);
                app.flush(phone);
            }
        }
        release.ended(&mut |it| phone.say(it));
    }
    if restarts {
        app.record_restart();
        phone.say(&Say::Restart);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Plugins;
    use crate::app::tests::{Test, demo, module};
    use crate::values::tests::answer;
    use drip_code::border::Value;
    use drip_engine::saved::ToyVault;
    use drip_engine::values::{put_all, put_text};
    use drip_engine::window::Window;
    use std::sync::mpsc::{Sender, channel};

    /// Tells what is on the screen after each block.
    struct Shows(Test, Sender<String>);

    impl Measure for Shows {
        fn measure(&mut self, questions: &[u8]) -> Vec<u8> {
            self.0.measure(questions)
        }
    }

    impl Phone for Shows {
        fn present(&mut self, block: &[u8]) -> Result<(), String> {
            self.0.present(block)?;
            let _ = self.1.send(self.0.window.screen.to_string());
            Ok(())
        }

        fn say(&mut self, say: &Say) {
            self.0.say(say);
        }
    }

    /// Goes with its files when the test is over.
    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Self {
            let name = format!("drip-android-{name}-{}", std::process::id());
            Folder(std::env::temp_dir().join(name))
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn runs(
        inbox: &Arc<Inbox>,
        app: &[u8],
        folder: &Folder,
        shown: Sender<String>,
    ) -> Result<(), String> {
        let phone = &mut Shows(Test::default(), shown);
        let [files, device, cache] = ["files", "device", "cache"].map(|name| folder.0.join(name));
        let folders = Folders {
            files: &files,
            device: &device,
            cache: &cache,
        };
        let ended = run(
            inbox,
            Runs::Module(app),
            true,
            &folders,
            ToyVault::default(),
            Plugins::new,
            phone,
        );
        phone.0.troubles.iter().for_each(|it| println!("{it}"));
        ended
    }

    #[test]
    fn works_until_it_is_closed_or_the_user_leaves() {
        let app = demo();
        for last in [None, Some(vec![8])] {
            let folder = Folder::new("ends");
            let (shown, screens) = channel();
            let inbox = Arc::new(Inbox::default());
            std::thread::scope(|scope| {
                let engine = scope.spawn(|| runs(&inbox, &app, &folder, shown));
                inbox.send(Came::Event(Window::begins()));
                assert!(screens.recv().unwrap().contains("\"Row 1\""));
                match last {
                    None => inbox.close(),
                    Some(back) => assert!(inbox.send(Came::Event(back))),
                }
                assert_eq!(engine.join().unwrap(), Ok(()));
            });
        }
    }

    #[test]
    fn only_an_app_that_asks_for_it_is_written_down() {
        let app = |asks: &str| {
            module(&format!(
                r#"
                state got = ""
                screen Home() {{ text("Got {{got}}") }}
                fn main() {{
                  open(Home())
                  wait(1ms)
                  got = "{{Replay.{asks}() != nil}}"
                }}
                "#
            ))
        };
        for (asks, want) in [("lately", "Got true"), ("now", "Got false")] {
            let app = app(asks);
            let folder = Folder::new(asks);
            let (shown, screens) = channel();
            let inbox = Arc::new(Inbox::default());
            std::thread::scope(|scope| {
                let engine = scope.spawn(|| runs(&inbox, &app, &folder, shown));
                inbox.send(Came::Event(Window::begins()));
                let last = screens.iter().find(|it| !it.contains("\"Got \""));
                inbox.close();
                assert!(last.unwrap().contains(want), "{asks}");
                assert_eq!(engine.join().unwrap(), Ok(()));
            });
            assert!(!folder.0.join("device/replay").exists());
        }
    }

    #[test]
    fn damage_ends_it_with_a_message() {
        let folder = Folder::new("damage");
        let ends = |app: &[u8], came| {
            let inbox = Arc::new(Inbox::default());
            inbox.send(came);
            runs(&inbox, app, &folder, channel().0).unwrap_err()
        };
        let app = demo();
        assert!(ends(&app, Came::Event(vec![1, 2])).contains("at: 1"));
        assert!(ends(&app, Came::News(vec![1, 2])).contains("at 1"));
        assert!(ends(b"nothing", Came::News(vec![2])).contains("refused"));
        // Nobody could do anything in an app without a screen.
        let blank = module(
            r#"
            state all: [int] = []
            screen Home() { text("{all.len}") }
            fn main() {
              if all[3] > 0 { open(Home()) }
            }
            "#,
        );
        let why = ends(&blank, Came::News(vec![2]));
        assert!(
            why.starts_with("the app has no screen after a bug Range"),
            "{why}"
        );
    }

    /// The second engine begins while the first one still writes, as when Android starts the activity again.
    #[test]
    fn what_is_saved_is_there_for_the_next_engine() {
        let app = module(
            r#"
            saved visits = 0
            saved(in: .cache) seen = 0
            saved(in: .device) starts = 0
            on App.background {
              visits += 1
              seen += 1
              starts += 1
            }
            screen Home() { text("{visits} visits {seen} {starts}") }
            fn main() { open(Home()) }
            "#,
        );
        let folder = Folder::new("saved");
        for visits in 0..5 {
            // Before the last start the phone clears its cache.
            let seen = if visits == 4 { 0 } else { visits };
            if seen != visits {
                std::fs::remove_dir_all(folder.0.join("cache")).unwrap();
            }
            let (shown, screens) = channel();
            let inbox = Arc::new(Inbox::default());
            std::thread::scope(|scope| {
                scope.spawn(|| runs(&inbox, &app, &folder, shown));
                inbox.send(Came::Event(Window::begins()));
                let screen = screens.recv().unwrap();
                let text = format!("\"{visits} visits {seen} {visits}\"");
                assert!(screen.contains(&text), "{screen}");
                inbox.send(Came::News(vec![3]));
                let more = visits + 1;
                let more = format!("\"{more} visits {} {more}\"", seen + 1);
                assert!(screens.recv().unwrap().contains(&more));
                inbox.close();
            });
        }
    }

    /// Android closes the app right after it told of the background, so a busy engine finds both at once.
    #[test]
    fn what_came_before_the_close_is_done() {
        let app = module(
            r#"
            saved visits = 0
            on App.background { visits += 1 }
            screen Home() { text("{visits} visits") }
            fn main() { open(Home()) }
            "#,
        );
        let folder = Folder::new("closed");
        for _ in 0..3 {
            let (shown, screens) = channel();
            let inbox = Arc::new(Inbox::default());
            inbox.send(Came::Event(Window::begins()));
            inbox.send(Came::News(vec![3]));
            inbox.close();
            assert_eq!(runs(&inbox, &app, &folder, shown), Ok(()));
            assert!(screens.recv().is_err(), "nobody sees it any more");
        }
        let (shown, screens) = channel();
        let inbox = Arc::new(Inbox::default());
        std::thread::scope(|scope| {
            scope.spawn(|| runs(&inbox, &app, &folder, shown));
            inbox.send(Came::Event(Window::begins()));
            let screen = screens.recv();
            inbox.close();
            assert!(screen.unwrap().contains("\"3 visits\""));
        });
    }

    /// The engine ends right after its work then, and a replay would say that the app did less on the phone.
    #[test]
    fn a_recording_without_a_screen_has_what_came_last() {
        let app = module(
            r#"
            effect Bell { tell(what: text)  on pressed: text }
            on Bell.pressed { what => Bell.tell(what) }
            screen Home() { text("home") }
            fn main() { open(Home()) }
            "#,
        );
        let folder = Folder::new("woken");
        let device = folder.0.join("device");
        Files::new(&device).record(true).unwrap();
        let inbox = Arc::new(Inbox::default());
        let mut wakes = vec![12];
        wakes.extend(1u64.to_le_bytes());
        wakes.extend(9_000u64.to_le_bytes());
        put_text(&mut wakes, "main.Bell.pressed");
        put_all(&mut wakes, &[Value::Text("a".into())]);
        inbox.send(Came::News(wakes));
        let folders = Folders {
            files: &folder.0.join("files"),
            device: &device,
            cache: &folder.0.join("cache"),
        };
        run(
            &inbox,
            Runs::Module(&app),
            false,
            &folders,
            ToyVault::default(),
            Plugins::new,
            &mut Test::default(),
        )
        .unwrap();
        let text = Files::new(&device).read("now").unwrap();
        let lines: Vec<&str> = text.lines().skip(5).collect();
        let what = lines
            .iter()
            .map(|it| it.trim_start_matches(|it: char| it.is_ascii_digit()));
        let want = [
            " start",
            " wakes main.Bell.pressed 9000 \"a\"",
            "> tell main.Bell.tell",
        ];
        assert_eq!(what.collect::<Vec<_>>(), want, "{text}");
    }

    /// `crates/drip/tests/native.rs` builds this library with the plugins of an app and runs it here with the app.
    #[test]
    #[ignore = "it needs an app"]
    fn an_app_with_its_plugins() {
        let app = std::fs::read(std::env::var("DRIP_MODULE").unwrap()).unwrap();
        let folder = Folder::new("plugins");
        let (shown, screens) = channel();
        let inbox = Arc::new(Inbox::default());
        std::thread::scope(|scope| {
            scope.spawn(|| println!("{:?}", runs(&inbox, &app, &folder, shown)));
            inbox.send(Came::News(vec![2]));
            inbox.send(Came::Event(Window::begins()));
            // It ends with "over". An answer that never comes leaves the last screen for the message.
            let mut last = String::new();
            while !last.contains("\"over\"") {
                match screens.recv_timeout(Duration::from_secs(20)) {
                    Ok(screen) => last = screen,
                    Err(_) => break,
                }
            }
            inbox.close();
            assert!(last.contains("\"all good\""), "{last}");
        });
    }

    /// The language and the time zone would otherwise be wrong in the first frame.
    #[test]
    fn what_the_phone_answers_at_once_is_in_the_same_frame() {
        struct Answers(Shows, Arc<Inbox>, bool);
        impl Measure for Answers {
            fn measure(&mut self, questions: &[u8]) -> Vec<u8> {
                self.0.measure(questions)
            }
        }
        impl Phone for Answers {
            fn present(&mut self, block: &[u8]) -> Result<(), String> {
                self.0.present(block)
            }
            fn say(&mut self, say: &Say) {
                if let Say::Worked { why, .. } = say {
                    assert_eq!(*why, None);
                    self.1.send(Came::News(vec![7]));
                    self.1.send(Came::News(vec![2]));
                    self.1.send(Came::Event(Window::begins()));
                }
                if let Say::Call { call, effect, .. } = say {
                    let reply = match *effect {
                        "Phone.zone" => Value::List(vec![Value::Int(19_800_000)]),
                        "Phone.language" => {
                            let mut table: Vec<_> =
                                "en|0123456789|.|,|331|-|0%|h:mm a|d MMM y|d MMMM y|am|pm|1"
                                    .split('|')
                                    .map(|s| Value::Text(s.into()))
                                    .collect();
                            if self.2 {
                                table[10] = Value::Text("AM".into());
                            }
                            self.2 = true;
                            table.resize(59, Value::Text(String::new()));
                            Value::List(table)
                        }
                        _ => panic!("{effect}"),
                    };
                    self.1.send(Came::News(answer(*call, &[reply])));
                }
            }
        }
        let app = crate::app::tests::module_with(
            r#"
            use more
            state worked = ""
            job Ring(every: 1h) { worked = Clock.epoch().show() }
            state first = ""
            state active = ""
            on App.active { active = Clock.epoch().show() }
            screen Home() { text("{first} job {worked} then {active}") }
            fn main() { first = Clock.epoch().show()  open(Home()) }
            "#,
            crate::app::jobs::tests::MORE,
        );
        let (folder, inbox) = (Folder::new("answers"), Arc::new(Inbox::default()));
        let folders = Folders {
            files: &folder.0,
            device: &folder.0.join("device"),
            cache: &folder.0.join("cache"),
        };
        let (shown, screens) = channel();
        inbox.send(Came::News(crate::values::tests::job(
            1,
            "main.Ring",
            60_000,
        )));
        let phone = &mut Answers(Shows(Test::default(), shown), inbox.clone(), false);
        let ends = inbox.clone();
        let first = std::thread::spawn(move || {
            let first = screens.recv_timeout(Duration::from_secs(20));
            ends.close();
            first.unwrap()
        });
        run(
            &inbox,
            Runs::Module(&app),
            false,
            &folders,
            ToyVault::default(),
            Plugins::new,
            phone,
        )
        .unwrap();
        let screen = first.join().unwrap();
        assert!(
            screen.contains("5:30 am job 5:30 am then 5:30 AM"),
            "{screen}"
        );
    }

    /// One that waits for time asks nobody to wake it.
    #[test]
    fn time_goes_on_by_itself() {
        let app = module(
            r#"
            state turns = 0
            on every(5ms) { turns += 1 }
            screen Home() { text("{turns} turns") }
            fn main() { open(Home()) }
            "#,
        );
        let folder = Folder::new("time");
        let (shown, screens) = channel();
        let inbox = Arc::new(Inbox::default());
        std::thread::scope(|scope| {
            scope.spawn(|| runs(&inbox, &app, &folder, shown));
            inbox.send(Came::Event(Window::begins()));
            let mut screens = screens.iter();
            assert!(screens.any(|it| it.contains("\"4 turns\"")));
            inbox.close();
        });
    }

    #[test]
    fn inbox_merges_queued_strokes_and_thins_evenly_keeping_stroke_boundaries() {
        let packet = |node: u32, items: &[(f32, f32, f32, i32)]| {
            let mut bytes = vec![25u8];
            bytes.extend(node.to_le_bytes());
            bytes.extend((items.len() as u16).to_le_bytes());
            for &(x, y, force, time) in items {
                bytes.extend(x.to_le_bytes());
                bytes.extend(y.to_le_bytes());
                bytes.extend(force.to_le_bytes());
                bytes.extend(time.to_le_bytes());
            }
            bytes
        };

        // 1. Two small batches for the same node combine; a different node stays separate.
        let inbox = Inbox::default();
        assert!(inbox.send(Came::Event(packet(
            7,
            &[(0.0, 0.0, 0.5, 0), (4.0, 8.0, 0.5, 4)]
        ))));
        assert!(inbox.send(Came::Event(packet(
            7,
            &[(8.0, 16.0, 0.5, 8), (12.0, 24.0, 0.5, 12)]
        ))));
        assert!(inbox.send(Came::Event(packet(9, &[(1.0, 2.0, 0.5, 0)]))));
        let queued = inbox.more();
        assert_eq!(queued.len(), 2);
        let Came::Event(first) = &queued[0] else {
            panic!("expected strokes event");
        };
        let drip_engine::layout::Event::Strokes { node, points } =
            drip_engine::layout::Event::read(first).unwrap()
        else {
            panic!("expected decoded strokes");
        };
        assert_eq!(node, 7);
        assert_eq!(
            points.iter().map(|point| point.time).collect::<Vec<_>>(),
            vec![0, 4, 8, 12]
        );

        // 2. One long curve (300 points, split 150 + 150): thins evenly across 0..=255 to [0, 2, 4, ..., 254, 255] + 256..=299 (173 points).
        let curve: Vec<(f32, f32, f32, i32)> = (0..300)
            .map(|step| (step as f32, ((step * 7) % 100) as f32, 0.5, step))
            .collect();
        assert!(inbox.send(Came::Event(packet(7, &curve[..150]))));
        assert!(inbox.send(Came::Event(packet(7, &curve[150..]))));
        let queued = inbox.more();
        assert_eq!(queued.len(), 1);
        let Came::Event(merged) = &queued[0] else {
            panic!("expected merged curve");
        };
        let drip_engine::layout::Event::Strokes { points, .. } =
            drip_engine::layout::Event::read(merged).unwrap()
        else {
            panic!("expected decoded curve");
        };
        let mut expected_curve: Vec<i32> = (0..=254).step_by(2).collect();
        expected_curve.push(255);
        expected_curve.extend(256..300);
        assert_eq!(points.len(), expected_curve.len());
        assert_eq!(
            points.iter().map(|point| point.time).collect::<Vec<_>>(),
            expected_curve
        );
        assert_eq!(
            points
                .iter()
                .map(|point| point.y as i32)
                .collect::<Vec<_>>(),
            expected_curve
                .iter()
                .map(|step| (step * 7) % 100)
                .collect::<Vec<_>>()
        );

        // 3. Three strokes in one batch (100 pts at y=10, 3 pts at y=20, 160 pts at y=30; total 263 pts, split 120 + 143):
        // every stroke start (time == 0) and stroke end (99, 10, 159) stays intact.
        let mut three = Vec::new();
        for step in 0..100 {
            three.push((step as f32, 10.0, 0.5, step));
        }
        three.push((0.0, 20.0, 0.5, 0));
        three.push((5.0, 20.0, 0.5, 5));
        three.push((10.0, 20.0, 0.5, 10));
        for step in 0..160 {
            three.push((step as f32, 30.0, 0.5, step));
        }
        assert!(inbox.send(Came::Event(packet(7, &three[..120]))));
        assert!(inbox.send(Came::Event(packet(7, &three[120..]))));
        let queued = inbox.more();
        assert_eq!(queued.len(), 1);
        let Came::Event(merged) = &queued[0] else {
            panic!("expected merged three strokes");
        };
        let drip_engine::layout::Event::Strokes { points, .. } =
            drip_engine::layout::Event::read(merged).unwrap()
        else {
            panic!("expected decoded three strokes");
        };
        let mut expected_three: Vec<(i32, i32)> = Vec::new();
        for step in (0..=98).step_by(2) {
            expected_three.push((10, step));
        }
        expected_three.push((10, 99));
        expected_three.push((20, 0));
        expected_three.push((20, 10));
        for step in (0..=150).step_by(2) {
            expected_three.push((30, step));
        }
        expected_three.push((30, 152));
        for step in 153..160 {
            expected_three.push((30, step));
        }
        assert_eq!(points.len(), expected_three.len());
        assert_eq!(
            points
                .iter()
                .map(|point| (point.y as i32, point.time))
                .collect::<Vec<_>>(),
            expected_three
        );
    }
}
