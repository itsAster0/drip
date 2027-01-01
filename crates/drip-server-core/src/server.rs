//! One request per connection. Reading a head, serving a phone and running a
//! developer's code each have their own places.
use crate::{
    Actor, Channels, Context, Core, Failed, Look, Name, Part, Request, Response, Trouble,
    hooks::{self, Auth, Job, Route},
    http::{self, Answer, Connection, Head},
    is_app,
    look::Looks,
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
pub(crate) const BODY: Duration = Duration::from_secs(15);
const REPAIR: Duration = Duration::from_secs(if cfg!(test) { 1 } else { 30 });

/// Configure an HTTP server behind a trusted HTTPS proxy.
pub struct Builder {
    core: Arc<Core>,
    hooks: Hooks,
    jobs: Vec<(Duration, Actor, Job)>,
    invalid: bool,
}

#[derive(Default)]
struct Hooks {
    auth: Option<Auth>,
    routes: Vec<(Vec<String>, Route)>,
    looks: Looks,
    authorizing: hooks::Pool,
    answering: hooks::Pool,
}

/// A listening server. Dropping the handle stops it.
pub struct Running {
    pub address: SocketAddr,
    stopped: Arc<AtomicBool>,
    threads: Vec<JoinHandle<()>>,
    jobs: Vec<thread::Thread>,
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
        for task in &self.jobs {
            task.unpark();
        }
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
    core: Arc<Core>,
    hooks: Hooks,
    stopped: Arc<AtomicBool>,
    other: Places,
    questions: Places,
    watches: Watches,
    phones: Places,
}

impl Builder {
    /// Serves the public files of an open core.
    pub fn new(core: impl Into<Arc<Core>>) -> Self {
        Self {
            core: core.into(),
            hooks: Hooks::default(),
            jobs: vec![],
            invalid: false,
        }
    }

    /// Resolves Bearer tokens. None denies a token. Failure denies the request.
    pub fn auth(
        mut self,
        check: impl Fn(&str) -> Result<Option<Actor>, Failed> + Send + Sync + 'static,
    ) -> Self {
        self.invalid |= self.hooks.auth.replace(Arc::new(check)).is_some();
        self
    }

    /// Chooses channels for each look. Without this hook all regular channels are open.
    pub fn look(
        mut self,
        decide: impl Fn(Look<'_>) -> Result<Channels, Failed> + Send + Sync + 'static,
    ) -> Self {
        self.invalid |= self.hooks.looks.decide.replace(Arc::new(decide)).is_some();
        self
    }

    /// Sets the largest data in one look, in bytes. The default is 1 MiB.
    pub fn max_data(mut self, bytes: usize) -> Self {
        self.hooks.looks.limit = bytes;
        self
    }

    /// Mounts a subtree at /ext/name or one exact path elsewhere.
    /// An anonymous request gets no context. Bad credentials never reach the route.
    pub fn route(
        mut self,
        path: &str,
        answer: impl Fn(Request, Option<&Context<'_>>) -> Result<Response, Failed>
        + Send
        + Sync
        + 'static,
    ) -> Self {
        let names: Vec<String> = if path == "/" {
            vec![]
        } else {
            path.strip_prefix('/')
                .unwrap_or("")
                .split('/')
                .map(Into::into)
                .collect()
        };
        let reserved = match names.as_slice() {
            [] => false,
            [root, rest @ ..] => match root.as_str() {
                "files" | "patches" | "v1" | "apps" => true,
                "ext" => rest.len() != 1,
                app if is_app(app) => {
                    rest.len() >= 3 || matches!(rest,[name] if name=="watch"||name=="look")
                }
                _ => false,
            },
        };
        self.invalid |= reserved
            || path.len() > 700
            || !names.iter().all(|s| crate::is_plain(s))
            || self.hooks.routes.iter().any(|(at, _)| *at == names);
        self.hooks.routes.push((names, Arc::new(answer)));
        self
    }

    /// Runs once at startup and again one period after each return. Runs never overlap.
    pub fn every(
        mut self,
        period: Duration,
        actor: Actor,
        job: impl Fn(&Context<'_>) -> Result<(), Failed> + Send + Sync + 'static,
    ) -> Self {
        self.invalid |=
            period < Duration::from_millis(10) || actor.lend(&self.core, |_| ()).is_err();
        self.jobs.push((period, actor, Box::new(job)));
        self
    }

    /// Starts listening. Use port zero to let the system choose a free port.
    pub fn start(self, address: impl ToSocketAddrs) -> io::Result<Running> {
        if self.invalid || self.hooks.looks.limit > 8 << 20 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Invalid or duplicate server setting",
            ));
        }
        let listener = TcpListener::bind(address)?;
        if self.hooks.auth.is_some()
            || self.hooks.looks.decide.is_some()
            || !self.hooks.routes.is_empty()
            || !self.jobs.is_empty()
        {
            hooks::protect();
        }
        listener.set_nonblocking(true)?;
        let mut running = Running {
            address: listener.local_addr()?,
            stopped: Arc::default(),
            threads: vec![],
            jobs: vec![],
        };
        let server = Arc::new(Server {
            core: self.core,
            hooks: self.hooks,
            stopped: running.stopped.clone(),
            other: Places::default(),
            questions: Places::default(),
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
        let notices = server.clone();
        let notice_stopped = running.stopped.clone();
        let notice_thread = thread::Builder::new().spawn(move || {
            loop {
                if notice_stopped.load(Ordering::Acquire) {
                    break;
                }
                thread::park_timeout(Duration::from_secs(5));
                if notice_stopped.load(Ordering::Acquire) {
                    break;
                }
                notices.watches.sync_notices(&notices.core.keeper);
            }
        })?;
        server
            .watches
            .set_counter_thread(notice_thread.thread().clone());
        running.jobs.push(notice_thread.thread().clone());
        for (period, actor, job) in self.jobs {
            running.jobs.push(hooks::schedule(
                server.core.clone(),
                running.stopped.clone(),
                period,
                actor,
                job,
            )?);
        }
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
    fn actor(&self, head: &Head) -> Result<Actor, u16> {
        let token = hooks::token(head)?;
        let auth = self.hooks.auth.clone().ok_or(401u16)?;
        let actor = hooks::call(&self.hooks.authorizing, Duration::from_secs(2), move |_| {
            auth(&token)
        })
        .map_err(|_| 503u16)?
        .ok_or(401u16)?;
        actor.lend(&self.core, |_| ()).map_err(|_| 503u16)?;
        Ok(actor)
    }

    fn route(&self, head: &Head, connection: &mut Connection, route: Route) -> Result<Answer, u16> {
        let actor = head
            .permission
            .as_ref()
            .map(|_| self.actor(head))
            .transpose()?;
        let get = matches!(head.method.as_str(), "GET" | "HEAD");
        let request = Request {
            method: if get {
                "GET".into()
            } else {
                head.method.clone()
            },
            path: head.path.clone(),
            query: head.query.clone().unwrap_or_default(),
            headers: head.headers.clone(),
            body: connection.body(head, if get { 0 } else { 1 << 20 }, BODY)?,
        };
        let core = self.core.clone();
        let stopped = self.stopped.clone();
        hooks::call(
            &self.hooks.answering,
            Duration::from_secs(5),
            move |end| match actor {
                None => route(request, None),
                Some(actor) => actor
                    .lend(&core, |mut context| {
                        context.deadline = Some(end);
                        context.stopped = Some(stopped.clone());
                        route(request, Some(&context))
                    })
                    .map_err(|_| Failed)?,
            },
        )?
        .answer()
    }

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
        let route = self.hooks.routes.iter().find(|(path, _)| {
            head.path == *path
                || (path.first().is_some_and(|s| s == "ext") && head.path.starts_with(path))
        });
        if head.query.is_some() && route.is_none() {
            let _ = connection.answer(&crate::api::error(400), head.method == "HEAD", HEAD);
            return;
        }
        if head.path.first().is_some_and(|name| name == "v1") {
            let Ok(_place) = self.other.take(1, 48) else {
                return connection.busy();
            };
            drop(reading);
            let answer = self
                .actor(&head)
                .and_then(|actor| {
                    actor
                        .lend(&self.core, |mut context| {
                            context.stopped = Some(self.stopped.clone());
                            crate::api::serve(&context, &head, &mut connection)
                        })
                        .map_err(|_| 503u16)
                })
                .unwrap_or_else(crate::api::error);
            let _ = connection.answer(&answer, head.method == "HEAD", BODY);
            return;
        }
        if let [app, name] = head.path.as_slice()
            && is_app(app)
            && name == "look"
        {
            let Ok(_place) = self.questions.take(1, 32) else {
                return connection.busy();
            };
            drop(reading);
            let mut answer = self
                .hooks
                .looks
                .answer(&self.core, app, &head, &mut connection)
                .unwrap_or_else(error);
            answer.headers = Some(
                "Cache-Control: no-store\r\nContent-Type: application/octet-stream\r\n".into(),
            );
            let _ = connection.answer(&answer, head.method == "HEAD", BODY);
            return;
        }
        if let Some((_, route)) = route {
            let Ok(_place) = self.other.take(1, 48) else {
                return connection.busy();
            };
            drop(reading);
            let answer = self
                .route(&head, &mut connection, route.clone())
                .unwrap_or_else(error);
            let _ = connection.answer(&answer, head.method == "HEAD", BODY);
            return;
        }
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
            .and_then(|_| self.core.phone(&head, self.hooks.looks.decide.is_some()))
            .unwrap_or_else(error);
        let _ = connection.answer(&answer, head.method == "HEAD", BODY);
    }
}

fn error(status: u16) -> Answer {
    Answer::new(status, http::reason(status))
}

impl Core {
    fn phone(&self, head: &Head, restricted: bool) -> Result<Answer, u16> {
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
            [app, channel, build, list] if !restricted || *channel == crate::MAIN => {
                self.list(head, app, channel, build, list)
            }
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

    pub(crate) fn list_bytes(&self, path: &str) -> Result<Option<Vec<u8>>, u16> {
        use drip_engine::release::{MAX_LIST, MAX_SIGNATURE, NEXT_HEAD};
        self.keeper
            .store
            .read(path, MAX_LIST + 4 + MAX_SIGNATURE + NEXT_HEAD)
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
        let Some(body) = self.list_bytes(&format!("{app}/{channel}/{build}/{list}"))? else {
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

pub(crate) fn short(build: &str) -> bool {
    build.len() == 16 && build.bytes().all(|it| it.is_ascii_hexdigit())
}
