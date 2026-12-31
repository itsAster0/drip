//! Makes room for `saved` values: what is in the cache leaves the phone, first what nobody used for longest. `docs/saved.md#limits` has
//! the rules.
//!
//! An answer is all that a source keeps in one scope: its value, and the states with its name and a word after that, such as
//! `app.courses updated`. They go together. It's known by the start of the key of its value. A plain `saved(in: .cache)` counts as one
//! too, with only the word `used`.

use super::sources::Sources;
use super::store::{Store, put};
use crate::saved::{self, Bytes, Changes, Saved};
use drip_code::Place;
use std::cmp::Reverse;
use std::collections::{BTreeSet, BinaryHeap};

/// When a screen last showed it, or when a plain `saved` was last set. Only the engine reads this one, so it has no shape: it's milliseconds since 1970.
const USED: &str = " used";
/// An event set something in the answer and wasn't over when this was written. It's empty.
const UNSURE: &str = " unsure";
const STATES: [&str; 5] = ["", " updated", " old", USED, UNSURE];
/// An answer that was used again so soon isn't written again for that.
const DAY: i64 = 24 * 60 * 60 * 1000;
/// So many keys are looked at in one step of an idle phone, which takes about a millisecond.
const STEP: usize = 500;

/// An answer, and when it was used last.
type Leaves = Reverse<(i64, Vec<u8>)>;

#[derive(Default)]
pub struct Room {
    /// What can leave from `.cache`, by the time when it was used, the oldest first.
    leaving: BinaryHeap<Leaves>,
    /// The last key of a `.cache` search that goes on.
    search: Option<Vec<u8>>,
    /// How many bytes the cache took when the last search began. Another one would find the same.
    searched_at: Option<usize>,
    /// What can leave from `.device` (fetched source answers only), oldest unused first.
    device_leaving: BinaryHeap<Leaves>,
    /// The last key of a `.device` search that goes on.
    device_search: Option<Vec<u8>>,
    /// How many bytes `.device` took when the last `.device` search began.
    device_searched_at: Option<usize>,
    /// Names of `saved` values to remove, and the last key that was looked at.
    gone: Option<(BTreeSet<String>, Vec<u8>)>,
    /// The last key that was looked at for a value that is private now and isn't sealed.
    plain: Option<Vec<u8>>,
    /// Incremental sweep moving closed-scope `saved source` answers between `.cache` and `.device`.
    moving: Option<(Place, Vec<u8>)>,
    /// Incremental sweep removing orphan `.device` source answers from removed sources.
    orphans: Option<Vec<u8>>,
    /// The scope and state of each plain `saved` in the cache that a screen shows, in order.
    shown: Vec<(u64, u32)>,
}

enum Step {
    /// So many bytes are free without this answer.
    Free(usize, Vec<u8>),
    /// It's still looking.
    Looks,
    Nothing,
}

/// The parts of a key: what is before the name of the `saved`, the name, and where that ends.
fn name_in(key: &[u8]) -> Option<(usize, &[u8], usize)> {
    let parts = parts_of(key)?;
    Some((parts.before, parts.name, parts.end))
}

pub(super) struct Parts<'a> {
    pub scopes: Vec<Scope<'a>>,
    pub(super) before: usize,
    pub name: &'a [u8],
    end: usize,
}

/// One of the scopes around a `saved`, from the outermost.
pub(super) struct Scope<'a> {
    pub name: &'a [u8],
    /// The bytes of its key, and the kind of each part.
    pub key: &'a [u8],
    kinds: Vec<u8>,
}

fn number(key: &[u8], at: &mut usize) -> Option<usize> {
    let end = at.checked_add(4)?;
    let bytes = key.get(*at..end)?;
    *at = end;
    Some(u32::from_le_bytes(bytes.try_into().ok()?) as usize)
}

/// The scopes at the start of a key, and where they end.
pub(super) fn scopes_in(key: &[u8]) -> Option<(Vec<Scope<'_>>, usize)> {
    let mut at = 0;
    let mut scopes = vec![];
    while key.get(at) == Some(&1) {
        at = at.checked_add(1)?;
        let size = number(key, &mut at)?;
        let end = at.checked_add(size)?;
        let name = key.get(at..end)?;
        at = end;
        let start = at;
        let mut kinds = vec![];
        for _ in 0..number(key, &mut at)? {
            let kind = *key.get(at)?;
            kinds.push(kind);
            at = at.checked_add(1)?;
            let step = match kind {
                0 => 8,
                1 => 1,
                _ => number(key, &mut at)?,
            };
            at = at.checked_add(step)?;
        }
        let key = key.get(start..at)?;
        scopes.push(Scope { name, key, kinds });
    }
    Some((scopes, at))
}

pub(super) fn parts_of(key: &[u8]) -> Option<Parts<'_>> {
    let (scopes, before) = scopes_in(key)?;
    let mut at = before.checked_add(1)?;
    let size = number(key, &mut at)?;
    let end = at.checked_add(size)?;
    let name = key.get(at..end)?;
    Some(Parts {
        scopes,
        before,
        name,
        end,
    })
}

/// For tests, between two starts of an app: what is saved as `mark`, a name, a space and more gets only that name, as an older release
/// would have saved it. It replaces what is there.
pub fn take_older(saved: &mut Saved, mark: &str) -> Result<(), saved::Error> {
    let mut changes = Changes::new();
    for (key, bytes) in saved.under(&[]) {
        let Some((before, name, end)) = name_in(key) else {
            continue;
        };
        let Some(name) = name.strip_prefix(mark.as_bytes()) else {
            continue;
        };
        let start = key_of(&key[..before], value_of(name));
        for (old, _) in saved.under(&start) {
            changes.entry(old.clone()).or_insert(None);
        }
        let value = saved::Value {
            bytes: bytes.clone(),
            place: Place::Files,
            private: saved.is_private(key),
        };
        changes.insert([&*start, &key[end..]].concat().into(), Some(value));
        changes.insert(key.clone(), None);
    }
    saved.write(changes, false)
}

/// The name of a `saved` as the list of a release has it, such as `app.pins in app.Account(text)`. All states of a source have the same.
fn whole_name(parts: &Parts) -> String {
    let text = String::from_utf8_lossy;
    let mut name = text(value_of(parts.name)).into_owned();
    for scope in parts.scopes.iter().rev() {
        let kinds = scope
            .kinds
            .iter()
            .map(|kind| ["int", "bool"].get(usize::from(*kind)).unwrap_or(&"text"));
        let kinds: Vec<&str> = kinds.copied().collect();
        name += &format!(" in {}({})", text(scope.name), kinds.join(", "));
    }
    name
}

/// The name of the `saved` that an entry belongs to, as the list of a release has it, and where the start of all its entries ends. `None` for a state
/// of a source, and for bytes that aren't a key.
pub(crate) fn name_in_list(key: &[u8]) -> Option<(String, usize)> {
    let parts = parts_of(key)?;
    let is_value = value_of(parts.name) == parts.name;
    is_value.then(|| (whole_name(&parts), parts.end))
}

/// The name of the value of the source that a state belongs to.
pub(super) fn value_of(name: &[u8]) -> &[u8] {
    name.split(|&byte| byte == b' ').next().unwrap_or(name)
}

/// Whether `name` is a source metadata state (` updated`, ` old`, ` used`, ` unsure`), not a value or ` last`.
pub(super) fn is_source_meta(name: &[u8]) -> bool {
    let base = value_of(name);
    matches!(
        &name[base.len()..],
        b" updated" | b" old" | b" used" | b" unsure"
    )
}

/// The end of all keys that start with this, which is that of a `saved`. Its records have four bytes more.
fn end_of(key: &[u8]) -> Vec<u8> {
    [key, &[u8::MAX; 4]].concat()
}

/// The start of the keys of a `saved` with this name.
pub(super) fn key_of(before: &[u8], name: &[u8]) -> Vec<u8> {
    let mut key = before.to_vec();
    key.push(0);
    put(&mut key, name);
    key
}

/// The starts of the keys of all that belongs to an answer.
fn all_of(answer: &[u8]) -> [Bytes; 5] {
    STATES.map(|state| state_of(answer, state))
}

/// The key of a state that belongs to an answer.
pub(super) fn state_of(answer: &[u8], state: &str) -> Bytes {
    let (before, name, _) = name_in(answer).expect("it was made from one");
    key_of(&answer[..before], &[name, state.as_bytes()].concat()).into()
}

pub(super) fn unsure(answer: &[u8]) -> Bytes {
    state_of(answer, UNSURE)
}

pub(super) fn time_of_use(answer: &[u8]) -> Bytes {
    state_of(answer, USED)
}

/// The last time that the user had something of an answer: when it came or was set, or when a screen showed it.
fn used(saved: &Saved, answer: &[u8]) -> i64 {
    let [updated, used] = [" updated", USED].map(|state| state_of(answer, state));
    let time = |bytes: &[u8]| bytes.last_chunk().map(|it| i64::from_le_bytes(*it));
    // A `time?` that is there ends with the time. Without one, the byte before that isn't 1.
    let there = |bytes: &&[u8]| bytes.iter().nth_back(8) == Some(&1);
    let updated = saved.get(&updated).filter(there).and_then(time);
    updated.max(saved.get(&used).and_then(time)).unwrap_or(0)
}

impl Room {
    /// From now on `seal_all` goes through the files.
    pub fn look_for_plain(&mut self) {
        self.plain = Some(vec![]);
    }

    /// From now on `move_closed` moves closed-scope `saved source` answers between `.cache` and `.device`.
    pub fn look_for_moves(&mut self) {
        self.moving = Some((Place::Cache, vec![]));
    }

    /// From now on `drop_orphan_device` removes `.device` source answers whose source is gone.
    pub fn look_for_orphans(&mut self) {
        self.orphans = Some(vec![]);
    }
}

impl Store {
    /// A screen shows this answer now, or did until now.
    pub fn uses(&mut self, answer: &[u8], now: i64) {
        self.room.searched_at = None;
        self.room.device_searched_at = None;
        if let Some((_, place)) = self.saved.find(answer)
            && (place == Place::Cache
                || place == Place::Device && self.is_device_answer_key(answer, None))
        {
            self.used_now(answer, place, now);
        }
    }

    /// The open screens show these plain `saved` in the cache and no others.
    pub fn shows(&mut self, all: Vec<(u64, u32)>, now: i64) {
        let was = std::mem::replace(&mut self.room.shown, all);
        let is = &self.room.shown;
        let ended = was.iter().filter(|it| !is.contains(it));
        let began = is.iter().filter(|it| !was.contains(it));
        let changed: Vec<(u64, u32)> = ended.chain(began).copied().collect();
        for (scope, state) in changed {
            if let Some(answer) = self.answer(scope, state) {
                self.uses(&answer, now);
            }
        }
    }

    /// Those, as keys.
    pub fn shown(&self) -> impl Iterator<Item = Vec<u8>> {
        let all = self.room.shown.iter();
        all.filter_map(|&(scope, state)| self.answer(scope, state))
    }

    pub(super) fn used_now(&mut self, answer: &[u8], place: Place, now: i64) {
        if now.saturating_sub(used(&self.saved, answer)) >= DAY {
            let key = state_of(answer, USED);
            let bytes = now.to_le_bytes().as_slice().into();
            self.changes.insert(
                key,
                Some(crate::saved::Value {
                    bytes,
                    place,
                    private: false,
                }),
            );
        }
    }

    pub(super) fn device_evictable_if_needed(&self, changes: &Changes) -> (usize, usize) {
        if !self.saved.near_most(changes) {
            return (0, 0);
        }
        if self.saved.device_size() == 0
            && !changes
                .values()
                .any(|v| v.as_ref().is_some_and(|v| v.place == Place::Device))
        {
            return (0, 0);
        }
        self.saved
            .device_evictable_bytes(changes, |key| self.is_device_answer_key(key, Some(changes)))
    }

    pub(super) fn over(&self, changes: &Changes) -> usize {
        let dev = self.device_evictable_if_needed(changes);
        self.saved.over_with(changes, dev)
    }

    /// From now on `drop_gone` removes the values with these names.
    pub fn remove_gone(&mut self, names: BTreeSet<String>) {
        self.room.gone = Some((names, vec![])).filter(|it| !it.0.is_empty());
    }

    /// Does a bit of that, and says whether there is more to do.
    pub fn drop_gone(&mut self) -> bool {
        let Some((names, mut after)) = self.room.gone.take() else {
            return false;
        };
        let mut changes = Changes::new();
        let mut more = true;
        for _ in 0..STEP {
            let Some(key) = self.saved.next(&after) else {
                more = false;
                break;
            };
            let Some(parts) = parts_of(key) else {
                after = key.to_vec();
                continue;
            };
            let start = &key[..parts.end];
            // A value that has another name now may go once it's there under that one. The others wait until their scope opens.
            let may_go = || {
                let now = self.now(&parts);
                now.is_none_or(|now| {
                    now != key_of(&key[..parts.before], value_of(parts.name))
                        && self.saved.get(&now).is_some()
                })
            };
            if names.contains(&whole_name(&parts)) && may_go() {
                changes.extend(self.saved.keys(start).map(|key| (key.clone(), None)));
            }
            after = end_of(start);
        }
        if more {
            self.room.gone = Some((names, after));
        }
        if changes.is_empty() {
            return more;
        }
        // It only removes, so no limit is in the way.
        self.saved.write(changes, false).is_ok() && more
    }

    /// Seals what is private in this release and wasn't in the one that wrote it. A scope does that when it opens, but one that is closed can
    /// stay so for ever, such as an account that the user has left. Nor does it look at each name from before. Does a bit of it, and says
    /// whether there is more to do.
    pub fn seal_all(&mut self) -> bool {
        let Some(mut after) = self.room.plain.take() else {
            return false;
        };
        let mut changes = Changes::new();
        for _ in 0..STEP {
            let Some(key) = self.saved.next(&after) else {
                break;
            };
            let Some(parts) = parts_of(key) else {
                after = key.to_vec();
                continue;
            };
            let start = &key[..parts.end];
            if self.hides(&parts) {
                self.as_it_is(start, None, true, &mut changes);
            }
            after = end_of(start);
        }
        let more = self.saved.next(&after).is_some();
        if more {
            self.room.plain = Some(after);
        }
        self.saved.move_as_it_is(changes);
        more
    }

    /// Moves closed-scope `saved source` answers between `.cache` and `.device` when a release changed their place.
    /// Skipped while a new release is held. Leaves `Place::Files` (user edits) and `was` old names untouched.
    pub fn move_closed(&mut self) -> bool {
        if self.saved.is_held() {
            return false;
        }
        let Some((place, mut after)) = self.room.moving.take() else {
            return false;
        };
        let mut changes = Changes::new();
        let mut done_place = false;
        for _ in 0..STEP {
            let Some(key) = self.saved.next_in(place, &after) else {
                done_place = true;
                break;
            };
            let Some(parts) = parts_of(key) else {
                after = key.to_vec();
                continue;
            };
            let start = &key[..parts.end];
            if let Some((target, private)) = self.current_source(&parts)
                && target != place
            {
                let is_value = parts.name.len() == value_of(parts.name).len();
                self.as_it_is(start, Some(target), is_value && private, &mut changes);
            }
            after = end_of(start);
        }
        let more = if !done_place && self.saved.next_in(place, &after).is_some() {
            self.room.moving = Some((place, after));
            true
        } else if place == Place::Cache && self.saved.device_size() > 0 {
            self.room.moving = Some((Place::Device, vec![]));
            true
        } else {
            false
        };
        self.saved.move_as_it_is(changes);
        more
    }

    /// Removes `.device` source answers whose source was removed by an update (and not named by any `was`).
    /// Skipped while a new release is held. Never touches plain `saved(in: .device)` values.
    pub fn drop_orphan_device(&mut self) -> bool {
        if self.saved.is_held() {
            return false;
        }
        let Some(mut after) = self.room.orphans.take() else {
            return false;
        };
        let mut changes = Changes::new();
        let mut more = true;
        for _ in 0..STEP {
            let Some(key) = self.saved.next_in(Place::Device, &after) else {
                more = false;
                break;
            };
            let Some(parts) = parts_of(key) else {
                after = key.to_vec();
                continue;
            };
            let start = &key[..parts.end];
            let base = value_of(parts.name);
            let answer = key_of(&key[..parts.before], base);
            if self.has_device_source_sibling(&answer, None) {
                match self.state_kind_for(&parts) {
                    None => {
                        for k in all_of(&answer) {
                            self.saved.remove_in(Place::Device, &k, &mut changes);
                        }
                    }
                    Some(false) => {
                        // Became a plain `saved(in: .device)`: drop only leftover source metadata keys.
                        for suffix in [" updated", " old", USED] {
                            let meta = state_of(&answer, suffix);
                            self.saved.remove_in(Place::Device, &meta, &mut changes);
                        }
                    }
                    Some(true) => {}
                }
            }
            after = end_of(start);
        }
        if more {
            self.room.orphans = Some(after);
        }
        if changes.is_empty() {
            return more;
        }
        self.saved.write(changes, false).is_ok() && more
    }

    /// Does a bit of the work once the limit is near: looks at some answers, or removes the one that wasn't used for longest
    /// (`.cache` first, then `.device` source answers). Says whether there may be more to do.
    pub fn make_room(&mut self, sources: &Sources) -> bool {
        let near = self.saved.trim_at();
        if self.saved.size() < near {
            return false;
        }
        let shown = sources.shown(self);
        let mut changes = Changes::new();
        let mut passed = vec![];
        let step = self.step_place(Place::Cache, &mut changes, &shown, &mut passed);
        self.room.leaving.extend(passed);
        match step {
            Step::Free(_, answer) => {
                self.lose_all(&answer);
                return self.saved.write(changes, false).is_ok();
            }
            Step::Looks => return true,
            Step::Nothing => {}
        }
        if self.saved.device_size() == 0 {
            return false;
        }
        let mut passed = vec![];
        let step = self.step_place(Place::Device, &mut changes, &shown, &mut passed);
        self.room.device_leaving.extend(passed);
        match step {
            Step::Free(_, answer) => {
                self.lose_all(&answer);
                self.saved.write(changes, false).is_ok()
            }
            Step::Looks => true,
            Step::Nothing => false,
        }
    }

    /// Adds the removal of answers to these changes, until all of it fits (`.cache` first, then `.device` source answers).
    /// When it can't, nothing leaves.
    pub fn fit(&mut self, changes: &mut Changes, shown: &[Vec<u8>]) {
        let mut over = self.over(changes);
        if over > self.saved.cache_size() + self.saved.device_size() {
            return;
        }
        let mut with = changes.clone();
        let (mut passed_cache, mut passed_device) = (vec![], vec![]);
        let mut left: Vec<(Place, Vec<u8>)> = vec![];
        for place in [Place::Cache, Place::Device] {
            if place == Place::Device && self.saved.device_size() == 0 {
                break;
            }
            let passed = if place == Place::Cache {
                &mut passed_cache
            } else {
                &mut passed_device
            };
            while over > 0 {
                match self.step_place(place, &mut with, shown, passed) {
                    Step::Free(size, answer) => {
                        over = over.saturating_sub(size);
                        left.push((place, answer));
                    }
                    Step::Looks => {}
                    Step::Nothing => break,
                }
            }
        }
        self.room.leaving.extend(passed_cache);
        self.room.device_leaving.extend(passed_device);
        if over == 0 {
            for (_, answer) in left {
                self.lose_all(&answer);
            }
            *changes = with;
        } else {
            // They are still there, and the next event may need less.
            for (place, answer) in left {
                let item = Reverse((used(&self.saved, &answer), answer));
                if place == Place::Cache {
                    self.room.leaving.push(item);
                } else {
                    self.room.device_leaving.push(item);
                }
            }
        }
    }

    /// The app writes all of this answer anew when it changes it.
    fn lose_all(&mut self, answer: &[u8]) {
        for key in all_of(answer) {
            self.lose(&key);
        }
    }

    /// Looks at some answers in `place`, or adds the removal of one. Not one that is shown or changes just now: those go to `passed`,
    /// because they can leave later. What the user set (`Place::Files`) and plain `saved(in: .device)` values aren't among them at all.
    fn step_place(
        &mut self,
        place: Place,
        changes: &mut Changes,
        shown: &[Vec<u8>],
        passed: &mut Vec<Leaves>,
    ) -> Step {
        let search = if place == Place::Cache {
            self.room.search.take()
        } else {
            self.room.device_search.take()
        };
        if let Some(after) = search {
            let next = self.look_in(place, after);
            if place == Place::Cache {
                self.room.search = next;
            } else {
                self.room.device_search = next;
            }
            return Step::Looks;
        }
        loop {
            let next = if place == Place::Cache {
                self.room.leaving.pop()
            } else {
                self.room.device_leaving.pop()
            };
            let Some(Reverse((time, answer))) = next else {
                break;
            };
            let all = all_of(&answer);
            let changes_now = |key: &Bytes| super::store::under(changes, key).next().is_some();
            // It was found a while ago, and somebody used it since.
            let now = used(&self.saved, &answer);
            if now != time {
                let item = Reverse((now, answer));
                if place == Place::Cache {
                    self.room.leaving.push(item);
                } else {
                    self.room.device_leaving.push(item);
                }
                continue;
            }
            if place == Place::Device && !self.is_device_answer_key(&answer, None) {
                continue;
            }
            if shown.contains(&answer) || all.iter().any(changes_now) {
                passed.push(Reverse((time, answer)));
                continue;
            }
            let mut free = 0;
            for key in &all {
                free += self.saved.remove_in(place, key, changes);
            }
            if free > 0 {
                return Step::Free(free, answer);
            }
        }
        let size = Some(if place == Place::Cache {
            self.saved.cache_size()
        } else {
            self.saved.device_size()
        });
        let searched_at = if place == Place::Cache {
            &mut self.room.searched_at
        } else {
            &mut self.room.device_searched_at
        };
        if *searched_at == size {
            return Step::Nothing;
        }
        *searched_at = size;
        // The search finds them again.
        passed.clear();
        if place == Place::Cache {
            self.room.search = Some(vec![]);
        } else {
            self.room.device_search = Some(vec![]);
        }
        Step::Looks
    }

    /// Finds the next evictable answers in `place`, and gives where to go on. This steps over the records in them.
    fn look_in(&mut self, place: Place, mut after: Vec<u8>) -> Option<Vec<u8>> {
        for _ in 0..STEP {
            let key = self.saved.next_in(place, &after)?;
            let Some((before, name, end)) = name_in(key) else {
                after = key.to_vec();
                continue;
            };
            let value = value_of(name);
            let answer = key_of(&key[..before], value);
            let in_place = matches!(self.saved.find(&answer), Some((_, p)) if p == place);
            let eligible = place == Place::Cache || self.is_device_answer_key(&answer, None);
            // Each answer once. Without its value the rest of it goes too.
            if eligible && (value.len() == name.len() || !in_place) {
                let item = Reverse((used(&self.saved, &answer), answer));
                if place == Place::Cache {
                    self.room.leaving.push(item);
                } else {
                    self.room.device_leaving.push(item);
                }
            }
            after = end_of(&key[..end]);
        }
        Some(after)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::saved::{Folders, MAX_STORE, ToyVault, Value};
    use std::time::Instant;

    /// A store with answers of a source with an Int as its input. Each has a value of this size and came later than the one before.
    fn full(folder: &std::path::Path, count: i64, records: u32, size: usize) -> Store {
        let folders = Folders::one(folder);
        let mut saved = Saved::open(&folders, ToyVault::default()).unwrap();
        for answer in 0..count {
            let mut before = vec![1];
            put(&mut before, b"app.feed");
            before.extend([1, 0, 0, 0, 0]);
            before.extend(answer.to_le_bytes());
            let mut changes = Changes::new();
            let mut add = |key: Vec<u8>, bytes: &[u8]| {
                let value = Value {
                    bytes: bytes.into(),
                    place: Place::Cache,
                    private: false,
                };
                changes.insert(key.into(), Some(value));
            };
            let value = key_of(&before, b"app.feed");
            for record in 1..=records {
                add([&value[..], &record.to_be_bytes()].concat(), &vec![7; size]);
            }
            add(value, b"itself");
            add(
                key_of(&before, b"app.feed updated"),
                &[&[1][..], &answer.to_le_bytes()].concat(),
            );
            add(key_of(&before, b"app.feed old"), &[0]);
            saved.write(changes, false).unwrap();
        }
        Store::new(saved)
    }

    /// The parts of a key as the store makes it, and nothing for bytes that are no key.
    #[test]
    fn a_name_is_found_in_a_key() {
        let mut key = vec![1];
        put(&mut key, b"app.Account");
        key.extend([3, 0, 0, 0, 1, 1, 0, 9, 9, 9, 9, 9, 9, 9, 9, 2]);
        put(&mut key, "Zoë".as_bytes());
        let before = key.len();
        let key = key_of(&key, b"app.pins");
        assert_eq!(name_in(&key), Some((before, &b"app.pins"[..], key.len())));
        for end in 0..key.len() {
            assert_eq!(name_in(&key[..end]), None);
        }
        // A damaged u32::MAX length must return None instead of wrapping `at + size` on 32-bit targets.
        let max = u32::MAX.to_le_bytes();
        let bad_scope = [1, max[0], max[1], max[2], max[3], b'a'];
        assert_eq!(name_in(&bad_scope), None);
        let bad_name = [0, max[0], max[1], max[2], max[3], b'a'];
        assert_eq!(name_in(&bad_name), None);
        let mut bad_part = vec![1];
        put(&mut bad_part, b"S");
        bad_part.extend([1, 0, 0, 0, 2]);
        bad_part.extend(max);
        assert_eq!(name_in(&bad_part), None);
    }

    /// `cargo test -p drip-engine --lib room -- --ignored --nocapture`
    #[test]
    #[ignore = "it measures"]
    fn how_long_it_takes() {
        let folder = std::env::temp_dir().join(format!("drip-room-{}", std::process::id()));
        for (count, records, size) in [(100, 1000, 230), (8000, 10, 300), (60_000, 1, 200)] {
            std::fs::create_dir(&folder).unwrap();
            let mut store = full(&folder, count, records, size);
            let filled = store.saved.size();
            assert!(filled > MAX_STORE / 4 * 3 && filled < MAX_STORE, "{filled}");
            // So full that the event has to do it.
            store.saved.set_most(filled / 9 * 8);
            let mut changes = Changes::new();
            let note = Value {
                bytes: vec![1; 1000].into(),
                place: Place::Files,
                private: false,
            };
            changes.insert(b"note"[..].into(), Some(note));
            let start = Instant::now();
            store.fit(&mut changes, &[]);
            println!(
                "{count} answers of {records} records\n  the event itself: {:?}",
                start.elapsed()
            );
            assert!(changes.len() > 1);
            store.room = Room::default();
            store.saved.set_most(filled / 10 * 11);
            let sources = Sources::new();
            let (mut steps, mut slowest, start) = (0, std::time::Duration::ZERO, Instant::now());
            loop {
                let step = Instant::now();
                let more = store.make_room(&sources);
                slowest = slowest.max(step.elapsed());
                if !more {
                    break;
                }
                steps += 1;
            }
            println!(
                "  {steps} idle steps: {:?}, the slowest {slowest:?}",
                start.elapsed()
            );
            assert!(steps > 1);
            drop(store);
            std::fs::remove_dir_all(&folder).unwrap();
        }
    }

    #[test]
    fn lying_lengths_in_saved_keys_never_panic() {
        let max = u32::MAX.to_le_bytes();
        let bad_keys: Vec<Vec<u8>> = vec![
            // Lying scope name length.
            [&[1u8][..], &max].concat(),
            // Lying scope key part count.
            [&[1u8][..], &1u32.to_le_bytes(), b"S", &max].concat(),
            // Lying text key part length.
            [
                &[1u8][..],
                &1u32.to_le_bytes(),
                b"S",
                &1u32.to_le_bytes(),
                &[2u8],
                &max,
            ]
            .concat(),
            // Lying state name length.
            [&[0u8][..], &max].concat(),
        ];
        for key in bad_keys {
            for cut in 0..=key.len() {
                assert!(parts_of(&key[..cut]).is_none());
            }
        }
    }
}
