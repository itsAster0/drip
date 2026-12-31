//! One question per check. The data lives only in this request and its callback.
use crate::{
    Core, Failed, MAIN, Name, hooks,
    http::{Answer, Connection, Head},
    server::{BODY, Places, short},
};
use drip_engine::release::{is_channel, preview_slug, sha256};
use std::{sync::Arc, time::Duration};

/// A phone's own channel, optional pick and private text. Zero means no release.
pub struct Look<'a> {
    pub app: &'a str,
    pub data: &'a str,
    pub picked: Option<&'a str>,
    pub own: &'a str,
    pub runs: u64,
    pub ready: u64,
}

/// The default and the names to show, in order. The default and main are always open.
pub struct Channels {
    pub default: String,
    pub allowed: Vec<String>,
}

pub(crate) type Decide = Arc<dyn Fn(Look<'_>) -> Result<Channels, Failed> + Send + Sync>;

pub(crate) struct Looks {
    pub decide: Option<Decide>,
    pub limit: usize,
    pub bytes: Places,
    pub functions: hooks::Pool,
}

const TOGETHER: usize = 8 << 20;
const PREFIX: usize = 512;

struct Question {
    build: String,
    turn: u32,
    own: String,
    picked: Option<String>,
    runs: u64,
    ready: u64,
    join: bool,
    seen: Option<Name>,
    size: usize,
    offset: usize,
}

fn decimal(text: &str) -> Option<u64> {
    let n = text.parse::<u64>().ok()?;
    (n.to_string() == text).then_some(n)
}

fn parse(body: &[u8]) -> Option<Question> {
    let mut rest = &body[..body.len().min(PREFIX)];
    let mut line = |key: &str| {
        let (value, after) = rest.split_at(rest.iter().position(|&b| b == b'\n')?);
        rest = &after[1..];
        str::from_utf8(value).ok()?.strip_prefix(key)
    };
    if line("")? != "drip look 1" {
        return None;
    }
    let build = line("build ")?;
    let turn = decimal(line("turn ")?)?.try_into().ok()?;
    let own = line("own ")?;
    let runs = decimal(line("runs ")?)?;
    let ready = decimal(line("ready ")?)?;
    let mut next = line("")?;
    let picked = next.strip_prefix("channel ");
    if !short(build) || !is_channel(own) || picked.is_some_and(|name| !is_channel(name)) {
        return None;
    }
    if picked.is_some() {
        next = line("")?
    }
    let join = next == "join";
    if join {
        next = line("")?
    }
    let seen = if let Some(digest) = next.strip_prefix("seen ") {
        next = line("")?;
        Some(Name::read(digest)?)
    } else {
        None
    };
    let size = decimal(next.strip_prefix("data ")?)?.try_into().ok()?;
    Some(Question {
        build: build.to_ascii_lowercase(),
        turn,
        own: own.into(),
        runs,
        ready,
        picked: picked.map(Into::into),
        join,
        seen,
        size,
        offset: body.len().min(PREFIX) - rest.len(),
    })
}

impl Looks {
    pub fn answer(
        &self,
        core: &Core,
        app: &str,
        head: &Head,
        connection: &mut Connection,
    ) -> Result<Answer, u16> {
        if head.method != "POST" {
            return Err(405);
        }
        if head.content_type.as_deref() != Some("application/octet-stream") {
            return Err(400);
        }
        let memory = self.bytes.take(head.length, TOGETHER + PREFIX);
        let take = if memory.is_ok() { head.length } else { PREFIX };
        let body = connection.prefix(head, self.limit + PREFIX, take, BODY)?;
        let question = parse(&body).ok_or(400u16)?;
        if question.size > self.limit {
            return Err(413);
        }
        if head.length - question.offset != question.size {
            return Err(400);
        }
        if memory.is_err() {
            connection.discard_text(&body[question.offset..], head.length - body.len(), BODY)?;
        } else if str::from_utf8(&body[question.offset..]).is_err() {
            return Err(400);
        }
        let choices = if let Some(decide) = self.decide.clone() {
            let result = memory.and_then(|memory| {
                let (app, own, picked) = (
                    app.to_owned(),
                    question.own.clone(),
                    question.picked.clone(),
                );
                let Question {
                    runs,
                    ready,
                    offset,
                    ..
                } = question;
                hooks::call(&self.functions, Duration::from_secs(2), move |_| {
                    let _memory = memory;
                    let data = str::from_utf8(&body[offset..]).map_err(|_| Failed)?;
                    let mut channels = decide(Look {
                        app: &app,
                        data,
                        picked: picked.as_deref(),
                        own: &own,
                        runs,
                        ready,
                    })?;
                    if !is_channel(&channels.default) || channels.allowed.len() > 128 {
                        return Err(Failed);
                    }
                    for (i, name) in channels.allowed.iter().enumerate() {
                        if !is_channel(name) || channels.allowed[..i].contains(name) {
                            return Err(Failed);
                        }
                    }
                    for name in [channels.default.as_str(), MAIN] {
                        if !channels.allowed.iter().any(|s| s == name) {
                            channels.allowed.push(name.to_owned());
                        }
                    }
                    Ok(channels)
                })
            });
            match result {
                Ok(channels) => Some(channels),
                Err(_) if question.join => return Err(503),
                Err(_) => return question.write(core, app, "unknown", MAIN, None),
            }
        } else {
            None
        };
        question.reply(core, app, choices)
    }
}

impl Question {
    fn reply(&self, core: &Core, app: &str, choices: Option<Channels>) -> Result<Answer, u16> {
        let default = choices.as_ref().map_or(&self.own, |c| &c.default);
        let Some(name) = &self.picked else {
            return self.write(core, app, "none", default, choices.as_ref());
        };
        let allowed = if preview_slug(name).is_some() {
            core.keeper.active_preview(app, name).map_err(|_| 500u16)?
        } else {
            choices.as_ref().is_none_or(|c| c.allowed.contains(name))
        };
        let (pick, channel) = if allowed {
            ("allowed", name.as_str())
        } else {
            (
                "refused",
                if self.join || default == name {
                    MAIN
                } else {
                    default.as_str()
                },
            )
        };
        self.write(core, app, pick, channel, choices.as_ref())
    }

    fn write(
        &self,
        core: &Core,
        app: &str,
        pick: &str,
        channel: &str,
        choices: Option<&Channels>,
    ) -> Result<Answer, u16> {
        let mut head = format!("drip look 1\npick {pick}\n");
        if let Some(channels) = &choices {
            head += &format!("channels {}\n", channels.allowed.join(" "));
        }
        head += &format!("channel {channel}\n");
        let mut parts: [Vec<u8>; 4] = Default::default();
        for (i, name) in [channel, MAIN].into_iter().enumerate() {
            if i == 1 && name == channel {
                break;
            }
            for (j, suffix) in ["list", "next"].iter().enumerate() {
                let path = format!("{app}/{name}/{}/{}.{suffix}", self.build, self.turn);
                parts[2 * i + j] = core.list_bytes(&path)?.unwrap_or_default();
            }
        }
        // Fixed-width digests keep the boundaries unambiguous.
        let mut identity = head.as_bytes().to_vec();
        for part in &parts {
            identity.extend(sha256(part).0);
        }
        let same = sha256(&identity);
        head += &format!("same {same}\n");
        if self.seen == Some(same) {
            head += "unchanged\n";
            parts = Default::default();
        }
        for (key, part) in ["list", "next", "own_list", "own_next"]
            .into_iter()
            .zip(&parts)
        {
            head += &format!("{key} {}\n", part.len());
        }
        let mut body = head.into_bytes();
        for part in parts {
            body.extend(part)
        }
        Ok(Answer::new(200, body))
    }
}

impl Default for Looks {
    fn default() -> Self {
        Self {
            limit: 1 << 20,
            decide: None,
            bytes: Places::default(),
            functions: hooks::Pool::default(),
        }
    }
}
