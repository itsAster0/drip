//! Messages between the engine and Kotlin, as bytes. `android/engine/Values.kt` is the other side, and
//! `android/README.md` has the table.

use drip_code::border::Value;
use drip_engine::live::Word;
use drip_engine::release::{AirAsset, Name, Ready, Want};
use drip_engine::values::{Reader, put, put_all, put_count, put_text};
use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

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
    /// While developing: the app after an edit, which goes on with its state.
    Edit(Vec<u8>),
    /// The phone has time for something that the app made with a word. [`Say::Worked`] is the answer.
    Job(Job),
    /// As [`News::Happened`], from something that Android woke the app for, such as a button on a notification. So it waits until `main` is over,
    /// and [`Say::Worked`] says when each `on` for it is.
    Wakes {
        number: u64,
        most: Duration,
        event: String,
        inputs: Vec<Value>,
    },
    /// The user has left for good. The engine only goes on while it has a job.
    Leaves,
    /// As `Active`, after the app was in the background, in one that wants a ready release to start then.
    Returns,
    /// While developing: the `.lines` table (`DRIPLINE\x02`) for the next edit or current module.
    Lines(Vec<u8>),
}

#[derive(Debug, PartialEq)]
pub struct Job {
    /// From whoever asks.
    pub number: u64,
    /// Such as `main.CheckForChanges`.
    pub name: String,
    /// How long it may take.
    pub most: Duration,
}

/// What the engine tells the app.
#[derive(Debug)]
pub enum Say<'a> {
    UpdateSettings(drip_code::settings::Settings),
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
    Cancel {
        call: u64,
    },
    /// For the developer. No value of the app is in it.
    Trouble(&'a str),
    /// From here on all is for the renderer of the last `News::Renderer`.
    Renderer,
    /// Which release runs. First at the start, and again when the user has seen its first screen.
    Release {
        number: u64,
        /// The short name of the builds that it's for.
        made_for: &'a str,
        data: &'a str,
        /// It has never shown a screen, so it can still be undone.
        is_new: bool,
        /// Release numbers that were tried and undone on this phone.
        undone: &'a [u64],
    },
    /// The renderer has the first screen. The answer is [`News::Drawn`], once the user can see it.
    First,
    /// The app now does something about a job or a [`News::Wakes`], so nobody may do it once more.
    Begins {
        number: u64,
    },
    /// A job or a [`News::Wakes`] is over, and what it saved is on the disk. `why` it didn't work can be a text of the app, so it's for no log.
    Worked {
        number: u64,
        why: Option<&'a str>,
    },
    /// What the app made with words, for the plugins that brought them. First when `main` is over, and again when others are there. One in
    /// several scopes is there once.
    Words(&'a [Word]),
    /// The user has left, and everything is on the disk. The engine goes on for its jobs, and shows nothing until the next [`Say::Renderer`].
    Left,
    /// This engine ends for the ready release, which needs another one. The user keeps the last picture until that has one.
    Restart,
    /// Per-start sample for interested observers. See Usage::flags.
    Memory(u8),
    /// Whether any visible script listens to this event right now (0->1 and 1->0).
    Listening {
        event: &'a str,
        yes: bool,
    },
    /// Pictures shipped over the air for the running release (`path -> sha256, size, width, height`).
    AirAssets(&'a BTreeMap<String, AirAsset>),
    /// Picture hashes still needed by `inside`, `good`, `before`, `tried` or `next` after `shown()`.
    KeepAirAssets(&'a BTreeSet<Name>),
}

/// What the download needs next.
#[derive(Debug, PartialEq)]
pub enum Wants {
    Get {
        want: Want,
        /// How many bytes of all missing files are here, and how many there are. Both are 0 before the list is here.
        loaded: u64,
        total: u64,
    },
    /// The release is whole, for the next start.
    Ready(Ready),
    /// The phone runs the newest one.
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
        Say::UpdateSettings(settings) => {
            out.push(17);
            out.extend(settings.update_after.to_le_bytes());
            out.extend(settings.update_every.to_le_bytes());
            out.push(settings.update_on_leave.into());
        }
        Say::Renderer => out.push(5),
        Say::Release {
            number,
            made_for,
            data,
            is_new,
            undone,
        } => {
            out.push(6);
            out.extend(number.to_le_bytes());
            put_text(&mut out, made_for);
            put_text(&mut out, data);
            out.push(u8::from(*is_new));
            put_count(&mut out, undone.len());
            for &n in *undone {
                out.extend(n.to_le_bytes());
            }
        }
        Say::First => out.push(7),
        Say::Worked { number, why } => {
            out.push(8);
            out.extend(number.to_le_bytes());
            out.push(u8::from(why.is_none()));
            put_text(&mut out, why.unwrap_or_default());
        }
        Say::Left => out.push(9),
        Say::Restart => out.push(12),
        Say::Memory(flags) => out.extend([13, *flags]),
        Say::Listening { event, yes } => {
            out.push(14);
            put_text(&mut out, event);
            out.push(u8::from(*yes));
        }
        Say::AirAssets(assets) => {
            out.push(15);
            put_count(&mut out, assets.len());
            for (path, asset) in *assets {
                put_text(&mut out, path);
                put_text(&mut out, &asset.name.to_string());
                out.extend(asset.size.to_le_bytes());
                out.extend(asset.width.to_le_bytes());
                out.extend(asset.height.to_le_bytes());
            }
        }
        Say::KeepAirAssets(names) => {
            out.push(16);
            put_count(&mut out, names.len());
            for name in *names {
                put_text(&mut out, &name.to_string());
            }
        }
        Say::Begins { number } => {
            out.push(11);
            out.extend(number.to_le_bytes());
        }
        Say::Words(words) => {
            out.push(10);
            put_count(&mut out, words.len());
            for word in *words {
                put_text(&mut out, &word.word);
                put_text(&mut out, &word.name);
                put_count(&mut out, word.fields.len());
                for (name, value) in &word.fields {
                    put_text(&mut out, name);
                    put(&mut out, value);
                }
            }
        }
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
        Wants::Get {
            want,
            loaded,
            total,
        } => {
            out.push(1);
            out.extend(want.from.to_le_bytes());
            out.extend(want.most.to_le_bytes());
            out.extend(loaded.to_le_bytes());
            out.extend(total.to_le_bytes());
            out.push(want.spare.into());
            out.push(want.preview_list.into());
            put_text(&mut out, &want.path);
            put_text(&mut out, want.etag.as_deref().unwrap_or(""));
        }
        Wants::Ready(ready) => {
            out.push(2);
            out.push(ready.weight as u8);
            put_text(&mut out, &ready.data);
        }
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
        9 => {
            left.at = bytes.len();
            News::Edit(bytes[1..].to_vec())
        }
        10 => News::Job(Job {
            number: u64::from_le_bytes(left.take()?),
            most: Duration::from_millis(u64::from_le_bytes(left.take()?)),
            name: left.text()?,
        }),
        11 => News::Leaves,
        12 => News::Wakes {
            number: u64::from_le_bytes(left.take()?),
            most: Duration::from_millis(u64::from_le_bytes(left.take()?)),
            event: left.text()?,
            inputs: left.all(0)?,
        },
        13 => News::Returns,
        14 => {
            left.at = bytes.len();
            News::Lines(bytes[1..].to_vec())
        }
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

    pub fn job(number: u64, name: &str, most: u64) -> Vec<u8> {
        let mut out = vec![10];
        out.extend(number.to_le_bytes());
        out.extend(most.to_le_bytes());
        put_text(&mut out, name);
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
        assert_eq!(read(&[9, 1, 2]), Ok(News::Edit(vec![1, 2])));
        assert_eq!(read(&[2, 0]), Err(1));
        let news = News::Job(Job {
            number: 3,
            name: "main.Sync".into(),
            most: Duration::from_secs(60),
        });
        assert_eq!(read(&job(3, "main.Sync", 60_000)), Ok(news));
        assert_eq!(read(&[11]), Ok(News::Leaves));
        let mut bytes = vec![12];
        bytes.extend(4u64.to_le_bytes());
        bytes.extend(9u64.to_le_bytes());
        put_text(&mut bytes, "a.A.b");
        put_all(&mut bytes, &[Value::Int(1)]);
        let news = News::Wakes {
            number: 4,
            most: Duration::from_millis(9),
            event: "a.A.b".into(),
            inputs: vec![Value::Int(1)],
        };
        assert_eq!(read(&bytes), Ok(news));
        assert_eq!(read(&[13]), Ok(News::Returns));
        assert_eq!(read(&[14, 1, 2]), Ok(News::Lines(vec![1, 2])));
        assert_eq!(read(&[15]), Err(0));
        assert_eq!(read(&[]), Err(0));
    }

    #[test]
    fn air_assets_messages_encode_as_expected() {
        let hash = drip_engine::release::sha256(b"picture");
        let assets = BTreeMap::from([(
            "pictures/hero.png".to_string(),
            AirAsset {
                name: hash,
                size: 7,
                width: 320,
                height: 180,
            },
        )]);
        let bytes = write(&Say::AirAssets(&assets));
        let mut reader = Reader::new(&bytes, 0);
        assert_eq!(reader.byte(), Ok(15));
        assert_eq!(u32::from_le_bytes(reader.take().unwrap()), 1);
        assert_eq!(reader.text().as_deref(), Ok("pictures/hero.png"));
        assert_eq!(reader.text().as_deref(), Ok(hash.to_string().as_str()));
        assert_eq!(u32::from_le_bytes(reader.take().unwrap()), 7);
        assert_eq!(u32::from_le_bytes(reader.take().unwrap()), 320);
        assert_eq!(u32::from_le_bytes(reader.take().unwrap()), 180);
        assert_eq!(reader.at, bytes.len());

        let keep = BTreeSet::from([hash]);
        let bytes = write(&Say::KeepAirAssets(&keep));
        let mut reader = Reader::new(&bytes, 0);
        assert_eq!(reader.byte(), Ok(16));
        assert_eq!(u32::from_le_bytes(reader.take().unwrap()), 1);
        assert_eq!(reader.text().as_deref(), Ok(hash.to_string().as_str()));
        assert_eq!(reader.at, bytes.len());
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
        // A damaged u32::MAX length must not wrap `at + size` on 32-bit targets.
        let max = u32::MAX.to_le_bytes();
        assert_eq!(read(&[6, max[0], max[1], max[2], max[3], b'a']), Err(1));
        assert_eq!(
            read_parts::<1>(&[max[0], max[1], max[2], max[3], b'a']),
            None
        );
    }

    #[test]
    fn release_say_carries_undone_numbers() {
        let bytes = write(&Say::Release {
            number: 4,
            made_for: "1f0c",
            data: "42",
            is_new: false,
            undone: &[2, 3],
        });
        let mut expected = vec![6];
        expected.extend(4u64.to_le_bytes());
        put_text(&mut expected, "1f0c");
        put_text(&mut expected, "42");
        expected.push(0);
        put_count(&mut expected, 2);
        expected.extend(2u64.to_le_bytes());
        expected.extend(3u64.to_le_bytes());
        assert_eq!(bytes, expected);
    }

    #[test]
    fn listening_say_encodes_event_and_flag() {
        let on = write(&Say::Listening {
            event: "sensors.Sensors.light",
            yes: true,
        });
        let mut expected = vec![14];
        put_text(&mut expected, "sensors.Sensors.light");
        expected.push(1);
        assert_eq!(on, expected);

        let off = write(&Say::Listening {
            event: "sensors.Sensors.light",
            yes: false,
        });
        *expected.last_mut().unwrap() = 0;
        assert_eq!(off, expected);
    }
}
