use super::tests::{
    SECOND, download, key, release, run, sample, signed, signed_by, start, start_unseen,
};
use super::{
    Channels, Download, Error, Facts, List, Next, Release, Releases, Rule, Want, WayBack,
    encode_next, file_path, sha256,
};
use crate::saved::pretend::Pretend;

/// What is signed together with `from`, and leads to the code of `to` or of the app.
fn way_back(from: &Release, to: Option<&Release>) -> Release {
    let mut back = to.cloned().unwrap_or_else(|| {
        let mut app = release(3, &[]);
        app.list.to_app = true;
        app.list.gone.clear();
        app
    });
    back.list.way_back = Some(WayBack {
        from: from.list.number,
        to: back.list.number * u64::from(to.is_some()),
    });
    back.list.number = from.list.number;
    back.list.key = from.list.key.clone();
    back
}

fn numbered(base: &Release, number: u64) -> Release {
    let mut next = base.clone();
    next.list.number = number;
    next
}

/// A phone that had these releases one after the other, and each was good.
fn phone_with(all: &[&Release]) -> Pretend {
    let disk = Pretend::new(1);
    for one in all {
        download(&mut run(&disk).0, one).unwrap();
    }
    run(&disk);
    disk
}

fn offer(disk: &Pretend, list: &List) -> Result<usize, Error> {
    let (mut phone, _) = start(disk, sample());
    phone.offer(&signed(list)).map(|missing| missing.len())
}

#[test]
fn a_way_back_moves_a_phone_from_a_release_to_the_one_before_and_it_never_takes_that_again() {
    let (four, five) = (release(4, &["four"]), release(5, &["five"]));
    let back = way_back(&five, Some(&four));
    let disk = phone_with(&[&four, &five]);
    let (mut phone, _) = start(&disk, sample());
    // The module is here still, because it was the one before.
    assert_eq!(download(&mut phone, &back), Ok(0));
    assert_eq!(phone.ready().map(|it| it.number), Some(4));
    let (mut phone, running) = start(&disk, sample());
    assert_eq!(running, Some(back.clone()));
    // Nothing that it saves is on the disk before its first screen, as with every release.
    assert!(phone.is_new());
    phone.shown().unwrap();
    assert_eq!(phone.called(&back.list), 4);
    assert_eq!(phone.undone(), vec![], "nothing went wrong on this phone");
    assert_eq!(phone.offer(&signed(&back.list)), Err(Error::Here));
    for again in [five.clone(), numbered(&five, 6)] {
        assert_eq!(phone.offer(&signed(&again.list)), Err(Error::Failed));
    }
    // A rollback has the same code, so only its number and its date come.
    let rolled = numbered(&four, 6);
    assert_eq!(download(&mut phone, &rolled), Ok(0));
    assert_eq!(phone.ready(), None);
    let seven = release(7, &["seven"]);
    assert_eq!(download(&mut phone, &seven), Ok(1));
    assert_eq!(run(&disk).1, Some(seven));
}

#[test]
fn a_way_back_is_only_for_phones_with_that_release() {
    let [four, five, six] = [4, 5, 6].map(|it| release(it, &[&format!("release {it}")]));
    let back = way_back(&five, Some(&four)).list;
    let from = Err(Error::NotFrom(5));
    assert_eq!(offer(&phone_with(&[]), &back), from);
    assert_eq!(offer(&phone_with(&[&four]), &back), from);
    let older = Err(Error::Older { offered: 5, has: 6 });
    assert_eq!(offer(&phone_with(&[&four, &five, &six]), &back), older);
    let disk = phone_with(&[&four, &five]);
    let (mut phone, _) = start(&disk, sample());

    let mut other = back.clone();
    other.app = "another".into();
    let wrong = phone.offer(&signed(&other));
    assert_eq!(wrong, Err(Error::OtherApp("another".into())));
    let mut other = back.clone();
    other.made_for = "0123456789abcdef".into();
    let wrong = phone.offer(&signed(&other));
    assert_eq!(wrong, Err(Error::OtherBuild("0123456789abcdef".into())));
    // The second key only brings a new first one.
    let mut other = back.clone();
    other.key = key(1);
    assert_eq!(phone.offer(&signed_by(SECOND, &other)), Err(Error::Key));
    assert_eq!(phone.offer(&signed_by(SECOND, &back)), Err(Error::Key));
    // Without that, it takes it.
    assert_eq!(phone.offer(&signed(&back)), Ok(vec![]));
}

#[test]
fn a_way_back_can_say_only_what_it_is_for() {
    let (four, five) = (release(4, &["four"]), release(5, &["five"]));
    let good = way_back(&five, Some(&four)).list;
    assert_eq!(List::decode(&good.encode().unwrap()), Ok(good.clone()));
    type Change = fn(&mut List);
    let bad: [Change; 8] = [
        |it| it.number = 6,
        |it| it.way_back = Some(WayBack { from: 5, to: 5 }),
        |it| it.way_back = Some(WayBack { from: 5, to: 0 }),
        |it| it.way_back = Some(WayBack { from: 0, to: 4 }),
        |it| it.to_app = true,
        |it| it.important_at = 5,
        |it| _ = it.notes.insert("en".into(), "Back".into()),
        |it| it.preview = Some("Not a name".into()),
    ];
    for (at, change) in bad.into_iter().enumerate() {
        let mut list = good.clone();
        change(&mut list);
        assert!(list.encode().is_err(), "{at}");
    }
}

#[test]
fn a_release_that_waits_or_is_on_its_first_try_is_taken_back_too() {
    let (four, five) = (release(4, &["four"]), release(5, &["five"]));
    let back = way_back(&five, Some(&four));
    // It waits: the phone just goes on with what it has, without another try.
    let disk = phone_with(&[&four]);
    let (mut phone, _) = start(&disk, sample());
    download(&mut phone, &five).unwrap();
    assert_eq!(download(&mut phone, &back), Ok(0));
    assert_eq!(phone.ready(), None);
    assert!(!phone.is_new());
    let (phone, running) = start(&disk, sample());
    assert_eq!(running.as_ref(), Some(&back));
    assert_eq!(phone.undone(), vec![]);
    assert_eq!(offer(&disk, &five.list), Err(Error::Failed));

    // It's on its first try, whether that shows a screen or not.
    for shows in [false, true] {
        let disk = phone_with(&[&four]);
        download(&mut start(&disk, sample()).0, &five).unwrap();
        let (mut phone, running) = start(&disk, sample());
        assert_eq!(running.as_ref(), Some(&five));
        assert_eq!(download(&mut phone, &back), Ok(0));
        if shows {
            phone.shown().unwrap();
        }
        assert_eq!(start(&disk, sample()).1.as_ref(), Some(&back), "{shows}");
    }

    // It's still on its way.
    let disk = phone_with(&[&four]);
    let (mut phone, _) = start(&disk, sample());
    phone.offer(&signed(&five.list)).unwrap();
    assert_eq!(phone.offer(&signed(&back.list)), Err(Error::NotFrom(5)));
}

#[test]
fn a_way_back_that_does_not_work_never_leads_to_the_release_again() {
    let (four, five) = (release(4, &["four"]), release(5, &["five"]));
    let app = way_back(&five, None);
    let same = way_back(&five, Some(&four));
    for (before, back, then) in [
        (vec![&four, &five], &app, Some(&four)),
        (vec![&five], &same, None),
        (vec![&four, &five], &same, Some(&four)),
    ] {
        let disk = phone_with(&before);
        download(&mut start(&disk, sample()).0, back).unwrap();
        for _ in 0..2 {
            assert_eq!(start(&disk, sample()).1.as_ref(), Some(back));
        }
        assert_eq!(start(&disk, sample()).1.as_ref(), then);
        assert_eq!(run(&disk).1.as_ref(), then);
    }
    // It was good, and crashes later.
    let disk = phone_with(&[&four, &five]);
    download(&mut start(&disk, sample()).0, &same).unwrap();
    start(&disk, sample()).0.shown().unwrap();
    for _ in 0..2 {
        assert_eq!(start(&disk, sample()).1.as_ref(), Some(&same));
    }
    assert_eq!(start(&disk, sample()).1, None);
}

#[test]
fn a_job_never_runs_a_release_that_was_taken_back() {
    let (four, five) = (release(4, &["four"]), release(5, &["five"]));
    let disk = phone_with(&[&four, &five]);
    let back = way_back(&five, None);
    download(&mut start(&disk, sample()).0, &back).unwrap();
    assert_eq!(start_unseen(&disk).1.as_ref(), Some(&four));
    assert_eq!(run(&disk).1, Some(back));
}

#[test]
fn the_app_itself_is_never_taken_back() {
    // A release with the very code of the app, and a way back to another one.
    let four = release(4, &["four"]);
    let mut five = release(5, &["inside"]);
    five.list.made_at = 2_000;
    let disk = phone_with(&[&four, &five]);
    let back = way_back(&five, Some(&four)).list;
    assert_eq!(offer(&disk, &back), Err(Error::NotFrom(5)));
    // Neither is one that would go on as it is.
    let six = numbered(&four, 6);
    let disk = phone_with(&[&four, &six]);
    let back = way_back(&six, Some(&four)).list;
    assert_eq!(offer(&disk, &back), Err(Error::NotFrom(6)));
}

#[test]
fn power_can_go_at_every_step_of_a_way_back() {
    let (four, five) = (release(4, &["four"]), release(5, &["five"]));
    for back in [way_back(&five, Some(&four)), way_back(&five, None)] {
        for waits in [false, true] {
            let prepare = |seed| {
                let disk = Pretend::new(seed);
                download(&mut run(&disk).0, &four).unwrap();
                download(&mut run(&disk).0, &five).unwrap();
                if !waits {
                    run(&disk);
                }
                let phone = if waits {
                    start_unseen(&disk).0
                } else {
                    start(&disk, sample()).0
                };
                (disk, phone)
            };
            let (probe, mut phone) = prepare(0);
            let before = probe.world().steps;
            download(&mut phone, &back).unwrap();
            let steps = probe.world().steps - before;
            assert!(steps > 5);
            for left in 0..=steps {
                for seed in 0..5 {
                    let (disk, mut phone) = prepare(seed);
                    disk.world().left = left;
                    let done = download(&mut phone, &back);
                    disk.world().lose_power();
                    disk.world().restart();
                    let (mut phone, running) = start(&disk, sample());
                    let running = running.expect("one of the two");
                    if done.is_ok() {
                        assert_eq!(running, back, "step {left}, seed {seed}");
                    }
                    // Either the release is as it was, or it's gone for good.
                    let again = phone.offer(&signed(&five.list));
                    if running == five {
                        assert_eq!(again, Err(Error::Here));
                        phone.shown().unwrap();
                        download(&mut phone, &back).unwrap();
                        assert_eq!(run(&disk).1.as_ref(), Some(&back));
                    } else {
                        // When the name of its list got lost, the phone is on what was good before.
                        assert!(running == back || running == four && done.is_err());
                        assert_eq!(again, Err(Error::Failed));
                    }
                }
            }
        }
    }
}

/// What a server answers, by its path. One that isn't here is missing.
struct Server(Vec<(String, Vec<u8>)>, Channels);

impl Server {
    fn give(&mut self, channel: &str, end: &str, release: &Release) {
        let list = &release.list;
        let bytes = match end {
            "next" => encode_next(100, &Rule::all(), &signed(list)),
            _ => signed(list),
        };
        let path = format!("{}/{channel}/{}/0.{end}", list.app, list.made_for);
        self.0.retain(|it| it.0 != path);
        self.0.push((path, bytes));
        for bytes in &release.files {
            self.0.push((file_path(sha256(bytes)), bytes.clone()));
        }
    }

    /// One look, and which lists were asked for.
    fn look(&self, phone: &mut Releases) -> (Result<Next, Error>, Vec<String>) {
        let (mut look, mut want) = Download::new(phone, Some(&self.1));
        let mut asked = vec![];
        loop {
            let Want { path, .. } = &want;
            if !path.starts_with("files/") {
                asked.push(path.clone());
            }
            let next = match self.0.iter().find(|it| it.0 == *path) {
                Some((_, bytes)) => look
                    .piece(phone, 0, bytes)
                    .and_then(|()| look.ended(phone, None)),
                None => look.missing(phone),
            };
            match next {
                Ok(Next::Get(next)) => want = next,
                done => return (done, asked),
            }
        }
    }
}

fn channels(joined: Option<&str>, chance: &[u8]) -> Channels {
    Channels {
        own: "main".into(),
        joined: joined.map(Into::into),
        chance: chance.into(),
        facts: Facts::default(),
    }
}

#[test]
fn a_server_brings_phones_back_also_those_without_a_chance() {
    let (four, five) = (release(4, &["four"]), release(5, &["five"]));
    let back = way_back(&five, Some(&four));
    for chance in [&b"some phone"[..], b""] {
        let mut server = Server(vec![], channels(None, chance));
        server.give("main", "list", &four);
        server.give("main", "next", &back);
        // Neither one that is new nor one with the older release hears anything of it.
        for before in [vec![], vec![&four]] {
            let disk = phone_with(&before);
            let (mut phone, _) = start(&disk, sample());
            let done = if before.is_empty() {
                Next::Ready
            } else {
                Next::Nothing
            };
            assert_eq!(server.look(&mut phone).0, Ok(done));
            assert_eq!(run(&disk).1.as_ref(), Some(&four));
        }
        let disk = phone_with(&[&four, &five]);
        let (mut phone, _) = start(&disk, sample());
        assert_eq!(server.look(&mut phone).0, Ok(Next::Ready));
        assert_eq!(server.look(&mut phone).0, Ok(Next::Ready));
        let (mut phone, running) = run(&disk);
        assert_eq!(running.as_ref(), Some(&back));
        assert_eq!(server.look(&mut phone).0, Ok(Next::Nothing));
        // Only a newer release ends it.
        let six = release(6, &["six"]);
        server.give("main", "list", &six);
        assert_eq!(server.look(&mut phone).0, Ok(Next::Ready));
        assert_eq!(run(&disk).1, Some(six));
    }
}

#[test]
fn a_preview_comes_only_from_its_own_channel() {
    let mut preview = release(5, &["five"]);
    preview.list.preview = Some("login".into());
    let four = release(4, &["four"]);
    let look = |joined, channel: &str, end, given: &Release| {
        let mut server = Server(vec![], channels(joined, b"some phone"));
        server.give(channel, end, given);
        let disk = phone_with(&[&four]);
        let (mut phone, _) = start(&disk, sample());
        let _ = server.look(&mut phone);
        phone.ready().is_some()
    };
    for end in ["next", "list"] {
        assert!(look(Some("preview/login"), "preview/login", end, &preview));
        assert!(!look(None, "main", end, &preview));
        assert!(!look(Some("beta"), "beta", end, &preview));
        assert!(!look(Some("preview/other"), "preview/other", end, &preview));
        let normal = release(5, &["five"]);
        assert!(!look(Some("preview/login"), "preview/login", end, &normal));
        assert!(look(Some("preview/login"), "main", end, &normal));
    }
}

#[test]
fn a_phone_takes_the_way_back_of_a_preview_before_it_hears_that_it_ended() {
    let four = release(4, &["four"]);
    let mut preview = release(5, &["five"]);
    preview.list.preview = Some("login".into());
    let mut back = way_back(&preview, Some(&four));
    back.list.preview = Some("login".into());
    let joined = channels(Some("preview/login"), b"some phone");
    let mut server = Server(vec![], joined);
    server.give("preview/login", "list", &preview);
    server.give("main", "list", &four);
    // One that never had the release before has to download it.
    for before in [vec![&four], vec![]] {
        let disk = phone_with(&before);
        let (mut phone, _) = start(&disk, sample());
        assert_eq!(server.look(&mut phone).0, Ok(Next::Ready));
        let (mut phone, running) = run(&disk);
        assert_eq!(running.as_ref(), Some(&preview));

        let mut ended = Server(vec![], server.1.clone());
        ended.give("main", "list", &four);
        ended.give("preview/login", "next", &back);
        let ends = |asked: &[String]| {
            let list = |it: &String| it.contains("/preview/login/") && it.ends_with(".list");
            asked.iter().any(list)
        };
        // The line is cut before the module is here, so the phone still belongs to the preview.
        let module = file_path(sha256(b"four"));
        ended.0.retain(|it| it.0 != module);
        let (done, asked) = ended.look(&mut phone);
        assert_eq!(done.is_ok(), !before.is_empty());
        assert!(!ends(&asked));
        ended.give("main", "list", &four);
        let (done, asked) = ended.look(&mut phone);
        assert_eq!(done, Ok(Next::Ready));
        assert_eq!(ends(&asked), !before.is_empty(), "only once it's here");
        assert!(ends(&ended.look(&mut phone).1));
        assert_eq!(run(&disk).1.as_ref(), Some(&back));
    }
}
