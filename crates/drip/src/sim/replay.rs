//! Writes a minimized simulation fault as a `drip replay 1` file by driving the phone `App` + `Recorder`
//! directly (guaranteeing exact `drip replay` parity and masking all `private` values).

use drip_android::app::{App, Now, load};
use drip_android::engine::Phone;
use drip_android::replay::{Recorder, Replays, To};
use drip_android::values::{News, Say};
use drip_code::Checked;
use drip_code::border::{Kept, Value};
use drip_engine::layout::{Id, Measure, WINDOW};
use drip_engine::live::Way;
use drip_engine::release::sha256;
use drip_engine::saved::{Pretend, Reads, Saved, ToyVault};
use drip_engine::window::{Letters, Window};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// One recorded event during the final minimized replay pass.
#[derive(Clone, Debug)]
pub enum ReplayEvent {
    Window {
        ms: u64,
        width: i32,
        height: i32,
        letters: f32,
        dark: bool,
        rtl: bool,
    },
    Tap {
        ms: u64,
        way: String,
    },
    Long {
        ms: u64,
        way: String,
    },
    Typed {
        ms: u64,
        way: String,
        text: String,
        hidden: bool,
    },
    Back {
        ms: u64,
    },
    Background {
        ms: u64,
    },
    Online {
        ms: u64,
    },
    Renderer {
        ms: u64,
    },
    Active {
        ms: u64,
    },
    Clock {
        clock: i64,
    },
    Happened {
        ms: u64,
        event: String,
        inputs: Vec<Value>,
    },
    Answer {
        ms: u64,
        effect: String,
        nth: usize,
        results: Vec<Value>,
    },
}

/// Collected replay log for one minimized run.
#[derive(Default, Debug)]
pub struct ReplayLog {
    pub clock: i64,
    pub saved: Vec<(String, Option<Kept>)>,
    pub events: Vec<ReplayEvent>,
    /// True when the run relied on answering an internal Drip function that `drip replay` cannot drive from `main`.
    pub non_replayable: bool,
    pub had_screen: bool,
}

impl ReplayLog {
    /// Resets the log after a simulated `kill` + restart so the file starts cleanly from the post-restart `saved` state.
    pub fn reset_after_kill(&mut self, clock: i64) {
        self.clock = clock;
        self.saved.clear();
        self.events.clear();
    }
}

struct Screen {
    window: Window,
}

impl Measure for Screen {
    fn measure(&mut self, questions: &[u8]) -> Vec<u8> {
        Letters.measure(questions)
    }
}

impl Phone for Screen {
    fn present(&mut self, block: &[u8]) -> Result<(), String> {
        self.window
            .apply(block)
            .map_err(|wrong| format!("{wrong:?}"))
    }

    fn say(&mut self, say: &Say) {
        if let Say::Renderer = say {
            self.window = Window {
                height: self.window.height,
                ..Window::default()
            };
        }
    }
}

/// Writes `log` as a `drip replay 1` file into `dir` using the phone `App` + `Recorder`.
pub fn write_file(
    dir: &Path,
    phone_module: &Checked,
    seed: u64,
    index: usize,
    log: &ReplayLog,
) -> Option<PathBuf> {
    if log.non_replayable || !log.had_screen {
        return None;
    }
    let bytes = drip_code::encode(phone_module);
    let sha = sha256(&bytes).to_string();
    let module = load(&bytes).ok()?;
    let files = Pretend::new(0);
    let mut store = Saved::in_memory(&files, ToyVault::new(1)).ok()?;
    store.reads = Some(Reads {
        read: vec![],
        given: log.saved.clone(),
    });
    let mut clock = log.clock;
    let start_now = Now {
        clock,
        run: Duration::ZERO,
    };
    let recorder = Recorder::new(
        &module,
        &sha,
        "none",
        start_now,
        seed,
        To::Replay { lately: false },
        false,
    );
    let replays = Replays {
        files: None,
        recorder: Some(recorder),
    };
    let mut screen = Screen {
        window: Window::default(),
    };
    let mut app = App::new(
        module,
        Some(store),
        start_now,
        None,
        "none".into(),
        replays,
        &mut screen,
    );
    app.work(&mut screen);
    let _ = app.present(&mut screen);

    let mut last_ms = 0u64;
    for ev in &log.events {
        let ms = event_ms(ev).unwrap_or(last_ms).max(last_ms);
        last_ms = ms;
        if let ReplayEvent::Clock { clock: next } = ev {
            clock = *next;
            continue;
        }
        let now = Now {
            clock: clock + ms as i64,
            run: Duration::from_millis(ms),
        };
        app.at(now, &mut screen);
        match ev {
            ReplayEvent::Window {
                width,
                height,
                letters,
                dark,
                rtl,
                ..
            } => {
                let mut ev_bytes = Window::event(*dark, false);
                ev_bytes[1..5].copy_from_slice(&width.to_le_bytes());
                ev_bytes[5..9].copy_from_slice(&height.to_le_bytes());
                ev_bytes[13..17].copy_from_slice(&letters.to_bits().to_le_bytes());
                ev_bytes[39] = u8::from(*rtl);
                screen.window.height = *height;
                let _ = app.deliver(&ev_bytes, &mut screen);
            }
            ReplayEvent::Tap { way, .. } => {
                let Some(parsed) = Way::read(way) else {
                    continue;
                };
                let Some(node) = find_node(&app, &screen.window, &parsed) else {
                    continue;
                };
                let Some([_, _, w, h]) = screen.window.screen.nodes.get(&node).map(|n| n.place)
                else {
                    continue;
                };
                let mut ev_bytes = vec![1];
                ev_bytes.extend(node.to_le_bytes());
                ev_bytes.extend((w as f32 / 2.0).to_le_bytes());
                ev_bytes.extend((h as f32 / 2.0).to_le_bytes());
                let _ = app.deliver(&ev_bytes, &mut screen);
            }
            ReplayEvent::Long { way, .. } => {
                let Some(parsed) = Way::read(way) else {
                    continue;
                };
                let Some(node) = find_node(&app, &screen.window, &parsed) else {
                    continue;
                };
                let ev_bytes = [&[2][..], &node.to_le_bytes()].concat();
                let _ = app.deliver(&ev_bytes, &mut screen);
            }
            ReplayEvent::Typed {
                way, text, hidden, ..
            } => {
                let Some(parsed) = Way::read(way) else {
                    continue;
                };
                let Some(node) = find_node(&app, &screen.window, &parsed) else {
                    continue;
                };
                let safe_text = if *hidden { "hidden" } else { text.as_str() };
                if let Some(ev_bytes) = screen.window.types(node, safe_text) {
                    let _ = app.deliver(&ev_bytes, &mut screen);
                }
            }
            ReplayEvent::Back { .. } => {
                let _ = app.deliver(&[8], &mut screen);
            }
            ReplayEvent::Background { .. } => {
                app.hear(News::Background, &mut screen);
            }
            ReplayEvent::Online { .. } => {
                app.hear(News::Online, &mut screen);
            }
            ReplayEvent::Renderer { .. } => {
                app.hear(News::Renderer, &mut screen);
            }
            ReplayEvent::Active { .. } => {
                app.hear(News::Active, &mut screen);
            }
            ReplayEvent::Happened { event, inputs, .. } => {
                app.hear(
                    News::Happened {
                        event: event.clone(),
                        inputs: inputs.clone(),
                    },
                    &mut screen,
                );
            }
            ReplayEvent::Answer {
                effect,
                nth,
                results,
                ..
            } => {
                let Some(call) = app.call_of(effect, *nth) else {
                    continue;
                };
                app.hear(
                    News::Answer {
                        call,
                        results: results.clone(),
                    },
                    &mut screen,
                );
            }
            ReplayEvent::Clock { .. } => {}
        }
        app.work(&mut screen);
        let _ = app.present(&mut screen);
    }

    let text = app.recorded(0);
    if text.is_empty() {
        return None;
    }
    let _ = std::fs::create_dir_all(dir);
    let path = dir.join(format!("drip-sim-{seed}-{index}.txt"));
    std::fs::write(&path, text).ok()?;
    Some(path)
}

fn event_ms(ev: &ReplayEvent) -> Option<u64> {
    match ev {
        ReplayEvent::Window { ms, .. }
        | ReplayEvent::Tap { ms, .. }
        | ReplayEvent::Long { ms, .. }
        | ReplayEvent::Typed { ms, .. }
        | ReplayEvent::Back { ms }
        | ReplayEvent::Background { ms }
        | ReplayEvent::Online { ms }
        | ReplayEvent::Renderer { ms }
        | ReplayEvent::Active { ms }
        | ReplayEvent::Happened { ms, .. }
        | ReplayEvent::Answer { ms, .. } => Some(*ms),
        ReplayEvent::Clock { .. } => None,
    }
}

fn find_node(app: &App, window: &Window, way: &Way) -> Option<Id> {
    window
        .screen
        .nodes
        .keys()
        .copied()
        .find(|&node| node != WINDOW && app.views().way_of(node) == *way)
}
