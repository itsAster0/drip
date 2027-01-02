use super::*;
use crate::Kind;
use crate::{Action, Command, Delivery, Query, View};

const ACTIONS: &[Action] = &[
    Action::State,
    Action::Parts,
    Action::Put,
    Action::Register,
    Action::Release,
    Action::Override,
    Action::Create,
    Action::Give,
    Action::Share,
    Action::Stop,
    Action::Revert,
    Action::Cancel,
    Action::Preview,
    Action::Advance,
    Action::Defaults,
    Action::Events,
];

fn open(temp: &Temp) -> Core {
    Core::open(Box::new(Folder::new(&temp.0).unwrap())).unwrap()
}
fn owner(core: &Core) -> Context<'_> {
    core.context("Ann", &[APP], &["*"], ACTIONS).unwrap()
}
fn register(context: &Context<'_>) -> Receipt {
    context
        .register(APP, developer("Ann").key, public(2))
        .unwrap()
}
fn app(context: &Context<'_>) -> (u64, State) {
    let View::App { seen, state, .. } = context.state(Query::App(APP)).unwrap() else {
        unreachable!()
    };
    (seen, *state)
}
fn upload(context: &Context<'_>, number: u64) -> Parcel {
    let parcel = developer("Ann").release(&app(context).1, number, number as i64);
    for (part, bytes) in &parcel.parts {
        context.put(APP, *part, bytes).unwrap()
    }
    parcel
}
fn send(context: &Context<'_>, number: u64, delivery: Delivery) -> Receipt {
    let parcel = upload(context, number);
    context
        .release(APP, app(context).0, &parcel.signed, delivery)
        .unwrap()
}
fn rollout() -> Rollout {
    Rollout::decode("10, 50 after 1h").unwrap()
}

fn denied<T>(result: Result<T, Trouble>) {
    assert!(matches!(result, Err(Trouble::Denied)))
}

#[test]
fn local_callers_need_the_right_app_channel_and_action() {
    let temp = Temp::new("no-access");
    let core = open(&temp);
    let context = owner(&core);
    let part = Part::File(sha256(b"x"));
    for other in [
        core.context("Ben", &["in.other"], &["*"], ACTIONS).unwrap(),
        core.context("Ben", &[APP], &["*"], &[]).unwrap(),
        core.context("Ben", &[APP], &["beta"], ACTIONS).unwrap(),
    ] {
        denied(other.state(Query::App(APP)));
        denied(other.state(Query::Channel(APP, MAIN)));
        denied(other.parts(APP, Batch::Missing, &[part]));
        denied(other.put(APP, part, b"x"));
        denied(other.register(APP, developer("Ann").key, public(2)));
        denied(other.release(APP, 0, &[], Delivery::Default));
        denied(other.change(APP, 0, MAIN, Command::Stop, ""));
    }
    assert!(
        core.context("Ann\nby Ben", &[APP], &["*"], ACTIONS)
            .is_err()
    );
    assert!(core.context("Ann", &[APP], &["../other"], ACTIONS).is_err());
    assert!(
        context
            .register(APP, developer("Ann").key, public(1))
            .is_err()
    );
    assert!(
        context
            .register(APP, developer("Ann").key, vec![0; 91])
            .is_err()
    );
    let first = register(&context);
    assert_eq!(first, register(&context));
    assert!(
        context
            .register(APP, developer("Ann").key, public(3))
            .is_err()
    );
    let limited = core.context("Ben", &[APP], &["main"], ACTIONS).unwrap();
    denied(limited.change(APP, 1, MAIN, Command::Defaults(rollout()), ""));
    denied(limited.change(APP, 1, MAIN, Command::Revert(1), ""));
    let uploader = core
        .context("Ben", &[APP], &["*"], &[Action::Release])
        .unwrap();
    denied(uploader.release(APP, 1, &[], Delivery::With(rollout())));
    denied(uploader.release(APP, 1, &[], Delivery::Preview(3600)));
    let View::Channel { seen, .. } = limited.state(Query::Channel(APP, MAIN)).unwrap() else {
        unreachable!()
    };
    assert_eq!(seen, first.seen);
    let View::Apps(apps) = context.state(Query::Apps).unwrap() else {
        unreachable!()
    };
    assert_eq!(apps, [APP]);
}

#[test]
fn a_part_can_ask_who_acts_and_whether_a_right_covers_a_channel() {
    let temp = Temp::new("may");
    let core = open(&temp);
    let wide = owner(&core);
    assert_eq!(wide.actor(), "Ann");
    assert!(wide.may(APP, "main", Action::State));
    assert!(wide.may(APP, "*", Action::State));
    assert!(wide.may(APP, "*", Action::Share));
    assert!(wide.may_app(APP, Action::State));
    assert!(!wide.may("in.other", "*", Action::State));
    let narrow = core
        .context("Ben", &[APP], &["main"], &[Action::State, Action::Share])
        .unwrap();
    assert_eq!(narrow.actor(), "Ben");
    assert!(narrow.may(APP, "main", Action::State));
    assert!(!narrow.may(APP, "beta", Action::State));
    assert!(!narrow.may(APP, "*", Action::State));
    assert!(narrow.may_app(APP, Action::State));
    assert!(!narrow.may_app(APP, Action::Stop));
    assert!(!narrow.may("in.other", "main", Action::State));
    assert!(!narrow.may(APP, "../bad", Action::State));
    let none = core.context("Cy", &[APP], &[], &[Action::State]).unwrap();
    assert!(!none.may_app(APP, Action::State));
    assert!(!none.may(APP, "*", Action::State));
    let bad = core.context("Dee", &[APP], &["*"], ACTIONS).unwrap();
    assert!(!bad.may("bad app", "*", Action::State));
}

#[test]
fn calls_inside_the_program_have_the_same_limits() {
    let temp = Temp::new("bad-input");
    let core = open(&temp);
    let context = owner(&core);
    register(&context);
    let part = Part::File(sha256(b"x"));
    assert!(context.put(APP, part, b"wrong").is_err());
    assert!(context.put("../app", part, b"x").is_err());
    assert!(context.parts(APP, Batch::Read, &[part; 65]).is_err());
    assert_eq!(
        context.parts(APP, Batch::Missing, &[part]).unwrap(),
        [Item::Missing]
    );
    context.put(APP, part, b"x").unwrap();
    context.put(APP, part, b"x").unwrap();
    assert_eq!(
        context.parts(APP, Batch::Missing, &[part]).unwrap(),
        [Item::Present]
    );
    assert_eq!(
        context.parts(APP, Batch::Read, &[part]).unwrap(),
        [Item::Bytes(vec![b'x'])]
    );
    assert!(
        context
            .release(
                APP,
                1,
                &vec![0; drip_release::MAX_SLIP + 1],
                Delivery::Default
            )
            .is_err()
    );
    assert!(
        context
            .change(APP, 1, "../app", Command::Create, "")
            .is_err()
    );
    assert!(
        context
            .change(APP, 1, "beta", Command::Create, "x\ny")
            .is_err()
    );
    let mut bad = rollout();
    bad.shares.now = 101;
    assert!(
        context
            .change(APP, 1, MAIN, Command::Defaults(bad), "")
            .is_err()
    );
    let mut bad = rollout();
    bad.hours = Some(Hours {
        days: 255,
        start: 0,
        end: 24,
        offset: 0,
    });
    assert!(
        context
            .change(APP, 1, MAIN, Command::Defaults(bad), "")
            .is_err()
    );
    assert_eq!(app(&context).0, 1);
}

#[test]
fn an_old_decision_cannot_land_even_after_a_different_channel_changed() {
    let temp = Temp::new("old-decision");
    let core = open(&temp);
    let context = owner(&core);
    register(&context);
    send(&context, 1, Delivery::Default);
    let second = upload(&context, 2);
    let mut wrong = second.signed.clone();
    wrong[5] ^= 1;
    assert!(matches!(
        context.release(APP, 2, &wrong, Delivery::Default),
        Err(Trouble::Signature)
    ));
    let other = open(&temp);
    owner(&other)
        .change(APP, 2, "beta", Command::Create, "")
        .unwrap();
    assert!(matches!(
        context.release(APP, 2, &second.signed, Delivery::Default),
        Err(Trouble::Changed(_))
    ));
    let receipt = context
        .release(APP, 3, &second.signed, Delivery::With(rollout()))
        .unwrap();
    assert_eq!(receipt.seen, 4);
    assert_eq!(
        context
            .release(APP, 4, &second.signed, Delivery::Default)
            .unwrap(),
        receipt
    );
    assert!(context.change(APP, 4, MAIN, Command::Advance, "").is_err());
    assert!(
        context
            .change(APP, 4, MAIN, Command::Revert(2), "")
            .is_err()
    );
    let stop = || context.change(APP, 4, MAIN, Command::Stop, "too many errors");
    assert!(!stop().unwrap().late);
    assert!(matches!(stop(), Err(Trouble::Changed(_))));
    let after = open(&temp);
    let entry = after
        .keeper
        .book(APP)
        .unwrap()
        .entries()
        .next_back()
        .unwrap();
    assert_eq!(
        (entry.by.as_str(), entry.reason.as_str()),
        ("Ann", "too many errors")
    );
    assert_eq!(app(&owner(&after)).1.channels[MAIN].at(), 1);
}

#[test]
fn pages_resume_between_effects_without_repeating_old_changes() {
    let temp = Temp::new("events");
    let core = open(&temp);
    let context = owner(&core);
    register(&context);
    send(&context, 1, Delivery::Default);
    let first = context.events(APP, None, 1).unwrap();
    assert!(first.items.is_empty());
    let second = upload(&context, 2);
    let second = developer("Ann").with_way(second, 0, 0);
    for (part, bytes) in &second.parts {
        context.put(APP, *part, bytes).unwrap()
    }
    context
        .release(APP, 2, &second.signed, Delivery::With(rollout()))
        .unwrap();
    context
        .change(APP, 3, "beta", Command::Create, "test")
        .unwrap();
    context
        .change(
            APP,
            4,
            MAIN,
            Command::Share(Rollout::decode("100 | for android 12..").unwrap()),
            "",
        )
        .unwrap();
    context.change(APP, 5, MAIN, Command::Stop, "slow").unwrap();
    context
        .change(APP, 6, MAIN, Command::Revert(2), "crashes")
        .unwrap();
    let read = |context: &Context<'_>, cursor: &str| context.events(APP, Some(cursor), 1).unwrap();
    let all = context.events(APP, Some(&first.next), 256).unwrap();
    assert_eq!(
        all.items.iter().map(|it| it.kind).collect::<Vec<_>>(),
        [
            Kind::Released,
            Kind::Moved,
            Kind::Created,
            Kind::Moved,
            Kind::Increased,
            Kind::Stopped,
            Kind::Reverted
        ]
    );
    assert_eq!(all.items[4].share, Some(100));
    assert!(all.items[4].filtered);
    assert_eq!(all.items[6].reason, "crashes");
    let again = open(&temp);
    let mut cursor = first.next.clone();
    for event in &all.items {
        let page = read(&owner(&again), &cursor);
        assert_eq!(page, read(&context, &cursor));
        assert_eq!(page.items, std::slice::from_ref(event));
        cursor = page.next;
    }
    assert!(read(&context, &cursor).items.is_empty());
    let narrow = core
        .context("Ben", &[APP], &["beta"], &[Action::Events])
        .unwrap();
    let page = narrow.events(APP, Some(&first.next), 20).unwrap();
    assert_eq!(page.items, all.items[2..4]);
    denied(
        core.context("Ben", &[APP], &["*"], &[Action::State])
            .unwrap()
            .events(APP, None, 5),
    );
    denied(context.events("in.other", None, 5));
    assert!(context.events(APP, None, 257).is_err());
    for bad in [
        "",
        "in.example/0/0/0",
        &first.next.replace(APP, "in.other"),
        &format!("{}1", first.next),
    ] {
        assert!(context.events(APP, Some(bad), 5).is_err())
    }
}

#[test]
fn changes_page_newest_first_and_only_show_the_callers_channels() {
    use crate::ChangeKind;
    let temp = Temp::new("changes");
    let core = open(&temp);
    let context = owner(&core);
    register(&context);
    send(&context, 1, Delivery::Default);
    let second = upload(&context, 2);
    let second = developer("Ann").with_way(second, 0, 0);
    for (part, bytes) in &second.parts {
        context.put(APP, *part, bytes).unwrap()
    }
    context
        .release(APP, 2, &second.signed, Delivery::With(rollout()))
        .unwrap();
    context
        .change(APP, 3, "beta", Command::Create, "make beta")
        .unwrap();
    context
        .change(
            APP,
            4,
            MAIN,
            Command::Share(Rollout::decode("100 | for android 12..").unwrap()),
            "narrow",
        )
        .unwrap();
    context.change(APP, 5, MAIN, Command::Stop, "slow").unwrap();
    context
        .change(APP, 6, MAIN, Command::Revert(2), "crashes")
        .unwrap();
    let first = context.changes(APP, None, 2).unwrap();
    assert_eq!(
        first
            .items
            .iter()
            .map(|it| (it.number, it.kind))
            .collect::<Vec<_>>(),
        [(7, ChangeKind::Reverted), (6, ChangeKind::Stopped)]
    );
    assert_eq!(first.items[0].channel.as_deref(), Some(MAIN));
    assert_eq!(first.items[0].release, Some(2));
    assert_eq!(first.items[0].by, "Ann");
    assert_eq!(first.items[0].reason, "crashes");
    assert_eq!(first.items[1].release, Some(2));
    assert_eq!(first.next, Some(6));
    let second = context.changes(APP, first.next, 2).unwrap();
    assert_eq!(
        second
            .items
            .iter()
            .map(|it| (it.number, it.kind))
            .collect::<Vec<_>>(),
        [(5, ChangeKind::Shared), (4, ChangeKind::Created)]
    );
    assert_eq!(second.items[0].release, Some(2));
    assert_eq!(second.items[1].channel.as_deref(), Some("beta"));
    assert_eq!(second.next, Some(4));
    let third = context.changes(APP, second.next, 2).unwrap();
    assert_eq!(
        third
            .items
            .iter()
            .map(|it| (it.number, it.kind))
            .collect::<Vec<_>>(),
        [(3, ChangeKind::Released), (2, ChangeKind::Released)]
    );
    assert_eq!(third.items[0].release, Some(2));
    assert_eq!(third.items[1].release, Some(1));
    assert_eq!(third.next, Some(2));
    let fourth = context.changes(APP, third.next, 10).unwrap();
    assert_eq!(
        fourth
            .items
            .iter()
            .map(|it| (it.number, it.kind))
            .collect::<Vec<_>>(),
        [(1, ChangeKind::Added)]
    );
    assert_eq!(fourth.items[0].channel, None);
    assert_eq!(fourth.next, None);
    // A caller of one channel sees no other channel and no whole-app releases.
    let narrow = core
        .context("Ben", &[APP], &["beta"], &[Action::Events])
        .unwrap();
    let page = narrow.changes(APP, None, 20).unwrap();
    assert_eq!(page.items.len(), 1);
    assert_eq!(page.items[0].number, 4);
    denied(
        core.context("Ben", &[APP], &["beta"], &[Action::State])
            .unwrap()
            .changes(APP, None, 5),
    );
    denied(context.changes("in.other", None, 5));
    assert!(context.changes(APP, None, 0).is_err());
    assert!(context.changes(APP, None, 257).is_err());
    for bad in [0, 9] {
        assert!(
            matches!(context.changes(APP, Some(bad), 5), Err(Trouble::Refused(_))),
            "{bad}"
        );
    }
    assert!(context.changes(APP, Some(1), 5).unwrap().items.is_empty());
}

#[test]
fn a_committed_change_can_be_read_after_the_writer_dies_before_publication() {
    let temp = Temp::new("late");
    let folder = Arc::new(Folder::new(&temp.0).unwrap());
    let core = Core::open(Box::new(Shared(folder.clone()))).unwrap();
    let context = owner(&core);
    register(&context);
    let cursor = context.events(APP, None, 8).unwrap().next;
    // No new directories are needed. Fail the first write after syncing log/2.
    folder.stops.at(7, false);
    let receipt = context.change(APP, 1, "beta", Command::Create, "").unwrap();
    assert!(folder.stops.end().0);
    assert!(receipt.late);
    let again = open(&temp);
    let events = owner(&again).events(APP, Some(&cursor), 8).unwrap();
    assert_eq!(events.items.len(), 1);
    assert_eq!(events.items[0].kind, Kind::Created);
    assert_eq!(events.items[0].seen, receipt.seen);
}

#[test]
fn a_missing_signed_return_is_refused_before_the_commit() {
    let temp = Temp::new("missing-way");
    let core = open(&temp);
    let context = owner(&core);
    register(&context);
    send(&context, 1, Delivery::Default);
    let second = developer("Ann").with_way(upload(&context, 2), 0, 0);
    for (part, bytes) in &second.parts {
        context.put(APP, *part, bytes).unwrap()
    }
    context
        .release(APP, 2, &second.signed, Delivery::Default)
        .unwrap();
    let name = app(&context).1.ways_back[&2][0].air.signed;
    core.keeper
        .store
        .remove(&Part::Paper(name).path(APP))
        .unwrap();
    assert!(
        context
            .change(APP, 3, MAIN, Command::Revert(2), "")
            .is_err()
    );
    assert_eq!(app(&context).0, 3);
}

#[test]
fn a_due_step_is_consumed_once_by_the_public_operation() {
    let temp = Temp::new("advance");
    let now = Arc::new(AtomicU64::new(NOW));
    let time = now.clone();
    let mut core = open(&temp);
    core.keeper.now = Box::new(move || time.load(Ordering::SeqCst));
    let context = owner(&core);
    register(&context);
    send(&context, 1, Delivery::Default);
    let mut plan = rollout();
    plan.at = Some(NOW + 60);
    send(&context, 2, Delivery::With(plan));
    let planner = core
        .context("planner", &[APP], &[MAIN], &[Action::Advance])
        .unwrap();
    let advance = |seen| planner.change(APP, seen, MAIN, Command::Advance, "");
    assert!(advance(3).is_err());
    now.store(NOW + 61, Ordering::SeqCst);
    core.repair(APP).unwrap();
    assert_eq!(app(&context).0, 3);
    assert_eq!(advance(3).unwrap().seen, 4);
    assert!(advance(4).is_err());
    now.store(NOW + 3661, Ordering::SeqCst);
    assert_eq!(advance(4).unwrap().seen, 5);
    assert!(matches!(advance(4), Err(Trouble::Changed(_))));
    assert_eq!(
        app(&context).1.channels[MAIN].going.as_ref().unwrap().share,
        50
    );
}

#[test]
fn two_processes_cannot_both_act_on_the_same_revision() {
    use std::process::{Command as Program, Stdio};
    if let Some(path) = std::env::var_os("DRIP_CORE_RACE_FOLDER") {
        let core = Core::open(Box::new(Folder::new(Path::new(&path)).unwrap())).unwrap();
        let name = std::env::var("DRIP_CORE_RACE_CHANNEL").unwrap();
        let result = owner(&core).change(APP, 1, &name, Command::Create, "");
        assert!(matches!(
            result,
            Ok(Receipt { seen: 2, .. }) | Err(Trouble::Changed(_))
        ));
        return;
    }
    let temp = Temp::new("two-processes");
    let core = open(&temp);
    register(&owner(&core));
    let children = ["one", "two"].map(|name| {
        Program::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "tests::access::two_processes_cannot_both_act_on_the_same_revision",
            ])
            .env("DRIP_CORE_RACE_FOLDER", &temp.0)
            .env("DRIP_CORE_RACE_CHANNEL", name)
            .stdout(Stdio::null())
            .spawn()
            .unwrap()
    });
    for mut child in children {
        assert!(child.wait().unwrap().success())
    }
    let (seen, state) = app(&owner(&core));
    assert_eq!(seen, 2);
    assert_ne!(
        state.channels.contains_key("one"),
        state.channels.contains_key("two")
    );
}

#[test]
fn an_old_snapshot_cannot_hide_a_gap_in_the_log() {
    let temp = Temp::new("missing-middle");
    let core = open(&temp);
    let context = owner(&core);
    register(&context);
    let snapshot = temp.0.join(format!("apps/{APP}/state"));
    let initial = std::fs::read(&snapshot).unwrap();
    context.change(APP, 1, "one", Command::Create, "").unwrap();
    context.change(APP, 2, "two", Command::Create, "").unwrap();
    std::fs::write(&snapshot, initial).unwrap();
    std::fs::remove_file(temp.0.join(format!("apps/{APP}/log/2"))).unwrap();
    assert!(matches!(
        Core::open(Box::new(Folder::new(&temp.0).unwrap())),
        Err(Trouble::Damaged(_))
    ));
}

#[test]
fn after_gives_the_same_channels_as_change_for_every_command() {
    let temp = Temp::new("after-every-command");
    let now = Arc::new(AtomicU64::new(NOW));
    let time = now.clone();
    let mut core = open(&temp);
    core.keeper.now = Box::new(move || time.load(Ordering::SeqCst));
    let context = owner(&core);
    register(&context);
    let mut seen = send(&context, 1, Delivery::Default).seen;
    let second = upload(&context, 2);
    let second = developer("Ann").with_way(second, 0, 0);
    for (part, bytes) in &second.parts {
        context.put(APP, *part, bytes).unwrap()
    }
    seen = context
        .release(APP, seen, &second.signed, Delivery::With(rollout()))
        .unwrap()
        .seen;
    let check = |seen: u64, channel: &str, make: &dyn Fn() -> Command| -> u64 {
        let before = app(&context);
        let predicted = context.after(APP, seen, channel, make()).unwrap();
        assert_eq!(app(&context), before, "after wrote the log");
        let receipt = context.change(APP, seen, channel, make(), "test").unwrap();
        let after = app(&context);
        assert_eq!(receipt.seen, seen + 1);
        assert_eq!(after.0, receipt.seen);
        assert_eq!(predicted.channels, after.1.channels);
        assert_eq!(predicted, after.1);
        after.0
    };
    seen = check(seen, "beta", &|| Command::Create);
    seen = check(
        seen,
        "beta",
        &|| Command::Give {
            release: 2,
            rollout: rollout(),
        },
    );
    let shared = Rollout::decode("20, 50 after 1h").unwrap();
    seen = check(seen, "beta", &|| Command::Share(shared.clone()));
    seen = check(
        seen,
        "beta",
        &|| Command::Defaults(Rollout::decode("10 | for android 12..").unwrap()),
    );
    let scheduled = Rollout::decode(&format!("10, 50 after 1h | at {}", NOW + 3600)).unwrap();
    seen = check(seen, "main", &|| Command::Share(scheduled.clone()));
    seen = check(seen, "main", &|| Command::Cancel);
    seen = check(seen, "preview/p", &|| Command::Preview(3600));
    now.store(NOW + 3601, Ordering::SeqCst);
    seen = check(seen, "preview/p", &|| Command::Expire);
    seen = check(seen, "beta", &|| Command::Advance);
    seen = check(seen, "main", &|| Command::Stop);
    seen = check(seen, "beta", &|| Command::Revert(2));
    assert_eq!(app(&context).0, seen);
}

fn both_refuse_alike(
    context: &Context<'_>,
    seen: u64,
    channel: &str,
    make: &dyn Fn() -> Command,
) {
    let before = match context.state(Query::App(APP)) {
        Ok(View::App { seen, .. }) => Some(seen),
        _ => None,
    };
    let after = context.after(APP, seen, channel, make());
    let change = context.change(APP, seen, channel, make(), "test");
    let (after, change) = match (after, change) {
        (Err(after), Err(change)) => (after, change),
        _ => panic!("expected both to refuse"),
    };
    assert_eq!(
        std::mem::discriminant(&after),
        std::mem::discriminant(&change)
    );
    assert_eq!(after.to_string(), change.to_string());
    if let Some(before) = before {
        assert_eq!(app(context).0, before);
    }
}

#[test]
fn after_refuses_with_the_same_words_as_change() {
    let temp = Temp::new("after-refuses");
    let core = open(&temp);
    let context = owner(&core);
    register(&context);
    let mut seen = send(&context, 1, Delivery::Default).seen;
    let second = upload(&context, 2);
    let second = developer("Ann").with_way(second, 0, 0);
    for (part, bytes) in &second.parts {
        context.put(APP, *part, bytes).unwrap()
    }
    seen = context
        .release(APP, seen, &second.signed, Delivery::With(rollout()))
        .unwrap()
        .seen;
    both_refuse_alike(&context, seen - 1, "main", &|| Command::Create);
    both_refuse_alike(&context, seen, "../bad", &|| Command::Create);
    both_refuse_alike(
        &context,
        seen,
        "main",
        &|| Command::Give {
            release: 99,
            rollout: rollout(),
        },
    );
    both_refuse_alike(
        &context,
        seen,
        "main",
        &|| Command::Give {
            release: 1,
            rollout: rollout(),
        },
    );
    both_refuse_alike(&context, seen, "main", &|| Command::Preview(3600));
    both_refuse_alike(&context, seen, "main", &|| Command::Preview(10));
    both_refuse_alike(
        &context,
        seen,
        "main",
        &|| Command::Defaults(Rollout::decode("10 | at 1800003600").unwrap()),
    );
    both_refuse_alike(&context, seen, "nope", &|| Command::Stop);
    both_refuse_alike(&context, seen, "main", &|| Command::Cancel);
    both_refuse_alike(&context, seen, "main", &|| Command::Revert(1));
    both_refuse_alike(&context, seen, "main", &|| Command::Advance);
    let limited = core
        .context(
            "Ben",
            &[APP],
            &[MAIN],
            &[Action::Share, Action::Defaults],
        )
        .unwrap();
    both_refuse_alike(
        &limited,
        seen,
        "main",
        &|| Command::Defaults(rollout()),
    );
    let other = core
        .context("Cy", &["in.other"], &["*"], ACTIONS)
        .unwrap();
    both_refuse_alike(&other, seen, "main", &|| Command::Create);
    seen = context
        .change(APP, seen, "beta", Command::Create, "test")
        .unwrap()
        .seen;
    both_refuse_alike(&context, seen, "beta", &|| Command::Share(rollout()));
    assert_eq!(app(&context).0, seen);
}

#[test]
fn the_rule_in_the_phone_file_matches_the_shared_examples() {
    use drip_engine::release::Facts;
    let temp = Temp::new("rule-table");
    let core = open(&temp);
    let context = owner(&core);
    register(&context);
    send(&context, 1, Delivery::Default);
    assert_eq!(context.actor(), "Ann");
    assert!(core.now() > 0);
    assert!(context.may(APP, MAIN, Action::State));
    assert!(context.may(APP, MAIN, Action::Events));
    let only_main = core
        .context("Ben", &[APP], &[MAIN], &[Action::State, Action::Stop])
        .unwrap();
    assert!(only_main.may(APP, MAIN, Action::State));
    assert!(only_main.may_app(APP, Action::Stop));
    assert!(!only_main.may(APP, "beta", Action::State));
    assert!(!only_main.may_app("in.other", Action::State));
    send(&context, 2, Delivery::Default);
    let mut seen = send(&context, 3, Delivery::With(rollout())).seen;
    let short = can(&developer("Ann").key).short_name();
    let path = format!("{APP}/main/{short}/0.next");
    let mut rule = Rule::all();
    let mut checked = 0;
    for raw in include_str!("../../../drip-engine/src/release/rule_cases.txt").lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some(rest) = line.strip_prefix("rule ") {
            let (input, canonical) = rest.split_once('|').unwrap();
            rule = Rule::parse(input.trim()).unwrap();
            assert_eq!(rule.to_string(), canonical.trim());
            if !rule.is_empty() {
                let plan = Rollout {
                    shares: Shares::all(),
                    rule: rule.clone(),
                    hours: None,
                    at: None,
                };
                seen = context
                    .change(APP, seen, MAIN, Command::Share(plan), "")
                    .unwrap()
                    .seen;
                let bytes = core
                    .keeper
                    .store
                    .read(&path, MAX_FILE as usize)
                    .unwrap()
                    .unwrap();
                let (share, received, signed) = decode_next(&bytes).unwrap();
                assert_eq!(share, 100);
                assert_eq!(received, rule);
                assert_eq!(List::decode(unsigned(signed).unwrap()).unwrap().number, 3);
                rule = received;
            }
        } else if let Some(bad) = line
            .strip_prefix("bad ")
            .or_else(|| line.strip_prefix("unknown "))
        {
            assert!(Rule::parse(bad).is_err());
            checked += 1;
        } else {
            let (want, rest) = line.split_once(' ').unwrap();
            let fields: Vec<_> = rest.split(';').collect();
            let facts = Facts {
                android: fields[0].parse().unwrap(),
                language: fields[1].into(),
                cpu: fields[2].into(),
                maker: fields[3].into(),
                model: fields[4].into(),
            };
            assert_eq!(rule.fits(&facts), want == "yes", "{line}");
            checked += 1;
        }
    }
    assert!(checked >= 50);
}
