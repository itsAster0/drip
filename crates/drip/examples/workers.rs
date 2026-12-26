//! How long the work of `trials/speed/workers.drip` holds up the screen, without and with a worker:
//! `drip build trials/speed/workers.drip out/workers`, then `cargo run --release -p drip --example workers -- out/workers 10000`.

use drip_android::app::{App, LIMITS, Now, load};
use drip_android::engine::Phone;
use drip_android::replay::Replays;
use drip_android::values::Say;
use drip_engine::layout::Measure;
use drip_engine::window::{Letters, Window};
use drip_vm::workers::{Config, Done, Workers};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

const ROUNDS: usize = 9;

#[derive(Default)]
struct Screen {
    window: Window,
    trouble: Option<String>,
}

impl Measure for Screen {
    fn measure(&mut self, questions: &[u8]) -> Vec<u8> {
        Letters.measure(questions)
    }
}

impl Phone for Screen {
    fn present(&mut self, block: &[u8]) -> Result<(), String> {
        let applied = self.window.apply(block);
        applied.map_err(|wrong| format!("{wrong:?}"))
    }

    fn say(&mut self, say: &Say) {
        if let Say::Trouble(why) = say {
            self.trouble = Some(why.to_string());
        }
    }
}

struct Runs {
    app: App,
    screen: Screen,
    began: Instant,
    hears: Receiver<Done>,
}

impl Runs {
    fn new(module: &[u8]) -> Runs {
        let now = Now {
            clock: 1_780_000_000_000,
            run: Duration::ZERO,
        };
        let mut screen = Screen::default();
        let module = load(module).expect("a module of this version");
        let replays = Replays::default();
        let mut app = App::new(module, None, now, None, "".into(), replays, &mut screen);
        let (tells, hears) = channel();
        let sink = Arc::new(move |done| _ = tells.send(done));
        app.work_beside(Workers::new(Config::new(LIMITS), sink));
        let began = Instant::now();
        let mut runs = Runs {
            app,
            screen,
            began,
            hears,
        };
        runs.round(|app, screen| app.deliver(&Window::sized(980), screen).unwrap());
        runs
    }

    /// What the engine does before it can draw or hear a tap again.
    fn round(&mut self, then: impl FnOnce(&mut App, &mut Screen)) -> Duration {
        let began = Instant::now();
        let now = Now {
            clock: 1_780_000_000_000 + self.began.elapsed().as_millis() as i64,
            run: self.began.elapsed(),
        };
        self.app.at(now, &mut self.screen);
        then(&mut self.app, &mut self.screen);
        self.app.work(&mut self.screen);
        self.app.present(&mut self.screen).unwrap();
        began.elapsed()
    }

    /// How long the press held up the screen, how long the answer of the worker did, and the time until it was shown.
    fn press(&mut self, what: &str) -> [Duration; 3] {
        let parent = |node| self.app.views().parent(node);
        let tap = self.screen.window.press(what, "", parent).expect(what);
        let began = Instant::now();
        let press = self.round(|app, screen| app.deliver(&tap, screen).unwrap());
        let mut answer = Duration::ZERO;
        if what.ends_with("beside") {
            // No room for a copy is heard of too.
            let done = self.hears.recv_timeout(Duration::from_secs(120)).unwrap();
            answer = self.round(|app, screen| app.worked(done, screen));
        }
        let shown = began.elapsed();
        while self.app.clean(&mut self.screen) {}
        [press, answer, shown]
    }
}

fn main() {
    let mut args = std::env::args().skip(1);
    let module = args.next().expect("the built module");
    let rows = args.next().expect("how many records");
    let module = std::fs::read(module).expect("the module");
    println!("{rows} records, median of {ROUNDS} rounds, in ms");
    println!("work           |  press | answer |  shown | says");
    for what in ["sort", "search", "json"] {
        let mut runs = Runs::new(&module);
        runs.press(&format!("make {rows}"));
        if what == "json" {
            runs.press("write");
        }
        for what in [what.to_string(), format!("{what} beside")] {
            runs.screen.trouble = None;
            let mut all: Vec<_> = (0..ROUNDS).map(|_| runs.press(&what)).collect();
            let [press, answer, shown] = [0, 1, 2].map(|part| {
                all.sort_by_key(|it| it[part]);
                all[ROUNDS / 2][part].as_secs_f64() * 1000.0
            });
            let texts = runs.screen.window.texts();
            let says = runs.screen.trouble.take();
            let says = says.unwrap_or_else(|| texts.first().map_or("".into(), |it| it.1.clone()));
            println!("{what:<14} | {press:6.2} | {answer:6.2} | {shown:6.2} | {says}");
        }
    }
}
