//! Reads image pixel dimensions `(width, height)` from PNG, JPEG, WebP, GIF and BMP headers
//! without any external crate. Never panics on malformed or truncated input.

use drip_engine::release::{MAX_AIR_ASSET_PIXELS, MAX_AIR_ASSET_SIDE};

/// Returns `(width, height)` in displayed pixels when `bytes` is a supported picture within Drip's limits.
pub fn of(bytes: &[u8]) -> Option<(u32, u32)> {
    let (width, height) = png(bytes)
        .or_else(|| webp(bytes))
        .or_else(|| jpeg(bytes))
        .or_else(|| gif(bytes))
        .or_else(|| bmp(bytes))?;
    if width == 0
        || height == 0
        || width > MAX_AIR_ASSET_SIDE
        || height > MAX_AIR_ASSET_SIDE
        || u64::from(width) * u64::from(height) > MAX_AIR_ASSET_PIXELS
    {
        return None;
    }
    Some((width, height))
}

fn be_u16(bytes: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_be_bytes(bytes.get(at..at + 2)?.try_into().ok()?))
}

fn le_u16(bytes: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(bytes.get(at..at + 2)?.try_into().ok()?))
}

fn be_u32(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
}

fn le_u32(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
}

fn png(bytes: &[u8]) -> Option<(u32, u32)> {
    if bytes.get(..8)? != b"\x89PNG\r\n\x1a\n" || bytes.get(12..16)? != b"IHDR" {
        return None;
    }
    Some((be_u32(bytes, 16)?, be_u32(bytes, 20)?))
}

fn gif(bytes: &[u8]) -> Option<(u32, u32)> {
    let head = bytes.get(..6)?;
    if head != b"GIF87a" && head != b"GIF89a" {
        return None;
    }
    Some((u32::from(le_u16(bytes, 6)?), u32::from(le_u16(bytes, 8)?)))
}

fn bmp(bytes: &[u8]) -> Option<(u32, u32)> {
    if bytes.get(..2)? != b"BM" {
        return None;
    }
    let header = le_u32(bytes, 14)?;
    if header == 12 {
        return Some((u32::from(le_u16(bytes, 18)?), u32::from(le_u16(bytes, 20)?)));
    }
    if header >= 40 {
        let width = i32::from_le_bytes(bytes.get(18..22)?.try_into().ok()?);
        let height = i32::from_le_bytes(bytes.get(22..26)?.try_into().ok()?);
        if width <= 0 || height == 0 {
            return None;
        }
        return Some((width as u32, height.unsigned_abs()));
    }
    None
}

fn webp(bytes: &[u8]) -> Option<(u32, u32)> {
    if bytes.get(..4)? != b"RIFF" || bytes.get(8..12)? != b"WEBP" {
        return None;
    }
    let kind = bytes.get(12..16)?;
    match kind {
        b"VP8 " => {
            // Lossy keyframe: 3-byte frame tag (bit 0 == 0 means keyframe), 3-byte start code 9d 01 2a.
            let frame_tag = *bytes.get(20)?;
            if frame_tag & 1 != 0 || bytes.get(23..26)? != [0x9d, 0x01, 0x2a] {
                return None;
            }
            let width = u32::from(le_u16(bytes, 26)? & 0x3fff);
            let height = u32::from(le_u16(bytes, 28)? & 0x3fff);
            Some((width, height))
        }
        b"VP8L" => {
            if *bytes.get(20)? != 0x2f {
                return None;
            }
            let bits = le_u32(bytes, 21)?;
            let width = (bits & 0x3fff) + 1;
            let height = ((bits >> 14) & 0x3fff) + 1;
            Some((width, height))
        }
        b"VP8X" => {
            let chunk_size = le_u32(bytes, 16)?;
            if chunk_size < 10 {
                return None;
            }
            let w0 = u32::from(*bytes.get(24)?);
            let w1 = u32::from(*bytes.get(25)?);
            let w2 = u32::from(*bytes.get(26)?);
            let h0 = u32::from(*bytes.get(27)?);
            let h1 = u32::from(*bytes.get(28)?);
            let h2 = u32::from(*bytes.get(29)?);
            let width = (w0 | (w1 << 8) | (w2 << 16)) + 1;
            let height = (h0 | (h1 << 8) | (h2 << 16)) + 1;
            Some((width, height))
        }
        _ => None,
    }
}

fn jpeg(bytes: &[u8]) -> Option<(u32, u32)> {
    if bytes.get(..2)? != [0xff, 0xd8] {
        return None;
    }
    let mut at = 2usize;
    let mut swap = false;
    while at < bytes.len() {
        if *bytes.get(at)? != 0xff {
            return None;
        }
        while bytes.get(at) == Some(&0xff) {
            at += 1;
        }
        let marker = *bytes.get(at)?;
        at += 1;
        if marker == 0xd9 || marker == 0xda {
            break;
        }
        // Standalone markers without a length field.
        if (0xd0..=0xd8).contains(&marker) || marker == 0x01 {
            continue;
        }
        let length = usize::from(be_u16(bytes, at)?);
        if length < 2 {
            return None;
        }
        let payload = bytes.get(at + 2..at + length)?;
        if marker == 0xe1 && payload.starts_with(b"Exif\0\0") {
            if let Some(orientation) = exif_orientation(&payload[6..]) {
                swap = matches!(orientation, 5..=8);
            }
        } else if matches!(
            marker,
            0xc0..=0xc3 | 0xc5..=0xc7 | 0xc9..=0xcb | 0xcd..=0xcf
        ) {
            let height = u32::from(be_u16(payload, 1)?);
            let width = u32::from(be_u16(payload, 3)?);
            return Some(if swap {
                (height, width)
            } else {
                (width, height)
            });
        }
        at = at.checked_add(length)?;
    }
    None
}

/// Reads TIFF IFD0 orientation tag (0x0112) from an EXIF payload.
fn exif_orientation(tiff: &[u8]) -> Option<u16> {
    let little = match tiff.get(..2)? {
        b"II" => true,
        b"MM" => false,
        _ => return None,
    };
    let read_u16 = |at: usize| -> Option<u16> {
        let pair: [u8; 2] = tiff.get(at..at + 2)?.try_into().ok()?;
        Some(if little {
            u16::from_le_bytes(pair)
        } else {
            u16::from_be_bytes(pair)
        })
    };
    let read_u32 = |at: usize| -> Option<u32> {
        let quad: [u8; 4] = tiff.get(at..at + 4)?.try_into().ok()?;
        Some(if little {
            u32::from_le_bytes(quad)
        } else {
            u32::from_be_bytes(quad)
        })
    };
    if read_u16(2)? != 42 {
        return None;
    }
    let ifd = usize::try_from(read_u32(4)?).ok()?;
    let entries = usize::from(read_u16(ifd)?).min(256);
    for index in 0..entries {
        let entry = ifd.checked_add(2)?.checked_add(index.checked_mul(12)?)?;
        if read_u16(entry)? == 0x0112 && read_u16(entry + 2)? == 3 && read_u32(entry + 4)? == 1 {
            return read_u16(entry + 8);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(crate) fn fake_png(width: u32, height: u32) -> Vec<u8> {
        let mut out = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
        out.extend(width.to_be_bytes());
        out.extend(height.to_be_bytes());
        out.extend([8, 2, 0, 0, 0, 0, 0, 0, 0]);
        out
    }

    #[test]
    fn reads_png_webp_jpeg_gif_and_bmp_and_respects_exif() {
        assert_eq!(of(&fake_png(800, 600)), Some((800, 600)));

        // WebP VP8L (lossless): (320-1) | ((240-1) << 14)
        let bits = 319u32 | (239u32 << 14);
        let mut vp8l = b"RIFF\x10\0\0\0WEBPVP8L\x05\0\0\0\x2f".to_vec();
        vp8l.extend(bits.to_le_bytes());
        assert_eq!(of(&vp8l), Some((320, 240)));

        // WebP VP8X (extended): 1000x500
        let mut vp8x = b"RIFF\x16\0\0\0WEBPVP8X\x0a\0\0\0\0\0\0\0".to_vec();
        let (w, h) = (999u32, 499u32);
        vp8x.extend([w as u8, (w >> 8) as u8, (w >> 16) as u8]);
        vp8x.extend([h as u8, (h >> 8) as u8, (h >> 16) as u8]);
        assert_eq!(of(&vp8x), Some((1000, 500)));

        // WebP VP8 (lossy): 640x480
        let mut vp8 = b"RIFF\x16\0\0\0WEBPVP8 \x0a\0\0\0\x10\0\0\x9d\x01\x2a".to_vec();
        vp8.extend(640u16.to_le_bytes());
        vp8.extend(480u16.to_le_bytes());
        assert_eq!(of(&vp8), Some((640, 480)));

        // JPEG SOF0: 400x300
        let mut jpg = vec![0xff, 0xd8, 0xff, 0xc0, 0x00, 0x0b, 0x08];
        jpg.extend(300u16.to_be_bytes());
        jpg.extend(400u16.to_be_bytes());
        jpg.extend([3, 1, 0x11, 0]);
        assert_eq!(of(&jpg), Some((400, 300)));

        // JPEG with EXIF orientation 6 (90 deg CW) swaps width and height.
        let mut tiff = b"II".to_vec();
        tiff.extend(42u16.to_le_bytes());
        tiff.extend(8u32.to_le_bytes());
        tiff.extend(1u16.to_le_bytes());
        tiff.extend(0x0112u16.to_le_bytes());
        tiff.extend(3u16.to_le_bytes());
        tiff.extend(1u32.to_le_bytes());
        tiff.extend(6u16.to_le_bytes());
        tiff.extend(0u16.to_le_bytes());
        let app1_len = (2 + 6 + tiff.len()) as u16;
        let mut rotated = vec![0xff, 0xd8, 0xff, 0xe1];
        rotated.extend(app1_len.to_be_bytes());
        rotated.extend(b"Exif\0\0");
        rotated.extend(tiff);
        rotated.extend(&jpg[2..]);
        assert_eq!(of(&rotated), Some((300, 400)));

        // GIF89a
        let mut gif = b"GIF89a".to_vec();
        gif.extend(128u16.to_le_bytes());
        gif.extend(64u16.to_le_bytes());
        assert_eq!(of(&gif), Some((128, 64)));

        // BMP (top-down negative height)
        let mut bmp = vec![0u8; 26];
        bmp[..2].copy_from_slice(b"BM");
        bmp[14..18].copy_from_slice(&40u32.to_le_bytes());
        bmp[18..22].copy_from_slice(&200i32.to_le_bytes());
        bmp[22..26].copy_from_slice(&(-150i32).to_le_bytes());
        assert_eq!(of(&bmp), Some((200, 150)));
    }

    #[test]
    fn refuses_oversized_zero_and_truncated_inputs() {
        assert_eq!(of(&[]), None);
        assert_eq!(of(b"not an image"), None);
        assert_eq!(of(&fake_png(0, 100)), None);
        assert_eq!(of(&fake_png(100, 0)), None);
        assert_eq!(of(&fake_png(MAX_AIR_ASSET_SIDE + 1, 10)), None);
        assert_eq!(of(&fake_png(5000, 5000)), None);
        let good = fake_png(100, 100);
        for len in 0..24 {
            assert_eq!(of(&good[..len]), None);
        }
    }
}
