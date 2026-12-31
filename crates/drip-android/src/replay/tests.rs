use super::*;
use crate::app::load;
use crate::app::tests::{Runs, module_with};
use drip_engine::saved::{Pretend, Saved, ToyVault};

const NOW: Now = Now {
    clock: 1_780_000_000_000,
    run: Duration::from_secs(5),
};

fn recorder(module: &[u8], to: To) -> Replays {
    let module = load(module).unwrap();
    let recorder = Recorder::new(&module, "ab12", "3-1f0c", NOW, 7, to, false);
    Replays {
        files: None,
        recorder: Some(recorder),
    }
}

/// An app that runs with a recording, and what the phone keeps for it.
fn runs(text: &str, plugin: &str, files: &Pretend) -> Runs {
    runs_to(text, plugin, files, To::Replay { lately: false })
}

fn runs_to(text: &str, plugin: &str, files: &Pretend, to: To) -> Runs {
    let module = module_with(text, plugin);
    let saved = Saved::in_memory(files, ToyVault::new(1)).unwrap();
    Runs::with(&module, Some(saved), recorder(&module, to))
}

/// Without the sites of parts, which are only numbers, and without what is the same in every recording.
fn lines(runs: &mut Runs) -> Vec<String> {
    let text = runs.app.recorded(0).to_string();
    let (head, rest) = text.split_once(" start\n").unwrap();
    assert_eq!(
        head,
        "drip replay 1\nrelease 3-1f0c\nmodule ab12\nclock 1779999995000\nrandom 7\n5000"
    );
    let rest = rest.lines().filter(|it| !it.contains(" window "));
    let short = |line: &str| {
        let words = line.split(' ').map(|word| {
            let is_way = word.contains('.') && word.starts_with(|c: char| c.is_ascii_hexdigit());
            let is_way = is_way
                && word
                    .split(['/', '+'])
                    .all(|it| it.contains('.') || it.len() < 3);
            if is_way { "AT" } else { word }
        });
        words.collect::<Vec<_>>().join(" ")
    };
    rest.map(short).collect()
}

#[test]
fn everything_from_outside_is_written_down() {
    let files = Pretend::new(0);
    let app = r#"
        use more
        saved name = "Ada"
        state page = ""
        state rolled = 0
        on more.Scanner.code { code => page = code }
        screen Home() {
          text("{name} {page} {rolled}")
          input(value: name, hint: "Name") { new => name = new }
          button("Load") { page = more.Web.get("/x") }
          button("Later") {
            wait(1s)
            rolled = Random.int(0, to: 100)
          }
        }
        fn main() { open(Home()) }
    "#;
    let plugin = "pub effect Web { get(path: text) -> text }\npub effect Scanner { on code: text }";
    let mut it = runs(app, plugin, &files);
    it.write("Bob", "");
    it.press("Load");
    it.wait(250);
    it.answers("more.Web.get", &[Value::Text("a \"page\"\n".into())]);
    it.press("Later");
    it.wait(400);
    it.wait(600);
    it.hear(News::Happened {
        event: "more.Scanner.code".into(),
        inputs: vec![Value::Text("42".into())],
    });
    it.hear(News::Wakes {
        number: 1,
        most: Duration::from_secs(9),
        event: "more.Scanner.code".into(),
        inputs: vec![Value::Text("43".into())],
    });
    it.hear(News::Background);
    let want = [
        "saved main.name",
        "5000 focus AT 1",
        "5000 typed AT \"Bob\"",
        "5000 tap AT 500 500",
        "> ask more.Web.get 1",
        "5250 answer more.Web.get 1 \"a \\\"page\\\"\\n\"",
        "5250 tap AT 500 500",
        // Nothing is due after 400 ms.
        "6250 wake",
        "6250 happened more.Scanner.code \"42\"",
        "6250 wakes more.Scanner.code 9000 \"43\"",
        "6250 background",
    ];
    assert_eq!(lines(&mut it), want);
    // The next start reads what this one kept.
    it.app.flush(&mut it.phone);
    drop(it);
    let mut it = runs(app, plugin, &files);
    assert_eq!(lines(&mut it), ["saved main.name \"Bob\""]);
}

/// Every way in which something private can come in: each has this in it.
const SECRET: &str = "s3cr3t";

#[test]
fn nothing_private_is_written_down() {
    let files = Pretend::new(0);
    let app = r#"
        use more
        saved kept: private text = ""
        saved session: more.Session? = nil
        saved all: [more.Session] = []
        state boxed: more.Box<private text>? = nil
        state last: more.Login = .No
        state failed = ""
        state code = ""
        state shown = false
        on more.Auth.came { given => kept = given }
        on more.Auth.whole { given => session = given }
        screen Home() {
          text("signed in {session != nil} {failed} {shown} {last == .No}")
          input(value: kept, hint: "Private") { new => kept = new }
          input(value: code, hint: "Secret", secret: true) { new => code = new }
          input(value: "", hint: "Plain") { new => kept = new }
          button("Token") { kept = more.Auth.token() }
          button("Maybe") { if let it = more.Auth.maybe() { kept = it } }
          button("Try") {
            kept = more.Auth.tries() else err {
              failed = err.message
              return
            }
          }
          button("Session") {
            let it = more.Auth.session()
            session = it
            all.push(it)
          }
          button("Many") { all = more.Auth.many() }
          button("Login") { last = more.Auth.login() }
          button("Box") { boxed = more.Auth.box() }
          button("Names") {
            let names = more.Auth.names()
            shown = names.len > 0
          }
          button("key s3cr3t") { kept = "{kept}7" }
          button("Forget") { kept = "" }
        }
        fn main() { open(Home()) }
    "#;
    let plugin = r#"
        pub type Session { user: text, token: private text, tries: int }
        pub type Box<T> { it: T }
        pub enum Login { No, Yes(user: text, token: private text), Code(code: private int) }
        pub effect Auth {
          token() -> private text
          maybe() -> private text?
          tries() -> private text!
          session() -> Session
          many() -> [Session]
          login() -> Login
          box() -> Box<private text>
          names() -> [text: private text]
          on came: private text
          on whole: Session
        }
    "#;
    let mut it = runs(app, plugin, &files);
    let secret = || Value::Text(SECRET.into());
    let ada = || Value::Text("Ada".into());
    let session = || Value::Record(vec![ada(), secret(), Value::Int(3)]);
    let tried = |value: Vec<Value>| {
        let error = [
            Value::Bool(false),
            Value::Int(0),
            Value::Nil,
            Value::Text(String::new()),
        ];
        [&error[..], &value].concat()
    };
    it.write(SECRET, "Private");
    it.write(SECRET, "Secret");
    it.write(SECRET, "Plain");
    let answers = [
        ("Token", "token", vec![secret()], "hidden"),
        ("Maybe", "maybe", vec![secret()], "hidden"),
        ("Maybe", "maybe", vec![Value::Nil], "nil"),
        (
            "Try",
            "tries",
            tried(vec![secret()]),
            "false 0 nil \"\" hidden",
        ),
        // One value too few, which the app doesn't take.
        (
            "Try",
            "tries",
            tried(vec![])[..3].to_vec(),
            "hidden hidden hidden",
        ),
        (
            "Session",
            "session",
            vec![session()],
            "(\"Ada\", hidden, 3)",
        ),
        (
            "Many",
            "many",
            vec![Value::List(vec![session(), session()])],
            "[(\"Ada\", hidden, 3), (\"Ada\", hidden, 3)]",
        ),
        ("Box", "box", vec![Value::Record(vec![secret()])], "hidden"),
        (
            "Names",
            "names",
            vec![Value::Map(vec![(ada(), secret())])],
            "hidden",
        ),
    ];
    let mut want = vec![];
    let mut nth = HashMap::new();
    for (button, name, results, written) in answers {
        it.press(button);
        it.answers(&format!("more.Auth.{name}"), &results);
        let nth = nth.entry(name).or_insert(0);
        *nth += 1;
        want.push(format!("5000 answer more.Auth.{name} {nth} {written}"));
    }
    it.press("Login");
    let (_, _, inputs) = &it.phone.calls[0];
    assert!(inputs.is_empty());
    // Which case it is, no error, and then the two texts and the number in some order.
    let types = load(&module_with(app, plugin)).unwrap();
    let login = types
        .effects
        .iter()
        .find(|it| it.name.contains("login"))
        .unwrap();
    let mut texts = [ada(), secret()].into_iter();
    let results: Vec<Value> = (0..)
        .zip(&login.results)
        .map(|(at, &ty)| match types.types[usize::from(ty)] {
            Type::Int => Value::Int(i64::from(at == 0)),
            _ => texts.next().unwrap(),
        })
        .collect();
    it.answers("more.Auth.login", &results);
    for (event, value) in [("came", secret()), ("whole", session())] {
        it.hear(News::Happened {
            event: format!("more.Auth.{event}"),
            inputs: vec![value],
        });
    }
    // Nobody has an `on` for it, so nothing says what it is.
    it.hear(News::Happened {
        event: "more.Auth.other".into(),
        inputs: vec![secret()],
    });
    it.press("key s3cr3t");
    it.press("Forget");
    it.app.flush(&mut it.phone);
    let text = it.app.recorded(0).to_string();
    assert!(!text.contains(SECRET), "{text}");
    let all = lines(&mut it);
    for line in &want {
        assert!(all.contains(line), "{line}\n{all:#?}");
    }
    assert!(
        all.contains(&"5000 answer more.Auth.login 1 1 \"Ada\" hidden hidden".into()),
        "{all:#?}"
    );
    let end = &all[all.len() - 5..];
    let events = [
        "5000 happened more.Auth.came hidden",
        "5000 happened more.Auth.whole (\"Ada\", hidden, 3)",
        "5000 happened more.Auth.other hidden",
        // It may be a key of a PIN pad. One that empties something says nothing.
        "5000 tap hidden",
        "5000 tap AT 500 500",
    ];
    assert_eq!(end, events);
    let typed = all.iter().filter(|it| it.contains(" typed "));
    assert_eq!(typed.collect::<Vec<_>>(), ["5000 typed AT hidden"; 3]);
    drop(it);
    let mut it = runs(app, plugin, &files);
    let text = it.app.recorded(0).to_string();
    assert!(!text.contains(SECRET), "{text}");
    let mut all = lines(&mut it);
    all.sort();
    let want = [
        // The record is in the list too, once for each time that it was made.
        "saved main.all [@0, @1] | (\"Ada\", hidden, 3) | (\"Ada\", hidden, 3)",
        // It's empty, and even that isn't told.
        "saved main.kept hidden",
        "saved main.session @0 | (\"Ada\", hidden, 3)",
    ];
    assert_eq!(all, want);
}

/// A type that is private by itself says so nowhere else, and a private value can be far inside another one.
#[test]
fn a_private_type_is_hidden_wherever_it_is() {
    let plugin = r#"
        pub type Token = new private text
        pub type Deep = new Token
        pub type Pin = new private int
        pub type Box<T> { it: T }
        pub type Session { user: text, token: Token }
        pub type Account { name: text, sessions: [Session], best: Box<Session>? }
        pub enum Login { No, Yes(user: text, token: Deep) }
        pub effect Auth {
          token() -> Token
          deep() -> Deep
          tries() -> Token!
          boxed() -> Box<Token>
          accounts() -> [Account]
          keyed() -> [Token: text]
          named() -> [text: Session]
          login() -> Login?
          on came: Token
          on many: [Session]
          on box: Box<Deep>
          on keys: [Token: int]
          on account: Account
          on viewed: Token
          on seen: Account
        }
    "#;
    let app = r#"
        use more
        saved kept = more.Token("")
        saved accounts: [more.Account] = []
        state keyed: [more.Token: text] = [:]
        state deep = more.Deep(more.Token(""))
        state boxed: more.Box<more.Token>? = nil
        state named: [text: more.Session] = [:]
        state login: more.Login? = nil
        state pin = more.Pin(0)
        state failed = ""
        state seen = 0
        on more.Auth.came { it => kept = it }
        on more.Auth.many { all => seen += all.len }
        on more.Auth.box { it => deep = it.it }
        on more.Auth.keys { all => seen += all.len }
        on more.Auth.account { it => accounts.push(it) }
        screen Home() {
          on more.Auth.viewed { it => kept = it }
          on more.Auth.seen { it => accounts.push(it) }
          text("{seen} {failed}")
          input(value: "", hint: "Typed") { new => kept = more.Token(new) }
          input(value: kept.raw, hint: "Shown") { new => failed = "" }
          button("s3cr3t 7") { pin = more.Pin(7) }
          button("s3cr3t 8") { boxed = more.Box { it: more.Token("8") } }
          button("s3cr3t 9") { keyed[more.Token("9")] = "" }
          button("Load") {
            kept = more.Auth.token()
            deep = more.Auth.deep()
            kept = more.Auth.tries() else err {
              failed = err.message
              return
            }
            boxed = more.Auth.boxed()
            accounts = more.Auth.accounts()
            keyed = more.Auth.keyed()
            named = more.Auth.named()
            login = more.Auth.login()
          }
        }
        fn main() { open(Home()) }
    "#;
    let files = Pretend::new(0);
    let mut it = runs(app, plugin, &files);
    let secret = || Value::Text(SECRET.into());
    let ada = || Value::Text("Ada".into());
    let session = || Value::Record(vec![ada(), secret()]);
    let account = || {
        let all = Value::List(vec![session(), session()]);
        Value::Record(vec![ada(), all, Value::Record(vec![session()])])
    };
    it.write(SECRET, "Typed");
    for key in ["s3cr3t 7", "s3cr3t 8", "s3cr3t 9"] {
        it.press(key);
    }
    it.press("Load");
    let good = [
        Value::Bool(false),
        Value::Int(0),
        Value::Nil,
        Value::Text(String::new()),
    ];
    let whole = "(\"Ada\", [(\"Ada\", hidden), (\"Ada\", hidden)], ";
    let answers = [
        ("token", vec![secret()], "hidden".to_string()),
        ("deep", vec![secret()], "hidden".into()),
        (
            "tries",
            [&good[..], &[secret()]].concat(),
            "false 0 nil \"\" hidden".into(),
        ),
        (
            "boxed",
            vec![Value::Record(vec![secret()])],
            "hidden".into(),
        ),
        // The box says of itself that something private is in it, and not where.
        (
            "accounts",
            vec![Value::List(vec![account()])],
            format!("[{whole}hidden)]"),
        ),
        (
            "keyed",
            vec![Value::Map(vec![(secret(), ada())])],
            "hidden".into(),
        ),
        (
            "named",
            vec![Value::Map(vec![(ada(), session())])],
            "[\"Ada\": (\"Ada\", hidden)]".into(),
        ),
    ];
    for (name, results, _) in &answers {
        it.answers(&format!("more.Auth.{name}"), results);
    }
    let events = [
        ("came", secret(), "hidden".to_string()),
        (
            "many",
            Value::List(vec![session()]),
            "[(\"Ada\", hidden)]".into(),
        ),
        ("box", Value::Record(vec![secret()]), "hidden".into()),
        (
            "keys",
            Value::Map(vec![(secret(), Value::Int(1))]),
            "hidden".into(),
        ),
        ("account", account(), format!("{whole}hidden)")),
        ("viewed", secret(), "hidden".into()),
        ("seen", account(), format!("{whole}hidden)")),
    ];
    for (name, value, _) in &events {
        let (event, inputs) = (format!("more.Auth.{name}"), vec![value.clone()]);
        it.hear(News::Happened {
            event: event.clone(),
            inputs: inputs.clone(),
        });
        it.hear(News::Wakes {
            number: 1,
            most: Duration::from_secs(9),
            event,
            inputs,
        });
        it.wait(0);
    }
    // It shows something private, and what it does isn't.
    it.write(SECRET, SECRET);
    it.hear(News::Background);
    assert!(it.phone.troubles.is_empty(), "{:?}", it.phone.troubles);
    it.app.flush(&mut it.phone);
    let text = it.app.recorded(0).to_string();
    assert!(!text.contains(SECRET), "{text}");
    let all = lines(&mut it);
    let has = |line: String| assert!(all.contains(&line), "{line}\n{all:#?}");
    for (name, _, written) in answers {
        has(format!("5000 answer more.Auth.{name} 1 {written}"));
    }
    for (name, _, written) in events {
        has(format!("5000 happened more.Auth.{name} {written}"));
        has(format!("5000 wakes more.Auth.{name} 9000 {written}"));
    }
    let count = |line: &str| all.iter().filter(|it| *it == line).count();
    assert_eq!(count("5000 typed AT hidden"), 2, "{all:#?}");
    assert_eq!(count("5000 tap hidden"), 1, "{all:#?}");
    drop(it);
    let mut it = runs(app, plugin, &files);
    let text = it.app.recorded(0).to_string();
    assert!(!text.contains(SECRET), "{text}");
    let all = lines(&mut it);
    let has = |line: &str| assert!(all.iter().any(|it| it.starts_with(line)), "{all:#?}");
    has("saved main.kept hidden");
    has("saved main.accounts [@");
}

/// How many letters a password has, and how many keys of a PIN pad were tapped, says a lot about them.
#[test]
fn nobody_can_count_what_is_hidden() {
    let app = r#"
        use more
        state password: private text = ""
        state pin: private text = ""
        screen Home() {
          input(value: password, hint: "Password", secret: true) { new => password = new }
          button("1") { pin = "{pin}1" }
          button("2") { pin = "{pin}2" }
          button("In") { more.Web.send(pin) }
          button("Last") {
            pin = "{pin}3"
            more.Web.send(pin)
          }
        }
        fn main() { open(Home()) }
    "#;
    let plugin = "pub effect Web { send(what: private text) }";
    let typed = |letters: usize, keys: &[&str]| {
        let mut it = runs(app, plugin, &Pretend::new(0));
        for end in 1..=letters {
            let by = if end > 1 { "" } else { "Password" };
            it.write(&"x".repeat(end), by);
        }
        keys.iter().for_each(|key| it.press(key));
        it.press("In");
        keys.iter().for_each(|key| it.press(key));
        it.press("Last");
        lines(&mut it)
    };
    let want = [
        "5000 focus AT 1",
        "5000 typed AT hidden",
        "5000 tap hidden",
        "5000 tap AT 500 500",
        "> tell more.Web.send",
        "5000 tap hidden",
        "> tell more.Web.send",
    ];
    assert_eq!(typed(3, &["1"]), want);
    assert_eq!(typed(9, &["1", "1", "2", "1"]), want);
}

/// Such as an answer of `Os.run`. Its cases share their places, so the same place is private in one of them and not in the next.
#[test]
fn only_the_private_case_of_an_enum_is_hidden() {
    let files = Pretend::new(0);
    let plugin = r#"
        pub enum Tree { No, Leaf(it: private text), Fork(name: text, all: [Tree]), By(all: [text: Tree]) }
        pub type Grown { by: text, tree: Tree }
        pub effect Trees {
          get() -> [Tree]
          tries() -> [Tree]!
          locked() -> private Tree
          on grown: Grown
          on tree: Tree
        }
    "#;
    let app = r#"
        use more
        saved kept: [more.Tree] = []
        saved one: more.Tree = .No
        state shown = ""
        on more.Trees.grown { it => shown = it.by }
        on more.Trees.tree { it => one = it }
        screen Home() {
          text("{shown} {one == .No}")
          button("Get") { kept = more.Trees.get() }
          button("Try") { kept = more.Trees.tries() else { return } }
          button("Lock") { let it = more.Trees.locked() }
          button("Key") { kept = [.Fork("a", all: [.Leaf("s3cr3t")])] }
          button("Plain") { kept = [.Fork("a", all: [.No])] }
        }
        fn main() { open(Home()) }
    "#;
    let module = load(&module_with(app, plugin)).unwrap();
    let effects = module.effects.iter().map(|it| &*it.name);
    let named = |name: &str| effects.clone().find(|it| it.contains(name)).unwrap();
    assert_eq!(named("get"), "more.Trees.get ~");
    assert_eq!(named("locked"), "more.Trees.locked ~0");
    let mut it = runs(app, plugin, &files);
    let text = |it: &str| Value::Text(it.into());
    // Which case, a text, a list and a map.
    let tree = |case: i64, words: &str, all: Vec<Value>, by: Vec<(Value, Value)>| {
        Value::Record(vec![
            Value::Int(case),
            text(words),
            Value::List(all),
            Value::Map(by),
        ])
    };
    let leaf = || tree(1, SECRET, vec![], vec![]);
    let fork = || tree(2, "oak", vec![leaf(), tree(0, "", vec![], vec![])], vec![]);
    let by = || {
        tree(
            3,
            "",
            vec![],
            vec![(text("a"), leaf()), (text("b"), fork())],
        )
    };
    let (leaf_is, fork_is) = (
        "(1, hidden, [], [])",
        "(2, \"oak\", [(1, hidden, [], []), (0, \"\", [], [])], [])",
    );
    let by_is = format!("(3, \"\", [], [\"a\": {leaf_is}, \"b\": {fork_is}])");
    it.press("Get");
    it.answers("more.Trees.get", &[Value::List(vec![leaf(), fork(), by()])]);
    it.press("Try");
    let tried = [
        Value::Bool(true),
        Value::Int(0),
        Value::Nil,
        text(""),
        Value::List(vec![fork()]),
    ];
    it.answers("more.Trees.tries", &tried);
    it.press("Lock");
    it.answers("more.Trees.locked", &[fork()]);
    for (event, value) in [
        ("grown", Value::Record(vec![text("Ada"), fork()])),
        ("tree", leaf()),
    ] {
        it.hear(News::Happened {
            event: format!("more.Trees.{event}"),
            inputs: vec![value],
        });
    }
    it.press("Key");
    it.press("Plain");
    it.app.flush(&mut it.phone);
    let said = it.app.recorded(0).to_string();
    assert!(!said.contains(SECRET), "{said}");
    let all = lines(&mut it);
    for want in [
        format!("5000 answer more.Trees.get 1 [{leaf_is}, {fork_is}, {by_is}]"),
        format!("5000 answer more.Trees.tries 1 true 0 nil \"\" [{fork_is}]"),
        "5000 answer more.Trees.locked 1 hidden".into(),
        format!("5000 happened more.Trees.grown (\"Ada\", {fork_is})"),
        format!("5000 happened more.Trees.tree {leaf_is}"),
        // It may be a key of a PIN pad.
        "5000 tap hidden".into(),
    ] {
        assert!(all.contains(&want), "{want}\n{all:#?}");
    }
    assert_eq!(all.last().unwrap(), "5000 tap AT 500 500");
    drop(it);
    let mut it = runs(app, plugin, &files);
    let said = it.app.recorded(0).to_string();
    assert!(!said.contains(SECRET), "{said}");
    let mut all = lines(&mut it);
    all.sort();
    let want = [
        "saved main.kept [(2, \"a\", [(0, \"\", [], [])], [])]",
        "saved main.one (1, hidden, [], [])",
    ];
    assert_eq!(all, want);
}

#[test]
fn a_move_that_changes_nothing_is_written_once() {
    let mut it = runs(
        r#"
        state all = 0..1000
        state far = 0.0
        screen Home() {
          list(all) { at => text("Row {at}") }
        }
        fn main() { open(Home()) }
        "#,
        "",
        &Pretend::new(0),
    );
    let nodes = &it.phone.window.screen.nodes;
    let list = *nodes
        .iter()
        .find(|(_, node)| node.scroll.is_some())
        .unwrap()
        .0;
    let scroll = |it: &mut Runs, to: i32| {
        let mut event = vec![SCROLLED];
        event.extend(list.to_le_bytes());
        event.extend([0i32.to_le_bytes(), to.to_le_bytes()].concat());
        it.deliver(&event);
        it.wait(10);
    };
    for to in [30, 100, 990] {
        scroll(&mut it, to);
    }
    // It waits, because the next one can still take its place.
    assert!(lines(&mut it).is_empty());
    scroll(&mut it, 1000);
    it.hear(News::Active);
    let want = ["5030 scrolled AT row 50 0", "5040 active"];
    assert_eq!(lines(&mut it), want);
}

#[test]
fn what_a_native_view_calls_is_written_down() {
    let mut it = runs(
        r#"
        use more
        state shown = ""
        screen Home() {
          text("here {shown}")
          more.Pad(words: "a", typed: it => { shown = it }, secret: it => { shown = "more" })
        }
        fn main() { open(Home()) }
        "#,
        r#"pub view Pad(words: text, typed: (text) -> nil, secret: (private text) -> nil) {
          phone("Pad", words: words, typed: typed, secret: secret)
        }"#,
        &Pretend::new(0),
    );
    let mut nodes = it.phone.window.screen.nodes.iter();
    let is_pad = |node: &Option<Content>| matches!(node, Some(Content::Phone { .. }));
    let pad = *nodes.find(|(_, node)| is_pad(&node.content)).unwrap().0;
    let functions = it.app.views().functions(pad);
    assert_eq!(functions.len(), 2);
    for (function, word) in [(functions[0].0, "Ada"), (functions[1].0, SECRET), (99, "x")] {
        let mut event = vec![CALLED];
        event.extend(pad.to_le_bytes());
        event.extend(function.to_le_bytes());
        drip_engine::values::put_all(&mut event, &[Value::Text(word.into())]);
        it.deliver(&event);
    }
    assert!(it.shows("here more"));
    let want = ["5000 called AT 0 \"Ada\"", "5000 called AT 1 hidden"];
    assert_eq!(lines(&mut it), want);
}

#[test]
fn what_a_view_hears_is_written_down() {
    let mut it = runs(
        r#"
        use more
        state shown = ""
        screen Home() {
          text("here {shown}")
          on more.Scanner.code { code => shown = code }
          on more.Scanner.login { it => shown = it.user }
          on more.Scanner.word { it => shown = "a word" }
        }
        fn main() { open(Home()) }
        "#,
        r#"
        pub type Login { user: text, word: private text }
        pub effect Scanner { on code: text  on login: Login  on word: private text }
        "#,
        &Pretend::new(0),
    );
    let text = |it: &str| Value::Text(it.into());
    let login = Value::Record(vec![text("Ada"), text(SECRET)]);
    for (event, value, shown) in [
        ("code", text("42"), "here 42"),
        ("login", login, "here Ada"),
        ("word", text(SECRET), "here a word"),
    ] {
        it.hear(News::Happened {
            event: format!("more.Scanner.{event}"),
            inputs: vec![value],
        });
        assert!(it.shows(shown));
    }
    let want = [
        "5000 happened more.Scanner.code \"42\"",
        "5000 happened more.Scanner.login (\"Ada\", hidden)",
        "5000 happened more.Scanner.word hidden",
    ];
    assert_eq!(lines(&mut it), want);
}

#[test]
fn it_ends_when_it_is_large() {
    let mut it = runs(
        r#"
        use more
        state page = ""
        screen Home() {
          text(page)
          button("Load") { page = more.Web.get() }
        }
        fn main() { open(Home()) }
        "#,
        "pub effect Web { get() -> text }",
        &Pretend::new(0),
    );
    for _ in 0..5 {
        it.press("Load");
        it.answers("more.Web.get", &[Value::Text("x".repeat(MOST / 4))]);
    }
    let text = it.app.recorded(0).to_string();
    assert!(text.len() < MOST + 10);
    assert!(
        text.ends_with("> ask more.Web.get 4\nfull\n"),
        "{}",
        &text[text.len() - 90..]
    );
}

#[test]
fn before_anybody_agreed_nothing_that_they_type_is_there() {
    let app = r#"
        use more
        state name = ""
        state got = ""
        screen Home() {
          input(value: name, hint: "Name") { new => name = new }
          button("Load") { name = more.Web.get() }
          button("Now") { got = Replay.now() ?? "nothing" }
          button("Lately") { got = Replay.lately() ?? "nothing" }
          text(got)
        }
        fn main() { open(Home()) }
    "#;
    let plugin = "pub effect Web { get() -> text }";
    let gives = |to: To, asks: &str| {
        let mut it = runs_to(app, plugin, &Pretend::new(0), to);
        it.write("A", "Name");
        it.write("Ad", "A");
        it.press("Load");
        it.answers("more.Web.get", &[Value::Text("Bo".into())]);
        it.press(asks);
        it.phone.window.screen.to_string()
    };
    let lately = gives(To::Memory, "Lately");
    for part in ["lately\\n", "hidden", "ask more.Web.get 1", "Bo"] {
        assert!(lately.contains(part), "{part}\n{lately}");
    }
    assert!(!lately.contains("Ad"), "{lately}");
    assert_eq!(lately.matches("typed").count(), 1, "{lately}");
    assert!(gives(To::Memory, "Now").contains("\"nothing\""));
    // A replay of it gives the app the same.
    assert!(gives(To::Replay { lately: true }, "Now").contains("\"nothing\""));
    assert!(gives(To::Replay { lately: true }, "Lately").contains("typed"));
    assert!(gives(To::Replay { lately: false }, "Now").contains("typed"));
}

/// The step that the developer needs the most.
#[test]
fn what_led_to_the_bug_is_there_when_the_app_hears_of_it() {
    let app = r#"
        use more
        state got = ""
        state all: [int] = []
        screen Home() {
          button("Now") { got = "{all[3]}" }
          button("Later") {
            wait(1s)
            got = "{all[3]}"
          }
          text(more.said())
        }
        fn main() { open(Home()) }
    "#;
    let plugin = r#"
        state report = ""
        answer Bugs { found(bug: text, release: text) { report = Replay.lately() ?? "nothing" } }
        pub fn said() -> text { return report }
    "#;
    for (press, step) in [("Now", "5000 tap"), ("Later", "6000 wake")] {
        for to in [To::Memory, To::Replay { lately: true }] {
            let mut it = runs_to(app, plugin, &Pretend::new(0), to);
            it.press(press);
            it.wait(1000);
            let shown = it.phone.window.screen.to_string();
            let (_, last) = shown.split_once(step).expect(&shown);
            assert!(last.contains("\\n> bug Range"), "{press}\n{shown}");
        }
    }
}

#[test]
fn a_long_start_keeps_its_beginning_and_the_newest_lines() {
    let app = r#"
        use more
        state page = ""
        state taps = 0
        screen Home() {
          text("{page.len} {taps}")
          button("Load") { page = more.Web.get() }
          button("Tap") { taps += 1 }
        }
        fn main() { open(Home()) }
    "#;
    let plugin = "pub effect Web { get() -> text }";
    let mut it = runs_to(app, plugin, &Pretend::new(0), To::Memory);
    let lately = |it: &mut Runs| it.app.replays().text(Which::Lately).unwrap();
    for _ in 0..5 {
        it.press("Load");
        // Letters of two bytes, so that a line is also cut between them.
        let page = "é".repeat(MOST_IN_MEMORY / 8);
        it.answers("more.Web.get", &[Value::Text(page)]);
    }
    let text = lately(&mut it);
    let (first, newest) = text.split_once("\nfull\n").unwrap();
    assert!(first.starts_with("drip replay 1\n") && first.len() <= MOST_IN_MEMORY);
    assert!(
        newest.starts_with("5000 answer more.Web.get 4 "),
        "{newest}"
    );
    assert_eq!(newest.matches("é ..\n").count(), 2, "{newest}");
    (0..3000).for_each(|_| it.press("Tap"));
    let text = lately(&mut it);
    let (same, newest) = text.split_once("\nfull\n").unwrap();
    assert_eq!(same.len(), first.len());
    assert!(newest.len() <= NEWEST && newest.len() > NEWEST / 2);
    assert!(newest.starts_with("5000 tap ") && newest.ends_with(" 500 500\n"));
}

#[test]
fn a_new_start_keeps_the_one_before() {
    let folder = std::env::temp_dir().join(format!("drip-replay-{}", std::process::id()));
    let files = Files::new(&folder);
    let write = |text: &str| {
        let (mut file, before) = files.begin().unwrap();
        file.write_all(text.as_bytes()).unwrap();
        before
    };
    assert!(files.begin().is_none(), "nobody asked for it");
    files.record(true).unwrap();
    assert!(!write("0 start\n3 window 1\n4 tap 1\n"));
    assert!(write("0 start\n5 job main.Sync 9\n"));
    // That was a job without a screen, so the one before it is still the last that a user saw.
    assert!(write("0 start\n3 window 1\n"));
    assert_eq!(
        files.read("before").unwrap(),
        "0 start\n3 window 1\n4 tap 1\n"
    );
    assert_eq!(files.read("now").unwrap(), "0 start\n3 window 1\n");
    files.record(false).unwrap();
    assert!(!folder.join("replay").exists());
    files.record(false).unwrap();
    fs::remove_dir_all(&folder).unwrap();
}

/// How long the engine takes for each event, alone and while it writes them down:
/// `cargo test --release -p drip-android -- --ignored --nocapture what_it_costs`.
#[test]
#[ignore = "it only measures"]
fn what_it_costs() {
    let app = r#"
        state name = ""
        state taps = 0
        state all = 0..1000
        screen Home() {
          input(value: name, hint: "Name") { new => name = new }
          button("Tap") { taps += 1 }
          text("{taps} {name}")
          list(all) { at => text("Row {at}") }
        }
        fn main() { open(Home()) }
    "#;
    let module = module_with(app, "");
    let path = std::env::temp_dir().join(format!("drip-cost-{}", std::process::id()));
    let mut times: HashMap<(&str, usize), Vec<f64>> = HashMap::new();
    for round in 0..12 {
        for on in [0, 1, 2].map(|it| (it + round) % 3) {
            let replays = match on {
                0 => Replays::default(),
                1 => recorder(&module, To::File(File::create(&path).unwrap())),
                _ => recorder(&module, To::Memory),
            };
            let mut it = Runs::with(&module, None, replays);
            let nodes = &it.phone.window.screen.nodes;
            let list = nodes.iter().find(|(_, node)| node.scroll.is_some());
            let list = *list.unwrap().0;
            let mut each = |what, run: &mut dyn FnMut(&mut Runs, i32)| {
                let began = std::time::Instant::now();
                (0..1000).for_each(|at| run(&mut it, at));
                let took = began.elapsed().as_secs_f64() * 1000.0;
                times.entry((what, on)).or_default().push(took);
            };
            each("a tap", &mut |it, _| it.press("Tap"));
            each("a letter", &mut |it, at| {
                let by = if at == 0 { "Name" } else { "" };
                it.write(if at % 2 == 0 { "Ada" } else { "Bo" }, by);
            });
            each("a step of a scroll", &mut |it, at| {
                let mut event = vec![SCROLLED];
                event.extend(list.to_le_bytes());
                event.extend([0i32.to_le_bytes(), (at * 20).to_le_bytes()].concat());
                it.deliver(&event);
            });
        }
    }
    for what in ["a tap", "a letter", "a step of a scroll"] {
        let [off, on, lately] = [0, 1, 2].map(|on| {
            let times = times.get_mut(&(what, on)).unwrap();
            times.sort_by(f64::total_cmp);
            times[times.len() / 2]
        });
        println!("{what}: {off:.2} µs, written down {on:.2} µs, only in memory {lately:.2} µs");
    }
    fs::remove_file(path).unwrap();
}
