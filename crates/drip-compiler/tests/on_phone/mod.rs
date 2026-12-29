//! An app with plugins on a window of a test. Each test uses what it needs.
#![allow(dead_code)]

use drip_code::border::{APP, Interpreter};
use drip_code::{Bug, Checked};
use drip_compiler::{Source, build_to_run, check};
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
pub struct Said(Vec<Out>);

impl Outside for Said {
    fn say(&mut self, out: Out) {
        self.0.push(out);
    }
}

pub struct Phone {
    pub live: Live<Vm>,
    pub window: Window,
    pub said: Said,
    stops: Vec<String>,
}

/// The window of a phone that is so wide, and maybe reads from right to left.
pub fn window(width: i32, right_to_left: bool) -> Vec<u8> {
    let mut bytes = Window::sized(width);
    bytes[39] = u8::from(right_to_left);
    bytes
}

/// What is wrong with this app, or the app.
pub fn checked(text: &str, plugins: &[(&str, &str)]) -> Result<drip_compiler::typed::App, String> {
    let source = |name, text, plugin| Source { name, text, plugin };
    let mut sources = vec![source("main", text, false)];
    sources.extend(plugins.iter().map(|it| source(it.0, it.1, true)));
    let checked = check(&sources);
    let files: Vec<(&str, &str)> = sources.iter().map(|it| (it.name, it.text)).collect();
    let shown: String = checked.errors.iter().map(|it| it.show_in(&files)).collect();
    if shown.is_empty() {
        Ok(checked.app.unwrap())
    } else {
        Err(shown)
    }
}

/// What stopped this app from building, or the app (ignoring warnings).
pub fn built(text: &str, plugins: &[(&str, &str)]) -> Result<drip_compiler::typed::App, String> {
    let source = |name, text, plugin| Source { name, text, plugin };
    let mut sources = vec![source("main", text, false)];
    sources.extend(plugins.iter().map(|it| source(it.0, it.1, true)));
    let checked = check(&sources);
    let files: Vec<(&str, &str)> = sources.iter().map(|it| (it.name, it.text)).collect();
    let shown: String = checked
        .errors
        .iter()
        .filter(|it| !it.warning)
        .map(|it| it.show_in(&files))
        .collect();
    if shown.is_empty() {
        Ok(checked.app.unwrap())
    } else {
        Err(shown)
    }
}

impl Phone {
    pub fn new(text: &str, plugins: &[(&str, &str)], window: &[u8]) -> Phone {
        Phone::with(text, plugins, window, |module| module)
    }

    pub fn from_app(app: drip_compiler::typed::App, window: &[u8]) -> Phone {
        Phone::from_app_with(app, window, |module| module)
    }

    /// With a module that isn't what the compiler made of the app.
    pub fn with(
        text: &str,
        plugins: &[(&str, &str)],
        window: &[u8],
        other: impl FnOnce(Checked) -> Checked,
    ) -> Phone {
        let app = checked(text, plugins).unwrap_or_else(|errors| panic!("{errors}\n{text}"));
        Phone::from_app_with(app, window, other)
    }

    fn from_app_with(
        app: drip_compiler::typed::App,
        window: &[u8],
        other: impl FnOnce(Checked) -> Checked,
    ) -> Phone {
        let main = app.decls.iter().position(|decl| decl.name == "main");
        let built = build_to_run(&app, &[main.unwrap()]);
        let built = built.unwrap_or_else(|errors| panic!("{errors:?}"));
        if let Err(errors) = &built.runs[0].func {
            panic!("{errors:?}");
        }
        let stops = (0..).map_while(|at| built.stop(at)).map(str::to_owned);
        let mut said = Said::default();
        let mut live = Live::new(
            Vm::empty(LIMITS),
            other(built.module.clone()),
            None,
            &mut said,
        );
        live.tick(&mut said, 1_000);
        live.deliver(&mut said, window).unwrap();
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

    /// Gives how often a layout was asked.
    pub fn draw(&mut self) -> usize {
        let before = self.live.views.arranges;
        let bytes = self.live.present(&mut self.said, &mut Letters).unwrap();
        self.window.apply(&bytes).unwrap();
        self.live.views.arranges - before
    }

    pub fn press(&mut self, what: &str) -> usize {
        let parent = |node| self.live.views.parent(node);
        let tap = self.window.press(what, "", parent).expect(what);
        self.live.deliver(&mut self.said, &tap).unwrap();
        self.draw()
    }

    /// A finger moves the first part that scrolls.
    pub fn scroll(&mut self, to: i32) -> usize {
        let mut nodes = self.window.screen.nodes.iter_mut();
        let (id, node) = nodes.find(|it| it.1.scroll.is_some()).unwrap();
        // The renderer has moved already when the engine hears of it.
        node.scrolled[1] = to;
        let mut bytes = vec![4];
        bytes.extend(id.to_le_bytes());
        bytes.extend(0i32.to_le_bytes());
        bytes.extend(to.to_le_bytes());
        self.live.deliver(&mut self.said, &bytes).unwrap();
        self.draw()
    }

    /// The bugs since the last time that somebody asked.
    pub fn bugs(&mut self) -> Vec<String> {
        let bug = |out: &Out| matches!(out, Out::Ended { end: End::Bug, .. });
        let count = self.said.0.drain(..).filter(bug).count();
        let last = self.live.vm.failure().map(|(_, it)| match it.bug {
            Bug::Stop(number) => self.stops[number as usize].clone(),
            bug => format!("{bug:?}"),
        });
        vec![last.unwrap_or_default(); count]
    }

    /// Each text and each box that can be seen, with its place.
    pub fn places(&self) -> Vec<(String, [i32; 4])> {
        let parts = self.window.parts().into_iter();
        parts
            .map(|it| (it.text.map_or(it.kind, |it| it.1), it.place))
            .collect()
    }

    pub fn place(&self, what: &str) -> [i32; 4] {
        let places = self.places();
        let found = places.iter().find(|it| it.0 == what);
        found
            .unwrap_or_else(|| panic!("{what} isn't in {places:?}"))
            .1
    }
}
