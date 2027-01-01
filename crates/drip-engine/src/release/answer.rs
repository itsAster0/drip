//! A look supplies the same signed files as the ordinary channel paths.
//! Only the envelope is read here. Download still checks each signature, rule and share.
use super::{MAX_LIST, MAX_SIGNATURE, NEXT_HEAD, is_channel};

const LIST: usize = 4 + MAX_SIGNATURE + MAX_LIST;

#[derive(Debug)]
pub struct Answer<'a> {
    pub pick: &'a str,
    pub channels: &'a str,
    pub channel: &'a str,
    pub same: &'a str,
    pub unchanged: bool,
    pub files: [&'a [u8]; 4],
}

fn line<'a>(bytes: &mut &'a [u8], prefix: &str) -> Option<&'a str> {
    let end = bytes.iter().position(|&b| b == b'\n')?;
    let value = str::from_utf8(&bytes[..end]).ok()?.strip_prefix(prefix)?;
    *bytes = &bytes[end + 1..];
    Some(value)
}

impl<'a> Answer<'a> {
    /// Check the complete header before exposing any of the four bodies.
    pub fn read(mut bytes: &'a [u8]) -> Option<Self> {
        bytes = bytes.strip_prefix(b"drip look 1\n")?;
        let pick = line(&mut bytes, "pick ")?;
        if !matches!(pick, "none" | "allowed" | "refused" | "unknown") {
            return None;
        }
        let channels = if bytes.starts_with(b"channels ") {
            let names = line(&mut bytes, "channels ")?;
            let mut unique = std::collections::BTreeSet::new();
            if pick == "unknown"
                || !names
                    .split(' ')
                    .all(|name| is_channel(name) && unique.insert(name))
            {
                return None;
            }
            names
        } else {
            ""
        };
        let channel = line(&mut bytes, "channel ")?;
        if !is_channel(channel) || (pick == "unknown" && channel != "main") {
            return None;
        }
        let same = line(&mut bytes, "same ")?;
        if same.len() != 64 || !same.bytes().all(|c| c.is_ascii_hexdigit()) {
            return None;
        }
        let unchanged = bytes.starts_with(b"unchanged\n");
        if unchanged {
            bytes = &bytes[b"unchanged\n".len()..];
        }
        let mut lengths = [0; 4];
        for (i, prefix) in ["list ", "next ", "own_list ", "own_next "]
            .into_iter()
            .enumerate()
        {
            let raw = line(&mut bytes, prefix)?;
            let n = raw.parse::<usize>().ok()?;
            if raw != n.to_string()
                || n > LIST + (i % 2) * NEXT_HEAD
                || (n != 0 && (unchanged || (i >= 2 && channel == "main")))
            {
                return None;
            }
            lengths[i] = n;
        }
        let mut files = [&[][..]; 4];
        for (file, n) in files.iter_mut().zip(lengths) {
            (*file, bytes) = bytes.split_at_checked(n)?;
        }
        bytes.is_empty().then_some(Self {
            pick,
            channels,
            channel,
            same,
            unchanged,
            files,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn an_unknown_pick_has_main_lists_and_no_channels() {
        let unknown = format!(
            "drip look 1\npick unknown\nchannel main\nsame {}\nlist 1\nnext 0\nown_list 0\nown_next 0\nx",
            "a".repeat(64)
        );
        let answer = Answer::read(unknown.as_bytes()).unwrap();
        assert_eq!(answer.pick, "unknown");
        assert_eq!(answer.channels, "");
        assert_eq!(answer.channel, "main");
        assert_eq!(answer.files, [&b"x"[..], &b""[..], &b""[..], &b""[..]]);
        let with_channels = unknown.replace("pick unknown\n", "pick unknown\nchannels main\n");
        assert!(Answer::read(with_channels.as_bytes()).is_none());
    }

    #[test]
    fn a_look_has_exactly_the_four_files_it_promises() {
        let text = format!(
            "drip look 1\npick allowed\nchannels main beta\nchannel beta\nsame {}\nlist 1\nnext 2\nown_list 3\nown_next 4\nabcdefghij",
            "a".repeat(64)
        );
        let bytes = text.as_bytes();
        let answer = Answer::read(bytes).unwrap();
        assert_eq!(answer.files, [&b"a"[..], b"bc", b"def", b"ghij"]);
        for i in 0..bytes.len() {
            assert!(Answer::read(&bytes[..i]).is_none());
            let mut damaged = bytes.to_vec();
            damaged[i] = 255;
            if i < bytes.len() - 10 {
                assert!(Answer::read(&damaged).is_none());
            }
        }
        for bad in ["01", "+1", "18446744073709551616", "-1", "0", "999999"] {
            assert!(
                Answer::read(text.replace("list 1", &format!("list {bad}")).as_bytes()).is_none()
            );
        }
        let mut seed = 13u32;
        for n in 0..512 {
            let random: Vec<u8> = (0..n)
                .map(|_| {
                    seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                    (seed >> 24) as u8
                })
                .collect();
            assert!(Answer::read(&random).is_none());
        }
    }
}
