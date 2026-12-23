//! What is private in a `saved` is sealed before it goes into a file.

/// The phone's secure store. The writer's thread asks it, so it may take its time. On Android a key in the Keystore should wrap a key
/// for AES-GCM, because a call of the Keystore takes milliseconds.
pub trait Vault: Send + 'static {
    /// Gives bytes that say nothing about the value but its length. `None` when it can't right now: then nothing of this event is
    /// written, and the next write tries again. When the key is gone for good, it should make a new one.
    fn seal(&mut self, value: &[u8]) -> Option<Vec<u8>>;
    /// `None` when these bytes were changed, or sealed with a key that is gone, as after a move to another phone. Then the value counts
    /// as never saved.
    fn open(&mut self, sealed: &[u8]) -> Option<Vec<u8>>;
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

    fn open(&mut self, sealed: &[u8]) -> Option<Vec<u8>> {
        let (rest, sum) = sealed.split_last_chunk()?;
        let (bytes, number) = rest.split_last_chunk()?;
        let mut bytes = bytes.to_vec();
        let right = self.mix(u64::from_le_bytes(*number), &mut bytes, true);
        (right == u64::from_le_bytes(*sum)).then_some(bytes)
    }
}
