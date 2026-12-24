// `drip native` wrote this file. A change here is lost.

/// The types and effects of the plugins.
#[allow(dead_code)]
pub mod plugin {
}

/// The code of the plugins.
mod native {
}

/// The plugins in Rust of this app.
pub struct Plugins {
    app: ::drip_plugin::App,
}

impl Plugins {
    pub fn new(app: ::drip_plugin::App) -> Self {
        Plugins {
            app,
        }
    }
}

impl ::drip_plugin::Plugins for Plugins {
    #[allow(unused_variables, unused_mut, unreachable_code, clippy::match_single_binding)]
    fn asked(&mut self, call: u64, effect: &str, inputs: &[::drip_plugin::Value]) -> bool {
        let (app, mut from) = (self.app.clone(), ::drip_plugin::Slots(inputs));
        match effect {
            _ => return false,
        }
        true
    }
}
