//! HTTP is a thin translation of the seven Context operations.
use crate::{
    Action, Batch, Channel, Command, Context, Delivery, Hours, Item, Key, Name, Part, Query,
    Receipt, Rollout, Rule, State, Trouble, View,
    http::{self, Answer, Connection, Head},
    json::{
        self,
        Json::{self, *},
    },
    server::BODY,
    state::{hex, unhex},
};
use drip_engine::release::sha256;
use std::collections::BTreeMap;

type Result<T> = std::result::Result<T, Problem>;
const JSON: &str = "application/json";
const BINARY: &str = "application/octet-stream";

macro_rules! object {
    ($($key:literal => $value:expr),* $(,)?) => {
        Object(BTreeMap::from([$(($key.to_string(), $value)),*]))
    }
}

fn text(value: impl ToString) -> Json {
    Text(value.to_string())
}
fn numbers(values: impl IntoIterator<Item = u64>) -> Json {
    Array(values.into_iter().map(Number).collect())
}
fn number(value: Option<u64>) -> Json {
    value.map_or(Null, Number)
}

struct Problem(u16, Option<String>);

fn bad(reason: impl Into<String>) -> Problem {
    Problem(400, Some(reason.into()))
}

impl From<u16> for Problem {
    fn from(status: u16) -> Self {
        if status == 400 {
            bad("Check the request path and body")
        } else {
            Self(status, None)
        }
    }
}
impl From<Trouble> for Problem {
    fn from(why: Trouble) -> Self {
        match why {
            Trouble::Denied => 403.into(),
            Trouble::Missing(_) => 404.into(),
            Trouble::Changed(reason) => Self(409, Some(reason)),
            Trouble::Refused(reason) => Self(422, Some(reason)),
            Trouble::Signature => Self(422, Some(why.to_string())),
            Trouble::Disk(_) | Trouble::Damaged(_) => 500.into(),
        }
    }
}
impl Problem {
    fn reply(self) -> Answer {
        let Self(status, reason) = self;
        let message = text(http::reason(status));
        let body = match reason {
            Some(why) => {
                object! { "error" => message, "why" => Text(why.chars().take(512).collect()) }
            }
            None => object! { "error" => message },
        };
        answer(status, JSON, body.encode().expect("bounded error"))
    }
}

fn answer(status: u16, kind: &str, body: Vec<u8>) -> Answer {
    Answer {
        headers: Some(format!(
            "Content-Type: {kind}\r\nCache-Control: no-store\r\n"
        )),
        ..Answer::new(status, body)
    }
}
pub fn error(status: u16) -> Answer {
    Problem::from(status).reply()
}

fn json(value: Json) -> Result<Answer> {
    Ok(answer(200, JSON, value.encode().ok_or(413u16)?))
}

fn event(value: crate::Event) -> Json {
    use crate::Kind;
    let kind = match value.kind {
        Kind::Released => "released",
        Kind::Created => "created",
        Kind::Moved => "moved",
        Kind::Increased => "increased",
        Kind::Stopped => "stopped",
        Kind::Reverted => "reverted",
    };
    object! {
        "id" => Text(value.id), "app" => Text(value.app),
        "seen" => Number(value.seen), "at" => Number(value.at),
        "kind" => text(kind), "channel" => value.channel.map_or(Null, Text),
        "release" => number(value.release), "share" => number(value.share.map(u64::from)),
        "filtered" => Bool(value.filtered), "by" => Text(value.by), "reason" => Text(value.reason),
    }
}

fn change(value: crate::ChangeEntry) -> Json {
    use crate::ChangeKind;
    let kind = match value.kind {
        ChangeKind::Added => "added",
        ChangeKind::Released => "released",
        ChangeKind::Created => "created",
        ChangeKind::Gave => "gave",
        ChangeKind::Shared => "shared",
        ChangeKind::Defaults => "defaults",
        ChangeKind::Stopped => "stopped",
        ChangeKind::Reverted => "reverted",
        ChangeKind::Cancelled => "cancelled",
        ChangeKind::Began => "began",
        ChangeKind::Stepped => "stepped",
        ChangeKind::Previewed => "previewed",
        ChangeKind::Expired => "expired",
        ChangeKind::Forgot => "forgot",
    };
    object! {
        "number" => Number(value.number), "at" => Number(value.at),
        "by" => Text(value.by), "reason" => Text(value.reason),
        "channel" => value.channel.map_or(Null, Text),
        "release" => number(value.release), "kind" => text(kind),
    }
}

fn channel(value: &Channel) -> Json {
    object! {
        "had" => numbers(value.had.iter().copied()), "stopped" => numbers(value.stopped.iter().copied()),
        "behind_since" => number(value.behind_since), "back_from" => number(value.back_from), "expires_at" => number(value.expires_at),
        "going" => value.going.as_ref().map_or(Null, |g| object! {
            "release" => Number(g.release), "share" => Number(g.share.into()), "since" => Number(g.since),
            "rule" => text(&g.rule), "hours" => g.hours.map_or(Null, text),
            "then" => Array(g.then.iter().map(|step| object! {"wait" => Number(step.wait), "share" => Number(step.share.into())}).collect()),
        }),
        "waiting" => value.waiting.as_ref().map_or(Null, |w| object! {
            "release" => Number(w.release), "at" => Number(w.at), "shares" => text(&w.shares),
            "rule" => text(&w.rule), "hours" => w.hours.map_or(Null, text),
        }),
    }
}

fn air(value: &drip_release::Air) -> Json {
    object! {"short_name" => text(&value.short_name), "from" => Number(value.from.into()), "to" => Number(value.to.into()), "signed" => text(value.signed)}
}

pub(crate) fn state(value: &State) -> Json {
    let slips = value.slips.iter().map(|(n, (hash, slip))| {
        (
            n.to_string(),
            object! { "signed" => text(hash), "signature" => Text(hex(&value.signatures[n])), "text" => Text(slip.encode()) },
        )
    });
    let lists = value
        .air
        .iter()
        .map(|(n, lists)| (n.to_string(), Array(lists.iter().map(air).collect())));
    let ways = value.ways_back.iter().map(|(n, ways)| {
        let items = ways.iter().map(|back| {
            object! {
                "air" => air(&back.air), "leads_to" => Number(back.leads_to),
            }
        });
        (n.to_string(), Array(items.collect()))
    });
    object! {
        "app" => Text(value.app.clone()), "turn" => Number(value.key.turn.into()),
        "first" => Text(hex(&value.key.public)), "second" => Text(hex(&value.second)),
        "room" => Number(value.room), "new_to" => Text(value.new_to.clone()), "new_shares" => text(&value.new_shares),
        "new_rule" => text(&value.new_rule), "new_hours" => value.new_hours.as_ref().map_or(Null, text),
        "channels" => Object(value.channels.iter().map(|(name, c)| (name.clone(), channel(c))).collect()),
        "taken_back" => numbers(value.taken_back.iter().copied()),
        "expired_previews" => Array(value.expired_previews.iter().cloned().map(Text).collect()),
        "ended" => Object(value.ended.iter().map(|(name, until)| (name.clone(), Number(*until))).collect()),
        "slips" => Object(slips.collect()),
        "air" => Object(lists.collect()),
        "ways_back" => Object(ways.collect()),
    }
}

fn get<'a>(value: &'a Json, key: &str) -> Option<&'a Json> {
    match value {
        Object(fields) => fields.get(key),
        _ => None,
    }
}

fn get_text<'a>(value: &'a Json, key: &str) -> Option<&'a str> {
    match get(value, key)? {
        Text(text) => Some(text),
        _ => None,
    }
}

fn get_number(value: &Json, key: &str) -> Option<u64> {
    match get(value, key)? {
        Number(n) => Some(*n),
        _ => None,
    }
}

fn get_array<'a>(value: &'a Json, key: &str) -> Option<&'a [Json]> {
    match get(value, key)? {
        Array(items) => Some(items),
        _ => None,
    }
}

fn get_object<'a>(value: &'a Json, key: &str) -> Option<&'a BTreeMap<String, Json>> {
    match get(value, key)? {
        Object(fields) => Some(fields),
        _ => None,
    }
}

fn get_maybe<T>(
    value: &Json,
    key: &str,
    read: impl FnOnce(&Json) -> Option<T>,
) -> Option<Option<T>> {
    match get(value, key)? {
        Null => Some(None),
        it => Some(Some(read(it)?)),
    }
}

fn read_hours(value: &Json) -> Option<Hours> {
    match value {
        Text(text) => Hours::read(text, 0).ok()?,
        _ => None,
    }
}

fn read_air(value: &Json) -> Option<drip_release::Air> {
    Some(drip_release::Air {
        short_name: get_text(value, "short_name")?.into(),
        from: get_number(value, "from")?.try_into().ok()?,
        to: get_number(value, "to")?.try_into().ok()?,
        signed: Name::read(get_text(value, "signed")?)?,
    })
}

fn read_channel(value: &Json) -> Option<Channel> {
    let going = get_maybe(value, "going", |going| {
        Some(crate::Going {
            release: get_number(going, "release")?,
            share: get_number(going, "share")?.try_into().ok()?,
            since: get_number(going, "since")?,
            rule: Rule::read(get_text(going, "rule")?).ok()?,
            hours: get_maybe(going, "hours", read_hours)?,
            then: get_array(going, "then")?
                .iter()
                .map(|step| {
                    Some(crate::Step {
                        wait: get_number(step, "wait")?,
                        share: get_number(step, "share")?.try_into().ok()?,
                    })
                })
                .collect::<Option<_>>()?,
        })
    })?;
    let waiting = get_maybe(value, "waiting", |waiting| {
        Some(crate::Waiting {
            release: get_number(waiting, "release")?,
            at: get_number(waiting, "at")?,
            shares: crate::Shares::read(get_text(waiting, "shares")?).ok()?,
            rule: Rule::read(get_text(waiting, "rule")?).ok()?,
            hours: get_maybe(waiting, "hours", read_hours)?,
        })
    })?;
    Some(Channel {
        going,
        waiting,
        had: get_array(value, "had")?
            .iter()
            .map(|it| match it {
                Number(n) => Some(*n),
                _ => None,
            })
            .collect::<Option<_>>()?,
        stopped: get_array(value, "stopped")?
            .iter()
            .map(|it| match it {
                Number(n) => Some(*n),
                _ => None,
            })
            .collect::<Option<_>>()?,
        behind_since: get_maybe(value, "behind_since", |it| match it {
            Number(n) => Some(*n),
            _ => None,
        })?,
        back_from: get_maybe(value, "back_from", |it| match it {
            Number(n) => Some(*n),
            _ => None,
        })?,
        expires_at: get_maybe(value, "expires_at", |it| match it {
            Number(n) => Some(*n),
            _ => None,
        })?,
    })
}

/// Reads the state object that [`state`] writes, checking its slips still chain.
pub(crate) fn read_state(value: &Json) -> Option<State> {
    let app = get_text(value, "app")?;
    let mut state = State {
        app: app.into(),
        key: crate::Key {
            turn: get_number(value, "turn")?.try_into().ok()?,
            public: unhex(get_text(value, "first")?)?,
        },
        second: unhex(get_text(value, "second")?)?,
        signatures: BTreeMap::new(),
        slips: BTreeMap::new(),
        air: BTreeMap::new(),
        ways_back: BTreeMap::new(),
        taken_back: get_array(value, "taken_back")?
            .iter()
            .map(|it| match it {
                Number(n) => Some(*n),
                _ => None,
            })
            .collect::<Option<_>>()?,
        channels: get_object(value, "channels")?
            .iter()
            .map(|(name, c)| Some((name.clone(), read_channel(c)?)))
            .collect::<Option<_>>()?,
        expired_previews: get_array(value, "expired_previews")?
            .iter()
            .map(|it| match it {
                Text(s) => Some(s.clone()),
                _ => None,
            })
            .collect::<Option<_>>()?,
        ended: get_object(value, "ended")?
            .iter()
            .map(|(name, until)| match until {
                Number(n) => Some((name.clone(), *n)),
                _ => None,
            })
            .collect::<Option<_>>()?,
        new_to: get_text(value, "new_to")?.into(),
        new_shares: crate::Shares::read(get_text(value, "new_shares")?).ok()?,
        new_rule: Rule::read(get_text(value, "new_rule")?).ok()?,
        new_hours: get_maybe(value, "new_hours", read_hours)?,
        room: get_number(value, "room")?,
    };
    for (key, lists) in get_object(value, "air")? {
        state.air.insert(
            key.parse().ok()?,
            lists
                .as_array()?
                .iter()
                .map(read_air)
                .collect::<Option<_>>()?,
        );
    }
    for (key, ways) in get_object(value, "ways_back")? {
        state.ways_back.insert(
            key.parse().ok()?,
            ways.as_array()?
                .iter()
                .map(|back| {
                    Some(drip_release::AirBack {
                        air: read_air(get(back, "air")?)?,
                        leads_to: get_number(back, "leads_to")?,
                    })
                })
                .collect::<Option<_>>()?,
        );
    }
    for (key, entry) in get_object(value, "slips")? {
        let number: u64 = key.parse().ok()?;
        let slip = drip_release::Slip::decode(get_text(entry, "text")?.as_bytes())?;
        if slip.app != app || slip.number != number {
            return None;
        }
        let digest = Name::read(get_text(entry, "signed")?)?;
        let signature = unhex(get_text(entry, "signature")?)?;
        let mut signed = (signature.len() as u32).to_le_bytes().to_vec();
        signed.extend(&signature);
        signed.extend(get_text(entry, "text")?.as_bytes());
        if sha256(&signed) != digest {
            return None;
        }
        state.slips.insert(number, (digest, slip));
        state.signatures.insert(number, signature);
    }
    let mut after = None;
    for (digest, slip) in state.slips.values() {
        if slip.after != after {
            return None;
        }
        after = Some(*digest);
    }
    Some(state)
}

trait JsonArray {
    fn as_array(&self) -> Option<&[Json]>;
}
impl JsonArray for Json {
    fn as_array(&self) -> Option<&[Json]> {
        match self {
            Array(items) => Some(items),
            _ => None,
        }
    }
}

fn view(value: View) -> Json {
    match value {
        View::Apps(apps) => object! {"apps" => Array(apps.into_iter().map(Text).collect())},
        View::App {
            seen,
            now,
            published,
            state: app,
        } => object! {
            "seen" => Number(seen), "now" => Number(now), "published" => number(published), "state" => state(&app),
        },
        View::Channel {
            seen,
            now,
            published,
            channel: item,
            back,
        } => object! {
            "seen" => Number(seen), "now" => Number(now), "published" => number(published), "channel" => channel(&item), "back" => number(back),
        },
    }
}

fn receipt(done: std::result::Result<Receipt, Trouble>) -> Result<Answer> {
    let done = done?;
    json(object! {"seen" => Number(done.seen), "late" => Bool(done.late)})
}

// Take each field exactly once. Check that nothing remains before acting.
struct Fields(BTreeMap<String, Json>);
impl Fields {
    fn read(body: &[u8]) -> Result<Self> {
        match Json::read(body) {
            Some(Object(map)) => Ok(Self(map)),
            _ => Err(bad("Expected a JSON object with distinct fields")),
        }
    }
    fn string(&mut self, name: &str) -> Result<String> {
        match self.0.remove(name) {
            Some(Text(s)) => Ok(s),
            _ => Err(bad(format!("Expected text for {name}"))),
        }
    }
    fn number(&mut self, name: &str) -> Result<u64> {
        match self.0.remove(name) {
            Some(Number(n)) => Ok(n),
            _ => Err(bad(format!("Expected an unsigned integer for {name}"))),
        }
    }
    fn rollout(&mut self) -> Result<Rollout> {
        Rollout::decode(&self.string("rollout")?).ok_or_else(|| bad("Invalid rollout"))
    }
    fn command(&mut self) -> Result<Command> {
        Ok(match self.string("command")?.as_str() {
            "create" => Command::Create,
            "give" => Command::Give {
                release: self.number("release")?,
                rollout: self.rollout()?,
            },
            "share" => Command::Share(self.rollout()?),
            "defaults" => Command::Defaults(self.rollout()?),
            "stop" => Command::Stop,
            "revert" => Command::Revert(self.number("release")?),
            "cancel" => Command::Cancel,
            "preview" => Command::Preview(self.number("seconds")?),
            "expire" => Command::Expire,
            "advance" => Command::Advance,
            _ => return Err(bad("Unknown command")),
        })
    }
    fn end(self) -> Result<()> {
        if self.0.is_empty() {
            Ok(())
        } else {
            Err(bad("Unexpected field"))
        }
    }
}

fn part(kind: &str, hash: &str) -> Result<Part> {
    let name = Name::read(hash).ok_or_else(|| bad("Invalid part hash"))?;
    match kind {
        "file" => Ok(Part::File(name)),
        "paper" => Ok(Part::Paper(name)),
        _ => Err(bad("Expected file or paper")),
    }
}
fn parts(context: &Context<'_>, app: &str, mut fields: Fields) -> Result<Answer> {
    let missing = fields.0.contains_key("missing");
    let key = if missing { "missing" } else { "read" };
    let Some(Array(items)) = fields.0.remove(key) else {
        return Err(bad("Expected a read or missing array"));
    };
    fields.end()?;
    if items.len() > 64 {
        return Err(413.into());
    }
    let mut parts = Vec::new();
    for item in items {
        let Text(name) = item else {
            return Err(bad("Expected a part name"));
        };
        let (kind, hash) = name
            .split_once('/')
            .ok_or_else(|| bad("Expected a part kind and hash"))?;
        parts.push(part(kind, hash)?);
    }
    let mode = if missing { Batch::Missing } else { Batch::Read };
    let items = context.parts(app, mode, &parts)?;
    if missing {
        return json(
            object! {"missing" => Array(items.iter().map(|it| Bool(matches!(it, Item::Missing))).collect())},
        );
    }
    let lengths = Array(
        items
            .iter()
            .map(|it| match it {
                Item::Bytes(b) => Number(b.len() as u64),
                _ => Null,
            })
            .collect(),
    );
    let mut body = lengths.encode().ok_or(413u16)?;
    body.push(b'\n');
    for item in items {
        if let Item::Bytes(bytes) = item {
            body.extend(bytes)
        }
    }
    Ok(answer(200, BINARY, body))
}

pub fn serve(context: &Context<'_>, head: &Head, connection: &mut Connection) -> Answer {
    respond(context, head, connection).unwrap_or_else(Problem::reply)
}

fn respond(context: &Context<'_>, head: &Head, connection: &mut Connection) -> Result<Answer> {
    let path: Vec<_> = head.path.iter().skip(1).map(String::as_str).collect();
    let method = head.method.as_str();
    if head.delivery.is_some() && path.first() != Some(&"release") {
        return Err(bad("Drip-Delivery only applies to release"));
    }
    if let ["state", rest @ ..] = path.as_slice() {
        if !matches!(method, "GET" | "HEAD") {
            return Err(405.into());
        }
        connection.body(head, 0, BODY)?;
        let preview;
        let query = match rest {
            [] => Query::Apps,
            [app] => Query::App(app),
            [app, name] => Query::Channel(app, name),
            [app, "preview", slug] => {
                preview = format!("preview/{slug}");
                Query::Channel(app, &preview)
            }
            _ => return Err(404.into()),
        };
        return json(view(context.state(query)?));
    }
    let [operation, app, rest @ ..] = path.as_slice() else {
        return Err(404.into());
    };
    let (verb, action, kind, limit) = match *operation {
        "put" => (
            "PUT",
            Some(Action::Put),
            BINARY,
            drip_engine::release::MAX_FILE as usize,
        ),
        "release" => (
            "POST",
            Some(Action::Release),
            BINARY,
            drip_release::MAX_SLIP,
        ),
        "events" => ("POST", Some(Action::Events), JSON, json::INPUT),
        "parts" => ("POST", Some(Action::Parts), JSON, json::INPUT),
        "register" => ("POST", Some(Action::Register), JSON, json::INPUT),
        "change" => ("POST", None, JSON, json::INPUT),
        _ => return Err(404.into()),
    };
    if verb != method {
        return Err(405.into());
    }
    // The command determines the right for change.
    if let Some(action) = action {
        context.check(app, action)?
    }
    if head.content_type.as_deref() != Some(kind) {
        return Err(bad(format!("Expected Content-Type {kind}")));
    }
    let body = connection.body(head, limit, BODY)?;
    match (*operation, rest) {
        ("put", [kind, hash]) => {
            context.put(app, part(kind, hash)?, &body)?;
            json(object! {})
        }
        ("release", []) => Err(bad("Missing seen revision")),
        ("release", [seen]) => {
            let n = seen
                .parse::<u64>()
                .map_err(|_| bad("Invalid seen revision"))?;
            if n.to_string() != *seen {
                return Err(bad("Invalid seen revision"));
            }
            let how = if let Some(header) = &head.delivery {
                let mut fields = Fields::read(header.as_bytes())?;
                let how = if fields.0.contains_key("rollout") {
                    Delivery::With(fields.rollout()?)
                } else {
                    Delivery::Preview(fields.number("preview")?)
                };
                fields.end()?;
                how
            } else {
                Delivery::Default
            };
            receipt(context.release(app, n, &body, how))
        }
        ("parts", []) => parts(context, app, Fields::read(&body)?),
        ("events", []) => {
            let mut fields = Fields::read(&body)?;
            let has_after = fields.0.contains_key("after");
            let has_before = fields.0.contains_key("before");
            if has_after && has_before {
                return Err(bad("Expected either after or before, not both"));
            }
            if has_before {
                let before = match fields.0.remove("before") {
                    Some(Null) => None,
                    Some(Number(n)) => Some(n),
                    _ => return Err(bad("Expected an unsigned integer or null for before")),
                };
                let limit = fields
                    .number("limit")?
                    .try_into()
                    .map_err(|_| bad("Invalid limit"))?;
                fields.end()?;
                let page = context.changes(app, before, limit)?;
                let items = page.items.into_iter().map(change).collect();
                return json(object! { "next" => number(page.next), "items" => Array(items) });
            }
            let after = match fields.0.remove("after") {
                None | Some(Null) => None,
                Some(Text(s)) => Some(s),
                _ => return Err(bad("Expected a text position for after")),
            };
            let limit = fields
                .number("limit")?
                .try_into()
                .map_err(|_| bad("Invalid limit"))?;
            fields.end()?;
            let page = context.events(app, after.as_deref(), limit)?;
            let items = page.items.into_iter().map(event).collect();
            json(object! { "next" => Text(page.next), "items" => Array(items) })
        }
        ("register", []) => {
            let mut fields = Fields::read(&body)?;
            let turn = fields
                .number("turn")?
                .try_into()
                .map_err(|_| bad("Invalid key turn"))?;
            let public =
                unhex(&fields.string("first")?).ok_or_else(|| bad("Expected a hex first key"))?;
            let second =
                unhex(&fields.string("second")?).ok_or_else(|| bad("Expected a hex second key"))?;
            fields.end()?;
            receipt(context.register(app, Key { turn, public }, second))
        }
        ("change", []) => {
            let mut fields = Fields::read(&body)?;
            let seen = fields.number("seen")?;
            let channel = fields.string("channel")?;
            let reason = if fields.0.contains_key("reason") {
                fields.string("reason")?
            } else {
                String::new()
            };
            let try_it = match fields.0.remove("try") {
                None => false,
                Some(Bool(value)) => value,
                Some(_) => return Err(bad("Expected a boolean for try")),
            };
            let command = fields.command()?;
            fields.end()?;
            if try_it {
                let state = context.after(app, seen, &channel, command)?;
                let now = (context.keeper.now)();
                let published = context.keeper.published(app);
                return json(view(View::App {
                    seen,
                    now,
                    published,
                    state: Box::new(state),
                }));
            }
            receipt(context.change(app, seen, &channel, command, &reason))
        }
        _ => Err(404.into()),
    }
}
