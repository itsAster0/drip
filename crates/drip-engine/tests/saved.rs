//! What a change of a saved value writes. `src/live/tests.rs` has the values themselves.

#[path = "../examples/saved/items.rs"]
mod items;

use drip_code::border::{APP, Interpreter, Value};
use drip_engine::live::{Live, Out, Outside};
use drip_engine::saved::{Folders, Saved, ToyVault};
use drip_vm::{Limits, Vm};
use std::fs;

struct Phone;

impl Outside for Phone {
    fn say(&mut self, _: Out) {}
}

#[test]
fn a_tap_writes_one_record_of_a_thousand() {
    let folder = std::env::temp_dir().join(format!("drip-one-record-{}", std::process::id()));
    fs::create_dir_all(&folder).unwrap();
    let limits = Limits {
        steps: 1_000_000,
        depth: 200,
        copies: 1_000_000,
        bytes: 64 << 20,
        event: 1 << 20,
    };
    let saved = Saved::open(&Folders::one(&folder), ToyVault::default()).unwrap();
    let mut live = Live::new(Vm::empty(limits), items::module(), Some(saved), &mut Phone);
    let mut writes = |name: &str, n: i64| {
        let size = || fs::metadata(folder.join("saved")).map_or(0, |file| file.len());
        let before = size();
        let start = live.vm.name(name);
        live.event(&mut Phone, APP, start, vec![Value::Int(n)]);
        live.saved().unwrap().flush().unwrap();
        size() - before
    };
    assert!(writes("fill", 1_000) > 30_000);
    let tap = writes("tap", 500);
    assert!((1..200).contains(&tap), "{tap} bytes");
    drop(live);
    fs::remove_dir_all(folder).unwrap();
}
