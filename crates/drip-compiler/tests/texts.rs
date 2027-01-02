//! Texts in several languages: what `tr` gives in each, and the mistakes in `tr` and in the files of the translators.

use drip_code::border::{APP, Interpreter, Value};
use drip_compiler::typed::{App, DeclKind};
use drip_compiler::{
    Source, Texts, build, build_for, build_to_run, check, check_and_make, missing, translate,
    untranslated,
};
use drip_engine::live::{End, Live, Out, Outside};
use drip_engine::window::{Letters, Window};
use drip_vm::{Limits, Vm};
use live::Outcome;
use std::num::IntErrorKind;

#[path = "../../drip/src/live.rs"]
mod live;
#[path = "../../drip/src/maker.rs"]
mod maker;

const LIMITS: Limits = Limits {
    steps: 10_000_000,
    depth: 10_000,
    copies: 10_000_000,
    bytes: 1 << 26,
    event: 1 << 20,
};

/// What `main` gives, or the mistakes.
fn run(text: &str, texts: &[(&str, &str)]) -> String {
    let sources = [Source {
        name: "main",
        text,
        plugin: false,
    }];
    let names: Vec<String> = texts
        .iter()
        .map(|it| format!("texts/{}.txt", it.0))
        .collect();
    let mut files = vec![("main", text)];
    files.extend(names.iter().zip(texts).map(|(name, it)| (&**name, it.1)));
    let shown = |errors: &[drip_compiler::Error]| {
        let errors: Vec<String> = errors.iter().map(|it| it.show_in(&files)).collect();
        errors.join("\n")
    };
    let checked = check(&sources);
    let Some(mut app) = checked.app else {
        return shown(&checked.errors);
    };
    let texts: Vec<Texts> = texts
        .iter()
        .map(|&(language, text)| Texts { language, text })
        .collect();
    let errors = translate(&mut app, &texts);
    if !errors.is_empty() {
        return shown(&errors);
    }
    let main = app
        .decls
        .iter()
        .position(|decl| decl.name == "main" && matches!(decl.kind, DeclKind::Fn(_)))
        .expect("the program has a `main`");
    let mut built = match build_to_run(&app, &[main]) {
        Ok(built) => built,
        Err(errors) => return shown(&errors),
    };
    if let Err(errors) = &built.runs[0].func {
        return shown(errors);
    }
    let mut time = live::MadeUp { left: 1000 };
    let start = built.runs[0].start.clone();
    match live::run(built.module.clone(), &start, LIMITS, &mut time) {
        Outcome::Gave(results) => match built.show(main, &results) {
            Ok(text) => text,
            Err(message) => format!("error {message}"),
        },
        Outcome::Bug(failure) => format!("bug {:?}", failure.bug),
        Outcome::Needs(effect) => format!("needs {effect}"),
        Outcome::Stopped | Outcome::TooLong(_) => "stopped".into(),
    }
}

/// What `body` gives in each of these languages, with the original first.
fn says(body: &str, texts: &[(&str, &str)]) -> Vec<String> {
    let mut all = vec!["en"];
    all.extend(texts.iter().map(|it| it.0));
    let one = |language: &&str| {
        let text = format!(
            "fn main() -> text {{\n  let name = \"Asha\"\n  Language.use(\"{language}\")\n  return {body}\n}}"
        );
        let given = run(&text, texts);
        given.trim_matches('"').to_string()
    };
    all.iter().map(one).collect()
}

#[test]
fn a_text_is_in_the_language_of_the_app() {
    let texts = [
        ("hi", "Hello {name}\n  = {name}, नमस्ते\n\nNot used\n  = X\n"),
        // Not translated yet.
        ("de", "Hello {name}\n  =\n"),
        ("fr", ""),
        ("pt-BR", "Hello {name}\r\n\t=Oi {  name }\r\n"),
    ];
    assert_eq!(
        says("tr(\"Hello {name}\")", &texts),
        [
            "Hello Asha",
            "Asha, नमस्ते",
            "Hello Asha",
            "Hello Asha",
            "Oi Asha"
        ]
    );
    assert_eq!(says("tr(\"Hello {name}\")", &[]), ["Hello Asha"]);
}

#[test]
fn a_value_is_worked_out_once_and_can_be_anywhere() {
    let texts = [(
        "de",
        "{next()}, {next()}, {name}\n  = {name}: {next()} \\{b} \\\\ \"q\"\\n{next()}",
    )];
    let text = "state n = 0\nfn next() -> int {\n  n += 1\n  return n\n}\nfn main() -> [text] {\n  let name = \"Asha\"\n  \
        let first = tr(\"{next()}, {next()}, {name}\")\n  Language.use(\"de\")\n  return [first, tr(\"{next()}, {next()}, {name}\"), \"{n}\"]\n}";
    assert_eq!(
        run(text, &texts),
        "[\"1, 1, Asha\", \"Asha: 3 {b} \\\\ \\\"q\\\"\\n3\", \"4\"]"
    );
}

#[test]
fn about_tells_two_meanings_apart() {
    let texts = [(
        "de",
        "Off\n  about a switch\n  = Aus\n\nOff\n  about a day without work\n  = Frei\n\nOff\n  = Weg\n",
    )];
    let body = "tr(\"Off\", about: \"a switch\") + tr(\"Off\") + tr(\"Off\", about: \"a day without work\")";
    let body = body.replace(") + ", ")}{").replace(
        "tr(\"Off\", about: \"a switch\")}",
        "{tr(\"Off\", about: \"a switch\")}",
    );
    assert_eq!(
        says(&format!("\"{body}}}\""), &texts),
        ["OffOffOff", "AusWegFrei"]
    );
}

/// A text for each of these numbers.
fn counted(language: &str, text: &str, numbers: &str) -> String {
    let source = format!(
        "fn main() -> text {{\n  Language.use(\"{language}\")\n  return {numbers}.map(n => tr(\"{{n}} files\", one: \"One file\")).join(\"|\")\n}}"
    );
    let texts = [(language, text)];
    let texts = if language == "en" { &[][..] } else { &texts };
    run(&source, texts).trim_matches('"').to_string()
}

#[test]
fn a_number_picks_the_form() {
    assert_eq!(
        counted("en", "", "[0, 1, 2, -1, -5]"),
        "0 files|One file|2 files|One file|-5 files"
    );
    let arabic = "{n} files\n  zero = Z\n  one = O\n  two = T\n  few = {n}f\n  many = {n}m\n  other = {n}x\n";
    assert_eq!(
        counted(
            "ar",
            arabic,
            "[0, 1, 2, 3, 10, 11, 99, 100, 102, 103, 111, -4]"
        ),
        "Z|O|T|3f|10f|11m|99m|100x|102x|103f|111m|-4f"
    );
    let japanese = "{n} files\n  other = {n}個\n";
    assert_eq!(counted("ja", japanese, "[0, 1, 5]"), "0個|1個|5個");
    let polish = "{n} files\n  one = {n} plik\n  few = {n} pliki\n  many = {n} plików\n";
    assert_eq!(
        counted("pl", polish, "[1, 2, 5, 12, 22, 25]"),
        "1 plik|2 pliki|5 plików|12 plików|22 pliki|25 plików"
    );
}

/// The samples of CLDR 46 for whole numbers, and what each language says for them.
const SAMPLES: [(&str, &[(&str, &str)]); 24] = [
    ("fr", &[("one", "0, 1"), ("other", "2, 17, 100, 1000")]),
    ("de", &[("one", "1"), ("other", "0, 2, 16, 100, 1000000")]),
    (
        "tzm",
        &[
            ("one", "0, 1, 11, 24, 99"),
            ("other", "2, 10, 100, 106, 1000"),
        ],
    ),
    (
        "is",
        &[
            ("one", "1, 21, 71, 101, 1001"),
            ("other", "0, 2, 11, 16, 111, 1000"),
        ],
    ),
    (
        "fil",
        &[
            ("one", "0, 1, 2, 3, 5, 7, 8, 10, 13, 15, 100"),
            ("other", "4, 6, 9, 14, 104, 1004"),
        ],
    ),
    (
        "lv",
        &[
            ("zero", "0, 10, 11, 19, 20, 111, 1000"),
            ("one", "1, 21, 101, 1001"),
            ("other", "2, 9, 22, 102"),
        ],
    ),
    (
        "lag",
        &[("zero", "0"), ("one", "1"), ("other", "2, 17, 1000")],
    ),
    (
        "he",
        &[("one", "1"), ("two", "2"), ("other", "0, 3, 17, 100")],
    ),
    (
        "shi",
        &[("one", "0, 1"), ("few", "2, 10"), ("other", "11, 26, 1000")],
    ),
    (
        "ro",
        &[
            ("one", "1"),
            ("few", "0, 2, 16, 101, 119, 1001"),
            ("other", "20, 35, 100, 120, 1000"),
        ],
    ),
    (
        "ru",
        &[
            ("one", "1, 21, 101, 1001"),
            ("few", "2, 4, 22, 104, 1002"),
            ("many", "0, 5, 11, 12, 14, 19, 100, 111, 112"),
        ],
    ),
    (
        "hr",
        &[
            ("one", "1, 21, 101"),
            ("few", "2, 4, 22, 104"),
            ("other", "0, 5, 11, 12, 19, 100"),
        ],
    ),
    (
        "lt",
        &[
            ("one", "1, 21, 81, 101"),
            ("few", "2, 9, 22, 29, 102"),
            ("other", "0, 10, 11, 12, 20, 30, 111"),
        ],
    ),
    (
        "cs",
        &[("one", "1"), ("few", "2, 4"), ("other", "0, 5, 22, 100")],
    ),
    (
        "sl",
        &[
            ("one", "1, 101, 201"),
            ("two", "2, 102"),
            ("few", "3, 4, 103, 104"),
            ("other", "0, 5, 19, 100, 105"),
        ],
    ),
    (
        "gd",
        &[
            ("one", "1, 11"),
            ("two", "2, 12"),
            ("few", "3, 10, 13, 19"),
            ("other", "0, 20, 21, 100, 111"),
        ],
    ),
    (
        "gv",
        &[
            ("one", "1, 11, 21, 101"),
            ("two", "2, 12, 102"),
            ("few", "0, 20, 40, 100, 120"),
            ("other", "3, 10, 13, 23, 103"),
        ],
    ),
    (
        "br",
        &[
            ("one", "1, 21, 31, 101"),
            ("two", "2, 22, 102"),
            ("few", "3, 4, 9, 23, 109"),
            ("many", "1000000"),
            (
                "other",
                "0, 5, 8, 10, 11, 12, 13, 71, 72, 79, 91, 99, 100, 1000",
            ),
        ],
    ),
    (
        "ga",
        &[
            ("one", "1"),
            ("two", "2"),
            ("few", "3, 6"),
            ("many", "7, 10"),
            ("other", "0, 11, 25, 100"),
        ],
    ),
    (
        "mt",
        &[
            ("one", "1"),
            ("two", "2"),
            ("few", "0, 3, 10, 103, 109"),
            ("many", "11, 19, 111, 117"),
            ("other", "20, 35, 100, 101, 102"),
        ],
    ),
    (
        "ar",
        &[
            ("zero", "0"),
            ("one", "1"),
            ("two", "2"),
            ("few", "3, 10, 103, 110"),
            ("many", "11, 26, 99, 111"),
            ("other", "100, 102, 200, 1000"),
        ],
    ),
    (
        "cy",
        &[
            ("zero", "0"),
            ("one", "1"),
            ("two", "2"),
            ("few", "3"),
            ("many", "6"),
            ("other", "4, 5, 7, 20, 100"),
        ],
    ),
    (
        "kw",
        &[
            ("zero", "0"),
            ("one", "1"),
            (
                "two",
                "2, 22, 142, 1000, 20000, 40000, 80000, 100000, 1000000100000",
            ),
            ("few", "3, 23, 143, 1003"),
            ("many", "21, 41, 101, 1001"),
            ("other", "4, 19, 100, 21000, 30000, 1000000"),
        ],
    ),
    ("zh", &[("other", "0, 1, 2, 100")]),
];

#[test]
fn every_rule_says_what_unicode_says() {
    std::thread::scope(|scope| {
        for (language, forms) in SAMPLES {
            scope.spawn(move || {
                let names = forms
                    .iter()
                    .map(|(name, _)| format!("  {name} = {name}{{n}}\n"));
                let text = format!("{{n}} files\n{}", names.collect::<String>());
                for (name, numbers) in forms {
                    let want: Vec<String> =
                        numbers.split(", ").map(|n| format!("{name}{n}")).collect();
                    let given = counted(language, &text, &format!("[{numbers}]"));
                    assert_eq!(given, want.join("|"), "{language}");
                }
            });
        }
    });
}

#[test]
fn the_message_of_an_error_is_translated_too() {
    let text = "enum No { Money \"There is no money left\" }\n\
        fn pay() -> int!No { fail(.Money) }\nfn main() -> text {\n  Language.use(\"de\")\n  \
        let paid = pay() else e { return e.message }\n  return \"{paid}\"\n}";
    let german = "There is no money left\n  = Es ist kein Geld mehr da\n";
    assert_eq!(run(text, &[("de", german)]), "\"Es ist kein Geld mehr da\"");
}

/// The text of a rule is for people too, also one with a number in it, and when the field is private.
#[test]
fn the_text_of_a_rule_is_translated_too() {
    let text = "let most = 4\n\
        type Trip {\n  leave: int\n  back: int\n  people: int\n  pin: private text\n  \
        rule back > leave, \"Come back after you leave\"\n  \
        rule people <= most, tr(\"At most {most} people\", one: \"One at most\")\n  \
        rule pin.len == 4, \"4 digits\"\n}\n\
        fn trip(back: int, people: int, pin: private text) -> text {\n  \
        let trip = Trip { leave: 1, back, people, pin } else err { return err.message }\n  \
        return \"{trip.people}\"\n}\n\
        fn main() -> [text] {\n  Language.use(\"de\")\n  \
        return [trip(1, 1, \"1234\"), trip(2, 5, \"1234\"), trip(2, 1, \"1\"), trip(2, 1, \"1234\")]\n}";
    let german = "Come back after you leave\n  = Komm nach der Abfahrt zurück\n\n\
        At most {most} people\n  one = Höchstens einer\n  other = Höchstens {most} Leute\n\n\
        4 digits\n  = 4 Ziffern\n";
    assert_eq!(
        run(text, &[("de", german)]),
        "[\"Komm nach der Abfahrt zurück\", \"Höchstens 4 Leute\", \"4 Ziffern\", \"1\"]"
    );
}

#[test]
fn an_app_knows_its_languages() {
    let text = "fn main() -> [text] {\n  let first = Language.now()\n  Language.use(first)\n  \
        for name in [\"xx\", \"de\"] { Language.use(name) }\n  var all = Language.all()\n  all.push(first)\n  all.push(Language.now())\n  return all\n}";
    assert_eq!(
        run(text, &[("hi", ""), ("de", "")]),
        "[\"en\", \"hi\", \"de\", \"en\", \"de\"]"
    );
}

/// The one mistake of a program, without the lines that show it.
fn mistake(text: &str, texts: &[(&str, &str)]) -> String {
    let given = run(text, texts);
    let lines = given.lines().filter(|line| {
        let start = line.trim_start();
        !start.starts_with('|') && !start.starts_with(|c: char| c.is_ascii_digit())
    });
    lines
        .map(|line| format!("{line}\n"))
        .collect::<String>()
        .trim()
        .to_string()
}

#[test]
fn a_mistake_in_tr_says_what_to_write() {
    for (body, want) in [
        (
            "tr(name)",
            "main:3:13: E091: What `tr` gets has to be a text that is written right here, because the build looks for all of them\n  \
             Fix: write it as `tr(\"..\")`. When there are several, put `tr` around each where it's written",
        ),
        (
            "tr(\"\")",
            "main:3:13: E091: There is nothing to translate in this text",
        ),
        (
            "tr(\" {name}\")",
            "main:3:13: E091: A text to translate can't begin or end with a space, which nobody sees in a file\n  \
             Fix: put it outside, as in `\"{tr(\"Name\")} \"`, or use a `gap`",
        ),
        (
            "tr(\"{name} files\", one: \"One file\")",
            "main:3:34: E091: `one:` is for a text with a whole number in it, which says how many there are\n  \
             Fix: leave it out, or put the number into the text",
        ),
        (
            "tr(\"{n} files\", one: \"{name}\")",
            "main:3:31: E091: `{name}` isn't in the text itself\n  \
             Fix: both have the same values, only the number can be left out here",
        ),
        (
            "tr(\"Off\", about: name)",
            "main:3:27: E091: `about:` is for the translator, so it's a plain text on one line\n  \
             Fix: write what the text means, such as `\"a day off\"`",
        ),
    ] {
        let text =
            format!("fn main() -> text {{\n  let name = \"a\"; let n = 2\n  return {body}\n}}")
                .replace("; ", "\n  ");
        let text = text.replacen("\n  let n = 2", "", usize::from(!body.contains("{n}")));
        let want = if body.contains("{n}") {
            want.replace("main:3", "main:4")
        } else {
            want.into()
        };
        assert_eq!(mistake(&text, &[]), want);
    }
    let twice = "fn main() -> text {\n  let n = 2\n  let a = tr(\"{n} files\")\n  return tr(\"{n} files\", one: \"One file\")\n}";
    assert_eq!(
        mistake(twice, &[]),
        "main:4:10: E091: This text is there twice, and only one of them has `one:`\n  main:3:11: the other one\n  \
         Fix: give both the same `one:`. When they mean different things, one gets an `about:`"
    );
}

#[test]
fn a_mistake_of_a_translator_says_what_to_write() {
    let source = "fn main() -> text {\n  let (n, name) = (2, \"a\")\n  return \"{tr(\"{n} files for {name}\", one: \"One file for {name}\")}{tr(\"Save\")}\"\n}";
    let source = source.replace(
        "let (n, name) = (2, \"a\")",
        "let n = 2\n  let name = \"a\"",
    );
    for (language, text, want) in [
        (
            "ru",
            "{n} files for {name}\n  one = {n} для {name}\n",
            "texts/ru.txt:1:1: E092: `ru` also needs `few` and `many` here\n  Fix: add below it:\n  few = ..\n  many = ..",
        ),
        (
            "de",
            "{n} files for {name}\n  one = Eine\n  other = {n} für {name}\n",
            "texts/de.txt:2:9: E092: This leaves out `{name}` of the original\n  Fix: put it where it belongs in the sentence",
        ),
        (
            "de",
            "Save\n  = {Sichern}\n",
            "texts/de.txt:2:5: E092: The original has no value `{Sichern}`\n  Fix: a brace in the text itself is written `\\{`",
        ),
        (
            "de",
            "{n} files for {name}\n  few = {n}\n",
            "texts/de.txt:2:3: E092: `de` has no form `few` for whole numbers\n  Fix: it has `one` and `other`",
        ),
        (
            "de",
            "Save\n  one = Sichern\n",
            "texts/de.txt:2:3: E092: This text has no forms, so nothing asks for `one`\n  Fix: write `= ..`",
        ),
        (
            "de",
            "Save\n  = Sichern\nSave\n  = Speichern\n",
            "texts/de.txt:3:1: E092: This text is there twice\n  Fix: leave out one of them. When they mean different things, each gets an `about ..`",
        ),
        (
            "de",
            "  = Sichern\n",
            "texts/de.txt:1:3: E092: This belongs to no text\n  Fix: write the original above it, at the start of a line",
        ),
        (
            "de",
            "Save\n  Sichern\n",
            "texts/de.txt:2:3: E092: This line says nothing\n  Fix: write `= ..` for a translation, `other = ..` for one of its forms, or put an original at the start of the line",
        ),
        (
            "xx",
            "",
            "texts/xx.txt:1:1: E092: Nobody knows a language `xx`\n  Fix: name the file by the code of the language, such as `hi.txt` or `pt-BR.txt`",
        ),
        (
            "en",
            "",
            "texts/en.txt:1:1: E092: The texts in the source are the English ones already\n  Fix: change them there. `en-GB.txt` is for another kind of English",
        ),
    ] {
        assert_eq!(mistake(&source, &[(language, text)]), want);
    }
    let text = "fn main() -> text {\n  Language.use(\"hl\")\n  return \"\"\n}";
    assert_eq!(
        mistake(text, &[("hi", "")]),
        "main:2:16: E093: The app has no texts in `hl`, only in `en` and `hi`\n  \
         Fix: add the file `texts/hl.txt`, or take one of `Language.all()`"
    );
}

#[test]
fn a_text_is_not_worked_out_while_building() {
    let given = mistake("let a = tr(\"Save\")\nfn main() -> text { a }", &[]);
    assert!(
        given.starts_with("main:1:9: E055: `tr` uses state"),
        "{given}"
    );
}

fn app(text: &str, texts: &[(&str, &str)]) -> (App, usize) {
    let source = Source {
        name: "main",
        text,
        plugin: false,
    };
    let form = Source {
        name: "form",
        text: include_str!("../../../plugins/form.drip"),
        plugin: true,
    };
    let checked = match text.contains("use form.of") {
        true => check_and_make(&[source, form], &maker::run),
        false => check(&[source]),
    };
    let shown = checked.errors.iter().map(|it| it.show("main", text));
    let shown: String = shown.collect();
    let mut app = checked.app.unwrap_or_else(|| panic!("{shown}"));
    let texts: Vec<Texts> = texts
        .iter()
        .map(|&(language, text)| Texts { language, text })
        .collect();
    let errors = translate(&mut app, &texts);
    assert!(errors.is_empty(), "{errors:?}");
    let main = app.decls.iter().position(|decl| decl.name == "main");
    (app, main.expect("the program has a `main`"))
}

/// A phone with an app on it, as the renderer has to do its half.
struct Phone {
    live: Live<Vm>,
    window: Window,
    /// Each `on App.active`.
    actives: Vec<String>,
    /// Its languages, the best one first, and the one that was picked for this app.
    wants: Vec<&'static str>,
    picked: String,
    asked: usize,
    logged: Vec<String>,
    /// How it writes in each language, after the name of that, and its time zone.
    writes: Vec<(&'static str, String)>,
    zone: Vec<i64>,
}

#[derive(Default)]
struct Said(Vec<Out>);

impl Outside for Said {
    fn say(&mut self, out: Out) {
        self.0.push(out);
    }
}

impl Phone {
    fn new(text: &str, texts: &[(&str, &str)], wants: &[&'static str]) -> Phone {
        let (app, main) = app(text, texts);
        let built = build_for(&app, &[main], &|_, _| true).unwrap();
        for run in &built.runs {
            assert!(run.func.is_ok(), "{:?}", run.func);
        }
        let mut said = Said::default();
        let live = Live::new(Vm::empty(LIMITS), built.module.clone(), None, &mut said);
        let starts = built.module.starts.iter().map(|it| it.name.clone());
        let actives = starts.filter(|it| it.ends_with(" App.active(nil)"));
        let mut phone = Phone {
            live,
            window: Window::default(),
            actives: actives.collect(),
            wants: wants.to_vec(),
            picked: String::new(),
            asked: 0,
            logged: vec![],
            writes: vec![("de", german()), ("hi", hindi())],
            zone: vec![7_200_000],
        };
        phone.does(|live, out| live.tick(out, 1_000));
        phone.does(|live, out| live.deliver(out, &Window::begins()).unwrap());
        // The app is in front before its first frame.
        phone.active();
        phone.start(&built.runs[0].start);
        phone.draw();
        phone
    }

    fn does(&mut self, what: impl FnOnce(&mut Live<Vm>, &mut Said)) {
        let mut said = Said::default();
        self.live.host.clock = NOW;
        what(&mut self.live, &mut said);
        let mut waiting = std::collections::VecDeque::from(said.0);
        while let Some(out) = waiting.pop_front() {
            match out {
                Out::Start {
                    call,
                    effect,
                    inputs,
                } => {
                    let zone = self.zone.iter().map(|&it| Value::Int(it)).collect();
                    let other = match self.live.vm.text(effect) {
                        "Phone.zone" => Some(Value::List(zone)),
                        _ => None,
                    };
                    if let Some(answer) = other {
                        let mut said = Said::default();
                        self.live.answer(&mut said, call, vec![answer]);
                        waiting.extend(said.0);
                        continue;
                    }
                    assert_eq!(self.live.vm.text(effect), "Phone.language");
                    let [Value::Text(pick), Value::List(of)] = &*inputs else {
                        panic!("{inputs:?}");
                    };
                    let of: Vec<&str> = of
                        .iter()
                        .map(|it| match it {
                            Value::Text(it) => it.as_str(),
                            other => panic!("{other:?}"),
                        })
                        .collect();
                    if !pick.is_empty() {
                        self.picked.clone_from(pick);
                    }
                    self.asked += 1;
                    let mut wants =
                        std::iter::once(&*self.picked).chain(self.wants.iter().copied());
                    let best = wants.find(|it| of.contains(it)).unwrap_or(of[0]);
                    let writes = self.writes.iter().find(|it| it.0 == best);
                    let writes = writes.map_or("", |it| &it.1);
                    let all =
                        std::iter::once(best).chain(writes.split('|').filter(|it| !it.is_empty()));
                    let answer = Value::List(all.map(|it| Value::Text(it.into())).collect());
                    let mut said = Said::default();
                    self.live.answer(&mut said, call, vec![answer]);
                    waiting.extend(said.0);
                }
                Out::Log { text } => self.logged.push(text),
                Out::BadFirst | Out::Ended { end: End::Bug, .. } => {
                    panic!("{:?}", self.live.vm.failures())
                }
                _ => {}
            }
        }
    }

    fn start(&mut self, name: &str) {
        let start = self.live.vm.name(name);
        self.does(|live, out| live.event(out, APP, start, vec![]));
    }

    fn active(&mut self) {
        for name in self.actives.clone() {
            self.start(&name);
        }
    }

    fn draw(&mut self) -> usize {
        let before = self.live.views.drawn;
        let mut said = Said::default();
        let bytes = self.live.present(&mut said, &mut Letters).unwrap();
        self.window.apply(&bytes).unwrap();
        self.live.views.drawn - before
    }

    fn press(&mut self, what: &str) -> usize {
        self.press_by(what, "")
    }

    fn write(&mut self, what: &str, by: &str) {
        let parent = |node| self.live.views.parent(node);
        for event in self.window.write(what, by, parent).expect(by) {
            self.does(|live, out| live.deliver(out, &event).unwrap());
        }
        self.draw();
    }

    fn press_by(&mut self, what: &str, by: &str) -> usize {
        let parent = |node| self.live.views.parent(node);
        let tap = self.window.press(what, by, parent).expect(what);
        self.does(|live, out| live.deliver(out, &tap).unwrap());
        self.draw()
    }

    fn has(&self, what: &str) -> bool {
        let screen = self.window.screen.to_string();
        screen.contains(&format!(" {what:?} size"))
    }
}

const NOTES: &str = r#"
state open = 0
view Note() {
  state marked = false
  button(if marked { tr("Marked") } else { tr("Mark") }) { marked = !marked }
}
view Plain() { text("Drip") }
screen Notes() {
  text(tr("{open} notes", one: "One note"))
  button("+") { open += 1 }
  button("DE") { Language.use("de") }
  Note()
  Plain()
}
fn main() { go(Notes()) }
"#;
const GERMAN: &str = "{open} notes\n  one = Eine Notiz\n  other = {open} Notizen\nMark\n  = Merken\nMarked\n  = Gemerkt\n";
const HINDI: &str = "{open} notes\n  one = {open} नोट\n  other = {open} नोट\n";

#[test]
fn another_language_draws_what_has_texts_and_keeps_every_state() {
    let texts = [("de", GERMAN), ("hi", HINDI)];
    let mut phone = Phone::new(NOTES, &texts, &["fr", "en"]);
    assert!(phone.has("0 notes") && phone.has("Mark"));
    phone.press("+");
    phone.press("Mark");
    assert!(phone.has("One note") && phone.has("Marked"));
    // The screen and the note, but not the view without a text.
    assert!(phone.press("DE") <= 3);
    assert!(phone.has("Eine Notiz") && phone.has("Gemerkt"));
    assert_eq!((&*phone.picked, phone.asked), ("de", 2));
    // The user picks another one in the settings of the phone.
    phone.picked = "hi".into();
    phone.active();
    assert!(phone.draw() > 0);
    assert!(phone.has("1 नोट") && phone.has("Marked"));
    phone.active();
    assert_eq!(phone.draw(), 0);
}

#[test]
fn the_first_frame_is_in_the_language_of_the_phone() {
    let phone = Phone::new(NOTES, &[("de", GERMAN)], &["fr", "de", "en"]);
    assert!(phone.has("0 Notizen"));
    assert_eq!(phone.asked, 1);
}

#[test]
fn a_module_has_only_what_its_languages_need() {
    let names = |texts: &[(&str, &str)]| {
        let (app, main) = app(NOTES, texts);
        let names = |module: &drip_code::Module| {
            let starts = module.starts.iter().map(|it| it.name.clone());
            let states = module.states.iter().map(|it| it.name.clone());
            starts.chain(states).collect::<Vec<_>>()
        };
        let built = build(&app, &[main]).unwrap();
        let size = built
            .module
            .funcs
            .iter()
            .map(|it| it.code.len())
            .sum::<usize>();
        (names(&built.module), size)
    };
    let (_, plain) = names(&[("de", "")]);
    let (all, german) = names(&[("de", GERMAN)]);
    assert!(all.iter().any(|it| it == "spoken") && all.iter().any(|it| it.contains("App.active")));
    let polish = "{open} notes\n  one = 1\n  few = {open}\n  many = {open}\n";
    let (_, polish) = names(&[("de", GERMAN), ("pl", polish)]);
    assert!(
        plain <= german && german < polish,
        "{plain} {german} {polish}"
    );
    // An app without a language to pick asks nobody.
    let quiet = "screen A() { text(tr(\"Mark\")) }\nfn main() { go(A()) }";
    let (app, main) = app(quiet, &[]);
    let module = build(&app, &[main]).unwrap().module;
    assert!(
        module.states.iter().all(|it| it.name != "spoken")
            && module.effects.iter().all(|it| it.name != "Phone.language")
    );
}

/// What Android says for German in Germany, and for Hindi in India with the digits of Hindi.
fn german() -> String {
    let short = "Jan.|Feb.|März|Apr.|Mai|Juni|Juli|Aug.|Sept.|Okt.|Nov.|Dez.";
    let long = "Januar|Februar|März|April|Mai|Juni|Juli|August|September|Oktober|November|Dezember";
    let days = "Montag|Dienstag|Mittwoch|Donnerstag|Freitag|Samstag|Sonntag";
    format!(
        "0123456789|,|.|331|-|0\u{a0}%|HH:mm|dd.MM.y|d. MMMM y|AM|PM|1|{short}|{long}|{days}|MMMM y|M|D|M|D|F|S|S|Mo|Di|Mi|Do|Fr|Sa|So"
    )
}

fn hindi() -> String {
    let short = "जन॰|फ़र॰|मार्च|अप्रैल|मई|जून|जुल॰|अग॰|सित॰|अक्टू॰|नव॰|दिस॰";
    let long = "जनवरी|फ़रवरी|मार्च|अप्रैल|मई|जून|जुलाई|अगस्त|सितंबर|अक्टूबर|नवंबर|दिसंबर";
    let days = "सोमवार|मंगलवार|बुधवार|गुरुवार|शुक्रवार|शनिवार|रविवार";
    format!(
        "०१२३४५६७८९|.|,|321|-|0%|h:mm a|d MMM y|d MMMM y|am|pm|7|{short}|{long}|{days}|MMMM y|सो|मं|बु|गु|शु|श|र|सोम|मंगल|बुध|गुरु|शुक्र|शनि|रवि"
    )
}

/// What each of these gives in a test, where the table is always the same.
fn shown(values: &str) -> String {
    let source = format!("fn main() -> text {{ [{values}].join(\" \") }}");
    run(&source, &[]).trim_matches('"').to_string()
}

#[test]
fn missing_translations_are_added_to_the_file() {
    let (app, _) = app(
        "enum No { Money \"There is no money left\" }\nfn main(n: int) -> text {\n  let off = tr(\"Off\", about: \"a day off\")\n  \
         let again = tr(\"Off\", about: \"a day off\")\n  return \"{off}{again}{tr(\"{n} days\", one: \"One day\")}{tr(\"Save \\{x}\\n\\\"now\\\"\")}\"\n}",
        &[],
    );
    let file = |text| {
        missing(
            &app,
            Texts {
                language: "ru",
                text,
            },
        )
    };
    let all = file("").unwrap();
    let own = "There is no money left\n  =\n\nOff\n  about a day off\n  =\n\n{n} days\n  one =\n  few =\n  many =\n\nSave \\{x}\\n\"now\"\n  =\n";
    assert!(all.add.starts_with(own), "{}", all.add);
    assert!(all.add.contains("Try again\n  =\n"));
    // Everything is there now, but nothing says anything yet.
    let again = file(&all.add).unwrap();
    assert_eq!((again.add.as_str(), again.empty), ("", all.count));
    let old =
        file("Off\n  about a switch\n  = Выкл\n\nOff\n  about a day off\n  = Выходной").unwrap();
    assert_eq!(old.unused, [(1, "Off".to_string())]);
    assert_eq!((old.empty, old.count), (0, all.count - 1));
    assert!(
        old.add.starts_with("\n\nThere is no money left\n"),
        "{:?}",
        old.add
    );
    assert!(
        missing(
            &app,
            Texts {
                language: "xx",
                text: ""
            }
        )
        .is_err()
    );
}

#[test]
fn plain_texts_on_the_screen_are_found() {
    let text = "screen A(name: text) {\n  let label = if name == \"b\" { \"Yes\" } else { tr(\"No\") }\n  text(\"Hello {name}\")\n  text(\"{name}: 3\")\n  \
        button(label) { toast(\"Saved\") }\n  icon(\"bell\", about: \"News\")\n  B(title: name ?? \"None\")\n  text(tr(\"Good\"))\n}\n\
        view B(title: text) { tabs([\"One\", title], 0) { _ => } }\nfn main() { go(A(\"x\")) }\n\
        test \"a\" { open(A(\"y\")) }";
    let text = text
        .replace("name ?? ", "if name == \"\" { name } else { ")
        .replace("\"None\")", "\"None\" })");
    let (app, _) = app(&text, &[]);
    let found = untranslated(&app);
    let found: Vec<&str> = found
        .iter()
        .map(|it| &text[it.span.start..it.span.end])
        .collect();
    let want = [
        "\"Yes\"",
        "\"Hello {name}\"",
        "\"Saved\"",
        "\"News\"",
        "\"None\"",
        "\"One\"",
        "\"x\"",
    ];
    assert_eq!(found, want);
}

#[test]
fn numbers_are_shown_as_people_write_them() {
    assert_eq!(
        shown(
            "0.show(), 999.show(), 1000.show(), (-1234567).show(), 9223372036854775807.show(), (-9223372036854775807 - 1).show()"
        ),
        "0 999 1,000 -1,234,567 9,223,372,036,854,775,807 -9,223,372,036,854,775,808"
    );
    assert_eq!(
        shown(
            "0.0.show(), 1.5.show(), (-1234.5678).show(), 0.0004.show(), (-0.0004).show(), 2.0.show(), 1.05.show(), 100000000000000000000.0.show(), (1.0 / 0).show()"
        ),
        "0 1.5 -1,234.568 0 0 2 1.05 100,000,000,000,000,000,000 inf"
    );
    assert_eq!(
        shown(
            "8.5.show(digits: 2), 1999.995.show(digits: 1), 2.5.show(digits: 0), (-0.04).show(digits: 1), 1.0.show(digits: -3)"
        ),
        "8.50 2,000.0 3 0.0 1"
    );
    assert_eq!(
        shown(
            "0.756.show(.Percent), 12.0.show(.Percent), (-0.5).show(.Percent), 0.7564.show(.Percent, digits: 1)"
        ),
        "76% 1,200% -50% 75.6%"
    );
}

/// The time of a test begins with 1970. Counts the days one by one, so that it can't have the same mistake.
#[test]
fn every_day_has_its_date() {
    let months = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let week = [
        "Thursday",
        "Friday",
        "Saturday",
        "Sunday",
        "Monday",
        "Tuesday",
        "Wednesday",
    ];
    let (mut year, mut month, mut day) = (1970, 0, 1);
    let mut want = vec![];
    for n in 0..160_000 {
        if n % 53 == 0 || month == 1 && day > 27 && n % 5 == 0 {
            want.push((n, format!("{day} {} {year} {}", months[month], week[n % 7])));
        }
        let leap = year % 4 == 0 && year % 100 != 0 || year % 400 == 0;
        let length = [
            31,
            if leap { 29 } else { 28 },
            31,
            30,
            31,
            30,
            31,
            31,
            30,
            31,
            30,
            31,
        ];
        day += 1;
        if day > length[month] {
            (day, month) = (1, month + 1);
        }
        if month == 12 {
            (month, year) = (0, year + 1);
        }
    }
    let days: Vec<String> = want.iter().map(|it| format!("{}d", it.0)).collect();
    for (days, want) in days.chunks(400).zip(want.chunks(400)) {
        let source = format!(
            "fn main() -> text {{\n  let zero = Clock.now()\n  return [{}].map(it => {{\n    let day = (zero + it).date(in: Zone {{ ahead: [0] }})\n    \
             return \"{{day.show()}} {{day.show(.Weekday)}}\"\n  }}).join(\"|\")\n}}",
            days.join(", ")
        );
        let want: Vec<&str> = want.iter().map(|it| &*it.1).collect();
        assert_eq!(run(&source, &[]).trim_matches('"'), want.join("|"));
    }
}

#[test]
fn a_time_is_shown_in_its_zone() {
    // It is an hour ahead, and two from the second day on.
    let source = "fn main() -> [text] {\n  let zone = Zone { ahead: [3600000, 86400000, 7200000] }\n  let at = Clock.now()\n  \
         return [at.show(), at.show(in: zone), (at + 82799999ms).show(in: zone), (at + 1d).show(in: zone), \
         (at - 1m).show(in: Zone { ahead: [0] }), (at - 1ms).date(in: Clock.zone()).show(.Long), (at + 23h).date(in: zone).show(), (at - 25567d).date(in: zone).show()]\n}";
    assert_eq!(
        run(source, &[]),
        "[\"00:00\", \"01:00\", \"23:59\", \"02:00\", \"23:59\", \"31 December 1969\", \"2 Jan 1970\", \"1 Jan 1900\"]"
    );
}

/// Each text as a `num` and as an `int`, written again. `!` stands before a mistake.
/// The clock on the wall says the same on the other day, also when it was set forward or back between them.
#[test]
fn a_time_goes_to_another_day() {
    let text = r#"
fn at(from: text) -> time { let it = from.time() else { return Clock.epoch() }  return it }
fn moved(from: text, day: text) -> text {
  let zone = Zone { ahead: [3600000, 1774746000000, 7200000, 1792890000000, 3600000] }
  return "{at(from).with(at(day).date(in: zone), in: zone)}"
}
fn main() -> text {
  [
    moved("2026-01-05T09:15:00Z", "2026-06-01T12:00:00Z")
    moved("2026-06-01T22:30:00Z", "2026-01-05T12:00:00Z")
    moved("2026-01-05T01:30:00Z", "2026-03-29T12:00:00Z")
    moved("2026-06-01T00:30:00Z", "2026-10-25T12:00:00Z")
    moved("2026-01-05T09:15:00Z", "1969-12-31T12:00:00Z")
  ].join(" ")
}
"#;
    let want = "2026-06-01T08:15:00Z 2026-01-04T23:30:00Z 2026-03-29T01:30:00Z 2026-10-25T00:30:00Z 1969-12-31T09:15:00Z";
    assert_eq!(run(text, &[]), format!("{want:?}"));
}

#[test]
fn time_of_day_handles_zones_and_summer_time() {
    let text = r#"
fn at(from: text) -> time { let it = from.time() else { return Clock.epoch() }  return it }
fn main() -> [text] {
  let india = Zone { ahead: [19800000] }
  let europe = Zone { ahead: [3600000, 1774746000000, 7200000, 1792890000000, 3600000] }
  return [
    "{at("2026-12-25T03:30:00Z").time_of_day(in: india)}",
    "{at("2026-12-25T18:30:00Z").time_of_day(in: india)}",
    "{at("2026-03-29T00:59:00Z").time_of_day(in: europe)}",
    "{at("2026-03-29T01:00:00Z").time_of_day(in: europe)}",
    "{at("2026-10-25T00:59:00Z").time_of_day(in: europe)}",
    "{at("2026-10-25T01:00:00Z").time_of_day(in: europe)}",
    "{(Clock.epoch() - 1m).time_of_day(in: Zone { ahead: [0] })}"
  ]
}
"#;
    assert_eq!(
        run(text, &[]),
        "[\"9h\", \"0ms\", \"119m\", \"3h\", \"179m\", \"2h\", \"1439m\"]"
    );
}

#[test]
fn text_lower_upper_and_trim() {
    let text = r#"
fn main() -> [text] {
  return [
    "already lower 123".lower(),
    "Café NAÏVE Łódź Ÿ".lower(),
    "café naïve łódź ÿ".upper(),
    "ΑΛΦΑ ΆΈΉΊΌΎΏ".lower(),
    "αλφα άέήίόύώ ς".upper(),
    "ПРИВЕТ ЁЖ".lower(),
    "привет ёж".upper(),
    "नमस्ते 42 × ÷".lower(),
    "  \t\n hello world \r\n\u{a0}".trim(),
    "   ".trim(),
    "plain".trim()
  ]
}
"#;
    assert_eq!(
        run(text, &[]),
        "[\"already lower 123\", \"café naïve łódź ÿ\", \"CAFÉ NAÏVE ŁÓDŹ Ÿ\", \"αλφα άέήίόύώ\", \"ΑΛΦΑ ΆΈΉΊΌΎΏ Σ\", \"привет ёж\", \"ПРИВЕТ ЁЖ\", \"नमस्ते 42 × ÷\", \"hello world\", \"\", \"plain\"]"
    );
}

#[test]
fn lower_and_upper_match_rust_up_to_8191_and_cost_nothing_unused() {
    let source = r#"
fn main() -> [int] {
  var parts: [text] = []
  for c in 0..8192 { parts.push(character(c)) }
  let all = parts.join("")
  let lo = all.lower().codes()
  let hi = all.upper().codes()
  var out: [int] = []
  for c in lo { out.push(c) }
  for c in hi { out.push(c) }
  return out
}
"#;
    let raw = run(source, &[]);
    let nums: Vec<u32> = raw
        .trim_matches(['[', ']'])
        .split(',')
        .map(|s| s.trim().parse::<u32>().unwrap())
        .collect();
    assert_eq!(nums.len(), 16384);
    let (got_lower, got_upper) = nums.split_at(8192);

    let mut stayed_lower = vec![];
    let mut stayed_upper = vec![];
    for u in 0u32..8192 {
        let ch = char::from_u32(u).unwrap();
        let drip_lo = char::from_u32(got_lower[u as usize]).unwrap();
        let rust_lo: Vec<char> = ch.to_lowercase().collect();
        if rust_lo.len() == 1 && rust_lo[0] != ch {
            assert!(
                drip_lo == rust_lo[0] || drip_lo == ch,
                "wrong lower for U+{u:04X} ({ch}): got U+{:04X}, rust U+{:04X}",
                drip_lo as u32,
                rust_lo[0] as u32
            );
            if drip_lo == ch {
                stayed_lower.push(u);
            }
        } else {
            assert_eq!(
                drip_lo, ch,
                "lower changed U+{u:04X} ({ch}) to U+{:04X}",
                drip_lo as u32
            );
        }

        let drip_hi = char::from_u32(got_upper[u as usize]).unwrap();
        let rust_hi: Vec<char> = ch.to_uppercase().collect();
        if rust_hi.len() == 1 && rust_hi[0] != ch {
            assert!(
                drip_hi == rust_hi[0] || drip_hi == ch,
                "wrong upper for U+{u:04X} ({ch}): got U+{:04X}, rust U+{:04X}",
                drip_hi as u32,
                rust_hi[0] as u32
            );
            if drip_hi == ch {
                stayed_upper.push(u);
            }
        } else {
            assert_eq!(
                drip_hi, ch,
                "upper changed U+{u:04X} ({ch}) to U+{:04X}",
                drip_hi as u32
            );
        }
    }

    // Scripts and singletons outside ASCII, Latin-1, Latin Ext-A, Vietnamese, basic Greek, and Cyrillic that stay as they are.
    let allowed_lower = [
        385..=591,   // Latin Extended-B
        880..=1023,  // Archaic Greek and Coptic
        1329..=1366, // Armenian
        4256..=4301, // Georgian
        5024..=5109, // Cherokee
        7305..=7359, // Georgian Mtavruli / historic Cyrillic
        7838..=7838, // Capital sharp S
        7944..=8188, // Polytonic Greek
    ];
    let allowed_upper = [
        181..=181,   // Micro sign
        305..=305,   // Dotless i
        383..=670,   // Long s, Latin Extended-B and IPA
        837..=1019,  // Archaic Greek and Coptic
        1377..=1414, // Armenian
        4304..=4351, // Georgian
        5112..=5117, // Cherokee
        7296..=7566, // Historic Cyrillic and phonetic extensions
        7835..=7835, // Long s with dot
        7936..=8165, // Polytonic Greek
    ];
    for &c in &stayed_lower {
        assert!(
            allowed_lower.iter().any(|r| r.contains(&c)),
            "unexpected unchanged lower U+{c:04X}"
        );
    }
    for &c in &stayed_upper {
        assert!(
            allowed_upper.iter().any(|r| r.contains(&c)),
            "unexpected unchanged upper U+{c:04X}"
        );
    }
    assert_eq!((stayed_lower.len(), stayed_upper.len()), (439, 335));

    // Unused lower/upper/trim add 0 bytes to a module; measure what using them adds.
    let module_size = |src: &str| {
        let app = check(&[Source {
            name: "app",
            text: src,
            plugin: false,
        }])
        .app
        .unwrap();
        let main = app
            .decls
            .iter()
            .position(|decl| decl.name == "main" && matches!(decl.kind, DeclKind::Fn(_)))
            .unwrap();
        let built = build(&app, &[main]).unwrap();
        (
            drip_code::encode(&built.module).len(),
            built.module.funcs.len(),
        )
    };
    let plain = module_size("fn main() -> text { \"hi\" }\n");
    let with_lower = module_size("fn main() -> text { \"Hi\".lower() }\n");
    let with_all = module_size("fn main() -> text { \" Hi \".trim().lower().upper() }\n");
    // Only `main` is in the plain module: no helper of `lower`/`upper`/`trim` was pulled in.
    assert_eq!(plain.1, 1);
    assert!(with_lower.0 > plain.0 && with_all.0 > with_lower.0);
}

#[test]
fn text_repeat_replace_starts_ends_and_pad() {
    let text = r#"
fn main() -> [text] {
  return [
    "ab".repeat(3),
    "ab".repeat(0),
    "ab".repeat(1),
    "".repeat(5),
    "é".repeat(4),
    "a-b-c".replace("-", "+"),
    "aaa".replace("aa", "b"),
    "a-b".replace("-", "--"),
    "abab".replace("ab", ""),
    "hello".replace("z", "x"),
    "".replace("a", "b"),
    "a-b".replace("-", "-"),
    "7".pad(2, "0"),
    "7".pad(2),
    "123".pad(2, "0"),
    "7".pad(0, "0"),
    "7".pad(-1, "0"),
    "7".pad(3, end: true),
    "7".pad(3, ".", end: true),
    "123".pad(2, ".", end: true),
    "é".pad(3, "·")
  ]
}
"#;
    assert_eq!(
        run(text, &[]),
        "[\"ababab\", \"\", \"ab\", \"\", \"éééé\", \"a+b+c\", \"ba\", \"a--b\", \"\", \"hello\", \"\", \"a-b\", \"07\", \" 7\", \"123\", \"7\", \"7\", \"7  \", \"7..\", \"123\", \"··é\"]"
    );

    let checks = r#"
fn main() -> [bool] {
  return [
    "started".starts("st"),
    "started".starts("ed"),
    "started".starts(""),
    "st".starts("started"),
    "café".starts("ca"),
    "started".ends("ed"),
    "started".ends("st"),
    "started".ends(""),
    "ed".ends("started"),
    "café".ends("fé")
  ]
}
"#;
    assert_eq!(
        run(checks, &[]),
        "[true, false, true, false, true, true, false, true, false, true]"
    );

    // Bugs: negative repeat, empty replace target, fill that isn't a single character.
    assert_eq!(
        run("fn main() -> text { \"ab\".repeat(-1) }", &[]),
        "bug Range"
    );
    assert_eq!(
        run("fn main() -> text { \"\".repeat(-1) }", &[]),
        "bug Range"
    );
    assert_eq!(
        run("fn main() -> text { \"a\".replace(\"\", \"b\") }", &[]),
        "bug Range"
    );
    assert_eq!(
        run("fn main() -> text { \"7\".pad(2, \"00\") }", &[]),
        "bug Range"
    );
    assert_eq!(
        run("fn main() -> text { \"7\".pad(2, \"\") }", &[]),
        "bug Range"
    );
    assert_eq!(
        run("fn main() -> text { \"123\".pad(2, \"00\") }", &[]),
        "bug Range"
    );

    // Fast on long texts: no copy per round.
    let long = r#"
fn main() -> [int] {
  let a = "ab".repeat(50000)
  let b = a.replace("a", "c")
  let c = "x".pad(50000, "0")
  let d = "x".pad(50000, "0", end: true)
  return [a.len, b.len, c.len, d.len, if b.starts("cb") && b.ends("cb") && c.ends("x") && d.starts("x") { 1 } else { 0 }]
}
"#;
    assert_eq!(run(long, &[]), "[100000, 100000, 50000, 50000, 1]");

    // Unused text helpers add nothing to a module.
    let module_size = |src: &str| {
        let app = check(&[Source {
            name: "app",
            text: src,
            plugin: false,
        }])
        .app
        .unwrap();
        let main = app
            .decls
            .iter()
            .position(|decl| decl.name == "main" && matches!(decl.kind, DeclKind::Fn(_)))
            .unwrap();
        let built = build(&app, &[main]).unwrap();
        (
            drip_code::encode(&built.module).len(),
            built.module.funcs.len(),
        )
    };
    let plain = module_size("fn main() -> text { \"hi\" }\n");
    let with_starts = module_size("fn main() -> bool { \"hi\".starts(\"h\") }\n");
    let with_pad = module_size("fn main() -> text { \"7\".pad(2, \"0\") }\n");
    assert_eq!(plain.1, 1);
    assert!(with_starts.0 > plain.0 && with_pad.0 > with_starts.0);
}

#[test]
fn a_number_from_a_text() {
    let mut seed = 0x1234_5678_9abc_def1u64;
    let mut next = || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    let mut texts: Vec<String> = [
        "",
        "-",
        "+",
        " 1",
        "1 ",
        "1,5",
        "1.5.",
        "e",
        "1e",
        "0x1",
        "inf",
        "nan",
        "Infinity",
        "-NaN",
        "one",
        "१",
        "--1",
        "+-1",
        "1_0",
        "+1",
        "-0",
        "007",
        ".5",
        "5.",
        "1E3",
        "1e999",
        "-1e999",
        "1e-999",
        "9223372036854775807",
        "9223372036854775808",
        "-9223372036854775808",
        "-9223372036854775809",
        "+9223372036854775807",
        "99999999999999999999",
        "92233720368547758070",
        "0000000000000000000000000000012",
        "4.9e-324",
        "2.4e-324",
        "1.7976931348623159e308",
    ]
    .map(String::from)
    .to_vec();
    for at in 0..1500 {
        let any = f64::from_bits(next());
        texts.push(match at % 5 {
            0 if any.is_finite() => any.to_string(),
            1 if any.is_finite() => format!("{any:e}"),
            2 => format!("{}{}.{}", next() as i64, next(), next()),
            // In the middle between two of them, or just next to it.
            3 => format!(
                "{}{}",
                (1u64 << 53) + (next() >> 40) * 2 + 1,
                [".", ".0000000000000000001", "e0"][at % 3]
            ),
            _ => (next() as i64 >> (next() % 64)).to_string(),
        });
    }
    let all: Vec<String> = texts.iter().map(|it| format!("{it:?}")).collect();
    let source = format!(
        "fn main() -> text {{ [{}].map(it => \"{{a_num(it)}}~{{an_int(it)}}\").join(\"|\") }}
fn a_num(from: text) -> text {{
  let n = from.num() else err {{ return \"!{{err.message}}\" }}
  return \"{{n}}\"
}}
fn an_int(from: text) -> text {{
  let n = from.int() else err {{ return \"!{{err.message}}\" }}
  return \"{{n}}\"
}}",
        all.join(", ")
    );
    let gave = run(&source, &[]);
    let gave: Vec<&str> = gave.trim_matches('"').split('|').collect();
    assert_eq!(gave.len(), texts.len());
    let large = "!This number is too large";
    for (text, gave) in texts.iter().zip(gave) {
        let named = text.contains(|c: char| c.is_ascii_alphabetic() && c != 'e' && c != 'E');
        let num = match text.parse::<f64>() {
            Ok(num) if num.is_finite() => num.to_string(),
            Ok(_) if !named => large.into(),
            _ => "!This isn't a number such as `12.5`".into(),
        };
        let int = match text.parse::<i64>().map_err(|it| *it.kind()) {
            Ok(int) => int.to_string(),
            Err(IntErrorKind::PosOverflow | IntErrorKind::NegOverflow) => large.into(),
            Err(_) => "!This isn't a whole number such as `12`".into(),
        };
        // Which of two mistakes a long one has depends on where the reading ends.
        let (got_num, got_int) = gave.split_once('~').unwrap();
        assert_eq!(got_num, num, "{text}");
        let same = got_int == int || got_int.starts_with('!') && int.starts_with('!');
        assert!(same, "{text}: {got_int}, not {int}");
    }
}

/// Each text as a `time` and as a `date`, written again. `!` stands before a mistake.
fn read_times(texts: &[String]) -> Vec<[String; 2]> {
    let texts: Vec<String> = texts.iter().map(|it| format!("{it:?}")).collect();
    let source = format!(
        "fn main() -> text {{ [{}].map(it => \"{{at(it)}}~{{day(it)}}\").join(\"|\") }}
fn at(from: text) -> text {{
  let at = from.time() else err {{ return \"!{{err.message}}\" }}
  return \"{{at}}\"
}}
fn day(from: text) -> text {{
  let day = from.date() else err {{ return \"!{{err.message}}\" }}
  return \"{{day}}\"
}}",
        texts.join(", ")
    );
    let gave = run(&source, &[]);
    let gave = gave.trim_matches('"').split('|');
    gave.map(|it| {
        let (at, day) = it.split_once('~').expect(it);
        [at.into(), day.into()]
    })
    .collect()
}

fn is_leap(year: i64) -> bool {
    year % 4 == 0 && year % 100 != 0 || year % 400 == 0
}

fn length(year: i64, month: i64) -> i64 {
    match month {
        2 if is_leap(year) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

/// The milliseconds since the beginning of the year 0, from what a text in UTC says.
fn since_year_0(text: &str) -> i64 {
    let (day, clock) = text.strip_suffix('Z').unwrap().split_once('T').unwrap();
    let (rest, date) = day.rsplit_once('-').unwrap();
    let (year, month) = rest.rsplit_once('-').unwrap();
    assert!(year.len() == if year.starts_with(['+', '-']) { 7 } else { 4 });
    assert_eq!([month.len(), date.len()], [2, 2]);
    let [year, month, date] = [year, month, date].map(|it| it.parse::<i64>().unwrap());
    // All years that are divided by 4 and came before, without those of a century that have no such day.
    let before = |by: i64| (year + by - 1).div_euclid(by);
    let leaps = before(4) - before(100) + before(400);
    let days = year * 365 + leaps + (1..month).map(|it| length(year, it)).sum::<i64>() + date - 1;
    let (clock, part) = clock.split_once('.').unwrap_or((clock, "000"));
    assert!(clock.len() == 8 && part.len() == 3 && text.contains('.') == (part != "000"));
    let clock: Vec<i64> = clock.split(':').map(|it| it.parse().unwrap()).collect();
    let seconds = (clock[0] * 60 + clock[1]) * 60 + clock[2];
    (days * 86_400 + seconds) * 1000 + part.parse::<i64>().unwrap()
}

#[test]
fn a_time_from_a_text_and_back() {
    let mut seed = 0x9e37_79b9_7f4a_7c15u64;
    let mut below = |count: i64| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed >> 11) as i64 % count
    };
    let (mut texts, mut want) = (vec![], vec![]);
    for at in 0..1200 {
        let year = match at % 4 {
            0 => below(1_999_990) - 999_995,
            1 => below(10_000),
            2 => [0, 400, 1900, 2000, 2100, 9999, -1, -4, -100][below(9) as usize],
            _ => 1950 + below(150),
        };
        let month = 1 + below(12);
        let last = length(year, month);
        let date = if below(4) == 0 { last } else { 1 + below(last) };
        let day = match year {
            0..=9999 => format!("{year:04}-{month:02}-{date:02}"),
            _ => format!("{year:+07}-{month:02}-{date:02}"),
        };
        let [hour, minute, second, ms] = [24, 60, 60, 1000].map(&mut below);
        let [off_hour, off_minute] = [15, 60].map(&mut below);
        let (part, ms) = match below(4) {
            0 => (String::new(), 0),
            1 => (format!(".{}", ms / 100), ms / 100 * 100),
            2 => (format!(".{ms:03}"), ms),
            _ => (format!(".{ms:03}{}", below(1_000_000)), ms),
        };
        let short = below(5) == 0;
        let clock = if short {
            format!("{hour:02}:{minute:02}")
        } else {
            format!("{hour:02}:{minute:02}:{second:02}{part}")
        };
        let ahead = (off_hour * 60 + off_minute) * 60_000;
        let (zone, ahead) = match below(7) {
            0 => ("Z".into(), 0),
            1 => ("z".into(), 0),
            2 => (format!("+{off_hour:02}"), off_hour * 3_600_000),
            3 => (format!("+{off_hour:02}{off_minute:02}"), ahead),
            4 => (format!("-{off_hour:02}{off_minute:02}"), -ahead),
            5 => (format!("+{off_hour:02}:{off_minute:02}"), ahead),
            _ => (format!("-{off_hour:02}:{off_minute:02}"), -ahead),
        };
        let between = ["T", "t", " "][below(3) as usize];
        texts.push(format!("{day}{between}{clock}{zone}"));
        texts.push(day.clone());
        let rest = if short { 0 } else { second * 1000 + ms };
        let midnight = since_year_0(&format!("{day}T00:00:00Z"));
        want.push(midnight + (hour * 60 + minute) * 60_000 + rest - ahead);
    }
    let gave = read_times(&texts);
    assert_eq!(gave.len(), texts.len());
    for ((texts, gave), want) in texts.chunks(2).zip(gave.chunks(2)).zip(want) {
        assert_eq!(since_year_0(&gave[0][0]), want, "{texts:?} {gave:?}");
        assert_eq!(gave[1][1], texts[1]);
        assert!(gave[0][1].starts_with("!This isn't a date"), "{gave:?}");
        assert!(gave[1][0].starts_with("!This isn't a time"), "{gave:?}");
    }
    // What a failed test shows is worked out in Rust, and has to be the same.
    let all = |of: usize| {
        gave.iter()
            .map(move |it| &*it[of])
            .filter(|it| !it.starts_with('!'))
    };
    for (of, what) in ["time", "date"].into_iter().enumerate() {
        let texts: Vec<String> = all(of).map(|it| format!("{it:?}")).collect();
        let source = format!(
            "fn main() -> [{what}]! {{\n  var all: [{what}] = []\n  for it in [{}] {{\n    let one = it.{what}() else fail\n    all.push(one)\n  }}\n  return all\n}}",
            texts.join(", ")
        );
        let want: Vec<&str> = all(of).collect();
        assert_eq!(run(&source, &[]), format!("[{}]", want.join(", ")));
    }
}

/// None of these stops the app.
#[test]
fn what_is_no_time_is_refused() {
    let days = "|2026|2026-1-2|2026-12-24x|2026-00-10|2026-13-01|2026-02-29|2026-04-31|2100-02-29|2026-12-00|2026-12-32\
        |2026-12-99|2026/12/24|2026-12-2a|20261224|+2026-12-24|+02026-12-24|0-0-0|-|+|24.12.2026|today|क026-12-24";
    let texts: Vec<String> = days.split('|').map(str::to_string).collect();
    let times = texts.iter().map(|it| format!("{it}T10:00:00Z")).chain(
        "2026-12-24T|2026-12-24T1|2026-12-24T10|2026-12-24T10Z|2026-12-24T10:0Z|2026-12-24T24:00Z|2026-12-24T10:60Z\
        |2026-12-24T10:00:60Z|2026-12-24T10:00:0Z|2026-12-24T10:00:|2026-12-24T10:00:00.Z|2026-12-24T10:00:00.\
        |2026-12-24T10:00:00.5x|2026-12-24T10-00Z|2026-12-24x10:00Z|2026-12-24T10:00ZZ|2026-12-24T10:00+\
        |2026-12-24T10:00+5|2026-12-24T10:00+05:|2026-12-24T10:00+05:3|2026-12-24T10:00+05:60|2026-12-24T10:00+24\
        |2026-12-24T10:00+05:300|2026-12-24T10:00 Z|2026-12-24T10:00 UTC|1766600000000"
            .split('|')
            .map(str::to_string),
    );
    for (text, [at, _]) in times.clone().zip(read_times(&times.collect::<Vec<_>>())) {
        assert_eq!(
            at, "!This isn't a time such as `2026-12-24T18:45:00Z`",
            "{text}"
        );
    }
    for (text, [_, day]) in texts.iter().zip(read_times(&texts)) {
        assert_eq!(day, "!This isn't a date such as `2026-12-24`", "{text}");
    }
    let without = [
        "2026-12-24T18:45",
        "2026-12-24T18:45:00",
        "2026-12-24 18:45:00.123",
    ];
    for [at, _] in read_times(&without.map(str::to_string)) {
        assert_eq!(
            at,
            "!This needs a `Z` or an offset such as `+05:30` at its end"
        );
    }
}

#[test]
fn a_time_from_a_number_and_back() {
    let source = "fn main() -> [text] {\n  let ms = Clock.epoch() + 1766600000123 * 1ms\n  let s = Clock.epoch() - 1 * 1s\n  \
         return [\"{ms}\", \"{s}\", \"{(ms - Clock.epoch()) / 1ms}\", \"{ms.date(in: Zone { ahead: [0] })}\", \"{Clock.epoch()}\"]\n}";
    let want = "[\"2025-12-24T18:13:20.123Z\", \"1969-12-31T23:59:59Z\", \"1766600000123\", \"2025-12-24\", \"1970-01-01T00:00:00Z\"]";
    assert_eq!(run(source, &[]), want);
}

/// The 3rd of June 2026, 19:51:40 in UTC
const NOW: i64 = 1_780_516_300_000;

const FIGURES: &str = r#"
state at: time? = nil
screen Figures() {
  text(1234567.show())
  text((-0.1255).show(.Percent, digits: 1))
  text(tr("{1200.show()} seats", one: "One seat"))
  text("{Language.week()}")
  if let at = at {
    text(at.show())
    text(at.date(in: Clock.zone()).show())
    text(at.date(in: Clock.zone()).show(.Long))
    text(at.date(in: Clock.zone()).show(.Weekday))
    text(at.date(in: Clock.zone()).weekday().show(.Short))
    text(Language.first_weekday().show())
  }
  button("Now") { at = Clock.now() }
  button("HI") { Language.use("hi") }
}
fn main() { go(Figures()) }
"#;

#[test]
fn numbers_and_dates_follow_the_phone() {
    let texts = [
        (
            "de",
            "{1200.show()} seats\n  one = Ein Platz\n  other = {1200.show()} Plätze\n",
        ),
        (
            "hi",
            "{1200.show()} seats\n  one = X\n  other = {1200.show()} सीटें\n",
        ),
    ];
    let texts =
        texts.map(|(name, text)| (name, text.replace("one = X", "one = {1200.show()} सीट")));
    let texts = [(texts[0].0, &*texts[0].1), (texts[1].0, &*texts[1].1)];
    let mut phone = Phone::new(FIGURES, &texts, &["de"]);
    phone.press("Now");
    for text in [
        "1.234.567",
        "-12,6\u{a0}%",
        "1.200 Plätze",
        "0",
        "21:51",
        "03.06.2026",
        "3. Juni 2026",
        "Mittwoch",
        "Mi",
        "Montag",
    ] {
        assert!(phone.has(text), "{text} in {}", phone.window.screen);
    }
    phone.press("HI");
    for text in [
        "१२,३४,५६७",
        "-१२.६%",
        "१,२०० सीटें",
        "6",
        "९:५१ pm",
        "३ जून २०२६",
        "बुधवार",
        "बुध",
        "रविवार",
    ] {
        assert!(phone.has(text), "{text} in {}", phone.window.screen);
    }
    // The phone goes to India.
    phone.zone = vec![0, 1_000, 19_800_000];
    phone.active();
    phone.draw();
    assert!(phone.has("१:२१ am") && phone.has("४ जून २०२६"));
}

const HOUR: &str = r#"
state at: time? = nil
screen Hour() {
  if let when = at { text(when.show()) }
  button("Now") { at = Clock.now() }
}
fn main() { go(Hour()) }
"#;

/// An app without translations that only shows a time still asks the phone how it writes one.
#[test]
fn a_time_alone_is_written_as_the_phone_does() {
    let mut phone = Phone::new(HOUR, &[], &["en"]);
    phone.press("Now");
    phone.writes = vec![("en", hindi())];
    phone.active();
    phone.draw();
    assert!(phone.has("९:५१ pm"), "{}", phone.window.screen);
}

/// An update over the air comes to an app build whose engine knows fewer places of the table, or more.
#[test]
fn the_table_of_another_engine_still_counts() {
    let texts = [("de", ""), ("hi", "")];
    let mut phone = Phone::new(FIGURES, &texts, &["de"]);
    phone.press("Now");
    let old = hindi().split('|').take(51).collect::<Vec<_>>().join("|");
    phone.writes = vec![("de", format!("{}|new|newer", german())), ("hi", old)];
    phone.press("HI");
    for text in ["१२,३४,५६७", "९:५१ pm", "३ जून २०२६", "बुधवार", "रविवार"]
    {
        assert!(phone.has(text), "{text} in {}", phone.window.screen);
    }
    assert!(!phone.has("बुध"), "{}", phone.window.screen);
    phone.picked = "de".to_string();
    phone.active();
    phone.draw();
    for text in ["1.234.567", "21:51", "03.06.2026", "Mittwoch", "Mi"] {
        assert!(phone.has(text), "{text} in {}", phone.window.screen);
    }
}

const PICKED: &str = r#"
state at: time? = nil
screen Pick() {
  if let when = at {
    pick_time(when) { new => at = new }
    pick_date(when.date(in: Clock.zone())) { day => log("{day}") }
    text("{when}")
  }
  button("Now") { at = Clock.now() }
  button("Hour") { if let when = at { at = when + 1h } }
  button("HI") { Language.use("hi") }
}
fn main() { go(Pick()) }
"#;

/// The clock and the calendar are those of the phone: its zone, its halves of a day, its digits, and the first day of its week.
#[test]
fn days_and_times_are_picked_as_the_phone_writes_them() {
    let mut phone = Phone::new(PICKED, &[("de", ""), ("hi", "")], &["de"]);
    // One hour ahead in winter and two in summer. The clocks go forward at 1:00 UTC on the 29th of March, and back on the 25th of October.
    let (spring, autumn) = (1_774_746_000_000, 1_792_890_000_000);
    phone.zone = vec![3_600_000, spring, 7_200_000, autumn, 3_600_000];
    phone.active();
    phone.press("Now");
    phone.press("21:51");
    phone.press("07");
    phone.press("Done");
    assert!(phone.has("2026-06-03T05:51:00Z"), "{}", phone.window.screen);
    phone.press("03.06.2026");
    let place = |phone: &Phone, what: &str| {
        let mut nodes = phone.window.screen.nodes.values();
        nodes.find(|it| it.says.label == what).expect(what).place
    };
    // Monday is first, and the 1st of June 2026 is one.
    assert!(phone.has("Juni 2026"), "{}", phone.window.screen);
    assert_eq!(
        place(&phone, "8. Juni 2026")[0],
        place(&phone, "1. Juni 2026")[0]
    );
    assert!(place(&phone, "1. Juni 2026")[0] < place(&phone, "2. Juni 2026")[0]);
    phone.press("5. Juni 2026");
    assert!(
        phone.logged.iter().any(|it| it.contains("2026-06-05")),
        "{:?}",
        phone.logged
    );
    // The week begins on Sunday, and there are two halves of a day.
    phone.press("HI");
    phone.press("७:५१ am");
    phone.press("pm");
    phone.press("१२");
    phone.press("Done");
    assert!(phone.has("१२:५१ pm"), "{}", phone.window.screen);
    phone.press("३ जून २०२६");
    assert!(place(&phone, "७ जून २०२६")[0] < place(&phone, "१ जून २०२६")[0]);
    assert!(place(&phone, "७ जून २०२६")[1] > place(&phone, "६ जून २०२६")[1]);
}

/// A number in a form is read as the phone writes it, and a sign that means something else there is a mistake, not a guess.
#[test]
fn a_form_reads_numbers_as_people_write_them() {
    let source = r#"
use form.of(Fare) as fare
type Fare { price: num, seats: int, fee: private num? = nil }
state draft = fare.edit(OLD)
state secret = fare.secret()
state all = "none"
let OLD = Fare { price: 7.25, seats: 3 }
screen Pay() {
  fare.Form(draft, secret, "Pay") { new =>
    let has_fee = if new.fee == 0.5 { "with a fee" } else { "without" }
    all = "{new.price} for {new.seats} {has_fee}"
  }
  text(all)
}
fn main() { go(Pay()) }
"#;
    let german = "Write a number, such as {1.5.show()}\n  = Schreib eine Zahl, etwa {1.5.show()}\n";
    let texts = [("de", german), ("hi", "")];
    let typed = |phone: &Phone, what: &str| {
        let screen = phone.window.screen.to_string();
        screen.contains(&format!("input 12,12 376x20 {what:?}"))
    };
    // The draft was made before the phone said how it writes, and it follows another language.
    let mut phone = Phone::new(source, &texts, &["de"]);
    phone.press("Pay");
    assert!(phone.has("7.25 for 3 without"), "{}", phone.window.screen);
    phone.wants = vec!["hi"];
    phone.active();
    phone.draw();
    assert!(typed(&phone, "7.25"), "{}", phone.window.screen);
    for (language, old, bad, new, seats, fee) in [
        ("de", "7,25", "2.5", "\u{2212}2,5", "12", "0,5"),
        ("hi", "7.25", "2,5", "-२.५", "१२", "०.५"),
        ("en", "7.25", "2,5", "-2.5", " 12", "0.5"),
    ] {
        let mut phone = Phone::new(source, &texts, &[language]);
        assert!(typed(&phone, old), "{}", phone.window.screen);
        phone.write(bad, "Price");
        phone.press("Pay");
        let says = match language {
            "de" => "Schreib eine Zahl, etwa 1,5",
            "hi" => "Write a number, such as १.५",
            _ => "Write a number, such as 1.5",
        };
        assert!(
            phone.has(says) && phone.has("none"),
            "{}",
            phone.window.screen
        );
        phone.write(new, "Price");
        phone.write(seats, "Seats");
        phone.press("Pay");
        assert!(phone.has("-2.5 for 12 without"), "{}", phone.window.screen);
        phone.write(fee, "Fee");
        phone.press("Pay");
        assert!(
            phone.has("-2.5 for 12 with a fee"),
            "{}",
            phone.window.screen
        );
    }
}

#[test]
fn a_picked_time_is_right_when_the_clocks_change() {
    let source = r#"
screen Pick() {
  for plain in ["2026-03-29T00:30:00Z", "2026-03-29T10:15:00Z", "2026-10-25T00:30:00Z", "2026-10-25T01:30:00Z", "2026-10-25T10:15:00Z"] {
    row { text(plain)  pick_time(time_in(plain)) { new => log("{new}") } }
  }
}
fn time_in(plain: text) -> time {
  let at = plain.time() else { return Clock.epoch() }
  return at
}
fn main() { go(Pick()) }
"#;
    let mut phone = Phone::new(source, &[("de", "")], &["de"]);
    phone.zone = vec![
        3_600_000,
        1_774_746_000_000,
        7_200_000,
        1_792_890_000_000,
        3_600_000,
    ];
    phone.active();
    phone.draw();
    let picks = [
        // There is no 2:30 on that day, so it's an hour later.
        (
            "2026-03-29T00:30:00Z",
            "01:30",
            "02",
            "2026-03-29T01:30:00Z",
        ),
        (
            "2026-03-29T00:30:00Z",
            "01:30",
            "05",
            "2026-03-29T03:30:00Z",
        ),
        (
            "2026-03-29T10:15:00Z",
            "12:15",
            "01",
            "2026-03-29T00:15:00Z",
        ),
        // 2:30 is there twice.
        (
            "2026-10-25T00:30:00Z",
            "02:30",
            "03",
            "2026-10-25T02:30:00Z",
        ),
        ("2026-10-25T00:30:00Z", "02:30", "02", ""),
        ("2026-10-25T01:30:00Z", "02:30", "02", ""),
        (
            "2026-10-25T10:15:00Z",
            "11:15",
            "02",
            "2026-10-25T00:15:00Z",
        ),
        (
            "2026-10-25T10:15:00Z",
            "11:15",
            "00",
            "2026-10-24T22:15:00Z",
        ),
    ];
    for (from, shown, hour, to) in picks {
        phone.logged.clear();
        phone.press_by(shown, from);
        phone.press(hour);
        phone.press("Done");
        let logged = phone.logged.join(" ");
        let good = if to.is_empty() {
            logged.is_empty()
        } else {
            logged.contains(to)
        };
        assert!(good, "{from} at {hour} gave {logged}");
    }
}

#[test]
fn a_day_that_is_not_possible_takes_no_tap() {
    let source = r#"
        fn day_in(plain: text) -> date {
          let day = plain.date() else { return Clock.epoch().date(in: Clock.zone()) }
          return day
        }
        screen Home() {
          pick_date(day_in("2026-12-24"), from: day_in("2026-12-20"), to: day_in("2027-01-03")) { day => log("{day}") }
        }
        fn main() { go(Home()) }
        "#;
    let mut phone = Phone::new(source, &[], &[]);
    let can = |phone: &Phone, what: &str| phone.window.press(what, "", |_| None).is_some();
    phone.press("24 Dec 2026");
    for (what, possible) in [
        ("19 December 2026", false),
        ("20 December 2026", true),
        ("31 December 2026", true),
        ("Earlier", false),
        ("Later", true),
    ] {
        assert_eq!(
            can(&phone, what),
            possible,
            "{what} {}",
            phone.window.screen
        );
    }
    phone.press("Later");
    for (what, possible) in [
        ("3 January 2027", true),
        ("4 January 2027", false),
        ("Earlier", true),
        ("Later", false),
    ] {
        assert_eq!(
            can(&phone, what),
            possible,
            "{what} {}",
            phone.window.screen
        );
    }
    phone.press("January 2027");
    for (what, possible) in [("2025", false), ("2026", true), ("2027", true)] {
        assert_eq!(
            can(&phone, what),
            possible,
            "{what} {}",
            phone.window.screen
        );
    }
}

fn filled(body: &str, texts: &[(&str, &str)]) -> String {
    let text = format!("fn main() -> [text] {{\n  let name = \"Asha\"\n{body}\n}}");
    run(&text, texts)
}

#[test]
fn a_text_can_come_without_a_release() {
    let german =
        "Hello {name}\n  = Hallo {name}\n\n{n} notes\n  one = Eine Notiz\n  other = {n} Notizen\n";
    let texts = [("de", german), ("ja", ""), ("pl", "")];
    // A better one for a language, for one text that it never had, and for the original.
    let body = r#"
  var words = ["Hello \{name}": "Servus, \{ name }! \\\{}"]
  words["Save"] = "Sichern"
  words["Leave\nabout a day off"] = "Urlaub"
  Language.fill("de", words)
  Language.fill("en", ["Save": "Keep"])
  Language.use("de")
  let own = [tr("Hello {name}"), tr("Save"), tr("Leave"), tr("Leave", about: "a day off")]
  Language.use("en")
  let first = [tr("Hello {name}"), tr("Save")]
  // The next ones take the place of all of them.
  Language.fill("de", ["Save": "Merken"])
  Language.use("de")
  return [own.join("|"), first.join("|"), tr("Hello {name}"), tr("Save")]"#;
    assert_eq!(
        filled(body, &texts),
        r#"["Servus, Asha! {}|Sichern|Leave|Urlaub", "Hello Asha|Keep", "Hallo Asha", "Merken"]"#
    );
}

#[test]
fn a_form_can_come_without_a_release() {
    let texts = [("de", ""), ("ja", ""), ("pl", "")];
    let body = r#"
  Language.fill("de", ["\{n} notes": "one = Eine\nother = \{n} da"])
  Language.fill("ja", ["\{n} notes": "other = \{n} ko"])
  Language.fill("pl", ["\{n} notes": "one = jedna\nfew = \{n} notatki\nmany = \{n} notatek"])
  var all: [text] = []
  for language in Language.all() {
    Language.use(language)
    for n in [1, 3, 5, -1] { all.push(tr("{n} notes", one: "One note")) }
  }
  return [all.join("|")]"#;
    let want = "One note|3 notes|5 notes|One note|Eine|3 da|5 da|Eine|1 ko|3 ko|5 ko|-1 ko|\
                jedna|3 notatki|5 notatek|jedna";
    assert_eq!(filled(body, &texts), format!("[{want:?}]"));
}

#[test]
fn a_wrong_text_is_left_out_and_the_log_says_so() {
    let text = r#"
screen Home() {
  let name = "Asha"
  let n = 2
  text(tr("Hello {name}"))
  text(tr("Bye {name.len}"))
  text(tr("{n} notes", one: "One note"))
  text(tr("Save"))
  text(tr("Open"))
  button("New") {
    Language.fill("de", [
      "Hello \{name}": "Hallo \{nme}"
      "Bye \{name.len}": "Tschau"
      "\{n} notes": "one = Eine\nother = Viele"
      "Save": "\{"
      "Open": "Auf"
      "Gone": "Weg"
      "\{": "Klammer"
    ])
    Language.fill("{Language.now()}x", ["Open": "No"])
  }
}
fn main() { go(Home()) }
"#;
    let mut phone = Phone::new(text, &[("de", "Save\n  = Sichern\n")], &["de"]);
    assert!(phone.has("Open") && phone.has("Sichern"));
    phone.press("New");
    for shown in ["Hello Asha", "Bye 4", "2 notes", "Sichern", "Auf"] {
        assert!(phone.has(shown), "{shown}");
    }
    let left_out = |it: &String| it.split('`').nth(1).unwrap().to_owned();
    let left_out: Vec<String> = phone.logged.iter().map(left_out).collect();
    assert_eq!(
        left_out,
        ["Hello {name}", "Bye {name.len}", "{n} notes", "Save", "{"]
    );
}

#[test]
fn a_language_without_texts_can_not_be_filled() {
    let given = mistake("fn main() { Language.fill(\"fr\", [:]) }", &[("de", "")]);
    assert!(
        given.starts_with("main:1:27: E093: The app has no texts in `fr`"),
        "{given}"
    );
}

#[test]
fn an_app_without_fill_pays_nothing_for_it() {
    let states = |text: &str| {
        let (app, main) = app(text, &[("de", GERMAN)]);
        let module = build(&app, &[main]).unwrap().module;
        let names: Vec<String> = module.states.iter().map(|it| it.name.clone()).collect();
        (names, drip_code::encode(&module).len())
    };
    let (plain, small) = states(NOTES);
    let fills = NOTES.replace(
        "Language.use(\"de\")",
        "Language.fill(\"de\", [\"Mark\": \"Merk\"])",
    );
    let (all, large) = states(&fills);
    assert!(plain.iter().all(|it| it != "filled") && all.iter().any(|it| it == "filled"));
    assert!(small < large);
}

#[test]
fn calendar_days_in_both_directions() {
    let source = r#"
fn main() -> [text]! {
  let start = "1969-12-22".date() else fail
  let march = "2024-03-01".date() else fail
  let leap = march.plus(days: -1)
  let later = leap.plus(days: 3)
  let monday: Weekday = .Monday
  return [start.weekday().show(), start.plus(days: 6).weekday().show(.Short),
    "{start.weekday() == monday}", "{leap}", "{later}", "{leap.days_until(later)}",
    "{later.days_until(leap)}", "{march.days_until(march)}", Language.first_weekday().show(.Short)]
}
"#;
    assert_eq!(
        run(source, &[]),
        r#"["Monday", "Sun", "true", "2024-02-29", "2024-03-03", "3", "-3", "0", "Mon"]"#
    );
}

#[test]
fn a_date_span_says_each_part_once() {
    let source = r#"
fn main() -> [text]! {
  let day = "2026-12-24".date() else fail
  let same = "2026-12-24".date() else fail
  let week = "2026-12-27".date() else fail
  let month = "2026-01-03".date() else fail
  let year = "2027-01-03".date() else fail
  let friday = "2024-03-01".date() else fail
  let sunday = "2024-03-03".date() else fail
  return [day.show_to(same), day.show_to(week), day.show_to(week, .Long),
    day.show_to(month), day.show_to(month, .Long), day.show_to(year), day.show_to(year, .Long),
    friday.show_to(sunday, .Weekday), day.show_to(day, .Weekday)]
}
"#;
    assert_eq!(
        run(source, &[]),
        r#"["24 Dec 2026", "24–27 Dec 2026", "24–27 December 2026", "24 Dec – 3 Jan 2026", "24 December – 3 January 2026", "24 Dec 2026 – 3 Jan 2027", "24 December 2026 – 3 January 2027", "Friday – Sunday", "Thursday"]"#
    );
}

const SPAN_SCREEN: &str = r#"
fn parsed(of: text) -> date {
  let day = of.date() else err { return Clock.epoch().date(in: Clock.zone()) }
  return day
}
screen Span() {
  let day = parsed("2026-12-24")
  let week = parsed("2026-12-27")
  let month = parsed("2026-01-03")
  let year = parsed("2027-01-03")
  text(day.show_to(day))
  text(day.show_to(week))
  text(day.show_to(week, .Long))
  text(day.show_to(month))
  text(day.show_to(month, .Long))
  text(day.show_to(year))
  text(day.show_to(year, .Long))
}
fn main() { go(Span()) }
"#;

fn dated(short: &str, long: &str) -> String {
    let base = german();
    let mut parts: Vec<String> = base.split('|').map(str::to_string).collect();
    parts[7] = short.to_string();
    parts[8] = long.to_string();
    parts.join("|")
}

#[test]
fn date_spans_follow_the_order_of_the_phone() {
    let texts = [("de", ""), ("hi", "")];
    let mut phone = Phone::new(SPAN_SCREEN, &texts, &["de"]);
    // Day, month, year.
    phone.writes = vec![("de", dated("dd.MM.y", "d. MMMM y"))];
    phone.picked = "de".to_string();
    phone.active();
    phone.draw();
    for text in [
        "24.12.2026",
        "24–27.12.2026",
        "24–27. Dezember 2026",
        "24.12 – 03.01.2026",
        "24. Dezember – 3. Januar 2026",
        "24.12.2026 – 03.01.2027",
        "24. Dezember 2026 – 3. Januar 2027",
    ] {
        assert!(phone.has(text), "{text} in {}", phone.window.screen);
    }

    // Month, day, year.
    phone.writes = vec![("de", dated("MMM d, y", "MMMM d, y"))];
    phone.picked = "de".to_string();
    phone.active();
    phone.draw();
    for text in [
        "Dez. 24, 2026",
        "Dez. 24–27, 2026",
        "Dezember 24–27, 2026",
        "Dez. 24 – Jan. 3, 2026",
        "Dezember 24 – Januar 3, 2026",
        "Dez. 24, 2026 – Jan. 3, 2027",
        "Dezember 24, 2026 – Januar 3, 2027",
    ] {
        assert!(phone.has(text), "{text} in {}", phone.window.screen);
    }

    // Year, month, day.
    phone.writes = vec![("de", dated("y MMM d", "y MMMM d"))];
    phone.picked = "de".to_string();
    phone.active();
    phone.draw();
    for text in [
        "2026 Dez. 24",
        "2026 Dez. 24–27",
        "2026 Dezember 24–27",
        "2026 Dez. 24 – Jan. 3",
        "2026 Dezember 24 – Januar 3",
        "2026 Dez. 24 – 2027 Jan. 3",
        "2026 Dezember 24 – 2027 Januar 3",
    ] {
        assert!(phone.has(text), "{text} in {}", phone.window.screen);
    }
}
