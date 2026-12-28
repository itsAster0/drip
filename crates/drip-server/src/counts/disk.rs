//! A part belongs to one writer. A snapshot names every part already counted,
//! including those that could reappear after a lost acknowledgement.
use super::*;
use crate::Store;
use std::io::{self, ErrorKind};

const FILES: usize = 8192;

fn string(out: &mut Vec<u8>, s: &str) {
    out.extend((s.len() as u16).to_le_bytes());
    out.extend(s.as_bytes());
}

pub(super) fn encode(day: &Day, parts: &BTreeSet<String>) -> Vec<u8> {
    let mut out = b"DC2".to_vec();
    for n in [
        parts.len(),
        day.rows.len(),
        day.people.len(),
        day.bad_people.len(),
        day.undone.len(),
    ] {
        out.extend((n as u16).to_le_bytes())
    }
    for name in parts {
        string(&mut out, name)
    }
    for ((release, build, channel), t) in &day.rows {
        out.extend(release.to_le_bytes());
        string(&mut out, build);
        string(&mut out, channel);
        for v in t.n {
            out.extend(v.to_le_bytes())
        }
        out.extend((t.bugs.len() as u16).to_le_bytes());
        for (place, n) in &t.bugs {
            string(&mut out, place);
            out.extend(n.to_le_bytes())
        }
    }
    for (release, sketch) in day.people.iter().chain(&day.bad_people) {
        out.extend(release.to_le_bytes());
        match sketch {
            Sketch::Exact(values) => {
                out.extend((values.len() as u16).to_le_bytes());
                for v in values {
                    out.extend(v.to_le_bytes())
                }
            }
            Sketch::Large(r) => {
                out.extend(4096u16.to_le_bytes());
                out.extend_from_slice(r.as_slice())
            }
        }
    }
    for (release, n) in &day.undone {
        out.extend(release.to_le_bytes());
        out.extend(n.to_le_bytes())
    }
    out.extend(sha256(&out).0);
    out
}

struct Input<'a>(&'a [u8]);
impl<'a> Input<'a> {
    fn bytes<const N: usize>(&mut self) -> Option<&'a [u8; N]> {
        self.0.split_off(..N)?.try_into().ok()
    }
    fn n(&mut self) -> Option<u64> {
        Some(u64::from_le_bytes(*self.bytes()?))
    }
    fn len(&mut self, max: usize) -> Option<usize> {
        let n = u16::from_le_bytes(*self.bytes()?) as usize;
        (n <= max).then_some(n)
    }
    fn text(&mut self, max: usize) -> Option<&'a str> {
        let n = self.len(max)?;
        str::from_utf8(self.0.split_off(..n)?).ok()
    }
}

fn part(name: &str) -> bool {
    let Some((node, seq)) = name.strip_prefix("part-").and_then(|s| s.split_once('-')) else {
        return false;
    };
    hex(node, 16) && seq.len() <= 20 && number(seq).is_some()
}
fn snap(name: &str) -> Option<u64> {
    let n = number(name.strip_prefix("snap-")?)?;
    (n > 0 && name == format!("snap-{n}")).then_some(n)
}

pub(super) fn decode(bytes: &[u8]) -> Option<(Day, BTreeSet<String>)> {
    if bytes.len() > FILE_LIMIT {
        return None;
    }
    let (data, check) = bytes.split_last_chunk::<32>()?;
    if &sha256(data).0 != check {
        return None;
    }
    // Files from before 29 December 2026 don't say which phones had a bad start. They go away after `counts_days`.
    let old = data.strip_prefix(b"DC1");
    let mut input = Input(old.or_else(|| data.strip_prefix(b"DC2"))?);
    let mut day = Day::default();
    let mut parts = BTreeSet::new();
    let (files, rows, people) = (input.len(FILES)?, input.len(GROUPS)?, input.len(GROUPS)?);
    let bad_people = if old.is_some() { 0 } else { input.len(GROUPS)? };
    let undone = input.len(GROUPS)?;
    for _ in 0..files {
        let name = input.text(42)?;
        if !part(name) || !parts.insert(name.into()) {
            return None;
        }
    }
    for _ in 0..rows {
        let (r, b, c) = (input.n()?, input.text(16)?, input.text(30)?);
        if !b.is_empty() && !hex(b, 16) || !c.is_empty() && !is_channel(c) {
            return None;
        }
        let mut t = Totals::default();
        for v in &mut t.n {
            *v = input.n()?;
            if *v > 1 << 52 {
                return None;
            }
        }
        for _ in 0..input.len(64)? {
            let name = input.text(256)?;
            if !place(name) || t.bugs.insert(name.into(), input.n()?).is_some() {
                return None;
            }
        }
        if !t.valid() || day.rows.insert((r, b.into(), c.into()), t).is_some() {
            return None;
        }
    }
    for at in 0..people + bad_people {
        let r = input.n()?;
        let sketch = match input.len(4096)? {
            4096 => {
                let regs = input.bytes::<4096>()?;
                if regs.iter().any(|&v| v > 53) {
                    return None;
                }
                Sketch::Large(Box::new(*regs))
            }
            n @ 0..=256 => {
                let mut values = Vec::new();
                for _ in 0..n {
                    let v = input.n()?;
                    if values.last().is_some_and(|&old| old >= v) {
                        return None;
                    }
                    values.push(v)
                }
                Sketch::Exact(values)
            }
            _ => return None,
        };
        let to = if at < people {
            &mut day.people
        } else {
            &mut day.bad_people
        };
        if to.insert(r, sketch).is_some() {
            return None;
        }
    }
    for _ in 0..undone {
        let (r, n) = (input.n()?, input.n()?);
        if r == 0 || n == 0 || n > 1 << 52 || day.undone.insert(r, n).is_some() {
            return None;
        }
    }
    input.0.is_empty().then_some((day, parts))
}

fn invalid() -> io::Error {
    ErrorKind::InvalidData.into()
}

#[derive(Default)]
struct Read {
    data: Day,
    version: u64,
    folded: BTreeSet<String>,
    obsolete: Vec<String>,
    new: usize,
}

fn load(store: &dyn Store, path: &str, names: &[String]) -> io::Result<Read> {
    let mut all = Read::default();
    let version = names.iter().filter_map(|n| snap(n)).max().unwrap_or(0);
    let get = |name: &str| {
        let bytes = store
            .read(&format!("{path}/{name}"))?
            .ok_or(ErrorKind::NotFound)?;
        decode(&bytes).ok_or_else(invalid)
    };
    if version > 0 {
        (all.data, all.folded) = get(&format!("snap-{version}"))?;
        all.version = version;
    }
    for name in names {
        if part(name) {
            if all.folded.len() >= FILES && !all.folded.contains(name) {
                return Err(invalid());
            }
            if all.folded.insert(name.clone()) {
                let (day, parts) = get(name)?;
                if !parts.is_empty() {
                    return Err(invalid());
                }
                all.data.join(&day);
                all.new += 1;
            }
            all.obsolete.push(name.clone());
        } else if snap(name).is_some_and(|n| n < version) {
            all.obsolete.push(name.clone())
        }
    }
    Ok(all)
}

fn current(store: &dyn Store, path: &str) -> io::Result<Read> {
    let once = || load(store, path, &store.list(path)?);
    match once() {
        Err(e) if e.kind() == ErrorKind::NotFound => once(),
        result => result,
    }
}

pub(super) fn read(store: &dyn Store, path: &str) -> io::Result<Day> {
    Ok(current(store, path)?.data)
}

pub(super) fn compact(store: &dyn Store, path: &str) -> io::Result<()> {
    let all = current(store, path)?;
    let mut version = all.version;
    if all.new != 0 {
        version = version.checked_add(1).ok_or_else(invalid)?;
        let bytes = encode(&all.data, &all.folded);
        if decode(&bytes).is_none() {
            return Err(invalid());
        }
        if !store.create(&format!("{path}/snap-{version}"), &bytes)? {
            return Ok(());
        }
    }
    // A very slow contender may recreate an old snapshot after its successor has
    // removed it. Only the highest generation can authorize a deletion.
    if store.list(path)?.iter().filter_map(|s| snap(s)).max() != Some(version) {
        return Ok(());
    }
    for name in all.obsolete {
        store.remove(&format!("{path}/{name}"))?
    }
    if version > 1 && all.new != 0 {
        store.remove(&format!("{path}/snap-{}", version - 1))?
    }
    Ok(())
}

/// What goes wrong with one file or day doesn't keep the others back. The first trouble is told at the end.
pub(super) fn maintain(store: &dyn Store, oldest: u64) -> io::Result<()> {
    let mut trouble = Ok(());
    let mut folders = BTreeSet::new();
    for path in store.list_deep("counts", 2)? {
        let Some((folder, name)) = path.rsplit_once('/') else {
            continue;
        };
        let Some((app, day)) = folder
            .strip_prefix("counts/")
            .and_then(|s| s.split_once('/'))
        else {
            continue;
        };
        if !is_app(app) || (!part(name) && snap(name).is_none()) {
            continue;
        }
        let Some(day) = date(day) else { continue };
        if day < oldest {
            trouble = trouble.and(store.remove(&path));
        } else if part(name) {
            folders.insert(folder.to_string());
        }
    }
    for path in folders {
        trouble = trouble.and(compact(store, &path));
    }
    trouble
}

pub(super) fn listed(store: &dyn Store, path: &str, names: &[String]) -> io::Result<Day> {
    match load(store, path, names) {
        Err(e) if e.kind() == ErrorKind::NotFound => read(store, path),
        result => Ok(result?.data),
    }
}
