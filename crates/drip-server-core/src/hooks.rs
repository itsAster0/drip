//! A request can stop waiting for a function. Its place stays with the
//! function, even if it never comes back.
use crate::{
    Action, Context, Core, Trouble,
    http::{self, Answer, Head},
};
use std::{
    cell::Cell,
    io,
    panic::{self, AssertUnwindSafe},
    sync::{
        Arc, Condvar, Mutex, Once,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};

/// An identity and the rights to lend to one request or job.
#[derive(Clone)]
pub struct Actor {
    pub name: String,
    pub apps: Vec<String>,
    pub channels: Vec<String>,
    pub actions: Vec<Action>,
}

impl Actor {
    /// Names and actions have the same meaning as in [Core::context].
    pub fn new(name: &str, apps: &[&str], channels: &[&str], actions: &[Action]) -> Self {
        let names = |items: &[&str]| items.iter().map(|s| s.to_string()).collect();
        Self {
            name: name.into(),
            apps: names(apps),
            channels: names(channels),
            actions: actions.to_vec(),
        }
    }

    pub(crate) fn lend<T>(
        &self,
        core: &Core,
        run: impl FnOnce(Context<'_>) -> T,
    ) -> Result<T, Trouble> {
        let apps: Vec<_> = self.apps.iter().map(String::as_str).collect();
        let channels: Vec<_> = self.channels.iter().map(String::as_str).collect();
        Ok(run(core.context(
            &self.name,
            &apps,
            &channels,
            &self.actions,
        )?))
    }
}

/// A request for a route. HEAD calls GET. The query excludes the leading question mark.
pub struct Request {
    pub method: String,
    pub path: Vec<String>,
    pub query: String,
    pub(crate) headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Request {
    /// Looks up the first value without regard to case. Authorization is never forwarded.
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }
}

/// An answer with up to 32 headers. The server supplies the message framing.
pub struct Response {
    pub status: u16,
    pub content_type: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Response {
    /// Answers with no extra headers. Cache-Control defaults to no-store.
    pub fn new(status: u16, content_type: &str, body: impl Into<Vec<u8>>) -> Self {
        Self {
            status,
            content_type: content_type.into(),
            headers: vec![],
            body: body.into(),
        }
    }
    pub(crate) fn answer(self) -> Result<Answer, u16> {
        if !(200..=599).contains(&self.status)
            || self.content_type.is_empty()
            || self.content_type.len() > 8192
            || !http::header_value(&self.content_type)
            || self.headers.len() > 32
            || self.body.len() > 1 << 20
        {
            return Err(500);
        }
        let mut headers = String::new();
        let mut has_type = false;
        let mut has_cache = false;
        for (name, value) in &self.headers {
            if name.len() + value.len() > 8192
                || !http::header_name(name)
                || !http::header_value(value)
                || [
                    "Content-Length",
                    "Transfer-Encoding",
                    "Connection",
                    "Upgrade",
                    "Date",
                ]
                .iter()
                .any(|key| name.eq_ignore_ascii_case(key))
            {
                return Err(500);
            }
            has_type |= name.eq_ignore_ascii_case("content-type");
            has_cache |= name.eq_ignore_ascii_case("cache-control");
            headers += &format!("{name}: {value}\r\n");
        }
        if !has_type {
            headers += &format!("Content-Type: {}\r\n", self.content_type);
        }
        if !has_cache {
            headers += "Cache-Control: no-store\r\n";
        }
        Ok(Answer {
            headers: Some(headers),
            ..Answer::new(self.status, self.body)
        })
    }
}

/// A hook can decline to answer without exposing a diagnostic to the caller.
#[derive(Debug)]
pub struct Failed;

impl From<Trouble> for Failed {
    fn from(_: Trouble) -> Self {
        Self
    }
}

pub(crate) type Auth = Arc<dyn Fn(&str) -> Result<Option<Actor>, Failed> + Send + Sync>;
pub(crate) type Route =
    Arc<dyn Fn(Request, Option<&Context<'_>>) -> Result<Response, Failed> + Send + Sync>;
pub(crate) type Job = Box<dyn Fn(&Context<'_>) -> Result<(), Failed> + Send + Sync>;

pub(crate) fn token(head: &Head) -> Result<String, u16> {
    let token = head
        .permission
        .as_deref()
        .and_then(|s| s.strip_prefix("Bearer "))
        .ok_or(401u16)?;
    if token.is_empty() || token.len() > 4096 || !token.bytes().all(|b| b.is_ascii_graphic()) {
        return Err(401);
    }
    Ok(token.into())
}

thread_local! { static PRIVATE: Cell<bool> = const {Cell::new(false)}; }

// catch_unwind runs *after* Rust prints the panic, which could include data
// or a token. Leave all other threads with the operator's original handler.
pub(crate) fn protect() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let previous = panic::take_hook();
        panic::set_hook(Box::new(move |info| {
            if !PRIVATE.get() {
                previous(info);
            }
        }));
    });
}

fn guarded<T>(run: impl FnOnce() -> Result<T, Failed>) -> Result<T, Failed> {
    PRIVATE.set(true);
    let result = panic::catch_unwind(AssertUnwindSafe(run)).unwrap_or(Err(Failed));
    PRIVATE.set(false);
    result
}

/// Only classified request workers wait here. Their own limit bounds the queue.
#[derive(Default)]
pub(crate) struct Pool(Arc<(Mutex<usize>, Condvar)>);

struct Slot(Arc<(Mutex<usize>, Condvar)>);

impl Pool {
    fn until(&self, end: Instant) -> Result<Slot, u16> {
        let (used, free) = &*self.0;
        let (mut count, _) = free
            .wait_timeout_while(
                used.lock().unwrap(),
                end.saturating_duration_since(Instant::now()),
                |count| *count >= 16,
            )
            .unwrap();
        if *count >= 16 || Instant::now() >= end {
            return Err(503);
        }
        *count += 1;
        Ok(Slot(self.0.clone()))
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        let (used, free) = &*self.0;
        *used.lock().unwrap() -= 1;
        free.notify_one();
    }
}

pub(crate) fn call<T: Send + 'static>(
    places: &Pool,
    wait: Duration,
    run: impl FnOnce(Instant) -> Result<T, Failed> + Send + 'static,
) -> Result<T, u16> {
    let end = Instant::now() + wait;
    let place = places.until(end)?;
    let (send, receive) = mpsc::sync_channel(1);
    thread::Builder::new()
        .spawn(move || {
            let _place = place;
            if Instant::now() >= end {
                return;
            }
            let result = guarded(|| run(end));
            let _ = send.send(result);
        })
        .map_err(|_| 503u16)?;
    let result = receive
        .recv_timeout(end.saturating_duration_since(Instant::now()))
        .map_err(|_| 503u16)?;
    if Instant::now() >= end {
        return Err(503);
    }
    result.map_err(|_| 500)
}

pub(crate) fn schedule(
    core: Arc<Core>,
    stopped: Arc<AtomicBool>,
    period: Duration,
    actor: Actor,
    job: Job,
) -> io::Result<thread::Thread> {
    let task = thread::Builder::new().spawn(move || {
        while !stopped.load(Ordering::Acquire) {
            let _ = actor.lend(&core, |mut context| {
                context.stopped = Some(stopped.clone());
                let _ = guarded(|| job(&context));
            });
            thread::park_timeout(period);
        }
    })?;
    Ok(task.thread().clone())
}
