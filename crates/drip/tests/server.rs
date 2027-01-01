//! `drip release --send`, `drip rollback --send`, `drip sync` and `drip channel` with a server that listens on this machine. The keys and
//! the login are made here.

use drip_engine::release::{Feature, Kind, List, Look, decode_next};
use drip_server_core::{
    Action, Actor, Builder, Core, Folder, Json, Query, Response, Running, Store,
};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::net::TcpListener;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;

const APP: &str = "in.example";
const MANIFEST: &str = "<manifest xmlns:android=\"http://schemas.android.com/apk/res/android\" package=\"in.example\">\n  \
    <uses-sdk android:minSdkVersion=\"26\" />\n  \
    <uses-permission android:name=\"android.permission.INTERNET\" />\n</manifest>\n";

fn script(at: i64) -> String {
    format!("saved a = 1\nfn main() {{ a += {at} }}\n")
}

/// The files of a folder, by their names in it.
fn files(folder: &Path) -> BTreeMap<String, Vec<u8>> {
    let (mut files, mut left) = (BTreeMap::new(), vec![folder.to_path_buf()]);
    while let Some(next) = left.pop() {
        for entry in std::fs::read_dir(next).into_iter().flatten() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                left.push(path);
            } else {
                let name = path.strip_prefix(folder).unwrap().display().to_string();
                files.insert(name, std::fs::read(&path).unwrap());
            }
        }
    }
    files
}

const ALL: &[Action] = &[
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

fn start_core(store: &Path, token: &str, actor: Actor, preview_page: bool) -> Running {
    let core = Arc::new(Core::open(Box::new(Folder::new(store).unwrap())).unwrap());
    let token = token.to_string();
    let builder =
        Builder::new(core.clone()).auth(move |given| Ok((given == token).then(|| actor.clone())));
    let builder = if preview_page {
        // As on a real server, there is no page before the preview is there.
        builder.route("/ext/preview", move |request, _| {
            let reader = core.context("preview", &["*"], &["*"], &[Action::State]);
            let channel = format!("preview/{}", request.path[3]);
            let found =
                reader.is_ok_and(|it| it.state(Query::Channel(&request.path[2], &channel)).is_ok());
            let status = if found { 200 } else { 404 };
            Ok(Response::new(status, "text/html", "preview page"))
        })
    } else {
        builder
    };
    builder.start("127.0.0.1:0").unwrap()
}

struct Place {
    folder: PathBuf,
    running: Running,
    login: String,
}

impl Place {
    fn new(name: &str) -> Self {
        Self::with_token(name, "owner")
    }

    fn with_token(name: &str, token: &str) -> Self {
        let actor = Actor::new("owner", &["*"], &["*"], ALL);
        Self::custom(name, token, actor, true)
    }

    fn with_actor(name: &str, token: &str, actor: Actor) -> Self {
        Self::custom(name, token, actor, true)
    }

    fn sample(name: &str, parts: &[drip_server_sample::Part<'_>]) -> Self {
        let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("server-{name}"));
        let _ = std::fs::remove_dir_all(&folder);
        let home = folder.join("home");
        std::fs::create_dir_all(&home).unwrap();
        let mut settings = drip_server_sample::Settings::new(&home);
        settings.listen = "127.0.0.1:0".parse().unwrap();
        let logins = drip_server_sample::Logins::open(&home).unwrap();
        let login = logins.add("owner").unwrap();
        let setup = drip_server_sample::Setup::new(settings).unwrap();
        let running = setup.build(parts).unwrap().start("127.0.0.1:0").unwrap();
        Place {
            folder,
            running,
            login,
        }
    }

    fn custom(name: &str, token: &str, actor: Actor, preview_page: bool) -> Self {
        let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("server-{name}"));
        let _ = std::fs::remove_dir_all(&folder);
        let store = folder.join("home/store");
        let running = start_core(&store, token, actor, preview_page);
        Place {
            folder,
            running,
            login: token.into(),
        }
    }

    /// An app with its keys and the address of the server.
    fn project(&self, name: &str) -> Project {
        let project = Project(self.folder.join(name));
        project.write("app.drip", &script(1));
        project.write("AndroidManifest.xml", MANIFEST);
        assert!(project.drip(&["keys", "app.drip", "--no-passphrase"]).0);
        project.write(
            "release/settings",
            &format!("server http://{}\n", self.running.address),
        );
        project
    }

    fn with_login(&self, name: &str) -> Project {
        let project = self.project(name);
        project.write(".keys/login", &self.login);
        project
    }

    fn address(&self) -> String {
        format!("http://{}", self.running.address)
    }

    /// The number of the release that phones of build 1 find in a channel.
    fn phones(&self, project: &Project, channel: &str, ending: &str) -> Option<u64> {
        let short = List::decode(&project.read("release/builds/1.list"))
            .unwrap()
            .short_name();
        let store = Folder::new(&self.folder.join("home/store")).unwrap();
        let bytes = store
            .read(&format!("{APP}/{channel}/{short}/0.{ending}"), 1 << 20)
            .unwrap()?;
        let signed = if ending == "next" {
            decode_next(&bytes)?.2
        } else {
            &bytes[..]
        };
        let length = u32::from_le_bytes(signed[..4].try_into().unwrap()) as usize;
        Some(List::decode(&signed[4 + length..]).unwrap().number)
    }
}

struct OldPlace {
    folder: PathBuf,
    home: PathBuf,
    port: u16,
    running: RefCell<Option<drip_server::Running>>,
    login: String,
}

impl OldPlace {
    fn new(name: &str) -> Self {
        let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("old-server-{name}"));
        let _ = std::fs::remove_dir_all(&folder);
        let home = folder.join("home");
        drip_server::new(&home).unwrap();
        let login = drip_server::Logins::new(&home).add("owner").unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        OldPlace {
            folder,
            home,
            port,
            running: RefCell::new(None),
            login,
        }
    }

    fn address(&self) -> String {
        format!("http://127.0.0.1:{}", self.port)
    }

    fn project(&self, name: &str) -> Project {
        let project = Project(self.folder.join(name));
        project.write("app.drip", &script(1));
        project.write("AndroidManifest.xml", MANIFEST);
        assert!(project.drip(&["keys", "app.drip", "--no-passphrase"]).0);
        project
    }

    fn with_login(&self, name: &str) -> Project {
        let project = self.project(name);
        project.write(".keys/login", &self.login);
        project
    }

    /// Seeds the old server with release 1 of `project`, starts it, and points the project at it.
    fn start(&self, project: &Project) {
        let mut settings = drip_server::Settings::read(&self.home).unwrap();
        settings.listen = format!("127.0.0.1:{}", self.port).parse().unwrap();
        let keeper = drip_server::open(&settings).unwrap();
        seed_old_release_1(&project.0, &keeper);
        let running =
            drip_server::start(keeper, drip_server::Logins::new(&self.home), settings).unwrap();
        project.write("release/settings", &format!("server {}\n", self.address()));
        *self.running.borrow_mut() = Some(running);
    }
}

impl Drop for OldPlace {
    fn drop(&mut self) {
        if let Some(running) = self.running.borrow_mut().take() {
            running.stop();
        }
    }
}

fn seed_old_release_1(project: &Path, keeper: &drip_server::Keeper) {
    let release = project.join("release");
    let build_bytes = std::fs::read(release.join("builds/1.list")).unwrap();
    let build_list = List::decode(&build_bytes).unwrap();
    let native = std::fs::read(release.join("builds/1.native")).unwrap();
    let version = String::from_utf8(std::fs::read(release.join("app/version")).unwrap()).unwrap();
    let keys = drip_release::Keys::new(project);
    let public = keys.first_public().unwrap();
    let second = keys.second_public().unwrap();
    let slip = drip_release::Slip {
        app: APP.into(),
        number: 1,
        version: version.trim().to_string(),
        at: build_list.made_at,
        by: "Ann".into(),
        lists: vec![drip_release::Listed {
            list: drip_engine::release::sha256(&build_bytes),
            went: drip_release::Went::Inside,
        }],
        build: Some((
            1,
            drip_engine::release::sha256(&build_bytes),
            drip_engine::release::sha256(&native),
        )),
        ..Default::default()
    };
    let signed = keys
        .signed_for(
            drip_release::SignKind::Slip,
            APP,
            drip_release::SignKey::First,
            None,
            &public,
            slip.encode().as_bytes(),
        )
        .unwrap();
    keeper
        .add_app(
            APP,
            drip_engine::release::Key { turn: 0, public },
            second,
            "Ann",
        )
        .unwrap();
    for bytes in [&build_bytes, &native] {
        keeper
            .put(
                APP,
                drip_server::Part::Paper(drip_engine::release::sha256(bytes)),
                bytes,
            )
            .unwrap();
    }
    let module = |name: &str| {
        ["server/files", "app/files", "app"]
            .into_iter()
            .find_map(|folder| std::fs::read(release.join(folder).join(name)).ok())
            .unwrap_or_else(|| panic!("{name} isn't in release/"))
    };
    for file in &build_list.files {
        keeper
            .put(
                APP,
                drip_server::Part::File(file.name),
                &module(&file.name.to_string()),
            )
            .unwrap();
    }
    for asset in build_list.air_assets.values() {
        keeper
            .put(
                APP,
                drip_server::Part::File(asset.name),
                &module(&asset.name.to_string()),
            )
            .unwrap();
    }
    keeper.take(APP, &signed).unwrap();
}

struct Project(PathBuf);

impl Project {
    fn write(&self, file: &str, text: &str) {
        let path = self.0.join(file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    fn read(&self, file: &str) -> Vec<u8> {
        std::fs::read(self.0.join(file)).unwrap_or_else(|error| panic!("{file}: {error}"))
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_drip"));
        command
            .env("GIT_CEILING_DIRECTORIES", env!("CARGO_TARGET_TMPDIR"))
            .env("DRIP_NAME", self.0.file_name().unwrap())
            .env_remove("DRIP_LOGIN")
            .args(args)
            .current_dir(&self.0);
        command
    }

    fn drip(&self, args: &[&str]) -> (bool, String) {
        let out = self.command(args).output().unwrap();
        let text = [out.stdout, out.stderr].map(|it| String::from_utf8(it).unwrap());
        (out.status.success(), text.concat())
    }

    fn drip_split(&self, args: &[&str]) -> (bool, String, String) {
        let out = self.command(args).output().unwrap();
        (
            out.status.success(),
            String::from_utf8(out.stdout).unwrap(),
            String::from_utf8(out.stderr).unwrap(),
        )
    }

    #[track_caller]
    fn good(&self, args: &str) -> String {
        let (good, text) = self.drip(&args.split(' ').collect::<Vec<_>>());
        assert!(good, "{args}: {text}");
        text
    }

    #[track_caller]
    fn bad(&self, args: &str) -> String {
        let (good, text) = self.drip(&args.split(' ').collect::<Vec<_>>());
        assert!(!good, "{args}: {text}");
        text
    }

    fn copy(&self, name: &str) -> Project {
        let to = self.0.with_file_name(name);
        let done = Command::new("cp").arg("-R").arg(&self.0).arg(&to).status();
        assert!(done.unwrap().success());
        Project(to)
    }
}

/// Without a date, and without the address, which is another one each time.
fn plain(text: &str, place: &Place) -> String {
    let text = text.replace(&place.address(), "SERVER");
    let mut out = String::new();
    for word in text.split_inclusive(' ') {
        let is_date = word.starts_with("20") && word.contains('-');
        let is_time = word.len() == 6 && word.as_bytes()[2] == b':';
        out += if is_date {
            "DATE "
        } else if is_time {
            ""
        } else {
            word
        };
    }
    out.replace("DATE UTC", "DATE")
}

const SEND: &str = "release app.drip AndroidManifest.xml --send --yes";
const SYNC: &str = "sync app.drip AndroidManifest.xml";

#[test]
fn a_release_is_sent_and_others_get_it() {
    let place = Place::new("sent");
    let ann = place.project("Ann");
    // Sending needs a login before anything is built or signed.
    let text = ann.bad(SEND);
    assert!(
        text.contains("This needs a login of") && text.contains("`.keys/login`"),
        "{text}"
    );
    ann.write(".keys/login", &place.login);
    // Nothing happens without a yes, and before it, all of it is said.
    let before = files(&ann.0);
    let text = ann.bad("release app.drip AndroidManifest.xml --send");
    assert_eq!(
        plain(&text, &place),
        "Release 1, version 1.0\nThe store needs build 1:\n  no build is in the store yet\nNo new web addresses\n\
         The app is new on SERVER. It's added with its two public keys\n\
         Release 1 goes to SERVER for the other developers. Phones get it from the store\n\
         Nothing was done, because nobody is here to say yes\n  Fix: add `--yes`\n"
    );
    assert_eq!(files(&ann.0), before);
    assert!(ann.bad(SYNC).contains("doesn't know in.example yet"));
    let text = ann.good(SEND);
    assert!(text.ends_with("Sent release 1, version 1.0\n"), "{text}");
    assert!(!ann.0.join("release/waiting").exists());
    let ben = ann.copy("Ben");

    ann.write("app.drip", &script(2));
    let text = plain(&ann.good(SEND), &place);
    assert!(
        text.contains("\nRelease 2 goes to SERVER, to all phones of `main`\n"),
        "{text}"
    );
    assert!(text.ends_with("Sent release 2, version 1.1\n"), "{text}");
    assert_eq!(place.phones(&ann, "main", "list"), Some(2));
    assert_eq!(
        ann.good(SEND),
        "Nothing has changed since the last release\n"
    );

    // Ben has only the key. He hears of it before he makes the same number, with and without `--send`, and also when he only tries.
    ben.write("app.drip", &script(3));
    let before = files(&ben.0);
    for args in [
        SEND,
        "release app.drip AndroidManifest.xml",
        "release app.drip AndroidManifest.xml --try",
        "rollback app.drip AndroidManifest.xml --yes",
    ] {
        assert_eq!(
            plain(&ben.bad(args), &place),
            "SERVER has release 2, version 1.1, of DATE, by Ann, and that isn't here\n  \
             Fix: get it first (`drip sync app.drip AndroidManifest.xml`)\n"
        );
    }
    assert_eq!(files(&ben.0), before);
    let text = plain(&ben.good(SYNC), &place);
    assert!(
        text.starts_with("Gets release 2, version 1.1, of DATE, by Ann\n"),
        "{text}"
    );
    // He has all that Ann has, but for the lines.
    let release = |project: &Project| {
        let mut all = files(&project.0.join("release"));
        all.retain(|it, _| {
            !it.ends_with(".lines") && !it.starts_with("server/") || it.starts_with("server/files")
        });
        all
    };
    assert_eq!(release(&ben), release(&ann));
    assert_eq!(ben.good(SYNC), "Everything is here and there\n");
    ben.good(SEND);
    assert_eq!(place.phones(&ann, "main", "list"), Some(3));

    // A new build for the store: Ann gets what her next app has to carry.
    ben.write(
        "AndroidManifest.xml",
        &MANIFEST.replace(
            "INTERNET\" />",
            "INTERNET\" />\n  <uses-permission android:name=\"android.permission.NFC\" />",
        ),
    );
    ben.good(SEND);
    let text = ann.good(SYNC);
    assert!(
        text.contains("Gets release 3") && text.contains("Gets release 4"),
        "{text}"
    );
    assert_eq!(release(&ann), release(&ben));
    assert_eq!(ann.read("release/app/version"), b"2.0");
}

/// A `curl` that stops `drip` before or after the request with this number, or does something before a release arrives.
fn with_curl(
    place: &Place,
    project: &Project,
    args: &str,
    vars: &[(&str, &str)],
) -> (bool, String) {
    let bin = place.folder.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let real = ["/usr/bin/curl", "/opt/homebrew/bin/curl"];
    let real = real.iter().find(|it| Path::new(it).exists()).unwrap();
    let curl = bin.join("curl");
    let text = format!(
        "#!/bin/sh\ninput=$(cat)\nn=$(cat \"$COUNT\" 2>/dev/null || echo 0)\necho $((n+1)) > \"$COUNT\"\n\
         case \"$input\" in *'/v1/release/'*) [ -z \"$FIRST\" ] || sh -c \"$FIRST\" >&2;; esac\n\
         [ \"$BEFORE\" != \"$n\" ] || {{ kill -9 $PPID; exit 1; }}\n\
         printf '%s\\n' \"$input\" | {real} \"$@\"\ncode=$?\n\
         [ \"$AFTER\" != \"$n\" ] || {{ kill -9 $PPID; exit 1; }}\nexit $code\n"
    );
    if !curl.exists() {
        std::fs::write(&curl, text).unwrap();
        std::fs::set_permissions(&curl, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let count = bin.join("count");
    let _ = std::fs::remove_file(&count);
    let path = format!("{}:{}", bin.display(), std::env::var("PATH").unwrap());
    let mut command = project.command(&args.split(' ').collect::<Vec<_>>());
    command.env("PATH", path).env("COUNT", &count);
    for (name, value) in vars {
        command.env(name, value);
    }
    let out = command.output().unwrap();
    let text = [out.stdout, out.stderr].map(|it| String::from_utf8(it).unwrap());
    (out.status.success(), text.concat())
}

#[test]
fn of_two_at_once_the_second_hears_whose_it_is() {
    let place = Place::new("clash");
    let ann = place.with_login("Ann");
    ann.good(SEND);
    let ben = ann.copy("Ben");
    ann.write("app.drip", &script(2));
    ben.write("app.drip", &script(3));
    // Ann's arrives after Ben has looked, and right before his.
    let before = files(&ben.0);
    let hers = format!(
        "cd '{}' && PATH=/usr/bin:/bin:/opt/homebrew/bin DRIP_NAME=Ann '{}' {SEND}",
        ann.0.display(),
        env!("CARGO_BIN_EXE_drip")
    );
    let (good, text) = with_curl(&place, &ben, SEND, &[("FIRST", &hers)]);
    let text = plain(&text, &place);
    let why = "Release 2 is there already. Ann made it on DATE\n\
               Yours wasn't sent, and nothing in `release` has changed\n  \
               Fix: get theirs (`drip sync`, and `git pull` for the sources), and make yours again. It gets the next number\n";
    assert!(!good && text.ends_with(why), "{text}");
    assert_eq!(files(&ben.0), before);
    ben.good(SYNC);
    let text = ben.good(SEND);
    assert!(text.ends_with("Sent release 3, version 1.2\n"), "{text}");
    assert_eq!(place.phones(&ann, "main", "list"), Some(3));

    // Without `--send` he made one that isn't on the server, and then she sends another with that number.
    ann.good(SYNC);
    ann.write("app.drip", &script(4));
    ben.write("app.drip", &script(5));
    let text = ben.good("release app.drip AndroidManifest.xml --yes");
    assert!(text.contains("It isn't on the server"), "{text}");
    ann.good(SEND);
    for args in [SEND, SYNC] {
        let text = plain(&ben.bad(args), &place);
        assert!(
            text.starts_with("SERVER has release 4, version 1.3, of DATE, by Ann. The release 4 here is another one, so two people made it\n"),
            "{text}"
        );
    }
}

/// `drip` ends at each of its requests, before it and after it. The next try finds out what became of it, and in the end everything is there
/// once.
#[test]
fn a_stop_at_any_request_is_made_good() {
    let place = Place::new("cut");
    let ann = place.with_login("Ann");
    ann.good(SEND);
    let mut number = 1;
    for when in ["BEFORE", "AFTER"] {
        for at in 0.. {
            number += 1;
            ann.write("app.drip", &script(number));
            let (good, text) = with_curl(&place, &ann, SEND, &[(when, &at.to_string())]);
            if good {
                break;
            }
            // Half of the time without `--send` first, which must not make another one either.
            if at % 2 == 0 {
                ann.good(SYNC);
            }
            ann.good(SEND);
            let sent = files(&ann.0.join("release/sent"));
            let lists = sent.keys().filter(|it| it.ends_with(".list")).count();
            assert_eq!(lists, number as usize, "{when} {at}: {text}");
            assert!(sent.keys().filter(|it| it.ends_with(".lines")).count() == lists);
            assert_eq!(place.phones(&ann, "main", "list"), Some(number as u64));
            assert!(!ann.0.join("release/waiting").exists());
            assert_eq!(ann.good(SYNC), "Everything is here and there\n");
        }
    }
    assert!(number > 8, "{number}");
}

#[test]
fn channels_from_the_command_line() {
    let place = Place::new("channels");
    let ann = place.with_login("Ann");
    ann.good(SEND);
    for number in 2..=3 {
        ann.write("app.drip", &script(number));
        ann.good(SEND);
    }
    let text = plain(&ann.bad("channel app.drip beta --add"), &place);
    assert_eq!(
        text,
        "`beta` is a new channel, and begins with what `main` has. It has release 3, version 1.2 for all phones\n\
         It can't be taken away again, because an app build may ask for it\n\
         Nothing was done, because nobody is here to say yes\n  Fix: add `--yes`\n"
    );
    ann.good("channel app.drip beta --add --yes");
    let text = ann.good("channel app.drip beta --new --yes");
    assert!(
        text.starts_with(
            "New releases go to all phones of `main` now\nAfter this they go to all phones of `beta`."
        ),
        "{text}"
    );
    ann.write("app.drip", &script(4));
    let text = plain(&ann.good(SEND), &place);
    assert!(
        text.contains("goes to SERVER, to all phones of `beta`\n"),
        "{text}"
    );
    let seen = |channel: &str| {
        (
            place.phones(&ann, channel, "list"),
            place.phones(&ann, channel, "next"),
        )
    };
    assert_eq!(
        (seen("main"), seen("beta")),
        ((Some(3), None), (Some(4), None))
    );

    // To a tenth, then to half, and then a stop.
    let args = [
        "channel",
        "app.drip",
        "main",
        "beta@",
        "--share",
        "10, 50 after 6h",
        "--yes",
    ];
    let (good, text) = ann.drip(&args);
    assert!(good);
    let first = "Now `main` has release 3, version 1.2 for all phones\n\
                 After this `main` has release 3, version 1.2 for all phones, and release 4, version 1.3 for 10% of them\n    50% 6h later, on ";
    assert!(text.starts_with(first), "{text}");
    assert_eq!(seen("main"), (Some(3), Some(4)));
    ann.good("channel app.drip main --share 100 --yes");
    assert_eq!(seen("main"), (Some(4), None));
    let text = ann.good("channel app.drip main --stop --yes");
    assert_eq!(
        text,
        "Now `main` has release 4, version 1.3 for all phones\nAfter this `main` has release 3, version 1.2 for all phones\n  \
         Phones that have release 4 already keep it, because they never take an older one. Taking the release back (`--revert`) repairs those\nDone\n"
    );
    assert_eq!(seen("main"), (Some(3), None));
    let text = plain(&ann.good("channel app.drip"), &place);
    let shown = "beta has release 4, version 1.3 for all phones\nmain has release 3, version 1.2 for all phones\n    stopped: release 4\n\
                 New releases go to all phones of `beta`\n4 releases, ";
    assert!(text.starts_with(shown), "{text}");

    // The names of releases in a channel, also for bugs. Going back is for both channels, because phones in `main` may have release 4.
    let text = ann.bad("rollback app.drip AndroidManifest.xml --send --to main@-1");
    assert!(
        text.contains("brings back release 2, version 1.1"),
        "{text}"
    );
    let text = plain(
        &ann.bad("rollback app.drip AndroidManifest.xml --send --to beta@-1"),
        &place,
    );
    assert!(
        text.contains("brings back release 3, version 1.2"),
        "{text}"
    );
    assert!(
        text.contains("\nRelease 5 goes to SERVER, to all phones of `beta` and `main`\n"),
        "{text}"
    );
    ann.good("rollback app.drip AndroidManifest.xml --send --yes --to beta@-1");
    assert_eq!(
        (seen("main"), seen("beta")),
        ((Some(5), None), (Some(5), None))
    );
    let (_, text) = ann.drip(&["bug", "beta@", "Range 0:0"]);
    assert!(text.contains("app.drip"), "{text}");

    for (args, why) in [
        (
            "channel app.drip gamma --stop --yes",
            "There is no channel `gamma`, only beta, main",
        ),
        ("channel app.drip main 1.2 --yes", "they take no older one"),
        (
            "channel app.drip main --share 20 --yes",
            "so there is nothing to share out",
        ),
        (
            "channel app.drip main 7.7 --yes",
            "There is no release `7.7`",
        ),
        ("bug gamma@ x", "There is no channel `gamma`"),
    ] {
        let text = ann.bad(args);
        assert!(text.contains(why), "{text}");
    }
    // Reading needs the login too now.
    std::fs::remove_file(ann.0.join(".keys/login")).unwrap();
    let text = ann.bad("channel app.drip");
    assert!(text.contains("This needs a login of"), "{text}");
    let text = ann.bad("channel app.drip main --stop --yes");
    assert!(text.contains("This needs a login of"), "{text}");
    ann.write(".keys/login", "owner:0000");
    assert!(
        ann.bad("channel app.drip main --stop --yes")
            .contains("This login isn't right")
    );
    for args in [
        "channel",
        "channel app.drip --stop",
        "channel app.drip main --stop --add",
        "channel app.drip main 1.2 --stop",
    ] {
        assert!(ann.bad(args).contains("Usage: drip channel"), "{args}");
    }
}

/// An app that had only a folder on a web server until now, also with a first key that was replaced.
#[test]
fn an_app_with_a_past_moves_to_the_server() {
    let place = Place::new("past");
    let ann = place.with_login("Ann");
    std::fs::remove_file(ann.0.join("release/settings")).unwrap();
    let release = "release app.drip AndroidManifest.xml --yes";
    for number in 1..=3 {
        ann.write("app.drip", &script(number));
        ann.good(release);
    }
    std::fs::rename(ann.0.join(".keys/release.pem"), ann.0.join("lost.pem")).unwrap();
    ann.good("keys app.drip --no-passphrase");
    ann.write("app.drip", &script(4));
    ann.good(&format!("{release} .keys/second.pem"));
    ann.write("app.drip", &script(5));
    ann.good(release);
    assert!(
        ann.bad(SEND)
            .contains("Nobody said where to send it\n  Fix: write `server https://..`")
    );

    ann.write("release/settings", &format!("server {}\n", place.address()));
    ann.write("app.drip", &script(6));
    let text = plain(&ann.good(SEND), &place);
    assert!(
        text.contains("SERVER doesn't have releases 1, 2, 3, 4, 5 yet, so those go there first\n"),
        "{text}"
    );
    assert!(
        text.ends_with("Sent release 5, version 2.1\nSent release 6, version 2.2\n"),
        "{text}"
    );
    // Phones with the old key find the release that brings the new one, and the others the newest.
    assert_eq!(place.phones(&ann, "main", "list"), Some(4));
    let short = List::decode(&ann.read("release/builds/1.list"))
        .unwrap()
        .short_name();
    let new = place
        .folder
        .join(format!("home/store/{APP}/main/{short}/1.list"));
    assert!(new.exists());

    // And a key that is replaced later.
    std::fs::rename(ann.0.join(".keys/release.pem"), ann.0.join("lost2.pem")).unwrap();
    ann.good("keys app.drip --no-passphrase");
    ann.write("app.drip", &script(7));
    // Nobody takes the new key until the second one vouches for it.
    let text = ann.bad(SEND);
    assert!(
        text.contains("only take it when the second key signs this release. Give its file too"),
        "{text}"
    );
    let text = ann.good(&format!("{SEND} .keys/second.pem"));
    assert!(text.ends_with("Sent release 7, version 3.0\n"), "{text}");
    ann.write("app.drip", &script(8));
    ann.good(SEND);
    let has = |turn: u32| {
        let path = format!("home/store/{APP}/main/{short}/{turn}.list");
        let bytes = std::fs::read(place.folder.join(path)).unwrap();
        let length = u32::from_le_bytes(bytes[..4].try_into().unwrap()) as usize;
        List::decode(&bytes[4 + length..]).unwrap().number
    };
    assert_eq!([has(0), has(1), has(2)], [7, 7, 8]);
}

#[test]
fn what_the_server_says_is_checked_and_what_it_lost_comes_back() {
    let place = Place::new("checked");
    let ann = place.with_login("Ann");
    ann.good(SEND);
    ann.write("app.drip", &script(2));
    ann.good(SEND);
    let store = place.folder.join("home/store");
    let whole = files(&store);
    // Lost and damaged there: whoever still has it brings it back.
    let module = List::decode(&ann.read("release/builds/1.list"))
        .unwrap()
        .files[0]
        .name;
    std::fs::remove_file(store.join(format!("files/{module}"))).unwrap();
    let papers = files(&store.join(format!("apps/{APP}/papers")));
    std::fs::write(
        store.join(format!(
            "apps/{APP}/papers/{}",
            papers.keys().next().unwrap()
        )),
        "x",
    )
    .unwrap();
    let text = plain(&ann.good(SYNC), &place);
    assert_eq!(text, "SERVER had lost 2 files, and has them again\n");
    let mut again = files(&store);
    again.retain(|it, _| !it.starts_with("damaged/"));
    assert_eq!(again, whole);
    // Lost here.
    std::fs::remove_file(ann.0.join(format!("release/server/files/{module}"))).ok();
    std::fs::remove_dir_all(ann.0.join("release/app")).unwrap();
    assert!(
        ann.good(SYNC)
            .starts_with("Got 1 more module, for going back\n")
    );

    // Somebody else made an app with this id there: another key signed it, so nothing of it counts.
    let eve = place.with_login("Eve");
    let text = eve.bad(SEND);
    assert!(
        text.contains("isn't signed with a key that is here, so nothing of it is used"),
        "{text}"
    );
    // Even when the server gives it away.
    std::fs::remove_file(eve.0.join(".keys/release.pem")).unwrap();
    let text = eve.bad(SYNC);
    assert!(
        text.contains("isn't signed with a key that is here, so nothing of it is used"),
        "{text}"
    );

    // Without the server a repair can still be made, and is sent later.
    ann.write("release/settings", "server http://127.0.0.1:9\nwait 2s\n");
    ann.write("app.drip", &script(3));
    let text = ann.good("release app.drip AndroidManifest.xml --yes");
    assert!(text.contains("Nobody else's releases were looked for on the server: http://127.0.0.1:9 can't be reached: "), "{text}");
    assert!(ann.bad(SEND).contains("can't be reached"));
    ann.write("release/settings", &format!("server {}\n", place.address()));
    let text = ann.good(SEND);
    assert!(text.ends_with("Sent release 3, version 1.2\n"), "{text}");
    assert_eq!(place.phones(&ann, "main", "list"), Some(3));
    for (line, why) in [
        ("server http://a.com", "`server` is an address such as"),
        ("color red", "There is no setting `color red`"),
        ("wait 5", "`wait` is a time"),
    ] {
        ann.write("release/settings", line);
        assert!(ann.bad(SEND).contains(why));
    }
}

#[test]
fn rules_on_channel_and_release_send() {
    let place = Place::new("rules");
    let ann = place.with_login("Ann");
    ann.good(SEND);
    ann.write("app.drip", &script(2));
    ann.good(SEND);
    assert_eq!(place.phones(&ann, "main", "list"), Some(2));
    assert_eq!(place.phones(&ann, "main", "next"), None);

    // Send release 3 with `--for` and `--share`: lands in `.next` atomically, `.list` stays at 2.
    ann.write("app.drip", &script(3));
    let (ok, text) = ann.drip(&[
        "release",
        "app.drip",
        "AndroidManifest.xml",
        "--send",
        "--yes",
        "--share",
        "10",
        "--for",
        "android 12.., language hi en, maker acme",
    ]);
    assert!(ok, "{text}");
    assert!(
        text.contains(
            "10% of the phones of `main` with Android 12 or later, language en or hi, maker acme"
        ),
        "{text}"
    );
    assert_eq!(place.phones(&ann, "main", "list"), Some(2));
    assert_eq!(place.phones(&ann, "main", "next"), Some(3));

    // Raising share without `--for` keeps the existing rule, even at 100%.
    let (ok, text) = ann.drip(&["channel", "app.drip", "main", "--share", "100", "--yes"]);
    assert!(ok, "{text}");
    assert!(
        text.contains("all phones with Android 12 or later, language en or hi, maker acme"),
        "{text}"
    );
    assert_eq!(place.phones(&ann, "main", "list"), Some(2));
    assert_eq!(place.phones(&ann, "main", "next"), Some(3));

    // Replacing a ruled release with another ruled release warns about phones of the old rule staying on 2.
    ann.write("app.drip", &script(4));
    let (ok, text) = ann.drip(&[
        "release",
        "app.drip",
        "AndroidManifest.xml",
        "--send",
        "--yes",
        "--for",
        "cpu arm64",
    ]);
    assert!(ok, "{text}");
    assert!(text.contains("won't get release 3"), "{text}");
    assert!(text.contains("stay on release 2"), "{text}");
    assert_eq!(place.phones(&ann, "main", "list"), Some(2));
    assert_eq!(place.phones(&ann, "main", "next"), Some(4));

    // `--for all` widens release 4 to all phones (`.list` = 4, `.next` gone).
    let (ok, text) = ann.drip(&["channel", "app.drip", "main", "--for", "all", "--yes"]);
    assert!(ok, "{text}");
    assert_eq!(place.phones(&ann, "main", "list"), Some(4));
    assert_eq!(place.phones(&ann, "main", "next"), None);

    // `drip rollback` refuses `--for`.
    let (ok, text) = ann.drip(&[
        "rollback",
        "app.drip",
        "AndroidManifest.xml",
        "--send",
        "--yes",
        "--for",
        "android 12..",
    ]);
    assert!(!ok && text.contains("always goes to all phones"), "{text}");
    let (ok, text) = ann.drip(&[
        "release",
        "app.drip",
        "AndroidManifest.xml",
        "--for",
        "android 12..",
    ]);
    assert!(!ok && text.contains("only work with `--send`"), "{text}");

    // `--at` (parsed in local TZ, shown in both local and UTC), `--steps`, and `--cancel`.
    ann.write("app.drip", &script(5));
    let future = drip_server::format_offset(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs()
            + 7200,
        330,
    );
    let local_input = future.strip_suffix(" +05:30").unwrap();
    let out = ann
        .command(&[
            "release",
            "app.drip",
            "AndroidManifest.xml",
            "--send",
            "--yes",
            "--share",
            "10, 100 after 6h",
            "--at",
            local_input,
            "--steps",
            "mon-fri 9-17",
        ])
        .env("TZ", "IST-5:30")
        .output()
        .unwrap();
    let text = String::from_utf8(out.stdout).unwrap() + &String::from_utf8(out.stderr).unwrap();
    assert!(out.status.success(), "{text}");
    assert!(
        text.contains("+05:30 (")
            && text.contains("UTC)")
            && text.contains("steps mon-fri 9-17 +05:30"),
        "{text}"
    );
    assert_eq!(place.phones(&ann, "main", "list"), Some(4));
    assert_eq!(place.phones(&ann, "main", "next"), None);
    // Cancel takes it back before it begins.
    let (ok, text) = ann.drip(&["channel", "app.drip", "main", "--cancel", "--yes"]);
    assert!(ok && text.contains("hadn't begun yet"), "{text}");
    // `--new --for` and `--steps`: omitting them on a later `--new` preserves them; `--for all` / `--steps any` removes them.
    let (ok, text) = ann.drip(&[
        "channel",
        "app.drip",
        "main",
        "--new",
        "--for",
        "android 12..",
        "--steps",
        "mon-fri 9-17 UTC",
        "--yes",
    ]);
    assert!(
        ok && text.contains("Android 12 or later") && text.contains("steps mon-fri 9-17 UTC"),
        "{text}"
    );
    let (ok, text) = ann.drip(&[
        "channel", "app.drip", "main", "--new", "--share", "25", "--yes",
    ]);
    assert!(
        ok && text.contains("Android 12 or later") && text.contains("steps mon-fri 9-17 UTC"),
        "{text}"
    );
    let (ok, text) = ann.drip(&[
        "channel", "app.drip", "main", "--new", "--share", "100", "--for", "all", "--steps", "any",
        "--yes",
    ]);
    assert!(
        ok && text.contains("removes the rule") && text.contains("removes the step hours"),
        "{text}"
    );

    // Unreadable TZ prints explicit notice instead of silently using UTC, AND a second `--at` / rollback warns about replaced waiting release.
    let future2 = drip_server::format_offset(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs()
            + 10_800,
        0,
    );
    let future2_no_utc = future2.strip_suffix(" UTC").unwrap();
    ann.write("app.drip", &script(6));
    let out = ann
        .command(&[
            "release",
            "app.drip",
            "AndroidManifest.xml",
            "--send",
            "--yes",
            "--at",
            future2_no_utc,
        ])
        .env("TZ", "Not/AZone")
        .output()
        .unwrap();
    let text = String::from_utf8(out.stdout).unwrap() + &String::from_utf8(out.stderr).unwrap();
    assert!(out.status.success(), "{text}");
    assert!(
        text.contains("Your time zone can't be read, so this is UTC"),
        "{text}"
    );
    // Second `--at` release names the waiting release it replaces!
    ann.write("app.drip", &script(7));
    let (ok, text) = ann.drip(&[
        "release",
        "app.drip",
        "AndroidManifest.xml",
        "--send",
        "--yes",
        "--at",
        &future2,
    ]);
    assert!(ok && text.contains("replaces waiting release 6"), "{text}");
    // Rollback names the waiting release it clears!
    let (ok, text) = ann.drip(&[
        "rollback",
        "app.drip",
        "AndroidManifest.xml",
        "--send",
        "--yes",
        "--to",
        "1.0",
    ]);
    assert!(ok && text.contains("also takes back release 7"), "{text}");
}

fn post_counts(place: &Place, body: &str) -> u16 {
    use std::io::{Read, Write};
    let address = place.address();
    let address = address.strip_prefix("http://").unwrap();
    let mut stream = std::net::TcpStream::connect(address).unwrap();
    write!(
        stream,
        "POST /ext/counts/{APP} HTTP/1.1\r\nHost: localhost\r\nContent-Type: text/plain\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        body.len(),
        body
    )
    .unwrap();
    let mut reply = String::new();
    stream.read_to_string(&mut reply).unwrap();
    reply.split_whitespace().nth(1).unwrap().parse().unwrap()
}

#[test]
fn counts_reads_the_sample_counts_part_and_keeps_its_words() {
    let place = Place::sample(
        "counts",
        &[&drip_server_sample::logins, &drip_server_sample::counts],
    );
    let ann = place.with_login("Ann");
    ann.good(SEND);
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    let day = &drip_release::when(now)[..10];
    let body = format!(
        "drip counts 1\nmsg 0000000000000001\napp {APP}\nrelease 1\nchannel main\nday {day}\nid {:032x}\nid_source random\nstarts 4\nbad 1\nbug_starts 1\ncrashes 0\ncut 1\nmem_warn 1\nmem_over 1\nmem_lower 2\nmem_peak 32 2\nbug 1 Memory 3:7 0:2\n",
        1
    );
    assert_eq!(post_counts(&place, &body), 200);
    let text = ann.good("counts app.drip");
    assert!(text.contains("Days (UTC)"), "{text}");
    assert!(
        text.contains(&format!("{day}: 1 phone, 4 starts")),
        "{text}"
    );
    assert!(text.contains("Months (UTC)"), "{text}");
    assert!(
        text.contains("Release 1\n  1 phone on the last day (100%, 1 in all)"),
        "{text}"
    );
    assert!(text.contains("  4 starts"), "{text}");
    assert!(
        text.contains("  1 bad, 1 with bugs, 0 crashes, 0 late crashes, 1 cut, 0 undone"),
        "{text}"
    );
    assert!(
        text.contains("  1 of 4 starts over the warning, 1 stopped, 2 lowered"),
        "{text}"
    );
    assert!(
        text.contains("Peak bands (MB) under 32 / 64 / 96 / 128 / higher — 2 / 0 / 0 / 0 / 0"),
        "{text}"
    );
    assert!(text.contains("Id sources — 0 keystore, 1 random"), "{text}");
    assert!(
        text.contains("  1 starts — drip bug app.lines \"Memory 3:7 0:2\""),
        "{text}"
    );
    assert!(text.contains("These are reporting phones"), "{text}");

    let (ok, out, err) = ann.drip_split(&["counts", "app.drip", "--json"]);
    assert!(ok, "{err}");
    assert_eq!(err, "");
    let value = json_object(&out);
    assert_eq!(as_text(field(&value, "app")), APP);
    assert_eq!(as_array(field(&value, "counts")).len(), 1);
    assert_eq!(
        as_number(field(&as_array(field(&value, "releases"))[0], "share")),
        100
    );
    assert_eq!(
        as_number(field(&as_array(field(&value, "days"))[0], "phones")),
        1
    );

    std::fs::remove_file(ann.0.join(".keys/login")).unwrap();
    assert!(
        ann.bad("counts app.drip").contains("This needs a login of"),
        "{:?}",
        ann.bad("counts app.drip")
    );
}

#[test]
fn counts_says_plainly_when_the_server_has_no_counts_part() {
    let place = Place::sample("no-counts", &[&drip_server_sample::logins]);
    let ann = place.with_login("Ann");
    ann.good(SEND);
    let text = ann.bad("counts app.drip");
    assert!(text.contains("takes no counts"), "{text}");
    let (ok, out, _) = ann.drip_split(&["counts", "app.drip", "--json"]);
    assert!(!ok);
    assert!(out.contains(r#""good":false"#), "{out}");
}

fn with_switches(place: &OldPlace) -> Project {
    let p = place.with_login("Ann");
    p.write(
        "plugins/switches.drip",
        include_str!("../../../plugins/switches.drip"),
    );
    let from = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/switches_android");
    let to = p.0.join("plugins/switches_android");
    assert!(
        Command::new("cp")
            .arg("-R")
            .arg(from)
            .arg(to)
            .status()
            .unwrap()
            .success()
    );
    p.write("app.drip",r#"
use switches
use switches.of(Flags) as flags
use switches.live(Alerts) as alerts
enum SortBy { Recent, Nearest }
type Flags { new_list: bool = false, rows: int = 12, scale: num = 1.0, heading: text = "Stops", order: SortBy = .Recent }
type Alerts { paused: bool = false }
fn main() { if flags.new_list() { return } }
"#);
    p.good("release app.drip AndroidManifest.xml --yes");
    place.start(&p);
    p
}

#[test]
fn switches_from_the_command_line() {
    let place = OldPlace::new("switch-cli");
    let ann = with_switches(&place);
    let list = ann.good("switch app.drip");
    for word in [
        "new_list",
        "default off",
        "release 1",
        "Nearest",
        "Recent",
        "live",
        "Stops",
    ] {
        assert!(list.contains(word), "{word}: {list}");
    }
    for (args, want) in [
        ("new_lsit on", "new_list"),
        ("order Neerest", "Nearest"),
        ("new_list one", "on"),
        ("rows 2.5", "int"),
        ("scale NaN", "num"),
    ] {
        assert!(
            ann.bad(&format!("switch app.drip {args} --yes"))
                .contains(want)
        );
    }
    let no = ann.bad("switch app.drip new_list on");
    assert!(no.contains("After this") && no.contains("--yes"), "{no}");
    let (ok, msg) = ann.drip(&[
        "switch",
        "app.drip",
        "new_list",
        "on",
        "--share",
        "10, 50 after 1h",
        "--for",
        "android 12..",
        "--steps",
        "mon-fri 9-17 UTC",
        "--yes",
    ]);
    assert!(ok, "{msg}");
    ann.good("switch app.drip new_list --share 20 --yes");
    let list = ann.good("switch app.drip --json");
    for part in [
        r#""name":"new_list""#,
        r#""share":20"#,
        r#""rule":"android 12..""#,
        "mon-fri",
        "Nearest",
    ] {
        assert!(list.contains(part), "{part}: {list}");
    }
    ann.good("switch app.drip rows -1 --yes");
    ann.good("switch app.drip order .Nearest --yes");
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    let at = drip_release::when(now + 3600);
    let (ok, json) = ann.drip(&[
        "switch", "app.drip", "new_list", "off", "--at", &at, "--yes", "--json",
    ]);
    assert!(
        ok && json.contains(r#""waiting":{"kind":"bool","value":false"#),
        "{json}"
    );
    let refused = ann.bad("switch app.drip new_list --cancel --json");
    assert!(refused.contains("--yes") && refused.contains(r#""good":false"#));
    let cancelled = ann.good("switch app.drip new_list --cancel --yes --json");
    assert!(cancelled.contains(r#""waiting":null"#));
    let wrong = ann.bad("switch app.drip new_lsit --stop --yes --json");
    assert!(wrong.contains(r#""good":false"#) && wrong.contains("new_list"));
    ann.good("switch app.drip new_list --stop --yes");
}

#[test]
fn a_release_to_the_public_switch_file() {
    use drip_engine::release::Facts;

    let place = OldPlace::new("switch-wire");
    let ann = with_switches(&place);
    let get = || {
        let out = Command::new("curl")
            .args([
                "--silent",
                "--show-error",
                "--fail",
                "-H",
                "Accept-Encoding: identity",
                "-A",
                "drip",
            ])
            .arg(format!("{}/ext/switches/{APP}", place.address()))
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        out.stdout
    };
    assert_eq!(get(), b"DSW1\0\0");
    ann.good("switch app.drip scale 1.25 --yes");
    ann.good("switch app.drip rows -7 --yes");
    ann.good("switch app.drip heading 港 --yes");
    ann.good("switch app.drip order Nearest --yes");
    let (ok, msg) = ann.drip(&[
        "switch",
        "app.drip",
        "new_list",
        "on",
        "--share",
        "10",
        "--for",
        "android 12..",
        "--yes",
    ]);
    assert!(ok, "{msg}");

    // Read independently of the server encoder. Snapshot.kt reads a short name,
    // share and rule, then a kind and a little-endian length for exactly one value.
    let file = get();
    assert!(file.len() <= 65536);
    let mut rest = file.strip_prefix(b"DSW1\x05\0").unwrap();
    for (field, kind, expected) in [
        ("heading", 4, "港".as_bytes()),
        ("new_list", 1, &[1][..]),
        ("order", 5, &b"\x0aapp.SortBy\x07Nearest"[..]),
        ("rows", 2, &(-7i64).to_le_bytes()[..]),
        ("scale", 3, &1.25f64.to_le_bytes()[..]),
    ] {
        let (len, body) = rest.split_first().unwrap();
        let (name, body) = body.split_at(usize::from(*len));
        assert_eq!(name, field.as_bytes());
        let (share, rule, body) = decode_next(body).unwrap();
        if field == "new_list" {
            assert_eq!(share, 10);
            let fits = |android| {
                rule.fits(&Facts {
                    android,
                    ..Facts::default()
                })
            };
            assert!(fits(12) && !fits(11));
        } else {
            assert!(share == 100 && rule.is_empty());
        }
        assert_eq!(body[0], kind);
        let n = u16::from_le_bytes([body[1], body[2]]);
        let (value, tail) = body[3..].split_at(usize::from(n));
        assert_eq!(value, expected);
        rest = tail;
    }
    assert!(rest.is_empty());
}

#[test]
fn sending_next_build_after_removing_the_only_build_succeeds() {
    let place = Place::new("build-removed");
    let ann = place.with_login("Ann");
    let first = ann.good(SEND);
    assert!(first.contains("Release 1, version 1.0\n"), "{first}");

    ann.write("app.drip", &script(2));
    let ota = ann.good(SEND);
    assert!(ota.contains("Release 2, version 1.1\n"), "{ota}");

    // Remove the only build from `release/builds`, as advised when nobody uses it any more.
    std::fs::remove_file(ann.0.join("release/builds/1.list")).unwrap();
    std::fs::remove_file(ann.0.join("release/builds/1.native")).unwrap();

    // Next store build gets build 2 (version 2.0) and the server accepts it.
    let next = ann.good(SEND);
    assert!(next.contains("Release 3, version 2.0\n"), "{next}");
    assert!(next.contains("The store needs build 2:\n"), "{next}");
    assert!(next.contains("Sent release 3, version 2.0\n"), "{next}");
    assert!(ann.0.join("release/builds/2.list").exists());
    assert_eq!(ann.read("release/app/version"), b"2.0");

    // `--send` with a missing optional env asks exactly once ("Send it?"), never twice.
    ann.write("app.drip", &format!("env OPT: text?\n{}", script(3)));
    let script_py = r#"
import os, pty, select, subprocess, sys
cwd, feed, exe = sys.argv[1], sys.argv[2].encode(), sys.argv[3:]
master, slave = pty.openpty()
env = dict(os.environ, GIT_CEILING_DIRECTORIES=os.path.dirname(cwd), DRIP_NAME="Ann", NO_COLOR="1")
env.pop("DRIP_LOGIN", None)
proc = subprocess.Popen(exe, cwd=cwd, stdin=slave, stdout=slave, stderr=slave, env=env, close_fds=True)
os.close(slave)
out = bytearray()
sent = False
while True:
    r, _, _ = select.select([master], [], [], 0.05)
    if r:
        try:
            chunk = os.read(master, 4096)
        except OSError:
            break
        if not chunk:
            break
        out.extend(chunk)
        if not sent and b"Type `yes`:" in out:
            os.write(master, feed)
            sent = True
    elif proc.poll() is not None:
        break
os.close(master)
sys.stdout.buffer.write(out)
sys.exit(proc.wait())
"#;
    let out = Command::new("python3")
        .arg("-c")
        .arg(script_py)
        .arg(&ann.0)
        .arg("yes\n")
        .arg(env!("CARGO_BIN_EXE_drip"))
        .args(["release", "app.drip", "AndroidManifest.xml", "--send"])
        .output()
        .unwrap();
    let said =
        String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{said}");
    assert_eq!(said.matches("Type `yes`:").count(), 1, "{said}");
    assert!(said.contains("Send it? Type `yes`:"), "{said}");
    assert!(!said.contains("Sign and write"), "{said}");
    assert!(said.contains("Sent release 4, version 2.1"), "{said}");
}

#[test]
fn releases_of_an_older_format_sync_between_developers() {
    let place = Place::new("older-format-sync");
    let ann = place.with_login("Ann");
    ann.good("release app.drip AndroidManifest.xml --yes");

    // As if build 1 came from an older Drip.
    let now = List::decode(&ann.read("release/builds/1.list")).unwrap();
    let old_short = now.short_name();
    let mut old = now.clone();
    old.features
        .retain(|f, _| !matches!(f.kind, Kind::Code | Kind::Engine));
    old.features.insert(
        Feature {
            kind: Kind::Code,
            name: "17".into(),
        },
        Look::empty(),
    );
    let short = old.short_name();
    old.made_for = short.clone();
    let old_bytes = old.encode().unwrap();

    let mut old_sent =
        List::decode(&ann.read(&format!("release/sent/1-{old_short}.list"))).unwrap();
    old_sent
        .features
        .retain(|f, _| !matches!(f.kind, Kind::Code | Kind::Engine));
    old_sent.features.insert(
        Feature {
            kind: Kind::Code,
            name: "17".into(),
        },
        Look::empty(),
    );
    old_sent.made_for = short.clone();
    let sent_bytes = old_sent.encode().unwrap();
    let _ = std::fs::remove_file(ann.0.join(format!("release/sent/1-{old_short}.list")));
    std::fs::write(ann.0.join("release/builds/1.list"), &old_bytes).unwrap();
    std::fs::write(ann.0.join("release/app/release.list"), &old_bytes).unwrap();
    std::fs::write(
        ann.0.join(format!("release/sent/1-{short}.list")),
        &sent_bytes,
    )
    .unwrap();

    // Ann sends release 1  and creates + sends release 2 for build 2.
    ann.write("app.drip", &script(2));
    let sent = ann.good(SEND);
    assert!(
        sent.contains("Release 2, version 2.0")
            && sent.contains("an older Drip is inside, so only a new app from the store helps")
            && sent.contains("Sent release 2, version 2.0"),
        "{sent}"
    );

    // Ben (fresh checkout with same keys) syncs both releases and keeps the very bytes.
    let ben = place.with_login("Ben");
    std::fs::copy(
        ann.0.join(".keys/release.der"),
        ben.0.join(".keys/release.der"),
    )
    .unwrap();
    std::fs::copy(
        ann.0.join(".keys/release.pem"),
        ben.0.join(".keys/release.pem"),
    )
    .unwrap();
    std::fs::copy(
        ann.0.join(".keys/second.der"),
        ben.0.join(".keys/second.der"),
    )
    .unwrap();
    let synced = ben.good(SYNC);
    assert!(
        synced.contains("Gets release 1, version 1.0")
            && synced.contains("Gets release 2, version 2.0"),
        "{synced}"
    );
    assert_eq!(ben.read("release/builds/1.list"), old_bytes);
    assert_eq!(
        ben.read(&format!("release/sent/1-{short}.list")),
        sent_bytes
    );

    // A second `drip sync` sees identical SHA-256 hashes for both.
    let again = ben.good(SYNC);
    assert!(again.contains("Everything is here and there"), "{again}");
}

#[test]
fn sync_handles_pruned_old_modules_without_failing() {
    let place = Place::new("sync-pruned");
    let ann = place.with_login("Ann");
    ann.good(SEND);
    for number in 2..=5 {
        ann.write("app.drip", &script(number));
        ann.good(SEND);
    }

    let store_files = place.folder.join("home/store/files");
    let count_files = || {
        let mut plain = 0usize;
        let mut packed = 0usize;
        for entry in std::fs::read_dir(&store_files).unwrap() {
            let name = entry.unwrap().file_name().to_string_lossy().into_owned();
            if name.ends_with(".gz") {
                packed += 1;
            } else {
                plain += 1;
            }
        }
        (plain, packed)
    };
    assert_eq!(count_files(), (5, 5));
    // Releases 2 and 3 are no longer needed by any live channel or build, so prune removes their modules.
    let module = |number: u64| {
        let sent = std::fs::read_dir(ann.0.join("release/sent"))
            .unwrap()
            .filter_map(|entry| {
                let path = entry.unwrap().path();
                let name = path.file_name()?.to_string_lossy().into_owned();
                (name.starts_with(&format!("{number}-")) && name.ends_with(".list")).then_some(path)
            })
            .next()
            .unwrap();
        let list = List::decode(&std::fs::read(&sent).unwrap()).unwrap();
        list.files[0].name
    };
    for number in [2, 3] {
        let name = module(number);
        std::fs::remove_file(store_files.join(name.to_string())).unwrap();
        std::fs::remove_file(store_files.join(format!("{name}.gz"))).unwrap();
    }
    assert_eq!(count_files(), (3, 3));

    // Ann (who still has all 5 modules locally) runs `drip sync`: succeeds and does NOT bring back pruned modules.
    let text = ann.good(SYNC);
    assert_eq!(text, "Everything is here and there\n");
    assert_eq!(count_files(), (3, 3));

    // Ben (fresh clone with keys, no local releases) runs `drip sync`: succeeds and skips the 2 pruned modules.
    let ben = place.with_login("Ben");
    std::fs::copy(
        ann.0.join(".keys/release.der"),
        ben.0.join(".keys/release.der"),
    )
    .unwrap();
    std::fs::copy(
        ann.0.join(".keys/release.pem"),
        ben.0.join(".keys/release.pem"),
    )
    .unwrap();
    std::fs::copy(
        ann.0.join(".keys/second.der"),
        ben.0.join(".keys/second.der"),
    )
    .unwrap();
    let synced = ben.good(SYNC);
    assert!(
        synced.contains("Skipped 2 pruned old modules\n"),
        "{synced}"
    );
    assert_eq!(count_files(), (3, 3));

    // Ben running `drip sync` again also succeeds cleanly.
    let again = ben.good(SYNC);
    assert!(again.contains("Skipped 2 pruned old modules\n"), "{again}");

    // Ann running `drip sync --restore` uploads the 2 pruned modules back to the server.
    let restored = plain(&ann.good(&format!("{SYNC} --restore")), &place);
    assert_eq!(restored, "SERVER had lost 2 files, and has them again\n");
    assert_eq!(count_files(), (5, 5));
}

#[test]
fn rollback_to_app_sends_syncs_and_shows_in_channel() {
    let place = Place::new("to-app-server");
    let ann = place.with_login("Ann");
    ann.write("app.drip", &script(1));
    ann.good(SEND);
    ann.write("app.drip", &script(2));
    ann.good(SEND);

    let store_files = place.folder.join("home/store/files");
    let files_before = std::fs::read_dir(&store_files).unwrap().count();
    let sent = ann.good("rollback app.drip AndroidManifest.xml --to-app --send --yes --data {}");
    assert!(sent.contains("Sent release 3, version 1.2"), "{sent}");
    // Zero new module files uploaded to `files/`.
    assert_eq!(
        std::fs::read_dir(&store_files).unwrap().count(),
        files_before
    );
    assert_eq!(
        ann.read("release/sent/3.about"),
        b"version 1.2\nback to app\n"
    );

    let ch = ann.good("channel app.drip");
    assert!(
        ch.contains("main has release 3, version 1.2 for all phones"),
        "{ch}"
    );

    // Ben (fresh clone with keys) syncs and gets release 3 with `back to app` in `.about`.
    let ben = place.with_login("Ben");
    std::fs::copy(
        ann.0.join(".keys/release.der"),
        ben.0.join(".keys/release.der"),
    )
    .unwrap();
    std::fs::copy(
        ann.0.join(".keys/release.pem"),
        ben.0.join(".keys/release.pem"),
    )
    .unwrap();
    std::fs::copy(
        ann.0.join(".keys/second.der"),
        ben.0.join(".keys/second.der"),
    )
    .unwrap();
    let synced = ben.good(SYNC);
    assert!(synced.contains("Gets release 3, version 1.2"), "{synced}");
    assert_eq!(
        ben.read("release/sent/3.about"),
        b"version 1.2\nback to app\n"
    );
    assert_eq!(ben.good(SYNC), "Everything is here and there\n");
}

#[test]
fn a_preview_brings_its_own_picture_and_main_does_not_get_it() {
    let place = Place::new("preview-air");
    let ann = place.with_login("Ann");
    let picture = |seed: u8| {
        let mut bytes = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
        bytes.extend([0, 0, 1, 64, 0, 0, 0, 180, 8, 6, 0, 0, 0, seed]);
        bytes
    };
    let hash = |bytes: &[u8]| drip_engine::release::sha256(bytes).to_string();
    let (first, second) = (picture(1), picture(2));
    std::fs::create_dir_all(ann.0.join("pictures")).unwrap();
    std::fs::write(ann.0.join("pictures/hero.png"), &first).unwrap();
    ann.write("release/air_assets", "pictures/hero.png\n");
    ann.write(
        "app.drip",
        "screen Home() { image(picture(\"hero.png\")) }\nfn main() { open(Home()) }\n",
    );
    ann.good(SEND);
    let store = place.folder.join("home/store/files");
    assert_eq!(std::fs::read(store.join(hash(&first))).unwrap(), first);

    // Only the picture is another one.
    std::fs::write(ann.0.join("pictures/hero.png"), &second).unwrap();
    let out = ann.good("preview app.drip AndroidManifest.xml new-hero --ttl 7d --yes");
    assert!(out.contains("Sent release 2, version 1.1"), "{out}");
    assert_eq!(std::fs::read(store.join(hash(&second))).unwrap(), second);
    let names = |number: u64| -> Vec<String> {
        let sent = std::fs::read_dir(ann.0.join("release/sent")).unwrap();
        let paths = sent.map(|it| it.unwrap().path());
        let lists = paths.filter(|it| {
            let name = it.file_name().unwrap().to_string_lossy();
            name.starts_with(&format!("{number}-")) && name.ends_with(".list")
        });
        lists
            .flat_map(|it| {
                let list = List::decode(&std::fs::read(it).unwrap()).unwrap();
                list.air_assets.into_values().map(|it| it.name.to_string())
            })
            .collect()
    };
    assert_eq!(names(2), [hash(&second)]);
    let channels = ann.good("channel app.drip");
    assert!(
        channels.contains("main has release 1, version 1.0 for all phones"),
        "{channels}"
    );
}

#[test]
fn preview_end_to_end_isolation_saved_guard_group_rule_and_sync() {
    let place = Place::new("preview-e2e");
    let ann = place.with_login("Ann");
    ann.write(
        "app.drip",
        "saved count: int = 0\nscreen Home() { text(\"v1 {count}\") }\nfn main() { open(Home()) }\n",
    );
    ann.good(SEND);

    // 1. `drip preview` stops on a new saved value unless `--allow-saved`.
    ann.write(
        "app.drip",
        "saved count: int = 0\nsaved draft: text = \"\"\nscreen Home() { text(\"v2 {count} {draft}\") }\nfn main() { open(Home()) }\n",
    );
    let stopped = ann.bad("preview app.drip AndroidManifest.xml login-fix --ttl 7d --yes");
    assert!(
        stopped.contains("A preview can't change saved values")
            && stopped.contains("app.draft")
            && stopped.contains("--allow-saved"),
        "{stopped}"
    );

    // 2. Normal preview without saved changes succeeds, prints link + QR + after-end note.
    ann.write(
        "app.drip",
        "saved count: int = 0\nscreen Home() { text(\"preview {count}\") }\nfn main() { open(Home()) }\n",
    );
    let out = ann.good("preview app.drip AndroidManifest.xml login-fix --ttl 7d --yes");
    assert!(out.contains("Sent release 2, version 1.1"), "{out}");
    assert!(out.contains("Link: http://127.0.0.1:"), "{out}");
    assert!(out.contains("/ext/preview/in.example/login-fix"), "{out}");
    assert!(
        out.contains('█') || out.contains('▀') || out.contains('▄'),
        "{out}"
    );
    assert!(
        out.contains("on their next look and go back to what they had before it"),
        "{out}"
    );
    assert_eq!(
        ann.read("release/sent/2.about"),
        b"version 1.1\npreview login-fix\n"
    );

    // 3. `drip release --diff` compares against release 1 (not preview 2), and `--inside` leaves
    // release 1 in `release/app` (never puts preview 2 into `release/app`).
    let diff = ann.good("release app.drip AndroidManifest.xml --diff");
    assert!(diff.contains("vs release 1, version 1.0"), "{diff}");
    let inside = ann.good("release app.drip AndroidManifest.xml --inside --try");
    assert!(!inside.contains("would get release 2"), "{inside}");

    // 4. `drip rollback --to 1.1` (version of preview 2) is refused with a clear sentence.
    let bad_back = ann.bad("rollback app.drip AndroidManifest.xml --to 1.1 --yes");
    assert!(
        bad_back.contains("preview") && bad_back.contains("login-fix"),
        "{bad_back}"
    );

    // 5. `drip release --send` with the EXACT SAME code as preview 2 still ships release 3 to `main`!
    let main_rel = ann.good(SEND);
    assert!(
        main_rel.contains("Sent release 3, version 1.2"),
        "{main_rel}"
    );

    // 6. `--allow-saved` lets a saved change through with a warning, and later `drip release` is checked against it.
    ann.write(
        "app.drip",
        "saved count: int = 0\nsaved draft: text = \"\"\nscreen Home() { text(\"p4 {count} {draft}\") }\nfn main() { open(Home()) }\n",
    );
    let allowed =
        ann.good("preview app.drip AndroidManifest.xml saved-exp --ttl 1h --allow-saved --yes");
    assert!(allowed.contains("Sent release 4, version 1.3"), "{allowed}");
    // Now trying to ship a release that drops `draft` without `release/gone` fails because later releases are checked against preview 4.
    ann.write(
        "app.drip",
        "saved count: int = 0\nscreen Home() { text(\"v5 {count}\") }\nfn main() { open(Home()) }\n",
    );
    let lost_err = ann.bad("release app.drip AndroidManifest.xml --try");
    assert!(lost_err.contains("app.draft"), "{lost_err}");

    // 7. `drip channel` shows previews apart from channels, supports `--for "language hi"`, `--ttl`, and `--end`.
    let ch = ann.good("channel app.drip");
    assert!(ch.contains("Previews:\n"), "{ch}");
    assert!(ch.contains("preview/login-fix"), "{ch}");
    assert!(ch.contains("preview/saved-exp"), "{ch}");
    // `--for "language hi"` works on regular channels too.
    ann.write(
        "app.drip",
        "saved count: int = 0\nsaved draft: text = \"\"\nscreen Home() { text(\"v5 {count} {draft}\") }\nfn main() { open(Home()) }\n",
    );
    let (ok, ruled) = ann.drip(&[
        "release",
        "app.drip",
        "AndroidManifest.xml",
        "--send",
        "--yes",
        "--share",
        "100",
        "--for",
        "language hi",
    ]);
    assert!(ok, "{ruled}");
    assert!(ruled.contains("Sent release 5, version 1.4"), "{ruled}");
    let ch_ruled = ann.good("channel app.drip");
    assert!(ch_ruled.contains("language hi"), "{ch_ruled}");

    // `--for "language hi"` works on another channel (`beta`) too.
    ann.good("channel app.drip beta --add --yes");
    let (ok, beta_ruled) = ann.drip(&[
        "channel",
        "app.drip",
        "beta",
        "1.4",
        "--share",
        "100",
        "--for",
        "language hi",
        "--yes",
    ]);
    assert!(ok, "{beta_ruled}");
    let ch_beta = ann.good("channel app.drip");
    assert!(
        ch_beta.contains("beta") && ch_beta.contains("language hi"),
        "{ch_beta}"
    );

    // Extend and end preview via `drip channel`.
    let ext = ann.good("channel app.drip preview/login-fix --ttl 30d --yes");
    assert!(ext.contains("Done"), "{ext}");
    let ended = ann.good("channel app.drip preview/login-fix --end --yes");
    assert!(ended.contains("Done"), "{ended}");
    let ch_after = ann.good("channel app.drip");
    assert!(!ch_after.contains("  preview/login-fix "), "{ch_after}");

    // 8. `drip sync` fetches previews with `preview <slug>` in `.about`.
    let ben = place.with_login("Ben");
    std::fs::copy(
        ann.0.join(".keys/release.der"),
        ben.0.join(".keys/release.der"),
    )
    .unwrap();
    std::fs::copy(
        ann.0.join(".keys/release.pem"),
        ben.0.join(".keys/release.pem"),
    )
    .unwrap();
    std::fs::copy(
        ann.0.join(".keys/second.der"),
        ben.0.join(".keys/second.der"),
    )
    .unwrap();
    let synced = ben.good(SYNC);
    assert!(synced.contains("Gets release 2, version 1.1"), "{synced}");
    assert_eq!(
        ben.read("release/sent/2.about"),
        b"version 1.1\npreview login-fix\n"
    );
    assert_eq!(ben.good(SYNC), "Everything is here and there\n");
}

#[test]
fn air_assets_send_sync_give_back_and_server_check() {
    let place = Place::new("air-assets-server");
    let ann = place.with_login("Ann");
    let png = |w: u32, h: u32, tag: u8| {
        let mut out = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
        out.extend(w.to_be_bytes());
        out.extend(h.to_be_bytes());
        out.extend([8, 2, 0, 0, 0, 0, 0, 0, tag]);
        out
    };
    let hero1 = png(320, 240, 1);
    let hero2 = png(640, 480, 2);
    let h1 = drip_engine::release::sha256(&hero1);
    let h2 = drip_engine::release::sha256(&hero2);

    std::fs::create_dir_all(ann.0.join("pictures")).unwrap();
    std::fs::write(ann.0.join("pictures/hero.png"), &hero1).unwrap();
    ann.write("release/air_assets", "pictures/hero.png\n");
    ann.write(
        "app.drip",
        "screen Home() {\n  image(picture(\"hero.png\"), about: \"Hero\")\n}\nfn main() { open(Home()) }\n",
    );
    let sent1 = ann.good(SEND);
    assert!(sent1.contains("Sent release 1, version 1.0"), "{sent1}");
    assert!(
        place
            .folder
            .join(format!("home/store/files/{h1}"))
            .is_file()
    );

    // Update the picture only: ships OTA without a store build!
    std::fs::write(ann.0.join("pictures/hero.png"), &hero2).unwrap();
    let sent2 = ann.good(SEND);
    assert!(sent2.contains("Sent release 2, version 1.1"), "{sent2}");
    assert!(
        place
            .folder
            .join(format!("home/store/files/{h2}"))
            .is_file()
    );

    // Ben (fresh checkout) syncs and receives BOTH pictures plain (and no `.gz` written by sync for them).
    let ben = place.with_login("Ben");
    std::fs::copy(
        ann.0.join(".keys/release.der"),
        ben.0.join(".keys/release.der"),
    )
    .unwrap();
    std::fs::copy(
        ann.0.join(".keys/release.pem"),
        ben.0.join(".keys/release.pem"),
    )
    .unwrap();
    std::fs::copy(
        ann.0.join(".keys/second.der"),
        ben.0.join(".keys/second.der"),
    )
    .unwrap();
    let synced = ben.good(SYNC);
    assert!(synced.contains("Gets release 2, version 1.1"), "{synced}");
    assert_eq!(
        std::fs::read(ben.0.join(format!("release/server/files/{h1}"))).unwrap(),
        hero1
    );
    assert_eq!(
        std::fs::read(ben.0.join(format!("release/server/files/{h2}"))).unwrap(),
        hero2
    );
    assert!(!ben.0.join(format!("release/server/files/{h2}.gz")).exists());

    // Delete live air_asset from the server store -> `drip sync` gives it back to the server!
    let home = place.folder.join("home");
    let server_h2 = home.join(format!("store/files/{h2}"));
    std::fs::remove_file(&server_h2).unwrap();
    let restored = ben.good(SYNC);
    assert!(
        restored.contains("had lost 1 files, and has them again"),
        "{restored}"
    );
    assert_eq!(std::fs::read(&server_h2).unwrap(), hero2);
}

#[test]
fn sync_and_the_server_make_the_same_patches_into_and_out_of_a_preview() {
    let place = Place::new("patches");
    let ann = place.with_login("Ann");
    let source = |number| {
        format!("screen Home() {{ text(\"Page {number}\") }}\nfn main() {{ open(Home()) }}\n")
    };
    ann.write("app.drip", &source(1));
    ann.good(SEND);
    let ben = ann.copy("Ben");
    ann.write("app.drip", &source(2));
    ann.good(SEND);
    ann.write("app.drip", &source(3));
    ann.good("preview app.drip AndroidManifest.xml try-page --ttl 7d --yes");
    ann.write("app.drip", &source(4));
    ann.good(SEND);
    ben.good(SYNC);
    let server = files(&place.folder.join("home/store/patches"));
    let here = files(&ann.0.join("release/server/patches"));
    assert_eq!(server, here);
    assert_eq!(files(&ben.0.join("release/server/patches")), here);
    let name = |number| {
        let list = files(&ann.0.join("release/sent"))
            .into_iter()
            .find(|(path, _)| path.starts_with(&format!("{number}-")) && path.ends_with(".list"))
            .unwrap()
            .1;
        List::decode(&list).unwrap().files[0].name
    };
    for (from, to) in [(1, 2), (2, 3), (3, 4), (2, 4), (1, 4)] {
        let path = format!("{}/{}", name(from), name(to));
        assert!(server.contains_key(&path), "missing {from} to {to}");
        assert!(server.contains_key(&format!("{path}.gz")));
    }
    std::fs::remove_dir_all(ben.0.join("release/server/patches")).unwrap();
    ben.good(SYNC);
    assert_eq!(files(&ben.0.join("release/server/patches")), here);
}

#[test]
fn external_sign_cmd_works_across_commands_and_spares_permissions_with_login() {
    let place = Place::new("ext-sign-cmd");
    let ann = place.with_login("Ann");

    // Move private keys outside the project so only `.der` remains in `.keys/`.
    let hsm_first = place.folder.join("hsm-first.pem");
    let hsm_second = place.folder.join("hsm-second.pem");
    std::fs::rename(ann.0.join(".keys/release.pem"), &hsm_first).unwrap();
    std::fs::rename(ann.0.join(".keys/second.pem"), &hsm_second).unwrap();

    let log = place.folder.join("sign.log");
    let cmd = format!(
        "printf '%s:%s:%s\\n' \"$DRIP_SIGN_KIND\" \"$DRIP_SIGN_KEY\" \"$DRIP_SIGN_APP\" >> '{}'; openssl dgst -sha256 -sign '{}'",
        log.display(),
        hsm_first.display()
    );

    // 1. Release 1 (store build + slip) with `--sign-cmd` and `.keys/login`:
    //    login spares `permission` signing, so only `slip` is signed!
    let (ok, out) = ann.drip(&[
        "release",
        "app.drip",
        "AndroidManifest.xml",
        "--send",
        "--yes",
        "--sign-cmd",
        &cmd,
    ]);
    assert!(ok, "{out}");
    let logged = std::fs::read_to_string(&log).unwrap();
    assert_eq!(logged, "slip:first:in.example\n", "{logged}");

    // 2. Release 2 over the air via `--sign-cmd`: signs `list` and `slip`, zero `permission`!
    std::fs::write(&log, "").unwrap();
    ann.write("app.drip", &script(2));
    let (ok, out) = ann.drip(&[
        "release",
        "app.drip",
        "AndroidManifest.xml",
        "--send",
        "--yes",
        "--sign-cmd",
        &cmd,
    ]);
    assert!(ok, "{out}");
    let logged = std::fs::read_to_string(&log).unwrap();
    assert!(logged.contains("list:first:in.example\n"), "{logged}");
    assert!(logged.contains("slip:first:in.example\n"), "{logged}");
    assert!(!logged.contains("permission:"), "{logged}");

    // 3. `preview` and `rollback` both work with `--sign-cmd`.
    ann.write("app.drip", &script(3));
    let (ok, out) = ann.drip(&[
        "preview",
        "app.drip",
        "AndroidManifest.xml",
        "cmd-check",
        "--yes",
        "--sign-cmd",
        &cmd,
    ]);
    assert!(ok, "{out}");
    let (ok, out) = ann.drip(&[
        "rollback",
        "app.drip",
        "AndroidManifest.xml",
        "--send",
        "--yes",
        "--sign-cmd",
        &cmd,
    ]);
    assert!(ok, "{out}");

    // 4. With `.keys/login`, `sync`, `channel`, and `counts` make ZERO signing calls!
    std::fs::write(&log, "").unwrap();
    let (ok, out) = ann.drip(&[
        "sync",
        "app.drip",
        "AndroidManifest.xml",
        "--sign-cmd",
        &cmd,
    ]);
    assert!(ok, "{out}");
    let (ok, out) = ann.drip(&["channel", "app.drip", "--sign-cmd", &cmd]);
    assert!(ok, "{out}");
    assert_eq!(std::fs::read_to_string(&log).unwrap(), "");

    // 5. Without `.keys/login`, reading and sending say how to get one, before signing anything.
    let saved_login = std::fs::read_to_string(ann.0.join(".keys/login")).unwrap();
    std::fs::remove_file(ann.0.join(".keys/login")).unwrap();
    std::fs::write(&log, "").unwrap();
    for args in [
        &[
            "sync",
            "app.drip",
            "AndroidManifest.xml",
            "--sign-cmd",
            &cmd,
        ][..],
        &["channel", "app.drip", "--sign-cmd", &cmd][..],
        &[
            "release",
            "app.drip",
            "AndroidManifest.xml",
            "--send",
            "--yes",
            "--sign-cmd",
            &cmd,
        ][..],
    ] {
        let (ok, out) = ann.drip(args);
        assert!(
            !ok && out.contains("This needs a login of"),
            "{args:?}: {out}"
        );
    }
    assert_eq!(std::fs::read_to_string(&log).unwrap(), "");
    ann.write(".keys/login", &saved_login);

    // 6. Hostile `--sign-cmd` (wrong key, 10 MB output, error with escapes) writes nothing and sends nothing.
    let before_sent: Vec<_> = std::fs::read_dir(ann.0.join("release/sent"))
        .unwrap()
        .collect();
    ann.write("app.drip", &script(4));
    for hostile in [
        format!("openssl dgst -sha256 -sign '{}'", hsm_second.display()),
        "dd if=/dev/zero bs=1048576 count=10 2>/dev/null".into(),
        "printf '\\033[31mbad stick\\033[0m\\007\\n' >&2; exit 2".into(),
    ] {
        let (ok, out) = ann.drip(&[
            "release",
            "app.drip",
            "AndroidManifest.xml",
            "--send",
            "--yes",
            "--sign-cmd",
            &hostile,
        ]);
        assert!(!ok, "{hostile}: {out}");
        assert!(!out.contains('\x1b') && !out.contains('\x07'), "{out:?}");
    }
    let after_sent: Vec<_> = std::fs::read_dir(ann.0.join("release/sent"))
        .unwrap()
        .collect();
    assert_eq!(before_sent.len(), after_sent.len());

    // 7. Key rotation via `--sign-second-cmd` without any local `second.pem`.
    let new_project = place.folder.join("new-first");
    let new_keys = drip_release::Keys::new(&new_project);
    new_keys.make_unprotected().unwrap();
    let new_first_pem = new_project.join(".keys/release.pem");
    std::fs::copy(
        new_project.join(".keys/release.der"),
        ann.0.join(".keys/release.der"),
    )
    .unwrap();
    let new_first_cmd = format!("openssl dgst -sha256 -sign '{}'", new_first_pem.display());
    let second_cmd = format!("openssl dgst -sha256 -sign '{}'", hsm_second.display());
    let (ok, out) = ann.drip(&[
        "release",
        "app.drip",
        "AndroidManifest.xml",
        "--send",
        "--yes",
        "--sign-cmd",
        &new_first_cmd,
        "--sign-second-cmd",
        &second_cmd,
    ]);
    assert!(ok, "{out}");
    assert!(out.contains("Sent release 5"), "{out}");
}

#[test]
fn release_refresh_refuses_rollout_conflicts_and_empty_and_works_without_compiling() {
    let place = Place::new("refresh-e2e");
    let ann = place.with_login("Ann");

    // 1. Refused when nothing was sent yet.
    let (ok, out) = ann.drip(&[
        "release",
        "app.drip",
        "AndroidManifest.xml",
        "--refresh",
        "--yes",
    ]);
    assert!(!ok, "{out}");
    assert!(out.contains("Nothing was released here yet"), "{out}");

    // 2. Refused with flags that change a release (`--weight`, `--share`, `--for`, `--at`, `--inside`, `--diff`).
    for bad_args in [
        vec![
            "release",
            "app.drip",
            "AndroidManifest.xml",
            "--refresh",
            "--weight",
            "important",
        ],
        vec![
            "release",
            "app.drip",
            "AndroidManifest.xml",
            "--refresh",
            "--partial",
        ],
        vec![
            "release",
            "app.drip",
            "AndroidManifest.xml",
            "--refresh",
            "--send",
            "--share",
            "10",
        ],
        vec![
            "release",
            "app.drip",
            "AndroidManifest.xml",
            "--refresh",
            "--send",
            "--for",
            "android 12..",
        ],
        vec![
            "release",
            "app.drip",
            "AndroidManifest.xml",
            "--refresh",
            "--inside",
        ],
        vec![
            "release",
            "app.drip",
            "AndroidManifest.xml",
            "--refresh",
            "--diff",
        ],
    ] {
        let (ok, out) = ann.drip(&bad_args);
        assert!(!ok, "{bad_args:?}: {out}");
    }

    // Ship release 1 (store) and release 2 (OTA at 10% share).
    ann.good(SEND);
    ann.write("app.drip", &script(2));
    let (ok, out) = ann.drip(&[
        "release",
        "app.drip",
        "AndroidManifest.xml",
        "--send",
        "--yes",
        "--share",
        "10",
    ]);
    assert!(ok, "{out}");

    // 3. Refused while a release is on its way (share 10%).
    let (ok, out) = ann.drip(&[
        "release",
        "app.drip",
        "AndroidManifest.xml",
        "--refresh",
        "--send",
        "--yes",
    ]);
    assert!(!ok, "{out}");
    assert!(out.contains("on its way"), "{out}");

    // 4. Refused while a rule is active at 100%.
    let (ok, out) = ann.drip(&[
        "channel",
        "app.drip",
        "main",
        "--share",
        "100",
        "--for",
        "android 12..",
        "--yes",
    ]);
    assert!(ok, "{out}");
    let (ok, out) = ann.drip(&[
        "release",
        "app.drip",
        "AndroidManifest.xml",
        "--refresh",
        "--send",
        "--yes",
    ]);
    assert!(!ok, "{out}");
    assert!(out.contains("on its way"), "{out}");

    // 5. Refused while paused by `--stop`.
    ann.good("channel app.drip main --stop --yes");
    let (ok, out) = ann.drip(&[
        "release",
        "app.drip",
        "AndroidManifest.xml",
        "--refresh",
        "--send",
        "--yes",
    ]);
    assert!(!ok, "{out}");
    assert!(out.contains("paused"), "{out}");

    // 6. Refused while a release is waiting for `--at`.
    ann.good("channel app.drip main 1.1 --share 100 --yes");
    ann.write("app.drip", &script(3));
    let (ok, out) = ann.drip(&[
        "release",
        "app.drip",
        "AndroidManifest.xml",
        "--send",
        "--yes",
        "--at",
        &drip_server::format_offset(
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_secs()
                + 7200,
            0,
        ),
    ]);
    assert!(ok, "{out}");
    let (ok, out) = ann.drip(&[
        "release",
        "app.drip",
        "AndroidManifest.xml",
        "--refresh",
        "--send",
        "--yes",
    ]);
    assert!(!ok, "{out}");
    assert!(out.contains("waiting to begin"), "{out}");

    // Cancel the waiting release so release 2 (version 1.1) is settled at 100%.
    ann.good("channel app.drip main --cancel --yes");
    // Ship release 3 immediately to 100% so release 3 is settled at 100%.
    ann.good("channel app.drip main 1.2 --share 100 --yes");

    // 7. Break `app.drip` with a syntax error: `--refresh` still succeeds without compiling!
    ann.write("app.drip", "this is not valid drip syntax {{{{");
    let (ok, out) = ann.drip(&[
        "release",
        "app.drip",
        "AndroidManifest.xml",
        "--refresh",
        "--try",
    ]);
    assert!(ok, "{out}");
    assert!(out.contains("refreshes release 3"), "{out}");
    assert!(out.contains("only a try"), "{out}");

    let (ok, out) = ann.drip(&[
        "release",
        "app.drip",
        "AndroidManifest.xml",
        "--refresh",
        "--data",
        r#"{"new":"Updated"}"#,
        "--send",
        "--yes",
    ]);
    assert!(ok, "{out}");
    assert!(out.contains(r#"Data: {"new":"Updated"}"#), "{out}");
    assert!(
        ann.good("channel app.drip")
            .contains(r#"{"new":"Updated"}"#)
    );
    assert!(out.contains("Sent release 4, version 1.3"), "{out}");
    assert_eq!(
        ann.read("release/sent/4.about"),
        b"version 1.3\nrefresh of 3\n"
    );

    // 8. `drip sync` brings the refresh to another developer with `refresh of 3` in `.about`.
    let ben = place.with_login("Ben");
    std::fs::copy(
        ann.0.join(".keys/release.der"),
        ben.0.join(".keys/release.der"),
    )
    .unwrap();
    std::fs::copy(
        ann.0.join(".keys/second.der"),
        ben.0.join(".keys/second.der"),
    )
    .unwrap();
    std::fs::remove_file(ben.0.join(".keys/release.pem")).unwrap();
    let synced = ben.good(SYNC);
    assert!(synced.contains("Gets release 4, version 1.3"), "{synced}");
    assert_eq!(
        ben.read("release/sent/4.about"),
        b"version 1.3\nrefresh of 3\n"
    );

    // 9. `@-1` sees through refresh 4 (which refreshed 3) to release 2!
    let (ok, out) = ann.drip(&["rollback", "app.drip", "AndroidManifest.xml", "--try"]);
    assert!(ok, "{out}");
    assert!(out.contains("brings back release 2"), "{out}");

    // 10. `--diff` after refresh compares cleanly against the refreshed release's `.lines`.
    ann.write("app.drip", &script(4));
    let (ok, out) = ann.drip(&["release", "app.drip", "AndroidManifest.xml", "--diff"]);
    assert!(ok, "{out}");
    assert!(out.contains("refresh of release 3"), "{out}");

    // 11. Refresh after `drip rollback --to-app` keeps `to_app = true`!
    let (ok, out) = ann.drip(&[
        "rollback",
        "app.drip",
        "AndroidManifest.xml",
        "--to-app",
        "--send",
        "--yes",
    ]);
    assert!(ok, "{out}");
    let (ok, out) = ann.drip(&[
        "release",
        "app.drip",
        "AndroidManifest.xml",
        "--refresh",
        "--send",
        "--yes",
    ]);
    assert!(ok, "{out}");
    assert!(out.contains("Sent release 6, version 1.5"), "{out}");
    let sent6 = std::fs::read_dir(ann.0.join("release/sent"))
        .unwrap()
        .filter_map(Result::ok)
        .map(|e| e.path())
        .find(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with("6-") && n.ends_with(".list"))
        })
        .unwrap();
    let list6 = drip_engine::release::List::decode(&std::fs::read(sent6).unwrap()).unwrap();
    assert!(list6.to_app);
    assert!(list6.files.is_empty());
    // Rolling back `--to-app` again sees through the refresh of release 5 (`back to app`).
    let (ok, out) = ann.drip(&[
        "rollback",
        "app.drip",
        "AndroidManifest.xml",
        "--to-app",
        "--try",
    ]);
    assert!(!ok, "{out}");
    assert!(out.contains("back to the app already"), "{out}");
}

/// The server takes a release back without a key, and everybody hears what that means before it happens.
#[test]
fn the_server_takes_back_a_release_that_was_sent_with_a_way_back() {
    let place = Place::new("way-back");
    let ann = place.with_login("Ann");
    ann.good(SEND);
    assert!(
        ann.bad("channel app.drip main --revert --yes")
            .contains("phones have it from the store")
    );
    ann.write("app.drip", &script(2));
    let text = ann.good(SEND);
    let says = "It also signs the way back from release 2 to the release inside the app. The server can use that without a key (`--no-revert` leaves it out)\n";
    assert!(text.contains(says), "{text}");

    // Without a server there is nobody who could use one.
    ann.write("app.drip", &script(3));
    let text = ann.bad("release app.drip AndroidManifest.xml --no-revert");
    assert!(text.contains("--send"), "{text}");
    let text = ann.good("release app.drip AndroidManifest.xml --try");
    assert!(!text.contains("way back"), "{text}");
    let text = ann.good(&format!("{SEND} --revert-to-app --try"));
    assert!(
        text.contains("from release 3 to the release inside the app"),
        "{text}"
    );
    let text = ann.good(SEND);
    assert!(
        text.contains("from release 3 to release 2, version 1.1"),
        "{text}"
    );
    let ways = |project: &Project| -> Vec<String> {
        let all = files(&project.0.join("release/sent")).into_keys();
        all.filter(|it| it.ends_with(".back")).collect()
    };
    assert_eq!(ways(&ann).len(), 2);

    // Ben gets those too, so he can give the server what it lost.
    let ben = ann.copy("Ben");
    std::fs::remove_dir_all(ben.0.join("release/sent")).unwrap();
    std::fs::remove_dir_all(ben.0.join("release/builds")).unwrap();
    ben.good(SYNC);
    assert_eq!(ways(&ben), ways(&ann));
    let papers = Folder::new(&place.folder.join("home/store")).unwrap();
    for name in ways(&ben) {
        let bytes = ben.read(&format!("release/sent/{name}"));
        let name = drip_engine::release::sha256(&bytes);
        papers.remove(&format!("apps/{APP}/papers/{name}")).unwrap();
    }
    let text = ben.good(SYNC);
    assert!(
        text.contains("had lost 2 files, and has them again"),
        "{text}"
    );

    // Nothing happens without a yes.
    let text = ann.bad("channel app.drip main --revert");
    for part in [
        "Now `main` has release 3, version 1.2 for all phones\n",
        "After this `main` has release 2, version 1.1 for all phones\n    phones that have release 3 go back to the code before it\n",
        "Nobody gets release 3 any more",
        "nobody is here to say yes",
    ] {
        assert!(text.contains(part), "{part}: {text}");
    }
    assert_eq!(place.phones(&ann, "main", "list"), Some(3));
    ann.good("channel app.drip main --revert --yes");
    assert_eq!(place.phones(&ann, "main", "list"), Some(2));
    assert_eq!(place.phones(&ann, "main", "next"), Some(3));
    let text = ann.bad("channel app.drip main 1.2 --yes");
    assert!(text.contains("Release 3 was taken back"), "{text}");
    let text = ann.bad("release app.drip AndroidManifest.xml --refresh --send --yes");
    assert!(text.contains("was taken back"), "{text}");

    // A repair leads back to what came before the bad one, and the same code again gets a warning.
    ann.write("app.drip", &script(4));
    let text = ann.good(&format!("{SEND} --no-revert"));
    assert!(!text.contains("way back"), "{text}");
    assert_eq!(place.phones(&ann, "main", "next"), None);
    let text = ann.bad("channel app.drip main --revert --yes");
    assert!(text.contains("no way back was signed with it"), "{text}");
    ann.write("app.drip", &script(3));
    let text = ann.good(SEND);
    assert!(
        text.contains("this is the code of release 3, which was taken back"),
        "{text}"
    );

    // Release 5 has the code of the one that was taken back, so the next way back leads past release 3 to release 2.
    ann.good("channel app.drip main --revert --yes");
    ann.write("app.drip", &script(6));
    let text = ann.good(SEND);
    assert!(
        text.contains("from release 6 to release 4, version 1.3"),
        "{text}"
    );
    ann.good("channel app.drip main --revert --yes");
    // Whoever goes back now makes that a release for everybody.
    let text = ann.good("rollback app.drip AndroidManifest.xml --try --send");
    assert!(
        text.contains("brings back release 4, version 1.3"),
        "{text}"
    );
}

#[test]
fn remind_is_gone_from_the_command_line() {
    let place = Place::new("no-remind");
    let ann = place.with_login("Ann");
    ann.good(SEND);
    let text = ann.bad("channel app.drip --remind 14d --yes");
    assert!(
        text.contains("unexpected argument") || text.contains("Usage: drip"),
        "{text}"
    );
    assert!(!text.contains("Done"), "{text}");
}

#[test]
fn stop_bad_and_revert_bad_use_the_stopping_rule_part() {
    let place = Place::sample(
        "stop-bad",
        &[
            &drip_server_sample::logins,
            &drip_server_sample::counts,
            &drip_server_sample::stop_bad,
        ],
    );
    let ann = place.with_login("Ann");
    ann.good(SEND);
    let text = ann.good("channel app.drip");
    assert!(!text.contains("stops by itself"), "{text}");
    let text = ann.good("channel app.drip main");
    assert!(
        text.contains("no release of `main` stops by itself"),
        "{text}"
    );

    let (ok, text) = ann.drip(&["channel", "app.drip", "main", "--stop-bad", "2%", "--yes"]);
    assert!(!ok && text.contains("doesn't say when to stop"), "{text}");
    let text = ann.bad("channel app.drip main --stop-bad on");
    assert!(
        text.contains(
            "After this a release of `main` stops by itself when 2 of 100 starts are bad"
        ) && text.contains("Nothing was done"),
        "{text}"
    );
    let text = ann.good("channel app.drip main --stop-bad on --yes");
    assert!(text.ends_with("Done\n"), "{text}");
    assert!(
        text.contains("Now no release of `main` stops by itself")
            && text.contains("After this a release of `main` stops by itself when 2 of 100 starts are bad, and 2 times as many as with the release before, from 200 starts on"),
        "{text}"
    );
    let shown = ann.good("channel app.drip");
    assert!(
        shown.contains("a release of `main` stops by itself when 2 of 100 starts are bad, and 2 times as many as with the release before, from 200 starts on"),
        "{shown}"
    );
    assert!(!shown.contains("go back by themselves"), "{shown}");

    let text = ann.good("channel app.drip main --revert-bad on --yes");
    assert!(
        text.contains("Now a release of `main` stops by itself")
            && text.contains("After this a release of `main` stops by itself")
            && text.contains("Phones that have it go back by themselves"),
        "{text}"
    );
    let shown = ann.good("channel app.drip");
    assert!(
        shown.contains("Phones that have it go back by themselves"),
        "{shown}"
    );
    let (ok, out, err) = ann.drip_split(&[
        "channel",
        "app.drip",
        "main",
        "--revert-bad",
        "off",
        "--yes",
        "--json",
    ]);
    assert!(ok, "{err}");
    let value = json_object(&out);
    assert!(matches!(field(&value, "good"), Json::Bool(true)));
    assert_eq!(as_text(field(&value, "channel")), "main");
    assert_eq!(as_text(field(&value, "command")), "revert-bad");
    assert_eq!(as_text(field(&value, "notice")), "");
    assert!(err.contains("Now a release"), "{err}");

    let text = ann.good("channel app.drip main --stop-bad off --yes");
    assert!(text.ends_with("Done\n"), "{text}");
    let shown = ann.good("channel app.drip");
    assert!(!shown.contains("stops by itself"), "{shown}");
    let detail = ann.good("channel app.drip main");
    assert!(
        detail.contains("no release of `main` stops by itself"),
        "{detail}"
    );
}

#[test]
fn channel_without_the_stopping_rule_part_shows_no_rule_and_says_it_takes_none() {
    let place = Place::sample("no-stop-bad", &[&drip_server_sample::logins]);
    let ann = place.with_login("Ann");
    ann.good(SEND);
    let detail = ann.good("channel app.drip main");
    assert!(!detail.contains("stops by itself"), "{detail}");
    let list = ann.good("channel app.drip");
    assert!(!list.contains("stops by itself"), "{list}");
    let text = ann.bad("channel app.drip main --stop-bad on --yes");
    assert!(text.contains("has no stopping rule"), "{text}");
    let text = ann.bad("channel app.drip main --revert-bad on --yes");
    assert!(text.contains("has no stopping rule"), "{text}");
}

fn json_object(text: &str) -> Json {
    let trimmed = text.trim();
    assert!(trimmed.starts_with('{') && trimmed.ends_with('}'), "{text}");
    Json::response(trimmed.as_bytes()).unwrap_or_else(|| panic!("not one JSON object: {text}"))
}

fn field<'a>(value: &'a Json, key: &str) -> &'a Json {
    let Json::Object(map) = value else {
        panic!("not an object")
    };
    map.get(key).unwrap_or_else(|| panic!("missing {key}"))
}

fn as_text(value: &Json) -> &str {
    let Json::Text(text) = value else {
        panic!("not text: {value:?}")
    };
    text
}

fn as_number(value: &Json) -> u64 {
    let Json::Number(number) = value else {
        panic!("not a number: {value:?}")
    };
    *number
}

fn as_array(value: &Json) -> &[Json] {
    let Json::Array(items) = value else {
        panic!("not an array: {value:?}")
    };
    items
}

#[test]
fn channel_json_has_named_fields_for_reading_and_changing() {
    let place = Place::new("json-channel");
    let ann = place.with_login("Ann");
    ann.good(SEND);
    let (ok, out, err) = ann.drip_split(&["channel", "app.drip", "--json"]);
    assert!(ok, "{err}");
    let value = json_object(&out);
    assert!(matches!(field(&value, "good"), Json::Bool(true)));
    assert_eq!(as_array(field(&value, "channels")).len(), 1);
    assert_eq!(
        as_text(field(&as_array(field(&value, "channels"))[0], "channel")),
        "main"
    );
    assert_eq!(as_number(field(field(&value, "default"), "share")), 100);
    let changes = as_array(field(&value, "changes"));
    assert_eq!(changes.len(), 2);
    assert_eq!(as_text(field(&changes[0], "kind")), "released");
    assert_eq!(as_number(field(&changes[0], "release")), 1);
    assert_eq!(as_text(field(&changes[0], "by")), "owner");
    assert_eq!(as_text(field(&changes[1], "kind")), "added");
    assert!(matches!(field(&changes[1], "channel"), Json::Null));
    assert!(err.contains("The last changes:"), "{err}");
    assert!(err.contains("made release 1, version 1.0"), "{err}");

    let (ok, out, err) = ann.drip_split(&["channel", "app.drip", "main", "--json"]);
    assert!(ok, "{err}");
    let detail = json_object(&out);
    assert_eq!(as_text(field(&detail, "channel")), "main");
    assert_eq!(as_number(field(&detail, "release")), 1);
    assert_eq!(as_text(field(&detail, "version")), "1.0");

    let (ok, out, err) = ann.drip_split(&["channel", "app.drip", "beta", "--add", "--json"]);
    assert!(!ok);
    let failed = json_object(&out);
    assert!(matches!(field(&failed, "good"), Json::Bool(false)));
    assert!(as_array(field(&failed, "messages")).len() == 1);
    assert!(err.contains("--yes"), "{err}");

    let (ok, out, err) =
        ann.drip_split(&["channel", "app.drip", "beta", "--add", "--yes", "--json"]);
    assert!(ok, "{err}");
    let changed = json_object(&out);
    assert!(matches!(field(&changed, "good"), Json::Bool(true)));
    assert_eq!(as_text(field(&changed, "channel")), "beta");
    assert_eq!(as_text(field(&changed, "command")), "create");
    assert_eq!(as_text(field(&changed, "notice")), "");
    assert!(err.contains("`beta` is a new channel"), "{err}");
}

#[test]
fn release_and_rollback_json_name_the_sent_releases() {
    let place = Place::new("json-release");
    let ann = place.with_login("Ann");
    let (ok, out, err) = ann.drip_split(&[
        "release",
        "app.drip",
        "AndroidManifest.xml",
        "--send",
        "--yes",
        "--json",
    ]);
    assert!(ok, "{err}");
    let value = json_object(&out);
    assert!(matches!(field(&value, "good"), Json::Bool(true)));
    let sent = as_array(field(&value, "sent"));
    assert_eq!(sent.len(), 1);
    assert_eq!(as_number(field(&sent[0], "number")), 1);
    assert_eq!(as_text(field(&sent[0], "version")), "1.0");
    assert!(matches!(field(&value, "unchanged"), Json::Bool(false)));
    assert!(err.contains("Sent release 1"), "{err}");

    ann.write("app.drip", &script(2));
    let (ok, out, _) = ann.drip_split(&[
        "release",
        "app.drip",
        "AndroidManifest.xml",
        "--send",
        "--yes",
        "--json",
    ]);
    assert!(ok);
    assert_eq!(as_array(field(&json_object(&out), "sent")).len(), 1);
    let (ok, out, _) = ann.drip_split(&[
        "release",
        "app.drip",
        "AndroidManifest.xml",
        "--send",
        "--yes",
        "--json",
    ]);
    assert!(ok);
    assert!(matches!(
        field(&json_object(&out), "unchanged"),
        Json::Bool(true)
    ));

    let (ok, out, err) = ann.drip_split(&[
        "rollback",
        "app.drip",
        "AndroidManifest.xml",
        "--send",
        "--yes",
        "--json",
    ]);
    assert!(ok, "{err}");
    let value = json_object(&out);
    let sent = as_array(field(&value, "sent"));
    assert_eq!(sent.len(), 1);
    assert_eq!(as_number(field(&sent[0], "number")), 3);
}

#[test]
fn preview_and_sync_json_describe_what_happened() {
    let place = Place::new("json-preview");
    let ann = place.with_login("Ann");
    ann.good(SEND);
    let (ok, out, err) = ann.drip_split(&[
        "preview",
        "app.drip",
        "AndroidManifest.xml",
        "try-it",
        "--ttl",
        "7d",
        "--yes",
        "--json",
    ]);
    assert!(ok, "{err}");
    let value = json_object(&out);
    assert_eq!(as_text(field(&value, "channel")), "preview/try-it");
    assert_eq!(as_number(field(&value, "release")), 2);
    assert!(as_text(field(&value, "link")).ends_with("/ext/preview/in.example/try-it"));
    assert!(matches!(field(&value, "sent"), Json::Bool(true)));
    assert!(err.contains("Link: http://"), "{err}");

    ann.write("app.drip", &script(2));
    ann.good(SEND);
    let ben = place.with_login("Ben");
    for key in ["release.der", "release.pem", "second.der"] {
        std::fs::copy(ann.0.join(".keys").join(key), ben.0.join(".keys").join(key)).unwrap();
    }
    let (ok, out, err) = ben.drip_split(&["sync", "app.drip", "AndroidManifest.xml", "--json"]);
    assert!(ok, "{err}");
    let synced = json_object(&out);
    let got = as_array(field(&synced, "got_releases"));
    assert!(!got.is_empty());
    assert!(as_number(field(&got[0], "number")) >= 1);
    assert!(!as_text(field(&got[0], "version")).is_empty());
    assert!(matches!(field(&synced, "got_modules"), Json::Number(_)));
    assert!(matches!(field(&synced, "only_here"), Json::Array(items) if items.is_empty()));
    let (ok, out, err) = ben.drip_split(&["sync", "app.drip", "AndroidManifest.xml", "--json"]);
    assert!(ok, "{err}");
    let again = json_object(&out);
    assert!(as_array(field(&again, "got_releases")).is_empty());
    assert_eq!(as_number(field(&again, "got_modules")), 0);
}

#[test]
fn preview_without_a_page_prints_the_channel_instead_of_the_link() {
    let place = Place::custom(
        "preview-404",
        "owner",
        Actor::new("owner", &["*"], &["*"], ALL),
        false,
    );
    let ann = place.with_login("Ann");
    ann.good(SEND);
    let (ok, out, err) = ann.drip_split(&[
        "preview",
        "app.drip",
        "AndroidManifest.xml",
        "gone-page",
        "--yes",
        "--json",
    ]);
    assert!(ok, "{err}");
    let value = json_object(&out);
    assert!(matches!(field(&value, "link"), Json::Null));
    let (ok, out, err) = ann.drip_split(&[
        "preview",
        "app.drip",
        "AndroidManifest.xml",
        "gone-page2",
        "--yes",
    ]);
    assert!(ok, "{err}");
    assert!(out.contains("Channel: preview/gone-page2"), "{out}");
    assert!(!out.contains("Link: http"), "{out}");
}

#[test]
fn a_strange_token_works_and_stays_out_of_errors() {
    let token = "a ! \"quoted\" \\ token";
    let place = Place::with_token("strange-token", token);
    let ann = place.with_login("Ann");
    let text = ann.good(SEND);
    assert!(text.contains("Sent release 1"), "{text}");
    let text = ann.good("channel app.drip");
    assert!(text.contains("main has release 1"), "{text}");
    let ben = ann.copy("Ben");
    assert!(ben.good(SYNC).contains("Everything is here and there"));
    std::fs::write(ben.0.join(".keys/login"), "wrong token").unwrap();
    let (good, text) = ben.drip(&["channel", "app.drip"]);
    assert!(!good, "{text}");
    assert!(
        text.contains("This login isn't right") && text.contains("Fix:"),
        "{text}"
    );
    assert!(!text.contains(token), "{text}");
}

#[test]
fn a_login_with_too_few_rights_names_the_right_that_is_missing() {
    let mut actions = ALL.to_vec();
    actions.retain(|it| *it != Action::Stop);
    let place = Place::with_actor(
        "few-rights",
        "limited",
        Actor::new("limited", &["*"], &["*"], &actions),
    );
    let ann = place.with_login("Ann");
    ann.good(SEND);
    let text = ann.bad("channel app.drip main --stop --yes");
    assert!(
        text.contains("stop a release")
            && text.contains("`Stop`")
            && text.contains("right")
            && text.contains("Fix:"),
        "{text}"
    );
    assert!(ann.good("channel app.drip").contains("main has release 1"));
}

#[test]
fn a_server_that_is_not_ours_is_refused_plainly() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let thread = std::thread::spawn(move || {
        for stream in listener.incoming().take(1) {
            let mut stream = stream.unwrap();
            use std::io::{Read, Write};
            let mut buf = [0; 4096];
            let _ = stream.read(&mut buf);
            stream
                .write_all(
                    b"HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: 13\r\nConnection: close\r\n\r\n<html></html>",
                )
                .unwrap();
        }
    });
    let place = Place::new("not-server");
    let ann = place.project("Ann");
    ann.good("release app.drip AndroidManifest.xml --yes");
    ann.write(".keys/login", "owner");
    ann.write("release/settings", &format!("server http://{address}\n"));
    let text = ann.bad("channel app.drip");
    assert!(
        text.contains("isn't a list of releases") || text.contains("gave something"),
        "{text}"
    );
    let _ = thread.join();
}

#[test]
fn a_lost_answer_keeps_the_waiting_release_until_state_says_it_landed() {
    let place = Place::new("lost-answer");
    let ann = place.with_login("Ann");
    ann.good(SEND);
    ann.write("app.drip", &script(2));
    let bin = place.folder.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let real = ["/usr/bin/curl", "/opt/homebrew/bin/curl"];
    let real = real.iter().find(|it| Path::new(it).exists()).unwrap();
    let curl = bin.join("curl");
    let text = format!(
        "#!/bin/sh\ninput=$(cat)\nprintf '%s\\n' \"$input\" | {real} \"$@\"\ncode=$?\ncase \"$input\" in *'/v1/release/'*) kill -9 $PPID; exit 1;; esac\nexit $code\n"
    );
    std::fs::write(&curl, text).unwrap();
    std::fs::set_permissions(&curl, std::fs::Permissions::from_mode(0o755)).unwrap();
    let path = format!("{}:{}", bin.display(), std::env::var("PATH").unwrap());
    let out = ann
        .command(&[
            "release",
            "app.drip",
            "AndroidManifest.xml",
            "--send",
            "--yes",
        ])
        .env("PATH", path)
        .output()
        .unwrap();
    assert!(!out.status.success());
    assert!(ann.0.join("release/waiting/slip").exists());
    assert_eq!(place.phones(&ann, "main", "list"), Some(2));
    let text = ann.good(SYNC);
    assert!(text.contains("Release 2 had arrived"), "{text}");
    assert!(!ann.0.join("release/waiting").exists());
    assert_eq!(ann.good(SYNC), "Everything is here and there\n");
}

#[test]
fn a_change_at_an_old_revision_says_to_look_again() {
    let place = Place::new("stale-change");
    let ann = place.with_login("Ann");
    ann.good(SEND);
    ann.write("app.drip", &script(2));
    ann.good(SEND);
    let bin = place.folder.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let real = ["/usr/bin/curl", "/opt/homebrew/bin/curl"];
    let real = real.iter().find(|it| Path::new(it).exists()).unwrap();
    let curl = bin.join("curl");
    let text = format!(
        "#!/bin/sh\ninput=$(cat)\ncase \"$input\" in *'/v1/change/'*) [ -z \"$FIRST\" ] || sh -c \"$FIRST\" >/dev/null 2>&1;; esac\nprintf '%s\\n' \"$input\" | {real} \"$@\"\n"
    );
    std::fs::write(&curl, text).unwrap();
    std::fs::set_permissions(&curl, std::fs::Permissions::from_mode(0o755)).unwrap();
    let path = format!("{}:{}", bin.display(), std::env::var("PATH").unwrap());
    let ann_path = format!("{}:{}", place.folder.join("bin").display(), path);
    let hers = format!(
        "cd '{}' && FIRST= PATH='{}' DRIP_NAME=Ann '{}' channel app.drip beta --add --yes",
        ann.0.display(),
        ann_path,
        env!("CARGO_BIN_EXE_drip")
    );
    let mut command = ann.command(&["channel", "app.drip", "main", "--stop", "--yes"]);
    command
        .env("PATH", &path)
        .env("FIRST", hers)
        .env_remove("DRIP_NAME");
    let out = command.output().unwrap();
    let text =
        String::from_utf8_lossy(&out.stdout).to_string() + &String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success(), "{text}");
    assert!(
        text.contains("The app has changed. Look again")
            && text.contains("Nothing was done")
            && text.contains("Fix:"),
        "{text}"
    );
    assert_eq!(place.phones(&ann, "main", "list"), Some(2));
}
