//! The library in an Android app: runs a module that `drip` built, and joins the engine to the renderer in Kotlin. These five
//! functions are the whole border, and `android/engine/Engine.kt` is the other side of it.
//!
//! | Function | Thread | Does |
//! |---|---|---|
//! | `open` | main | Makes an engine and gives its number |
//! | `run` | the engine's | Gets the module and the three folders for `saved`, and works until the engine ends. Calls `present`, `measure`, `said`, `seal` and `unseal` of `Engine.kt` |
//! | `send` | main | Puts an event of the renderer into the queue and returns at once |
//! | `tell` | any | The same for what isn't from the renderer, such as the answer of an effect |
//! | `close` | main | Ends the engine. Its number isn't used again |
//!
//! Kotlin only has numbers and no addresses, so a wrong one does nothing. A panic or a mistake becomes an exception in Java.

#[forbid(unsafe_code)]
mod app;
#[forbid(unsafe_code)]
mod engine;
mod jni;
#[forbid(unsafe_code)]
mod values;

// The plugins of the app, or none.
include!(concat!(env!("OUT_DIR"), "/plugins.rs"));

use drip_engine::saved::Folders;
use engine::{Came, Inbox};
use jni::{Env, Object};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::panic::{self, AssertUnwindSafe};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, Once, PoisonError};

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
// `tools/android-library` checks that all five are there.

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

#[unsafe(no_mangle)]
extern "system" fn Java_drip_engine_Engine_run(
    env: Env,
    this: Object,
    number: i64,
    module: Object,
    files: Object,
    device: Object,
    cache: Object,
) {
    guard(env, || {
        let Some(inbox) = find(number) else {
            return Ok(());
        };
        let module = env.read_all(module)?;
        let path = |folder| {
            let path = String::from_utf8(env.read_all(folder)?);
            path.map(PathBuf::from)
                .map_err(|_| "a folder that isn't text".to_string())
        };
        let (files, device, cache) = (path(files)?, path(device)?, path(cache)?);
        let folders = Folders {
            files: &files,
            device: &device,
            cache: &cache,
        };
        let vault = env.vault(this)?;
        engine::run(
            &inbox,
            &module,
            &folders,
            vault,
            Plugins::new,
            &mut env.phone(this)?,
        )
    });
}

/// Puts the first bytes of a buffer into the queue.
fn put(env: Env, number: i64, bytes: Object, size: i32, came: fn(Vec<u8>) -> Came) {
    guard(env, || {
        let bytes = env.read(bytes, usize::try_from(size).unwrap_or(0))?;
        if let Some(inbox) = find(number) {
            inbox.send(came(bytes));
        }
        Ok(())
    });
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
) {
    put(env, number, news, size, Came::News);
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
