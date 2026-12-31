//! What a developer sends to the release server with each release: a slip that says what belongs to it, signed with the key of the app.
//! [`take`] decides whether a server takes it, and whoever fetches the releases of others checks them by the same slips.
//! `docs/server.md` has the bytes.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::{self, Write};

use drip_code::{check, decode, is_older};
use drip_engine::release::{
    File, Key, List, MAX_SIGNATURE, Name, Signer, Verify, accept, is_slug, lacks, open,
    saved_changes, sha256,
};

use crate::{BackTo, Build, History, back, runs, same_content, when};

/// The most bytes of a signed slip. One with a list for each of 200 kinds of builds has less.
pub const MAX_SLIP: usize = 64 << 10;
/// The most characters in the name of who sent it.
const MAX_BY: usize = 60;

/// One release, with everything of it that another developer needs. Only the lines of a bug aren't in it, because the sources are in those.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Slip {
    pub app: String,
    pub number: u64,
    pub version: String,
    /// When it was made, in seconds since 1970.
    pub at: u64,
    /// Who sent it, as they call themselves.
    pub by: String,
    /// The SHA-256 of the signed slip before this one. So the newest signature is good for all of them, and nobody can send without
    /// having seen the newest.
    pub after: Option<Name>,
    pub back_to: Option<BackTo>,
    /// The preview slug if `drip preview` made this release (`preview/<slug>`). Never set with `back_to` or `refresh_of`.
    pub preview: Option<String>,
    /// The underlying release number if `drip release --refresh` made this release. Never set with `back_to` or `preview`.
    pub refresh_of: Option<u64>,
    pub lists: Vec<Listed>,
    /// The way back from each list over the air, when it was signed too: its name, and that of the list with its signature.
    pub ways_back: Vec<(Name, Name)>,
    /// The build for the store that came with it: its number, its list, and what its native halves contain.
    pub build: Option<(u32, Name, Name)>,
}

/// A list in `release/sent`, by the SHA-256 of its bytes.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Listed {
    pub list: Name,
    pub went: Went,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Went {
    /// Over the air. The SHA-256 of the list with its signature.
    Air(Name),
    /// Only inside the build for the store.
    Inside,
    /// Phones that nobody has any more got it, or it had a first key that doesn't count any more. It's only there to compare with, and to
    /// go back to.
    Past,
}

impl Slip {
    /// The release whose code this slip carries.
    pub fn code(&self) -> u64 {
        match self.back_to {
            Some(BackTo::Release(to)) => to,
            _ => self.refresh_of.unwrap_or(self.number),
        }
    }

    pub fn encode(&self) -> String {
        let mut out = format!(
            "drip slip 1\napp {}\nnumber {}\nversion {}\nat {}\nby {}\n",
            self.app, self.number, self.version, self.at, self.by
        );
        if let Some(after) = self.after {
            let _ = writeln!(out, "after {after}");
        }
        if let Some(back) = self.back_to {
            let _ = writeln!(out, "back to {back}");
        }
        if let Some(slug) = &self.preview {
            let _ = writeln!(out, "preview {slug}");
        }
        if let Some(of) = self.refresh_of {
            let _ = writeln!(out, "refresh of {of}");
        }
        for Listed { list, went } in &self.lists {
            let _ = match went {
                Went::Air(signed) => writeln!(out, "air {list} {signed}"),
                Went::Inside => writeln!(out, "inside {list}"),
                Went::Past => writeln!(out, "past {list}"),
            };
        }
        for (list, signed) in &self.ways_back {
            let _ = writeln!(out, "way_back {list} {signed}");
        }
        if let Some((number, list, native)) = &self.build {
            let _ = writeln!(out, "build {number} {list} {native}");
        }
        out
    }

    /// Never panics. There is one way to write each slip, so one that would be written differently isn't one.
    pub fn decode(bytes: &[u8]) -> Option<Slip> {
        let text = str::from_utf8(bytes).ok()?;
        let mut lines = text.lines();
        if lines.next()? != "drip slip 1" {
            return None;
        }
        let mut slip = Slip::default();
        for line in lines {
            let (what, rest) = line.split_once(' ')?;
            let mut words = rest.split(' ');
            let mut name = || Name::read(words.next()?);
            match what {
                "app" => slip.app = rest.into(),
                "number" => slip.number = rest.parse().ok()?,
                "version" => slip.version = rest.into(),
                "at" => slip.at = rest.parse().ok()?,
                "by" => slip.by = rest.into(),
                "after" => slip.after = Some(name()?),
                "back" => {
                    slip.back_to = Some(BackTo::read(rest.strip_prefix("to ")?)?);
                }
                "preview" => {
                    if !is_slug(rest) {
                        return None;
                    }
                    slip.preview = Some(rest.into());
                }
                "refresh" => {
                    let of: u64 = rest.strip_prefix("of ")?.parse().ok()?;
                    if of == 0 || of >= slip.number {
                        return None;
                    }
                    slip.refresh_of = Some(of);
                }
                "air" => slip.lists.push(Listed {
                    list: name()?,
                    went: Went::Air(name()?),
                }),
                "inside" => slip.lists.push(Listed {
                    list: name()?,
                    went: Went::Inside,
                }),
                "past" => slip.lists.push(Listed {
                    list: name()?,
                    went: Went::Past,
                }),
                "way_back" => slip.ways_back.push((name()?, name()?)),
                "build" => {
                    let number = words.next()?.parse().ok()?;
                    let mut name = || Name::read(words.next()?);
                    slip.build = Some((number, name()?, name()?));
                }
                _ => return None,
            }
        }
        let shown = |text: &str| !text.is_empty() && !text.contains(char::is_control);
        let kinds = usize::from(slip.back_to.is_some())
            + usize::from(slip.preview.is_some())
            + usize::from(slip.refresh_of.is_some());
        let good = shown(&slip.app) && shown(&slip.version) && shown(&slip.by) && kinds <= 1;
        (good && slip.by.chars().count() <= MAX_BY && slip.encode() == text).then_some(slip)
    }

    /// Every paper that the server keeps for it, by its SHA-256.
    pub fn papers(&self) -> BTreeSet<Name> {
        let lists = self.lists.iter().filter_map(|it| match it.went {
            Went::Air(signed) => Some(signed),
            // The same list went over the air too, and has its signature there.
            Went::Inside if self.air(it.list).is_some() => None,
            Went::Inside | Went::Past => Some(it.list),
        });
        let build = self.build.iter().flat_map(|it| [it.1, it.2]);
        let ways_back = self.ways_back.iter().map(|it| it.1);
        lists.chain(ways_back).chain(build).collect()
    }

    fn air(&self, list: Name) -> Option<Name> {
        self.lists.iter().find_map(|it| match it.went {
            Went::Air(signed) if it.list == list => Some(signed),
            _ => None,
        })
    }

    /// The bytes of one of its lists, as they are in `release/sent`. `paper` gives a paper by its name.
    pub fn list(
        &self,
        list: Name,
        paper: impl Fn(Name) -> Result<Vec<u8>, String>,
    ) -> Result<Vec<u8>, String> {
        let bytes = match self.air(list) {
            Some(signed) => unsigned(&paper(signed)?).map(<[u8]>::to_vec),
            None => Some(paper(list)?),
        };
        let good = bytes.filter(|it| sha256(it) == list);
        good.ok_or_else(|| format!("The list {list} of release {} is damaged", self.number))
    }
}

/// The name to write into a slip: one line that isn't too long.
pub fn called(name: &str) -> String {
    let name = name.trim().chars().filter(|it| !it.is_control());
    let name: String = name.take(MAX_BY).collect();
    let name = name.trim();
    if name.is_empty() { "somebody" } else { name }.into()
}

/// What follows the signature, which nobody looks at here.
pub fn unsigned(signed: &[u8]) -> Option<&[u8]> {
    let (length, rest) = signed.split_first_chunk()?;
    rest.get(u32::from_le_bytes(*length) as usize..)
}

/// Which key signed these bytes, and what they are without the signature. Nothing else looks at them before that.
pub fn signed_by<'a>(
    signed: &'a [u8],
    first: &[u8],
    second: &[u8],
    verify: &Verify,
) -> Option<(Signer, &'a [u8])> {
    let (length, rest) = signed.split_first_chunk()?;
    let length = u32::from_le_bytes(*length) as usize;
    if length > MAX_SIGNATURE {
        return None;
    }
    let (signature, bytes) = rest.split_at_checked(length)?;
    if verify(first, bytes, signature) {
        Some((Signer::First, bytes))
    } else if verify(second, bytes, signature) {
        Some((Signer::Second, bytes))
    } else {
        None
    }
}

/// What somebody with the key signs to read the releases of an app and to send parts of a new one, until this time.
pub fn permission(app: &str, until: u64) -> String {
    format!("drip permission 1\napp {app}\nuntil {until}\n")
}

/// Whether this list went to a build over the air when it was made. `past` has all lists.
pub fn went_by_air(builds: &[Build], past: &[List], history: &History, list: &List) -> bool {
    if history.is_preview(list.number) || history.is_refresh(list.number) {
        return true;
    }
    let before: Vec<List> = past
        .iter()
        .filter(|it| it.number < list.number)
        .cloned()
        .collect();
    builds.iter().any(|build| {
        let inside = &build.app.list;
        inside.number < list.number
            && inside.short_name() == list.made_for
            && !same_content(runs(build, &before, history), list)
    })
}

/// What a server knows of an app.
pub struct Known<'a> {
    pub app: &'a str,
    /// The first key that counts now.
    pub key: &'a Key,
    pub second: &'a [u8],
    /// Every slip so far, by the number of its release, with the SHA-256 of its signed bytes.
    pub slips: &'a BTreeMap<u64, (Name, Slip)>,
    /// The releases that a channel has taken back.
    pub taken_back: &'a BTreeSet<u64>,
}

/// What came of a slip that is right.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Took {
    /// Checked plugin declarations from each list, including store-only releases.
    pub exports: Vec<Vec<drip_code::exports::Export>>,
    pub slip: Slip,
    /// The first key from now on.
    pub key: Key,
    pub air: Vec<Air>,
    /// What takes phones back from this release, for whoever runs the server to use later.
    pub ways_back: Vec<AirBack>,
    /// The bytes of the modules that no release before had.
    pub room: u64,
}

/// A signed list for the builds with this short name, whose first key was replaced so often.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Air {
    pub short_name: String,
    pub from: u32,
    pub to: u32,
    pub signed: Name,
}

/// The signed way back from a release, for the builds that got it.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct AirBack {
    pub air: Air,
    /// The release whose code runs then, or 0 for the one inside the app.
    pub leads_to: u64,
}

/// Why a server doesn't take a slip.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Refused {
    /// Nobody with the key of the app signed it. Nothing more is said.
    Signature,
    /// Somebody else was faster. This is the newest release, or the other one with the same number.
    Later {
        number: u64,
        by: String,
        at: u64,
    },
    Wrong(String),
}

impl fmt::Display for Refused {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Refused::Signature => write!(f, "The signature isn't from the key of this app"),
            Refused::Later { number, by, at } => {
                write!(
                    f,
                    "Release {number} is there already. {by} made it on {}",
                    when(*at)
                )
            }
            Refused::Wrong(why) => write!(f, "{why}"),
        }
    }
}

fn wrong<T>(why: impl Into<String>) -> Result<T, Refused> {
    Err(Refused::Wrong(why.into()))
}

/// Decides whether a release may go to phones, as the developer's computer and each phone do. `paper` and `file` give what was sent before,
/// by its SHA-256. Without an answer, this very release is there already.
pub fn take(
    known: &Known,
    signed: &[u8],
    verify: &Verify,
    paper: impl Fn(Name) -> Result<Vec<u8>, String>,
    file: impl Fn(Name) -> Result<Vec<u8>, String>,
) -> Result<Option<Took>, Refused> {
    let by = signed_by(signed, &known.key.public, known.second, verify);
    let (signer, text) = by.ok_or(Refused::Signature)?;
    let Some(slip) = Slip::decode(text) else {
        return wrong("This isn't the slip of a release");
    };
    if slip.app != known.app {
        return wrong(format!("This is a release of {}", slip.app));
    }
    let later = |slip: &Slip| Refused::Later {
        number: slip.number,
        by: slip.by.clone(),
        at: slip.at,
    };
    if let Some((_, other)) = known.slips.get(&slip.number) {
        // Sent again, because nobody heard the answer.
        return if other.encode().as_bytes() == text {
            Ok(None)
        } else {
            Err(later(other))
        };
    }
    let newest = known.slips.last_key_value().map(|it| it.1);
    match newest {
        Some((name, newest)) if slip.after != Some(*name) || slip.number < newest.number => {
            return Err(later(newest));
        }
        None if slip.after.is_some() => {
            return wrong("It comes after a release that this server doesn't have");
        }
        _ => {}
    }

    let read = |slip: &Slip, name: Name| {
        let bytes = slip.list(name, &paper).map_err(Refused::Wrong)?;
        List::decode(&bytes).map_err(|why| Refused::Wrong(format!("The list {name}: {why}")))
    };
    let mut lists = vec![];
    for it in &slip.lists {
        let list = read(&slip, it.list)?;
        if list.app != slip.app || list.number != slip.number {
            return wrong(format!("The list {} is of another release", it.list));
        }
        if list.way_back.is_some() || list.preview != slip.preview {
            return wrong(format!("The list {} isn't what the slip says", it.list));
        }
        lists.push((it.went, list));
    }
    let current = lists.iter().filter(|it| it.0 != Went::Past);
    let mut keys = current.map(|it| &it.1.key);
    let key = match (signer, keys.next()) {
        (Signer::First, _) => known.key.clone(),
        // One after the other, so that no turn is ever skipped and nobody uses them up.
        (Signer::Second, Some(new)) if Some(new.turn) == known.key.turn.checked_add(1) => {
            if slip.preview.is_some() {
                return wrong("A preview release can't change the first key");
            }
            if slip.refresh_of.is_some() {
                return wrong("A refresh release can't change the first key");
            }
            new.clone()
        }
        _ => return wrong("The second key only signs the release that brings the next first key"),
    };
    if slip.preview.is_some() {
        if slip.build.is_some() {
            return wrong("A preview release can't carry a store build");
        }
        if !lists.iter().all(|(went, _)| matches!(went, Went::Air(_))) {
            return wrong("A preview release can only carry over-the-air lists");
        }
    }
    if let Some(of) = slip.refresh_of {
        if slip.build.is_some() {
            return wrong("A refresh release can't carry a store build");
        }
        if !lists.iter().all(|(went, _)| matches!(went, Went::Air(_))) {
            return wrong("A refresh release can only carry over-the-air lists");
        }
        let Some((_, base)) = known.slips.get(&of) else {
            return wrong(format!(
                "Can't refresh release {of}: it isn't on this server"
            ));
        };
        if base.preview.is_some() {
            return wrong("A preview release can't be refreshed");
        }
        let latest = known
            .slips
            .values()
            .rev()
            .map(|(_, slip)| slip)
            .find(|it| it.preview.is_none());
        if latest.is_none_or(|it| it.code() != of) {
            return wrong("Only the newest release can be refreshed");
        }
    }
    let mut olds = vec![];
    let mut current = BTreeMap::new();
    let mut builds = vec![];
    for (_, old) in known.slips.values() {
        for it in &old.lists {
            let list = read(old, it.list)?;
            if slip.refresh_of.is_some() && old.preview.is_none() {
                current.insert(list.made_for.clone(), olds.len());
            }
            olds.push(list);
        }
        if let Some((number, list, _)) = old.build {
            builds.push((number, read(old, list)?));
        }
    }
    let mut files = BTreeMap::new();
    for (_, list) in &lists {
        files.extend(list.files.iter().map(|it| (it.name, u64::from(it.size))));
        files.extend(
            list.air_assets
                .values()
                .map(|it| (it.name, u64::from(it.size))),
        );
    }
    for it in olds.iter().flat_map(|it| &it.files) {
        files.remove(&it.name);
    }
    for it in olds.iter().flat_map(|it| it.air_assets.values()) {
        files.remove(&it.name);
    }
    // A phone with a new key has forgotten what came with an older one, and doesn't compare with it either.
    let originals = olds;
    let olds = originals
        .iter()
        .filter(|it| it.key == key)
        .chain(builds.iter().map(|it| &it.1));

    let mut air = vec![];
    for (went, list) in &lists {
        if *went == Went::Past {
            continue;
        }
        if *went == Went::Inside && list.to_app {
            return wrong("A list inside a build can't be back to the app");
        }
        if matches!(went, Went::Air(_)) {
            if slip.refresh_of.is_some() {
                let Some(at) = current.remove(&list.made_for) else {
                    return wrong(format!(
                        "No list left to refresh for build {}",
                        list.made_for
                    ));
                };
                let mut previous = originals[at].clone();
                previous.number = list.number;
                previous.made_at = list.made_at;
                previous.data.clone_from(&list.data);
                if previous != *list {
                    return wrong("A refresh list may only change the number, date and data");
                }
            } else {
                match (slip.back_to, list.to_app) {
                    (Some(BackTo::App), false) => {
                        return wrong("A `back to app` slip can only carry lists back to the app");
                    }
                    (other, true) if other != Some(BackTo::App) => {
                        return wrong("A list back to the app needs `back to app` in its slip");
                    }
                    _ => {}
                }
            }
        }
        // A build from before a new key came along when its app is new on the server.
        let older = *went == Went::Inside && list.key.turn < key.turn;
        if list.key != key && !older {
            return wrong("A list names another first key than the one that counts");
        }
        for old in olds.clone() {
            if let Some(why) = saved_changes(old, list).first() {
                return wrong(format!(
                    "saved {why}, unlike in release {}. Phones that have it would refuse this one",
                    old.number
                ));
            }
        }
        if let Went::Air(name) = went {
            let bytes = paper(*name).map_err(Refused::Wrong)?;
            let opened = open(&bytes, &key.public, known.second, verify);
            let (signer, ..) = opened.map_err(|why| Refused::Wrong(why.to_string()))?;
            air.push(air_for(&builds, list, &key, signer, *name)?);
        }
    }
    if let Some((number, name, native)) = slip.build {
        if slip.back_to == Some(BackTo::App) {
            return wrong("A `back to app` release can't carry a store build");
        }
        let build = read(&slip, name)?;
        let inside = lists.iter().find(|it| it.0 == Went::Inside);
        let fits = inside.is_some_and(|(_, list)| {
            list.files == build.files
                && list.air_assets == build.air_assets
                && list.key == build.key
                && lacks(&build, list).is_empty()
                && list.saved == build.saved
        });
        let own = (&build.app, build.number) == (&slip.app, slip.number)
            && build.made_for == build.short_name();
        if !fits || !own || builds.iter().any(|it| it.0 >= number) {
            return wrong(format!("Build {number} doesn't fit this release"));
        }
        paper(native).map_err(Refused::Wrong)?;
    } else if lists.iter().any(|it| it.0 == Went::Inside) {
        return wrong("A list is inside a build that isn't named");
    }
    if lists.is_empty() {
        return wrong("Nothing is in this release");
    }
    for (_, list) in &lists {
        for it in &list.files {
            let bytes = back::whole(it, file(it.name)).map_err(Refused::Wrong)?;
            // One server has apps of several versions of Drip. The `drip` that made it has checked it, and the phone does it again.
            if is_older(&bytes) {
                continue;
            }
            let checked = decode(&bytes).and_then(check);
            checked.map_err(|why| Refused::Wrong(format!("The file {}: {}", it.name, why.why)))?;
        }
        let mut checked_air = BTreeSet::new();
        for asset in list.air_assets.values() {
            if checked_air.insert(asset.name) {
                let desc = File {
                    name: asset.name,
                    size: asset.size,
                };
                back::whole(&desc, file(asset.name)).map_err(Refused::Wrong)?;
            }
        }
    }
    let mut ways_back = vec![];
    for &(name, signed) in &slip.ways_back {
        let bytes = paper(signed).map_err(Refused::Wrong)?;
        let back = way_back(known, &slip, &key, &lists, &bytes, name, verify)?;
        let all = originals.iter().chain(builds.iter().map(|it| &it.1));
        let mut all = all.filter(|it| it.preview.is_none());
        let (files, air_assets) = (&back.files, &back.air_assets);
        if !files
            .iter()
            .all(|it| all.clone().any(|old| old.files.contains(it)))
            || !air_assets
                .iter()
                .all(|(path, it)| all.any(|old| old.air_assets.get(path) == Some(it)))
        {
            return wrong("A way back can only lead to what an older release has");
        }
        for it in files {
            back::whole(it, file(it.name)).map_err(Refused::Wrong)?;
        }
        for it in air_assets.values() {
            let picture = File {
                name: it.name,
                size: it.size,
            };
            back::whole(&picture, file(it.name)).map_err(Refused::Wrong)?;
        }
        if ways_back
            .iter()
            .any(|it: &AirBack| it.air.short_name == back.made_for)
        {
            return wrong("There are two ways back for the same builds");
        }
        // Whoever runs it reads what any release before it has saved, and this one too.
        for old in olds.clone().chain(lists.iter().map(|it| &it.1)) {
            if let Some(why) = saved_changes(old, &back).first() {
                return wrong(format!(
                    "saved {why}, unlike in release {}. The way back can't read that",
                    old.number
                ));
            }
        }
        ways_back.push(AirBack {
            air: way_back_for(&builds, &lists, &back, &key, signed)?,
            leads_to: back.way_back.map_or(0, |it| it.to),
        });
    }
    Ok(Some(Took {
        ways_back,
        exports: lists.into_iter().map(|(_, list)| list.exports).collect(),
        slip,
        key,
        air,
        room: files.values().sum(),
    }))
}

/// The way back with this name, when it's from this very release and nothing in it can be meant for something else.
fn way_back(
    known: &Known,
    slip: &Slip,
    key: &Key,
    lists: &[(Went, List)],
    bytes: &[u8],
    name: Name,
    verify: &Verify,
) -> Result<List, Refused> {
    if slip.back_to.is_some() {
        return wrong("A rollback has no way back");
    }
    let opened = open(bytes, &key.public, known.second, verify);
    let (signer, is, back) = opened.map_err(|why| Refused::Wrong(why.to_string()))?;
    if signer != Signer::First || is != name || back.key != *key {
        return wrong("Only the first key signs a way back");
    }
    let from = back.way_back.filter(|it| it.from == slip.number);
    let from = from.ok_or(Refused::Wrong("A way back is from another release".into()))?;
    if back.app != slip.app || back.preview != slip.preview {
        return wrong("A way back is of another release");
    }
    let to = known.slips.get(&from.to);
    if from.to != 0 && to.is_none_or(|(_, to)| to.preview.is_some()) {
        return wrong(format!(
            "A way back leads to release {}, which isn't on this server",
            from.to
        ));
    }
    if known.taken_back.contains(&from.to) {
        return wrong(format!(
            "A way back leads to release {}, which was taken back",
            from.to
        ));
    }
    let air = lists
        .iter()
        .find(|(went, it)| matches!(went, Went::Air(_)) && it.made_for == back.made_for);
    if air.is_none() {
        return wrong("A way back is for builds that get nothing from this release");
    }
    Ok(back)
}

/// Asks each build with its short name, as a phone would that has this release or the one before it.
fn way_back_for(
    builds: &[(u32, List)],
    lists: &[(Went, List)],
    back: &List,
    key: &Key,
    signed: Name,
) -> Result<Air, Refused> {
    let ours = builds
        .iter()
        .filter(|(_, inside)| inside.short_name() == back.made_for);
    for (number, inside) in ours {
        let refuses =
            |why| Refused::Wrong(format!("Build {number} would refuse a way back: {why}"));
        for (_, from) in lists.iter().filter(|it| it.1.made_for == back.made_for) {
            accept(inside, from, key, Signer::First, back).map_err(refuses)?;
            if back.code(inside) == from.code(inside) {
                return wrong("A way back leads to the code of the very release");
            }
        }
    }
    Ok(Air {
        short_name: back.made_for.clone(),
        from: key.turn,
        to: key.turn,
        signed,
    })
}

/// Asks each build with this short name, as a phone would.
fn air_for(
    builds: &[(u32, List)],
    list: &List,
    key: &Key,
    signer: Signer,
    signed: Name,
) -> Result<Air, Refused> {
    let ours = builds.iter().filter(|(_, inside)| {
        inside.short_name() == list.made_for
            && (signer == Signer::First || inside.key.turn < key.turn)
    });
    let mut some = false;
    for (number, inside) in ours {
        some = true;
        let counts = match signer {
            Signer::First => key,
            Signer::Second => &inside.key,
        };
        accept(inside, inside, counts, signer, list)
            .map_err(|why| Refused::Wrong(format!("Build {number} would refuse it: {why}")))?;
    }
    if !some {
        return wrong(format!("No build has the short name {}", list.made_for));
    }
    let (from, to) = match signer {
        Signer::First => (key.turn, key.turn),
        Signer::Second => (0, key.turn - 1),
    };
    Ok(Air {
        short_name: list.made_for.clone(),
        from,
        to,
        signed,
    })
}
