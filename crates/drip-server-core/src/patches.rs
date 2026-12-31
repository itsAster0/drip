//! Optional files for the trip from one module to another. Only a release makes them.

use std::collections::BTreeSet;
use std::time::{Duration, Instant};

use drip_engine::release::{List, MAX_FILE, Name, file_path, patch, sha256};
use drip_release::Went;

use crate::{Channel, MAIN, State, Store, pack};

/// Which modules a phone in one build group may come from.
#[derive(Default)]
pub struct Bases {
    channel: Vec<Name>,
    other: Vec<Name>,
    inside: BTreeSet<Name>,
}

impl Bases {
    /// Adds one earlier module, newest first. Keep five different ones on the channel
    /// and five on the way into or out of a preview. Store builds count separately.
    pub fn add(&mut self, name: Name, inside: bool, same_channel: bool) {
        if inside {
            self.inside.insert(name);
        } else {
            let recent = if same_channel {
                &mut self.channel
            } else {
                &mut self.other
            };
            if recent.len() < 5 && !recent.contains(&name) {
                recent.push(name);
            }
        }
    }

    /// Writes only patches smaller than the plain file and at most 70% of its gzip size.
    /// A failed or interrupted write can cost a phone only the whole download.
    pub fn write(
        self,
        store: &dyn Store,
        to: Name,
        read: impl Fn(Name) -> Option<Vec<u8>>,
        until: Option<Instant>,
    ) {
        let mut seen = BTreeSet::from([to]);
        let mut target = None;
        for from in self
            .channel
            .into_iter()
            .chain(self.inside)
            .chain(self.other)
        {
            if until.is_some_and(|end| Instant::now() >= end) {
                break;
            }
            if !seen.insert(from) {
                continue;
            }
            let path = patch::path(from, to);
            let packed_path = format!("{path}.gz");
            if !matches!(store.meta(&packed_path), Ok(None)) {
                continue;
            }
            if target.is_none() {
                let Some(bytes) = read(to).filter(|it| valid(it, to)) else {
                    return;
                };
                let Ok(packed) = pack::gzip(&bytes) else {
                    return;
                };
                target = Some((bytes, packed.len()));
            }
            let Some((bytes, size)) = &target else { return };
            let Some(base) = read(from).filter(|it| valid(it, from)) else {
                continue;
            };
            let plain = patch::make(&base, bytes);
            if plain.len() >= bytes.len() {
                continue;
            }
            let Ok(packed) = pack::gzip(&plain) else {
                continue;
            };
            if packed.len() >= bytes.len() || packed.len() * 10 > size * 7 {
                continue;
            }
            // Store::create syncs a separate file before giving it its final name, or
            // puts a complete object if absent. Publish the phone's .gz last.
            if store.create(&path, &plain).is_ok() {
                let _ = store.create(&packed_path, &packed);
            }
        }
    }
}

fn valid(bytes: &[u8], name: Name) -> bool {
    bytes.len() <= MAX_FILE as usize && sha256(bytes) == name
}

fn had(channel: &Channel, number: u64) -> bool {
    channel.had.contains(&number)
        || channel.stopped.contains(&number)
        || channel
            .going
            .as_ref()
            .is_some_and(|it| it.release == number)
}

/// Only after winning the place in the log. The old papers are already in memory from
/// checking the slip. No lock on the book is held while reading or packing modules.
pub(crate) fn landed(
    store: &dyn Store,
    state: &State,
    channels: &[Channel],
    paper: impl Fn(Name) -> Result<Vec<u8>, String>,
) {
    let Some((&number, (_, slip))) = state.slips.last_key_value() else {
        return;
    };
    let until = Instant::now() + Duration::from_secs(5);
    for listed in &slip.lists {
        if !matches!(listed.went, Went::Air(_)) {
            continue;
        }
        let Some(list) = slip
            .list(listed.list, &paper)
            .ok()
            .and_then(|bytes| List::decode(&bytes).ok())
        else {
            continue;
        };
        let [target] = list.files.as_slice() else {
            continue;
        };
        if target.size <= 82 {
            continue;
        }
        for channel in channels {
            let mut bases = Bases::default();
            for (&before, (_, old)) in state.slips.range(..number).rev() {
                if Instant::now() >= until {
                    return;
                }
                let same = had(channel, before);
                let other = if slip.preview.is_some() {
                    state
                        .channels
                        .get(MAIN)
                        .is_some_and(|main| had(main, before))
                } else {
                    old.preview.is_some()
                };
                for item in &old.lists {
                    let inside = item.went == Went::Inside;
                    if !inside && !(matches!(item.went, Went::Air(_)) && (same || other)) {
                        continue;
                    }
                    if let Ok(bytes) = old.list(item.list, &paper)
                        && let Ok(base) = List::decode(&bytes)
                        && base.made_for == list.made_for
                        && let [file] = base.files.as_slice()
                        && file.name != target.name
                    {
                        bases.add(file.name, inside, same);
                    }
                }
            }
            bases.write(
                store,
                target.name,
                |name| {
                    store
                        .read(&file_path(name), MAX_FILE as usize)
                        .ok()
                        .flatten()
                },
                Some(until),
            );
        }
    }
}
