//! What a finger can do beside a tap: a long press, the phone's back, and a scroll that changes its way or takes a bar along.

use drip_code::Bug;
use drip_code::border::{APP, Interpreter};
use drip_compiler::{Source, build_for_caps, build_to_run, check};
use drip_engine::layout::{Along, Changes, hears};
use drip_engine::live::{End, Live, Out, Outside};
use drip_engine::window::{Letters, Window};
use drip_vm::{Limits, Vm};

const LIMITS: Limits = Limits {
    steps: 10_000_000,
    depth: 1000,
    copies: 10_000_000,
    bytes: 1 << 26,
    event: 1 << 20,
};

#[derive(Default)]
struct Said(Vec<Out>);

impl Outside for Said {
    fn say(&mut self, out: Out) {
        self.0.push(out);
    }
}

struct Phone {
    live: Live<Vm>,
    window: Window,
    said: Said,
    stops: Vec<String>,
}

fn errors(text: &str) -> String {
    let sources = [Source {
        name: "main",
        text,
        plugin: false,
    }];
    let files = [("main", text)];
    let errors = check(&sources).errors;
    errors.iter().map(|it| it.show_in(&files)).collect()
}

impl Phone {
    fn new(text: &str) -> Phone {
        let sources = [Source {
            name: "main",
            text,
            plugin: false,
        }];
        let app = check(&sources)
            .app
            .unwrap_or_else(|| panic!("{}", errors(text)));
        let main = app.decls.iter().position(|decl| decl.name == "main");
        let built = build_to_run(&app, &[main.unwrap()]);
        let built = built.unwrap_or_else(|errors| panic!("{errors:?}"));
        if let Err(errors) = &built.runs[0].func {
            panic!("{errors:?}");
        }
        let stops = (0..).map_while(|at| built.stop(at)).map(str::to_owned);
        let mut said = Said::default();
        let mut live = Live::new(Vm::empty(LIMITS), built.module.clone(), None, &mut said);
        live.tick(&mut said, 1_000);
        live.deliver(&mut said, &Window::begins()).unwrap();
        let start = live.vm.name(&built.runs[0].start);
        live.event(&mut said, APP, start, vec![]);
        let call = said.0.iter().find_map(|out| match out {
            Out::Start { call, .. } => Some(*call),
            _ => None,
        });
        live.answer(&mut said, call.unwrap(), vec![]);
        let mut phone = Phone {
            live,
            window: Window::default(),
            said,
            stops: stops.collect(),
        };
        phone.draw();
        phone
    }

    fn draw(&mut self) {
        let bytes = self.live.present(&mut self.said, &mut Letters).unwrap();
        self.window.apply(&bytes).unwrap();
    }

    fn send(&mut self, bytes: &[u8]) {
        self.live.deliver(&mut self.said, bytes).unwrap();
        self.draw();
    }

    fn press(&mut self, what: &str) {
        let parent = |node| self.live.views.parent(node);
        let tap = self.window.press(what, "", parent).expect(what);
        self.send(&tap);
    }

    fn press_long(&mut self, what: &str) {
        let parent = |node| self.live.views.parent(node);
        let press = self.window.press_long(what, "", parent).expect(what);
        self.send(&press);
    }

    /// Whether a text is there that is exactly this.
    fn has(&self, what: &str) -> bool {
        let screen = self.window.screen.to_string();
        screen.contains(&format!(" {what:?} size"))
    }

    fn bugs(&mut self) -> Vec<String> {
        let bug = |out: &Out| matches!(out, Out::Ended { end: End::Bug, .. });
        let count = self.said.0.drain(..).filter(bug).count();
        let last = self.live.vm.failure().map(|(_, it)| match it.bug {
            Bug::Stop(number) => self.stops[number as usize].clone(),
            bug => format!("{bug:?}"),
        });
        vec![last.unwrap_or_default(); count]
    }
}

const HOLDS: &str = r#"
state said = ""
state off = false
behavior Picks(what: text) { hold { said = "{said}{what}" } }
view Song(name: text) {
  box {
    says(.Button, disabled: off)
    text(name)
    tap { said = "{said}t" }
    hold { said = "{said}h" }
    Picks("b")
  }
}
screen Home() {
  text("said {said}")
  Song("Blue")
  box {
    text("Around")
    tap { said = "{said}T" }
    hold { said = "{said}H" }
    box {
      text("Taps")
      tap { said = "{said}i" }
    }
    box {
      text("Holds")
      hold { said = "{said}l" }
    }
    text("Neither")
  }
  box {
    text("Slow")
    hold {
      said = "{said}s"
      wait(1s)
    }
  }
  button("Off") { off = !off }
}
fn main() { go(Home()) }
"#;

#[test]
fn a_hold_runs_beside_a_tap() {
    let mut phone = Phone::new(HOLDS);
    phone.press("Blue");
    assert!(phone.has("said t"), "{}", phone.window.screen);
    // The behaviour hears it too, in the order in which they are written.
    phone.press_long("Blue");
    assert!(phone.has("said thb"), "{}", phone.window.screen);
    let mut nodes = phone.window.screen.nodes.values();
    let both = hears::TAP | hears::LONG;
    assert!(nodes.any(|it| it.hears == both));
    assert!(phone.bugs().is_empty());
}

#[test]
fn an_inner_part_with_its_own_goes_first() {
    let mut phone = Phone::new(HOLDS);
    phone.press_long("Neither");
    phone.press_long("Holds");
    assert!(phone.has("said Hl"), "{}", phone.window.screen);
    // The inner part takes only taps, and the finger is on it. So nothing hears a long press there.
    let parent = |node| phone.live.views.parent(node);
    assert!(phone.window.press_long("Taps", "", parent).is_none());
    // A part with only a `hold` leaves the tap to the one around it.
    phone.press("Holds");
    assert!(phone.has("said HlT"), "{}", phone.window.screen);
}

#[test]
fn a_hold_that_is_off_or_still_runs_takes_none() {
    let mut phone = Phone::new(HOLDS);
    phone.press_long("Slow");
    phone.press_long("Slow");
    assert!(phone.has("said s"), "{}", phone.window.screen);
    phone.press("Off");
    let parent = |node| phone.live.views.parent(node);
    assert!(phone.window.press_long("Blue", "", parent).is_none());
    phone.press("Off");
    phone.press_long("Blue");
    assert!(phone.has("said shb"), "{}", phone.window.screen);
}

#[test]
fn hold_and_action_on_one_part_do_not_build() {
    let both = |inside: &str| {
        errors(&format!(
            "behavior Held() {{ hold {{ toast(\"b\") }} }}\nscreen Home() {{\n  box {{\n    text(\"Milk\")\n    {inside}\n  }}\n}}\nfn main() {{ go(Home()) }}\n"
        ))
    };
    let action = "action(\"Remove\") { toast(\"a\") }";
    for hold in ["hold { toast(\"h\") }", "Held()"] {
        let said = both(&format!("{hold}\n    {action}"));
        assert!(
            said.contains("E072") && said.contains("same long press"),
            "{said}"
        );
    }
    // Each on a part of its own is fine.
    let said = both(&format!(
        "{action}\n    box {{ text(\"x\")  hold {{ toast(\"h\") }} }}"
    ));
    assert_eq!(said, "");
}

impl Phone {
    /// Presses the phone's back, and says whether Android would leave the app.
    fn back(&mut self) -> bool {
        self.said.0.retain(|out| !matches!(out, Out::Leave));
        self.send(&[8]);
        self.said.0.iter().any(|out| matches!(out, Out::Leave))
    }

    /// Whether Android gives the app its back.
    fn takes_back(&self) -> bool {
        self.window.screen.takes_back
    }

    /// Answers each `wait`.
    fn goes_on(&mut self) {
        let waits = |out: &Out| match out {
            Out::Start { call, .. } => Some(*call),
            _ => None,
        };
        let calls: Vec<u64> = self.said.0.iter().filter_map(waits).collect();
        self.said.0.retain(|out| !matches!(out, Out::Start { .. }));
        for call in calls {
            self.live.answer(&mut self.said, call, vec![]);
        }
        self.draw();
    }
}

const TABS: &str = r#"
state tab = 0
state said = ""
screen Home() {
  if tab != 0 {
    on back { tab = 0 }
  }
  text("tab {tab}")
  button("Two") { tab = 1 }
  button("Next") { go(Next()) }
}
screen Next() {
  text("Next page")
  button("Close") { back() }
  on back { said = "{said}n" }
  text("said {said}")
}
fn main() { go(Home()) }
"#;

#[test]
fn an_on_back_counts_only_while_it_is_there() {
    let mut phone = Phone::new(TABS);
    // On the first tab nothing hears it, so Android leaves the app by itself.
    assert!(!phone.takes_back());
    phone.press("Two");
    assert!(phone.takes_back());
    assert!(!phone.back());
    assert!(phone.has("tab 0"), "{}", phone.window.screen);
    assert!(!phone.takes_back());
    assert!(phone.back());
    assert!(phone.bugs().is_empty());
}

#[test]
fn back_in_a_script_asks_no_on_back() {
    let mut phone = Phone::new(TABS);
    phone.press("Next");
    assert!(phone.takes_back());
    assert!(!phone.back() && !phone.back());
    assert!(phone.has("said nn"), "{}", phone.window.screen);
    phone.press("Close");
    assert!(phone.has("tab 0"), "{}", phone.window.screen);
    // The page below has none that is there, and it's the last one.
    assert!(!phone.takes_back());
}

#[test]
fn a_gesture_moves_no_page_when_an_on_back_hears_it() {
    let mut phone = Phone::new(TABS);
    phone.press("Two");
    phone.press("Next");
    let begins = [14, 1, 0];
    phone.send(&begins);
    // Else the page below would be there too.
    assert!(!phone.has("tab 1"), "{}", phone.window.screen);
    let mut nodes = phone.window.screen.nodes.values();
    assert!(nodes.all(|it| it.follows.is_empty()));
    assert!(!phone.back());
    assert!(phone.has("said n"));
    // Without one it shows.
    let mut phone = Phone::new(&TABS.replace("on back { said", "on open { said"));
    phone.press("Next");
    phone.send(&begins);
    assert!(phone.has("tab 0") && phone.has("Next page"));
}

const INNER: &str = r#"
state said = ""
state inner = true
state open = false
state deeper = false
state page = 0
view Inner(name: text) {
  box {
    text(name)
    on back { said = "{said}{name}" }
  }
}
screen Home() {
  if inner {
    Inner("a")
    column { Inner("b") }
  }
  on back { said = "{said}1" }
  on back { said = "{said}2" }
  text("said {said}")
  button("Inner") { inner = !inner }
  button("Open") { open = true }
  dialog(open, () => { open = false }) {
    text("Lies over it")
    button("Deeper") { deeper = true }
    if deeper {
      on back { deeper = false }
    }
  }
}
fn main() { go(Home()) }
"#;

#[test]
fn the_innermost_on_back_counts_or_the_last_one() {
    let mut phone = Phone::new(INNER);
    phone.back();
    // Both views are inside the screen, and `b` was told after `a`.
    assert!(phone.has("said b"), "{}", phone.window.screen);
    phone.press("Inner");
    phone.back();
    assert!(phone.has("said b2"), "{}", phone.window.screen);
}

#[test]
fn what_lies_over_the_screen_closes_first() {
    let mut phone = Phone::new(INNER);
    phone.press("Open");
    phone.press("Deeper");
    // One inside the dialog comes before the dialog itself.
    phone.back();
    assert!(phone.has("Lies over it") && phone.has("said "));
    phone.back();
    assert!(!phone.has("Lies over it") && phone.has("said "));
    phone.back();
    assert!(phone.has("said b"), "{}", phone.window.screen);
}

const BUGS: &str = r#"
state kind = 0
state said = ""
state few = [1]
view Wrong() {
  if kind > 0 {
    on back {
      if kind == 2 { wait(1s) }
      if kind == 3 { while kind == 3 { said = "x" } }
      said = "wrong{few[7]}"
    }
  }
  text("said {said}")
}
screen Home() {
  button("Next") { go(Next()) }
}
screen Outer() {
  on back { said = "outer" }
  Wrong()
}
screen Next() {
  Wrong()
  button("Bug") { kind = 1 }
  button("Later") { kind = 2 }
  button("Endless") { kind = 3 }
  button("Outer") { kind = 1  go(Outer()) }
}
fn main() { go(Home()) }
"#;

#[test]
fn a_bug_in_an_on_back_never_locks_anyone_in() {
    for kind in ["Bug", "Endless"] {
        let mut phone = Phone::new(BUGS);
        phone.press("Next");
        phone.press(kind);
        assert!(!phone.back());
        assert_eq!(phone.bugs().len(), 1, "{kind}");
        // The same press closed the page, and only this one.
        assert!(phone.has("Next") && !phone.has("Bug"), "{kind}");
        assert!(phone.back());
    }
    // One around it hears the press then, because without the inner one it would have.
    let mut phone = Phone::new(BUGS);
    phone.press("Next");
    phone.press("Outer");
    phone.back();
    assert_eq!(phone.bugs().len(), 1);
    assert!(phone.has("said outer"), "{}", phone.window.screen);
}

#[test]
fn an_on_back_that_waits_holds_nobody() {
    // A bug after a pause still closes the page.
    let mut phone = Phone::new(BUGS);
    phone.press("Next");
    phone.press("Later");
    assert!(!phone.back());
    assert!(phone.has("Bug"));
    phone.goes_on();
    assert_eq!(phone.bugs().len(), 1);
    assert!(phone.has("Next") && !phone.has("Bug"));
    // A second press doesn't wait for the first one.
    let mut phone = Phone::new(BUGS);
    phone.press("Next");
    phone.press("Later");
    phone.back();
    phone.back();
    assert!(phone.has("Next") && !phone.has("Bug"));
}

#[test]
fn only_the_page_of_a_pager_that_is_seen_hears_back() {
    let text = r#"
state said = ""
state at = 0
view Page(n: int) {
  text("Page {n}")
  if n != 1 { on back { said = "{said}{n}" } }
}
screen Home() {
  text("said {said}")
  button("Second") { at = 1 }
  pager([0, 1, 2], at, next => { at = next }) { n => Page(n) }
}
fn main() { go(Home()) }
"#;
    let mut phone = Phone::new(text);
    assert!(phone.takes_back());
    phone.back();
    assert!(phone.has("said 0"), "{}", phone.window.screen);
    phone.press("Second");
    assert!(!phone.takes_back());
    assert!(phone.back());
}

const TURNS: &str = r#"
state said = ""
state big = false
screen Home() {
  let where = scrolled()
  on where.turned { up => said = if up { "{said}u" } else { "{said}d" } }
  text("said {said}")
  button("Other") { go(Other()) }
  button("Top") { where.show("first") }
  scroll(height: 300, scroll: where) {
    column {
      box(height: 100, mark: "first") { text("First") }
      box(height: 5000) { text("Rest") }
    }
  }
}
screen Other() { button("Close") { back() } }
fn main() { go(Home()) }
"#;

impl Phone {
    /// The marks of the only scroll, and its node.
    fn marks(&self) -> (u32, Vec<(i32, bool)>) {
        let mut nodes = self.window.screen.nodes.iter();
        let (id, node) = nodes.find(|it| it.1.scroll.is_some()).unwrap();
        (*id, node.marks.clone())
    }

    /// The renderer has seen that the finger goes the other way now.
    fn turns(&mut self, down: bool) {
        let (id, _) = self.marks();
        self.window.screen.nodes.get_mut(&id).unwrap().marks[0].1 = down;
        self.send(&[&[18][..], &id.to_le_bytes(), &[0, 0, u8::from(down)]].concat());
    }
}

#[test]
fn a_scroll_that_turns_says_so_once() {
    let mut phone = Phone::new(TURNS);
    // Below 0 it's how far a finger has to go the other way, in pixels. It begins as if it had gone up.
    assert_eq!(phone.marks().1, [(-24, false)]);
    phone.turns(true);
    assert!(phone.has("said d"), "{}", phone.window.screen);
    phone.turns(false);
    phone.turns(true);
    assert!(phone.has("said dud"));
    // The renderer keeps the way through a visit to another screen, so nothing is said twice.
    phone.press("Other");
    phone.press("Close");
    assert_eq!(phone.marks().1, [(-24, true)]);
    assert!(phone.has("said dud"));
    // At the top it's up, whatever brought it there.
    let ups = phone.window.settle_marks();
    assert_eq!(ups.len(), 1);
    phone.send(&ups[0]);
    assert!(phone.has("said dudu"));
    assert!(phone.window.settle_marks().is_empty());
}

const SLIPS: &str = r#"
state tab = 0
state tall = false
state more = 0
fn too_early(away: Slip) -> int! {
  wait(1s)
  away.show()
  fail("not now")
}
view Bar(away: Slip) {
  box(move_y: away.y, opacity: away.follow([0: 1, 74: 0])) { text("Bar") }
  button("Inside") { away.show() }
}
screen Home() {
  let away = slip(if tall { 110 } else { 74 })
  button("Tall") { tall = !tall }
  button("More") { more += 1 }
  button("Show") { away.show() }
  button("Undo") { too_early(away) else undo }
  button("Tab") {
    tab += 1
    away.show()
  }
  button("Other") { go(Other()) }
  text("{tab} {more}")
  scroll(height: 300) { box(height: 5000) { text("Rest") } }
  Bar(away)
}
screen Other() { button("Close") { back() } }
fn main() { go(Home()) }
"#;

impl Phone {
    /// The part whose scrolls take a bar along: its node, how far, and whether the bar is away.
    fn slip(&self) -> (u32, f32, bool) {
        let mut nodes = self.window.screen.nodes.iter();
        let (id, node) = nodes.find(|it| it.1.slip > 0.0).unwrap();
        (*id, node.slip, node.slipped)
    }

    /// The renderer has brought it to an end.
    fn slips(&mut self, away: bool) {
        let (id, ..) = self.slip();
        self.window.screen.nodes.get_mut(&id).unwrap().slipped = away;
        self.send(&[&[19][..], &id.to_le_bytes(), &[u8::from(away)]].concat());
    }
}

#[test]
fn a_bar_goes_along_with_the_scrolls_around_it() {
    let mut phone = Phone::new(SLIPS);
    let (home, height, away) = phone.slip();
    assert_eq!((height, away), (74.0, false));
    // The bar runs along that part, though another view draws it.
    let follows = |phone: &Phone| {
        let nodes = phone.window.screen.nodes.values();
        let all: Vec<_> = nodes.flat_map(|it| it.follows.clone()).collect();
        all
    };
    let all = follows(&phone);
    assert_eq!(all.len(), 2, "{}", phone.window.screen);
    assert!(all.iter().all(|it| it.along == Along::Slip(home)));
    let fades = all.iter().find(|it| it.what == Changes::Opacity).unwrap();
    assert_eq!(fades.points, [[0.0, 1.0], [74.0, 0.0]]);
    // Drawn again, it stays away. No script hears that it went, so nothing is drawn for that.
    phone.slips(true);
    phone.press("More");
    assert_eq!(phone.slip(), (home, 74.0, true));
    phone.press("Tall");
    assert_eq!(phone.slip(), (home, 110.0, true));
    phone.press("Tall");
    // After another screen the renderer begins anew, and it's still away.
    phone.press("Other");
    assert!(phone.window.screen.nodes.values().all(|it| it.slip == 0.0));
    phone.press("Close");
    let (again, height, away) = phone.slip();
    assert_eq!((height, away), (74.0, true));
    assert!(
        follows(&phone)
            .iter()
            .all(|it| it.along == Along::Slip(again))
    );
}

#[test]
fn a_script_brings_a_bar_back() {
    let mut phone = Phone::new(SLIPS);
    for back in ["Show", "Inside", "Tab"] {
        phone.slips(true);
        phone.press(back);
        assert!(!phone.slip().2, "{back}");
    }
    phone.slips(true);
    phone.press("Undo");
    phone.goes_on();
    assert!(phone.slip().2, "it was undone");
    // Between its ends the engine still has it there, and a `show` goes out all the same.
    phone.slips(false);
    let (id, ..) = phone.slip();
    phone.window.screen.nodes.get_mut(&id).unwrap().slipped = true;
    phone.press("Show");
    assert!(!phone.slip().2);
}

/// The bar would have nothing to go along with, and nobody would find out why it never moves.
#[test]
fn a_slip_belongs_into_a_view() {
    let text = "fn far() -> Slip { return slip(74) }\nscreen Home() {\n  let it = far()\n  box(move_y: it.y) { text(\"x\") }\n}\nfn main() { go(Home()) }\n";
    let app = check(&[Source {
        name: "main",
        text,
        plugin: false,
    }]);
    let app = app.app.unwrap_or_else(|| panic!("{}", errors(text)));
    let main = app.decls.iter().position(|decl| decl.name == "main");
    let built = build_to_run(&app, &[main.unwrap()]);
    let said = match built {
        Err(errors) => format!("{errors:?}"),
        Ok(built) => format!("{:?}", built.runs[0].func.as_ref().err()),
    };
    assert!(said.contains("A `slip` can't run here"), "{said}");
}

const STAYING: &str = r#"
state staying = false
screen Home() {
  let away = slip(74, stay: staying)
  button("Stay") { staying = !staying }
  scroll(height: 300) { box(height: 5000) { text("Rest") } }
  box(move_y: away.y) { text("Bar") }
}
fn main() { go(Home()) }
"#;

#[test]
fn a_slip_passes_stay_to_the_engine() {
    let mut phone = Phone::new(STAYING);
    let stay = |phone: &Phone| {
        let node = phone
            .window
            .screen
            .nodes
            .values()
            .find(|it| it.slip == 74.0)
            .unwrap();
        (node.slip_first, node.slip_stay)
    };
    assert_eq!(stay(&phone), (false, false));
    phone.press("Stay");
    assert_eq!(stay(&phone), (false, true));
    phone.press("Stay");
    assert_eq!(stay(&phone), (false, false));
}

#[test]
fn has_slip_stay_guard_picks_the_branch() {
    let text = r#"
screen Home() {
  let away = if has slip.stay { slip(74, stay: true) } else { slip(74) }
  text(if has slip.stay { "with stay" } else { "without stay" })
  scroll(height: 300) { box(height: 5000) { text("Rest") } }
  box(move_y: away.y) { text("Bar") }
}
fn main() { go(Home()) }
"#;
    let sources = [Source {
        name: "main",
        text,
        plugin: false,
    }];
    let checked = check(&sources);
    assert!(checked.errors.is_empty(), "{:?}", checked.errors);
    let app = checked.app.unwrap();
    let main = app
        .decls
        .iter()
        .position(|decl| decl.name == "main")
        .unwrap();
    let has_stay = |cap: &str| cap == "slip.stay";
    let lacking_stay = |_: &str| false;
    let with = build_for_caps(&app, &[main], &|_, _| true, &|_| true, &has_stay).unwrap();
    let without = build_for_caps(&app, &[main], &|_, _| true, &|_| true, &lacking_stay).unwrap();
    assert!(with.module.texts.iter().any(|it| it == "with stay"));
    assert!(
        !with.module.texts.iter().any(|it| it == "without stay"),
        "the old branch went out"
    );
    assert!(without.module.texts.iter().any(|it| it == "without stay"));
    assert!(
        !without.module.texts.iter().any(|it| it == "with stay"),
        "the new branch went out"
    );
}
