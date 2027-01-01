//! The bucket as a store: against a small S3 of our own that can be made to fail, or a real one (see `tests/s3`).

use super::*;
use crate::bucket::AWAY;
use crate::s3::{Act, Fake, SECRET, bucket, is_real};

/// The settings of a server with a new bucket.
fn settings(fake: &Fake, temp: &Temp, name: &str) -> Settings {
    let home = temp.0.join(name);
    let lines = bucket(fake, &home, name);
    std::fs::write(
        home.join("settings"),
        lines + "listen 127.0.0.1:0\ncall 5s\n",
    )
    .unwrap();
    Settings::read(&home).unwrap()
}

fn store(settings: &Settings) -> Bucket {
    Bucket::new(settings.bucket.as_ref().unwrap(), settings).unwrap()
}

/// A server on this store, that asks no `openssl`.
fn on(store: Box<dyn Store>) -> Keeper {
    Keeper {
        store,
        now: Box::new(|| NOW),
        seen: Mutex::default(),
        verify: quick(),
        tell: Box::new(|_| {}),
    }
}

/// Every file of a store by its path, but for what was put aside.
fn all(store: &dyn Store) -> BTreeMap<String, Vec<u8>> {
    let mut left = vec!["apps".to_string(), "files".into(), APP.into()];
    let mut paths = vec![];
    while let Some(path) = left.pop() {
        // A folder says that a file isn't one.
        let names = store.list(&path).unwrap_or_default();
        if names.is_empty() {
            paths.push(path);
        } else {
            left.extend(names.iter().map(|it| format!("{path}/{it}")));
        }
    }
    let all = store.read_all(&paths).unwrap();
    let all = paths.into_iter().zip(all);
    all.filter_map(|(path, it)| Some((path, it?))).collect()
}

fn fill(store: &(impl Store + ?Sized), files: &BTreeMap<String, Vec<u8>>) {
    let files: Vec<_> = files.iter().collect();
    thread::scope(|scope| {
        for some in files.chunks(files.len().div_ceil(8)) {
            scope.spawn(move || {
                for (path, bytes) in some {
                    assert!(store.create(path, bytes).unwrap());
                }
            });
        }
    });
}

#[test]
fn a_bucket_does_what_a_folder_does() {
    let (temp, fake) = (Temp::new("like-a-folder"), Fake::new());
    let folder = Folder::new(&temp.0.join("folder")).unwrap();
    let bucket = store(&settings(&fake, &temp, "like"));
    let both: [&dyn Store; 2] = [&folder, &bucket];
    let [a, b] = both.map(|store| {
        let mut said = vec![];
        let long: Vec<u8> = (0..700_000u32).flat_map(u32::to_le_bytes).collect();
        said.push(format!("{:?}", store.list("a")));
        said.push(format!("{:?}", store.read("a/b/c")));
        said.push(format!("{:?}", store.create("a/b/c", b"one")));
        said.push(format!("{:?}", store.create("a/b/c", b"two")));
        said.push(format!("{:?}", store.read("a/b/c")));
        store.replace("a/b/c", &long).unwrap();
        store.replace("a/none", b"").unwrap();
        assert!(store.read("a/b/c").unwrap().unwrap() == long);
        for at in 0..12 {
            store
                .replace(&format!("a/x{at}"), &[at, b'\n', 0, 255])
                .unwrap();
        }
        store.replace("ab/c", b"elsewhere").unwrap();
        let names = ["a/x3", "a/x99", "a/none", "a/b", "a/x0"].map(String::from);
        said.push(format!("{:?}", store.list("a")));
        said.push(format!("{:?}", store.list("a/b")));
        said.push(format!("{:?}", store.read_all(&names[..3])));
        said.push(format!("{:?}", store.read_all(&[])));
        store.remove("a/b/c").unwrap();
        store.remove("a/b/c").unwrap();
        said.push(format!("{:?}", store.read("a/b/c")));
        for bad in ["../a", "", "a//b", "a?b", "a%2fb", "a\nurl = \"b\""] {
            assert!(store.read(bad).is_err() && store.create(bad, b"").is_err());
            assert!(store.read_all(&["a".into(), bad.into()]).is_err(), "{bad}");
        }
        said
    });
    assert_eq!(a, b);
}

#[test]
fn of_two_programs_with_one_bucket_each_change_counts() {
    let (temp, fake) = (Temp::new("two-programs"), Fake::new());
    let settings = settings(&fake, &temp, "two");
    try_out(&store(&settings)).unwrap();
    let dev = quick_dev("Ann");
    let first = on(Box::new(store(&settings)));
    first.add_app(APP, dev.key, dev.second, "owner").unwrap();
    thread::scope(|scope| {
        for who in 0..4 {
            let keeper = on(Box::new(store(&settings)));
            scope.spawn(move || {
                for at in 0..4 {
                    let change = Change::Channel(format!("c-{who}-{at}"));
                    while let Err(why) =
                        keeper.ask(APP, keeper.book(APP).unwrap().count(), &change, "owner")
                    {
                        assert!(matches!(why, Trouble::Changed(_)), "{why}");
                    }
                }
            });
        }
    });
    let book = first.book(APP).unwrap();
    assert_eq!((book.count(), book.state.channels.len()), (17, 17));
}

/// The promise is tried at each start.
#[test]
fn a_bucket_without_the_promise_is_refused() {
    if is_real() {
        return;
    }
    let (temp, fake) = (Temp::new("careless-bucket"), Fake::new());
    let settings = settings(&fake, &temp, "careless");
    fake.careless.store(true, Ordering::SeqCst);
    let logins = Logins::new(&settings.home);
    let why = start(open(&settings).unwrap(), logins, settings).err();
    assert_eq!(
        why.unwrap(),
        "The store can't be used: two programs could write the same file here, so changes would be lost"
    );
}

/// What each call does when a request is lost, when only its answer is lost, and when the bucket says that it can't.
#[test]
fn a_second_try_only_where_it_does_no_harm() {
    if is_real() {
        return;
    }
    let (temp, fake) = (Temp::new("retries"), Fake::new());
    let settings = settings(&fake, &temp, "retries");
    let store = store(&settings);
    let mut count = 0;
    // Which acts come first, and whether the call works out then, and what is there in the end.
    let mut one = |acts: &[Act], call: &dyn Fn(&str) -> io::Result<bool>| {
        count += 1;
        let path = format!("try/{count}");
        let begin = fake.count.load(Ordering::SeqCst);
        let acts = acts.to_vec();
        *fake.plan.lock().unwrap() =
            Box::new(move |at, _| acts.get(at - begin).copied().unwrap_or(Act::Good));
        let said = call(&path);
        let asked = fake.count.load(Ordering::SeqCst) - begin;
        *fake.plan.lock().unwrap() = Box::new(|_, _| Act::Good);
        (
            said.map_err(|it| it.kind()),
            asked,
            store.read(&path).unwrap().is_some(),
        )
    };
    let create = |path: &str| store.create(path, b"new");
    let replace = |path: &str| store.replace(path, b"new").map(|()| true);
    let read = |path: &str| store.read(path).map(|it| it.is_some());
    let (away, slow) = (Err(AWAY), Act::Says(503, "SlowDown"));
    // Nobody can know whether these are done, so they aren't asked for twice.
    assert_eq!(one(&[Act::Lost], &create), (away, 1, false));
    assert_eq!(one(&[Act::Unheard], &create), (away, 1, true));
    let broken = Act::Says(500, "InternalError");
    assert_eq!(one(&[broken], &create), (away, 1, false));
    assert_eq!(one(&[Act::Says(503, "x")], &create), (away, 1, false));
    // With these the bucket says that it did nothing.
    for act in [
        slow,
        Act::Says(409, "ConditionalRequestConflict"),
        Act::Says(429, "x"),
    ] {
        assert_eq!(one(&[act], &create), (Ok(true), 2, true));
        assert_eq!(one(&[act, act], &create), (away, 2, false));
    }
    for act in [Act::Lost, Act::Unheard, slow, broken] {
        assert_eq!(one(&[act], &replace), (Ok(true), 2, true));
        assert_eq!(one(&[act], &read), (Ok(false), 2, false));
        assert_eq!(one(&[act, act, act], &read), (away, 2, false));
    }
    let denied = Act::Says(403, "AccessDenied");
    assert_eq!(
        one(&[denied], &replace),
        (Err(io::ErrorKind::PermissionDenied), 1, false)
    );
    // One of many that is lost is asked for alone.
    store.replace("many/a", b"a").unwrap();
    let many = |_: &str| {
        let paths = ["many/a", "many/b", "many/a", "many/a"].map(String::from);
        let all = store.read_all(&paths)?;
        Ok(all
            .iter()
            .map(Option::is_some)
            .eq([true, false, true, true]))
    };
    for act in [Act::Lost, slow] {
        assert_eq!(one(&[Act::Good, act], &many), (Ok(true), 5, false));
    }
    // A name that leads to no bucket isn't an empty store.
    let wrong = format!("{}-other", settings.bucket.as_ref().unwrap());
    let other = Bucket::new(&wrong, &settings).unwrap();
    let why = other.read("a").unwrap_err().to_string();
    assert!(why.ends_with("404 NoSuchBucket"), "{why}");
    // Nobody listens there any more, so surely nothing was sent.
    let gone = TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap();
    let gone = Bucket::new(&format!("http://{gone}/a"), &settings).unwrap();
    let why = gone.create("a", b"").unwrap_err();
    assert_eq!(why.kind(), AWAY);
    assert!(
        why.to_string().contains("doesn't answer: curl: (7)"),
        "{why}"
    );
}

/// Neither in an argument that others can see, nor in what the program says.
#[test]
fn nobody_sees_the_secret() {
    if is_real() {
        return;
    }
    let (temp, fake) = (Temp::new("secret"), Fake::new());
    let settings = settings(&fake, &temp, "secret");
    let store = store(&settings);
    let seen = Arc::new(Mutex::new(String::new()));
    let sees = seen.clone();
    *fake.plan.lock().unwrap() = Box::new(move |_, _| {
        let all = std::process::Command::new("ps")
            .args(["-axww", "-o", "args"])
            .output();
        *sees.lock().unwrap() += &String::from_utf8_lossy(&all.unwrap().stdout);
        Act::Says(403, "SignatureDoesNotMatch")
    });
    let mut said = vec![
        store.read("a").unwrap_err().to_string(),
        store.create("a", b"").unwrap_err().to_string(),
        store
            .read_all(&["a".into(), "b".into()])
            .unwrap_err()
            .to_string(),
        store.list("a").unwrap_err().to_string(),
        start(
            open(&settings).unwrap(),
            Logins::new(&settings.home),
            settings.clone(),
        )
        .err()
        .unwrap(),
        format!("{settings:?}"),
    ];
    let key = settings.home.join("bucket.key");
    for text in [
        SECRET.to_string(),
        format!("a b:{SECRET}"),
        format!("a:{SECRET}\"\nurl = \"x\""),
    ] {
        std::fs::write(&key, text).unwrap();
        said.push(open(&settings).err().unwrap());
    }
    std::fs::write(&key, format!("a:{SECRET}")).unwrap();
    assert!(open(&settings).is_ok());
    let mode = std::os::unix::fs::PermissionsExt::from_mode(0o640);
    std::fs::set_permissions(&key, mode).unwrap();
    said.push(open(&settings).err().unwrap());
    assert!(
        said.last()
            .unwrap()
            .contains("others on this computer can read it\n  Fix: ")
    );
    let seen = seen.lock().unwrap();
    assert!(seen.contains("curl -q --config -"));
    for it in said.iter().chain([&*seen]) {
        assert!(!it.contains(SECRET), "{it}");
    }
}

/// Stops before and after each write, and at each one that is done and nobody hears.
struct Cut(Bucket, crate::store::tests::Stops);

impl Store for Arc<Cut> {
    fn read(&self, path: &str) -> io::Result<Option<Vec<u8>>> {
        self.0.read(path)
    }
    fn read_dated(&self, path: &str) -> io::Result<Option<Dated>> {
        self.0.read_dated(path)
    }
    fn read_all(&self, paths: &[String]) -> io::Result<Vec<Option<Vec<u8>>>> {
        self.0.read_all(paths)
    }
    fn read_all_dated(&self, paths: &[String]) -> io::Result<Vec<Option<Dated>>> {
        self.0.read_all_dated(paths)
    }
    fn create(&self, path: &str, bytes: &[u8]) -> io::Result<bool> {
        self.1.step(|| self.0.create(path, bytes))
    }
    fn replace(&self, path: &str, bytes: &[u8]) -> io::Result<()> {
        self.1.step(|| self.0.replace(path, bytes))
    }
    fn remove(&self, path: &str) -> io::Result<()> {
        self.1.step(|| self.0.remove(path))
    }
    fn list(&self, folder: &str) -> io::Result<Vec<String>> {
        self.0.list(folder)
    }
    fn meta(&self, path: &str) -> io::Result<Option<crate::store::Meta>> {
        self.0.meta(path)
    }
    fn list_meta(&self, folder: &str) -> io::Result<Vec<(String, crate::store::Meta)>> {
        self.0.list_meta(folder)
    }
    fn touch(&self, path: &str, bytes: &[u8]) -> io::Result<()> {
        self.1.step(|| self.0.touch(path, bytes))
    }
}

#[test]
fn a_stop_at_any_write_to_a_bucket_loses_nothing() {
    let (temp, fake) = (Temp::new("bucket-stops"), Fake::new());
    let begin = temp.0.join("begin");
    drop(with_releases(&begin, 3));
    let parcel = quick_dev("Ann").release(&state(&keeper(&begin)), 4, 4);
    let before = all(&Folder::new(&begin).unwrap());
    let ask = |keeper: &Keeper, change: &str| {
        let book = keeper.book(APP)?;
        if book.count() == 4 {
            return keeper.ask(APP, 4, &Change::decode(change).unwrap(), "owner");
        }
        Ok(Done { book, late: None })
    };
    type Do<'a> = &'a (dyn Fn(&Keeper) -> Result<Done, Trouble> + Sync);
    let send = |keeper: &Keeper| quick_dev("Ann").send(keeper, &parcel);
    let kinds: [(&str, Do); 3] = [
        ("send", &send),
        ("channel", &|keeper| ask(keeper, "channel beta\n")),
        ("stop", &|keeper| ask(keeper, "stop main\n")),
    ];
    let steps = AtomicU64::new(0);
    thread::scope(|scope| {
        for (name, act) in kinds {
            for after in [false, true] {
                let (temp, fake, before, begin, steps) = (&temp, &fake, &before, &begin, &steps);
                scope.spawn(move || {
                    let good = temp.0.join(format!("{name}-{after}"));
                    copy(begin, &good);
                    act(&keeper(&good)).unwrap();
                    let wanted = all(&Folder::new(&good).unwrap());
                    for step in 0.. {
                        let when = format!("{name}-{after}-{step}");
                        let settings = settings(fake, temp, &when);
                        let cut = Arc::new(Cut(store(&settings), Default::default()));
                        fill(&cut.0, before);
                        cut.1.at(step, after);
                        let heard = act(&on(Box::new(cut.clone())));
                        let (stopped, _) = cut.1.end();
                        steps.fetch_add(1, Ordering::SeqCst);
                        // Another program goes on with what is there.
                        let again = on(Box::new(store(&settings)));
                        again.tick().unwrap();
                        let count = again.book(APP).unwrap().count();
                        assert!([4, 5].contains(&count), "{when}");
                        if let Ok(done) = &heard {
                            assert_eq!(done.book.count(), count, "{when}");
                            assert!(done.late.is_some() || !stopped, "{when}");
                        }
                        let expected = if count == 4 { before } else { &wanted };
                        let phones = |all: &BTreeMap<String, Vec<u8>>| {
                            let mut all = all.clone();
                            all.retain(|it, _| it.starts_with(APP));
                            all
                        };
                        same(&phones(&all(&*again.store)), &phones(expected), &when);
                        act(&again).unwrap();
                        same(&all(&*again.store), &wanted, &when);
                        if !stopped {
                            break;
                        }
                    }
                });
            }
        }
    });
    assert!(steps.into_inner() > 20);
}

/// The bucket goes away while a server runs, and comes back.
#[test]
fn a_bucket_that_is_away_changes_nothing_for_phones() {
    if is_real() {
        return;
    }
    let fake = Fake::new();
    let mut here = None;
    let real = real("away", |settings| {
        let lines = bucket(&fake, &settings.home, "away");
        std::fs::write(settings.home.join("settings"), lines).unwrap();
        let read = Settings::read(&settings.home).unwrap();
        settings.bucket = read.bucket;
        settings.look = Duration::from_millis(200);
        here = Some(settings.clone());
    });
    real.add();
    for number in 1..=2 {
        let parcel = real.dev.release(&real.state(), number, number as i64);
        assert_eq!(real.send(&parcel), (200, String::new()));
    }
    let state = real.state();
    let parcel = real.dev.release(&state, 3, 3);
    let store = store(&here.unwrap());
    for (part, bytes) in &parcel.parts {
        let (kind, name) = match part {
            Part::File(name) => ("files", name),
            Part::Paper(name) => ("papers", name),
        };
        let what = format!("PUT /api/{APP}/{kind}/{name}");
        assert_eq!(real.text(&what, &real.key(), bytes).0, 200);
    }
    // It's gone as soon as the change is in the log.
    let gone = Arc::new(AtomicBool::new(false));
    let is_gone = gone.clone();
    *fake.plan.lock().unwrap() = Box::new(move |_, what| {
        if is_gone.load(Ordering::SeqCst) {
            return Act::Lost;
        }
        is_gone.store(
            what.starts_with("PUT ") && what.contains("/log/"),
            Ordering::SeqCst,
        );
        Act::Good
    });
    let (status, late) = real.text(&format!("POST /api/{APP}/releases"), "", &parcel.signed);
    assert_eq!(status, 200, "{late}");
    assert!(late.contains("doesn't answer"), "{late}");
    let key = real.key();
    let (status, why) = real.text(&format!("GET /api/{APP}"), &key, b"");
    assert_eq!((status, &*why), (503, &*format!("{BUCKET}\n")));
    let short = can(&real.dev.key).short_name();
    let list = format!("{APP}/main/{short}/0.list");
    assert_eq!(real.text(&format!("GET /{list}"), "", b"").0, 503);
    // The program is still there, and does the rest by itself.
    *fake.plan.lock().unwrap() = Box::new(|_, _| Act::Good);
    let newest = parcel.parts.values().find(|it| {
        let length = it
            .get(..4)
            .map_or(0, |it| u32::from_le_bytes(it.try_into().unwrap()));
        let list = it.get(4 + length as usize..).map(List::decode);
        list.is_some_and(|it| it.is_ok_and(|it| it.number == 3))
    });
    let end = Instant::now() + Duration::from_secs(20);
    while store.read(&list).unwrap().as_ref() != newest {
        assert!(Instant::now() < end);
        thread::sleep(Duration::from_millis(50));
    }
    let said = real.said.lock().unwrap().join("\n");
    assert!(
        said.contains("the bucket doesn't answer: curl: ("),
        "{said}"
    );
    assert!(!said.contains(SECRET));
}

#[test]
fn it_says_when_everybody_can_read_who_made_a_release() {
    if is_real() {
        return;
    }
    let (temp, fake) = (Temp::new("public"), Fake::new());
    let settings = settings(&fake, &temp, "public");
    let said = Arc::new(Mutex::new(vec![]));
    let tells = said.clone();
    let keeper = Keeper {
        tell: Box::new(move |line| tells.lock().unwrap().push(line.to_string())),
        ..on(Box::new(store(&settings)))
    };
    let dev = quick_dev("Ann");
    keeper.add_app(APP, dev.key, dev.second, "owner").unwrap();
    keeper.begin().unwrap();
    assert_eq!(*said.lock().unwrap(), Vec::<String>::new());
    fake.public.store(true, Ordering::SeqCst);
    keeper.begin().unwrap();
    assert_eq!(*said.lock().unwrap(), [OPEN]);
}

/// The files of an app with so many releases. Sending them one after the other would take minutes.
fn history(last: u64) -> BTreeMap<String, Vec<u8>> {
    let dev = quick_dev("Ann");
    let first = Entry {
        number: 1,
        after: None,
        at: NOW,
        by: "owner".into(),
        change: new_app(APP, dev.key.clone(), dev.second.clone()),
    };
    let mut book = Book::new(&first.encode()).unwrap();
    let mut files = BTreeMap::new();
    for number in 1..=last {
        let Parcel { parts, signed, .. } = dev.release(&book.state, number, number as i64);
        for (part, bytes) in parts {
            files.insert(part.path(APP), bytes);
        }
        let part = |part: Part| files.get(&part.path(APP)).cloned().ok_or("none".into());
        let paper = |name| part(Part::Paper(name));
        let took = drip_release::take(
            &book.state.known(),
            &signed,
            &|key, _, signature| signature.first() == key.first(),
            paper,
            |name| part(Part::File(name)),
        );
        let it = took.unwrap_or_else(|_| panic!("release {number}")).unwrap();
        let landed = Landed {
            switches: vec![],
            signed,
            key: it.key,
            air: it.air,
            ways_back: it.ways_back,
            room: it.room,
            rollout: None,
            preview_ttl: None,
        };
        let text = book.next(Change::Release(Box::new(landed)), "Ann", NOW);
        book.add(&text).unwrap();
    }
    for (at, text) in book.texts().iter().enumerate() {
        files.insert(format!("apps/{APP}/log/{}", at + 1), text.clone().into());
    }
    files.insert(format!("apps/{APP}/state"), book.bytes());
    files
}

/// How long an app with so many releases takes. `docs/server.md` has what came out. Run it alone, with a real one.
#[test]
#[ignore = "it measures"]
fn how_long_it_takes() {
    let (temp, fake) = (Temp::new("how-long"), Fake::new());
    let time = |name: &str, act: &mut dyn FnMut()| {
        let begin = Instant::now();
        act();
        println!("{name}: {} ms", begin.elapsed().as_millis());
    };
    let stores = [50, 1000].map(|count| {
        let settings = settings(&fake, &temp, &format!("many-{count}"));
        let store = store(&settings);
        fill(&store, &history(count));
        (count, store)
    });
    // Such as one that makes the network slow, because copying would take minutes with it.
    if let Ok(command) = std::env::var("DRIP_TRY_THEN") {
        let done = std::process::Command::new("sh")
            .args(["-c", &command])
            .status();
        assert!(done.unwrap().success());
    }
    for (count, store) in stores {
        println!("With {count} releases:");
        let keeper = on(Box::new(store));
        time("try_out", &mut || try_out(&*keeper.store).unwrap());
        time("begin", &mut || keeper.begin().unwrap());
        time("tick", &mut || keeper.tick().unwrap());
        let dev = quick_dev("Ann");
        let parcel = dev.release(&state(&keeper), count + 1, count as i64 + 1);
        time("send", &mut || drop(dev.send(&keeper, &parcel).unwrap()));
        assert_eq!(main_has(&keeper), Some(count + 1));
    }
}

/// Review point 6: two programs on one bucket see `begin` and each `step` at the same moment (and with one failing mid-way),
/// and each happens exactly once.
#[test]
fn two_programs_on_one_bucket_begin_and_step_once() {
    let (temp, fake) = (Temp::new("bucket-sched"), Fake::new());
    let settings = settings(&fake, &temp, "sched");
    try_out(&store(&settings)).unwrap();
    let now = Arc::new(AtomicU64::new(NOW));
    let make = || {
        let clock = now.clone();
        Keeper {
            store: Box::new(store(&settings)),
            now: Box::new(move || clock.load(Ordering::SeqCst)),
            seen: Mutex::default(),
            verify: quick(),
            tell: Box::new(|_| {}),
        }
    };
    let first = make();
    let dev = quick_dev("Ann");
    first
        .add_app(APP, dev.key.clone(), dev.second.clone(), "owner")
        .unwrap();
    for number in 1..=2 {
        let parcel = dev.release(&state(&first), number, number as i64);
        dev.send(&first, &parcel).unwrap();
    }
    let p3 = dev.release(&state(&first), 3, 3);
    for (part, bytes) in &p3.parts {
        first.put(APP, *part, bytes).unwrap();
    }
    let begin_at = NOW + 3600;
    first
        .take_with(
            APP,
            &p3.signed,
            Some(Rollout {
                shares: Shares::read("10, 50 after 6h, 100 after 1d").unwrap(),
                rule: Rule::all(),
                hours: None,
                at: Some(begin_at),
            }),
        )
        .unwrap();

    // Advance to `begin_at`: four keepers race to fire `Begin`, and one loses the first PUT to `state` (simulated kill after log create).
    now.store(begin_at, Ordering::SeqCst);
    let lost_once = Arc::new(AtomicU64::new(0));
    let l = lost_once.clone();
    *fake.plan.lock().unwrap() = Box::new(move |_, req| {
        if req.starts_with("PUT ")
            && req.ends_with("/state")
            && l.fetch_add(1, Ordering::SeqCst) == 0
        {
            Act::Lost
        } else {
            Act::Good
        }
    });
    thread::scope(|scope| {
        for _ in 0..4 {
            let k = make();
            scope.spawn(move || {
                let _ = k.tick();
            });
        }
    });
    *fake.plan.lock().unwrap() = Box::new(|_, _| Act::Good);
    first.tick().unwrap();
    assert_eq!(shown(&first, "main", "next"), Some((3, Some(10))));
    let begins = first
        .book(APP)
        .unwrap()
        .entries()
        .filter(|it| matches!(it.change, Change::Begin(_)))
        .count();
    assert_eq!(begins, 1);

    // Advance +6h: four keepers race to fire the first `Step` (50%), with the winner killed right after writing the log (`Act::Unheard`).
    now.store(begin_at + 6 * 3600, Ordering::SeqCst);
    let unheard_once = Arc::new(AtomicU64::new(0));
    let u = unheard_once.clone();
    *fake.plan.lock().unwrap() = Box::new(move |_, req| {
        if req.starts_with("PUT ") && req.contains("/log/") && u.fetch_add(1, Ordering::SeqCst) == 0
        {
            Act::Unheard
        } else {
            Act::Good
        }
    });
    thread::scope(|scope| {
        for _ in 0..4 {
            let k = make();
            scope.spawn(move || {
                let _ = k.tick();
            });
        }
    });
    *fake.plan.lock().unwrap() = Box::new(|_, _| Act::Good);
    first.tick().unwrap();
    assert_eq!(shown(&first, "main", "next"), Some((3, Some(50))));
    let steps = first
        .book(APP)
        .unwrap()
        .entries()
        .filter(|it| matches!(it.change, Change::Step(_)))
        .count();
    assert_eq!(steps, 1);

    // Advance +24h: four keepers race to fire the final `Step` (100%).
    now.store(begin_at + 30 * 3600, Ordering::SeqCst);
    thread::scope(|scope| {
        for _ in 0..4 {
            let k = make();
            scope.spawn(move || {
                k.tick().unwrap();
            });
        }
    });
    assert_eq!(shown(&first, "main", "list"), Some((3, None)));
    assert_eq!(shown(&first, "main", "next"), None);
    let steps = first
        .book(APP)
        .unwrap()
        .entries()
        .filter(|it| matches!(it.change, Change::Step(_)))
        .count();
    assert_eq!(steps, 2);
}

#[test]
fn counts_flush_from_two_servers_on_one_bucket() {
    let (temp, fake) = (Temp::new("counts-bucket"), Fake::new());
    let config = settings(&fake, &temp, "reports");
    let a = on(Box::new(store(&config)));
    let b = on(Box::new(store(&config)));
    let dev = quick_dev("Ann");
    a.add_app(APP, dev.key.clone(), dev.second.clone(), "owner")
        .unwrap();
    dev.send(&a, &dev.release(&state(&a), 1, 1)).unwrap();
    // A channel is a directory under the app. Reports live under a different root.
    ask(&a, "channel counts").unwrap();
    b.begin().unwrap();
    let body=b"drip counts 1\nmsg 0000000000000000\napp in.example\nrelease 1\nday 2020-01-01\nstarts 1\nbad 0\nbug_starts 0\ncrashes 0\n";
    thread::scope(|s| {
        for k in [&a, &b] {
            s.spawn(move || {
                let c = crate::counts::Counts::default();
                c.take(k, APP, body).unwrap();
                c.flush(k).unwrap();
            });
        }
    });
    let paths = a.store.list_deep("counts", 2).unwrap();
    assert_eq!(paths.len(), 2);
    let all = crate::counts::Counts::default();
    let report = all.report(&a, APP, NOW / 86400).unwrap();
    assert!(report.text().contains("2 starts"));
}

#[test]
fn a_broken_switch_file_does_not_hold_back_releases() {
    let (temp, fake) = (Temp::new("switch-offline"), Fake::new());
    let settings = settings(&fake, &temp, "switches");
    let make = || on(Box::new(store(&settings)));
    let first = make();
    let dev = quick_dev("Ann");
    first
        .add_app(APP, dev.key.clone(), dev.second.clone(), "owner")
        .unwrap();
    let one = dev.changed(
        &state(&first),
        1,
        1,
        |list| {
            list.exports.push(drip_code::exports::Export {
                plugin: "switches".into(),
                maker: "of".into(),
                name: "new_list".into(),
                value: drip_code::exports::Constant::Bool(false),
            });
        },
        |_| {},
    );
    dev.send(&first, &one).unwrap();
    let file = "ext/switches/in.example";
    let bytes = || first.store.read(file).unwrap().unwrap();
    assert_eq!(bytes(), b"DSW1\0\0");
    *fake.plan.lock().unwrap() = Box::new(|_, req| {
        if req.starts_with("PUT ") && req.ends_with("/ext/switches/in.example") {
            Act::Says(403, "AccessDenied")
        } else {
            Act::Good
        }
    });
    let done = ask(&first, "switch new_list set 01010001 313030").unwrap();
    if !is_real() {
        assert!(done.late.is_some());
    }
    let two = dev.release(&state(&first), 2, 2);
    dev.send(&first, &two).unwrap();
    assert_eq!(shown(&first, "main", "list"), Some((2, None)));
    *fake.plan.lock().unwrap() = Box::new(|_, _| Act::Good);
    first.store.replace(file, &vec![0; 100_000]).unwrap();
    let other = make();
    other.begin().unwrap();
    assert_eq!(bytes(), b"DSW1\x01\0\x08new_list\x64\0\0\x01\x01\0\x01");
    ask(&other, "switch new_list stop - -").unwrap();
    assert_eq!(bytes(), b"DSW1\0\0");
}
