//! The part in Rust, so that one app has plugins in both languages.

use crate::plugin::captcha::Captcha;
use drip_plugin::{App, Tries};

pub struct CaptchaAnswer;

impl CaptchaAnswer {
    pub fn new(_: App) -> Self {
        CaptchaAnswer
    }
}

impl Captcha for CaptchaAnswer {
    fn read(&mut self, call: Tries<String>, _: String) {
        // As a real one, which reads the picture on a thread of its own.
        std::thread::spawn(move || call.done("ABCDEF".into()));
    }
}
