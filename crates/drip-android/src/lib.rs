//! The library in an Android app: runs a module that `drip` built, and joins the engine to the renderer in Kotlin. These nine
//! functions are the whole border. `android/engine/Engine.kt` is the other side of the first six, and `Updates.kt` of the rest.
//!
//! | Function | Thread | Does |
//! |---|---|---|
//! | `open` | main | Makes an engine and gives its number |
//! | `run` | the engine's | Gets the module and the folders, and works until the engine ends. Calls `present`, `measure`, `said`, `seal` and `unseal` of `Engine.kt`, and `verify` of `Updates.kt` |
//! | `send` | main | Puts an event of the renderer into the queue and returns at once |
//! | `tell` | any | The same for what isn't from the renderer, such as the answer of an effect. Says whether an engine takes it |
//! | `matches` | any | Checks a share and a rule against local facts |
//! | `close` | main | Ends the engine. Its number isn't used again |
//! | `look`, `piece`, `came` | one for the network | Begin to look for an update, take what the server sends, and say what is needed next. Call `wants` of `Updates.kt` |
//!
//! `drip replay` uses `app`, `replay` and `values` on a computer.
//!
//! Kotlin only has numbers and no addresses, so a wrong one does nothing. A panic or a mistake becomes an exception in Java.

#[cfg(not(panic = "unwind"))]
compile_error!("drip-android needs panic = \"unwind\" so panics cannot cross JNI");

#[forbid(unsafe_code)]
pub mod app;
#[forbid(unsafe_code)]
pub mod engine;
mod jni;
#[forbid(unsafe_code)]
pub mod pressure;
#[forbid(unsafe_code)]
pub mod replay;
#[cfg(any(test, feature = "edits"))]
#[forbid(unsafe_code)]
pub mod slow;
#[forbid(unsafe_code)]
mod updates;
#[forbid(unsafe_code)]
pub mod values;

// The plugins of the app, or none.
include!(concat!(env!("OUT_DIR"), "/plugins.rs"));

use drip_engine::saved::Folders;
use engine::{Came, Inbox, Runs};
use jni::{Env, Object};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::panic::{self, AssertUnwindSafe};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, Once, PoisonError};
use updates::Inside;

struct Engines {
    last: i64,
    open: BTreeMap<i64, Arc<Inbox>>,
}

static ENGINES: Mutex<Engines> = Mutex::new(Engines {
    last: 0,
    open: BTreeMap::new(),
});

fn engines() -> MutexGuard<'static, Engines> {
    ENGINES.lock().unwrap_or_else(PoisonError::into_inner)
}

fn find(number: i64) -> Option<Arc<Inbox>> {
    engines().open.get(&number).cloned()
}

thread_local! {
    /// What the last panic on this thread said, and where it was.
    static PANIC: RefCell<String> = const { RefCell::new(String::new()) };
}

/// A thread of a worker takes the time that the screen leaves, as Android's own `THREAD_PRIORITY_BACKGROUND` does.
fn in_background() {
    #[cfg(any(target_os = "android", target_os = "linux"))]
    {
        unsafe extern "C" {
            fn setpriority(which: i32, who: u32, priority: i32) -> i32;
        }
        // SAFETY: it takes three numbers. `PRIO_PROCESS` and 0 are the thread that calls it. If it can't, nothing changes.
        unsafe { setpriority(0, 0, 10) };
    }
}

/// Runs what is behind the border. A panic may not go on into Java, so it becomes an exception there.
fn guard<T: Default>(env: Env, work: impl FnOnce() -> Result<T, String>) -> T {
    static HOOK: Once = Once::new();
    HOOK.call_once(|| {
        panic::set_hook(Box::new(|info| {
            PANIC.with(|said| *said.borrow_mut() = info.to_string());
        }));
    });
    let result = panic::catch_unwind(AssertUnwindSafe(work));
    result
        .unwrap_or_else(|_| Err(PANIC.with(RefCell::take)))
        .unwrap_or_else(|why| {
            env.throw(&why);
            T::default()
        })
}

// SAFETY of the names: nothing else in the library is called like this. Java finds the functions by them, and
// `tools/android-library` checks that all of them are there.

#[unsafe(no_mangle)]
extern "system" fn Java_drip_engine_Engine_open(env: Env, _this: Object) -> i64 {
    guard(env, || {
        let mut engines = engines();
        engines.last += 1;
        let number = engines.last;
        engines.open.insert(number, Arc::default());
        Ok(number)
    })
}

/// A text of Kotlin that is the place of a folder.
fn folder(bytes: Vec<u8>) -> Result<PathBuf, String> {
    let path = String::from_utf8(bytes).map(PathBuf::from);
    path.map_err(|_| "a folder that isn't text".into())
}

/// What `drip native` wrote into this library. `drip built` looks for it in the finished file.
#[used]
static MADE: &str = env!("DRIP_MADE");

/// `parts` are the three folders for `saved`, what `drip native` wrote into the Kotlin of the app, or nothing without plugins, and nothing
/// for an engine that begins without a screen. With `updates` come those of [`Inside`]: the folder, the list and the second key.
#[unsafe(no_mangle)]
extern "system" fn Java_drip_engine_Engine_run(
    env: Env,
    this: Object,
    number: i64,
    module: Object,
    parts: Object,
    updates: Object,
    cap: i32,
    observes: i32,
) {
    guard(env, || {
        let Some(inbox) = find(number) else {
            return Ok(());
        };
        let module = env.read_all(module)?;
        let parts = env.read_all(parts)?;
        const WRONG: &str = "the parts of `run`";
        let (places, made, screen, runs) = if updates.is_null() {
            #[cfg(any(test, feature = "edits"))]
            let parsed = if let Some([files, device, cache, made, screen, lines]) =
                values::read_parts::<6>(&parts)
            {
                (
                    [files, device, cache],
                    made,
                    screen,
                    Runs::Dev {
                        module: &module,
                        lines,
                    },
                )
            } else {
                let [files, device, cache, made, screen] =
                    values::read_parts(&parts).ok_or(WRONG)?;
                ([files, device, cache], made, screen, Runs::Module(&module))
            };
            #[cfg(not(any(test, feature = "edits")))]
            let parsed = {
                let [files, device, cache, made, screen] =
                    values::read_parts(&parts).ok_or(WRONG)?;
                ([files, device, cache], made, screen, Runs::Module(&module))
            };
            parsed
        } else {
            let parts = values::read_parts(&parts).ok_or(WRONG)?;
            let [files, device, cache, made, screen, releases, list, second] = parts;
            let inside = Inside {
                folder: folder(releases)?,
                module,
                list,
                second,
                verify: env.verify(updates)?,
            };
            ([files, device, cache], made, screen, Runs::Releases(inside))
        };
        if !made.is_empty() && made != MADE.as_bytes() {
            return Err("the plugins in Kotlin and this library come from two runs of `drip native`. Build both again".into());
        }
        let [files, device, cache] = places;
        let (files, device, cache) = (folder(files)?, folder(device)?, folder(cache)?);
        let folders = Folders {
            files: &files,
            device: &device,
            cache: &cache,
        };
        let vault = env.vault(this)?;
        engine::run(
            &inbox,
            runs,
            !screen.is_empty(),
            &folders,
            vault,
            Plugins::new,
            &mut env.phone(this, cap as u32, observes != 0)?,
        )
    });
}

/// Puts the first bytes of a buffer into the queue, and says whether an engine still takes them.
fn put(env: Env, number: i64, bytes: Object, size: i32, came: fn(Vec<u8>) -> Came) -> bool {
    guard(env, || {
        let bytes = env.read(bytes, usize::try_from(size).unwrap_or(0))?;
        Ok(find(number).is_some_and(|inbox| inbox.send(came(bytes))))
    })
}

#[unsafe(no_mangle)]
extern "system" fn Java_drip_engine_Engine_send(
    env: Env,
    _this: Object,
    number: i64,
    event: Object,
    size: i32,
) {
    put(env, number, event, size, Came::Event);
}

#[unsafe(no_mangle)]
extern "system" fn Java_drip_engine_Engine_tell(
    env: Env,
    _this: Object,
    number: i64,
    news: Object,
    size: i32,
) -> u8 {
    // As Java writes a `Boolean`.
    put(env, number, news, size, Came::News).into()
}

#[unsafe(no_mangle)]
extern "system" fn Java_drip_engine_Engine_matches(
    env: Env,
    _this: Object,
    facts: Object,
    key: Object,
    share: i32,
    rule: Object,
) -> u8 {
    guard(env, || {
        Ok(updates::fits(
            &env.read_all(facts)?,
            &env.read_all(key)?,
            share,
            &env.read_all(rule)?,
        )
        .into())
    })
}

#[unsafe(no_mangle)]
extern "system" fn Java_drip_engine_Engine_close(env: Env, _this: Object, number: i64) {
    guard(env, || {
        let inbox = engines().open.remove(&number);
        if let Some(inbox) = inbox {
            inbox.close();
        }
        Ok(())
    });
}

// The three of `Updates.kt`. They work on a thread of their own, also when no engine runs any more.

/// Begins to look for an update, and gives its number. `wants` hears what to ask the server for.
#[unsafe(no_mangle)]
extern "system" fn Java_drip_engine_Updates_look(
    env: Env,
    this: Object,
    place: Object,
    channels: Object,
) -> i64 {
    guard(env, || {
        let channels = updates::channels(&env.read_all(channels)?)?;
        let (look, wants) = updates::look(&folder(env.read_all(place)?)?, channels.as_ref())?;
        env.wants(this, &wants)?;
        Ok(look)
    })
}

/// Takes the first bytes of a buffer, which are at this place of what was asked for.
#[unsafe(no_mangle)]
extern "system" fn Java_drip_engine_Updates_piece(
    env: Env,
    _this: Object,
    place: Object,
    look: i64,
    at: i64,
    bytes: Object,
    size: i32,
) {
    guard(env, || {
        let bytes = env.read(bytes, usize::try_from(size).unwrap_or(0))?;
        let at = u64::try_from(at).map_err(|_| "a place before the start")?;
        updates::piece(&folder(env.read_all(place)?)?, look, at, &bytes)
    });
}

/// The server has sent everything, or it hasn't the file. `wants` hears what comes next.
#[unsafe(no_mangle)]
extern "system" fn Java_drip_engine_Updates_came(
    env: Env,
    this: Object,
    place: Object,
    look: i64,
    there: u8,
) {
    guard(env, || {
        // As Java writes a `Boolean`.
        let wants = updates::came(&folder(env.read_all(place)?)?, look, there != 0)?;
        env.wants(this, &wants)
    });
}
