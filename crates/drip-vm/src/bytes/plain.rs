pub(crate) use crate::find::find;

pub(crate) fn count_chars(text: &[u8]) -> usize {
    text.iter().filter(|&&byte| byte & 0xC0 != 0x80).count()
}

pub(crate) fn byte_of(text: &str, place: u64) -> Option<usize> {
    if place > text.len() as u64 {
        return None;
    }
    text.char_indices()
        .map(|(at, _)| at)
        .chain([text.len()])
        .nth(usize::try_from(place).ok()?)
}
