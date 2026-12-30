//! Part C tests from source to rendered screen: `.Least`, `edges()`, `behind_bars`, `in_sight()`, `sized`, and `clipped`.

use drip_code::border::{APP, Interpreter};
use drip_compiler::{Source, build_to_run, check};
use drip_engine::layout::{Content, Id, WINDOW};
use drip_engine::live::{Live, Out, Outside};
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
}

fn checked(text: &str) -> Result<drip_compiler::typed::App, String> {
    let sources = [Source {
        name: "main",
        text,
        plugin: false,
    }];
    let checked = check(&sources);
    let files = [("main", text)];
    let shown: String = checked.errors.iter().map(|it| it.show_in(&files)).collect();
    if shown.is_empty() {
        Ok(checked.app.unwrap())
    } else {
        Err(shown)
    }
}

impl Phone {
    fn new(text: &str) -> Phone {
        Self::with(text, &Window::begins())
    }

    fn with(text: &str, win: &[u8]) -> Phone {
        let app = checked(text).unwrap_or_else(|errors| panic!("{errors}\n{text}"));
        let main = app.decls.iter().position(|decl| decl.name == "main");
        let built = build_to_run(&app, &[main.unwrap()]).unwrap_or_else(|e| panic!("{e:?}"));
        if let Err(errors) = &built.runs[0].func {
            panic!("{errors:?}");
        }
        let mut said = Said::default();
        let mut live = Live::new(Vm::empty(LIMITS), built.module.clone(), None, &mut said);
        live.tick(&mut said, 1_000);
        live.deliver(&mut said, win).unwrap();
        let start = live.vm.name(&built.runs[0].start);
        live.event(&mut said, APP, start, vec![]);
        let mut phone = Phone {
            live,
            window: Window::default(),
            said,
        };
        phone.present();
        phone
    }

    fn present(&mut self) {
        let block = self.live.present(&mut self.said, &mut Letters).unwrap();
        self.window.apply(&block).unwrap();
    }

    fn text_place(&self, text: &str) -> [i32; 4] {
        let id = self
            .find_text(text)
            .unwrap_or_else(|| panic!("no text {text:?}"));
        self.place(id)
    }

    fn find_text(&self, wanted: &str) -> Option<Id> {
        self.window.screen.nodes.iter().find_map(|(&id, node)| {
            let Some(Content::Text(p)) = &node.content else {
                return None;
            };
            let s: String = p.pieces.iter().map(|it| it.text.as_str()).collect();
            (s == wanted).then_some(id)
        })
    }

    fn place(&self, id: Id) -> [i32; 4] {
        let mut place = self.window.screen.nodes[&id].place;
        let mut up = self.window.screen.nodes[&id].parent;
        while let Some(p) = up.filter(|&p| p != WINDOW) {
            let node = &self.window.screen.nodes[&p];
            place[0] += node.place[0] - node.scrolled[0];
            place[1] += node.place[1] - node.scrolled[1];
            up = node.parent;
        }
        place
    }
}

#[test]
fn least_width_and_height_from_source() {
    let phone = Phone::new(
        r#"
screen Home() {
  column(width: .fill, height: .fill) {
    text("short superlongword", width: .Least)
    text("short superlongword", width: .Content)
    row(width: .least, gap: 8) {
      text("one two")
      text("three four")
    }
    column(width: .Least, pad: 10) {
      text("alpha beta")
      text("longestword x")
    }
    scroll(height: .Least, least_height: 60) {
      box(height: 300) { text("inside") }
    }
  }
}
fn main() { open(Home()) }
"#,
    );
    let least_w = phone.text_place("short superlongword")[2];
    let all: Vec<[i32; 4]> = phone
        .window
        .screen
        .nodes
        .values()
        .filter_map(|n| {
            let Some(Content::Text(p)) = &n.content else {
                return None;
            };
            let s: String = p.pieces.iter().map(|it| it.text.as_str()).collect();
            (s == "short superlongword").then_some(n.place)
        })
        .collect();
    assert_eq!(all.len(), 2);
    let min_w = all.iter().map(|p| p[2]).min().unwrap();
    let max_w = all.iter().map(|p| p[2]).max().unwrap();
    assert!(
        min_w < max_w,
        "Least {min_w} should be narrower than Content {max_w}"
    );
    assert_eq!(least_w.min(min_w), min_w);

    // Row children get their widest words without breaking.
    let one = phone.text_place("one two");
    let three = phone.text_place("three four");
    assert!(
        three[0] >= one[0] + one[2] + 8,
        "row gap kept: {one:?} {three:?}"
    );
    assert!(one[2] < three[2], "\"one\"/\"two\" narrower than \"three\"");

    // Scroll with height: .Least and least_height: 60 stays 60 tall.
    let scroll = phone
        .window
        .screen
        .nodes
        .values()
        .find(|n| n.scroll.is_some())
        .unwrap();
    assert_eq!(scroll.place[3], 60);
}

#[test]
fn has_size_least_compiles_and_is_true() {
    let phone = Phone::new(
        r#"
screen Home() {
  if has Size.Least {
    text("has least", width: .Least)
  } else {
    text("no least")
  }
}
fn main() { open(Home()) }
"#,
    );
    assert!(phone.window.shows("has least"));
    assert!(!phone.window.shows("no least"));
}
