//! Read a snapshot and check that every slip leads to the next.
use super::*;
use drip_engine::release::Rule;
use drip_release::{Air, AirBack, Slip};
use drip_server::{Channel, Going, Hours, Shares, State, Step, Waiting};
use drip_server_core::Json;
use drip_server_core::unhex;

pub struct Book {
    pub state: State,
    pub seen: u64,
    /// The newest slip with its signature, as it was sent.
    pub newest: Option<Vec<u8>>,
}

impl Book {
    pub fn count(&self) -> u64 {
        self.seen
    }
}

pub(super) trait Field {
    fn field(&self, key: &str) -> Option<&Json>;
    fn string(&self, key: &str) -> Option<&str>;
    fn number(&self, key: &str) -> Option<u64>;
    fn object(&self) -> Option<&BTreeMap<String, Json>>;
    fn array(&self) -> Option<&[Json]>;
    fn maybe<T>(&self, key: &str, read: impl FnOnce(&Json) -> Option<T>) -> Option<Option<T>>;
}

impl Field for Json {
    fn field(&self, key: &str) -> Option<&Json> {
        self.object()?.get(key)
    }

    fn string(&self, key: &str) -> Option<&str> {
        if let Text(s) = self.field(key)? {
            Some(s)
        } else {
            None
        }
    }

    fn number(&self, key: &str) -> Option<u64> {
        number(self.field(key)?)
    }

    fn object(&self) -> Option<&BTreeMap<String, Json>> {
        if let Object(m) = self { Some(m) } else { None }
    }

    fn array(&self) -> Option<&[Json]> {
        if let Array(a) = self { Some(a) } else { None }
    }

    fn maybe<T>(&self, key: &str, read: impl FnOnce(&Json) -> Option<T>) -> Option<Option<T>> {
        match self.field(key)? {
            Null => Some(None),
            value => Some(Some(read(value)?)),
        }
    }
}

pub(super) fn number(j: &Json) -> Option<u64> {
    if let Number(n) = j { Some(*n) } else { None }
}

fn hours(j: &Json) -> Option<Hours> {
    if let Text(s) = j {
        Hours::read(s, 0).ok()?
    } else {
        None
    }
}

fn air(j: &Json) -> Option<Air> {
    Some(Air {
        short_name: j.string("short_name")?.into(),
        from: j.number("from")?.try_into().ok()?,
        to: j.number("to")?.try_into().ok()?,
        signed: Name::read(j.string("signed")?)?,
    })
}

fn channel(j: &Json) -> Option<Channel> {
    let going = j.maybe("going", |g| {
        Some(Going {
            release: g.number("release")?,
            share: g.number("share")?.try_into().ok()?,
            since: g.number("since")?,
            rule: Rule::read(g.string("rule")?).ok()?,
            hours: g.maybe("hours", hours)?,
            then: g
                .field("then")?
                .array()?
                .iter()
                .map(|s| {
                    Some(Step {
                        wait: s.number("wait")?,
                        share: s.number("share")?.try_into().ok()?,
                    })
                })
                .collect::<Option<_>>()?,
        })
    })?;
    let waiting = j.maybe("waiting", |w| {
        Some(Waiting {
            release: w.number("release")?,
            at: w.number("at")?,
            shares: Shares::read(w.string("shares")?).ok()?,
            rule: Rule::read(w.string("rule")?).ok()?,
            hours: w.maybe("hours", hours)?,
        })
    })?;
    Some(Channel {
        going,
        waiting,
        had: j
            .field("had")?
            .array()?
            .iter()
            .map(number)
            .collect::<Option<_>>()?,
        stopped: j
            .field("stopped")?
            .array()?
            .iter()
            .map(number)
            .collect::<Option<_>>()?,
        behind_since: j.maybe("behind_since", number)?,
        back_from: j.maybe("back_from", number)?,
        expires_at: j.maybe("expires_at", number)?,
        ..Default::default()
    })
}

impl Book {
    pub(super) fn read(bytes: &[u8], app: &str) -> Option<Self> {
        let answer = Json::response(bytes)?;
        let j = answer.field("state")?;
        if j.string("app")? != app {
            return None;
        }
        let mut state = State {
            app: app.into(),
            key: Key {
                turn: j.number("turn")?.try_into().ok()?,
                public: unhex(j.string("first")?)?,
            },
            second: unhex(j.string("second")?)?,
            room: j.number("room")?,
            new_to: j.string("new_to")?.into(),
            new_shares: Shares::read(j.string("new_shares")?).ok()?,
            new_rule: Rule::read(j.string("new_rule")?).ok()?,
            new_hours: j.maybe("new_hours", hours)?,
            switches: Default::default(),
            remind: Some(30 * 86_400),
            slips: BTreeMap::new(),
            air: BTreeMap::new(),
            ways_back: BTreeMap::new(),
            channels: j
                .field("channels")?
                .object()?
                .iter()
                .map(|(k, v)| Some((k.clone(), channel(v)?)))
                .collect::<Option<_>>()?,
            taken_back: j
                .field("taken_back")?
                .array()?
                .iter()
                .map(number)
                .collect::<Option<_>>()?,
            ended: j
                .field("ended")?
                .object()?
                .iter()
                .map(|(k, v)| Some((k.clone(), number(v)?)))
                .collect::<Option<_>>()?,
            expired_previews: j
                .field("expired_previews")?
                .array()?
                .iter()
                .map(|v| {
                    if let Text(s) = v {
                        Some(s.clone())
                    } else {
                        None
                    }
                })
                .collect::<Option<_>>()?,
        };
        for (k, v) in j.field("air")?.object()? {
            state.air.insert(
                k.parse().ok()?,
                v.array()?.iter().map(air).collect::<Option<_>>()?,
            );
        }
        for (k, v) in j.field("ways_back")?.object()? {
            state.ways_back.insert(
                k.parse().ok()?,
                v.array()?
                    .iter()
                    .map(|b| {
                        Some(AirBack {
                            air: air(b.field("air")?)?,
                            leads_to: b.number("leads_to")?,
                        })
                    })
                    .collect::<Option<_>>()?,
            );
        }
        let slips = j.field("slips")?.object()?;
        for (k, v) in slips {
            let slip = Slip::decode(v.string("text")?.as_bytes())?;
            if slip.app != app || slip.number.to_string() != *k {
                return None;
            }
            state
                .slips
                .insert(slip.number, (Name::read(v.string("signed")?)?, slip));
        }
        let mut after = None;
        let mut newest = None;
        for (n, (digest, slip)) in &state.slips {
            let v = slips.get(&n.to_string())?;
            let signature = unhex(v.string("signature")?)?;
            let mut signed = (signature.len() as u32).to_le_bytes().to_vec();
            signed.extend(signature);
            signed.extend(v.string("text")?.as_bytes());
            if slip.after != after || sha256(&signed) != *digest {
                return None;
            }
            after = Some(*digest);
            newest = Some(signed);
        }
        Some(Self {
            state,
            seen: answer.number("seen")?,
            newest,
        })
    }
}
