//! What `drip look` asks about an app that goes through a recording. No app for a phone is built with this.

use super::App;
use drip_engine::live::Live;
use drip_vm::Vm;

impl App {
    /// The engine, to look at it.
    pub fn live(&mut self) -> &mut Live<Vm> {
        &mut self.live
    }
}
