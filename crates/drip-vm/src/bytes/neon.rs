use std::arch::aarch64::*;

#[inline]
fn load(bytes: &[u8; 16]) -> uint8x16_t {
    // SAFETY: NEON is enabled and the array has 16 readable bytes at any alignment.
    unsafe { vld1q_u8(bytes.as_ptr()) }
}

#[inline]
fn mask(flags: uint8x16_t) -> u32 {
    // SAFETY: this module is compiled only with NEON enabled.
    unsafe {
        // Most blocks have no matches. Skip packing their bits.
        if vmaxvq_u8(flags) == 0 {
            return 0;
        }
        let bits = vandq_u8(
            flags,
            load(&[1, 2, 4, 8, 16, 32, 64, 128, 1, 2, 4, 8, 16, 32, 64, 128]),
        );
        u32::from(vaddv_u8(vget_low_u8(bits))) | (u32::from(vaddv_u8(vget_high_u8(bits))) << 8)
    }
}

#[inline]
pub(super) fn candidates(a: &[u8; 16], b: &[u8; 16], first: u8, last: u8) -> u32 {
    // SAFETY: this module is compiled only with NEON enabled.
    unsafe {
        let left = vceqq_u8(load(a), vdupq_n_u8(first));
        let right = vceqq_u8(load(b), vdupq_n_u8(last));
        mask(vandq_u8(left, right))
    }
}

#[inline]
pub(super) fn matches(bytes: &[u8; 16], set: &[u8; 4]) -> u32 {
    // SAFETY: this module is compiled only with NEON enabled.
    unsafe {
        let block = load(bytes);
        let [a, b, c, d] = set.map(|x| vceqq_u8(block, vdupq_n_u8(x)));
        mask(vorrq_u8(vorrq_u8(a, b), vorrq_u8(c, d)))
    }
}

#[inline]
pub(super) fn starts(bytes: &[u8; 16]) -> usize {
    // SAFETY: this module is compiled only with NEON enabled.
    unsafe {
        let continuation = vcltq_s8(vreinterpretq_s8_u8(load(bytes)), vdupq_n_s8(-64));
        16 - usize::from(vaddvq_u8(vshrq_n_u8::<7>(continuation)))
    }
}
