//! The real program, ended with `kill -9` while people change things, again and again.

use std::collections::BTreeSet;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::thread;
use std::time::Duration;

use drip_engine::release::Key;
use drip_server::{Book, Change, new_app, shown_ask};

const APP: &str = "in.example";

struct Home(PathBuf);

impl Drop for Home {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn program(args: &[&str], home: &Path) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_drip-server"));
    command.arg(args[0]).arg(home).args(&args[1..]);
    command
}

/// Starts it, and waits until it says where.
fn run(home: &Path) -> (Child, String) {
    let mut child = program(&["run"], home)
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut line = String::new();
    let mut out = BufReader::new(child.stdout.take().unwrap());
    out.read_line(&mut line).unwrap();
    let address = line.trim().strip_prefix("Runs on http://").unwrap();
    // Somebody has to read the rest, or it would wait.
    let address = address.to_string();
    thread::spawn(move || std::io::copy(&mut out, &mut std::io::sink()));
    (child, address)
}

/// `None` when no whole answer came.
fn ask(address: &str, what: &str, login: &str, body: &str) -> Option<(u16, String)> {
    let mut stream = TcpStream::connect(address).ok()?;
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .ok()?;
    let head = format!(
        "{what} HTTP/1.1\r\nAuthorization: Drip-Login {login}\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    );
    stream.write_all(head.as_bytes()).ok()?;
    let mut all = String::new();
    stream.read_to_string(&mut all).ok()?;
    let (head, body) = all.split_once("\r\n\r\n")?;
    let length = head
        .split_once("Content-Length: ")?
        .1
        .split("\r\n")
        .next()?;
    if length.parse() != Ok(body.len()) {
        return None;
    }
    Some((head[9..12].parse().ok()?, body.into()))
}

#[test]
fn whoever_heard_yes_finds_the_change_after_a_kill() {
    let home = Home(std::env::temp_dir().join(format!("drip-server-kill-{}", std::process::id())));
    let _ = std::fs::remove_dir_all(&home.0);
    assert!(program(&["new"], &home.0).status().unwrap().success());
    std::fs::write(home.0.join("settings"), "listen 127.0.0.1:0\n").unwrap();
    let out = program(&["login", "owner"], &home.0).output().unwrap();
    let login = String::from_utf8(out.stdout).unwrap().trim().to_string();
    let key = Key {
        turn: 0,
        public: vec![1],
    };
    let app = new_app(APP, key, vec![2]).encode();

    let get = format!("GET /api/{APP}");
    let post = format!("POST /api/{APP}/changes");
    let heard = Mutex::new(BTreeSet::new());
    let count = AtomicUsize::new(0);
    let mut rng = drip_fuzz::Rng::new(3);
    let mut stopped_early = 0;
    for _ in 0..25 {
        let (mut child, address) = run(&home.0);
        let added = ask(&address, &format!("POST /api/{APP}"), &login, &app).unwrap();
        assert_eq!(added.0, 200, "{added:?}");
        let ends = AtomicBool::new(false);
        thread::scope(|scope| {
            for _ in 0..3 {
                scope.spawn(|| {
                    while !ends.load(Ordering::SeqCst) {
                        let Some((200, state)) = ask(&address, &get, &login, "") else {
                            continue;
                        };
                        let seen = Book::read(state.as_bytes()).unwrap().count();
                        let name = format!("c{}", count.fetch_add(1, Ordering::SeqCst));
                        let change = shown_ask(seen, &Change::Channel(name.clone()));
                        if let Some((200, late)) = ask(&address, &post, &login, &change) {
                            assert_eq!(late, "");
                            heard.lock().unwrap().insert(name);
                        }
                    }
                });
            }
            thread::sleep(Duration::from_millis(20 + rng.below(150) as u64));
            child.kill().unwrap();
            child.wait().unwrap();
            ends.store(true, Ordering::SeqCst);
        });
        let halves = std::fs::read_dir(home.0.join("store/tmp")).unwrap().count();
        stopped_early += usize::from(halves > 0);
    }
    let (mut child, address) = run(&home.0);
    let (_, state) = ask(&address, &get, &login, "").unwrap();
    let state = Book::read(state.as_bytes()).unwrap().state;
    let heard = heard.into_inner().unwrap();
    assert!(heard.len() > 25, "only {}", heard.len());
    let missing = heard.iter().filter(|it| !state.channels.contains_key(*it));
    assert_eq!(missing.collect::<Vec<_>>(), Vec::<&String>::new());
    child.kill().unwrap();
    child.wait().unwrap();
    let check = program(&["check"], &home.0).output().unwrap();
    let said = String::from_utf8_lossy(&check.stdout).into_owned();
    assert!(
        check.status.success() && said.contains("Nothing is damaged"),
        "{said}{check:?}"
    );
    // Otherwise it was never stopped in the middle of anything.
    assert!(stopped_early > 0);
}
