//! A position names an immutable log prefix and, for a split page, an event inside its last entry.
use crate::{
    Action, Channel, Context, Trouble,
    state::{Book, Change, Entry},
};
use drip_engine::release::sha256;
use std::collections::BTreeMap;

/// What happened to a release or channel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Released,
    Created,
    Moved,
    Increased,
    Stopped,
    Reverted,
}

/// A committed effect. Deduplicate by `id`. The share is configured, never measured.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Event {
    pub id: String,
    pub app: String,
    pub seen: u64,
    pub at: u64,
    pub kind: Kind,
    pub channel: Option<String>,
    pub release: Option<u64>,
    pub share: Option<u8>,
    /// True even at 100% if only phones matching a rule are eligible.
    pub filtered: bool,
    pub by: String,
    pub reason: String,
}

/// Save `next` after handling all the items, including when this page is empty.
#[derive(Debug, PartialEq, Eq)]
pub struct Page {
    pub items: Vec<Event>,
    pub next: String,
}

/// What a change in the log did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChangeKind {
    Added,
    Released,
    Created,
    Gave,
    Shared,
    Defaults,
    Stopped,
    Reverted,
    Cancelled,
    Began,
    Stepped,
    Previewed,
    Expired,
    Forgot,
}

/// One committed change from the log.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChangeEntry {
    pub number: u64,
    pub at: u64,
    pub by: String,
    pub reason: String,
    pub channel: Option<String>,
    pub release: Option<u64>,
    pub kind: ChangeKind,
}

/// A page of changes, newest first. Pass `next` as `before` for the older page.
#[derive(Debug, PartialEq, Eq)]
pub struct ChangesPage {
    pub items: Vec<ChangeEntry>,
    pub next: Option<u64>,
}

fn invalid() -> Trouble {
    Trouble::Refused("Invalid event position or page size".into())
}

fn position(book: &Book, number: usize, offset: usize) -> String {
    let digest = sha256(book.texts()[number - 1].as_bytes());
    format!("{}/{number}/{digest}/{offset}", book.state.app)
}

fn read_position(book: &Book, text: &str) -> Option<(usize, usize)> {
    if text.len() > 320 {
        return None;
    }
    let mut words = text.split('/');
    let number = words.nth(1)?.parse::<usize>().ok()?;
    let offset = words.nth(1)?.parse::<usize>().ok()?;
    if number == 0 || number > book.texts().len() || (number == 1 && offset > 0) {
        return None;
    }
    (position(book, number, offset) == text).then_some((number, offset))
}

fn offer(channel: &Channel) -> (u64, u8, bool) {
    channel
        .going
        .as_ref()
        .map_or((channel.at(), 100, false), |it| {
            (it.release, it.share, !it.rule.is_empty())
        })
}

impl Context<'_> {
    /// Starts at the current head with `None`. Pass the saved position for up to 256 subsequent events.
    pub fn events(&self, app: &str, after: Option<&str>, limit: usize) -> Result<Page, Trouble> {
        self.check(app, Action::Events)?;
        if !(1..=256).contains(&limit) {
            return Err(invalid());
        }
        let book = self.keeper.book(app)?;
        let mut page = Page {
            items: Vec::new(),
            next: position(&book, book.texts().len(), 0),
        };
        let Some(after) = after else { return Ok(page) };
        let (number, offset) = if after.is_empty() {
            (1, 0)
        } else {
            read_position(&book, after).ok_or_else(invalid)?
        };
        let start = if offset == 0 { number + 1 } else { number };
        if start > book.texts().len() {
            return Ok(page);
        }
        // Replay with the logged times. The first entry only registers the app.
        let mut state = Book::new(&book.texts()[0]).ok_or_else(invalid)?.state;
        for entry in book.entries().skip(1) {
            let index = entry.number as usize;
            if index < start {
                state
                    .apply(&entry.change, entry.at)
                    .map_err(Trouble::Damaged)?;
                continue;
            }
            let before: BTreeMap<_, _> = state
                .channels
                .iter()
                .map(|(name, it)| (name.clone(), offer(it)))
                .collect();
            state
                .apply(&entry.change, entry.at)
                .map_err(Trouble::Damaged)?;
            let effects = effects(&entry, &before, &state);
            let skip = if index == number { offset } else { 0 };
            if skip > 0 && skip >= effects.len() {
                return Err(invalid());
            }
            for (at, mut event) in effects.into_iter().enumerate().skip(skip) {
                if !self.sees(event.channel.as_deref()) {
                    continue;
                }
                if page.items.len() == limit {
                    page.next = if at == 0 {
                        position(&book, index - 1, 0)
                    } else {
                        position(&book, index, at)
                    };
                    return Ok(page);
                }
                event.id = position(&book, index, at + 1);
                page.items.push(event);
            }
        }
        Ok(page)
    }
    /// Reads committed changes newest first, at most 256, within the caller's channels.
    /// `before` is a change number to stop before; `None` starts at the newest one.
    pub fn changes(
        &self,
        app: &str,
        before: Option<u64>,
        limit: usize,
    ) -> Result<ChangesPage, Trouble> {
        self.check(app, Action::Events)?;
        if !(1..=256).contains(&limit) {
            return Err(invalid());
        }
        let book = self.keeper.book(app)?;
        let newest = book.count();
        let upper = match before {
            None => newest.saturating_add(1),
            Some(0) => return Err(invalid()),
            Some(number) if number > newest.saturating_add(1) => return Err(invalid()),
            Some(number) => number,
        };
        let mut state: Option<crate::State> = None;
        let mut all = Vec::with_capacity(book.count() as usize);
        for entry in book.entries() {
            let change = &entry.change;
            let before_waiting = match change {
                Change::Cancel(name) | Change::Begin(name) => state
                    .as_ref()
                    .and_then(|it| it.channels.get(name))
                    .and_then(|it| it.waiting.as_ref())
                    .map(|it| it.release),
                _ => None,
            };
            let before_newest = match change {
                Change::Share { channel, .. } | Change::Stop(channel) | Change::Step(channel) => {
                    state
                        .as_ref()
                        .and_then(|it| it.channels.get(channel))
                        .and_then(|it| some(it.newest()))
                }
                _ => None,
            };
            match change {
                Change::App { app, key, second } if state.is_none() => {
                    state = Some(crate::State::new(app, key, second));
                }
                _ => {
                    if let Some(current) = state.as_mut() {
                        current.apply(change, entry.at).map_err(Trouble::Damaged)?;
                    }
                }
            }
            let after = state.as_ref();
            let channel = |name: &str| Some(name.to_string());
            let (kind, channel, release) = match change {
                Change::App { .. } => (ChangeKind::Added, None, None),
                Change::Release(_) => (
                    ChangeKind::Released,
                    None,
                    after.and_then(|it| it.slips.keys().next_back().copied()),
                ),
                Change::Channel(name) => (ChangeKind::Created, channel(name), None),
                Change::Give {
                    channel: name,
                    release,
                    ..
                } => (ChangeKind::Gave, channel(name), Some(*release)),
                Change::Share { channel: name, .. } => {
                    (ChangeKind::Shared, channel(name), before_newest)
                }
                Change::Stop(name) => (ChangeKind::Stopped, channel(name), before_newest),
                Change::Revert {
                    channel: name,
                    release,
                } => (ChangeKind::Reverted, channel(name), Some(*release)),
                Change::Cancel(name) => (ChangeKind::Cancelled, channel(name), before_waiting),
                Change::Begin(name) => (
                    ChangeKind::Began,
                    channel(name),
                    before_waiting.or_else(|| {
                        after
                            .and_then(|it| it.channels.get(name))
                            .and_then(|it| some(it.newest()))
                    }),
                ),
                Change::Step(name) => (
                    ChangeKind::Stepped,
                    channel(name),
                    before_newest.or_else(|| {
                        after
                            .and_then(|it| it.channels.get(name))
                            .and_then(|it| some(it.newest()))
                    }),
                ),
                Change::New { channel: name, .. } => (ChangeKind::Defaults, channel(name), None),
                Change::Preview { channel: name, .. } => {
                    (ChangeKind::Previewed, channel(name), None)
                }
                Change::Expire(name) => (ChangeKind::Expired, channel(name), None),
                Change::Forget(name) => (ChangeKind::Forgot, channel(name), None),
            };
            all.push(ChangeEntry {
                number: entry.number,
                at: entry.at,
                by: entry.by.clone(),
                reason: entry.reason.clone(),
                channel,
                release,
                kind,
            });
        }
        let mut items = Vec::new();
        let mut next = None;
        for item in all.into_iter().rev() {
            if item.number >= upper {
                continue;
            }
            if !self.sees(item.channel.as_deref()) {
                continue;
            }
            if items.len() == limit {
                break;
            }
            items.push(item);
            if items.len() == limit {
                // There may be older visible entries after hidden ones.
                next = items.last().map(|it| it.number).filter(|n| *n > 1);
            }
        }
        if items.len() < limit {
            next = None;
        }
        Ok(ChangesPage { items, next })
    }
}

fn some(number: u64) -> Option<u64> {
    (number != 0).then_some(number)
}

fn effects(
    entry: &Entry,
    before: &BTreeMap<String, (u64, u8, bool)>,
    state: &crate::State,
) -> Vec<Event> {
    let mut events = Vec::new();
    let mut push = |kind, channel: Option<&String>, release, share, filtered| {
        events.push(Event {
            id: String::new(),
            app: state.app.clone(),
            seen: entry.number,
            at: entry.at,
            kind,
            channel: channel.cloned(),
            release,
            share,
            filtered,
            by: entry.by.clone(),
            reason: entry.reason.clone(),
        })
    };
    match &entry.change {
        Change::Release(_) => push(
            Kind::Released,
            None,
            state.slips.keys().next_back().copied(),
            None,
            false,
        ),
        Change::Stop(name) => push(Kind::Stopped, Some(name), Some(before[name].0), None, false),
        Change::Revert { channel, release } => {
            push(Kind::Reverted, Some(channel), Some(*release), None, false)
        }
        _ => {}
    }
    for (name, channel) in &state.channels {
        let (release, share, filtered) = offer(channel);
        let old = before.get(name);
        if old.is_none() {
            push(Kind::Created, Some(name), None, None, false)
        }
        if release == 0 || matches!(entry.change, Change::Stop(_) | Change::Revert { .. }) {
            continue;
        }
        let kind = match old {
            Some(&(previous, was, _)) if previous == release => {
                if share <= was {
                    continue;
                }
                Kind::Increased
            }
            _ => Kind::Moved,
        };
        push(kind, Some(name), Some(release), Some(share), filtered)
    }
    events
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Hours, Rollout, Shares};
    #[test]
    fn every_reader_handles_random_bytes_and_cut_input() {
        let first = Entry {
            number: 1,
            after: None,
            at: 0,
            by: "Ann".into(),
            reason: String::new(),
            change: Change::App {
                app: "in.example".into(),
                key: crate::Key {
                    turn: 0,
                    public: vec![1; 91],
                },
                second: vec![2; 91],
            },
        }
        .encode();
        let book = Book::new(&first).unwrap();
        let cursor = position(&book, 1, 0);
        let bytes = book.bytes();
        let read = |bytes: &[u8]| {
            if let Some(book) = Book::read(bytes) {
                assert_eq!(book.bytes(), bytes)
            }
            let text = String::from_utf8_lossy(bytes);
            if let Some(entry) = Entry::decode(&text) {
                assert_eq!(entry.encode(), text)
            }
            if let Some(change) = Change::decode(&text) {
                assert_eq!(change.encode(), text)
            }
            if let Some(rollout) = Rollout::decode(&text) {
                assert_eq!(rollout.encode(), text)
            }
            if let Some(hours) = Hours::decode(&text) {
                assert_eq!(hours.to_string(), text)
            }
            let _ = Shares::read(&text);
            let _ = Hours::read(&text, 0);
            if let Some((number, offset)) = read_position(&book, &text) {
                assert_eq!(position(&book, number, offset), text)
            }
        };
        for sample in [
            &bytes[..],
            first.as_bytes(),
            cursor.as_bytes(),
            b"share main 20 | steps mon-fri 9-17 UTC\n",
            b"10, 100 after 2d",
            b"mon-fri 9-17 UTC",
        ] {
            for end in 0..sample.len() {
                read(&sample[..end])
            }
            for seed in 0..2000 {
                read(&drip_fuzz::damage(sample, seed))
            }
        }
        let mut random = drip_fuzz::Rng::new(17);
        for _ in 0..5000 {
            let bytes: Vec<_> = (0..random.below(512))
                .map(|_| random.bits() as u8)
                .collect();
            read(&bytes)
        }
        assert!(Book::read(&bytes["drip state 1\n".len()..]).is_none());
        assert!(Entry::decode(&first["drip log 1\n".len()..]).is_none());
    }
}
