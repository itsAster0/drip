pub(crate) use crate::find::find;

#[allow(dead_code)]
pub(crate) fn any(text: &[u8], set: &[u8]) -> Option<usize> {
    text.iter().position(|byte| set.contains(byte))
}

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

#[allow(dead_code)]
pub(crate) fn ascii(text: &[u8]) -> bool {
    text.is_ascii()
}
