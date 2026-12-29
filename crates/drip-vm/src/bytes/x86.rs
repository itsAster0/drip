use std::arch::x86_64::*;

// SSE2 is part of the x86-64 baseline.
#[inline]
fn load(bytes: &[u8; 16]) -> __m128i {
    // SAFETY: the array has exactly 16 readable bytes and loadu allows any alignment.
    unsafe { _mm_loadu_si128(bytes.as_ptr().cast()) }
}

#[inline]
pub(super) fn candidates(a: &[u8; 16], b: &[u8; 16], first: u8, last: u8) -> u32 {
    // SAFETY: x86-64 guarantees SSE2.
    unsafe {
        let left = _mm_cmpeq_epi8(load(a), _mm_set1_epi8(first as i8));
        let right = _mm_cmpeq_epi8(load(b), _mm_set1_epi8(last as i8));
        _mm_movemask_epi8(_mm_and_si128(left, right)) as u32
    }
}

#[inline]
pub(super) fn matches(bytes: &[u8; 16], set: &[u8; 4]) -> u32 {
    // SAFETY: x86-64 guarantees SSE2.
    unsafe {
        let block = load(bytes);
        let [a, b, c, d] = set.map(|x| _mm_cmpeq_epi8(block, _mm_set1_epi8(x as i8)));
        _mm_movemask_epi8(_mm_or_si128(_mm_or_si128(a, b), _mm_or_si128(c, d))) as u32
    }
}

#[inline]
pub(super) fn starts(bytes: &[u8; 16]) -> usize {
    // SAFETY: x86-64 guarantees SSE2. Only continuation bytes are below -64.
    unsafe {
        let continuation = _mm_cmpgt_epi8(_mm_set1_epi8(-64), load(bytes));
        16 - _mm_movemask_epi8(continuation).count_ones() as usize
    }
}
