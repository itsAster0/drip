//! Searches return byte offsets. Character places count Unicode scalar values.
mod plain;

#[cfg(all(target_arch = "aarch64", target_feature = "neon"))]
#[allow(unsafe_code)]
mod neon;
#[cfg(target_arch = "x86_64")]
#[allow(unsafe_code)]
mod x86;

#[cfg(not(any(
    target_arch = "x86_64",
    all(target_arch = "aarch64", target_feature = "neon")
)))]
use plain as selected;
#[cfg(any(
    target_arch = "x86_64",
    all(target_arch = "aarch64", target_feature = "neon")
))]
use vector as selected;

#[allow(unused_imports)]
pub(crate) use plain::ascii;
#[allow(unused_imports)]
pub(crate) use selected::any;
pub(crate) use selected::{byte_of, count_chars, find};

#[cfg(any(
    target_arch = "x86_64",
    all(target_arch = "aarch64", target_feature = "neon")
))]
mod vector {
    #[cfg(target_arch = "aarch64")]
    use super::neon as simd;
    use super::plain;
    #[cfg(target_arch = "x86_64")]
    use super::x86 as simd;

    pub(crate) fn find(text: &str, part: &str) -> Option<usize> {
        if !(1..=32).contains(&part.len()) || text.len() < 64 {
            return plain::find(text, part);
        }
        let bytes = text.as_bytes();
        let needle = part.as_bytes();
        let far = needle.len() - 1;
        let mut from = 0;
        while let Some(last) = bytes[from + far..].first_chunk() {
            let first = bytes[from..].first_chunk().unwrap();
            let mut hits = simd::candidates(first, last, needle[0], needle[far]);
            while hits != 0 {
                let at = from + hits.trailing_zeros() as usize;
                if bytes[at..].starts_with(needle) {
                    return Some(at);
                }
                hits &= hits - 1;
            }
            from += 16;
        }
        (from..bytes.len() - far)
            .find(|&at| bytes[at] == needle[0] && bytes[at..].starts_with(needle))
    }

    #[allow(dead_code)]
    pub(crate) fn any(text: &[u8], set: &[u8]) -> Option<usize> {
        if text.len() < 16 || set.len() > 4 {
            return plain::any(text, set);
        }
        let mut keys = [*set.first()?; 4];
        keys[..set.len()].copy_from_slice(set);
        let (blocks, tail) = text.as_chunks::<16>();
        for (i, block) in blocks.iter().enumerate() {
            let mask = simd::matches(block, &keys);
            if mask != 0 {
                return Some(i * 16 + mask.trailing_zeros() as usize);
            }
        }
        plain::any(tail, set).map(|at| blocks.len() * 16 + at)
    }

    pub(crate) fn count_chars(text: &[u8]) -> usize {
        let (blocks, tail) = text.as_chunks::<16>();
        blocks.iter().map(simd::starts).sum::<usize>() + plain::count_chars(tail)
    }

    pub(crate) fn byte_of(text: &str, place: u64) -> Option<usize> {
        if place < 16 || place > text.len() as u64 {
            return plain::byte_of(text, place);
        }
        let mut left = usize::try_from(place).ok()?;
        let mut rest = text.as_bytes();
        while left >= 16
            && let Some((block, tail)) = rest.split_first_chunk()
        {
            left -= simd::starts(block);
            rest = tail;
        }
        // A block can end inside a character. Skip its continuation bytes.
        let starts = rest
            .iter()
            .enumerate()
            .filter_map(|(i, b)| (b & 0xc0 != 0x80).then_some(i));
        starts
            .chain([rest.len()])
            .nth(left)
            .map(|at| text.len() - rest.len() + at)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edges() {
        let mut data = [b'a'; 161];
        for start in 0..=31 {
            for len in 0..=130 {
                if cfg!(miri)
                    && !(matches!(start, 0 | 13) && matches!(len, 0 | 15 | 16 | 17 | 33 | 65))
                {
                    continue;
                }
                let bytes = &mut data[start..start + len];
                assert_eq!(any(bytes, b""), None);
                for at in 0..=len {
                    if cfg!(miri) && at % 16 > 1 && at + 1 < len {
                        continue;
                    }
                    if at < len {
                        bytes[at] = b'b';
                    }
                    for set in [b"b".as_slice(), b"xb", b"xyb", b"xyzb"] {
                        assert_eq!(any(bytes, set), plain::any(bytes, set));
                    }
                    let text = std::str::from_utf8(bytes).unwrap();
                    for part in [
                        "",
                        "b",
                        "aba",
                        "baaaa",
                        "aaaaab",
                        "aaaaaaaaaaaaaaabaaaaaaaaaaaaaaaa",
                        "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaab",
                    ] {
                        assert_eq!(find(text, part), plain::find(text, part));
                    }
                    if at < len {
                        bytes[at] = b'a';
                    }
                }
            }
        }
    }

    #[test]
    fn unicode() {
        let mut seed = 123456789u32;
        for start in 0..=31 {
            for len in 0..=130 {
                if cfg!(miri) && !(start == 7 && matches!(len, 0 | 16 | 31 | 64 | 130)) {
                    continue;
                }
                let mut data = [0; 161];
                let bytes = &mut data[start..start + len];
                let mut rest = &mut bytes[..];
                while !rest.is_empty() {
                    seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                    let mut c =
                        char::from_u32(seed % [128, 2048, 65536, 0x110000][(seed >> 30) as usize])
                            .unwrap_or('€');
                    if c.len_utf8() > rest.len() {
                        c = 'a';
                    }
                    let size = c.encode_utf8(rest).len();
                    rest = &mut rest[size..];
                }
                let text = std::str::from_utf8(bytes).unwrap();
                assert_eq!(ascii(bytes), bytes.iter().all(|&b| b < 128));
                assert_eq!(count_chars(bytes), plain::count_chars(bytes));
                for place in (0..=len as u64 + 1).chain([u64::MAX]) {
                    assert_eq!(byte_of(text, place), plain::byte_of(text, place));
                }
                for (at, c) in text.char_indices() {
                    let part = &text[at..at + c.len_utf8()];
                    assert_eq!(find(text, part), plain::find(text, part));
                    assert_eq!(
                        any(bytes, part.as_bytes()),
                        plain::any(bytes, part.as_bytes())
                    );
                }
            }
        }
    }
}
