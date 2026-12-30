//! Cached `ETag` values for `.list` requests, stored in `releases/etags`.
//!
//! Security rules (never turn an `ETag` into a tracking cookie):
//! - Only store an `ETag` when it equals the SHA-256 (64 hex) or MD5 (32 hex) of the exact bytes
//!   that arrived with it. Always store our own lowercase hex digest, never echoing server casing
//!   or weak `W/` prefixes.
//! - Only store for `.list` paths after signature verification succeeded and the release is `Here`
//!   (running now or ready for the next start). Never store for `.next`, switches, or failed/old
//!   lists.
//! - Bind the cache to a `context_hash` of the current APK build, key, running release, ready
//!   release, and failed set; any change drops stale entries automatically.
//!
//! Power-loss safety:
//! - `releases/etags` is a pure cache written atomically via `write_whole` (`.new` -> sync ->
//!   rename, no folder sync needed). A power cut before rename leaves the previous cache (or
//!   none); after rename without folder sync it leaves either old or new complete bytes, never
//!   half-written bytes. Any corrupt or mismatched file is silently treated as empty, costing at
//!   most one `200` fetch.

use std::collections::BTreeMap;

use super::state::{Id, State};
use super::store::write_whole;
use super::{List, Name, sha256};
use crate::saved::disk::Disk;

/// File name inside the `releases/` folder.
pub(super) const FILE: &str = "etags";

const MAGIC: &[u8; 4] = b"DETG";
const VERSION: u8 = 1;
const MAX_ENTRIES: usize = 8;
const MAX_PATH: usize = 512;
const MAX_RAW_ETAG: usize = 128;

/// Cached `.list` ETags for one phone state context.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(super) struct Etags {
    context: Name,
    /// Map from `.list` path to canonical lowercase hex digest (32-hex MD5 or 64-hex SHA-256).
    entries: BTreeMap<String, String>,
    dirty: bool,
}

impl Etags {
    pub(super) fn empty(context: Name) -> Self {
        Etags {
            context,
            entries: BTreeMap::new(),
            dirty: false,
        }
    }

    pub(super) fn get(&self, path: &str) -> Option<&str> {
        self.entries.get(path).map(String::as_str)
    }

    /// Records a canonical lowercase hex digest for a `.list` path.
    pub(super) fn set(&mut self, path: &str, canonical_hex: String) {
        if !valid_path(path) || !valid_canonical_etag(&canonical_hex) {
            return;
        }
        if self.entries.get(path).map(String::as_str) == Some(canonical_hex.as_str()) {
            return;
        }
        if !self.entries.contains_key(path) && self.entries.len() >= MAX_ENTRIES {
            // Bounded cache: evict the lexicographically first path before adding a new one.
            if let Some(first) = self.entries.keys().next().cloned() {
                self.entries.remove(&first);
            }
        }
        self.entries.insert(path.to_string(), canonical_hex);
        self.dirty = true;
    }

    pub(super) fn remove(&mut self, path: &str) {
        if self.entries.remove(path).is_some() {
            self.dirty = true;
        }
    }

    pub(super) fn is_dirty(&self) -> bool {
        self.dirty
    }

    pub(super) fn encode(&self) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(MAGIC);
        out.push(VERSION);
        out.extend_from_slice(&self.context.0);
        out.push(self.entries.len().min(MAX_ENTRIES) as u8);
        for (path, etag) in self.entries.iter().take(MAX_ENTRIES) {
            out.extend_from_slice(&(path.len() as u16).to_le_bytes());
            out.extend_from_slice(path.as_bytes());
            out.push(etag.len() as u8);
            out.extend_from_slice(etag.as_bytes());
        }
        let sum = sha256(&out);
        out.extend_from_slice(&sum.0);
        out
    }

    /// Decodes `releases/etags`. Returns `None` on any corruption, version mismatch, or context mismatch.
    pub(super) fn decode(bytes: &[u8], expected_context: Name) -> Option<Self> {
        let (body, sum) = bytes.split_last_chunk::<32>()?;
        if sha256(body).0 != *sum {
            return None;
        }
        let (magic, rest) = body.split_first_chunk::<4>()?;
        let (version, rest) = rest.split_first()?;
        if magic != MAGIC || *version != VERSION {
            return None;
        }
        let (context_bytes, rest) = rest.split_first_chunk::<32>()?;
        let context = Name(*context_bytes);
        if context != expected_context {
            return None;
        }
        let (count, mut rest) = rest.split_first()?;
        let count = usize::from(*count);
        if count > MAX_ENTRIES {
            return None;
        }
        let mut entries = BTreeMap::new();
        for _ in 0..count {
            let (path_len, after) = rest.split_first_chunk::<2>()?;
            let path_len = usize::from(u16::from_le_bytes(*path_len));
            if path_len == 0 || path_len > MAX_PATH {
                return None;
            }
            let (path_bytes, after) = after.split_at_checked(path_len)?;
            let path = std::str::from_utf8(path_bytes).ok()?;
            if !valid_path(path) {
                return None;
            }
            let (etag_len, after) = after.split_first()?;
            let etag_len = usize::from(*etag_len);
            if etag_len == 0 || etag_len > MAX_RAW_ETAG {
                return None;
            }
            let (etag_bytes, after) = after.split_at_checked(etag_len)?;
            let etag = std::str::from_utf8(etag_bytes).ok()?;
            if !valid_canonical_etag(etag) {
                return None;
            }
            entries.insert(path.to_string(), etag.to_string());
            rest = after;
        }
        if !rest.is_empty() {
            return None;
        }
        Some(Etags {
            context,
            entries,
            dirty: false,
        })
    }
}

/// Computes the context hash binding `releases/etags` to the phone's current release state.
/// Any change to the APK build, key, running release, ready release, or failed list invalidates it.
pub(super) fn context(inside: &List, state: &State, trying: Option<Id>) -> Name {
    let mut bytes = Vec::new();
    let short = inside.short_name();
    bytes.extend_from_slice(&(short.len() as u16).to_le_bytes());
    bytes.extend_from_slice(short.as_bytes());
    bytes.extend_from_slice(&inside.number.to_le_bytes());
    bytes.extend_from_slice(&state.key.turn.to_le_bytes());
    bytes.extend_from_slice(&(state.key.public.len() as u16).to_le_bytes());
    bytes.extend_from_slice(&state.key.public);
    let running = trying.or(state.good);
    put_opt_id(&mut bytes, running);
    put_opt_id(&mut bytes, state.next);
    bytes.extend_from_slice(&(state.failed.len() as u32).to_le_bytes());
    for id in &state.failed {
        bytes.extend_from_slice(&id.number.to_le_bytes());
        bytes.extend_from_slice(&id.name.0);
    }
    sha256(&bytes)
}

fn put_opt_id(out: &mut Vec<u8>, id: Option<Id>) {
    match id {
        Some(id) => {
            out.push(1);
            out.extend_from_slice(&id.number.to_le_bytes());
            out.extend_from_slice(&id.name.0);
        }
        None => out.push(0),
    }
}

/// Loads `releases/etags`, treating missing, corrupt, or stale-context files as empty.
pub(super) fn load(disk: &dyn Disk, expected_context: Name) -> Etags {
    disk.read(FILE)
        .ok()
        .and_then(|bytes| Etags::decode(&bytes, expected_context))
        .unwrap_or_else(|| Etags::empty(expected_context))
}

/// Atomically writes `releases/etags` (pure cache, no folder sync needed).
pub(super) fn save(disk: &mut dyn Disk, etags: &Etags) {
    if etags.entries.is_empty() {
        let _ = disk.remove(FILE);
    } else {
        let _ = write_whole(disk, FILE, &etags.encode());
    }
}

/// Validates a server `ETag` against the exact body bytes that arrived with it.
///
/// Accepts either a quoted header (`"<hex>"`, `W/"<hex>"`) or a pre-stripped hex string (as sent
/// across JNI from `Server.kt`), and returns our own canonical lowercase hex digest (64-hex
/// SHA-256 or 32-hex MD5) ONLY if it matches the digest of `body`. Any other value is dropped so
/// a server can never smuggle a cookie or leak bits through casing or weak-tag prefixes.
pub(super) fn matching_hash(raw: &str, body: &[u8]) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > MAX_RAW_ETAG {
        return None;
    }
    if trimmed.bytes().any(|byte| byte.is_ascii_control()) {
        return None;
    }
    let inner = if let Some(rest) = trimmed.strip_prefix("W/") {
        rest.strip_prefix('"')?.strip_suffix('"')?
    } else if trimmed.starts_with('"') {
        trimmed.strip_prefix('"')?.strip_suffix('"')?
    } else {
        // Pre-stripped hex from `Server.kt` must be strictly 32 or 64 lowercase hex digits.
        if !valid_canonical_etag(trimmed) {
            return None;
        }
        trimmed
    };
    if inner.len() == 64 && inner.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        let digest = sha256(body).to_string();
        return inner.eq_ignore_ascii_case(&digest).then_some(digest);
    }
    if inner.len() == 32 && inner.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        let digest = md5_hex(body);
        return inner.eq_ignore_ascii_case(&digest).then_some(digest);
    }
    None
}

fn valid_path(path: &str) -> bool {
    !path.is_empty()
        && path.len() <= MAX_PATH
        && path.ends_with(".list")
        && !path.bytes().any(|byte| byte.is_ascii_control())
}

fn valid_canonical_etag(etag: &str) -> bool {
    matches!(etag.len(), 32 | 64)
        && etag
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

/// MD5 from RFC 1321 in plain Rust, used only to verify S3/R2 single-part `ETag` headers
/// against bytes that are already authenticated by ECDSA-P256-SHA256.
pub(super) fn md5_hex(bytes: &[u8]) -> String {
    let digest = md5(bytes);
    let mut out = String::with_capacity(32);
    for byte in digest {
        use std::fmt::Write;
        let _ = write!(&mut out, "{byte:02x}");
    }
    out
}

fn md5(bytes: &[u8]) -> [u8; 16] {
    const SHIFT: [u32; 64] = [
        7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 5, 9, 14, 20, 5, 9, 14, 20, 5,
        9, 14, 20, 5, 9, 14, 20, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 6, 10,
        15, 21, 6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15, 21,
    ];
    const TABLE: [u32; 64] = [
        0xd76aa478, 0xe8c7b756, 0x242070db, 0xc1bdceee, 0xf57c0faf, 0x4787c62a, 0xa8304613,
        0xfd469501, 0x698098d8, 0x8b44f7af, 0xffff5bb1, 0x895cd7be, 0x6b901122, 0xfd987193,
        0xa679438e, 0x49b40821, 0xf61e2562, 0xc040b340, 0x265e5a51, 0xe9b6c7aa, 0xd62f105d,
        0x02441453, 0xd8a1e681, 0xe7d3fbc8, 0x21e1cde6, 0xc33707d6, 0xf4d50d87, 0x455a14ed,
        0xa9e3e905, 0xfcefa3f8, 0x676f02d9, 0x8d2a4c8a, 0xfffa3942, 0x8771f681, 0x6d9d6122,
        0xfde5380c, 0xa4beea44, 0x4bdecfa9, 0xf6bb4b60, 0xbebfbc70, 0x289b7ec6, 0xeaa127fa,
        0xd4ef3085, 0x04881d05, 0xd9d4d039, 0xe6db99e5, 0x1fa27cf8, 0xc4ac5665, 0xf4292244,
        0x432aff97, 0xab9423a7, 0xfc93a039, 0x655b59c3, 0x8f0ccc92, 0xffeff47d, 0x85845dd1,
        0x6fa87e4f, 0xfe2ce6e0, 0xa3014314, 0x4e0811a1, 0xf7537e82, 0xbd3af235, 0x2ad7d2bb,
        0xeb86d391,
    ];

    let mut state: [u32; 4] = [0x67452301, 0xefcdab89, 0x98badcfe, 0x10325476];
    let step = |state: &mut [u32; 4], block: &[u8; 64]| {
        let mut words = [0u32; 16];
        for (word, chunk) in words.iter_mut().zip(block.as_chunks::<4>().0) {
            *word = u32::from_le_bytes(*chunk);
        }
        let [mut a, mut b, mut c, mut d] = *state;
        for round in 0..64 {
            let (mixed, index) = match round {
                0..=15 => ((b & c) | (!b & d), round),
                16..=31 => ((d & b) | (!d & c), (5 * round + 1) % 16),
                32..=47 => (b ^ c ^ d, (3 * round + 5) % 16),
                _ => (c ^ (b | !d), (7 * round) % 16),
            };
            let next = a
                .wrapping_add(mixed)
                .wrapping_add(TABLE[round])
                .wrapping_add(words[index])
                .rotate_left(SHIFT[round])
                .wrapping_add(b);
            a = d;
            d = c;
            c = b;
            b = next;
        }
        state[0] = state[0].wrapping_add(a);
        state[1] = state[1].wrapping_add(b);
        state[2] = state[2].wrapping_add(c);
        state[3] = state[3].wrapping_add(d);
    };

    let (blocks, rest) = bytes.as_chunks::<64>();
    for one in blocks {
        step(&mut state, one);
    }
    let mut end = [0u8; 128];
    end[..rest.len()].copy_from_slice(rest);
    end[rest.len()] = 0x80;
    let size = if rest.len() < 56 { 64 } else { 128 };
    let bits = (bytes.len() as u64).wrapping_mul(8);
    end[size - 8..size].copy_from_slice(&bits.to_le_bytes());
    for one in end[..size].as_chunks::<64>().0 {
        step(&mut state, one);
    }
    let mut out = [0u8; 16];
    for (chunk, word) in out.as_chunks_mut::<4>().0.iter_mut().zip(state) {
        *chunk = word.to_le_bytes();
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The seven test vectors published in RFC 1321 section A.5.
    #[test]
    fn md5_gives_the_rfc_1321_answers() {
        let known: [(&[u8], &str); 7] = [
            (b"", "d41d8cd98f00b204e9800998ecf8427e"),
            (b"a", "0cc175b9c0f1b6a831c399e269772661"),
            (b"abc", "900150983cd24fb0d6963f7d28e17f72"),
            (b"message digest", "f96b697d7cb7938d525a2f31aaf161d0"),
            (
                b"abcdefghijklmnopqrstuvwxyz",
                "c3fcd3d76192e4007dfb496cca67e13b",
            ),
            (
                b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789",
                "d174ab98d277d9f5a5611c2c9f419d9f",
            ),
            (
                b"12345678901234567890123456789012345678901234567890123456789012345678901234567890",
                "57edf4a22be3c955ac49da2e2107b67a",
            ),
        ];
        for (bytes, expected) in known {
            assert_eq!(md5_hex(bytes), expected);
        }
    }

    #[test]
    fn matching_hash_accepts_only_sha256_or_md5_and_normalizes_casing() {
        let body = b"signed list bytes";
        let sha = sha256(body).to_string();
        let md5 = md5_hex(body);

        // Quoted lowercase SHA-256 and MD5 (drip-server, S3, R2).
        assert_eq!(
            matching_hash(&format!("\"{sha}\""), body),
            Some(sha.clone())
        );
        assert_eq!(
            matching_hash(&format!("\"{md5}\""), body),
            Some(md5.clone())
        );
        // Weak prefix or uppercase hex never echoes server casing or `W/` back.
        assert_eq!(
            matching_hash(&format!("W/\"{}\"", sha.to_ascii_uppercase()), body),
            Some(sha.clone())
        );
        assert_eq!(
            matching_hash(&format!("\"{}\"", md5.to_ascii_uppercase()), body),
            Some(md5.clone())
        );
        // Pre-stripped lowercase hex from Kotlin.
        assert_eq!(matching_hash(&sha, body), Some(sha.clone()));
        assert_eq!(matching_hash(&md5, body), Some(md5.clone()));

        // Hostile non-hashes, cookies, multipart tags, wrong digests, and control chars are dropped.
        for bad in [
            "",
            "\"\"",
            "\"phone-cookie-42\"",
            "\"65a1b2c3-1f4\"",
            &format!("\"{md5}-2\""),
            &format!("\"{}\"", "0".repeat(64)),
            &format!("\"{}\"", "0".repeat(32)),
            &sha.to_ascii_uppercase(),
            &format!("W/{sha}"),
            &format!("\"{sha}\nX-Evil: 1\""),
            &format!("\"{}\"", "a".repeat(200)),
        ] {
            assert_eq!(matching_hash(bad, body), None, "{bad}");
        }
    }

    #[test]
    fn etags_roundtrip_and_rejects_corruption_and_stale_context() {
        let ctx = sha256(b"ctx-1");
        let other = sha256(b"ctx-2");
        let sha = sha256(b"list-1").to_string();
        let md5 = md5_hex(b"list-2");

        let mut cache = Etags::empty(ctx);
        cache.set("in.example/main/0123456789abcdef/0.list", sha.clone());
        cache.set("in.example/beta/0123456789abcdef/0.list", md5.clone());
        // `.next` and non-hex ETags are ignored even if passed directly.
        cache.set("in.example/main/0123456789abcdef/0.next", sha.clone());
        cache.set("in.example/main/0123456789abcdef/1.list", "cookie".into());
        assert_eq!(cache.entries.len(), 2);

        let encoded = cache.encode();
        let decoded = Etags::decode(&encoded, ctx).unwrap();
        assert_eq!(decoded.entries, cache.entries);
        // Context mismatch drops the cache cleanly.
        assert_eq!(Etags::decode(&encoded, other), None);
        // Every truncation and single-byte flip is refused.
        for cut in 0..encoded.len() {
            assert_eq!(Etags::decode(&encoded[..cut], ctx), None, "cut {cut}");
        }
        for at in 0..encoded.len() {
            let mut damaged = encoded.clone();
            damaged[at] ^= 0xff;
            assert_eq!(Etags::decode(&damaged, ctx), None, "flip {at}");
        }
        // Bounded to MAX_ENTRIES.
        for n in 0..20 {
            cache.set(
                &format!("in.example/c{n}/0123456789abcdef/0.list"),
                sha.clone(),
            );
        }
        assert_eq!(cache.entries.len(), MAX_ENTRIES);
    }
}
