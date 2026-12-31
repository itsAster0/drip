use super::*;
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
