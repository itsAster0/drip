use super::*;
use drip_engine::release::WayBack;

/// Release `number` after `past`, with module `code`.
fn next(builds: &[Build], past: &[List], history: &History, code: i64) -> Plan {
    let app = &builds[0].app;
    let make = |_: &List, _: &str| {
        Ok(Made {
            list: app.list.clone(),
            modules: vec![module(code)],
            ..Made::default()
        })
    };
    super::super::plan(builds, app, past, history, NOW, &About::default(), make).unwrap()
}

fn ways(
    builds: &[Build],
    past: &[List],
    history: &History,
    plan: &Plan,
    leads: &Leads,
) -> WaysBack {
    let moved = BTreeMap::new();
    let before = Before {
        past,
        history,
        moved: &moved,
    };
    let file = |name| {
        let found = (0..20).map(module).find(|it| sha256(it) == name);
        found.ok_or_else(|| "There is no such file".to_string())
    };
    ways_back(builds, &before, plan, leads, file)
}

const BEFORE: Leads = Leads {
    to_app: false,
    refresh_of: None,
    taken_back: BTreeSet::new(),
};

/// The one list, which each phone with the release has to take.
fn only(ways: &WaysBack, plan: &Plan, builds: &[Build]) -> List {
    assert_eq!(ways.len(), 1);
    let list = ways.values().next().unwrap().clone().unwrap();
    let Way::Air(release) = &plan.groups[0].way else {
        panic!("{plan}");
    };
    for build in builds {
        let inside = &build.app.list;
        let taken = accept(inside, &release.list, &list.key, Signer::First, &list);
        assert_eq!(taken, Ok(()));
        assert_ne!(list.code(inside), release.list.code(inside));
    }
    assert_eq!((list.number, list.important_at), (plan.number, 0));
    list
}

fn why(ways: &WaysBack) -> String {
    ways.values()
        .next()
        .unwrap()
        .clone()
        .unwrap_err()
        .join("\n")
}

#[test]
fn a_way_back_leads_to_the_code_before_the_release() {
    let app = http(1);
    let b1 = [build(1, app.clone())];
    let past: Vec<List> = (2..=4)
        .map(|it| kept(it, &app, |list| list.data = it.to_string()))
        .collect();
    let all = history(4, &[]);
    let plan = next(&b1, &past, &all, 9);
    let list = only(&ways(&b1, &past, &all, &plan, &BEFORE), &plan, &b1);
    assert_eq!(list.way_back, Some(WayBack { from: 5, to: 4 }));
    assert_eq!(list.files, past[2].files);
    assert_eq!(list.data, "4");

    // After a rollback to release 2, that is what phones ran.
    let mut past = past;
    let mut undone = kept(2, &app, |_| ());
    undone.number = 5;
    past.push(undone);
    let all = history(5, &[(5, 2)]);
    let plan = next(&b1, &past, &all, 9);
    let list = only(&ways(&b1, &past, &all, &plan, &BEFORE), &plan, &b1);
    assert_eq!(list.way_back, Some(WayBack { from: 6, to: 5 }));
    assert_eq!(list.files, past[0].files);

    // Never to one that was taken back itself.
    let taken = Leads {
        taken_back: BTreeSet::from([5]),
        ..BEFORE
    };
    let list = only(&ways(&b1, &past, &all, &plan, &taken), &plan, &b1);
    assert_eq!(list.way_back, Some(WayBack { from: 6, to: 0 }));

    // To the app, when somebody wants that or nothing else was there.
    let to_app = Leads {
        to_app: true,
        ..BEFORE
    };
    let list = only(&ways(&b1, &past, &all, &plan, &to_app), &plan, &b1);
    assert!(list.to_app && list.files.is_empty());
    assert_eq!(list.way_back, Some(WayBack { from: 6, to: 0 }));
    let (past, all) = (vec![], history(1, &[]));
    let plan = next(&b1, &past, &all, 9);
    let list = only(&ways(&b1, &past, &all, &plan, &BEFORE), &plan, &b1);
    assert_eq!(list.way_back, Some(WayBack { from: 2, to: 0 }));
}

/// It's signed before anybody knows what the release gets wrong, and the code before it did its own repair already.
#[test]
fn a_way_back_puts_no_values_back() {
    let mut app = http(1);
    app.list.saved.insert("app.cart".into(), Type::Int);
    let b1 = [build(1, app.clone())];
    let cart = BTreeMap::from([("app.cart".to_string(), (2, 2))]);
    let mut past: Vec<List> = (2..=3).map(|it| kept(it, &app, |_| ())).collect();
    past[1].restore = cart.clone();
    let all = history(3, &[]);
    let about = About {
        restore: cart.clone(),
        ..About::default()
    };
    let make = |_: &List, _: &str| {
        Ok(Made {
            list: app.list.clone(),
            modules: vec![module(9)],
            ..Made::default()
        })
    };
    let plan = super::super::plan(&b1, &app, &past, &all, NOW, &about, make).unwrap();
    let Way::Air(release) = &plan.groups[0].way else {
        panic!("{plan}");
    };
    assert_eq!(release.list.restore, cart);
    let list = only(&ways(&b1, &past, &all, &plan, &BEFORE), &plan, &b1);
    assert!(list.way_back.is_some() && list.restore.is_empty());
}

#[test]
fn a_refresh_leads_back_to_what_was_before_the_refreshed_release() {
    let app = http(1);
    let b1 = [build(1, app.clone())];
    let past: Vec<List> = (2..=3).map(|it| kept(it, &app, |_| ())).collect();
    let all = history(3, &[]);
    let key = key(0, b"first");
    let fresh = refresh(&b1, &key, &past, &all, NOW, "", |_| Ok(module(3))).unwrap();
    let leads = Leads {
        refresh_of: Some(3),
        ..BEFORE
    };
    let list = only(
        &ways(&b1, &past, &all, &fresh.plan, &leads),
        &fresh.plan,
        &b1,
    );
    assert_eq!(list.way_back, Some(WayBack { from: 4, to: 2 }));
}

#[test]
fn a_release_that_saves_what_the_old_code_cannot_read_has_no_way_back() {
    let app = http(1);
    let b1 = [build(1, app.clone())];
    let shape = |fields: &[(&str, Type, bool)]| {
        let fields = profile(fields);
        move |it: &mut List| {
            it.saved.insert("app.me".into(), named("app.Profile"));
            it.types.insert("app.Profile".into(), fields);
        }
    };
    let old = kept(2, &app, shape(&[("name", Type::Text, false)]));
    let all = history(2, &[]);
    let make = |_: &List, _: &str| {
        let mut list = app.list.clone();
        shape(&[("name", Type::Text, false), ("age", Type::Int, true)])(&mut list);
        Ok(Made {
            list,
            modules: vec![module(9)],
            ..Made::default()
        })
    };
    let past = [old];
    let plan = super::super::plan(&b1, &app, &past, &all, NOW, &About::default(), make).unwrap();
    // One more field is read by the old code too.
    only(&ways(&b1, &past, &all, &plan, &BEFORE), &plan, &b1);

    // Something that the old code would read wrong stops the way back, and not the release.
    let mut bad = plan.clone();
    let Way::Air(release) = &mut bad.groups[0].way else {
        panic!("{plan}");
    };
    shape(&[("name", Type::Int, false)])(&mut release.list);
    let found = ways(&b1, &past, &all, &bad, &BEFORE);
    assert!(why(&found).contains("another type"), "{}", why(&found));
    let said = said_ways_back(&found, 3, &all);
    assert!(
        said.contains("can't take back release 3 by itself"),
        "{said}"
    );

    // A module that isn't here any more is a reason too.
    let moved = BTreeMap::new();
    let before = Before {
        past: &past,
        history: &all,
        moved: &moved,
    };
    let lost = ways_back(&b1, &before, &plan, &BEFORE, |_| Err("It's gone".into()));
    assert_eq!(why(&lost), "It's gone");
}

#[test]
fn a_way_back_is_signed_by_the_first_key_only() {
    let temp = Folder::new("way-back-keys");
    let keys = Keys::new(&temp.0);
    keys.make_unprotected().unwrap();
    let app = signed_with(http(1), 0, &keys);
    let b1 = [build(1, app.clone())];
    let past = [kept(2, &app, |_| ())];
    let all = history(2, &[]);
    let plan = next(&b1, &past, &all, 9);
    let found = ways(&b1, &past, &all, &plan, &BEFORE);
    let signed = sign_ways_back(&found, &keys, &plan, &b1).unwrap();
    let [one] = &signed[..] else {
        panic!("{}", signed.len());
    };
    let (first, second) = (keys.first_public().unwrap(), keys.second_public().unwrap());
    let (signer, _, list) = open(&one.bytes, &first, &second, &verify).unwrap();
    assert_eq!(signer, Signer::First);
    assert_eq!(list, only(&found, &plan, &b1));
    assert_eq!(one.short_name, list.made_for);
    // It says so before anybody is asked.
    assert_eq!(
        said_ways_back(&found, 3, &all),
        "It also signs the way back from release 3 to release 2, version 1.1. The server can use that without a key (`--no-revert` leaves it out)\n"
    );
}

#[test]
fn a_preview_leads_back_to_the_newest_release_for_everybody() {
    let app = http(1);
    let b1 = [build(1, app.clone())];
    let past = [
        kept(2, &app, |_| ()),
        kept(3, &app, |it| it.preview = Some("other".into())),
    ];
    let mut sent = history(2, &[]);
    let other = Sent {
        version: "1.2".into(),
        preview: Some("other".into()),
        ..Sent::default()
    };
    sent = sent.with(3, other);
    let make = |_: &List, _: &str| {
        Ok(Made {
            list: app.list.clone(),
            modules: vec![module(9)],
            ..Made::default()
        })
    };
    let source = &past[0];
    let about = About::default();
    let plan = plan_preview(&b1, &app, &past, &sent, source, "try", NOW, &about, make).unwrap();
    let Way::Air(release) = &plan.plan.groups[0].way else {
        panic!("{}", plan.plan);
    };
    assert_eq!(release.list.preview.as_deref(), Some("try"));
    let list = only(
        &ways(&b1, &past, &sent, &plan.plan, &BEFORE),
        &plan.plan,
        &b1,
    );
    assert_eq!(list.way_back, Some(WayBack { from: 4, to: 2 }));
    assert_eq!(list.preview.as_deref(), Some("try"));
}
