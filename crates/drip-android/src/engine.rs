//! The engine's thread: takes events from the queue, and shows what they changed.

use crate::demo::Demo;
use drip_engine::layout::Measure;
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};

/// The events that the engine hasn't seen yet. The main thread only ever holds the lock to add one.
#[derive(Default)]
pub struct Inbox {
    waiting: Mutex<Waiting>,
    wake: Condvar,
}

#[derive(Default)]
struct Waiting {
    events: Vec<Vec<u8>>,
    closed: bool,
}

impl Inbox {
    fn lock(&self) -> MutexGuard<'_, Waiting> {
        self.waiting.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn send(&self, event: Vec<u8>) {
        self.lock().events.push(event);
        self.wake.notify_one();
    }

    pub fn close(&self) {
        self.lock().closed = true;
        self.wake.notify_one();
    }

    /// Waits for events and gives all there are, or `None` when it was closed.
    fn take(&self) -> Option<Vec<Vec<u8>>> {
        let waiting = self
            .wake
            .wait_while(self.lock(), |waiting| {
                waiting.events.is_empty() && !waiting.closed
            })
            .unwrap_or_else(PoisonError::into_inner);
        let mut waiting = waiting;
        (!waiting.closed).then(|| std::mem::take(&mut waiting.events))
    }
}

/// The renderer, as the engine's thread sees it.
pub trait Phone: Measure {
    /// Shows a block of docs/screen.md.
    fn present(&mut self, block: Vec<u8>) -> Result<(), String>;
}

/// Works until the inbox is closed or the app wants to end. All events that wait are answered with one block, so an engine that
/// is behind catches up.
pub fn run(inbox: &Inbox, phone: &mut dyn Phone) -> Result<(), String> {
    let mut app = Demo::new();
    while let Some(events) = inbox.take() {
        for event in events {
            app.hear(&event)
                .map_err(|wrong| format!("an event with a mistake: {wrong:?}"))?;
        }
        if app.done {
            break;
        }
        let block = app
            .present(phone)
            .map_err(|wrong| format!("an answer of measure with a mistake: {wrong:?}"))?;
        if !block.is_empty() {
            phone.present(block)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::demo::tests::{Ruler, window};
    use drip_engine::layout::Screen;
    use std::sync::mpsc::{Sender, channel};

    struct Test {
        shown: Sender<String>,
        screen: Screen,
    }

    impl Measure for Test {
        fn measure(&mut self, questions: &[u8]) -> Vec<u8> {
            Ruler.measure(questions)
        }
    }

    impl Phone for Test {
        fn present(&mut self, block: Vec<u8>) -> Result<(), String> {
            self.screen
                .apply(&block)
                .map_err(|wrong| format!("{wrong:?}"))?;
            self.shown.send(self.screen.to_string()).unwrap();
            Ok(())
        }
    }

    #[test]
    fn works_until_it_is_closed_or_back() {
        for last in [None, Some(vec![8])] {
            let (shown, screens) = channel();
            let inbox = Inbox::default();
            std::thread::scope(|scope| {
                let engine = scope.spawn(|| {
                    let screen = Screen::new();
                    run(&inbox, &mut Test { shown, screen })
                });
                inbox.send(window());
                assert!(screens.recv().unwrap().contains("\"Row 1\""));
                match last {
                    None => inbox.close(),
                    Some(back) => inbox.send(back),
                }
                assert_eq!(engine.join().unwrap(), Ok(()));
            });
        }
    }

    #[test]
    fn a_damaged_event_ends_it_with_a_message() {
        let inbox = Inbox::default();
        inbox.send(vec![1, 2]);
        let phone = &mut Test {
            shown: channel().0,
            screen: Screen::new(),
        };
        assert!(run(&inbox, phone).unwrap_err().contains("at: 1"));
    }
}
