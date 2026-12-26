use drip_compiler::{Source, check_and_make, typed::App};
#[allow(dead_code)]
#[path = "../../drip/src/live.rs"]
mod live;
#[path = "../../drip/src/maker.rs"]
mod maker;

fn check(text: &str) -> Result<App, String> {
    let plugin = include_str!("../../../plugins/switches.drip");
    let sources = [
        Source {
            name: "background",
            text: include_str!("../../../samples/phone/plugins/background.drip"),
            plugin: true,
        },
        Source {
            name: "main",
            text,
            plugin: false,
        },
        Source {
            name: "switches",
            text: plugin,
            plugin: true,
        },
    ];
    let result = check_and_make(&sources, &maker::run);
    result.app.ok_or_else(|| {
        result
            .errors
            .iter()
            .map(|e| e.show_in(&sources.iter().map(|s| (s.name, s.text)).collect::<Vec<_>>()))
            .collect()
    })
}

#[test]
fn getters_and_defaults() {
    let app = check(r#"
use switches.of(Flags) as flags
use switches.live(Alerts) as alerts
enum SortBy { Recent, Nearest }
type Flags { new_list: bool = false, rows: int = 12, scale: num = 1.0, heading: text = "Stops", order: SortBy = .Recent }
type Alerts { pause_orders: bool = false }
fn main() -> bool {
  flags.rows() == 12 && flags.scale() == 1.0 && flags.heading() == "Stops" &&
    flags.order() == .Recent && !flags.new_list() && !alerts.pause_orders()
}"#).unwrap_or_else(|e| panic!("{e}"));
    let main = app.decls.iter().position(|d| d.name == "main").unwrap();
    let built = drip_compiler::build_to_run(&app, &[main]).unwrap();
    assert_eq!(
        maker::run(&built, &built.runs[0].start).unwrap_or_else(|e| panic!("{}", e.why)),
        vec![drip_code::border::Value::Bool(true)]
    );
    assert_eq!(app.exports.len(), 6);
    assert_eq!(app.exports[0].name, "heading");
    assert_eq!(app.exports[3].maker, "live");
    use drip_code::exports::{Constant, decode, encode};
    let bytes = encode(&app.exports).unwrap();
    assert_eq!(decode(&bytes).unwrap(), app.exports);
    assert_eq!(
        app.exports[2].value,
        Constant::Choice {
            ty: "main.SortBy".into(),
            case: "Recent".into(),
            cases: vec!["Nearest".into(), "Recent".into()]
        }
    );
    let mut invalid = app.exports.clone();
    let Constant::Choice { ty, .. } = &mut invalid[2].value else {
        unreachable!()
    };
    *ty = "main.9Sort".into();
    assert!(encode(&invalid).is_err());
    for end in 1..bytes.len() {
        assert!(decode(&bytes[..end]).is_err());
    }
    for at in 4..bytes.len() {
        let mut wrong = bytes.clone();
        wrong[at] ^= 255;
        if let Ok(all) = decode(&wrong) {
            assert_eq!(encode(&all).unwrap(), wrong);
        }
    }
}

#[test]
fn mistakes_stop_the_build() {
    for field in [
        "x: int",
        "x: [int] = []",
        "x: private text = \"secret\"",
        "x: Bad = .No",
        "key x: int = 1",
        "x: num = 0.0 / 0.0",
    ] {
        let code = format!(
            "use switches.of(F) as f\nenum Bad {{ No, Yes(why: text) }}\ntype F {{ {field} }}\nfn main() {{ }}"
        );
        assert!(check(&code).is_err(), "{field}");
    }
    for code in [
        "fn main() -> bool { f.xx() }",
        "fn main() -> text { f.x() }",
        "use switches.live(F) as now\nfn main() {}",
    ] {
        assert!(
            check(&format!(
                "use switches.of(F) as f\ntype F {{ x: bool = true }}\n{code}"
            ))
            .is_err(),
            "{code}"
        );
    }
}

#[test]
fn exports_are_opt_in_and_bounded() {
    assert!(
        check("pub let release_own = 42\nfn main() {}")
            .unwrap()
            .exports
            .is_empty()
    );
    let code = |n| {
        let fields = (0..n)
            .map(|i| format!("item_{i}: int = {i}"))
            .collect::<Vec<_>>()
            .join(", ");
        format!("use switches.of(F) as f\ntype F {{ {fields} }}\nfn main() -> int {{ f.item_0() }}")
    };
    assert_eq!(check(&code(128)).unwrap().exports.len(), 128);
    assert!(check(&code(129)).is_err());
    for size in [1024, 1025] {
        let code = format!(
            "use switches.of(F) as f\ntype F {{ x: text = \"{}\" }}\nfn main() -> text {{ f.x() }}",
            "a".repeat(size)
        );
        assert_eq!(check(&code).is_ok(), size == 1024);
    }
}

#[test]
fn another_plugin_can_publish_without_a_switch() {
    let sources = [
        Source {
            name: "main",
            text: "use other.make(F) as f\ntype F { x: int = 1 }\nfn main() -> int { f.release_count }",
            plugin: false,
        },
        Source {
            name: "other",
            text: r#"pub fn make(s: Shape) -> text { "pub let release_count = 6 * 7" }"#,
            plugin: true,
        },
    ];
    let result = check_and_make(&sources, &maker::run);
    let app = result.app.unwrap_or_else(|| panic!("{:?}", result.errors));
    assert_eq!(app.exports.len(), 1);
    let item = &app.exports[0];
    assert_eq!(item.plugin, "other");
    assert_eq!(item.maker, "make");
    assert_eq!(item.value, drip_code::exports::Constant::Int(42));
}

#[test]
fn changes_are_events_and_a_new_start_uses_the_last_good_values() {
    let app = check(r#"
use switches
use switches.of(Flags) as flags
use switches.live(Alerts) as alerts
use background
enum SortBy { Recent, Nearest }
type Flags { rows: int = 12, fresh: bool = false, replaced: text = "new" }
type Alerts { stop: bool = false, order: SortBy = .Recent }
worker fn copied(x: int) -> int { x }
state before = false
state after = false
state in_job = 0
job Read() { in_job = flags.rows() }
test "one start" {
  earlier { happen(Switches.changed, ["rows": .Whole(9), "old": .Flag(true), "replaced": .Whole(3)]) }
  check(flags.rows() == 9)
  check(!flags.fresh() && flags.replaced() == "new")
  check(!event {
    before = alerts.stop()
    check(before == alerts.stop())
    wait(1s)
    after = alerts.stop()
  })
  happen(Switches.changed, ["rows": .Whole(42), "stop": .Flag(true), "order": .Choice("main.SortBy", "Nearest")])
  Clock.move(1s)
  check(!before && after)
  check(alerts.order() == .Nearest)
  check(copied(flags.rows()) == 9)
  Read.run() else fail
  check(in_job == 9)
  happen(Switches.changed, ["stop": .Whole(1), "order": .Choice("main.SortBy", "Gone")])
  check(!alerts.stop() && alerts.order() == .Recent)
  happen(Switches.changed, ["order": .Choice("other.SortBy", "Nearest")])
  check(alerts.order() == .Recent)
  happen(Switches.changed, [:])
  check(flags.rows() == 9 && !alerts.stop())
}
"#).unwrap_or_else(|e| panic!("{e}"));
    let test = app
        .decls
        .iter()
        .position(|d| matches!(d.kind, drip_compiler::typed::DeclKind::Test(_)))
        .unwrap();
    let mut built = drip_compiler::build_to_run(&app, &[test]).unwrap();
    let result = live::run_test(
        &built.module,
        &built.runs[0].earlier,
        &built.runs[0].start,
        drip_vm::Limits {
            steps: 10_000_000,
            depth: 1000,
            copies: 10_000_000,
            bytes: 64 << 20,
            event: 1 << 20,
        },
        &mut live::MadeUp { left: 100_000 },
        &mut drip_engine::window::Seen::default(),
        live::Eyes::default(),
    );
    match result {
        live::Outcome::Gave(values) => assert!(built.failed(test, &values).is_none(), "{values:?}"),
        live::Outcome::Bug(bug) => panic!("{bug}"),
        _ => panic!("test did not finish"),
    }
}
