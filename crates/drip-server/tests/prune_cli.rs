//! CLI integration test for `drip-server prune`.

use std::collections::BTreeMap;
use std::fs::OpenOptions;
use std::path::Path;
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::{Duration, UNIX_EPOCH};

use drip_code::{Module, encode};
use drip_engine::release::{Feature, File, Key, Kind, List, Look, Type, join, sha256};
use drip_release::{Listed, Slip, Went};
use drip_server::{Folder, Keeper, Part, Settings, clock};

const APP: &str = "in.example";

fn build_store(home: &Path, old_time: u64) {
    drip_server::new(home).unwrap();
    let settings = Settings::read(home).unwrap();
    let keeper = Keeper {
        store: Box::new(Folder::new(&settings.store).unwrap()),
        now: Box::new(move || old_time),
        seen: Mutex::default(),
        verify: Arc::new(|key, _, sig| sig.first() == key.first()),
        tell: Box::new(|_| {}),
    };
    let key = Key {
        turn: 0,
        public: vec![1, 0, 0],
    };
    let second = vec![2, 0, 0];
    keeper.add_app(APP, key.clone(), second, "owner").unwrap();

    let mut base = List {
        app: APP.into(),
        number: 1,
        key: key.clone(),
        features: BTreeMap::from([(
            Feature {
                kind: Kind::Effect,
                name: "Http.get".into(),
            },
            Look {
                inputs: vec![],
                result: Type::Text,
            },
        )]),
        ..List::default()
    };
    base.made_for = base.short_name();

    for number in 1..=3u64 {
        let bytes = encode(&Module {
            ints: vec![number as i64],
            ..Module::default()
        });
        let file = File {
            name: sha256(&bytes),
            size: bytes.len() as u32,
        };
        let list = List {
            number,
            made_at: old_time,
            files: vec![file],
            ..base.clone()
        };
        let list_bytes = list.encode().unwrap();
        let list_name = sha256(&list_bytes);
        keeper.put(APP, Part::File(file.name), &bytes).unwrap();
        let after = keeper
            .book(APP)
            .unwrap()
            .state
            .slips
            .last_key_value()
            .map(|it| it.1.0);
        let mut slip = Slip {
            app: APP.into(),
            number,
            version: format!("1.{}", number - 1),
            at: old_time,
            by: "Ann".into(),
            after,
            ..Slip::default()
        };
        if number == 1 {
            let native = b"engine\n".to_vec();
            let native_name = sha256(&native);
            keeper
                .put(APP, Part::Paper(list_name), &list_bytes)
                .unwrap();
            keeper.put(APP, Part::Paper(native_name), &native).unwrap();
            slip.build = Some((1, list_name, native_name));
            slip.lists.push(Listed {
                list: list_name,
                went: Went::Inside,
            });
        } else {
            let signed = join(&[1, 7, 7], &list_bytes);
            let signed_name = sha256(&signed);
            keeper.put(APP, Part::Paper(signed_name), &signed).unwrap();
            slip.lists.push(Listed {
                list: list_name,
                went: Went::Air(signed_name),
            });
        }
        let signed_slip = join(&[1, 7, 7], slip.encode().as_bytes());
        keeper.take(APP, &signed_slip).unwrap();
    }

    let time = UNIX_EPOCH + Duration::from_secs(old_time);
    for entry in std::fs::read_dir(settings.store.join("files")).unwrap() {
        let path = entry.unwrap().path();
        OpenOptions::new()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(time)
            .unwrap();
    }
}

#[test]
fn prune_cli_try_prompts_and_yes() {
    let dir = std::env::temp_dir().join(format!("drip-server-prune-cli-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let home = dir.join("home");
    let old_time = clock() - 60 * 86_400;
    build_store(&home, old_time);

    let bin = env!("CARGO_BIN_EXE_drip-server");
    let run = |args: &[&str]| Command::new(bin).args(args).output().unwrap();
    let home_str = home.to_str().unwrap();
    let files_dir = home.join("store/files");

    assert!(!run(&["prune", home_str, "--keep", "0"]).status.success());
    assert!(
        !run(&["prune", home_str, "--older-than", "1h"])
            .status
            .success()
    );

    let out = run(&[
        "prune",
        home_str,
        "--keep",
        "1",
        "--older-than",
        "1d",
        "--try",
    ]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(text.contains("Would remove 1 file, freeing "), "{text}");
    assert!(text.contains("nothing was removed"), "{text}");
    // Three releases, each with plain + `.gz`.
    assert_eq!(std::fs::read_dir(&files_dir).unwrap().count(), 6);

    let out = run(&["prune", home_str, "--keep", "1", "--older-than", "1d"]);
    assert!(!out.status.success());
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("add `--yes`"), "{err}");
    assert_eq!(std::fs::read_dir(&files_dir).unwrap().count(), 6);

    let out = run(&[
        "prune",
        home_str,
        "--keep",
        "1",
        "--older-than",
        "1d",
        "--yes",
    ]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(text.contains("Removed 1 file, freed "), "{text}");
    // Both plain and `.gz` of the pruned module were removed.
    assert_eq!(std::fs::read_dir(&files_dir).unwrap().count(), 4);

    let out = run(&["prune", home_str, "--keep", "1", "--older-than", "1d"]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(text.contains("Nothing to remove"), "{text}");

    // `drip-server check` accepts valid `.gz`, plain alone, and `.gz` alone, and flags damaged `.gz`.
    let out = run(&["check", home_str]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let gz_file = std::fs::read_dir(&files_dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .find(|p| p.extension().is_some_and(|e| e == "gz"))
        .unwrap();
    let plain_file = gz_file.with_extension("");
    let saved_plain = std::fs::read(&plain_file).unwrap();
    // `.gz` alone is valid.
    std::fs::remove_file(&plain_file).unwrap();
    assert!(run(&["check", home_str]).status.success());
    std::fs::write(&plain_file, &saved_plain).unwrap();
    // Plain alone is valid.
    let saved_gz = std::fs::read(&gz_file).unwrap();
    std::fs::remove_file(&gz_file).unwrap();
    assert!(run(&["check", home_str]).status.success());
    // Damaged `.gz` is reported by `drip-server check`.
    std::fs::write(&gz_file, b"corrupt gz").unwrap();
    let out = run(&["check", home_str]);
    assert!(!out.status.success());
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("is damaged"),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    std::fs::write(&gz_file, &saved_gz).unwrap();
    assert!(run(&["check", home_str]).status.success());

    let _ = std::fs::remove_dir_all(&dir);
}
