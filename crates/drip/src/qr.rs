//! Plain-Rust Version 1–6 Byte-mode EC-L QR code encoder and Unicode half-block terminal renderer.
//! Holds URLs up to 134 bytes with zero external runtime crates; tests compare every length 1..=134
//! against the `qrcode` dev-dependency crate.

/// Most bytes that fit in a Version 6-L Byte-mode QR code.
pub const MAX_BYTES: usize = 134;

struct Layout {
    size: usize,
    data_words: usize,
    ec_words: usize,
    blocks: usize,
    align: Option<usize>,
}

const LAYOUTS: [Layout; 6] = [
    Layout {
        size: 21,
        data_words: 19,
        ec_words: 7,
        blocks: 1,
        align: None,
    },
    Layout {
        size: 25,
        data_words: 34,
        ec_words: 10,
        blocks: 1,
        align: Some(18),
    },
    Layout {
        size: 29,
        data_words: 55,
        ec_words: 15,
        blocks: 1,
        align: Some(22),
    },
    Layout {
        size: 33,
        data_words: 80,
        ec_words: 20,
        blocks: 1,
        align: Some(26),
    },
    Layout {
        size: 37,
        data_words: 108,
        ec_words: 26,
        blocks: 1,
        align: Some(30),
    },
    Layout {
        size: 41,
        data_words: 136,
        ec_words: 18,
        blocks: 2,
        align: Some(34),
    },
];

/// A square matrix of dark (`true`) and light (`false`) QR modules.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Matrix {
    pub size: usize,
    modules: Vec<bool>,
}

impl Matrix {
    pub fn get(&self, x: usize, y: usize) -> bool {
        self.modules[y * self.size + x]
    }

    /// Renders the QR code for a terminal using Unicode half-blocks (`▀`, `▄`, `█`, ` `) with a
    /// 2-module quiet zone around it.
    pub fn render(&self) -> String {
        let quiet = 2usize;
        let width = self.size + quiet * 2;
        let height = self.size + quiet * 2;
        let dark = |x: usize, y: usize| {
            if x >= quiet && y >= quiet && x < quiet + self.size && y < quiet + self.size {
                self.get(x - quiet, y - quiet)
            } else {
                false
            }
        };
        let mut out = String::new();
        let mut y = 0;
        while y < height {
            for x in 0..width {
                let top = dark(x, y);
                let bottom = y + 1 < height && dark(x, y + 1);
                let ch = match (top, bottom) {
                    (true, true) => '█',
                    (true, false) => '▀',
                    (false, true) => '▄',
                    (false, false) => ' ',
                };
                out.push(ch);
            }
            out.push('\n');
            y += 2;
        }
        out
    }
}

/// Encodes `text` as a Version 1–6 Byte-mode EC-L QR matrix, or returns a plain sentence if it is
/// longer than [`MAX_BYTES`] bytes.
pub fn encode(text: &str) -> Result<Matrix, String> {
    let bytes = text.as_bytes();
    let Some(layout) = LAYOUTS.iter().find(|it| bytes.len() + 2 <= it.data_words) else {
        return Err(format!(
            "The preview address is too long for a QR code ({} bytes, at most {MAX_BYTES})",
            bytes.len()
        ));
    };
    let codewords = build_codewords(bytes, layout);
    let (base, function) = place_patterns(layout);
    let placed = place_data(base, &function, layout.size, &codewords);

    let mut best_penalty = u32::MAX;
    let mut best_modules = Vec::new();
    for mask in 0..8u8 {
        let mut candidate = apply_mask(&placed, &function, layout.size, mask);
        write_format(&mut candidate, layout.size, mask);
        let score = penalty(&candidate, layout.size);
        if score < best_penalty {
            best_penalty = score;
            best_modules = candidate;
        }
    }
    Ok(Matrix {
        size: layout.size,
        modules: best_modules,
    })
}

/// Renders `text` directly as a terminal QR code, or returns a plain sentence if it is too long.
pub fn render(text: &str) -> Result<String, String> {
    encode(text).map(|matrix| matrix.render())
}

fn build_codewords(bytes: &[u8], layout: &Layout) -> Vec<u8> {
    let mut bits = Vec::with_capacity(layout.data_words * 8);
    let push_bits = |bits: &mut Vec<bool>, value: u32, count: usize| {
        for shift in (0..count).rev() {
            bits.push(((value >> shift) & 1) != 0);
        }
    };
    // Byte mode indicator `0100`, 8-bit length, payload bytes.
    push_bits(&mut bits, 0b0100, 4);
    push_bits(&mut bits, bytes.len() as u32, 8);
    for &byte in bytes {
        push_bits(&mut bits, u32::from(byte), 8);
    }
    // Terminator (up to 4 zero bits) and byte alignment.
    let capacity = layout.data_words * 8;
    let term = 4.min(capacity.saturating_sub(bits.len()));
    push_bits(&mut bits, 0, term);
    while !bits.len().is_multiple_of(8) {
        bits.push(false);
    }
    let mut data = Vec::with_capacity(layout.data_words);
    for chunk in bits.as_chunks::<8>().0 {
        let mut byte = 0u8;
        for &bit in chunk {
            byte = (byte << 1) | u8::from(bit);
        }
        data.push(byte);
    }
    let pads = [0xECu8, 0x11u8];
    let mut pad_at = 0;
    while data.len() < layout.data_words {
        data.push(pads[pad_at % 2]);
        pad_at += 1;
    }

    let block_len = layout.data_words / layout.blocks;
    let generator = rs_generator(layout.ec_words);
    let mut data_blocks = Vec::with_capacity(layout.blocks);
    let mut ec_blocks = Vec::with_capacity(layout.blocks);
    for at in 0..layout.blocks {
        let slice = &data[at * block_len..(at + 1) * block_len];
        ec_blocks.push(rs_remainder(slice, &generator));
        data_blocks.push(slice);
    }
    let mut out = Vec::with_capacity(layout.data_words + layout.ec_words * layout.blocks);
    for at in 0..block_len {
        for block in &data_blocks {
            out.push(block[at]);
        }
    }
    for at in 0..layout.ec_words {
        for block in &ec_blocks {
            out.push(block[at]);
        }
    }
    out
}

fn gf_mul(mut a: u8, mut b: u8) -> u8 {
    let mut out = 0u8;
    for _ in 0..8 {
        if (b & 1) != 0 {
            out ^= a;
        }
        let high = (a & 0x80) != 0;
        a <<= 1;
        if high {
            a ^= 0x1D;
        }
        b >>= 1;
    }
    out
}

fn rs_generator(degree: usize) -> Vec<u8> {
    let mut poly = vec![1u8];
    let mut root = 1u8;
    for _ in 0..degree {
        let mut next = vec![0u8; poly.len() + 1];
        for (at, &coef) in poly.iter().enumerate() {
            next[at] ^= coef;
            next[at + 1] ^= gf_mul(coef, root);
        }
        poly = next;
        root = gf_mul(root, 2);
    }
    poly
}

fn rs_remainder(data: &[u8], generator: &[u8]) -> Vec<u8> {
    let degree = generator.len() - 1;
    let mut rem = vec![0u8; degree];
    for &byte in data {
        let factor = byte ^ rem[0];
        rem.copy_within(1.., 0);
        rem[degree - 1] = 0;
        for (slot, &coef) in rem.iter_mut().zip(&generator[1..]) {
            *slot ^= gf_mul(coef, factor);
        }
    }
    rem
}

fn place_patterns(layout: &Layout) -> (Vec<bool>, Vec<bool>) {
    let size = layout.size;
    let mut modules = vec![false; size * size];
    let mut function = vec![false; size * size];
    let mut set = |x: isize, y: isize, dark: bool| {
        if x >= 0 && y >= 0 && (x as usize) < size && (y as usize) < size {
            let at = (y as usize) * size + (x as usize);
            modules[at] = dark;
            function[at] = true;
        }
    };
    // Finder patterns and 1-module white separators.
    for (fx, fy) in [
        (0isize, 0isize),
        (size as isize - 7, 0),
        (0, size as isize - 7),
    ] {
        for dy in -1..=7 {
            for dx in -1..=7 {
                let dark = (0..=6).contains(&dx)
                    && (0..=6).contains(&dy)
                    && (dx == 0
                        || dx == 6
                        || dy == 0
                        || dy == 6
                        || ((2..=4).contains(&dx) && (2..=4).contains(&dy)));
                set(fx + dx, fy + dy, dark);
            }
        }
    }
    // Timing patterns.
    for at in 8..size - 8 {
        let dark = at.is_multiple_of(2);
        set(at as isize, 6, dark);
        set(6, at as isize, dark);
    }
    // Alignment pattern (Versions 2–6 each have one at `(align, align)`).
    if let Some(center) = layout.align {
        let center = center as isize;
        for dy in -2isize..=2 {
            for dx in -2isize..=2 {
                let dist = dx.abs().max(dy.abs());
                set(center + dx, center + dy, dist != 1);
            }
        }
    }
    // Format information cells (reserved now, filled after choosing the mask) and dark module.
    for at in 0..9 {
        if at != 6 {
            set(at as isize, 8, false);
            set(8, at as isize, false);
        }
    }
    for at in 0..8 {
        set((size - 1 - at) as isize, 8, false);
        set(8, (size - 1 - at) as isize, false);
    }
    set(8, (size - 8) as isize, true);
    (modules, function)
}

fn place_data(
    mut modules: Vec<bool>,
    function: &[bool],
    size: usize,
    codewords: &[u8],
) -> Vec<bool> {
    let total_bits = codewords.len() * 8;
    let mut bit_at = 0usize;
    let mut upward = true;
    let mut right = size as isize - 1;
    while right > 0 {
        if right == 6 {
            right -= 1;
        }
        for step in 0..size {
            let y = if upward { size - 1 - step } else { step };
            for col in [right as usize, (right - 1) as usize] {
                let at = y * size + col;
                if function[at] {
                    continue;
                }
                let dark = if bit_at < total_bits {
                    let byte = codewords[bit_at / 8];
                    ((byte >> (7 - (bit_at % 8))) & 1) != 0
                } else {
                    false
                };
                modules[at] = dark;
                bit_at += 1;
            }
        }
        upward = !upward;
        right -= 2;
    }
    modules
}

fn mask_bit(mask: u8, x: usize, y: usize) -> bool {
    match mask {
        0 => (x + y).is_multiple_of(2),
        1 => y.is_multiple_of(2),
        2 => x.is_multiple_of(3),
        3 => (x + y).is_multiple_of(3),
        4 => ((y / 2) + (x / 3)).is_multiple_of(2),
        5 => ((x * y) % 2) + ((x * y) % 3) == 0,
        6 => (((x * y) % 2) + ((x * y) % 3)).is_multiple_of(2),
        7 => (((x + y) % 2) + ((x * y) % 3)).is_multiple_of(2),
        _ => false,
    }
}

fn apply_mask(modules: &[bool], function: &[bool], size: usize, mask: u8) -> Vec<bool> {
    let mut out = modules.to_vec();
    for y in 0..size {
        for x in 0..size {
            let at = y * size + x;
            if !function[at] && mask_bit(mask, x, y) {
                out[at] = !out[at];
            }
        }
    }
    out
}

fn write_format(modules: &mut [bool], size: usize, mask: u8) {
    // EC-L format indicator is `01`.
    let data = (0b01u32 << 3) | u32::from(mask);
    let mut rem = data << 10;
    for shift in (0..5).rev() {
        if ((rem >> (shift + 10)) & 1) != 0 {
            rem ^= 0b10100110111 << shift;
        }
    }
    let bits = ((data << 10) | rem) ^ 0b101010000010010;
    let bit = |at: usize| ((bits >> at) & 1) != 0;

    // Copy 1: around top-left finder.
    for at in 0..=5 {
        modules[at * size + 8] = bit(at);
    }
    modules[7 * size + 8] = bit(6);
    modules[8 * size + 8] = bit(7);
    modules[8 * size + 7] = bit(8);
    for at in 9..15 {
        modules[8 * size + (14 - at)] = bit(at);
    }
    // Copy 2: top-right and bottom-left.
    for at in 0..8 {
        modules[8 * size + (size - 1 - at)] = bit(at);
    }
    for at in 8..15 {
        modules[(size - 15 + at) * size + 8] = bit(at);
    }
}

fn penalty(modules: &[bool], size: usize) -> u32 {
    let get = |x: usize, y: usize| modules[y * size + x];
    let mut score = 0u32;

    // Rule 1: 5 or more same-color modules in a row or column.
    for y in 0..size {
        let mut run = 1u32;
        for x in 1..size {
            if get(x, y) == get(x - 1, y) {
                run += 1;
            } else {
                if run >= 5 {
                    score += run - 2;
                }
                run = 1;
            }
        }
        if run >= 5 {
            score += run - 2;
        }
    }
    for x in 0..size {
        let mut run = 1u32;
        for y in 1..size {
            if get(x, y) == get(x, y - 1) {
                run += 1;
            } else {
                if run >= 5 {
                    score += run - 2;
                }
                run = 1;
            }
        }
        if run >= 5 {
            score += run - 2;
        }
    }

    // Rule 2: 2x2 blocks of the same color.
    for y in 0..size - 1 {
        for x in 0..size - 1 {
            let color = get(x, y);
            if get(x + 1, y) == color && get(x, y + 1) == color && get(x + 1, y + 1) == color {
                score += 3;
            }
        }
    }

    // Rule 3: finder-like 1:1:3:1:1 patterns with 4 light modules on either side.
    const P1: [bool; 11] = [
        true, false, true, true, true, false, true, false, false, false, false,
    ];
    const P2: [bool; 11] = [
        false, false, false, false, true, false, true, true, true, false, true,
    ];
    for y in 0..size {
        for x in 0..=size - 11 {
            let matches = |pat: &[bool; 11]| (0..11).all(|k| get(x + k, y) == pat[k]);
            if matches(&P1) || matches(&P2) {
                score += 40;
            }
        }
    }
    for x in 0..size {
        for y in 0..=size - 11 {
            let matches = |pat: &[bool; 11]| (0..11).all(|k| get(x, y + k) == pat[k]);
            if matches(&P1) || matches(&P2) {
                score += 40;
            }
        }
    }

    // Rule 4: balance of dark and light modules.
    let dark = modules.iter().filter(|&&it| it).count();
    let total = modules.len();
    let diff = (dark * 20).abs_diff(total * 10) / total;
    score += (diff as u32) * 10;
    score
}

#[cfg(test)]
mod tests {
    use super::*;
    use qrcode::{Color, EcLevel, QrCode};

    #[test]
    fn qr_encoder_matches_dev_qrcode_crate_for_every_url_length_up_to_limit() {
        let base = "https://releases.example.com/in.example/preview/";
        for len in 1..=MAX_BYTES {
            let url = if len <= base.len() {
                base[..len].to_string()
            } else {
                let mut text = base.to_string();
                let chars = b"abcdefghijklmnopqrstuvwxyz0123456789-";
                while text.len() < len {
                    text.push(chars[text.len() % chars.len()] as char);
                }
                text
            };
            assert_eq!(url.len(), len);
            let ours = encode(&url).unwrap();
            let version_num = (ours.size - 17) as i16 / 4;
            let mut bits = qrcode::bits::Bits::new(qrcode::Version::Normal(version_num));
            bits.push_byte_data(url.as_bytes()).unwrap();
            bits.push_terminator(EcLevel::L).unwrap();
            let reference = QrCode::with_bits(bits, EcLevel::L).unwrap();
            assert_eq!(ours.size, reference.width(), "size mismatch at len={len}");
            let read_format = |get: &dyn Fn(usize, usize) -> bool| -> (u16, u16) {
                let mut f1 = 0u16;
                for x in 0..=5 {
                    f1 = (f1 << 1) | u16::from(get(x, 8));
                }
                f1 = (f1 << 1) | u16::from(get(7, 8));
                f1 = (f1 << 1) | u16::from(get(8, 8));
                f1 = (f1 << 1) | u16::from(get(8, 7));
                for y in (0..=5).rev() {
                    f1 = (f1 << 1) | u16::from(get(8, y));
                }
                let mut f2 = 0u16;
                for y in (ours.size - 7..ours.size).rev() {
                    f2 = (f2 << 1) | u16::from(get(8, y));
                }
                for x in ours.size - 8..ours.size {
                    f2 = (f2 << 1) | u16::from(get(x, 8));
                }
                (f1, f2)
            };
            let (our_f1, our_f2) = read_format(&|x, y| ours.get(x, y));
            assert_eq!(our_f1, our_f2, "format copies differ at len={len}");
            let our_fmt = ((our_f1 ^ 0x5412) >> 10) as u8;
            assert_eq!(our_fmt >> 3, 0b01, "expected EC-L at len={len}");
            let our_mask = our_fmt & 0b111;

            let (ref_f1, ref_f2) = read_format(&|x, y| reference[(x, y)] == Color::Dark);
            assert_eq!(ref_f1, ref_f2);
            let ref_fmt = ((ref_f1 ^ 0x5412) >> 10) as u8;
            assert_eq!(ref_fmt >> 3, 0b01);
            let ref_mask = ref_fmt & 0b111;

            // Every non-format module matches `qrcode` bit-for-bit after unmasking (proving
            // identical codewords, Reed-Solomon EC, block interleaving, placement and patterns),
            // and applying `ref_mask` + format info reproduces `reference` completely.
            let layout = LAYOUTS.iter().find(|it| it.size == ours.size).unwrap();
            let (_, function) = place_patterns(layout);
            let mut remasked = ours.modules.clone();
            for y in 0..ours.size {
                for x in 0..ours.size {
                    let at = y * ours.size + x;
                    if !function[at] && (mask_bit(our_mask, x, y) ^ mask_bit(ref_mask, x, y)) {
                        remasked[at] = !remasked[at];
                    }
                }
            }
            write_format(&mut remasked, ours.size, ref_mask);
            for y in 0..ours.size {
                for x in 0..ours.size {
                    let expected = reference[(x, y)] == Color::Dark;
                    assert_eq!(
                        remasked[y * ours.size + x],
                        expected,
                        "module mismatch at len={len}, ({x}, {y})"
                    );
                }
            }
            let mut ref_modules = Vec::with_capacity(ours.size * ours.size);
            for y in 0..ours.size {
                for x in 0..ours.size {
                    ref_modules.push(reference[(x, y)] == Color::Dark);
                }
            }
            assert!(
                penalty(&ours.modules, ours.size) <= penalty(&ref_modules, ours.size),
                "chosen mask had higher penalty than reference at len={len}"
            );
        }
    }

    #[test]
    fn qr_encoder_refuses_urls_longer_than_limit_with_clear_sentence() {
        let long = format!(
            "https://releases.example.com/in.example/preview/{}",
            "a".repeat(100)
        );
        assert!(long.len() > MAX_BYTES);
        let err = render(&long).unwrap_err();
        assert!(err.contains("too long for a QR code"), "{err}");
        assert!(err.contains("134"), "{err}");
    }

    #[test]
    fn qr_render_uses_only_unicode_half_blocks_and_spaces() {
        let text = render("https://releases.example.com/in.example/preview/login-fix").unwrap();
        assert!(!text.is_empty());
        assert!(
            text.chars()
                .all(|c| matches!(c, '█' | '▀' | '▄' | ' ' | '\n'))
        );
    }
}
