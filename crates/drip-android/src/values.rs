//! Messages between the engine and Kotlin, as bytes. `android/engine/Values.kt` is the other side, and
//! `android/README.md` has the table.

use drip_code::border::Value;
use drip_engine::release::Want;
use drip_engine::values::{Reader, put_all, put_count, put_text};

/// Something happened that isn't from the renderer.
#[derive(Debug, PartialEq)]
pub enum News {
    /// The results of an effect.
    Answer { call: u64, results: Vec<Value> },
    /// Something that an `on` may wait for, such as `camera.Camera.code`.
    Happened { event: String, inputs: Vec<Value> },
    /// Something for the developer, from a plugin.
    Trouble(String),
    /// The app can be seen again.
    Active,
    /// It can't be seen any more, and may be closed without another word.
    Background,
    /// The network is back.
    Online,
    /// Another renderer takes over. It has nothing yet, and tells the size of its window next.
    Renderer,
    /// The user sees what was there at [`Say::First`].
    Drawn,
}

/// What the engine tells the app.
#[derive(Debug)]
pub enum Say<'a> {
    /// An effect that the engine doesn't do itself. `News::Answer` has its number.
    Call {
        call: u64,
        effect: &'a str,
        inputs: &'a [Value],
    },
    /// An effect that nobody waits for.
    Tell {
        effect: &'a str,
        inputs: &'a [Value],
    },
    /// Nobody waits for that one any more.
    Cancel { call: u64 },
    /// For the developer. No value of the app is in it.
    Trouble(&'a str),
    /// From here on all is for the renderer of the last `News::Renderer`.
    Renderer,
    /// Which release runs. First at the start, and again when the user has seen its first screen.
    Release {
        number: u64,
        /// The short name of the builds that it's for.
        made_for: &'a str,
        /// It has never shown a screen, so it can still be undone.
        is_new: bool,
    },
    /// The renderer has the first screen. The answer is [`News::Drawn`], once the user can see it.
    First,
}

/// What the download needs next.
#[derive(Debug, PartialEq)]
pub enum Wants {
    Get(Want),
    /// The release is whole, for the next start.
    Ready,
    /// The phone has the newest one.
    Nothing,
}

pub fn write(say: &Say) -> Vec<u8> {
    let mut out = Vec::new();
    match say {
        Say::Call {
            call,
            effect,
            inputs,
        } => {
            out.push(1);
            out.extend(call.to_le_bytes());
            put_text(&mut out, effect);
            put_all(&mut out, inputs);
        }
        Say::Cancel { call } => {
            out.push(2);
            out.extend(call.to_le_bytes());
        }
        Say::Trouble(why) => {
            out.push(3);
            put_text(&mut out, why);
        }
        Say::Tell { effect, inputs } => {
            out.push(4);
            put_text(&mut out, effect);
            put_all(&mut out, inputs);
        }
        Say::Renderer => out.push(5),
        Say::Release {
            number,
            made_for,
            is_new,
        } => {
            out.push(6);
            out.extend(number.to_le_bytes());
            put_text(&mut out, made_for);
            out.push(u8::from(*is_new));
        }
        Say::First => out.push(7),
    }
    out
}

/// Each with its length before it, as `Bytes.part` of `Values.kt`.
pub fn write_parts(parts: &[&[u8]]) -> Vec<u8> {
    let mut out = Vec::new();
    for part in parts {
        put_count(&mut out, part.len());
        out.extend(*part);
    }
    out
}

/// `None` when it's damaged or not so many.
pub fn read_parts<const N: usize>(bytes: &[u8]) -> Option<[Vec<u8>; N]> {
    let mut left = Reader::new(bytes, 0);
    let mut parts = Vec::new();
    while left.at < bytes.len() {
        parts.push(left.part().ok()?.to_vec());
    }
    parts.try_into().ok()
}

pub fn write_wants(wants: &Wants) -> Vec<u8> {
    let mut out = Vec::new();
    match wants {
        Wants::Nothing => out.push(0),
        Wants::Get(want) => {
            out.push(1);
            out.extend(want.from.to_le_bytes());
            out.extend(want.most.to_le_bytes());
            put_text(&mut out, &want.path);
        }
        Wants::Ready => out.push(2),
    }
    out
}

/// Gives the place of the first mistake.
pub fn read(bytes: &[u8]) -> Result<News, usize> {
    let mut left = Reader::new(bytes, 0);
    let news = match left.byte()? {
        1 => News::Answer {
            call: u64::from_le_bytes(left.take()?),
            results: left.all(0)?,
        },
        2 => News::Active,
        3 => News::Background,
        4 => News::Online,
        5 => News::Happened {
            event: left.text()?,
            inputs: left.all(0)?,
        },
        6 => News::Trouble(left.text()?),
        7 => News::Renderer,
        8 => News::Drawn,
        _ => return Err(0),
    };
    if left.at == bytes.len() {
        Ok(news)
    } else {
        Err(left.at)
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub fn answer(call: u64, results: &[Value]) -> Vec<u8> {
        let mut out = vec![1];
        out.extend(call.to_le_bytes());
        put_all(&mut out, results);
        out
    }

    fn some() -> Vec<Value> {
        let text = |text: &str| Value::Text(text.into());
        vec![
            Value::Nil,
            Value::Int(-5),
            Value::Num(1.5),
            Value::Bool(true),
            text("Grüße"),
            Value::List(vec![Value::Int(1), Value::Nil]),
            Value::Map(vec![(text("a"), Value::Bool(false))]),
            Value::Record(vec![text(""), Value::Record(vec![])]),
        ]
    }

    #[test]
    fn values_come_back_as_they_were() {
        let results = some();
        let bytes = answer(7, &results);
        assert_eq!(read(&bytes), Ok(News::Answer { call: 7, results }));
        assert_eq!(read(&[2]), Ok(News::Active));
        let mut bytes = vec![5];
        put_text(&mut bytes, "a.A.b");
        put_all(&mut bytes, &[Value::Int(1)]);
        let event = "a.A.b".into();
        let inputs = vec![Value::Int(1)];
        assert_eq!(read(&bytes), Ok(News::Happened { event, inputs }));
        let mut bytes = vec![6];
        put_text(&mut bytes, "why");
        assert_eq!(read(&bytes), Ok(News::Trouble("why".into())));
        assert_eq!(read(&[7]), Ok(News::Renderer));
        assert_eq!(read(&[8]), Ok(News::Drawn));
        assert_eq!(read(&[2, 0]), Err(1));
        assert_eq!(read(&[9]), Err(0));
        assert_eq!(read(&[]), Err(0));
    }

    #[test]
    fn parts_come_back_as_they_were() {
        let all = [&b"one"[..], b"", b"three"];
        let bytes = write_parts(&all);
        assert_eq!(read_parts(&bytes), Some(all.map(<[u8]>::to_vec)));
        assert_eq!(read_parts::<2>(&bytes), None);
        for end in 0..bytes.len() {
            assert_eq!(read_parts::<3>(&bytes[..end]), None, "{end}");
        }
    }

    #[test]
    fn damage_is_refused_with_its_place() {
        let bytes = answer(7, &some());
        for end in 0..bytes.len() {
            assert!(read(&bytes[..end]).is_err(), "{end}");
        }
        for at in 0..bytes.len() {
            for bit in 0..8 {
                let mut bytes = bytes.clone();
                bytes[at] ^= 1 << bit;
                // Many changes give another good value. None may end the test.
                if let Err(place) = read(&bytes) {
                    assert!(place <= bytes.len());
                }
            }
        }
        // Lists inside each other without an end.
        let mut deep = answer(7, &[]);
        deep.truncate(9);
        for _ in 0..1_000 {
            deep.extend([1, 0, 0, 0, 5]);
        }
        assert!(read(&deep).is_err());
    }
}
