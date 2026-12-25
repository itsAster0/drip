//! A short text in another one. `str::find` first works something out about the part, which takes longer than to look through a name.

/// With a longer part, a text of many equal characters would take too long.
const LONGEST: usize = 32;

const ONES: u64 = u64::MAX / 255;

/// The byte at which the first `part` starts.
pub fn find(text: &str, part: &str) -> Option<usize> {
    if part.len() > LONGEST {
        return text.find(part);
    }
    let (text, part) = (text.as_bytes(), part.as_bytes());
    let (Some(&first), Some(&last)) = (part.first(), part.last()) else {
        return Some(0);
    };
    let far = part.len() - 1;
    let places = text.len().checked_sub(far)?;
    // Eight places at a time: does the first byte fit, and the last one?
    let differ = |at: usize, byte: u8| {
        let bytes = text[at..].first_chunk().copied().unwrap_or_default();
        u64::from_le_bytes(bytes) ^ (ONES * u64::from(byte))
    };
    let whole = places / 8 * 8;
    for from in (0..whole).step_by(8) {
        let other = differ(from, first) | differ(from + far, last);
        // Has a bit for each byte that is 0, and at times for one above it.
        let mut maybe = other.wrapping_sub(ONES) & !other & (ONES << 7);
        while maybe != 0 {
            let at = from + maybe.trailing_zeros() as usize / 8;
            if text[at..].starts_with(part) {
                return Some(at);
            }
            maybe &= maybe - 1;
        }
    }
    (whole..places).find(|&at| text[at] == first && text[at..].starts_with(part))
}

#[cfg(test)]
mod tests {
    use super::find;

    #[test]
    fn finds_what_the_library_finds() {
        // Few kinds of characters, so that much almost fits.
        let texts = |longest: u32| {
            (0..=longest).flat_map(|len| {
                (0..3u32.pow(len)).map(move |which| {
                    let char = |at| ['a', 'b', 'é'][(which / 3u32.pow(at) % 3) as usize];
                    (0..len).map(char).collect::<String>()
                })
            })
        };
        // Miri takes much longer for each.
        let (parts, longest) = if cfg!(miri) { (2, 2) } else { (4, 5) };
        let parts: Vec<String> = texts(parts).collect();
        for text in texts(longest) {
            for before in [0, 3, 8, 13] {
                let text = "a".repeat(before) + &text + "ba";
                for part in &parts {
                    assert_eq!(find(&text, part), text.find(part), "{part} in {text}");
                }
            }
        }
        for len in 28..40 {
            let part = "a".repeat(len) + "b";
            for text in ["a".repeat(60), "a".repeat(60) + "b", "a".repeat(9)] {
                assert_eq!(find(&text, &part), text.find(&part));
            }
        }
    }

    #[test]
    fn a_byte_after_one_that_fits_is_no_find() {
        // 'b' differs from 'c' in the lowest bit alone, and stands after a 'c'.
        assert_eq!(find("xcbxxxxxxxxx", "cb"), Some(1));
        assert_eq!(find("xcbbxxxxxxxx", "bc"), None);
    }
}
