//! Resource limits travel with a release. No setting changes an instruction or an effect.
pub const KB: u32 = 1024;
pub const MB: u32 = 1024 * KB;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Settings {
    pub memory: u32,
    pub warn: u32,
    pub lower: bool,
    pub saved: u32,
    pub each: u32,
    pub trim: u32,
    /// Zero lets the phone choose from the number of cores.
    pub workers: u32,
    pub pool: u32,
    pub waiting: u32,
    pub steps: u32,
    pub kept: u32,
    /// Target phone width in units. Zero keeps the phone's own display size.
    pub display_width: u32,
    /// Max percentage the display size may scale up or down from the phone's own.
    pub display_limit: u32,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            memory: 128 * MB,
            warn: 75,
            lower: true,
            saved: 32 * MB,
            each: MB,
            trim: 28 * MB,
            workers: 0,
            pool: 64 * MB,
            waiting: 64,
            steps: 100_000_000,
            kept: 32,
            display_width: 0,
            display_limit: 15,
        }
    }
}

impl Settings {
    /// In wire order. The compiler uses the same bounds for its diagnostics.
    pub fn fields(self) -> [(&'static str, u32, u32, u32); 13] {
        [
            ("memory", self.memory, 32 * MB, 512 * MB),
            ("memory warn at", self.warn, 1, 99),
            ("memory lower", self.lower.into(), 0, 1),
            ("saved", self.saved, MB, self.memory.min(256 * MB)),
            ("saved each", self.each, KB, self.saved.min(16 * MB)),
            (
                "saved warn at",
                self.trim,
                KB,
                self.saved.saturating_sub(KB),
            ),
            ("workers", self.workers, 1, 4),
            ("workers memory", self.pool, MB, self.memory.min(256 * MB)),
            ("workers waiting", self.waiting, 1, 1024),
            ("script steps", self.steps, 10_000_000, 500_000_000),
            ("source kept", self.kept, 0, 1024),
            ("display width", self.display_width, 320, 520),
            ("display limit", self.display_limit, 0, 25),
        ]
    }

    pub fn valid(self) -> bool {
        self.fields().iter().all(|&(key, value, low, high)| {
            (matches!(key, "workers" | "display width") && value == 0)
                || (low..=high).contains(&value)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Module, check, decode, encode};

    #[test]
    fn a_small_phone_can_lower_limits_together() {
        let mut module = Module::default();
        module.settings.saved = 96 * MB;
        module.settings.trim = 84 * MB;
        let checked = check(module.clone()).unwrap();
        for cap in [0, 32 * MB, 64 * MB, 512 * MB] {
            let s = checked.clone().for_phone(cap).settings;
            assert_eq!(s.memory, cap.clamp(32 * MB, 128 * MB));
            assert!(s.valid());
        }
        module.settings.lower = false;
        let settings = module.settings;
        assert_eq!(check(module).unwrap().for_phone(64 * MB).settings, settings);
    }

    #[test]
    fn settings_survive_a_release_and_bad_limits_are_refused() {
        let mut module = Module::default();
        let empty = encode(&module);
        module.settings.memory = 256 * MB;
        let bytes = encode(&module);
        assert_eq!(bytes.len(), empty.len() + 52);
        assert_eq!(
            check(decode(&bytes).unwrap()).unwrap().settings,
            module.settings
        );
        for index in 0..13 {
            let mut bad = bytes.clone();
            let at = empty.len() + 4 * index;
            bad[at..at + 4].fill(255);
            assert!(decode(&bad).and_then(check).is_err());
        }
        module.settings.saved = 16 * MB;
        assert!(check(module).is_err());
    }
}
