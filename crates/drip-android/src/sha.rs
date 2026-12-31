//! SHA-256 with the instructions that a processor has for it. Each start goes through the whole module, and with these it takes about a fifth
//! of the time. A processor without them works with the plain Rust of drip-engine.

#[cfg(any(target_arch = "aarch64", target_arch = "x86_64"))]
use drip_engine::release::ROUNDS;
use drip_engine::release::hash_with;

type Blocks = fn(&mut [u32; 8], &[[u8; 64]]);

/// From here on, the engine uses them.
pub fn begin() {
    if let Some(blocks) = own() {
        hash_with(blocks);
    }
}

/// Nothing when this processor doesn't have them.
fn own() -> Option<Blocks> {
    #[cfg(target_arch = "aarch64")]
    if std::arch::is_aarch64_feature_detected!("sha2") {
        // SAFETY: the processor has what the function needs.
        return Some(|state, blocks| unsafe { arm(state, blocks) });
    }
    #[cfg(target_arch = "x86_64")]
    if std::arch::is_x86_feature_detected!("sha")
        && std::arch::is_x86_feature_detected!("ssse3")
        && std::arch::is_x86_feature_detected!("sse4.1")
    {
        // SAFETY: the processor has what the function needs.
        return Some(|state, blocks| unsafe { intel(state, blocks) });
    }
    None
}

#[cfg(target_arch = "aarch64")]
#[target_feature(enable = "neon,sha2")]
fn arm(state: &mut [u32; 8], blocks: &[[u8; 64]]) {
    use std::arch::aarch64::*;
    // SAFETY: it reads the 16 bytes that the reference is to.
    let load = |four: &[u32; 4]| unsafe { vld1q_u32(four.as_ptr()) };
    // SAFETY: it reads the 16 bytes that the reference is to.
    let bytes = |four: &[u8; 16]| unsafe { vld1q_u8(four.as_ptr()) };
    // SAFETY: it writes the 16 bytes that the reference is to.
    let store = |four: &mut [u32; 4], value| unsafe { vst1q_u32(four.as_mut_ptr(), value) };

    let rounds = ROUNDS.as_chunks::<4>().0;
    let [first, second] = state.as_chunks_mut::<4>().0 else {
        return;
    };
    let (mut abcd, mut efgh) = (load(first), load(second));
    for block in blocks {
        let before = (abcd, efgh);
        let [a, b, c, d] = block.as_chunks::<16>().0 else {
            return;
        };
        let word = |four| vreinterpretq_u32_u8(vrev32q_u8(bytes(four)));
        let (mut a, mut b, mut c, mut d) = (word(a), word(b), word(c), word(d));
        for round in rounds {
            let sum = vaddq_u32(a, load(round));
            (abcd, efgh) = (
                vsha256hq_u32(abcd, efgh, sum),
                vsha256h2q_u32(efgh, abcd, sum),
            );
            // The last one is for four rounds later.
            let next = vsha256su1q_u32(vsha256su0q_u32(a, b), c, d);
            (a, b, c, d) = (b, c, d, next);
        }
        abcd = vaddq_u32(abcd, before.0);
        efgh = vaddq_u32(efgh, before.1);
    }
    store(first, abcd);
    store(second, efgh);
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "sha,sse2,ssse3,sse4.1")]
fn intel(state: &mut [u32; 8], blocks: &[[u8; 64]]) {
    use std::arch::x86_64::*;
    // SAFETY: it reads the 16 bytes that the reference is to.
    let load = |four: &[u32; 4]| unsafe { _mm_loadu_si128(four.as_ptr().cast()) };
    // SAFETY: it reads the 16 bytes that the reference is to.
    let bytes = |four: &[u8; 16]| unsafe { _mm_loadu_si128(four.as_ptr().cast()) };
    // SAFETY: it writes the 16 bytes that the reference is to.
    let store =
        |four: &mut [u32; 4], value| unsafe { _mm_storeu_si128(four.as_mut_ptr().cast(), value) };

    let turned = _mm_set_epi64x(0x0c0d_0e0f_0809_0a0b, 0x0405_0607_0001_0203);
    let rounds = ROUNDS.as_chunks::<4>().0;
    let [first, second] = state.as_chunks_mut::<4>().0 else {
        return;
    };
    // The instructions want `abef` and `cdgh`.
    let (low, high) = (
        _mm_shuffle_epi32::<0xb1>(load(first)),
        _mm_shuffle_epi32::<0x1b>(load(second)),
    );
    let mut abef = _mm_alignr_epi8::<8>(low, high);
    let mut cdgh = _mm_blend_epi16::<0xf0>(high, low);
    for block in blocks {
        let before = (abef, cdgh);
        let [a, b, c, d] = block.as_chunks::<16>().0 else {
            return;
        };
        let word = |four| _mm_shuffle_epi8(bytes(four), turned);
        let (mut a, mut b, mut c, mut d) = (word(a), word(b), word(c), word(d));
        for round in rounds {
            let sum = _mm_add_epi32(a, load(round));
            cdgh = _mm_sha256rnds2_epu32(cdgh, abef, sum);
            abef = _mm_sha256rnds2_epu32(abef, cdgh, _mm_shuffle_epi32::<0x0e>(sum));
            // The last one is for four rounds later.
            let next = _mm_add_epi32(_mm_sha256msg1_epu32(a, b), _mm_alignr_epi8::<4>(d, c));
            (a, b, c, d) = (b, c, d, _mm_sha256msg2_epu32(next, d));
        }
        abef = _mm_add_epi32(abef, before.0);
        cdgh = _mm_add_epi32(cdgh, before.1);
    }
    let (low, high) = (
        _mm_shuffle_epi32::<0x1b>(abef),
        _mm_shuffle_epi32::<0xb1>(cdgh),
    );
    store(first, _mm_blend_epi16::<0xf0>(low, high));
    store(second, _mm_alignr_epi8::<8>(high, low));
}

#[cfg(test)]
mod tests {
    use super::own;
    use drip_engine::release::plain;

    /// The plain version has the published examples in its own tests.
    #[test]
    fn it_does_the_same_as_the_plain_version() {
        let Some(own) = own() else {
            eprintln!("this processor has no instructions for SHA-256, so nothing is compared");
            return;
        };
        let mut chance = 0x9e37_79b9_7f4a_7c15_u64;
        let mut next = || {
            chance ^= chance << 13;
            chance ^= chance >> 7;
            chance ^= chance << 17;
            chance
        };
        for count in (0..40).chain([500]) {
            for _ in 0..50 {
                let mut state = [0; 8].map(|_: u32| next() as u32);
                let mut blocks = vec![[0_u8; 64]; count];
                blocks
                    .iter_mut()
                    .flatten()
                    .for_each(|it| *it = next() as u8);
                let mut wanted = state;
                plain(&mut wanted, &blocks);
                own(&mut state, &blocks);
                assert_eq!(state, wanted, "{count} blocks");
            }
        }
    }
}
