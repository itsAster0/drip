//! What `drip look` asks about an app that goes through a recording. Nothing on a phone calls this, so no app has it in its library.

use super::App;
use drip_engine::live::Live;
use drip_vm::Vm;

impl App {
    /// The engine, to look at it.
    pub fn live(&mut self) -> &mut Live<Vm> {
        &mut self.live
    }
}
