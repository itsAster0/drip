//! When a source is fetched, and when it's old. The script fetches and merges, and `docs/sources.md` says who does what.

use super::views::{Fetched, WhyFetched};
use super::*;
use drip_code::border::Source;
use std::rc::Rc;
use store::Store;

/// How long it waits at most after the first failure. Each one after it waits twice as long, up to `LONGEST`.
/// Actual waits pick a random duration in half to full of the current step so phones do not retry in lockstep.
const FIRST: i64 = 2_000;
const LONGEST: i64 = 5 * 60_000;
/// `fresh for` or `keep for` less than this would fetch without an end.
const SHORTEST: i64 = 1_000;
/// Default SplitMix64 seed when the host does not supply one.
const DEFAULT_JITTER: u64 = 0x517c_c1b7_2722_0a95;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Seen {
    /// The screen that one can see shows it.
    Now,
    /// Only a screen under another one. It keeps what it has, and a fetch that runs goes on, but none begins for something that nobody
    /// sees.
    Covered,
    Not,
}

/// What the engine knows of a source in one scope, next to what its states say.
struct Place {
    scope: u64,
    fetch: u32,
    seen: Seen,
    /// It was fetched since the app opened.
    fetched: bool,
    /// `expire()` came while it was fetched, so the answer may be from before that.
    expired: bool,
    /// How often in a row it didn't work out.
    tries: u32,
    /// The last one gave no answer.
    failed: bool,
    /// It isn't fetched before that by itself.
    again: i64,
    /// Its own fetch set `loading`, which it does when it has an answer and goes on.
    set: bool,
    /// The fetch that runs gave an answer and goes on, for more of them. When the first one came.
    connected: Option<i64>,
    /// The last fetch was one of these, and it's over.
    apart: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Own {
    Old,
    Loading,
    Other,
}

/// Full scope key path from the app down to a scope: `(kind, key_values)` at each level.
/// Including every ancestor ensures keys in different outer scopes never collide or leak.
pub(super) type ScopePath = Vec<(u32, Vec<Value>)>;

/// Cached in-memory value of a `keep for` source whose scope closed while still within its `keep for` window.
struct Stashed {
    path: ScopePath,
    fetch: u32,
    value_first: u32,
    updated_first: u32,
    old_first: u32,
    value: Kept,
    updated: Kept,
    old: Kept,
    fetched: bool,
    expires_at: i64,
    order: u64,
}

/// Tracks a `saved source` with `keep for` in a closed scope so `tick` can expire it on disk.
struct SavedExpiry {
    path: ScopePath,
    fetch: u32,
    answer_key: Vec<u8>,
    fetched: bool,
    expires_at: i64,
}

/// A state of a source that was set, so somebody has to look at it.
#[derive(Clone, Copy, PartialEq)]
struct Touch {
    scope: u64,
    source: usize,
    /// It was `old`.
    old: bool,
}

pub(super) struct Sources {
    /// Those of the newest version.
    all: Vec<Rc<Source>>,
    /// The number of each state that can change what the engine does, in order, with its source.
    watched: Vec<(u32, usize, Own)>,
    /// The number of each state that a screen can show, in order, with the fetch of its source.
    seen: Vec<(u32, u32)>,
    places: Vec<Place>,
    touched: Vec<Touch>,
    /// The scope and `value` of those that the phone kept in a type that can't become the one it has now.
    misfits: Vec<(u64, u32)>,
    /// Milliseconds since 1970, as of the last `tick`.
    pub(super) now: i64,
    /// Nothing gets old before that.
    due: i64,
    /// There can be more places than are kept.
    crowded: bool,
    /// The app is in the background, so nobody sees what the screens show.
    away: bool,
    /// State for jittering source retry delays across phones.
    jitter: u64,
    /// Non-expired `keep for` answers from closed scopes, keyed by full ancestor scope path.
    stashed: Vec<Stashed>,
    /// Closed `saved source` entries with `keep for`, so `tick` can remove them once expired.
    saved_expiries: Vec<SavedExpiry>,
    /// Staged `(scope, state_first, kept)` values offered to `Vm::open` during scope reopen.
    pub(super) pending: Vec<(u64, u32, Kept)>,
    /// Fetches whose `Place::fetched` should be restored to `true` after `open_states` succeeds.
    pending_fetched: Vec<u32>,
    /// Monotonic counter for LRU eviction of `stashed`.
    stash_order: u64,
}

impl Sources {
    pub fn new() -> Self {
        Sources {
            all: Vec::new(),
            watched: Vec::new(),
            seen: Vec::new(),
            places: Vec::new(),
            touched: Vec::new(),
            misfits: Vec::new(),
            now: 0,
            due: i64::MIN,
            crowded: false,
            away: false,
            jitter: DEFAULT_JITTER,
            stashed: Vec::new(),
            saved_expiries: Vec::new(),
            pending: Vec::new(),
            pending_fetched: Vec::new(),
            stash_order: 0,
        }
    }

    /// Random delay in `[base / 2, base]` for the given failure count, spreading retries across phones.
    fn backoff(&mut self, tries: u32) -> i64 {
        let base = wait(tries);
        let half = base / 2;
        let span = (base - half) as u64 + 1;
        self.jitter = self.jitter.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut bits = self.jitter;
        bits = (bits ^ (bits >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        bits = (bits ^ (bits >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        bits ^= bits >> 31;
        half + (bits % span) as i64
    }

    pub fn learn(&mut self, code: &Code) {
        self.all = code.sources.iter().cloned().map(Rc::new).collect();
        self.watched.clear();
        self.seen.clear();
        for (at, source) in self.all.iter().enumerate() {
            let others = [Some(source.updated), source.fresh, source.keep];
            let others = others.into_iter().flatten();
            self.watched
                .extend(others.map(|state| (state, at, Own::Other)));
            self.watched.push((source.loading, at, Own::Loading));
            self.watched.push((source.old, at, Own::Old));
            for first in [
                source.value,
                source.updated,
                source.old,
                source.loading,
                source.error,
            ] {
                let state = code.states.iter().find(|it| it.first == first);
                let count = state.map_or(1, |it| it.count);
                self.seen
                    .extend((first..first + count).map(|it| (it, source.fetch)));
            }
        }
        self.watched.sort_unstable();
        self.seen.sort_unstable();
        self.touched.clear();
        let all = &self.all;
        self.places
            .retain(|place| all.iter().any(|it| it.fetch == place.fetch));
        self.stashed.retain(|entry| {
            all.iter().any(|it| {
                it.keep.is_some()
                    && it.value == entry.value_first
                    && it.updated == entry.updated_first
                    && it.old == entry.old_first
            })
        });
        self.saved_expiries.retain(|entry| {
            all.iter()
                .any(|it| it.keep.is_some() && it.fetch == entry.fetch)
        });
    }

    pub(super) fn clear_stashed(&mut self) -> bool {
        let had = !self.stashed.is_empty();
        self.stashed.clear();
        had
    }

    pub(super) fn prune_stashed(&mut self, now: i64) {
        self.stashed.retain(|entry| now < entry.expires_at);
    }

    pub(super) fn forget_stashed_prefix(&mut self, prefix: &[(u32, Vec<Value>)]) {
        self.stashed.retain(|entry| !entry.path.starts_with(prefix));
        self.saved_expiries
            .retain(|entry| !entry.path.starts_with(prefix));
    }

    pub fn any(&self) -> bool {
        !self.all.is_empty()
    }

    /// The quiet copy of this cell, when it is a source's `updated` or `loading`.
    pub(super) fn mirror_cell(&self, cell: Cell) -> Option<Cell> {
        let Cell::State { scope, value } = cell else {
            return None;
        };
        for source in &self.all {
            if let Some(mirror) = source.seen_updated
                && value >= source.updated
                && value - source.updated < 2
            {
                return Some(Cell::State {
                    scope,
                    value: mirror + (value - source.updated),
                });
            }
            if let Some(mirror) = source.seen_loading
                && value == source.loading
            {
                return Some(Cell::State {
                    scope,
                    value: mirror,
                });
            }
        }
        None
    }

    /// The scope and the fetch of the source that this cell belongs to.
    pub fn of_cell(&self, cell: Cell) -> Option<(u64, u32)> {
        let Cell::State { scope, value } = cell else {
            return None;
        };
        let at = self.seen.binary_search_by_key(&value, |it| it.0).ok()?;
        Some((scope, self.seen[at].1))
    }

    /// The script is about to set this cell, or something puts it back. `by` is the source that the script fetches.
    pub fn touch(&mut self, cell: Cell, by: Option<(u64, u32)>) {
        let Cell::State { scope, value } = cell else {
            return;
        };
        let at = self.watched.binary_search_by_key(&value, |it| it.0);
        if let Ok(at) = at {
            let (_, source, own) = self.watched[at];
            let fetch = self.all[source].fetch;
            if own == Own::Loading && by == Some((scope, fetch)) {
                self.place(scope, fetch).set = true;
            }
            self.look_at(Touch {
                scope,
                source,
                old: own == Own::Old,
            });
        }
    }

    /// The phone kept this state, but it can't be read any more.
    pub fn does_not_fit(&mut self, scope: u64, state: u32) {
        if self.all.iter().any(|it| it.value == state) {
            self.misfits.push((scope, state));
        }
    }

    fn look_at(&mut self, touch: Touch) {
        if !self.touched.contains(&touch) {
            self.touched.push(touch);
        }
    }

    fn of_kind(&self, kind: u32) -> impl Iterator<Item = usize> + use<> {
        let of = |(at, source): (usize, &Rc<Source>)| (source.kind == kind).then_some(at);
        let all: Vec<usize> = self.all.iter().enumerate().filter_map(of).collect();
        all.into_iter()
    }

    /// The place in `all` of the source with this fetch.
    fn with(&self, fetch: u32) -> Option<usize> {
        self.all.iter().position(|it| it.fetch == fetch)
    }

    /// The answers on an open screen, as the store knows them, and what else it shows of the cache.
    pub fn shown(&self, store: &Store) -> Vec<Vec<u8>> {
        let shown = self.places.iter().filter(|place| place.seen != Seen::Not);
        let all = shown
            .filter_map(|place| store.answer(place.scope, self.all[self.with(place.fetch)?].value));
        all.chain(store.shown()).collect()
    }

    pub fn has(&self, fetch: u32) -> bool {
        self.with(fetch).is_some()
    }

    pub(super) fn seen_of(&self, scope: u64, fetch: u32) -> Seen {
        self.places
            .iter()
            .find(|place| (place.scope, place.fetch) == (scope, fetch))
            .map_or(Seen::Not, |place| place.seen)
    }

    fn place(&mut self, scope: u64, fetch: u32) -> &mut Place {
        let is = |place: &Place| (place.scope, place.fetch) == (scope, fetch);
        let at = self.places.iter().position(is).unwrap_or_else(|| {
            self.places.push(Place {
                scope,
                fetch,
                seen: Seen::Not,
                fetched: false,
                expired: false,
                tries: 0,
                failed: false,
                again: i64::MIN,
                set: false,
                connected: None,
                apart: false,
            });
            self.places.len() - 1
        });
        &mut self.places[at]
    }
}

/// The states of a source in one scope.
struct Held {
    /// `None`: never fetched. `Some(None)`: a test gave the value by hand.
    updated: Option<Option<i64>>,
    old: bool,
    loading: bool,
    fresh: Option<i64>,
    keep: Option<i64>,
}

fn wait(tries: u32) -> i64 {
    (FIRST << tries.saturating_sub(1).min(20)).min(LONGEST)
}

/// Captures a state value (including any reachable record graph) into a standalone `Kept` snapshot,
/// respecting depth and size caps and rejecting non-restorable values (scopes, closures).
fn snapshot_state(vm: &impl Interpreter, scope: u64, first: u32) -> Option<Kept> {
    const MAX_ROWS: usize = 4_096;
    const MAX_VALUES: usize = 65_536;
    let raw_values = vm.state_values(scope, first)?;
    let mut kept = Kept::default();
    let mut row_map = std::collections::HashMap::<Row, u32>::new();
    let mut queue = std::collections::VecDeque::<(Row, u32)>::new();
    let mut total = 0usize;

    fn convert(
        value: Value,
        depth: usize,
        row_map: &mut std::collections::HashMap<Row, u32>,
        queue: &mut std::collections::VecDeque<(Row, u32)>,
        total: &mut usize,
    ) -> Option<Value> {
        if depth > Value::DEEPEST || *total >= MAX_VALUES {
            return None;
        }
        *total += 1;
        match value {
            Value::Nil | Value::Int(_) | Value::Num(_) | Value::Bool(_) | Value::Text(_) => {
                Some(value)
            }
            Value::List(items) => {
                let mut out = Vec::with_capacity(items.len());
                for item in items {
                    out.push(convert(item, depth + 1, row_map, queue, total)?);
                }
                Some(Value::List(out))
            }
            Value::Map(entries) => {
                let mut out = Vec::with_capacity(entries.len());
                for (k, v) in entries {
                    let k = convert(k, depth + 1, row_map, queue, total)?;
                    let v = convert(v, depth + 1, row_map, queue, total)?;
                    out.push((k, v));
                }
                Some(Value::Map(out))
            }
            Value::Row(row) => {
                let idx = if let Some(&idx) = row_map.get(&row) {
                    idx
                } else {
                    let idx = row_map.len();
                    if idx >= MAX_ROWS {
                        return None;
                    }
                    let idx = idx as u32;
                    row_map.insert(row, idx);
                    queue.push_back((row, idx));
                    idx
                };
                Some(Value::Kept(idx))
            }
            // Scopes and closures (`Record([])`) cannot be restored across close/reopen.
            Value::Scope(_) | Value::Record(_) | Value::Kept(_) => None,
        }
    }

    for value in raw_values {
        kept.values
            .push(convert(value, 0, &mut row_map, &mut queue, &mut total)?);
    }
    while let Some((row, idx)) = queue.pop_front() {
        let fields = vm.row_values(row)?;
        let mut out = Vec::with_capacity(fields.len());
        for field in fields {
            out.push(convert(field, 0, &mut row_map, &mut queue, &mut total)?);
        }
        debug_assert_eq!(kept.rows.len(), idx as usize);
        kept.rows.push(out);
    }
    Some(kept)
}

/// What the app says about sources.
impl<I: Interpreter + Draws> Live<I> {
    /// Seeds the random jitter added to source retry delays. Replays pass the same seed so timings repeat.
    pub fn set_backoff_seed(&mut self, seed: u64) {
        self.sources.jitter = seed;
    }

    /// What time it is, in milliseconds since 1970. The app says so before everything else that comes from outside, and at
    /// [`next_tick`](Self::next_tick). Until the next one, every run reads this time.
    pub fn tick(&mut self, out: &mut impl Outside, now: i64) {
        let back = now < self.sources.now;
        self.sources.now = now;
        self.host.clock = now;
        if back {
            // Nothing waits longer than from now on.
            for place in &mut self.sources.places {
                place.again = place.again.min(now.saturating_add(wait(place.tries)));
            }
            self.views.shorten_toast(now);
        }
        self.sources.prune_stashed(now);
        let expired_saved = self.expire_closed_saved(now);
        if back || now >= self.sources.due || expired_saved {
            self.sources.due = i64::MAX;
            self.touch_sources();
            self.settle(out);
        }
        if self.views.toast_ends().is_some_and(|end| now >= end) {
            self.end_toast(out);
        }
    }

    /// When something gets old or is tried again, a toast goes, a part that is gone has moved out, or an `on` of a view runs again, which
    /// happens in the next `present`.
    pub fn next_tick(&self) -> Option<i64> {
        let due = Some(self.sources.due).filter(|&due| due != i64::MAX);
        let shown = !self.views.hidden;
        let ends = [
            self.views.toast_ends(),
            self.views.next_end().filter(|_| shown),
            self.views.next_on().filter(|_| shown),
        ];
        due.into_iter().chain(ends.into_iter().flatten()).min()
    }

    /// Whether a shown view has an `on every` waiting for its next turn.
    pub fn has_view_every(&self) -> bool {
        !self.views.hidden && self.views.next_on().is_some()
    }

    /// The network is back or another one, so nothing waits after a failure any more. What is connected begins again, because the old
    /// connection can be gone without anybody hearing of it.
    pub fn online(&mut self, out: &mut impl Outside) {
        self.disconnect(out);
        for place in &mut self.sources.places {
            (place.tries, place.again) = (0, i64::MIN);
        }
        self.touch_sources();
        self.settle(out);
    }

    /// Whether any screen shows this source now. `fetch` is the name of its start.
    pub fn look(&mut self, out: &mut impl Outside, scope: u64, fetch: u32, shown: bool) {
        if !self.sources.has(fetch) || !self.scopes.is_open(scope) {
            out.say(Out::Refused);
            return;
        }
        self.set_seen(scope, fetch, if shown { Seen::Now } else { Seen::Not });
        if shown {
            self.settle(out);
        } else {
            self.leave(out, scope, fetch);
        }
    }

    /// The open screens read these sources and no others: the scope and the fetch of each, in order.
    pub(super) fn show_only(&mut self, out: &mut impl Outside, all: &[(u64, u32, Seen)]) {
        let places = self.sources.places.iter();
        let was: Vec<(u64, u32, Seen)> = places
            .filter(|it| it.seen != Seen::Not)
            .map(|it| (it.scope, it.fetch, it.seen))
            .collect();
        // All of them first, so that none goes because there are too many.
        let mut new = false;
        for &(scope, fetch, seen) in all {
            if !was.contains(&(scope, fetch, seen)) && self.scopes.is_open(scope) {
                self.set_seen(scope, fetch, seen);
                new |= seen == Seen::Now;
            }
        }
        for (scope, fetch, _) in was {
            let is = all.binary_search_by_key(&(scope, fetch), |it| (it.0, it.1));
            if is.is_err() && self.scopes.is_open(scope) {
                self.set_seen(scope, fetch, Seen::Not);
                self.leave(out, scope, fetch);
            }
        }
        if new {
            self.settle(out);
        }
    }

    /// As if another screen lay over all of them.
    pub(super) fn cover_sources(&mut self, out: &mut impl Outside) {
        let shown = self.sources.places.iter().filter(|it| it.seen != Seen::Not);
        let mut all: Vec<_> = shown
            .map(|it| (it.scope, it.fetch, Seen::Covered))
            .collect();
        all.sort_unstable();
        self.show_only(out, &all);
    }

    /// The app went to the background, or came back. Meanwhile nothing is fetched for the screens. A fetch that runs goes on, but not one
    /// that stays connected: it would keep the phone awake for something that nobody sees.
    pub fn away(&mut self, out: &mut impl Outside, away: bool) {
        self.sources.away = away;
        if away {
            self.release_all_touches(out);
            self.disconnect(out);
        } else {
            self.touch_sources();
        }
        self.settle(out);
    }

    /// Ends every fetch that stays connected. What is shown begins again.
    pub(super) fn disconnect(&mut self, out: &mut impl Outside) {
        let all = self.sources.places.iter();
        let all: Vec<_> = all
            .filter(|it| it.connected.is_some())
            .map(|it| (it.scope, it.fetch))
            .collect();
        for (scope, fetch) in all {
            self.stop(out, |live, t| {
                t.is(Job::Source, scope, fetch) && !live.is_waited_for(t.number)
            });
        }
    }

    fn set_seen(&mut self, scope: u64, fetch: u32, seen: Seen) {
        let place = self.sources.place(scope, fetch);
        place.seen = seen;
        if seen != Seen::Not && self.is_many(scope) {
            self.scopes.keep(scope, Stay::Shown);
        }
        if seen == Seen::Covered {
            return;
        }
        let place = self.sources.place(scope, fetch);
        (place.tries, place.again) = (0, i64::MIN);
        let source = self.sources.with(fetch).expect("a source that is there");
        self.sources.look_at(Touch {
            scope,
            source,
            old: false,
        });
        self.uses(scope, source);
        self.sources.crowded |= seen == Seen::Not;
    }
}

impl<I: Interpreter + Draws> Live<I> {
    /// Somebody uses what this source has now. `source` is its place in `Sources::all`.
    fn uses(&mut self, scope: u64, source: usize) {
        if let Some(store) = &mut self.store
            && let Some(answer) = store.answer(scope, self.sources.all[source].value)
        {
            store.uses(&answer, self.sources.now);
        }
    }

    /// One of the scopes for the inputs of a source.
    fn is_many(&self, scope: u64) -> bool {
        let kind = self.scopes.get(scope).map(|it| it.kind);
        kind.is_some_and(|kind| self.versions[0].many.contains(&kind))
    }

    pub(super) fn touch_sources(&mut self) {
        for scope in self.scopes.open() {
            for source in self.sources.of_kind(scope.kind) {
                self.sources.look_at(Touch {
                    scope: scope.number,
                    source,
                    old: false,
                });
            }
        }
    }

    /// Somebody else began the fetch.
    pub(super) fn touch_fetch(&mut self, scope: u64, fetch: u32) {
        if let Some(source) = self.sources.with(fetch) {
            let is = |it: &Touch| (it.scope, it.source) == (scope, source);
            if let Some(watch) = &mut self.views.watch {
                watch.fetched.push(Fetched {
                    fetch,
                    why: WhyFetched::Get,
                    shown: vec![],
                });
            }
            // What expired before it began doesn't make its answer old. An earlier fetch that was lost can have left that too.
            self.sources.place(scope, fetch).expired = false;
            self.sources.touched.retain(|it| !is(it));
            self.sources.look_at(Touch {
                scope,
                source,
                old: false,
            });
        }
    }

    /// Something waits for this task to end.
    pub(super) fn is_waited_for(&self, task: u64) -> bool {
        let waits = |t: &Task| matches!(t.wait, Wait::Run(run) if run == task);
        self.tasks.iter().any(waits)
    }

    /// Fetch priority for `(scope, fetch)`:
    /// `0` = actively shown on the open screen or waited on by an active `get()`,
    /// `1` = shown on a covered screen underneath another screen,
    /// `2` = background / not shown.
    pub(super) fn fetch_priority(&self, scope: u64, fetch: u32) -> u8 {
        let seen = self.sources.seen_of(scope, fetch);
        if seen == Seen::Now {
            return 0;
        }
        let waited = self
            .tasks
            .iter()
            .any(|t| t.is(Job::Source, scope, fetch) && self.is_waited_for(t.number));
        if waited {
            return 0;
        }
        match seen {
            Seen::Now => 0,
            Seen::Covered => 1,
            Seen::Not => 2,
        }
    }

    /// The scope for these inputs, for the running task.
    pub(super) fn open_many(
        &mut self,
        out: &mut impl Outside,
        parent: u64,
        kind: u32,
        key: u64,
    ) -> Option<u64> {
        let number = match self.find(parent, kind, key) {
            Some(number) => number,
            None => {
                let number = self.number();
                if !self.open_states(out, number, parent, kind, key) {
                    self.vm.close(number);
                    return None;
                }
                self.scopes.add(number, parent, kind, key);
                out.say(Out::Opened { scope: number });
                self.sources.crowded = true;
                self.age_all(number, kind);
                for source in self.sources.of_kind(kind) {
                    self.uses(number, source);
                }
                number
            }
        };
        // Whoever uses it again needs it longer than others.
        if (self.scopes.get(number)).is_some_and(|it| it.stay != Stay::Shown) {
            let since = self.number();
            self.scopes.keep(number, Stay::Left(since));
        }
        Some(number)
    }

    /// Full scope key path from the app down to `scope`, or `None` if `scope` or any ancestor is unkeyed (such as a view).
    pub(super) fn scope_path(&self, scope: u64) -> Option<ScopePath> {
        let mut chain = Vec::new();
        for s in self.scopes.around(scope) {
            if s.number == APP {
                break;
            }
            if s.key == 0 {
                return None;
            }
            chain.push((s.kind, self.vm.key_values(s.key)));
        }
        chain.reverse();
        Some(chain)
    }

    /// Full scope key path for a scope being opened inside `parent` with `(kind, key)`.
    pub(super) fn open_scope_path(&self, parent: u64, kind: u32, key: u64) -> Option<ScopePath> {
        if key == 0 {
            return None;
        }
        let mut path = if parent == APP {
            Vec::new()
        } else {
            self.scope_path(parent)?
        };
        path.push((kind, self.vm.key_values(key)));
        Some(path)
    }

    /// Removes any stashed `keep for` entries under `(parent, kind, key)`.
    pub(super) fn forget_stashed(&mut self, parent: u64, kind: u32, key: u64) {
        if let Some(prefix) = self.open_scope_path(parent, kind, key) {
            self.sources.forget_stashed_prefix(&prefix);
        }
    }

    /// Saves non-expired `keep for` source values of `scope` before it closes, so reopening the same key
    /// within the `keep for` window preserves still-valid cached values.
    pub(super) fn stash_scope(&mut self, scope: u64, kind: u32) {
        let Some(path) = self.scope_path(scope) else {
            return;
        };
        if path.is_empty() {
            return;
        }
        let now = self.sources.now;
        let cap = self.settings.kept as usize;
        let indices: Vec<usize> = self.sources.of_kind(kind).collect();
        for at in indices {
            let source = self.sources.all[at].clone();
            if source.keep.is_none() {
                continue;
            }
            let Some(held) = self.held(scope, &source) else {
                continue;
            };
            let (Some(Some(updated_at)), Some(keep_ms)) = (held.updated, held.keep) else {
                continue;
            };
            let expires_at = updated_at.saturating_add(keep_ms);
            if now >= expires_at {
                continue;
            }
            let fetched = self
                .sources
                .places
                .iter()
                .find(|p| (p.scope, p.fetch) == (scope, source.fetch))
                .is_some_and(|p| p.fetched);
            if let Some(answer_key) = self
                .store
                .as_ref()
                .and_then(|store| store.answer(scope, source.value))
            {
                self.sources
                    .saved_expiries
                    .retain(|it| it.answer_key != answer_key);
                self.sources.saved_expiries.push(SavedExpiry {
                    path: path.clone(),
                    fetch: source.fetch,
                    answer_key,
                    fetched,
                    expires_at,
                });
                continue;
            }
            if cap == 0 {
                continue;
            }
            let (Some(value), Some(updated), Some(old)) = (
                snapshot_state(&self.vm, scope, source.value),
                snapshot_state(&self.vm, scope, source.updated),
                snapshot_state(&self.vm, scope, source.old),
            ) else {
                continue;
            };
            self.sources
                .stashed
                .retain(|it| !(it.path == path && it.value_first == source.value));
            self.sources.prune_stashed(now);
            while self.sources.stashed.len() >= cap {
                if let Some((oldest, _)) = self
                    .sources
                    .stashed
                    .iter()
                    .enumerate()
                    .min_by_key(|(_, it)| it.order)
                {
                    self.sources.stashed.remove(oldest);
                } else {
                    break;
                }
            }
            self.sources.stash_order += 1;
            let order = self.sources.stash_order;
            self.sources.stashed.push(Stashed {
                path: path.clone(),
                fetch: source.fetch,
                value_first: source.value,
                updated_first: source.updated,
                old_first: source.old,
                value,
                updated,
                old,
                fetched,
                expires_at,
                order,
            });
        }
    }

    /// Stages any non-expired stashed `keep for` entries for a scope being opened so `Vm::open` restores them.
    pub(super) fn stage_stashed(&mut self, scope: u64, parent: u64, kind: u32, key: u64) {
        self.sources.pending.clear();
        self.sources.pending_fetched.clear();
        let Some(path) = self.open_scope_path(parent, kind, key) else {
            return;
        };
        let now = self.sources.now;
        self.sources.prune_stashed(now);
        let mut at = 0;
        while at < self.sources.saved_expiries.len() {
            if self.sources.saved_expiries[at].path == path {
                let entry = self.sources.saved_expiries.remove(at);
                if now < entry.expires_at && entry.fetched {
                    self.sources.pending_fetched.push(entry.fetch);
                }
            } else {
                at += 1;
            }
        }
        let mut at = 0;
        while at < self.sources.stashed.len() {
            if self.sources.stashed[at].path == path {
                let entry = self.sources.stashed.remove(at);
                if now < entry.expires_at {
                    self.sources
                        .pending
                        .push((scope, entry.value_first, entry.value));
                    self.sources
                        .pending
                        .push((scope, entry.updated_first, entry.updated));
                    self.sources
                        .pending
                        .push((scope, entry.old_first, entry.old));
                    if entry.fetched {
                        self.sources.pending_fetched.push(entry.fetch);
                    }
                }
            } else {
                at += 1;
            }
        }
    }

    /// Completes staging after `Vm::open`: clears temporary `Kept` buffers and restores `Place::fetched`.
    pub(super) fn finish_staged(&mut self, scope: u64, good: bool) {
        self.sources.pending.clear();
        let fetched = std::mem::take(&mut self.sources.pending_fetched);
        if good {
            for fetch in fetched {
                let restored = self
                    .sources
                    .with(fetch)
                    .and_then(|at| self.held(scope, &self.sources.all[at]))
                    .is_some_and(|h| h.updated.is_some());
                if restored {
                    self.sources.place(scope, fetch).fetched = true;
                }
            }
        }
    }

    /// Expires closed `saved source` entries whose `keep for` window elapsed while their scope was closed.
    fn expire_closed_saved(&mut self, now: i64) -> bool {
        let mut expired = false;
        let mut at = 0;
        while at < self.sources.saved_expiries.len() {
            if now >= self.sources.saved_expiries[at].expires_at {
                let entry = self.sources.saved_expiries.remove(at);
                if let Some(store) = &mut self.store {
                    store.expire_closed(&entry.answer_key);
                    expired = true;
                }
            } else {
                at += 1;
            }
        }
        expired
    }

    /// A scope opened, maybe with values from the phone. The script can use them right away, so they have the right age.
    pub(super) fn age_all(&mut self, scope: u64, kind: u32) {
        for at in self.sources.of_kind(kind) {
            let source = self.sources.all[at].clone();
            self.age(scope, &source);
            self.sources.look_at(Touch {
                scope,
                source: at,
                old: false,
            });
        }
    }

    /// A test or sample data gave the value of a source in this scope. Nothing could bring that back.
    pub(super) fn is_by_hand(&self, scope: u64, kind: u32) -> bool {
        let mut all = self.sources.of_kind(kind);
        all.any(|at| {
            let held = self.held(scope, &self.sources.all[at]);
            held.is_some_and(|it| it.updated == Some(None))
        })
    }

    pub(super) fn recoverable(&self, scope: u64, kind: u32) -> bool {
        let Some(store) = &self.store else {
            return false;
        };
        let mut found = false;
        for at in self.sources.of_kind(kind) {
            let source = &self.sources.all[at];
            let Some(held) = self.held(scope, source) else {
                return false;
            };
            if held.loading || held.updated.flatten().is_none() {
                return false;
            }
            let Some(key) = store.answer(scope, source.value) else {
                return false;
            };
            if !store.saved.under(&key).any(|(k, _)| {
                matches!(
                    store.saved.find(k),
                    Some((_, drip_code::Place::Cache | drip_code::Place::Device))
                )
            }) {
                return false;
            }
            found = true;
        }
        found
    }

    fn held(&self, scope: u64, source: &Source) -> Option<Held> {
        let read = |state: u32| self.vm.state_values(scope, state);
        let bool = |state: u32| Some(read(state)?.first() == Some(&Value::Bool(true)));
        let int = |state: Option<u32>| match read(state?)?.first() {
            Some(&Value::Int(n)) => Some(n),
            _ => None,
        };
        Some(Held {
            updated: match read(source.updated)?[..] {
                [Value::Bool(true), Value::Int(at)] => Some(Some(at)),
                [_, Value::Int(0)] => None,
                _ => Some(None),
            },
            old: bool(source.old)?,
            loading: bool(source.loading)?,
            fresh: int(source.fresh).map(|it| it.max(SHORTEST)),
            keep: int(source.keep).map(|it| it.max(SHORTEST)),
        })
    }

    /// Sets what the engine keeps of a source. Nobody can take that back.
    fn keep(&mut self, scope: u64, first: u32, values: &[u64]) {
        for (value, &new) in (first..).zip(values) {
            let cell = Cell::State { scope, value };
            let mirror = self.sources.mirror_cell(cell);
            self.notes.forget(cell);
            self.vm.set(cell, new);
            self.views.change(cell);
            if let Some(mirror) = mirror {
                self.vm.set(mirror, new);
                self.views.change(mirror);
            }
            if let Some(store) = &mut self.store {
                store.touch(cell, None);
            }
        }
        self.changed = true;
    }

    /// Copies the states of a source into the quiet copies that `source.state` reads.
    pub(super) fn sync_mirrors(&mut self, scope: u64, kind: u32) {
        let sources: Vec<_> = self
            .sources
            .of_kind(kind)
            .map(|at| self.sources.all[at].clone())
            .collect();
        for source in sources {
            for (actual, mirror) in [
                (source.updated, source.seen_updated),
                (source.loading, source.seen_loading),
            ] {
                let Some(mirror) = mirror else { continue };
                let Some(values) = self.vm.state_values(scope, actual) else {
                    continue;
                };
                for (offset, value) in values.iter().enumerate() {
                    let raw = match value {
                        Value::Bool(is) => u64::from(*is),
                        Value::Int(number) => number.cast_unsigned(),
                        _ => continue,
                    };
                    let cell = Cell::State {
                        scope,
                        value: mirror + offset as u32,
                    };
                    self.vm.set(cell, raw);
                    self.views.change(cell);
                }
            }
        }
    }

    /// Lets go of what is older than `keep`, and says which is old.
    fn age(&mut self, scope: u64, source: &Source) -> Option<Held> {
        let mut held = self.held(scope, source)?;
        let misfit = |it: &(u64, u32)| *it == (scope, source.value);
        if let Some(at) = self.sources.misfits.iter().position(misfit) {
            // Its time was kept, but there is no value that it's the time of.
            self.sources.misfits.remove(at);
            self.keep(scope, source.updated, &[0, 0]);
            held.updated = None;
        }
        let store = self.store.as_mut();
        let unsure = store.is_some_and(|store| store.is_unsure(scope, source.value));
        let now = self.sources.now;
        // For as long as it's connected, it's right.
        if self.sources.place(scope, source.fetch).connected.is_some() {
            return Some(held);
        }
        if let (Some(Some(at)), Some(keep)) = (held.updated, held.keep)
            && now >= at.saturating_add(keep)
        {
            let states = &self.versions[0].states;
            let value = states.iter().find(|it| it.first == source.value);
            let count = value.map_or(0, |it| it.count as usize);
            self.keep(scope, source.value, &vec![0; count]);
            if let Some(store) = &mut self.store {
                store.emptied(scope, source.value);
            }
            self.keep(scope, source.updated, &[0, 0]);
            held.updated = None;
        }
        let old = match held.updated {
            // There is nothing yet that could be old.
            None | Some(None) => false,
            Some(Some(at)) => {
                let late = match held.fresh {
                    Some(fresh) => now >= at.saturating_add(fresh),
                    None => !self.sources.place(scope, source.fetch).fetched,
                };
                held.old || late || unsure || at > now
            }
        };
        if old != held.old {
            self.keep(scope, source.old, &[u64::from(old)]);
            held.old = old;
        }
        Some(held)
    }

    /// Looks at a source that something happened to. Gives `false` when there is none.
    pub(super) fn look_after(&mut self, out: &mut impl Outside) -> bool {
        if self.sources.touched.is_empty() {
            if !std::mem::take(&mut self.sources.crowded) {
                return false;
            }
            self.close_idle(out, self.settings.kept as usize, false);
            let scopes = &self.scopes;
            (self.sources.places).retain(|place| scopes.is_open(place.scope));
            return true;
        }
        let next = self
            .sources
            .touched
            .iter()
            .enumerate()
            .min_by_key(|&(_, t)| {
                let fetch = self.sources.all[t.source].fetch;
                self.fetch_priority(t.scope, fetch)
            })
            .map(|(at, _)| at)
            .expect("touched is not empty");
        let Touch {
            scope,
            source: at,
            old: expired,
        } = self.sources.touched.remove(next);
        if !self.scopes.is_open(scope) {
            return true;
        }
        let source = self.sources.all[at].clone();
        // What `age` says about nothing isn't what the script said.
        let said = expired && self.held(scope, &source).is_some_and(|held| held.old);
        let Some(held) = self.age(scope, &source) else {
            return true;
        };
        let fetch = source.fetch;
        let is = |t: &Task| t.is(Job::Source, scope, fetch);
        let mut run = self.tasks.iter().find(|t| is(t)).map(|t| t.number);
        if held.updated == Some(None) {
            // It stays what the test said.
            if run.is_some_and(|run| !self.is_waited_for(run)) {
                self.stop(out, |_, t| is(t));
                run = None;
            }
            if held.loading != run.is_some() {
                self.keep(scope, source.loading, &[u64::from(run.is_some())]);
            }
            return true;
        }
        let now = self.sources.now;
        let place = self.sources.place(scope, fetch);
        if expired && run.is_some() {
            place.expired = said;
        }
        let set = std::mem::take(&mut place.set);
        if let Some(run) = run {
            if set && !held.loading {
                place.connected.get_or_insert(now);
                self.gave(run);
                self.has_answer(scope, at);
                self.look_connected(out, scope, at, run, false);
                return true;
            }
            if place.connected.is_some() {
                self.look_connected(out, scope, at, run, held.loading);
                return true;
            }
        }
        let seen = place.seen == Seen::Now;
        let waits = now < place.again;
        let again = place.again;
        let wants = seen && !self.sources.away && (held.updated.is_none() || held.old);
        if run.is_some() {
            if !held.loading {
                self.keep(scope, source.loading, &[1]);
            }
        } else if held.loading || wants && !waits {
            if self.views.watch.is_some() {
                self.note_fetch(scope, &source, &held);
            }
            if !held.loading {
                self.keep(scope, source.loading, &[1]);
            }
            let place = self.sources.place(scope, fetch);
            (place.expired, place.apart) = (false, false);
            let event = Event::set_off(scope, fetch, Vec::new());
            self.start(out, Job::Source, false, event);
        } else if wants {
            self.sources.due = self.sources.due.min(again);
        }
        if let Some(Some(at)) = held.updated {
            let fresh = held.fresh.filter(|_| !held.old);
            for time in [fresh, held.keep].into_iter().flatten() {
                self.sources.due = self.sources.due.min(at.saturating_add(time));
            }
        }
        true
    }

    /// What a fetch that stays connected changed up to here is final. It can go on for hours, and nobody could keep that many notes.
    fn gave(&mut self, run: u64) {
        for task in self.tasks.iter_mut().filter(|t| t.event() == run) {
            let notes = std::mem::replace(&mut task.notes, Last::NONE);
            self.notes.settle(notes);
        }
    }

    /// The fetch of this source is connected and waits for more. `refresh()` and `expire()` begin it again, because the server is asked for
    /// everything only at its beginning. It ends when nobody sees it: the user has left, or a `refresh()` began it without a screen.
    fn look_connected(
        &mut self,
        out: &mut impl Outside,
        scope: u64,
        source: usize,
        run: u64,
        refresh: bool,
    ) {
        let fetch = self.sources.all[source].fetch;
        let now = self.sources.now;
        let place = self.sources.place(scope, fetch);
        let expired = std::mem::take(&mut place.expired);
        let nobody = place.seen == Seen::Not || self.views.hidden || self.sources.away;
        if !refresh && !expired && !nobody || self.is_waited_for(run) {
            return;
        }
        self.stop(out, |_, t| t.number == run);
        let place = self.sources.place(scope, fetch);
        if refresh {
            let loading = self.sources.all[source].loading;
            self.keep(scope, loading, &[1]);
        } else if expired {
            // As for any other fetch that always says this.
            place.tries += 1;
            let tries = place.tries;
            if tries > 1 {
                let delay = self.sources.backoff(tries - 1);
                self.sources.place(scope, fetch).again = now.saturating_add(delay);
            }
        }
    }

    /// Notes why this fetch begins, for `drip profile`.
    fn note_fetch(&mut self, scope: u64, source: &Source, held: &Held) {
        let now = self.sources.now;
        let place = self.sources.place(scope, source.fetch);
        let why = match held.updated {
            _ if held.loading => WhyFetched::Refresh,
            _ if place.failed => WhyFetched::Failed,
            _ if place.apart => WhyFetched::Apart,
            Some(Some(at)) => match held.fresh {
                Some(fresh) if now >= at.saturating_add(fresh) => WhyFetched::Late,
                // So do a crash, a clock that was set back and an answer from before the app opened, but a test has none of these.
                _ => WhyFetched::Expired,
            },
            _ => WhyFetched::Empty,
        };
        let wanted = (scope, source.fetch);
        let sources = &self.sources;
        let shown = (self.views).way_to(&|cell| sources.of_cell(cell) == Some(wanted));
        if let Some(watch) = &mut self.views.watch {
            watch.fetched.push(Fetched {
                fetch: source.fetch,
                why,
                shown,
            });
        }
    }

    /// The fetch of a source is over. Its results are still there.
    pub(super) fn fetched(&mut self, task: &Task, end: End) {
        let (scope, fetch) = (task.scope, task.start);
        let Some(at) = self.sources.with(fetch) else {
            return;
        };
        if !self.scopes.is_open(scope) {
            return;
        }
        let source = self.sources.all[at].clone();
        let gave = self.held(scope, &source).is_some_and(|it| !it.loading);
        self.keep(scope, source.loading, &[0]);
        self.sources.look_at(Touch {
            scope,
            source: at,
            old: false,
        });
        self.sources.crowded = true;
        let now = self.sources.now;
        let good = end == End::Done && !self.vm.failed(task.number);
        // An old version can have another type for the value. Then this one has nothing yet.
        let mut versions = self.versions.iter();
        let version = versions.find(|it| it.number == task.version);
        let same = version.is_some_and(|it| it.states.iter().any(|s| s.first == source.value));
        let mut place = self.sources.place(scope, fetch);
        if std::mem::take(&mut place.set) && gave && same && place.connected.is_none() {
            // It was over before anybody could look at its only answer.
            place.connected = Some(now);
            self.has_answer(scope, at);
            place = self.sources.place(scope, fetch);
        }
        if let Some(since) = place.connected.take() {
            // It was right up to now, and from now on nobody hears what changes.
            (place.fetched, place.apart) = (false, true);
            // One that is over as soon as it's there waits longer each time, like one that never is.
            if now >= since.saturating_add(wait(place.tries)) {
                place.tries = 0;
            }
            self.keep(scope, source.updated, &[1, now as u64]);
            place = self.sources.place(scope, fetch);
        }
        if end == End::Stopped || good && !same {
            return;
        }
        place.failed = !good;
        if !good {
            place.tries += 1;
            let tries = place.tries;
            let delay = self.sources.backoff(tries);
            self.sources.place(scope, fetch).again = now.saturating_add(delay);
            return;
        }
        if std::mem::take(&mut place.expired) {
            // The first time it's fetched again right away. A fetch that always does this must not go on without an end.
            place.tries += 1;
            let tries = place.tries;
            if tries > 1 {
                let delay = self.sources.backoff(tries - 1);
                self.sources.place(scope, fetch).again = now.saturating_add(delay);
            }
            self.has_answer(scope, at);
            self.keep(scope, source.old, &[1]);
        } else {
            (place.tries, place.again) = (0, i64::MIN);
            self.has_answer(scope, at);
        }
    }

    /// There is a new answer in the value of a source.
    fn has_answer(&mut self, scope: u64, source: usize) {
        let source = self.sources.all[source].clone();
        let now = self.sources.now;
        let catch_all = matches!(
            self.vm.state_values(scope, source.updated).as_deref(),
            Some([Value::Bool(false), Value::Int(n)]) if *n >= 3
        );
        let place = self.sources.place(scope, source.fetch);
        (place.fetched, place.failed) = (true, false);
        if !catch_all {
            self.keep(scope, source.updated, &[1, now as u64]);
        }
        self.keep(scope, source.old, &[0]);
        for &start in &source.changed {
            let kind = self.versions[0].start(start).map(|it| it.kind);
            // In a scope that no change is meant for, it finds none and is over.
            let hears: Vec<u64> = (self.scopes())
                .filter(|it| Some(it.1) == kind && (it.1 != source.kind || it.0 == scope))
                .map(|it| it.0)
                .collect();
            for scope in hears {
                // One that still waits takes these changes too.
                if !(self.queue.iter()).any(|it| (it.scope, it.start) == (scope, start)) {
                    self.queue.push(Event::set_off(scope, start, Vec::new()));
                }
            }
        }
    }

    /// After a new version: a fetch of the old code begins again in the new one, unless somebody waits for it.
    pub(super) fn fetch_again(&mut self, out: &mut impl Outside) {
        let run = |t: &&Task| t.job == Job::Source && self.sources.has(t.start);
        let runs = self.tasks.iter().filter(run);
        let runs: Vec<(u64, u64, u32)> = runs
            .filter(|t| !self.is_waited_for(t.number))
            .map(|t| (t.number, t.scope, t.start))
            .collect();
        for (number, scope, fetch) in runs {
            self.stop(out, |_, t| t.number == number);
            let at = self.sources.with(fetch).expect("it was just there");
            let loading = self.sources.all[at].loading;
            self.keep(scope, loading, &[1]);
        }
        self.touch_sources();
    }
}
