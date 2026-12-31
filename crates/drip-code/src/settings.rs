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
    /// Update times in milliseconds.
    pub update_after: u32,
    pub update_every: u32,
    pub update_on_leave: bool,
    pub ready_wait: u32,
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
            update_after: 3000,
            update_every: 1_800_000,
            update_on_leave: false,
            ready_wait: 15_000,
        }
    }
}

impl Settings {
    /// In wire order. The compiler uses the same bounds for its diagnostics.
    pub fn fields(self) -> [(&'static str, u32, u32, u32); 17] {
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
            ("updates after", self.update_after, 0, 3000),
            ("updates every", self.update_every, 60_000, 1_800_000),
            ("updates on_leave", self.update_on_leave.into(), 0, 1),
            ("updates ready_wait", self.ready_wait, 1000, 30_000),
        ]
    }

    pub fn valid(self) -> bool {
        self.fields().iter().all(|&(key, value, low, high)| {
            (matches!(key, "workers" | "display width") && value == 0)
                || (low..=high).contains(&value)
        })
    }

    /// Non-default settings as `(id, value)` pairs in strictly increasing ID order.
    pub fn custom_pairs(self) -> Vec<(u16, u32)> {
        let usual = Self::default().fields();
        let own = (0..).zip(self.fields().into_iter().zip(usual));
        own.filter(|(_, (own, usual))| own.1 != usual.1)
            .map(|(id, (own, _))| (id, own.1))
            .collect()
    }

    /// Sets one field by its place in [`fields`](Self::fields).
    pub fn set_by_id(&mut self, id: u16, value: u32) -> Result<(), &'static str> {
        match id {
            0 => self.memory = value,
            1 => self.warn = value,
            2 => {
                self.lower = match value {
                    0 => false,
                    1 => true,
                    _ => return Err("invalid lowering flag"),
                };
            }
            3 => self.saved = value,
            4 => self.each = value,
            5 => self.trim = value,
            6 => self.workers = value,
            7 => self.pool = value,
            8 => self.waiting = value,
            9 => self.steps = value,
            10 => self.kept = value,
            11 => self.display_width = value,
            12 => self.display_limit = value,
            13 => self.update_after = value,
            14 => self.update_every = value,
            15 if value <= 1 => self.update_on_leave = value == 1,
            16 => self.ready_wait = value,
            _ => return Err("a setting is unknown"),
        }
        Ok(())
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
        // One tagged `(id: u16, value: u32)` entry adds 6 bytes over the empty settings list.
        assert_eq!(bytes.len(), empty.len() + 6);
        assert_eq!(
            check(decode(&bytes).unwrap()).unwrap().settings,
            module.settings
        );
        // Every setting survives a round-trip and an out-of-range value is refused.
        for id in 0..17u16 {
            let mut bad = bytes.clone();
            let at = empty.len();
            bad[at..at + 2].copy_from_slice(&id.to_le_bytes());
            bad[at + 2..at + 6].fill(255);
            assert!(decode(&bad).and_then(check).is_err(), "id {id}");
        }
        // Unknown setting ID is refused at decode.
        let mut unknown = bytes.clone();
        let at = empty.len();
        unknown[at..at + 2].copy_from_slice(&99u16.to_le_bytes());
        assert_eq!(decode(&unknown).unwrap_err().why, "a setting is unknown");
        // Duplicate or out-of-order setting IDs are refused at decode.
        let mut two = empty.clone();
        let count_at = empty.len() - 4;
        two[count_at..count_at + 4].copy_from_slice(&2u32.to_le_bytes());
        two.extend_from_slice(&1u16.to_le_bytes());
        two.extend_from_slice(&50u32.to_le_bytes());
        two.extend_from_slice(&0u16.to_le_bytes());
        two.extend_from_slice(&(64 * MB).to_le_bytes());
        assert_eq!(decode(&two).unwrap_err().why, "settings aren't in order");

        module.settings.saved = 16 * MB;
        assert!(check(module).is_err());
    }
}
