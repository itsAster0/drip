//! One request per connection. Reading a head, serving a phone and running a
//! developer's code each have their own places.
use crate::{
    Core, Name, Part, Trouble,
    http::{self, Answer, Connection, Head},
    is_app,
    watch::Watches,
};
use drip_engine::release::{MAX_FILE, is_channel, preview_slug, sha256};
use std::{
    io,
    net::{SocketAddr, TcpListener, TcpStream, ToSocketAddrs},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    thread::{self, JoinHandle},
    time::Duration,
};

const HEAD: Duration = Duration::from_secs(5);
const BODY: Duration = Duration::from_secs(15);
const REPAIR: Duration = Duration::from_secs(if cfg!(test) { 1 } else { 30 });

/// Configure an HTTP server behind a trusted HTTPS proxy.
pub struct Builder {
    core: Core,
}

/// A listening server. Dropping the handle stops it.
pub struct Running {
    pub address: SocketAddr,
    stopped: Arc<AtomicBool>,
    threads: Vec<JoinHandle<()>>,
}

impl Running {
    /// Waits for the listener to finish.
    pub fn wait(mut self) {
        let _ = self.threads.remove(0).join();
    }

    /// Stops accepting requests. Requests already underway may finish.
    pub fn stop(self) {}
}

impl Drop for Running {
    fn drop(&mut self) {
        self.stopped.store(true, Ordering::Release);
        for task in &self.threads {
            task.thread().unpark();
        }
        for task in self.threads.drain(..) {
            let _ = task.join();
        }
    }
}

#[derive(Default)]
pub(crate) struct Places(Arc<AtomicUsize>);
pub(crate) struct Place(Arc<AtomicUsize>, usize);

impl Places {
    pub(crate) fn take(&self, count: usize, limit: usize) -> Result<Place, u16> {
        self.0
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |used| {
                used.checked_add(count).filter(|&total| total <= limit)
            })
            .map_err(|_| 503u16)?;
        Ok(Place(self.0.clone(), count))
    }
}
impl Drop for Place {
    fn drop(&mut self) {
        self.0.fetch_sub(self.1, Ordering::Relaxed);
    }
}

struct Server {
    core: Core,
    watches: Watches,
    phones: Places,
}

impl Builder {
    /// Serves the public files of an open core.
    pub fn new(core: Core) -> Self {
        Self { core }
    }

    /// Starts listening. Use port zero to let the system choose a free port.
    pub fn start(self, address: impl ToSocketAddrs) -> io::Result<Running> {
        let listener = TcpListener::bind(address)?;
        listener.set_nonblocking(true)?;
        let mut running = Running {
            address: listener.local_addr()?,
            stopped: Arc::default(),
            threads: vec![],
        };
        let server = Arc::new(Server {
            core: self.core,
            watches: Watches::default(),
            phones: Places::default(),
        });
        let open = server.clone();
        let stopped = running.stopped.clone();
        running.threads.push(thread::Builder::new().spawn(move || {
            let heads = Places::default();
            while !stopped.load(Ordering::Acquire) {
                match listener.accept() {
                    Ok((stream, _)) => {
                        let Ok(place) = heads.take(1, 64) else {
                            http::turn_away(stream);
                            continue;
                        };
                        let server = open.clone();
                        let _ = thread::Builder::new().spawn(move || server.serve(stream, place));
                    }
                    Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                    Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                        thread::park_timeout(Duration::from_millis(2))
                    }
                    Err(_) => thread::park_timeout(Duration::from_millis(100)),
                }
            }
        })?);
        let watch = server.clone();
        running.repeat(Duration::from_millis(250), move || {
            watch.watches.tick(&watch.core.keeper)
        })?;
        running.repeat(REPAIR, move || {
            if let Ok(apps) = server.core.keeper.apps() {
                for app in apps {
                    let _ = server.core.repair(&app);
                }
            }
        })?;
        Ok(running)
    }
}

impl Running {
    fn repeat(&mut self, period: Duration, tick: impl Fn() + Send + 'static) -> io::Result<()> {
        let stopped = self.stopped.clone();
        self.threads.push(thread::Builder::new().spawn(move || {
            loop {
                thread::park_timeout(period);
                if stopped.load(Ordering::Acquire) {
                    break;
                }
                tick();
            }
        })?);
        Ok(())
    }
}

impl Server {
    fn serve(&self, stream: TcpStream, reading: Place) {
        let mut connection = Connection::new(stream);
        let head = match connection.head(HEAD) {
            Ok(head) => head,
            Err(0) => return,
            Err(status) => {
                let _ = connection.answer(&error(status), false, HEAD);
                return;
            }
        };
        let Ok(_place) = self.phones.take(1, 64) else {
            return connection.busy();
        };
        drop(reading);
        if let [app, path] = &head.path[..]
            && path == "watch"
            && is_app(app)
            && let Some(key) = &head.watch
            && self.core.keeper.published(app).is_some()
        {
            if let Some(stream) = connection.upgrade() {
                self.watches.open(stream, app, key);
            }
            return;
        }
        let answer = connection
            .body(&head, 0, BODY)
            .and_then(|_| self.core.phone(&head))
            .unwrap_or_else(error);
        let _ = connection.answer(&answer, head.method == "HEAD", BODY);
    }
}

fn error(status: u16) -> Answer {
    Answer::new(status, http::reason(status))
}

impl Core {
    fn phone(&self, head: &Head) -> Result<Answer, u16> {
        if !matches!(head.method.as_str(), "GET" | "HEAD") {
            return Err(405);
        }
        let path: Vec<_> = head.path.iter().map(String::as_str).collect();
        match &path[..] {
            ["files", name] => self.file(head, "files", name),
            ["patches", from, name] => self.file(
                head,
                &format!("patches/{}", Name::read(from).ok_or(404u16)?),
                name,
            ),
            [app, "preview", slug, build, list] => {
                self.list(head, app, &format!("preview/{slug}"), build, list)
            }
            [app, channel, build, list] => self.list(head, app, channel, build, list),
            _ => Err(404),
        }
    }

    fn file(&self, head: &Head, folder: &str, name: &str) -> Result<Answer, u16> {
        let raw = name.strip_suffix(".gz");
        let hash = Name::read(raw.unwrap_or(name)).ok_or(404u16)?;
        let path = format!("{folder}/{hash}");
        let mut answer = Answer {
            forever: true,
            from: head.from,
            ..Answer::new(200, vec![])
        };
        if raw.is_some() || (head.unpacks && head.from == 0) {
            if let Some(bytes) = self.public(&format!("{path}.gz"))? {
                answer.packed = raw.is_none();
                answer.body = bytes;
                return Ok(answer);
            }
            if raw.is_some() {
                return Err(404);
            }
        }
        answer.body = if folder == "files" {
            self.keeper
                .part("", Part::File(hash))
                .map_err(|why| match why {
                    Trouble::Missing(_) => 404u16,
                    _ => 500,
                })?
        } else {
            self.public(&path)?.ok_or(404u16)?
        };
        Ok(answer)
    }

    fn public(&self, path: &str) -> Result<Option<Vec<u8>>, u16> {
        self.keeper
            .store
            .read(path, MAX_FILE as usize)
            .map_err(|_| 500)
    }

    fn list(
        &self,
        head: &Head,
        app: &str,
        channel: &str,
        build: &str,
        list: &str,
    ) -> Result<Answer, u16> {
        let turn = list
            .strip_suffix(".list")
            .or_else(|| list.strip_suffix(".next"));
        if !is_app(app)
            || !is_channel(channel)
            || !short(build)
            || !turn.is_some_and(|s| s.parse::<u32>().is_ok_and(|n| n.to_string() == s))
        {
            return Err(404);
        }
        let Some(body) = self.public(&format!("{app}/{channel}/{build}/{list}"))? else {
            if preview_slug(channel).is_some()
                && list.ends_with(".list")
                && let Ok(book) = self.keeper.book(app)
                && book.state.expired_previews.contains(channel)
            {
                return Err(410);
            }
            return Err(404);
        };
        let mut answer = Answer::new(200, body);
        if list.ends_with(".list") {
            let tag = format!("\"{}\"", sha256(&answer.body));
            if head
                .if_none_match
                .as_deref()
                .is_some_and(|value| http::etag_matches(value, &tag))
            {
                answer = Answer::new(304, vec![]);
            }
            answer.etag = Some(tag);
        }
        Ok(answer)
    }
}

fn short(build: &str) -> bool {
    build.len() == 16 && build.bytes().all(|it| it.is_ascii_hexdigit())
}
