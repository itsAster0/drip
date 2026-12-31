//! The bytes of the files, by `docs/saved.md`.

use super::Error;

const START: &[u8; 4] = b"SAVE";
pub const VERSION: u32 = 1;
/// The start and the version, then their checksum.
pub const HEADER: usize = 16;
/// The length of a record and its checksum, which come before it.
const FRONT: usize = 12;

pub fn header(version: u32) -> [u8; HEADER] {
    let mut out = [0; HEADER];
    out[..4].copy_from_slice(START);
    out[4..8].copy_from_slice(&version.to_le_bytes());
    let sum = checksum(0, &out[..8]);
    out[8..].copy_from_slice(&sum.to_le_bytes());
    out
}

/// Where a file ends, which is what the next record needs.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct End {
    pub size: usize,
    /// The checksum of the last record. The next one starts from it, so a record is only good in its own place.
    sum: u64,
}

impl End {
    pub const EMPTY: End = End {
        size: HEADER,
        sum: VERSION as u64,
    };

    pub fn add_record(&mut self, out: &mut Vec<u8>, body: &[u8]) {
        let length = (body.len() as u32).to_le_bytes();
        self.sum = checksum(checksum(self.sum, &length), body);
        self.size += FRONT + body.len();
        out.extend(length);
        out.extend(self.sum.to_le_bytes());
        out.extend(body);
    }
}

/// Gives the records of a file, up to the first one that isn't good.
pub struct Records<'a> {
    bytes: &'a [u8],
    pub end: End,
    pub good_header: bool,
}

impl<'a> Records<'a> {
    pub fn new(bytes: &'a [u8]) -> Result<Self, Error> {
        let mut r = Reader(bytes);
        let start = r.take(8).unwrap_or_default();
        let good = r.u64() == Some(checksum(0, start)) && start.starts_with(START);
        let version = Reader(start.get(4..).unwrap_or_default()).u32();
        let version = version.filter(|_| good);
        if let Some(newer) = version.filter(|v| *v > VERSION) {
            return Err(Error::Newer(newer));
        }
        Ok(Records {
            bytes,
            end: End::EMPTY,
            // Records start from their version, so they can be trusted even when these first bytes are damaged.
            good_header: version == Some(VERSION),
        })
    }
}

impl<'a> Iterator for Records<'a> {
    type Item = &'a [u8];

    fn next(&mut self) -> Option<&'a [u8]> {
        let mut r = Reader(self.bytes.get(self.end.size..)?);
        let length = r.take(4)?;
        let sum = r.u64()?;
        let body = r.take(Reader(length).u32()? as usize)?;
        if checksum(checksum(self.end.sum, length), body) != sum {
            return None;
        }
        self.end.size += FRONT + body.len();
        self.end.sum = sum;
        Some(body)
    }
}

/// How many bytes a value takes in a file.
pub fn size_of(key: &[u8], value: &[u8]) -> usize {
    9 + key.len() + value.len()
}

/// A value, and whether it's sealed. Without one, the key is removed.
pub fn put_change(out: &mut Vec<u8>, key: &[u8], value: Option<(&[u8], bool)>) {
    out.push(value.map_or(0, |(_, private)| 1 + u8::from(private)));
    let value = value.map(|it| it.0);
    out.extend((key.len() as u32).to_le_bytes());
    if let Some(value) = value {
        out.extend((value.len() as u32).to_le_bytes());
    }
    out.extend(key);
    out.extend(value.unwrap_or_default());
}

pub struct Reader<'a>(pub &'a [u8]);

pub type Read<'a> = (&'a [u8], Option<(&'a [u8], bool)>);

impl<'a> Reader<'a> {
    fn take(&mut self, count: usize) -> Option<&'a [u8]> {
        let (taken, rest) = self.0.split_at_checked(count)?;
        self.0 = rest;
        Some(taken)
    }

    pub fn u8(&mut self) -> Option<u8> {
        Some(self.take(1)?[0])
    }

    fn u32(&mut self) -> Option<u32> {
        Some(u32::from_le_bytes(self.take(4)?.try_into().ok()?))
    }

    pub fn u64(&mut self) -> Option<u64> {
        Some(u64::from_le_bytes(self.take(8)?.try_into().ok()?))
    }

    /// Everything that is left, as `put_change` wrote it.
    pub fn changes(mut self) -> Option<Vec<Read<'a>>> {
        let mut out = Vec::new();
        while !self.0.is_empty() {
            let private = match self.take(1)? {
                [0] => None,
                [1] => Some(false),
                [2] => Some(true),
                _ => return None,
            };
            let key = self.u32()? as usize;
            let value = match private {
                Some(private) => Some((self.u32()? as usize, private)),
                None => None,
            };
            let key = self.take(key)?;
            let value = match value {
                Some((length, private)) => Some((self.take(length)?, private)),
                None => None,
            };
            out.push((key, value));
        }
        Some(out)
    }
}

/// CRC-64/XZ, 8 bytes at a time. It finds any damage within 64 bits, and misses other damage once in 2^64 times.
/// `sum` is 0 or the checksum of what comes before.
pub fn checksum(sum: u64, bytes: &[u8]) -> u64 {
    let mut c = !sum;
    let (words, rest) = bytes.as_chunks::<8>();
    for word in words {
        let b = (c ^ u64::from_le_bytes(*word)).to_le_bytes();
        c = TABLES[7][b[0] as usize]
            ^ TABLES[6][b[1] as usize]
            ^ TABLES[5][b[2] as usize]
            ^ TABLES[4][b[3] as usize]
            ^ TABLES[3][b[4] as usize]
            ^ TABLES[2][b[5] as usize]
            ^ TABLES[1][b[6] as usize]
            ^ TABLES[0][b[7] as usize];
    }
    for byte in rest {
        c = TABLES[0][(c as u8 ^ byte) as usize] ^ (c >> 8);
    }
    !c
}

static TABLES: [[u64; 256]; 8] = {
    let mut t = [[0; 256]; 8];
    let mut i = 0;
    while i < 256 {
        let mut c = i as u64;
        let mut bit = 0;
        while bit < 8 {
            c = (c >> 1) ^ (if c & 1 == 1 { 0xc96c_5795_d787_0f42 } else { 0 });
            bit += 1;
        }
        t[0][i] = c;
        i += 1;
    }
    let mut n = 1;
    while n < 8 {
        let mut i = 0;
        while i < 256 {
            let c = t[n - 1][i];
            t[n][i] = (c >> 8) ^ t[0][(c & 0xff) as usize];
            i += 1;
        }
        n += 1;
    }
    t
};
