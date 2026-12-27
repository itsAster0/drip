//! `drip look`: what an app asked for, its screen and its theme, and that nothing private is in any of it.

use std::path::PathBuf;
use std::process::Command;

fn drip(test: &str, files: &[(&str, &str)], args: &[&str]) -> (i32, String) {
    let folder = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join("look")
        .join(test);
    std::fs::create_dir_all(folder.join("plugins")).unwrap();
    for (name, source) in files {
        std::fs::write(folder.join(name), source).unwrap();
    }
    let mut command = Command::new(env!("CARGO_BIN_EXE_drip"));
    let out = command.args(args).current_dir(&folder).output().unwrap();
    let said = String::from_utf8([out.stdout, out.stderr].concat()).unwrap();
    (out.status.code().unwrap(), said)
}

/// What a view shows, without the ends of lines that nobody sees.
fn look(test: &str, app: &str, args: &[&str]) -> String {
    let args = [&["look", args[0], "a.drip"], &args[1..]].concat();
    let (code, said) = drip(test, &[("a.drip", app), ("plugins/web.drip", WEB)], &args);
    assert_eq!(code, 0, "{said}");
    said
}

const WEB: &str = "\
pub type Page { body: text, status: int, cookies: private text = \"\" }
pub effect Web {
  get(url: text, cookies: private text = \"\") -> Page!
  told(note: text)
}
answer Web
pub fn body(url: text) -> text! {
  let page = Web.get(url) else fail
  return page.body
}
";

const STOPS: &str = r#"use web

saved source stops: [text] = fetch_stops() fresh for 5m
state more = ""

fn fetch_stops() -> [text]! {
  let page = web.Web.get("/stops") else fail
  return page.body.split(",")
}

view Row(it: text) { text(it) }

screen Stops() {
  for it in stops.value { Row(it) }
  button("Again") { stops.refresh() }
  button("More") {
    web.Web.told("more")
    more = web.body("/more") else { return }
  }
  text(more)
}

fn main() { open(Stops()) }

test "all of it" {
  earlier {
    answer(web.Web.get, web.Page { body: "a,b", status: 200 })
    open(Stops())
    Clock.move(1s)
  }
  answer(web.Web.get, web.Page { body: "c,d,e", status: 200, cookies: "id=9" }, after: 80ms)
  answer(web.Web.told, nil)
  Clock.move(6m)
  open(Stops())
  Clock.move(1s)
  answer(web.Web.get, fail(.Offline))
  press("Again")
  press("More")
}
test "offline" {
  answer(web.Web.get, fail(.Offline))
  open(Stops())
  Clock.move(1m)
}
"#;

#[test]
fn the_network_says_who_asked_why_and_what_came() {
    let said = look("network", STOPS, &["network", "all of it"]);
    let want = "\
1  1s    `stops` was on the phone: [\"a\", \"b\"]
2  361s  Web.get(\"/stops\", private)
     a.drip:7 in `fetch_stops`, for the source `stops`: `Stops` shows it, and it's older than `fresh for`
     after 80ms: Page { body: \"c,d,e\", status: 200, cookies: private }
3  362s  Web.get(\"/stops\", private)
     a.drip:7 in `fetch_stops`, for the source `stops`: `refresh()` was called
     at once it failed: .Offline
";
    assert!(said.starts_with(want), "{said}");
    // One of a plugin has the line of the app too, one that nobody waits for has none, and a failure is tried again.
    let from = "plugins/web.drip:8 in `body`, called at a.drip:18 in `Stops`\n";
    assert!(said.contains(from), "{said}");
    assert!(
        said.contains("Web.told(\"more\")\n     told, and nobody waits"),
        "{said}"
    );
    let said = look("network", STOPS, &["network", "offline"]);
    assert!(
        said.contains("`Stops` shows it, and the last fetch failed"),
        "{said}"
    );
}

#[test]
fn a_value_is_cut_where_somebody_wants_it() {
    let said = look("cut", STOPS, &["network", "all of it", "--long", "20"]);
    assert!(said.contains(": Page { body: \"c,d,e\".. and "), "{said}");
    let said = look(
        "cut",
        STOPS,
        &["network", "all of it", "--long", "20", "--json"],
    );
    assert!(
        said.contains("\"value\":\"Page { body: \\\"c,d,e\\\".. and "),
        "{said}"
    );
}

const HIDDEN: &str = r#"
state big = false

view Name(it: text) { text(it) }

screen Home() {
  column(height: .fill) {
    row(width: 100) {
      box(width: 100, height: 10) { }
      text("no room")
    }
    text("")
    text("one two three four five six seven eight nine ten eleven twelve", .short)
    column(opacity: 0) { Name("clear") }
    stack(height: 40) {
      text("below")
      box(width: .fill, height: .fill, fill: #FF0000) { }
    }
    box(height: 40) { scroll { for n in 0..5 { text("row {n}") } } }
    button("Big") { big = !big }
    if big { text("It's big") }
  }
}
look text.short { lines: 1 }
fn main() { open(Home()) }
test "big" { open(Home())  press("Big") }
"#;

#[test]
fn a_part_that_nobody_sees_has_its_reason() {
    let said = look("reasons", HIDDEN, &["screen", "big"]);
    let lines: Vec<&str> = said.lines().collect();
    let why = |what: &str| {
        let at = lines.iter().position(|it| it.ends_with(what)).expect(what);
        lines[at + 1].trim()
    };
    let full = "no room: the row at a.drip:8 is 100 wide, and a.drip:9 takes all of it";
    assert_eq!(why("\"no room\""), full, "{said}");
    assert_eq!(
        why("eleven twelve\""),
        "cut after 1 line, and all of it needs 2"
    );
    assert_eq!(
        why("\"clear\""),
        "invisible: the `opacity` at a.drip:14 is 0"
    );
    assert_eq!(why("\"below\""), "covered by a.drip:17");
    let below = "out of sight: 20 below what the scroll at a.drip:19 shows";
    assert_eq!(why("\"row 3\""), below);
    // What can be seen has none.
    assert!(why("button \"Big\"").contains("\"It's big\""), "{said}");
    let again = "Drawn again:\n  press(\"Big\")\n    Home of a.drip:6: `big` changed\n";
    assert!(said.ends_with(again), "{said}");
}

const COLORS: &str = r#"
use web
screen Home() {
  text("Hello", .loud)
  web.Badge("new")
}
theme Base {
  colors { accent: #112233  loud: #AA0000 }
  corners { loud: 3 }
}
look text.loud { ink: .loud }
fn main() { open(Home()) }
test "paper" { Theme.use(Base.with(colors: ["accent": #445566]))  open(Home()) }
"#;
const BADGE: &str = "\
theme Badges { colors { badge: #00AA00 } }
look text.badge { ink: .badge }
pub view Badge(it: text) { text(it, .badge) }
";

#[test]
fn a_theme_says_who_says_what() {
    let files = [("a.drip", COLORS), ("plugins/web.drip", BADGE)];
    let see = |more: &[&str]| {
        let args = [&["look", "theme", "a.drip"], more].concat();
        let (code, said) = drip("theme", &files, &args);
        (code, said)
    };
    let line = |said: &str, name: &str| {
        let mut lines = said
            .lines()
            .map(|it| it.split_whitespace().collect::<Vec<_>>().join(" "));
        lines
            .find(|it| it.split(' ').next() == Some(name))
            .expect(name)
    };
    let (_, said) = see(&[]);
    let head = "The theme `Base` of a.drip:7, because the app didn't call `Theme.use`\n";
    assert!(said.starts_with(head), "{said}");
    assert_eq!(
        line(&said, "loud"),
        "loud #AA0000 a.drip:8 1 part: a.drip:4"
    );
    let badge = "badge #00AA00 plugins/web.drip:1 a plugin, 1 part: plugins/web.drip:3";
    assert_eq!(line(&said, "badge"), badge);
    // In the dark, the colour of the language counts, because this theme has none.
    let accent = "accent #112233 dark #8FB0FF from the language a.drip:8 not on this screen";
    assert_eq!(line(&said, "accent"), accent);
    let (_, said) = see(&["paper"]);
    assert!(
        said.contains("changed by the app with `with(..)`"),
        "{said}"
    );
    assert!(line(&said, "accent").contains("#445566"), "{said}");
    // Another value, without a change of the file.
    let (_, said) = see(&["--set", "colors.loud=#00BB00", "--set", "badge=#123456"]);
    assert!(line(&said, "loud").starts_with("loud #00BB00"), "{said}");
    assert!(line(&said, "badge").starts_with("badge #123456"), "{said}");
    let (code, said) = see(&["--set", "loud=#00BB00"]);
    assert_eq!(
        (code, &*said),
        (1, "Which one? There is `colors.loud` and `corners.loud`\n")
    );
    let (code, said) = see(&["--set", "nothing=#00BB00"]);
    assert_eq!(code, 1);
    assert!(
        said.starts_with("No theme has the name `nothing`. There are accent, "),
        "{said}"
    );
}

/// Something private in every place where the language takes it.
const PRIVATE: &str = r#"use web

type Token = new private text
type Login { user: text, code: private text, all: private [text] = [], token: Token }
effect Bank {
  sign(login: Login) -> Login!
  code(of: private text) -> private text!
}
saved pin: private text = "SECRET"
saved login: Login? = nil
source code: private [text] = fetch_code()

fn fetch_code() -> private [text]! {
  let it = Bank.code(pin) else fail
  return [it, it]
}
fn mine() -> Login { Login { user: "Ada", code: "SECRET", all: ["SECRET", "SECRET"], token: Token("SECRET") } }

view Secret(it: private text) { text(it) }

screen Home() {
  row(gap: 8) {
    text(pin)
    text("after")
  }
  paragraph {
    text("Your pin is ")
    text(pin)
    text(" today")
  }
  text("Pin {pin}, {login?.code ?? ""}")
  for it in code.value { Secret(it) }
  input(value: pin, hint: "Pin", lines: 4) { it => pin = it }
  button("Sign") { login = Bank.sign(mine()) else { return } }
  text("below")
}
fn main() { open(Home()) }

test "private" {
  earlier { login = mine()  pin = "SECRET" }
  answer(Bank.code, "SECRET")
  answer(Bank.sign, mine())
  open(Home())
  Clock.move(1s)
  press("Sign")
  Clock.move(1s)
  write("SECRET", by: "below")
  check(shows("SECRET"))
}
"#;

/// Two apps that differ only in what is private look the same, to the letter. So its length isn't told either, nor whether it is there twice.
#[test]
fn nothing_private_is_in_any_view() {
    let [short, long] = [
        ("short", "x7"),
        (
            "long",
            "correct horse battery staple, and then some more of it",
        ),
    ];
    for more in [
        &[][..],
        &["--json"],
        &["--long", "9999"],
        &["--json", "--long", "9999"],
    ] {
        for view in ["network", "screen", "theme"] {
            let args = [&[view, "private"], more].concat();
            let seen = [short, long].map(|(test, secret)| {
                let said = look(test, &PRIVATE.replace("SECRET", secret), &args);
                assert!(!said.contains(secret), "{args:?}\n{said}");
                said
            });
            assert_eq!(seen[0], seen[1], "{args:?}");
        }
    }
    // They did see the parts and the calls.
    let app = PRIVATE.replace("SECRET", short.1);
    let screen = look("short", &app, &["screen", "private"]);
    assert_eq!(screen.matches("a private text").count(), 6, "{screen}");
    let network = look("short", &app, &["network", "private"]);
    for part in [
        "`pin` was on the phone: private",
        "Bank.code(private)",
        "Bank.sign(Login { user: \"Ada\", code: private, all: private, token: ",
        "at once: private",
    ] {
        assert!(network.contains(part), "{part}\n{network}");
    }
    assert!(screen.contains("write(private, by: \"below\")"), "{screen}");
    // `drip show` says no length either, and `drip profile` tells the steps in the same way.
    let (_, steps) = drip("short", &[], &["profile", "a.drip", "private"]);
    assert!(steps.contains("write(private, by: \"below\")"), "{steps}");
    let shown = [short, long].map(|(test, secret)| {
        let files = [
            ("a.drip", &*PRIVATE.replace("SECRET", secret)),
            ("plugins/web.drip", WEB),
        ];
        drip(test, &files, &["show", "a.drip", "private"])
    });
    assert_eq!(shown[0], shown[1]);
}

#[test]
fn a_question_that_cannot_be_read_shows_how_to_ask() {
    for args in [
        &["look"][..],
        &["look", "network"],
        &["look", "nothing", "a.drip"],
        &["look", "network", "a.drip", "--step", "3"],
        &["look", "network", "a.drip", "--long", "x"],
        &["look", "network", "a.drip", "a test", "--from", "b.txt"],
    ] {
        let (code, said) = drip("usage", &[("a.drip", COLORS)], args);
        assert_eq!(code, 2, "{args:?}\n{said}");
        // A wrong value says which ones there are, or what it should be.
        let says = ["Usage: drip look", "possible values: network", "--long <n>"];
        assert!(says.iter().any(|it| said.contains(it)), "{said}");
    }
}

/// `engine.rs` leaves the window of a test out of the name of the engine, because no app has it. So nothing that goes into an app may use it.
#[test]
fn no_app_has_the_window_of_a_test() {
    fn look_at(folder: &std::path::Path) {
        for entry in std::fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            let name = path.file_stem().unwrap().to_str().unwrap();
            if ["tests", "window", "look"].contains(&name) {
                continue;
            }
            if path.is_dir() {
                look_at(&path);
                continue;
            }
            let text = std::fs::read_to_string(&path).unwrap();
            let own = text.split("mod tests {").next().unwrap();
            assert!(!own.contains("window::"), "{}", path.display());
        }
    }
    let crates = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..");
    for one in [
        "drip-code",
        "drip-vm",
        "drip-engine",
        "drip-android",
        "drip-plugin",
    ] {
        look_at(&crates.join(one).join("src"));
    }
}

#[test]
fn springs_work_in_test_look_and_ui_check() {
    let app = r#"
theme Base {
  colors { page: #FFFFFF  card: #F2F4F8  ink: #111111  accent: #1F5AE0  on_accent: #FFFFFF }
  look card.slot { fill: .card  pad: 12  transition: spring(300, damping: 0.8)  enter: .Fade  exit: .Grow }
}
state shown = true
state wide = false
screen Home() {
  column(pad: 16, gap: 8) {
    button("Toggle") { shown = !shown }
    button("Size") { wide = !wide }
    if shown { card(.slot, width: if wide { 240 } else { 180 }) { text("Slot") } }
  }
}
test "spring toggles" {
  open(Home())
  check(shows("Slot"))
  press("Size")
  press("Toggle")
  check(!shows("Slot"))
}
"#;
    let files = [("a.drip", app)];
    let (code, out) = drip("spring_test", &files, &["test", "a.drip"]);
    assert_eq!(code, 0, "{out}");
    let (code, out) = drip("spring_ui", &files, &["check", "--ui", "a.drip"]);
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("nothing found"), "{out}");
    let screen = look("spring_screen", app, &["screen", "spring toggles"]);
    assert!(screen.contains("Toggle"), "{screen}");
    let theme = look("spring_theme", app, &["theme", "spring toggles"]);
    assert!(theme.contains("Base"), "{theme}");
}
