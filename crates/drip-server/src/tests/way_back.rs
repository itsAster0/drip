//! A release that the server takes back without a key, with the list that was signed for that together with the release.

use super::*;
use drip_engine::release::WayBack;

impl Developer {
    /// This release with the way back from it to release `to` with module `code`, or to the app for 0.
    pub(super) fn with_way(&self, parcel: Parcel, to: u64, code: i64) -> Parcel {
        self.with_changed_way(parcel, to, code, |_| {})
    }

    fn with_changed_way(
        &self,
        parcel: Parcel,
        to: u64,
        code: i64,
        change: impl FnOnce(&mut List),
    ) -> Parcel {
        let module = module(code);
        let file = File {
            name: sha256(&module),
            size: module.len() as u32,
        };
        let mut back = List {
            files: if to == 0 { vec![] } else { vec![file] },
            to_app: to == 0,
            way_back: Some(WayBack {
                from: parcel.list.number,
                to,
            }),
            ..parcel.list.clone()
        };
        change(&mut back);
        let bytes = back.encode().unwrap();
        let signed = (self.sign)(&bytes);
        self.with_paper(parcel, sha256(&bytes), signed)
    }

    /// This release with these bytes as its way back.
    fn with_paper(&self, mut parcel: Parcel, name: Name, signed: Vec<u8>) -> Parcel {
        let text = drip_release::unsigned(&parcel.signed).unwrap();
        let mut slip = Slip::decode(text).unwrap();
        slip.ways_back.push((name, sha256(&signed)));
        parcel.parts.insert(Part::Paper(sha256(&signed)), signed);
        parcel.signed = (self.sign)(slip.encode().as_bytes());
        parcel
    }

    fn sends(&self, keeper: &Keeper, number: u64, to: u64) {
        let parcel = self.release(&state(keeper), number, number as i64);
        let parcel = self.with_way(parcel, to, to as i64);
        assert_eq!(self.send(keeper, &parcel).unwrap().late, None);
    }
}

/// What `.next` holds: the number, the way back in it, and its share.
fn next(keeper: &Keeper, channel: &str) -> Option<(u64, Option<WayBack>, u8)> {
    let short = can(&quick_dev("").key).short_name();
    let bytes = keeper
        .store
        .read(&format!("{APP}/{channel}/{short}/0.next"))
        .unwrap()?;
    let (share, rule, signed) = decode_next(&bytes).unwrap();
    assert!(rule.is_empty());
    let list = List::decode(&signed[7..]).unwrap();
    Some((list.number, list.way_back, share))
}

fn back(from: u64, to: u64) -> Option<(u64, Option<WayBack>, u8)> {
    Some((from, Some(WayBack { from, to }), 100))
}

fn no(result: Result<Done, Trouble>, why: &str) {
    let said = result.err().map(|it| it.to_string()).unwrap_or_default();
    assert!(said.contains(why), "{said:?} isn't {why:?}");
}

#[test]
fn a_release_is_taken_back_on_its_way_paused_or_when_all_have_it() {
    let dev = quick_dev("Ann");
    for (name, before) in [
        ("part", vec!["share main 10"]),
        ("paused", vec!["share main 10", "stop main"]),
        ("all", vec![]),
    ] {
        let temp = Temp::new(&format!("back-{name}"));
        let k = with_releases(&temp.0, 2);
        ask(&k, "new main 50, 100 after 1d").unwrap();
        dev.sends(&k, 3, 2);
        for change in &before {
            ask(&k, change).unwrap();
        }
        if before.is_empty() {
            ask(&k, "share main 100").unwrap();
            assert_eq!(main_has(&k), Some(3));
        }
        ask(&k, "revert main 3").unwrap();
        // A new phone never gets it, and those that have it go back.
        assert_eq!(main_has(&k), Some(2), "{name}");
        assert_eq!(next(&k, "main"), back(3, 2), "{name}");
        // It goes nowhere any more.
        for change in ["give main 3 100", "give main 3 10"] {
            no(ask(&k, change), "Release 3 was taken back");
        }
        no(ask(&k, "share main 100"), "nothing to share out");
        no(ask(&k, "revert main 3"), "was taken back in `main` already");
        no(ask(&k, "revert main 2"), "was taken back in `main` already");
        assert!(state(&k).refresh_blocked().unwrap().contains("taken back"));

        // The next one ends it: on its way it takes the place, and when it's stopped the way back is there again.
        let next_one = dev.release(&state(&k), 4, 4);
        no(
            dev.send(&k, &dev.with_way(next_one, 3, 3)),
            "leads to release 3, which was taken back",
        );
        dev.sends(&k, 4, 2);
        assert_eq!(next(&k, "main"), Some((4, None, 50)), "{name}");
        ask(&k, "stop main").unwrap();
        assert_eq!(next(&k, "main"), back(3, 2), "{name}");
        ask(&k, "give main 4 100").unwrap();
        assert_eq!((main_has(&k), next(&k, "main")), (Some(4), None));
        ask(&k, "revert main 4").unwrap();
        assert_eq!((main_has(&k), next(&k, "main")), (Some(2), back(4, 2)));
    }
}

#[test]
fn a_rollback_ends_a_way_back_and_has_none_itself() {
    let temp = Temp::new("back-rollback");
    let k = with_releases(&temp.0, 2);
    let dev = quick_dev("Ann");
    no(ask(&k, "revert main 2"), "no way back was signed with it");
    dev.sends(&k, 3, 2);
    ask(&k, "revert main 3").unwrap();
    let to = |it: &mut Slip| it.back_to = Some(BackTo::Release(2));
    let rollback = dev.changed(&state(&k), 4, 2, |_| {}, to);
    no(
        dev.send(&k, &dev.with_way(rollback.clone(), 2, 2)),
        "A rollback has no way back",
    );
    dev.send(&k, &rollback).unwrap();
    assert_eq!((main_has(&k), next(&k, "main")), (Some(4), None));
    no(ask(&k, "revert main 4"), "it went back itself");
}

#[test]
fn a_first_release_over_the_air_leads_back_to_the_app() {
    let temp = Temp::new("back-app");
    let k = with_releases(&temp.0, 1);
    no(ask(&k, "revert main 1"), "phones have it from the store");
    quick_dev("Ann").sends(&k, 2, 0);
    ask(&k, "revert main 2").unwrap();
    // The app itself is release 1, and nothing is there for a new phone.
    assert_eq!((main_has(&k), next(&k, "main")), (None, back(2, 0)));
}

#[test]
fn a_channel_that_has_it_too_gives_it_to_no_more_phones() {
    let temp = Temp::new("back-channels");
    let k = with_releases(&temp.0, 2);
    let dev = quick_dev("Ann");
    ask(&k, "channel beta").unwrap();
    ask(&k, "channel late").unwrap();
    dev.sends(&k, 3, 2);
    ask(&k, "give beta 3 10, 50 after 1d").unwrap();
    ask(&k, &format!("give late 3 100 | at {}", NOW + 86_400)).unwrap();
    let was = state(&k);
    let change = Change::decode("revert main 3\n").unwrap();
    let mut then = was.clone();
    then.apply(&change, NOW).unwrap();
    let said = crate::words::will(&was, &then, "main", &change);
    assert!(said.contains("Release 3 stays in `beta`"), "{said}");
    ask(&k, "revert main 3").unwrap();
    let now = state(&k);
    assert_eq!(now.channels["beta"].due(), None);
    assert_eq!(now.channels["late"].waiting, None);
    assert_eq!(next(&k, "beta"), Some((3, None, 10)));
    no(ask(&k, "share beta 50"), "Release 3 was taken back");
    // A new channel begins with what `main` has now.
    ask(&k, "channel new").unwrap();
    assert_eq!(shown(&k, "new", "list"), Some((2, None)));
    // Stopped there, or taken back there too.
    ask(&k, "revert beta 3").unwrap();
    assert_eq!(next(&k, "beta"), back(3, 2));
    let told = crate::words::told(&k.book(APP).unwrap()).pop().unwrap();
    assert_eq!(
        told.what,
        "took back release 3, version 1.2 in `beta`, so phones that have it go back"
    );
}

#[test]
fn nobody_goes_back_to_a_release_that_another_channel_took_back() {
    let temp = Temp::new("back-both");
    let k = with_releases(&temp.0, 2);
    let dev = quick_dev("Ann");
    ask(&k, "channel beta").unwrap();
    dev.sends(&k, 3, 2);
    // `beta` tries the next one while release 3 turns out to be bad.
    ask(&k, "new beta 100").unwrap();
    dev.sends(&k, 4, 3);
    ask(&k, "revert main 3").unwrap();
    assert_eq!(next(&k, "main"), back(3, 2));
    no(
        ask(&k, "revert beta 4"),
        "its way back leads to a release that was taken back too",
    );
    assert_eq!(next(&k, "beta"), None);
}

#[test]
fn a_way_back_that_is_not_right_stops_the_whole_release() {
    let temp = Temp::new("back-wrong");
    let k = with_releases(&temp.0, 2);
    let dev = quick_dev("Ann");
    let now = state(&k);
    let release = || dev.release(&now, 3, 3);
    let way = |change: &dyn Fn(&mut List)| dev.with_changed_way(release(), 2, 2, change);
    let refused = |parcel: Parcel, why: &str| {
        no(dev.send(&k, &parcel), why);
        assert_eq!(k.book(APP).unwrap().count(), 3, "{why}");
    };
    let from = |from, to| Some(WayBack { from, to });
    refused(way(&|it| it.app = "in.other".into()), "another release");
    refused(way(&|it| it.preview = Some("x".into())), "another release");
    refused(way(&|it| it.key.turn = 1), "Only the first key signs");
    refused(way(&|it| it.made_for = "0".repeat(16)), "get nothing from");
    refused(
        way(&|it| {
            it.number = 4;
            it.way_back = from(4, 2);
        }),
        "from another release",
    );
    refused(way(&|it| it.way_back = None), "from another release");
    // It would read what the release or an older one saved as something else.
    let saves = |ty: Type| {
        move |it: &mut List| {
            it.saved.insert("app.a".into(), ty.clone());
        }
    };
    let saving = dev.changed(&now, 3, 3, saves(Type::Int), |_| {});
    refused(
        dev.with_changed_way(saving, 2, 2, saves(Type::Text)),
        "app.a",
    );
    // Code that no release before it had, although the file is there.
    refused(dev.with_way(release(), 2, 3), "what an older release has");
    refused(dev.with_way(release(), 2, 99), "what an older release has");
    // Two for the same builds.
    refused(
        dev.with_way(dev.with_way(release(), 2, 2), 0, 0),
        "two ways back",
    );
    // The second key, a thief, and one whose bytes aren't those that the slip names.
    let good = dev.with_way(release(), 2, 2);
    let slip = Slip::decode(&good.signed[7..]).unwrap();
    let (name, signed) = slip.ways_back[0];
    let list = good.parts[&Part::Paper(signed)][7..].to_vec();
    let paper = |key, name| dev.with_paper(release(), name, quick_sign(key, &list));
    refused(paper(2, name), "Only the first key signs");
    refused(paper(9, name), "the signature is wrong");
    refused(paper(1, sha256(b"other")), "Only the first key signs");
    // The list itself can't be a way back.
    let own = dev.changed(&now, 3, 3, |it| it.way_back = from(3, 2), |_| {});
    refused(own, "isn't what the slip says");
    dev.send(&k, &good).unwrap();
}

#[test]
fn a_new_first_key_signs_the_way_back_from_the_release_that_brings_it() {
    let temp = Temp::new("back-key");
    let k = with_releases(&temp.0, 2);
    let mut dev = quick_dev("Ann");
    dev.key = Key {
        turn: 1,
        public: vec![3, 0, 0],
    };
    dev.sign = Box::new(|it| quick_sign(2, it));
    let release = dev.release(&state(&k), 3, 3);
    no(
        dev.send(&k, &dev.with_way(release.clone(), 0, 0)),
        "Only the first key signs",
    );
    let list = List {
        files: vec![],
        to_app: true,
        way_back: Some(WayBack { from: 3, to: 0 }),
        ..release.list.clone()
    };
    let bytes = list.encode().unwrap();
    let good = dev.with_paper(release, sha256(&bytes), quick_sign(3, &bytes));
    dev.send(&k, &good).unwrap();
    ask(&k, "revert main 3").unwrap();
    let short = can(&dev.key).short_name();
    let next = |turn: u32| {
        let path = format!("{APP}/main/{short}/{turn}.next");
        k.store.read(&path).unwrap()
    };
    // Only phones that run release 3 know the new key.
    assert!(next(0).is_none() && next(1).is_some());
}

#[test]
fn a_bad_release_is_taken_back_only_when_somebody_wants_that() {
    let temp = Temp::new("back-bad");
    let k = with_releases(&temp.0, 2);
    let dev = quick_dev("Ann");
    ask(&k, "new main 10").unwrap();
    no(ask(&k, "revert_bad main on"), "`--stop-bad on`");
    ask(&k, "guard main 2% 2x from 200").unwrap();
    dev.sends(&k, 3, 2);
    let bad = |release| Change::Bad {
        channel: "main".into(),
        release,
        now: (9, 200),
        before: (0, 200),
    };
    no(
        k.ask(APP, k.book(APP).unwrap().count(), &bad(3), "owner"),
        "Nobody can ask for that",
    );
    // Off: it only stops.
    let mut only = state(&k);
    only.apply(&bad(3), NOW).unwrap();
    assert_eq!(only.channels["main"].back_from, None);
    // On: it's taken back, and one without a way back stops.
    ask(&k, "revert_bad main on").unwrap();
    k.by_itself(APP, "the counts", |_| Some(bad(3))).unwrap();
    assert_eq!((main_has(&k), next(&k, "main")), (Some(2), back(3, 2)));
    let told = crate::words::told(&k.book(APP).unwrap()).pop().unwrap();
    assert!(
        told.what.starts_with("took back release 3"),
        "{}",
        told.what
    );
    dev.send(&k, &dev.release(&state(&k), 4, 4)).unwrap();
    k.by_itself(APP, "the counts", |_| Some(bad(4))).unwrap();
    assert_eq!(state(&k).channels["main"].back_from, Some(3));
    assert_eq!(next(&k, "main"), back(3, 2));
    // Without the one there is no other.
    ask(&k, "guard main off").unwrap();
    assert!(!state(&k).channels["main"].revert_bad);
}

#[test]
fn an_ended_preview_brings_its_phones_back_for_seven_days() {
    let temp = Temp::new("back-preview");
    let now = Arc::new(AtomicU64::new(NOW));
    let clock = now.clone();
    let k = Keeper {
        now: Box::new(move || clock.load(Ordering::SeqCst)),
        ..with_releases(&temp.0, 2)
    };
    let dev = quick_dev("Ann");
    let send = |parcel: Parcel| {
        for (part, bytes) in &parcel.parts {
            k.put(APP, *part, bytes).unwrap();
        }
        k.take_preview(APP, &parcel.signed, 3_600)
    };
    let preview = dev.preview_release(&state(&k), 3, 30, "try");
    // One that names no preview could be given to everybody.
    let open = dev.with_changed_way(preview.clone(), 2, 2, |it| it.preview = None);
    no(send(open), "another release");
    send(dev.with_way(preview, 2, 2)).unwrap();
    no(ask(&k, "revert preview/try 3"), "go back when it ends");
    assert_eq!(next(&k, "preview/try"), None);
    now.store(NOW + 3_600, Ordering::SeqCst);
    k.tick().unwrap();
    assert_eq!(shown(&k, "preview/try", "list"), None);
    assert_eq!(next(&k, "preview/try"), back(3, 2));
    // No other channel ever gives it.
    assert_eq!((main_has(&k), next(&k, "main")), (Some(2), None));
    no(ask(&k, "forget preview/try"), "Nobody can ask for that");
    now.store(NOW + 3_600 + 7 * 86_400 - 1, Ordering::SeqCst);
    k.tick().unwrap();
    assert_eq!(next(&k, "preview/try"), back(3, 2));
    now.store(NOW + 3_600 + 7 * 86_400, Ordering::SeqCst);
    k.tick().unwrap();
    assert_eq!(next(&k, "preview/try"), None);
    assert!(state(&k).expired_previews.contains("preview/try"));
    // Opened again, it's an active preview, and nobody goes back.
    let again = dev.preview_release(&state(&k), 4, 40, "try");
    send(dev.with_way(again, 2, 2)).unwrap();
    ask(&k, "expire preview/try").unwrap();
    assert_eq!(next(&k, "preview/try"), back(4, 2));
    ask(&k, "preview preview/try 1h").unwrap();
    assert_eq!(next(&k, "preview/try"), None);
}

#[test]
fn prune_keeps_what_a_way_back_needs() {
    let temp = Temp::new("back-prune");
    let k = with_releases(&temp.0, 2);
    let dev = quick_dev("Ann");
    dev.sends(&k, 3, 2);
    for number in 4..=6 {
        dev.send(&k, &dev.release(&state(&k), number, number as i64))
            .unwrap();
    }
    let options = crate::prune::PruneOptions {
        keep: 1,
        older_than: 0,
    };
    let later = clock() + 400 * 86_400;
    let removes = |code: i64| {
        let plan = crate::prune::plan(&*k.store, options, later).unwrap();
        plan.remove
            .iter()
            .any(|it| it.name == sha256(&module(code)))
    };
    // Release 2 is old by now, until the newest one leads back to it.
    assert!(removes(2) && removes(3));
    dev.sends(&k, 7, 2);
    assert!(!removes(2) && removes(3));
    ask(&k, "revert main 7").unwrap();
    assert!(!removes(2) && removes(3));
}

/// A phone with the real signatures: it gets the release, goes back without a key, and gets the next one.
#[test]
fn a_phone_goes_back_and_takes_the_next_release() {
    let real = real("back-phone", |_| {});
    real.add();
    let send = |number: u64, to: u64| {
        let parcel = real.dev.release(&real.state(), number, number as i64);
        let parcel = match to {
            0 if number < 3 => parcel,
            _ => real.dev.with_way(parcel, to, to as i64),
        };
        assert_eq!(real.send(&parcel), (200, String::new()));
    };
    send(1, 0);
    send(2, 0);
    let (mut old, mut new) = (Phone::new(&real, "old"), Phone::new(&real, "new"));
    assert_eq!(old.looks(&real), Some(2));
    send(3, 2);
    let mut third = Phone::new(&real, "third");
    assert_eq!((new.looks(&real), third.looks(&real)), (Some(3), Some(3)));
    let revert = Change::Revert {
        channel: "main".into(),
        release: 3,
    };
    let asked = shown_ask(real.book().count(), &revert);
    let what = format!("POST /api/{APP}/changes");
    let (status, _) = real.text(&what, &real.owner(), asked.as_bytes());
    assert_eq!(status, 200);
    // The one with release 3 has the code of release 2 now, and calls itself so. The other one stays.
    for _ in 0..2 {
        assert_eq!((old.looks(&real), new.looks(&real)), (Some(2), Some(2)));
    }
    // It has to start with that code too. Only one program can hold the folder of a phone.
    assert_eq!(third.looks(&real), Some(2));
    drop(third);
    let (folder, second) = (real._temp.0.join("third"), real.dev.second.clone());
    let inside = List {
        files: vec![],
        ..can(&real.dev.key)
    };
    let verify = Box::new(drip_release::verify);
    let (_, runs) = Releases::start(&folder, inside, second, verify).unwrap();
    assert_eq!(runs.unwrap().files, [module(2)]);
    send(4, 2);
    assert_eq!((old.looks(&real), new.looks(&real)), (Some(4), Some(4)));
}
