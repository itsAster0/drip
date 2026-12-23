//! What it costs to put an answer with 1,000 records into the old one.

mod phone;

use phone::{App, BEGIN};
use std::time::Instant;

const TEXT: &str = include_str!("merging.drip");

/// The same app, with somebody who hears of each change.
fn listening() -> String {
    format!("{TEXT}\non courses.changed {{ changes => heard += changes.len }}\n")
}

fn fetch(app: &mut App, what: &str) -> f64 {
    app.call(&format!("fill_{what}"));
    app.call("refresh");
    let start = Instant::now();
    app.answers("courses", "");
    start.elapsed().as_secs_f64() * 1e6
}

#[test]
fn a_thousand_records_are_merged() {
    let mut app = App::new(&listening(), None, BEGIN);
    let mut heard = 0;
    // The first answer is no change, and neither is another order. All new ones are 1,000 added and 1,000 removed.
    for (what, changes) in [
        ("same", 0),
        ("same", 0),
        ("few", 10),
        ("back", 10),
        ("same", 0),
        ("all", 1000),
        ("new", 2000),
    ] {
        fetch(&mut app, what);
        heard += changes;
        assert_eq!(app.see("len"), format!("1000 {heard}"), "{what}");
    }
}

/// `cargo test --release -p drip-compiler --test merging -- --ignored --nocapture`
#[test]
#[ignore = "it only measures"]
fn measure() {
    for (text, name) in [
        (TEXT.to_string(), "alone"),
        (listening(), "with `on changed`"),
    ] {
        println!("{name}");
        for what in ["same", "few", "all", "back", "new"] {
            let mut app = App::new(&text, None, BEGIN);
            fetch(&mut app, "same");
            let mut times: Vec<f64> = (0..60)
                .map(|_| {
                    let time = fetch(&mut app, what);
                    fetch(&mut app, "same");
                    time
                })
                .collect();
            times.sort_by(f64::total_cmp);
            println!(
                "  {what:5} {:7.0} us, at most {:7.0} us",
                times[30], times[59]
            );
        }
    }
}
