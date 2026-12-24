//! What is private in a `saved` is sealed before it goes into a file.

/// The phone's secure store. The writer's thread asks it, so it may take its time. On Android a key in the Keystore should wrap a key
/// for AES-GCM, because a call of the Keystore takes milliseconds.
pub trait Vault: Send + 'static {
    /// Gives bytes that say nothing about the value but its length. `None` when it can't right now: then nothing of this event is
    /// written, and the next write tries again. When the key is gone for good, it should make a new one.
    fn seal(&mut self, value: &[u8]) -> Option<Vec<u8>>;
    /// The app's first screen waits for this.
    fn open(&mut self, sealed: &[u8]) -> Opened;
}

/// What came of opening something sealed. An answer that isn't sure has to be `NotNow`, because `Gone` removes the value.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Opened {
    Value(Vec<u8>),
    /// These bytes were changed, or sealed with a key that is gone, as after a move to another phone. The value counts as never saved.
    Gone,
    /// The store doesn't work at this moment. The value stays in the files for the next start.
    NotNow,
}

/// For tests on a computer. Everyone who has this code can open what it sealed.
#[derive(Default)]
pub struct ToyVault {
    key: u64,
    sealed: u64,
}

impl ToyVault {
    /// Each phone has a key of its own.
    pub fn new(key: u64) -> Self {
        ToyVault { key, sealed: 0 }
    }

    /// Changes the bytes, or changes them back. Gives a checksum of both.
    fn mix(&self, number: u64, bytes: &mut [u8], opens: bool) -> u64 {
        let mut state = self.key ^ number.wrapping_mul(0x9e37_79b9_7f4a_7c15);
        for byte in bytes {
            state = (state ^ state >> 29).wrapping_mul(0xbf58_476d_1ce4_e5b9) + 1;
            let before = *byte;
            *byte ^= (state >> 32) as u8;
            state ^= u64::from(if opens { *byte } else { before });
        }
        state
    }
}

impl Vault for ToyVault {
    fn seal(&mut self, value: &[u8]) -> Option<Vec<u8>> {
        // Equal values look different each time, as they should.
        self.sealed += 1;
        let mut bytes = value.to_vec();
        let sum = self.mix(self.sealed, &mut bytes, false);
        bytes.extend(self.sealed.to_le_bytes());
        bytes.extend(sum.to_le_bytes());
        Some(bytes)
    }

    fn open(&mut self, sealed: &[u8]) -> Opened {
        let parts = sealed.split_last_chunk().and_then(|(rest, sum)| {
            let (bytes, number) = rest.split_last_chunk()?;
            Some((bytes, u64::from_le_bytes(*number), u64::from_le_bytes(*sum)))
        });
        let Some((bytes, number, sum)) = parts else {
            return Opened::Gone;
        };
        let mut bytes = bytes.to_vec();
        if self.mix(number, &mut bytes, true) == sum {
            Opened::Value(bytes)
        } else {
            Opened::Gone
        }
    }
}
