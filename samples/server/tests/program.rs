//! The real program: its commands, a kill in the middle, prune, and what it prints.
use std::collections::BTreeSet;
use std::fs::OpenOptions;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, UNIX_EPOCH};

use drip_code::{Module, encode};
use drip_engine::release::{File, Key, List, sha256};
use drip_release::{Keys, Listed, Slip, Went};
use drip_server_core::{Action, Context, Core, Delivery, Folder, Part, Receipt, inspect};

const APP: &str = "in.example";

struct Home(PathBuf);
impl Drop for Home {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn temp(name: &str) -> Home {
    let dir = std::env::temp_dir().join(format!("sample-program-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    Home(dir)
}

fn program() -> Command {
    Command::new(env!("CARGO_BIN_EXE_drip-server"))
}

fn start(home: &Path, stderr_pipe: bool) -> (Child, String, Option<Arc<Mutex<String>>>) {
    let mut command = program();
    command.arg("run").arg(home).stdout(Stdio::piped());
    if stderr_pipe {
        command.stderr(Stdio::piped());
    } else {
        command.stderr(Stdio::null());
    }
    let mut child = command.spawn().unwrap();
    let mut out = BufReader::new(child.stdout.take().unwrap());
    let mut line = String::new();
    out.read_line(&mut line).unwrap();
    thread::spawn(move || {
        let _ = std::io::copy(&mut out, &mut std::io::sink());
    });
    let errors = if stderr_pipe {
        let errors = Arc::new(Mutex::new(String::new()));
        let save = errors.clone();
        let mut err = BufReader::new(child.stderr.take().unwrap());
        thread::spawn(move || {
            let mut line = String::new();
            while err.read_line(&mut line).unwrap_or(0) > 0 {
                save.lock().unwrap().push_str(&line);
                line.clear();
            }
        });
        Some(errors)
    } else {
        None
    };
    let address = line
        .trim()
        .strip_prefix("Runs on http://")
        .expect("the server says where it runs")
        .to_string();
    (child, address, errors)
}

fn ask(
    address: &str,
    method_path: &str,
    login: &str,
    kind: Option<&str>,
    body: &str,
) -> Option<(u16, String)> {
    let mut stream = TcpStream::connect(address).ok()?;
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .ok()?;
    let mut head = format!("{method_path} HTTP/1.1\r\nHost: x\r\n");
    if !login.is_empty() {
        head.push_str(&format!("Authorization: Bearer {login}\r\n"));
    }
    if let Some(kind) = kind {
        head.push_str(&format!("Content-Type: {kind}\r\n"));
    }
    if kind.is_some() {
        head.push_str(&format!("Content-Length: {}\r\n", body.len()));
    }
    head.push_str("Connection: close\r\n\r\n");
    head.push_str(body);
    stream.write_all(head.as_bytes()).ok()?;
    let mut all = String::new();
    stream.read_to_string(&mut all).ok()?;
    let (head, body) = all.split_once("\r\n\r\n")?;
    let status = head.split_whitespace().nth(1)?.parse().ok()?;
    Some((status, body.into()))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|it| format!("{it:02x}")).collect()
}

fn module(number: u64) -> Vec<u8> {
    encode(&Module {
        ints: vec![number as i64; 1000],
        ..Module::default()
    })
}

fn owner(core: &Core) -> Context<'_> {
    const ACTIONS: [Action; 16] = [
        Action::State,
        Action::Events,
        Action::Parts,
        Action::Put,
        Action::Register,
        Action::Release,
        Action::Override,
        Action::Create,
        Action::Give,
        Action::Share,
        Action::Defaults,
        Action::Cancel,
        Action::Stop,
        Action::Revert,
        Action::Preview,
        Action::Advance,
    ];
    core.context("owner", &["*"], &["*"], &ACTIONS).unwrap()
}

fn make_list(
    app: &str,
    key: &Key,
    number: u64,
    bytes: &[u8],
    preview: Option<&str>,
    at: u64,
) -> List {
    let file = File {
        name: sha256(bytes),
        size: bytes.len() as u32,
    };
    let mut list = List {
        app: app.into(),
        number,
        made_at: at,
        key: key.clone(),
        files: vec![file],
        preview: preview.map(String::from),
        ..Default::default()
    };
    list.made_for = list.short_name();
    list
}

fn publish_build(
    core: &Core,
    keys: &Keys,
    app: &str,
    key: &Key,
    seen: u64,
    at: u64,
) -> (u64, drip_engine::release::Name) {
    let file_bytes = module(1);
    let list = make_list(app, key, 1, &file_bytes, None, at);
    let list_bytes = list.encode().unwrap();
    let list_name = sha256(&list_bytes);
    let engine = b"engine\n".to_vec();
    let engine_name = sha256(&engine);
    let slip = Slip {
        app: app.into(),
        number: 1,
        version: "1.0".into(),
        at,
        by: "Ann".into(),
        lists: vec![Listed {
            list: list_name,
            went: Went::Inside,
        }],
        build: Some((1, list_name, engine_name)),
        ..Slip::default()
    };
    let signed = keys.signed(None, slip.encode().as_bytes()).unwrap();
    let caller = owner(core);
    caller
        .put(app, Part::File(sha256(&file_bytes)), &file_bytes)
        .unwrap();
    caller
        .put(app, Part::Paper(list_name), &list_bytes)
        .unwrap();
    caller.put(app, Part::Paper(engine_name), &engine).unwrap();
    let done: Receipt = caller
        .release(app, seen, &signed, Delivery::Default)
        .unwrap();
    (done.seen, sha256(&signed))
}

#[allow(clippy::too_many_arguments)]
fn publish_air(
    core: &Core,
    keys: &Keys,
    app: &str,
    key: &Key,
    seen: u64,
    number: u64,
    after: drip_engine::release::Name,
    at: u64,
) -> (u64, drip_engine::release::Name) {
    let file_bytes = module(number);
    let list = make_list(app, key, number, &file_bytes, None, at);
    let list_bytes = list.encode().unwrap();
    let list_name = sha256(&list_bytes);
    let signed_list = keys.signed(None, &list_bytes).unwrap();
    let signed_name = sha256(&signed_list);
    let slip = Slip {
        app: app.into(),
        number,
        version: format!("1.{}", number - 1),
        at,
        by: "Ann".into(),
        after: Some(after),
        lists: vec![Listed {
            list: list_name,
            went: Went::Air(signed_name),
        }],
        ..Slip::default()
    };
    let signed = keys.signed(None, slip.encode().as_bytes()).unwrap();
    let caller = owner(core);
    caller
        .put(app, Part::File(sha256(&file_bytes)), &file_bytes)
        .unwrap();
    caller
        .put(app, Part::Paper(signed_name), &signed_list)
        .unwrap();
    let done: Receipt = caller
        .release(app, seen, &signed, Delivery::Default)
        .unwrap();
    (done.seen, sha256(&signed))
}

fn build_store(home: &Path, old_time: u64) -> Keys {
    assert!(
        program()
            .args(["new"])
            .arg(home)
            .status()
            .unwrap()
            .success()
    );
    let keys = Keys::new(home);
    keys.make_unprotected().unwrap();
    let key = Key {
        turn: 0,
        public: keys.first_public().unwrap(),
    };
    let second = keys.second_public().unwrap();
    let core = Core::open_with_clock(
        Box::new(Folder::new(&home.join("store")).unwrap()),
        move || old_time,
    )
    .unwrap();
    let seen = owner(&core)
        .register(APP, key.clone(), second)
        .unwrap()
        .seen;
    let (seen, first) = publish_build(&core, &keys, APP, &key, seen, old_time);
    let (seen, second) = publish_air(&core, &keys, APP, &key, seen, 2, first, old_time);
    publish_air(&core, &keys, APP, &key, seen, 3, second, old_time);
    let time = UNIX_EPOCH + Duration::from_secs(old_time);
    for entry in std::fs::read_dir(home.join("store/files")).unwrap() {
        let path = entry.unwrap().path();
        OpenOptions::new()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(time)
            .unwrap();
    }
    keys
}

#[test]
fn prune_cli_try_prompts_and_yes_and_check_names_damage() {
    let temp = temp("prune-cli");
    let home = temp.0.join("home");
    let old_time = std::time::SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs()
        - 60 * 86_400;
    build_store(&home, old_time);
    let bin = env!("CARGO_BIN_EXE_drip-server");
    let run = |args: &[&str]| Command::new(bin).args(args).output().unwrap();
    let at = home.to_str().unwrap();
    let files_dir = home.join("store/files");
    let before = std::fs::read_dir(&files_dir).unwrap().count();
    assert!(before >= 3, "the modules are there");

    assert!(!run(&["prune", at, "--keep", "0"]).status.success());
    assert!(!run(&["prune", at, "--older-than", "1h"]).status.success());

    let out = run(&["prune", at, "--keep", "1", "--older-than", "1d", "--try"]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(text.contains("Would remove 1 file, freeing "), "{text}");
    assert!(text.contains("nothing was removed"), "{text}");
    assert_eq!(std::fs::read_dir(&files_dir).unwrap().count(), before);

    let out = run(&["prune", at, "--keep", "1", "--older-than", "1d"]);
    assert!(!out.status.success());
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("add `--yes`"), "{err}");
    assert_eq!(std::fs::read_dir(&files_dir).unwrap().count(), before);

    let out = run(&["prune", at, "--keep", "1", "--older-than", "1d", "--yes"]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(text.contains("Removed 1 file, freed "), "{text}");
    let after = std::fs::read_dir(&files_dir).unwrap().count();
    assert!(after < before, "a module and maybe its packed copy went");

    let out = run(&["prune", at, "--keep", "1", "--older-than", "1d"]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(text.contains("Nothing to remove"), "{text}");

    let out = run(&["check", at]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let gz_file = std::fs::read_dir(&files_dir)
        .unwrap()
        .map(|it| it.unwrap().path())
        .find(|it| it.extension().is_some_and(|e| e == "gz"))
        .expect("a packed module is there");
    let plain_file = gz_file.with_extension("");
    let saved_plain = std::fs::read(&plain_file).unwrap();
    let saved_gz = std::fs::read(&gz_file).unwrap();
    std::fs::remove_file(&plain_file).unwrap();
    assert!(run(&["check", at]).status.success());
    std::fs::write(&plain_file, &saved_plain).unwrap();
    std::fs::remove_file(&gz_file).unwrap();
    assert!(run(&["check", at]).status.success());
    std::fs::write(&gz_file, b"corrupt gz").unwrap();
    let out = run(&["check", at]);
    assert!(!out.status.success());
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("is damaged"),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    std::fs::write(&gz_file, &saved_gz).unwrap();
    assert!(run(&["check", at]).status.success());
}

#[derive(Default)]
struct Heard {
    names: Mutex<BTreeSet<String>>,
    count: AtomicUsize,
}

impl Heard {
    fn wants_more(&self, rounds: usize, at_least: usize) -> bool {
        assert!(rounds < 200, "hardly any yes in {rounds} rounds");
        rounds < at_least || self.names.lock().unwrap().len() <= at_least
    }

    fn add_many(&self, address: &str, login: &str, ends: &AtomicBool) {
        let get = format!("GET /v1/state/{APP}");
        let post = format!("POST /v1/change/{APP}");
        while !ends.load(Ordering::SeqCst) {
            let Some((200, state)) = ask(address, &get, login, None, "") else {
                continue;
            };
            let Some(rest) = state.split("\"seen\":").nth(1) else {
                continue;
            };
            let digits: String = rest.chars().take_while(|it| it.is_ascii_digit()).collect();
            let Ok(seen) = digits.parse::<u64>() else {
                continue;
            };
            let name = format!("c{}", self.count.fetch_add(1, Ordering::SeqCst));
            let body = format!(r#"{{"seen":{seen},"channel":"{name}","command":"create"}}"#);
            if let Some((200, _)) = ask(address, &post, login, Some("application/json"), &body) {
                self.names.lock().unwrap().insert(name);
            }
        }
    }

    fn all_there(self, home: &Path, at_least: usize) {
        let store = Folder::new(&home.join("store")).unwrap();
        let state = inspect(&store, APP).unwrap();
        let heard = self.names.into_inner().unwrap();
        assert!(heard.len() > at_least, "only {}", heard.len());
        for name in &heard {
            assert!(state.channels.contains_key(name), "missing {name}");
        }
        let out = program().args(["check"]).arg(home).output().unwrap();
        let said = String::from_utf8_lossy(&out.stdout);
        assert!(
            out.status.success() && said.contains("Nothing is damaged"),
            "{said}{:?}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
}

#[test]
fn whoever_heard_yes_finds_the_change_after_a_kill() {
    let temp = temp("kill");
    let home = temp.0.join("home");
    assert!(
        program()
            .args(["new"])
            .arg(&home)
            .status()
            .unwrap()
            .success()
    );
    std::fs::write(home.join("settings"), "listen 127.0.0.1:0\n").unwrap();
    let out = program()
        .args(["login"])
        .arg(&home)
        .arg("owner")
        .output()
        .unwrap();
    assert!(out.status.success());
    let login = String::from_utf8(out.stdout).unwrap().trim().to_string();
    let keys = Keys::new(&home);
    keys.make_unprotected().unwrap();
    let first = hex(&keys.first_public().unwrap());
    let second = hex(&keys.second_public().unwrap());
    let register = format!(r#"{{"turn":0,"first":"{first}","second":"{second}"}}"#);
    let heard = Heard::default();
    let mut rng = drip_fuzz::Rng::new(3);
    let mut stopped_early = 0;
    let mut rounds = 0;
    while heard.wants_more(rounds, 12) {
        rounds += 1;
        let (mut child, address, _) = start(&home, false);
        let added = ask(
            &address,
            &format!("POST /v1/register/{APP}"),
            &login,
            Some("application/json"),
            &register,
        )
        .unwrap();
        assert_eq!(added.0, 200, "{added:?}");
        let ends = AtomicBool::new(false);
        thread::scope(|scope| {
            for _ in 0..3 {
                scope.spawn(|| heard.add_many(&address, &login, &ends));
            }
            thread::sleep(Duration::from_millis(20 + rng.below(150) as u64));
            child.kill().unwrap();
            child.wait().unwrap();
            ends.store(true, Ordering::SeqCst);
        });
        let halves = std::fs::read_dir(home.join("store/tmp")).unwrap().count();
        stopped_early += usize::from(halves > 0);
    }
    heard.all_there(&home, 12);
    assert!(stopped_early > 0, "it was never killed in the middle");
}

#[test]
fn the_program_keeps_secrets_out_of_its_output_and_errors() {
    let temp = temp("secrets");
    let home = temp.0.join("home");
    assert!(
        program()
            .args(["new"])
            .arg(&home)
            .status()
            .unwrap()
            .success()
    );
    std::fs::write(home.join("settings"), "listen 127.0.0.1:0\n").unwrap();
    let out = program()
        .args(["login"])
        .arg(&home)
        .arg("ann")
        .output()
        .unwrap();
    assert!(out.status.success());
    let login = String::from_utf8(out.stdout).unwrap().trim().to_string();
    let secret = login.split_once(':').unwrap().1.to_string();
    assert!(
        !String::from_utf8_lossy(&out.stderr).contains(&secret),
        "the login command doesn't print the secret to its error output"
    );
    let (mut child, address, errors) = start(&home, true);
    assert_eq!(
        ask(&address, "GET /v1/state", &login, None, "").unwrap().0,
        200
    );
    // A half-written file keeps the last good login and warns without its content.
    let path = home.join("logins");
    let was = std::fs::read_to_string(&path).unwrap();
    std::fs::write(&path, format!("ann {}\n", &secret[..10])).unwrap();
    let (status, body) = ask(&address, "GET /v1/state", &login, None, "").unwrap();
    assert_eq!(status, 200);
    let wrong = ask(
        &address,
        "GET /v1/state",
        &format!("nobody:{secret}"),
        None,
        "",
    )
    .unwrap();
    assert_eq!(wrong.0, 401);
    assert!(!wrong.1.contains(&secret), "{}", wrong.1);
    let mut warnings = String::new();
    for _ in 0..50 {
        warnings = errors.as_ref().unwrap().lock().unwrap().clone();
        if warnings.contains("keeping the last good logins") {
            break;
        }
        thread::sleep(Duration::from_millis(20));
    }
    assert!(
        warnings.contains("keeping the last good logins"),
        "{warnings}"
    );
    assert!(!warnings.contains(&secret), "{warnings}");
    assert!(!warnings.contains(&secret[..10]), "{warnings}");
    assert!(!body.contains(&secret), "{body}");
    // A new login counts at once, and a taken-away one stops at once.
    std::fs::write(&path, &was).unwrap();
    let out = program()
        .args(["login"])
        .arg(&home)
        .arg("bob")
        .output()
        .unwrap();
    assert!(out.status.success());
    let bob = String::from_utf8(out.stdout).unwrap().trim().to_string();
    assert_eq!(
        ask(&address, "GET /v1/state", &bob, None, "").unwrap().0,
        200
    );
    let out = program()
        .args(["logout"])
        .arg(&home)
        .arg("ann")
        .output()
        .unwrap();
    assert!(out.status.success());
    assert_eq!(
        ask(&address, "GET /v1/state", &login, None, "").unwrap().0,
        401
    );
    child.kill().unwrap();
    child.wait().unwrap();
}

fn run_begin(home: &Path, bin: &Path, outside: Option<&str>) -> std::process::Output {
    let mut command = Command::new("/bin/sh");
    command
        .arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tools/server/begin"))
        .env_clear()
        .env("HOME", home)
        .env("PATH", format!("{}:/usr/bin:/bin", bin.display()))
        .env("DRIP_BUCKET", "https://releases.example.com")
        .env("DRIP_BUCKET_KEY", "id:secret")
        .env("DRIP_LOGINS", "")
        .env("DRIP_SETTINGS", "");
    if let Some(key) = outside {
        command.env("DRIP_OUTSIDE_KEY", key);
    }
    command.output().unwrap()
}

#[test]
fn begin_writes_the_outside_key_from_hex_and_checks_it() {
    const FAKE: &str = r#"#!/bin/sh
{
  printf 'args %s\n' "$*"
  if [ "${DRIP_OUTSIDE_KEY+set}" = set ]; then
    printf 'DRIP_OUTSIDE_KEY is set\n'
  else
    printf 'DRIP_OUTSIDE_KEY is unset\n'
  fi
} > "$HOME/begin-ran"
"#;
    let temp = temp("begin");
    let bin = temp.0.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let fake = bin.join("drip-server");
    std::fs::write(&fake, FAKE).unwrap();
    std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
    let run = |name: &str, outside: Option<&str>| {
        let home = temp.0.join(name);
        std::fs::create_dir_all(&home).unwrap();
        let output = run_begin(&home, &bin, outside);
        (home, output)
    };

    let raw: Vec<u8> = (0..32u8).collect();
    let lower: String = raw.iter().map(|it| format!("{it:02x}")).collect();
    let (home, out) = run("lower", Some(&format!("{lower} \n")));
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let key_path = home.join("server/outside.key");
    assert_eq!(std::fs::read(&key_path).unwrap(), raw);
    let mode = std::fs::metadata(&key_path).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o600, "{mode:o}");
    let ran = std::fs::read_to_string(home.join("begin-ran")).unwrap();
    assert!(ran.contains("DRIP_OUTSIDE_KEY is unset"), "{ran}");
    assert!(
        ran.contains(&format!("run {}", home.join("server").display())),
        "{ran}"
    );

    let (home, out) = run("upper", Some(&lower.to_uppercase()));
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(std::fs::read(home.join("server/outside.key")).unwrap(), raw);

    let short = &lower[..62];
    let (home, out) = run("short", Some(short));
    assert!(!out.status.success());
    let said = String::from_utf8_lossy(&out.stderr);
    assert!(said.contains("64 hexadecimal digits"), "{said}");
    assert!(!said.contains(short), "{said}");
    assert!(!home.join("server/outside.key").exists());
    assert!(!home.join("begin-ran").exists());

    let wrong = format!("{}z{}", "0".repeat(31), "0".repeat(32));
    let (home, out) = run("non-hex", Some(&wrong));
    assert!(!out.status.success());
    let said = String::from_utf8_lossy(&out.stderr);
    assert!(said.contains("64 hexadecimal digits"), "{said}");
    assert!(!said.contains(&wrong), "{said}");
    assert!(!home.join("server/outside.key").exists());
    assert!(!home.join("begin-ran").exists());

    let (home, out) = run("unset", None);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(!home.join("server/outside.key").exists());
    assert!(
        std::fs::read_to_string(home.join("begin-ran"))
            .unwrap()
            .contains("DRIP_OUTSIDE_KEY is unset")
    );

    let (home, out) = run("empty", Some(""));
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(!home.join("server/outside.key").exists());
}
