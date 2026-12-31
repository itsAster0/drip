//! Compile real edits. Only the bytes of the modules go into a patch.

use drip_engine::release::{File, patch, sha256};
use drip_server::pack::gzip;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Instant;

struct Weather(PathBuf);

impl Weather {
    fn new(name: &str) -> Self {
        let folder =
            std::env::temp_dir().join(format!("drip-weather-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).unwrap();
        let sample = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../samples/weather");
        for entry in fs::read_dir(&sample).unwrap() {
            let file = entry.unwrap().path();
            if file
                .extension()
                .is_some_and(|it| it == "drip" || it == "xml")
            {
                fs::copy(&file, folder.join(file.file_name().unwrap())).unwrap();
            }
        }
        assert!(
            Command::new("cp")
                .arg("-R")
                .arg(sample.join("plugins"))
                .arg(&folder)
                .status()
                .unwrap()
                .success()
        );
        Self(folder)
    }

    fn drip(&self, words: &[&str]) {
        let result = Command::new(env!("CARGO_BIN_EXE_drip"))
            .current_dir(&self.0)
            .args(words)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&[result.stdout, result.stderr].concat())
        );
    }

    fn build(&self, text: &str) -> Vec<u8> {
        fs::write(self.0.join("main.drip"), text).unwrap();
        self.drip(&["build", "main.drip", "module", "--target", "android-arm64"]);
        fs::read(self.0.join("module")).unwrap()
    }
}

impl Drop for Weather {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

const SOURCE: &str = include_str!("../../../samples/weather/main.drip");

#[test]
fn a_patch_in_the_plain_folder_rebuilds_the_signed_weather_module() {
    let app = Weather::new("release");
    app.drip(&["keys", "main.drip", "--no-passphrase"]);
    app.drip(&["native", "main.drip", "native", "AndroidManifest.xml"]);
    let release = [
        "release",
        "main.drip",
        "native/AndroidManifest.xml",
        "--yes",
    ];
    app.drip(&release);
    let base = fs::read_dir(app.0.join("release/app/files"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    let base = fs::read(base).unwrap();
    let from = sha256(&base);
    fs::write(
        app.0.join("main.drip"),
        SOURCE.replace("Golden hour", "Sunset"),
    )
    .unwrap();
    app.drip(&release);
    let folder = app.0.join("release/server");
    let list = fs::read_dir(app.0.join("release/sent"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .find(|path| {
            path.file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with("2-")
                && path.extension().unwrap() == "list"
        })
        .unwrap();
    let list = drip_engine::release::List::decode(&fs::read(list).unwrap()).unwrap();
    let file = list.files[0];
    let target = fs::read(folder.join(format!("files/{}", file.name))).unwrap();
    let path = patch::path(from, file.name);
    let bytes = fs::read(folder.join(&path)).unwrap();
    assert_eq!(patch::make(&base, &target), bytes);
    assert_eq!(
        fs::read(folder.join(format!("{path}.gz"))).unwrap(),
        gzip(&bytes).unwrap()
    );
    let made = patch::apply(from, &base, &bytes, file).unwrap();
    assert_eq!(made, target);
    drip_code::check(drip_code::decode(&made).unwrap()).unwrap();
}

#[test]
#[ignore = "measures twelve compiled changes to weather"]
fn measure_patches() {
    let app = Weather::new("measure");
    let base = app.build(SOURCE);
    let from = sha256(&base);
    println!("base {} packed {}", base.len(), gzip(&base).unwrap().len());
    let edits = [
        ("word", "Golden hour", "Sunset"),
        ("colour", "#7DB2EC", "#8AC2EE"),
        (
            "longer",
            "Looking at the sky",
            "Looking at the sky above the town",
        ),
        (
            "helper",
            "fn words(",
            "fn too_hot(value: num) -> bool { value > 33 }\nfn words(",
        ),
        (
            "field",
            "notice: text = \"\"",
            "notice: text = \"\", hint: text = \"\"",
        ),
        (
            "state",
            "fn play() {",
            "state cloudy = false\nfn play() {\n  cloudy = !cloudy",
        ),
        (
            "remove",
            "if warm < 5 { return \"Cold. Wear a warm coat.\" }",
            "",
        ),
        (
            "text",
            "text(words(at)",
            "text(\"Today\")\n    text(words(at)",
        ),
        ("number", "560.0", "565.0"),
        (
            "branch",
            "if air.storm",
            "if warm > 42 { return \"Too hot.\" }\n  if air.storm",
        ),
        (
            "views",
            "view Header() {",
            "view Morning() { text(\"Morning\") }\nview Evening() { text(\"Evening\") }\nview Header() {",
        ),
    ];
    let mut all = SOURCE.to_string();
    let mut changes = vec![];
    for (name, before, after) in edits {
        assert!(SOURCE.contains(before));
        let edit = |text: &str| {
            let changed = text.replacen(before, after, 1);
            if name == "views" {
                changed.replace(
                    "    let notice =",
                    "    Morning()\n    Evening()\n    let notice =",
                )
            } else if name == "helper" {
                changed.replace("if warm >= 32", "if too_hot(warm)")
            } else if name == "field" {
                changed.replace(
                    "let notice = news.notice()",
                    "let notice = \"{news.notice()}{news.hint()}\"",
                )
            } else {
                changed
            }
        };
        changes.push((name, edit(SOURCE)));
        all = edit(&all);
    }
    changes.push(("all", all));
    for (name, text) in changes {
        let target = app.build(&text);
        assert_ne!(from, sha256(&target), "{name} must change the module");
        let file = File {
            name: sha256(&target),
            size: target.len() as u32,
        };
        let mut make = vec![];
        let mut apply = vec![];
        for _ in 0..21 {
            let began = Instant::now();
            let bytes = patch::make(&base, &target);
            make.push(began.elapsed());
            let began = Instant::now();
            let made = patch::apply(from, &base, &bytes, file).unwrap();
            apply.push(began.elapsed());
            assert_eq!(made, target);
        }
        make.sort();
        apply.sort();
        let bytes = gzip(&patch::make(&base, &target)).unwrap().len();
        let full = gzip(&target).unwrap().len();
        println!(
            "{name} {bytes} of {full} ({:.2}%) make {:?} apply {:?}",
            100.0 * bytes as f64 / full as f64,
            make[10],
            apply[10]
        );
    }
}
