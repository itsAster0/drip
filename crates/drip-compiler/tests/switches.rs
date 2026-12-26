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
            .map(|e| e.show_in(&[("main", text), ("switches", plugin)]))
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
