//! Gets a release from a plain web server. The engine has no network, so it says which bytes it wants, and the app's native code
//! asks for them. A script has no part in it: a broken one must not be able to stop its own repair.

use super::etags::{Etags, matching_hash};
use super::patch;
use super::rule::{Facts, NEXT_HEAD, decode_next, preview_slug};
use super::store::Offer;
use super::{Error, File, MAX_LIST, MAX_SIGNATURE, Name, Releases, sha256};

/// The length and the signature come before the list.
const MOST: usize = 4 + MAX_SIGNATURE + MAX_LIST;

/// Where the list for a build is on the server. A phone gets the one that is signed for its first key, so after a change of the key
/// the older phones still find the release that brings the new one.
pub fn list_path(short_name: &str, turn: u32) -> String {
    format!("{short_name}/{turn}.list")
}

/// Where a file of a release is on the server.
pub fn file_path(name: Name) -> String {
    format!("files/{name}")
}

/// Where the pre-packed `gzip` copy of a release file is on the server.
pub fn packed_file_path(name: Name) -> String {
    format!("files/{name}.gz")
}

/// For an app whose server has channels, as `docs/server.md` describes them. The files are in `<app>/<channel>/` there.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Channels {
    /// The one that the app build was made for.
    pub own: String,
    /// The one that the user joined.
    pub joined: Option<String>,
    /// Made once by chance on this phone, and never told to anybody. Without one, a phone is in no share.
    pub chance: Vec<u8>,
    /// What this phone knows about itself locally, for rules in `.next`. Never sent anywhere.
    pub facts: Facts,
}

/// Whether a release that goes to `share` of 100 phones goes to this one. Who is in stays in when the share grows, and for another
/// release it's other phones.
pub fn is_in(chance: &[u8], number: u64, share: u8) -> bool {
    is_in_by(chance, &number.to_le_bytes(), share)
}

/// The same draw for any public key supplied by a plugin. Call only for partial shares.
pub fn is_in_by(chance: &[u8], key: &[u8], share: u8) -> bool {
    if chance.is_empty() {
        return false;
    }
    let mixed = sha256(&[chance, key].concat()).0;
    let first = mixed.first_chunk().expect("it has 32 bytes");
    // Of so many numbers, those left over by the 100 change nothing that could be seen.
    u64::from_le_bytes(*first) % 100 < share.into()
}

/// Bytes that the engine asks for.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Want {
    /// Below the address of the releases.
    pub path: String,
    /// The bytes before this one are here already. When it isn't 0, ask with `Range: bytes=..-`.
    pub from: u64,
    /// Stop reading after so many bytes, whatever the server says.
    pub most: u64,
    /// Another request can take its place. So any error that the server answers with only means that it isn't there.
    pub spare: bool,
    /// True only for the `.list` of a joined preview channel (`preview/<slug>`). Only then does HTTP `410 Gone` end the preview on the phone.
    pub preview_list: bool,
    /// Cached lowercase hex hash (32-hex MD5 or 64-hex SHA-256) for `If-None-Match` on `.list` only.
    pub etag: Option<String>,
}

/// Where a list may be.
struct Place {
    path: String,
    /// The first byte says to how many of 100 phones it goes.
    is_share: bool,
    /// The name of the joined preview (`preview/<slug>`) whose channel this is.
    preview: Option<String>,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Next {
    Get(Want),
    /// The release is whole and runs from the next start on.
    Ready,
    /// The phone has the newest one.
    Nothing,
}

// Each file goes through these in order, skipping the first two when a part is here.
enum Transfer {
    Start,
    Patch(Option<Vec<u8>>),
    Packed,
    Plain,
}

/// One look for an update. After an error it's over, and the next one goes on where it was, also after a restart. When the server
/// has no list for this build, there is nothing to do either.
///
/// With [`Channels`] there can be more than one list, and the newest that this phone may have counts. So neither a share nor a channel that
/// somebody joined can keep a phone from what its own channel has for all.
pub struct Download {
    list: Vec<u8>,
    /// The lists that are still to come. The last one is on its way.
    places: Vec<Place>,
    etags: Etags,
    /// Whether the request currently in flight sent `If-None-Match` (a 304 is only valid then).
    asked_etag: bool,
    chance: Vec<u8>,
    facts: Facts,
    best: Option<(Offer, Option<(String, String)>)>,
    /// Why a list can't be used.
    why: Option<Error>,
    /// What is still missing. The last one is on its way. Nothing before the lists are here.
    files: Option<Vec<File>>,
    transfer: Transfer,
    /// The bytes of all files that were missing, of those that are whole by now, and of the one on its way.
    total: u64,
    done: u64,
    current: u64,
}

impl Download {
    /// The first thing to ask for.
    pub fn new(releases: &Releases, channels: Option<&Channels>) -> (Self, Want) {
        let list = releases.list_path();
        let mut places = Vec::new();
        let mut chance = Vec::new();
        let mut facts = Facts::default();
        if let Some(channels) = channels {
            chance.clone_from(&channels.chance);
            facts.clone_from(&channels.facts);
            let joined = channels.joined.iter().filter(|it| **it != channels.own);
            for channel in [&channels.own].into_iter().chain(joined) {
                let preview = preview_slug(channel).filter(|_| *channel != channels.own);
                let preview = preview.map(String::from);
                let path = format!("{}/{channel}/{list}", releases.app());
                let next = path.strip_suffix(".list").map(|it| format!("{it}.next"));
                places.push(Place {
                    path,
                    is_share: false,
                    preview: preview.clone(),
                });
                // The one with a share is the newer one, so it comes before. A way back is there too, and that one isn't about chance.
                let asks = !chance.is_empty() || releases.has_release();
                if let Some(path) = next.filter(|_| asks) {
                    places.push(Place {
                        path,
                        is_share: true,
                        preview,
                    });
                }
            }
        } else {
            places.push(Place {
                path: list,
                is_share: false,
                preview: None,
            });
        }
        let mut download = Download {
            list: Vec::new(),
            places,
            etags: releases.etags(),
            asked_etag: false,
            chance,
            facts,
            best: None,
            why: None,
            files: None,
            transfer: Transfer::Start,
            total: 0,
            done: 0,
            current: 0,
        };
        let want = download.list_wanted().expect("each look has a list");
        (download, want)
    }

    fn list_wanted(&mut self) -> Option<Want> {
        let place = self.places.last()?;
        let head = if place.is_share { NEXT_HEAD } else { 0 };
        // Only `.list` ever sends `If-None-Match`; `.next` is always fetched whole.
        let etag = (!place.is_share)
            .then(|| self.etags.get(&place.path).map(str::to_string))
            .flatten();
        self.asked_etag = etag.is_some();
        Some(Want {
            path: place.path.clone(),
            from: 0,
            most: (MOST + head) as u64,
            spare: self.places.len() > 1,
            preview_list: !place.is_share && place.preview.is_some(),
            etag,
        })
    }

    /// How many bytes of the missing files are here, and how many there are. Both are 0 before the list is here.
    pub fn progress(&self) -> (u64, u64) {
        (self.done + self.current, self.total)
    }

    /// Some of the bytes that were asked for, in their order. `at` is the place of the first one. A server that sends the whole
    /// file, although only the rest was asked for, begins again with 0. The page of an error has no place here.
    pub fn piece(&mut self, releases: &mut Releases, at: u64, bytes: &[u8]) -> Result<(), Error> {
        let Some(files) = &self.files else {
            if at != self.list.len() as u64 {
                return Err(Error::NotWanted);
            }
            let head = if self.places.last().is_some_and(|it| it.is_share) {
                NEXT_HEAD
            } else {
                0
            };
            let room = (MOST + head).saturating_sub(self.list.len());
            if bytes.len() > room {
                return Err(Error::List("it's too large"));
            }
            self.list.extend(bytes);
            return Ok(());
        };
        let file = files.last().ok_or(Error::NotWanted)?;
        if let Transfer::Patch(patch) = &mut self.transfer {
            // Even a bad piece must leave the look alive for the whole file.
            if let Some(here) = patch {
                if at != here.len() as u64 || bytes.len() >= file.size as usize - here.len() {
                    *patch = None;
                } else {
                    here.extend_from_slice(bytes);
                }
            }
            return Ok(());
        }
        releases.piece(file, at, bytes)?;
        self.current = at + bytes.len() as u64;
        Ok(())
    }

    /// The server has sent everything. A list is checked before any file is asked for, and each file before the next one.
    /// `etag` is the server's `ETag` header (if any) for a `.list` response; it is kept only if it matches the SHA-256 or
    /// MD5 of the received bytes, the signature verified, and the release is `Here` (running now or ready).
    pub fn ended(&mut self, releases: &mut Releases, etag: Option<&str>) -> Result<Next, Error> {
        self.asked_etag = false;
        let Some(files) = &mut self.files else {
            self.compare(releases, etag);
            return self.next_list(releases);
        };
        let file = files.last().cloned().ok_or(Error::NotWanted)?;
        let size = u64::from(file.size);
        let whole = if let Transfer::Patch(bytes) = &self.transfer {
            let made = releases
                .base()
                .zip(bytes.as_deref())
                .ok_or(Error::Damaged)
                .and_then(|((from, base), bytes)| patch::apply(from, base, bytes, file));
            // Only the checked result goes to disk, through the same .new, sync and rename.
            made.and_then(|bytes| releases.file(&bytes))
        } else {
            releases.whole(&file)
        };
        match whole {
            Ok(()) => {
                files.pop();
                self.transfer = Transfer::Start;
                self.done += size;
                self.current = 0;
                self.next_file(releases)
            }
            Err(_) if matches!(self.transfer, Transfer::Patch(_)) => self.next_file(releases),
            // A broken or wrong `.gz` falls back to the plain file once, never looping.
            Err(Error::Damaged | Error::Missing(_))
                if matches!(self.transfer, Transfer::Packed) =>
            {
                releases.abandon_part(&file);
                self.current = 0;
                self.next_file(releases)
            }
            Err(error) => Err(error),
        }
    }

    /// The server answered `304 Not Modified` to a `.list` request that sent `If-None-Match`.
    /// An unsolicited `304` (on `.next`, a file, or a `.list` that sent no `If-None-Match`) fails.
    pub fn unchanged(&mut self, releases: &mut Releases) -> Result<Next, Error> {
        if self.files.is_some() || !self.asked_etag {
            return Err(Error::NotWanted);
        }
        let Some(place) = self.places.last() else {
            return Err(Error::NotWanted);
        };
        if place.is_share {
            return Err(Error::NotWanted);
        }
        self.asked_etag = false;
        self.list.clear();
        self.places.pop();
        self.next_list(releases)
    }

    /// The server hasn't the list or pre-packed file that was asked for.
    pub fn missing(&mut self, releases: &mut Releases) -> Result<Next, Error> {
        self.asked_etag = false;
        if let Some(files) = &self.files {
            if matches!(self.transfer, Transfer::Patch(_)) {
                return self.next_file(releases);
            }
            if !matches!(self.transfer, Transfer::Packed) {
                return Err(Error::NotWanted);
            }
            let file = files.last().cloned().ok_or(Error::NotWanted)?;
            releases.abandon_part(&file);
            self.current = 0;
            return self.next_file(releases);
        }
        if let Some(place) = self.places.pop()
            && !place.is_share
        {
            self.etags.remove(&place.path);
            if self.etags.is_dirty() {
                releases.save_etags(&self.etags);
            }
        }
        self.next_list(releases)
    }

    /// Keeps the list that has come, when it's newer than the best one so far.
    fn compare(&mut self, releases: &mut Releases, etag: Option<&str>) {
        let list = std::mem::take(&mut self.list);
        let Some(Place {
            path,
            is_share,
            preview,
        }) = self.places.pop()
        else {
            return;
        };
        let (share, signed) = if is_share {
            let Some((share, rule, signed)) = decode_next(&list) else {
                return;
            };
            if !rule.fits(&self.facts) {
                return;
            }
            (Some(share), signed)
        } else {
            (None, &list[..])
        };
        let mut store_etag = false;
        match releases.check(signed, preview.as_deref()) {
            Ok(offer) if offer.is_way_back() => {
                // What the same channel has for all is older. When a preview has ended, the next look hears that, once this one is here.
                self.places.pop_if(|_| is_share);
                let is_newer = |(best, _): &(Offer, _)| offer.age() > best.age();
                if self.best.as_ref().is_none_or(is_newer) {
                    self.best = Some((offer, None));
                }
            }
            Ok(offer) => {
                if share.is_some_and(|it| !is_in(&self.chance, offer.number(), it)) {
                    return;
                }
                if share.is_some() {
                    // What the same channel has for all is older.
                    self.places.pop();
                }
                let is_newer = |(best, _): &(Offer, _)| offer.age() > best.age();
                if self.best.as_ref().is_none_or(is_newer) {
                    let list_etag = (!is_share)
                        .then(|| {
                            etag.and_then(|tag| matching_hash(tag, &list))
                                .map(|hash| (path.clone(), hash))
                        })
                        .flatten();
                    self.best = Some((offer, list_etag));
                }
            }
            // What a server has is the newest one for this build, and that can be the one inside the app, or one that waits already.
            // After a way back the list still counts: a newer release may be there, or the word that the preview has ended.
            Err(Error::Here) if share.is_some() => {
                if !releases.is_way_back(signed) {
                    self.places.pop();
                }
            }
            Err(Error::Here) => {
                // Only cache an ETag for `.list` when the phone runs this release or has it ready,
                // never for `before`, `.next`, or any unverified/older/failed list.
                if let Some(name) = signed_list_name(signed)
                    && releases.is_here_now(name)
                {
                    store_etag = true;
                }
            }
            Err(Error::Older { .. }) => {}
            // Nobody signs a share, so whatever is wrong with one is no reason to say that the look failed.
            Err(why) if share.is_none() || why == Error::Failed => self.why = Some(why),
            Err(_) => {}
        }
        if !is_share {
            if store_etag && let Some(hash) = etag.and_then(|tag| matching_hash(tag, &list)) {
                self.etags.set(&path, hash);
            } else {
                self.etags.remove(&path);
            }
            if self.etags.is_dirty() {
                releases.save_etags(&self.etags);
            }
        }
    }

    fn next_list(&mut self, releases: &mut Releases) -> Result<Next, Error> {
        if let Some(want) = self.list_wanted() {
            return Ok(Next::Get(want));
        }
        let Some((offer, list_etag)) = self.best.take() else {
            return match self.why.take() {
                Some(why) => Err(why),
                None if releases.ready().is_some() => Ok(Next::Ready),
                None => Ok(Next::Nothing),
            };
        };
        if releases.refresh(&offer) {
            releases.take(offer);
            releases.finish()?;
            if let Some((path, hash)) = list_etag {
                let mut cache = releases.etags();
                cache.set(&path, hash);
                if cache.is_dirty() {
                    releases.save_etags(&cache);
                }
            }
            return Ok(Next::Nothing);
        }
        let files = releases.take(offer);
        self.total = files.iter().map(|file| u64::from(file.size)).sum();
        self.files = Some(files);
        self.next_file(releases)
    }

    fn next_file(&mut self, releases: &mut Releases) -> Result<Next, Error> {
        let next = self.files.as_ref().and_then(|files| files.last());
        let Some(file) = next else {
            releases.finish()?;
            return Ok(Next::Ready);
        };
        let from = releases.begun(file);
        self.current = from;
        if from == 0
            && matches!(self.transfer, Transfer::Start)
            && file.size > 82
            && let Some((base, _)) = releases.base()
            && base != file.name
        {
            let most = file.size - 1;
            let mut bytes = Vec::new();
            if bytes.try_reserve_exact(most as usize).is_ok() {
                self.transfer = Transfer::Patch(Some(bytes));
                return Ok(Next::Get(Want {
                    path: format!("{}.gz", patch::path(base, file.name)),
                    from: 0,
                    most: most.into(),
                    spare: true,
                    preview_list: false,
                    etag: None,
                }));
            }
        }
        if from == 0 && !matches!(self.transfer, Transfer::Packed | Transfer::Plain) {
            self.transfer = Transfer::Packed;
            return Ok(Next::Get(Want {
                path: packed_file_path(file.name),
                from: 0,
                most: u64::from(file.size),
                spare: true,
                preview_list: false,
                etag: None,
            }));
        }
        self.transfer = Transfer::Plain;
        Ok(Next::Get(Want {
            path: file_path(file.name),
            from,
            most: u64::from(file.size) - from,
            spare: false,
            preview_list: false,
            etag: None,
        }))
    }
}

/// SHA-256 of the unsigned list inside a verified `length || signature || list` payload.
fn signed_list_name(signed: &[u8]) -> Option<Name> {
    let (length, rest) = signed.split_first_chunk::<4>()?;
    let length = u32::from_le_bytes(*length) as usize;
    let unsigned = rest.get(length..)?;
    Some(sha256(unsigned))
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::super::tests::{feature, key, release, sample, signed, signed_by, start};
    use super::super::{Kind, Lack, List, Look, Release, Type, sha256};
    use super::*;
    use crate::saved::pretend::{Pretend, Rng};

    /// A folder of files, as any web server gives them out.
    #[derive(Default)]
    struct Server {
        files: BTreeMap<String, Vec<u8>>,
        /// Knows nothing about asking for a part.
        whole_only: bool,
        asked: Vec<Want>,
        sent: usize,
        channels: Option<Channels>,
    }

    impl Server {
        fn put(&mut self, release: &Release) {
            let list = &release.list;
            let path = list_path(&list.made_for, list.key.turn);
            self.files.insert(path, signed(list));
            for bytes in &release.files {
                let path = file_path(sha256(bytes));
                self.files.insert(path, bytes.clone());
            }
        }

        /// The release goes to all phones of a channel, or to a share of them.
        fn give(&mut self, channel: &str, release: &Release, share: Option<u8>) {
            self.give_for(channel, release, share, &super::super::Rule::all());
        }

        fn give_for(
            &mut self,
            channel: &str,
            release: &Release,
            share: Option<u8>,
            rule: &super::super::Rule,
        ) {
            self.put(release);
            let (app, short) = (&release.list.app, &release.list.made_for);
            let signed = signed(&release.list);
            let (end, bytes) = match share {
                Some(share) => ("next", super::super::encode_next(share, rule, &signed)),
                None => ("list", signed),
            };
            let path = format!("{app}/{channel}/{short}/0.{end}");
            self.files.insert(path, bytes);
        }

        /// The lists that were asked for, such as `beta.next`.
        fn lists(&mut self) -> Vec<String> {
            let asked = std::mem::take(&mut self.asked).into_iter();
            let lists = asked.filter(|it| !it.path.starts_with("files/"));
            let short = |it: Want| {
                let parts: Vec<&str> = it.path.split('/').collect();
                let end = parts[parts.len() - 1].trim_start_matches("0.");
                assert_eq!(parts.len(), 4, "{}", it.path);
                format!("{}.{end}", parts[1])
            };
            lists.map(short).collect()
        }

        /// Looks for an update. The line is cut after `left` bytes.
        fn look(&mut self, releases: &mut Releases, mut left: usize) -> Result<Next, Error> {
            let (mut download, mut want) = Download::new(releases, self.channels.as_ref());
            loop {
                self.asked.push(want.clone());
                let Some(file) = self.files.get(&want.path) else {
                    match download.missing(releases)? {
                        Next::Get(next) => want = next,
                        done => return Ok(done),
                    }
                    continue;
                };
                let from = if self.whole_only {
                    0
                } else {
                    want.from as usize
                };
                let most = if from as u64 == want.from {
                    want.most
                } else {
                    file.len() as u64
                };
                let to = file.len().min(from + most as usize);
                for at in (from..to).step_by(3) {
                    let piece = &file[at..to.min(at + 3)];
                    if piece.len() > left {
                        return Err(Error::Missing(0));
                    }
                    left -= piece.len();
                    self.sent += piece.len();
                    download.piece(releases, at as u64, piece)?;
                }
                match download.ended(releases, None)? {
                    Next::Get(next) => want = next,
                    done => return Ok(done),
                }
            }
        }
    }

    const CUT: Result<Next, Error> = Err(Error::Missing(0));

    #[test]
    fn half_a_download_goes_on_later() {
        let texts = ["the first file", "a second one", "and the last of them"];
        let new = release(4, &texts);
        let size: usize = texts.iter().map(|text| text.len()).sum();
        let list = signed(&new.list).len();
        for whole_only in [false, true] {
            for cut in 0..size {
                let disk = Pretend::new(1);
                let mut server = Server {
                    whole_only,
                    ..Server::default()
                };
                server.put(&new);
                assert_eq!(server.look(&mut start(&disk, sample()).0, list + cut), CUT);
                let before = server.sent;
                assert!(before - list <= cut);
                // The app was closed in between, and nothing half runs.
                let (mut releases, running) = start(&disk, sample());
                assert_eq!(running, None);
                assert_eq!(server.look(&mut releases, 1000), Ok(Next::Ready));
                if !whole_only {
                    assert_eq!(server.sent, 2 * list + size, "no byte comes twice");
                }
                // Looking again while it waits still says Ready without downloading files again.
                let before_recheck = server.sent;
                assert_eq!(server.look(&mut releases, 1000), Ok(Next::Ready));
                assert_eq!(server.sent, before_recheck + list);
                let (mut started, running) = start(&disk, sample());
                assert_eq!(running.as_ref(), Some(&new));
                started.shown().unwrap();
                assert_eq!(server.look(&mut started, 1000), Ok(Next::Nothing));
                let names = disk.world().file_names();
                assert!(names.iter().all(|name| !name.ends_with(".part")));
            }
        }
    }

    #[test]
    fn a_release_that_this_build_can_not_run_costs_only_its_list() {
        let look = Look {
            inputs: vec![],
            result: Type::Text,
        };
        let scan = feature(Kind::Effect, "camera.Camera.scan");
        let camera = "android.permission.CAMERA".to_string();
        type Change<'a> = &'a dyn Fn(&mut List);
        let bad: [(Change, Error); 3] = [
            (
                &|list| _ = list.features.insert(scan.clone(), look.clone()),
                Error::Lacks(vec![Lack::Missing(scan.clone())]),
            ),
            (
                &|list| _ = list.permissions.insert(camera.clone()),
                Error::Lacks(vec![Lack::Permission(camera.clone())]),
            ),
            (
                &|list| list.app = "another".into(),
                Error::OtherApp("another".into()),
            ),
        ];
        for (change, why) in bad {
            let disk = Pretend::new(1);
            let mut wrong = release(4, &["a"]);
            change(&mut wrong.list);
            let mut server = Server::default();
            server.put(&wrong);
            let (mut releases, _) = start(&disk, sample());
            assert_eq!(server.look(&mut releases, 1000), Err(why));
            assert_eq!(server.asked.len(), 1);
            assert_eq!(start(&disk, sample()).1, None);
        }
    }

    #[test]
    fn wrong_bytes_are_thrown_away() {
        let new = release(4, &["the right bytes"]);
        let file = file_path(new.list.files[0].name);
        let disk = Pretend::new(1);
        let mut server = Server::default();
        server.put(&new);
        let (mut releases, _) = start(&disk, sample());
        for bad in ["the wrong bytes", "the right"] {
            server.files.insert(file.clone(), bad.into());
            assert!(server.look(&mut releases, 1000).is_err());
        }
        // The first nine bytes are right, and the next time only the rest comes.
        server.put(&new);
        assert_eq!(server.look(&mut releases, 1000), Ok(Next::Ready));
        assert_eq!(server.asked.last().unwrap().from, 9);

        // More than the list says, in the file and in the list.
        let (mut releases, _) = start(&Pretend::new(1), sample());
        let (mut download, _) = Download::new(&releases, None);
        download
            .piece(&mut releases, 0, &signed(&new.list))
            .unwrap();
        download.ended(&mut releases, None).unwrap();
        let long = download.piece(&mut releases, 0, &[7; 16]);
        assert_eq!(long, Err(Error::NotWanted));
        assert_eq!(
            download.piece(&mut releases, 3, b"x"),
            Err(Error::NotWanted)
        );
        let (mut download, want) = Download::new(&releases, None);
        let long = vec![0; want.most as usize + 1];
        assert!(download.piece(&mut releases, 0, &long).is_err());
        assert!(
            download.list.is_empty(),
            "oversized list piece must not allocate or buffer"
        );
    }

    #[test]
    fn an_old_phone_still_finds_the_release_with_the_new_key() {
        let disk = Pretend::new(1);
        let mut server = Server::default();
        let mut second = release(4, &["a"]);
        second.list.key = key(1);
        server.put(&second);
        // It's signed with the second key, and lies where phones with the first one look.
        let short = &second.list.made_for;
        let bytes = signed_by(b"second", &second.list);
        server.files.insert(list_path(short, 0), bytes);
        let mut third = release(5, &["b"]);
        third.list.key = key(1);
        server.put(&third);
        let (mut releases, _) = start(&disk, sample());
        assert_eq!(server.look(&mut releases, 1000), Ok(Next::Ready));
        let (mut releases, running) = start(&disk, sample());
        assert_eq!(running, Some(second));
        releases.shown().unwrap();
        assert_eq!(server.look(&mut releases, 1000), Ok(Next::Ready));
        assert_eq!(start(&disk, sample()).1, Some(third));
    }

    #[test]
    fn random_cuts_and_lost_power() {
        for seed in 0..300 {
            let mut rng = Rng(seed);
            let disk = Pretend::new(seed);
            let texts: Vec<String> = (0..3)
                .map(|at| format!("{at}").repeat(1 + rng.below(40)))
                .collect();
            let texts: Vec<&str> = texts.iter().map(|text| &**text).collect();
            let new = release(4, &texts);
            let mut server = Server::default();
            server.put(&new);
            let mut tries = 0;
            loop {
                let (mut releases, running) = start(&disk, sample());
                if let Some(running) = running {
                    assert_eq!(running, new);
                    break;
                }
                server.whole_only = rng.percent(20);
                let left = signed(&new.list).len() + rng.below(150);
                // What was lost with the power is found by its hash, so a try may fail, but not for ever.
                let _ = server.look(&mut releases, left);
                if rng.percent(50) {
                    disk.world().lose_power();
                }
                disk.world().restart();
                tries += 1;
                assert!(tries < 100, "seed {seed}");
            }
        }
    }

    #[test]
    fn looking_again_while_waiting_says_ready_with_weight_and_note() {
        let disk = Pretend::new(1);
        let mut server = Server::default();
        let mut six = release(6, &["six"]);
        six.list.important_at = 5;
        six.list.urgent_at = 4;
        six.list.notes.insert("en".into(), "Fixes sign-in".into());
        six.list
            .notes
            .insert("hi".into(), "साइन-इन ठीक किया".into());
        server.put(&six);

        // Phone runs release 3 (from `sample()`). Skipping 4 (Urgent) and 5 (Important) yields Urgent.
        let (mut releases, _) = start(&disk, sample());
        assert_eq!(releases.ready(), None);
        assert_eq!(server.look(&mut releases, 1000), Ok(Next::Ready));
        let ready = releases.ready().unwrap();
        assert_eq!(ready.number, 6);
        assert_eq!(ready.weight, super::super::Weight::Urgent);
        assert_eq!(
            ready.notes.get("en").map(String::as_str),
            Some("Fixes sign-in")
        );
        assert_eq!(
            ready.notes.get("hi").map(String::as_str),
            Some("साइन-इन ठीक किया")
        );

        // Looking again while release 6 waits still reports Ready with 0 file requests.
        let asked_before = server.asked.len();
        assert_eq!(server.look(&mut releases, 1000), Ok(Next::Ready));
        assert_eq!(server.asked.len(), asked_before + 1);
        assert_eq!(releases.ready(), Some(ready));

        // After release 6 runs and is shown, looking again reports Nothing.
        let (mut releases, running) = start(&disk, sample());
        assert_eq!(running, Some(six));
        releases.shown().unwrap();
        assert_eq!(releases.ready(), None);
        assert_eq!(server.look(&mut releases, 1000), Ok(Next::Nothing));
    }

    #[test]
    fn progress_tracks_bytes_across_files_and_resume() {
        let disk = Pretend::new(1);
        let new = release(4, &["aaaaaaaaaa", "bbbbbbbbbbbbbbbbbbbb"]);
        let (mut releases, _) = start(&disk, sample());
        let (mut download, _) = Download::new(&releases, None);
        assert_eq!(download.progress(), (0, 0));
        download
            .piece(&mut releases, 0, &signed(&new.list))
            .unwrap();
        let first = match download.ended(&mut releases, None).unwrap() {
            Next::Get(want) => want,
            other => panic!("expected file, got {other:?}"),
        };
        assert_eq!(download.progress(), (0, 30));
        let first_bytes = new
            .files
            .iter()
            .find(|bytes| packed_file_path(sha256(bytes)) == first.path)
            .unwrap();
        download.piece(&mut releases, 0, &first_bytes[..5]).unwrap();
        assert_eq!(download.progress(), (5, 30));
        // Cut off and resume on a fresh Download: resumed files always ask for the plain path.
        let (mut download, _) = Download::new(&releases, None);
        download
            .piece(&mut releases, 0, &signed(&new.list))
            .unwrap();
        let resumed = match download.ended(&mut releases, None).unwrap() {
            Next::Get(want) => want,
            other => panic!("expected resumed file, got {other:?}"),
        };
        assert_eq!(resumed.path, file_path(sha256(first_bytes)));
        assert_eq!(resumed.from, 5);
        assert!(!resumed.spare);
        assert_eq!(download.progress(), (5, 30));
        download.piece(&mut releases, 5, &first_bytes[5..]).unwrap();
        let done_first = first_bytes.len() as u64;
        assert_eq!(download.progress(), (done_first, 30));
        let second = match download.ended(&mut releases, None).unwrap() {
            Next::Get(want) => want,
            other => panic!("expected second file, got {other:?}"),
        };
        let second_bytes = new
            .files
            .iter()
            .find(|bytes| packed_file_path(sha256(bytes)) == second.path)
            .unwrap();
        download.piece(&mut releases, 0, second_bytes).unwrap();
        assert_eq!(download.progress(), (30, 30));
        assert_eq!(download.ended(&mut releases, None), Ok(Next::Ready));
    }

    /// Phones of a channel, each with a number that it made by chance.
    fn phones(count: u64) -> impl Iterator<Item = [u8; 16]> {
        let mut rng = Rng(7);
        let mut half = move || rng.bits().to_le_bytes();
        (0..count).map(move |_| [half(), half()].concat().try_into().unwrap())
    }

    #[test]
    fn a_share_is_right_within_what_chance_allows() {
        const PHONES: u64 = 20_000;
        for number in [1, 2, 3, 500] {
            for share in [0, 1, 10, 50, 99, 100] {
                let is_in = phones(PHONES).filter(|it| is_in(it, number, share));
                let (count, part) = (is_in.count() as f64, f64::from(share) / 100.0);
                let should = PHONES as f64 * part;
                // Off by more than this happens once in 15,000 times, and these numbers are always the same.
                let most = 4.0 * (should * (1.0 - part)).sqrt();
                let off = (count - should).abs();
                assert!(off <= most, "release {number} to {share}%: {count}");
            }
        }
    }

    #[test]
    fn who_is_in_stays_in_and_another_release_goes_to_others() {
        let mut both = 0;
        for phone in phones(20_000) {
            let shares = |number| (0..=100).filter(move |share| is_in(&phone, number, *share));
            let all: Vec<u8> = shares(4).collect();
            assert_eq!(all.last(), Some(&100));
            assert_eq!(
                all.len(),
                101 - usize::from(all[0]),
                "in at one, in at more"
            );
            both += u32::from(is_in(&phone, 4, 10) && is_in(&phone, 5, 10));
        }
        // 1 of 100, as when both have nothing to do with each other.
        assert!((150..250).contains(&both), "{both}");
        assert!(!is_in(b"", 4, 100), "without a number of its own");
    }

    /// A server with `main` at release 4, and a phone that has none of them.
    fn with_channels(joined: Option<&str>, chance: &[u8]) -> (Server, Releases) {
        let mut server = Server {
            channels: Some(Channels {
                own: "main".into(),
                joined: joined.map(str::to_string),
                chance: chance.into(),
                facts: Facts::default(),
            }),
            ..Server::default()
        };
        server.give("main", &release(4, &["four"]), None);
        (server, start(&Pretend::new(1), sample()).0)
    }

    fn ready(releases: &Releases) -> Option<u64> {
        releases.ready().map(|it| it.number)
    }

    #[test]
    fn the_phone_decides_whether_it_is_in_a_share() {
        let five = release(5, &["five"]);
        for phone in phones(200) {
            for share in [0, 10, 50, 100] {
                let (mut server, mut releases) = with_channels(None, &phone);
                server.give("main", &five, Some(share));
                assert_eq!(server.look(&mut releases, 5000), Ok(Next::Ready));
                let in_it = is_in(&phone, 5, share);
                assert_eq!(ready(&releases), Some(if in_it { 5 } else { 4 }));
                let asked: &[&str] = if in_it {
                    &["main.next"]
                } else {
                    &["main.next", "main.list"]
                };
                assert_eq!(server.lists(), asked);
            }
        }
    }

    #[test]
    fn without_a_share_a_look_asks_once_more_and_without_channels_never() {
        let (mut server, mut releases) = with_channels(None, b"x");
        assert_eq!(server.look(&mut releases, 5000), Ok(Next::Ready));
        assert!(server.asked[0].spare && !server.asked[1].spare);
        assert_eq!(server.lists(), ["main.next", "main.list"]);
        // It couldn't keep a number, so it doesn't ask for a share either.
        let (mut server, mut releases) = with_channels(None, b"");
        assert_eq!(server.look(&mut releases, 5000), Ok(Next::Ready));
        assert_eq!(server.lists(), ["main.list"]);
        server.channels = None;
        server.asked.clear();
        assert_eq!(server.look(&mut releases, 5000), Ok(Next::Ready));
        assert_eq!((server.asked.len(), server.asked[0].spare), (1, false));
    }

    /// The share isn't signed, but the list in it is.
    #[test]
    fn a_share_can_not_keep_a_phone_from_what_all_get() {
        let five = release(5, &["five"]);
        let mut other_app = five.clone();
        other_app.list.app = "in.another".into();
        let mut lacks = five.clone();
        let scan = feature(Kind::Effect, "camera.Camera.scan");
        let look = Look {
            inputs: vec![],
            result: Type::Text,
        };
        lacks.list.features.insert(scan, look);
        let good = signed(&five.list);
        let head = |share: u8| [share, 0, 0];
        let bad = [
            vec![],
            vec![100],
            vec![100, 0],
            vec![101, 0, 0],
            [&[100, 0, 5], &good[..]].concat(),
            [&[100, 1, 0], &b"android 12.."[..], &good[..]].concat(),
            [&[100, 4, 0], &b"a|b "[..], &good[..]].concat(),
            [&[100, 2, 0], &[0xff, 0xfe][..], &good[..]].concat(),
            good.clone(),
            [&head(100)[..], &good[..good.len() - 1]].concat(),
            [&head(100)[..], &signed_by(b"Eve", &five.list)[..]].concat(),
            [&head(100)[..], &signed(&other_app.list)[..]].concat(),
            [&head(100)[..], &signed(&lacks.list)[..]].concat(),
            [&head(100)[..], &signed(&release(3, &["old"]).list)[..]].concat(),
            b"<html>Welcome to our hotel</html>".to_vec(),
        ];
        for bytes in bad {
            let (mut server, mut releases) = with_channels(None, b"x");
            server.give("main", &five, Some(100));
            let path = server.files.keys().find(|it| it.ends_with(".next"));
            let path = path.unwrap().clone();
            server.files.insert(path, bytes);
            assert_eq!(server.look(&mut releases, 5000), Ok(Next::Ready));
            assert_eq!(ready(&releases), Some(4));
        }
    }

    #[test]
    fn a_release_that_did_not_work_is_not_taken_from_a_share_again() {
        let (mut server, _) = with_channels(None, b"x");
        server.files.retain(|path, _| path.starts_with("files/"));
        server.give("main", &release(5, &["five"]), Some(100));
        let disk = Pretend::new(1);
        let (mut releases, _) = start(&disk, sample());
        assert_eq!(server.look(&mut releases, 5000), Ok(Next::Ready));
        for _ in 0..2 {
            assert!(start(&disk, sample()).1.is_some());
        }
        let (mut releases, running) = start(&disk, sample());
        assert_eq!(running, None);
        assert_eq!(server.look(&mut releases, 5000), Err(Error::Failed));
        server.give("main", &release(6, &["six"]), None);
        assert_eq!(server.look(&mut releases, 5000), Ok(Next::Ready));
        assert_eq!(ready(&releases), Some(6));
    }

    /// Whatever a script joins, the phone gets what its own channel has for all.
    #[test]
    fn the_newest_of_both_channels_counts() {
        let of = |number: u64| release(number, &[&format!("release {number}")]);
        // What `beta` has for all and for a share of 100, and `main` for the same share, and what the phone takes.
        let cases = [
            (Some(6), None, None, 6),
            (Some(6), Some(7), None, 7),
            (Some(6), Some(7), Some(8), 8),
            (Some(6), None, Some(5), 6),
            (None, Some(7), Some(5), 7),
            // Nobody gives `beta` anything any more, or there never was one.
            (Some(3), None, None, 4),
            (None, None, Some(5), 5),
            (None, None, None, 4),
        ];
        for (beta, beta_share, main_share, takes) in cases {
            let (mut server, mut releases) = with_channels(Some("beta"), b"x");
            if let Some(number) = beta {
                server.give("beta", &of(number), None);
            }
            if let Some(number) = beta_share {
                server.give("beta", &of(number), Some(100));
            }
            if let Some(number) = main_share {
                server.give("main", &of(number), Some(100));
            }
            assert_eq!(server.look(&mut releases, 5000), Ok(Next::Ready));
            assert_eq!(ready(&releases), Some(takes));
            let lists = server.lists();
            assert_eq!(lists[0], "beta.next");
            assert!(lists.len() <= 4 && lists.contains(&"main.next".into()));
        }
        // A list of `beta` that is damaged is only told when there is nothing else.
        let (mut server, mut releases) = with_channels(Some("beta"), b"x");
        server.give("beta", &of(6), None);
        let path = server.files.keys().find(|it| it.contains("/beta/"));
        let path = path.unwrap().clone();
        server.files.insert(path, b"broken".to_vec());
        assert_eq!(server.look(&mut releases, 5000), Ok(Next::Ready));
        assert_eq!(ready(&releases), Some(4));
        assert!(server.look(&mut releases, 5000).is_err());
    }

    #[test]
    fn who_leaves_a_channel_keeps_the_higher_number() {
        let disk = Pretend::new(1);
        let (mut server, mut releases) = with_channels(Some("beta"), b"x");
        let six = release(6, &["six"]);
        server.give("beta", &six, None);
        (releases, _) = {
            drop(releases);
            start(&disk, sample())
        };
        assert_eq!(server.look(&mut releases, 5000), Ok(Next::Ready));
        let (mut releases, running) = start(&disk, sample());
        assert_eq!(running.as_ref(), Some(&six));
        releases.shown().unwrap();
        server.channels.as_mut().unwrap().joined = None;
        for older in [release(4, &["a"]), release(5, &["b"]), six] {
            server.give("main", &older, None);
            assert_eq!(server.look(&mut releases, 5000), Ok(Next::Nothing));
        }
        server.give("main", &release(7, &["seven"]), None);
        assert_eq!(server.look(&mut releases, 5000), Ok(Next::Ready));
        assert_eq!(ready(&releases), Some(7));
    }

    #[test]
    fn a_new_key_wins_over_a_higher_number() {
        let (mut server, mut releases) = with_channels(Some("beta"), b"x");
        server.give("beta", &release(9, &["nine"]), None);
        let mut second = release(5, &["five"]);
        second.list.key = key(1);
        let bytes = signed_by(b"second", &second.list);
        server.put(&second);
        let path = format!("{}/main/{}/0.list", second.list.app, second.list.made_for);
        server.files.insert(path, bytes);
        assert_eq!(server.look(&mut releases, 5000), Ok(Next::Ready));
        assert_eq!(ready(&releases), Some(5));
    }

    #[test]
    fn shared_table_of_rules_on_the_phone() {
        use super::super::{Rule, encode_next};
        let table = include_str!("rule_cases.txt");
        let mut current: Option<Rule> = None;
        let mut checked_rules = 0;
        let mut checked_cases = 0;
        let sample_facts = Facts {
            android: 14,
            language: "en-US".into(),
            cpu: "arm64".into(),
            maker: "Acme".into(),
            model: "Pixel 8".into(),
            group: "qa".into(),
        };
        for (line_no, raw) in table.lines().enumerate() {
            let line = raw.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            if let Some(rest) = line.strip_prefix("rule ") {
                let (input, canonical) = rest.split_once('|').unwrap();
                let (input, canonical) = (input.trim(), canonical.trim());
                let parsed = Rule::parse(input)
                    .unwrap_or_else(|e| panic!("line {}: `{input}` failed: {e}", line_no + 1));
                assert_eq!(parsed.to_string(), canonical, "line {}", line_no + 1);
                let wire = Rule::parse_wire(canonical.as_bytes()).unwrap();
                assert_eq!(wire, parsed, "line {}", line_no + 1);
                current = Some(wire);
                checked_rules += 1;
            } else if let Some(rest) = line.strip_prefix("bad ") {
                assert!(
                    Rule::parse(rest).is_err(),
                    "line {}: `{rest}` should fail parse",
                    line_no + 1
                );
                assert!(
                    Rule::parse_wire(rest.as_bytes()).is_none(),
                    "line {}: `{rest}` should fail wire",
                    line_no + 1
                );
                checked_cases += 1;
            } else if let Some(rest) = line.strip_prefix("unknown ") {
                assert!(
                    Rule::parse(rest).is_err(),
                    "line {}: `{rest}` should fail strict parse",
                    line_no + 1
                );
                // On the phone wire, unknown words or values never match.
                let matched =
                    Rule::parse_wire(rest.as_bytes()).is_some_and(|rule| rule.fits(&sample_facts));
                assert!(!matched, "line {}: `{rest}` must mean not me", line_no + 1);
                checked_cases += 1;
            } else {
                let (want, rest) = line.split_once(' ').unwrap();
                let parts: Vec<&str> = rest.split(';').collect();
                assert!(
                    parts.len() == 5 || parts.len() == 6,
                    "line {}: {line}",
                    line_no + 1
                );
                let facts = Facts {
                    android: parts[0].parse().unwrap(),
                    language: parts[1].into(),
                    cpu: parts[2].into(),
                    maker: parts[3].into(),
                    model: parts[4].into(),
                    group: parts.get(5).copied().unwrap_or("").into(),
                };
                let rule = current.as_ref().unwrap();
                let expected = want == "yes";
                assert_eq!(
                    rule.fits(&facts),
                    expected,
                    "line {}: `{rule}` vs {facts:?}",
                    line_no + 1
                );
                // Also verify end-to-end through `.next` download.
                let five = release(5, &["five"]);
                let (mut server, mut releases) = with_channels(None, b"x");
                server.channels.as_mut().unwrap().facts = facts;
                let signed = signed(&five.list);
                let path = format!("{}/main/{}/0.next", five.list.app, five.list.made_for);
                server.put(&five);
                server.files.insert(path, encode_next(100, rule, &signed));
                assert_eq!(server.look(&mut releases, 5000), Ok(Next::Ready));
                assert_eq!(
                    ready(&releases),
                    Some(if expected { 5 } else { 4 }),
                    "line {}: end-to-end",
                    line_no + 1
                );
                checked_cases += 1;
            }
        }
        assert!(checked_rules >= 10 && checked_cases >= 50);
    }

    #[test]
    fn random_and_cut_bytes_in_next_never_panic_and_fall_back_to_list() {
        let five = release(5, &["five"]);
        let valid = super::super::encode_next(
            100,
            &super::super::Rule::parse("android 12.., maker 'hmd global'").unwrap(),
            &signed(&five.list),
        );
        // Every cut prefix of a valid `.next` falls back cleanly to `.list`.
        for cut in 0..valid.len() {
            let (mut server, mut releases) = with_channels(None, b"x");
            server.channels.as_mut().unwrap().facts = Facts {
                android: 14,
                maker: "HMD Global".into(),
                ..Facts::default()
            };
            let path = format!("{}/main/{}/0.next", five.list.app, five.list.made_for);
            server.files.insert(path, valid[..cut].to_vec());
            assert_eq!(server.look(&mut releases, 5000), Ok(Next::Ready));
            assert_eq!(ready(&releases), Some(4), "cut at {cut}");
        }
        // Random garbage bytes in `.next` and directly in `decode_next` / `parse_wire`.
        let mut rng = Rng(42);
        for _ in 0..2000 {
            let len = rng.below(1200);
            let mut bytes = Vec::with_capacity(len);
            for _ in 0..len {
                bytes.push((rng.bits() & 0xff) as u8);
            }
            let _ = super::super::Rule::parse_wire(&bytes);
            let _ = super::super::decode_next(&bytes);
        }
        // Unknown word in `.next` always falls back to `.list` even at 100%.
        let (mut server, mut releases) = with_channels(None, b"x");
        let signed = signed(&five.list);
        let raw_rule = b"ram 8..";
        let mut next = vec![100, raw_rule.len() as u8, 0];
        next.extend_from_slice(raw_rule);
        next.extend_from_slice(&signed);
        let path = format!("{}/main/{}/0.next", five.list.app, five.list.made_for);
        server.put(&five);
        server.files.insert(path, next);
        assert_eq!(server.look(&mut releases, 5000), Ok(Next::Ready));
        assert_eq!(ready(&releases), Some(4));
    }

    #[test]
    fn gz_file_falls_back_to_plain_on_404_and_resumes_plain() {
        let new = release(4, &["the module bytes that resume"]);
        let file = new.list.files[0];
        let gz_path = packed_file_path(file.name);
        let plain_path = file_path(file.name);

        // 1. Missing `.gz` (404/403) falls back to plain once and finishes.
        let (mut releases, _) = start(&Pretend::new(1), sample());
        let (mut download, _) = Download::new(&releases, None);
        download
            .piece(&mut releases, 0, &signed(&new.list))
            .unwrap();
        let first = match download.ended(&mut releases, None).unwrap() {
            Next::Get(want) => want,
            other => panic!("expected .gz want, got {other:?}"),
        };
        assert_eq!((&first.path, first.from, first.spare), (&gz_path, 0, true));
        assert_eq!(first.most, u64::from(file.size));
        let fallback = match download.missing(&mut releases).unwrap() {
            Next::Get(want) => want,
            other => panic!("expected plain fallback, got {other:?}"),
        };
        assert_eq!(
            (&fallback.path, fallback.from, fallback.spare),
            (&plain_path, 0, false)
        );
        // Plain missing is an error, never a loop.
        assert_eq!(download.missing(&mut releases), Err(Error::NotWanted));
        download.piece(&mut releases, 0, &new.files[0]).unwrap();
        assert_eq!(download.ended(&mut releases, None), Ok(Next::Ready));

        // 2. Wrong bytes from `.gz` fall back to plain once; wrong plain fails cleanly without looping.
        let (mut releases, _) = start(&Pretend::new(1), sample());
        let (mut download, _) = Download::new(&releases, None);
        download
            .piece(&mut releases, 0, &signed(&new.list))
            .unwrap();
        let first = match download.ended(&mut releases, None).unwrap() {
            Next::Get(want) => want,
            other => panic!("expected .gz want, got {other:?}"),
        };
        assert_eq!(first.path, gz_path);
        let wrong = vec![b'X'; new.files[0].len()];
        download.piece(&mut releases, 0, &wrong).unwrap();
        let fallback = match download.ended(&mut releases, None).unwrap() {
            Next::Get(want) => want,
            other => panic!("expected plain fallback after damaged .gz, got {other:?}"),
        };
        assert_eq!(
            (&fallback.path, fallback.from, fallback.spare),
            (&plain_path, 0, false)
        );
        download.piece(&mut releases, 0, &wrong).unwrap();
        assert_eq!(download.ended(&mut releases, None), Err(Error::Damaged));

        // 3. A cut `.gz` download that wrote partial plain bytes resumes from the plain file with `Range`.
        let (mut releases, _) = start(&Pretend::new(1), sample());
        let (mut download, _) = Download::new(&releases, None);
        download
            .piece(&mut releases, 0, &signed(&new.list))
            .unwrap();
        let first = match download.ended(&mut releases, None).unwrap() {
            Next::Get(want) => want,
            other => panic!("expected .gz want, got {other:?}"),
        };
        assert_eq!(first.path, gz_path);
        download
            .piece(&mut releases, 0, &new.files[0][..10])
            .unwrap();
        // Look ends because connection broke; next look resumes plain at offset 10.
        let (mut download, _) = Download::new(&releases, None);
        download
            .piece(&mut releases, 0, &signed(&new.list))
            .unwrap();
        let resumed = match download.ended(&mut releases, None).unwrap() {
            Next::Get(want) => want,
            other => panic!("expected plain resume, got {other:?}"),
        };
        assert_eq!(
            (&resumed.path, resumed.from, resumed.spare),
            (&plain_path, 10, false)
        );
        assert_eq!(resumed.most, u64::from(file.size) - 10);
        download
            .piece(&mut releases, 10, &new.files[0][10..])
            .unwrap();
        assert_eq!(download.ended(&mut releases, None), Ok(Next::Ready));
    }

    #[test]
    fn gzip_bomb_stops_at_signed_file_size() {
        let new = release(4, &["signed payload"]);
        let file = new.list.files[0];
        let plain_path = file_path(file.name);
        let (mut releases, _) = start(&Pretend::new(1), sample());
        let (mut download, _) = Download::new(&releases, None);
        download
            .piece(&mut releases, 0, &signed(&new.list))
            .unwrap();
        let want = match download.ended(&mut releases, None).unwrap() {
            Next::Get(want) => want,
            other => panic!("expected .gz want, got {other:?}"),
        };
        assert_eq!(want.path, packed_file_path(file.name));
        assert_eq!(want.most, u64::from(file.size));
        // Hostile unpacked stream trying to push one byte past the signed size is refused.
        let oversized = vec![0u8; file.size as usize + 1];
        assert_eq!(
            download.piece(&mut releases, 0, &oversized),
            Err(Error::NotWanted)
        );
        // Even if partial bytes arrived before the bomb was detected, falling back abandons `.part`
        // and starts the plain file cleanly at offset 0.
        download.piece(&mut releases, 0, &[0u8; 4]).unwrap();
        assert_eq!(
            download.piece(&mut releases, 4, &vec![0u8; file.size as usize]),
            Err(Error::NotWanted)
        );
        let fallback = match download.missing(&mut releases).unwrap() {
            Next::Get(want) => want,
            other => panic!("expected plain fallback, got {other:?}"),
        };
        assert_eq!(
            (&fallback.path, fallback.from, fallback.spare),
            (&plain_path, 0, false)
        );
        download.piece(&mut releases, 0, &new.files[0]).unwrap();
        assert_eq!(download.ended(&mut releases, None), Ok(Next::Ready));
    }

    /// Hostile: an ETag that is not the SHA-256 or MD5 of the exact `.list` bytes, or came with an
    /// unverified, older, failed, or `before` list, is NEVER stored or sent back.
    #[test]
    fn an_etag_that_is_no_hash_of_the_list_is_never_sent_back() {
        let four = release(4, &["four"]);
        let five = release(5, &["five"]);
        let disk = Pretend::new(1);
        let mut server = Server::default();
        server.put(&four);
        let (mut releases, _) = start(&disk, sample());
        assert_eq!(server.look(&mut releases, 5000), Ok(Next::Ready));
        let (mut releases, running) = start(&disk, sample());
        assert_eq!(running, Some(four.clone()));
        releases.shown().unwrap();
        releases.went_well().unwrap();

        let list_bytes = signed(&four.list);
        let true_sha = sha256(&list_bytes).to_string();
        let true_md5 = super::super::etags::md5_hex(&list_bytes);

        // 1. Hostile ETags on a valid `Here` `.list` must never be stored or echoed back.
        for hostile in [
            "\"phone-cookie-42\"",
            "\"65a1b2c3-1f4\"",
            &format!("\"{}\"", "0".repeat(64)),
            &format!("\"{}\"", "0".repeat(32)),
            &format!("\"{true_md5}-2\""),
            &true_sha.to_ascii_uppercase(),
            &format!("\"{true_sha}\r\nX-Track: 1\""),
        ] {
            let (mut download, want) = Download::new(&releases, None);
            assert_eq!(want.etag, None, "before hostile {hostile}");
            download.piece(&mut releases, 0, &list_bytes).unwrap();
            assert_eq!(
                download.ended(&mut releases, Some(hostile)),
                Ok(Next::Nothing)
            );
            let (_, next_want) = Download::new(&releases, None);
            assert_eq!(
                next_want.etag, None,
                "hostile ETag {hostile} must never be sent back"
            );
        }

        // 2. Server-chosen uppercase / weak `W/` prefix never echoes back verbatim; only canonical lowercase hex does.
        let (mut download, _) = Download::new(&releases, None);
        download.piece(&mut releases, 0, &list_bytes).unwrap();
        let mixed = format!("W/\"{}\"", true_sha.to_ascii_uppercase());
        assert_eq!(
            download.ended(&mut releases, Some(&mixed)),
            Ok(Next::Nothing)
        );
        let (_, next_want) = Download::new(&releases, None);
        assert_eq!(next_want.etag.as_deref(), Some(true_sha.as_str()));

        // 3. Invalid signature with true SHA-256 of the forged bytes must NOT store an ETag (and drops any prior one).
        let forged = signed_by(b"Eve", &four.list);
        let forged_sha = format!("\"{}\"", sha256(&forged));
        let (mut download, _) = Download::new(&releases, None);
        download.piece(&mut releases, 0, &forged).unwrap();
        assert_eq!(
            download.ended(&mut releases, Some(&forged_sha)),
            Err(Error::Signature)
        );
        let (_, next_want) = Download::new(&releases, None);
        assert_eq!(next_want.etag, None, "forged list must never cache ETag");

        // 4. `Older` list (release 3) with true SHA-256 must NOT store an ETag.
        let older_bytes = signed(&release(3, &["old"]).list);
        let older_sha = format!("\"{}\"", sha256(&older_bytes));
        let (mut download, _) = Download::new(&releases, None);
        download.piece(&mut releases, 0, &older_bytes).unwrap();
        assert_eq!(
            download.ended(&mut releases, Some(&older_sha)),
            Ok(Next::Nothing)
        );
        let (_, next_want) = Download::new(&releases, None);
        assert_eq!(next_want.etag, None, "Older list must never cache ETag");

        // 5. `state.before` (release 4 after advancing to release 5) is NOT running or ready, so it must NOT cache ETag.
        server.put(&five);
        assert_eq!(server.look(&mut releases, 5000), Ok(Next::Ready));
        let (mut releases, running) = start(&disk, sample());
        assert_eq!(running, Some(five));
        releases.shown().unwrap();
        let (mut download, _) = Download::new(&releases, None);
        download.piece(&mut releases, 0, &list_bytes).unwrap();
        assert_eq!(
            download.ended(&mut releases, Some(&format!("\"{true_sha}\""))),
            Ok(Next::Nothing)
        );
        let (_, next_want) = Download::new(&releases, None);
        assert_eq!(next_want.etag, None, "before release must never cache ETag");
    }

    /// Hostile: `.next` is never cached and never sends `If-None-Match`, even when valid, `Here`,
    /// and carrying the exact SHA-256 of the `.next` bytes.
    #[test]
    fn next_never_keeps_an_etag() {
        let four = release(4, &["four"]);
        let disk = Pretend::new(1);
        let channels = Channels {
            own: "main".into(),
            joined: None,
            chance: b"phone-1".into(),
            facts: Facts::default(),
        };
        let mut server = Server {
            channels: Some(channels.clone()),
            ..Server::default()
        };
        server.give("main", &four, None);
        let (mut releases, _) = start(&disk, sample());
        assert_eq!(server.look(&mut releases, 5000), Ok(Next::Ready));
        let (mut releases, running) = start(&disk, sample());
        assert_eq!(running, Some(four.clone()));
        releases.shown().unwrap();

        let next_bytes =
            super::super::encode_next(100, &super::super::Rule::all(), &signed(&four.list));
        let next_sha = format!("\"{}\"", sha256(&next_bytes));
        let (mut download, want) = Download::new(&releases, Some(&channels));
        assert!(want.path.ends_with(".next"));
        assert_eq!(want.etag, None);
        download.piece(&mut releases, 0, &next_bytes).unwrap();
        // Even though `.next` verified as `Here` with its true SHA-256 ETag, it must NEVER be stored.
        assert_eq!(
            download.ended(&mut releases, Some(&next_sha)),
            Ok(Next::Nothing)
        );

        let (_, want_again) = Download::new(&releases, Some(&channels));
        assert!(want_again.path.ends_with(".next"));
        assert_eq!(want_again.etag, None, ".next must never send If-None-Match");
    }

    /// Hostile: a `304 Not Modified` that nobody asked for counts as a failed request, not unchanged.
    #[test]
    fn unsolicited_304_is_refused_as_failed_request() {
        let four = release(4, &["four"]);
        let channels = Channels {
            own: "main".into(),
            joined: None,
            chance: b"phone-1".into(),
            facts: Facts::default(),
        };
        let (mut releases, _) = start(&Pretend::new(1), sample());

        // 1. On `.list` with no cached ETag (`want.etag == None`).
        let (mut download, want) = Download::new(&releases, None);
        assert_eq!(want.etag, None);
        assert_eq!(download.unchanged(&mut releases), Err(Error::NotWanted));

        // 2. On `.next` (never sends ETag).
        let (mut download, want) = Download::new(&releases, Some(&channels));
        assert!(want.path.ends_with(".next") && want.etag.is_none());
        assert_eq!(download.unchanged(&mut releases), Err(Error::NotWanted));

        // 3. On a file download.
        let (mut download, _) = Download::new(&releases, None);
        download
            .piece(&mut releases, 0, &signed(&four.list))
            .unwrap();
        let want = match download.ended(&mut releases, None).unwrap() {
            Next::Get(want) => want,
            other => panic!("expected file want, got {other:?}"),
        };
        assert!(want.path.starts_with("files/") && want.etag.is_none());
        assert_eq!(download.unchanged(&mut releases), Err(Error::NotWanted));
    }

    #[test]
    fn unchanged_304_skips_parse_and_verify() {
        use std::sync::Arc;
        use std::sync::atomic::{AtomicUsize, Ordering};

        let four = release(4, &["four"]);
        let disk = Pretend::new(1);
        let mut server = Server::default();
        server.put(&four);
        let (mut releases, _) = start(&disk, sample());
        assert_eq!(server.look(&mut releases, 5000), Ok(Next::Ready));

        let verify_calls = Arc::new(AtomicUsize::new(0));
        let counter = verify_calls.clone();
        let start_counting = |disk: &Pretend| {
            let counter = counter.clone();
            let verify = Box::new(move |key: &[u8], list: &[u8], sig: &[u8]| {
                counter.fetch_add(1, Ordering::SeqCst);
                sha256(&[key, list].concat()).0.as_slice() == sig
            });
            Releases::start_on(
                Box::new(disk.clone()),
                sample(),
                b"second".into(),
                verify,
                true,
            )
            .unwrap()
        };

        // 1. Running release 4 (`shown()`): Look 1 caches SHA-256 ETag; Look 2 gets 304 with 0 verify calls.
        let (mut releases, running) = start_counting(&disk);
        assert_eq!(running, Some(four.clone()));
        releases.shown().unwrap();
        verify_calls.store(0, Ordering::SeqCst);

        let list_bytes = signed(&four.list);
        let sha_etag = sha256(&list_bytes).to_string();
        let md5_etag = super::super::etags::md5_hex(&list_bytes);

        let (mut download, want) = Download::new(&releases, None);
        assert_eq!(want.etag, None);
        download.piece(&mut releases, 0, &list_bytes).unwrap();
        assert_eq!(
            download.ended(&mut releases, Some(&format!("\"{sha_etag}\""))),
            Ok(Next::Nothing)
        );
        assert_eq!(verify_calls.load(Ordering::SeqCst), 1);

        // Look 2 sends the cached SHA-256 ETag; 304 skips parse and verify completely!
        let (mut download, want) = Download::new(&releases, None);
        assert_eq!(want.etag.as_deref(), Some(sha_etag.as_str()));
        assert_eq!(download.unchanged(&mut releases), Ok(Next::Nothing));
        assert_eq!(
            verify_calls.load(Ordering::SeqCst),
            1,
            "304 must not invoke verify"
        );

        // 2. MD5 ETag (as S3/R2 sends for single-part objects) also works and skips verify on 304.
        let (mut download, _) = Download::new(&releases, None);
        download.piece(&mut releases, 0, &list_bytes).unwrap();
        assert_eq!(
            download.ended(&mut releases, Some(&format!("\"{md5_etag}\""))),
            Ok(Next::Nothing)
        );
        let before = verify_calls.load(Ordering::SeqCst);
        let (mut download, want) = Download::new(&releases, None);
        assert_eq!(want.etag.as_deref(), Some(md5_etag.as_str()));
        assert_eq!(download.unchanged(&mut releases), Ok(Next::Nothing));
        assert_eq!(verify_calls.load(Ordering::SeqCst), before);

        // 3. With channels: `.next` is STILL fetched first with no ETag even when `.list` has a cached ETag,
        //    so a paused release that goes on in `.next` is seen immediately.
        let channels = Channels {
            own: "main".into(),
            joined: None,
            chance: b"phone-1".into(),
            facts: Facts::default(),
        };
        let (mut download, want) = Download::new(&releases, Some(&channels));
        assert!(want.path.ends_with(".next") && want.etag.is_none());
        let list_want = match download.missing(&mut releases).unwrap() {
            Next::Get(want) => want,
            other => panic!("expected .list want, got {other:?}"),
        };
        assert!(list_want.path.ends_with(".list") && list_want.etag.is_none());
        download.piece(&mut releases, 0, &list_bytes).unwrap();
        assert_eq!(
            download.ended(&mut releases, Some(&format!("\"{sha_etag}\""))),
            Ok(Next::Nothing)
        );
        let before = verify_calls.load(Ordering::SeqCst);
        let (mut download, next_want) = Download::new(&releases, Some(&channels));
        assert!(next_want.path.ends_with(".next") && next_want.etag.is_none());
        let list_want = match download.missing(&mut releases).unwrap() {
            Next::Get(want) => want,
            other => panic!("expected .list want, got {other:?}"),
        };
        assert_eq!(list_want.etag.as_deref(), Some(sha_etag.as_str()));
        assert_eq!(download.unchanged(&mut releases), Ok(Next::Nothing));
        assert_eq!(verify_calls.load(Ordering::SeqCst), before);

        // 4. Missing (404) on `.list` drops its cached ETag.
        let (mut download, _) = Download::new(&releases, Some(&channels));
        let _ = download.missing(&mut releases).unwrap();
        assert_eq!(download.missing(&mut releases), Ok(Next::Nothing));
        let (mut download, _) = Download::new(&releases, Some(&channels));
        let list_want = match download.missing(&mut releases).unwrap() {
            Next::Get(want) => want,
            other => panic!("expected .list want, got {other:?}"),
        };
        assert_eq!(list_want.etag, None);
    }

    #[test]
    fn another_release_or_key_drops_the_etag() {
        let four = release(4, &["four"]);
        let five = release(5, &["five"]);
        let disk = Pretend::new(1);
        let mut server = Server::default();
        server.put(&four);
        let (mut releases, _) = start(&disk, sample());
        assert_eq!(server.look(&mut releases, 5000), Ok(Next::Ready));
        let (mut releases, running) = start(&disk, sample());
        assert_eq!(running, Some(four.clone()));
        releases.shown().unwrap();

        // Populate ETag cache for release 4.
        let list4 = signed(&four.list);
        let sha4 = sha256(&list4).to_string();
        let (mut download, _) = Download::new(&releases, None);
        download.piece(&mut releases, 0, &list4).unwrap();
        assert_eq!(
            download.ended(&mut releases, Some(&format!("\"{sha4}\""))),
            Ok(Next::Nothing)
        );
        assert_eq!(
            Download::new(&releases, None).1.etag.as_deref(),
            Some(sha4.as_str())
        );

        // 1. Downloading release 5 (`state.next` changes) drops the stale ETag.
        server.put(&five);
        assert_eq!(server.look(&mut releases, 5000), Ok(Next::Ready));
        assert_eq!(Download::new(&releases, None).1.etag, None);

        // Cache ETag while release 5 is waiting (`Ready`), then verify restart into release 5 drops it.
        let list5 = signed(&five.list);
        let sha5 = sha256(&list5).to_string();
        let (mut download, _) = Download::new(&releases, None);
        download.piece(&mut releases, 0, &list5).unwrap();
        assert_eq!(
            download.ended(&mut releases, Some(&format!("\"{sha5}\""))),
            Ok(Next::Ready)
        );
        // While waiting on release 5, 304 still returns Ready!
        let (mut download, want) = Download::new(&releases, None);
        assert_eq!(want.etag.as_deref(), Some(sha5.as_str()));
        assert_eq!(download.unchanged(&mut releases), Ok(Next::Ready));

        // 2. Restarting into release 5 changes context_hash -> drops ETag.
        let (mut releases, running) = start(&disk, sample());
        assert_eq!(running, Some(five.clone()));
        releases.shown().unwrap();
        assert_eq!(Download::new(&releases, None).1.etag, None);

        // Repopulate ETag on release 5.
        let (mut download, _) = Download::new(&releases, None);
        download.piece(&mut releases, 0, &list5).unwrap();
        assert_eq!(
            download.ended(&mut releases, Some(&format!("\"{sha5}\""))),
            Ok(Next::Nothing)
        );
        assert_eq!(
            Download::new(&releases, None).1.etag.as_deref(),
            Some(sha5.as_str())
        );

        // 3. New APK build (`inside.number` changes) drops ETag.
        let mut newer_apk = sample();
        newer_apk.number = 6;
        let (apk_releases, _) = start(&disk, newer_apk);
        assert_eq!(Download::new(&apk_releases, None).1.etag, None);

        // 4. Key rotation (`key.turn` advances) drops ETag.
        let mut rotated = release(6, &["six"]);
        rotated.list.key = key(1);
        let rotated_bytes = signed_by(b"second", &rotated.list);
        let (mut download, _) = Download::new(&releases, None);
        download.piece(&mut releases, 0, &rotated_bytes).unwrap();
        let _ = download.ended(&mut releases, None).unwrap();
        download.piece(&mut releases, 0, &rotated.files[0]).unwrap();
        assert_eq!(download.ended(&mut releases, None), Ok(Next::Ready));
        assert_eq!(Download::new(&releases, None).1.etag, None);
    }

    #[test]
    fn interrupted_file_download_does_not_cache_list_etag() {
        let four = release(4, &["the whole module bytes"]);
        let disk = Pretend::new(1);
        let (mut releases, _) = start(&disk, sample());

        let list_bytes = signed(&four.list);
        let sha_etag = format!("\"{}\"", sha256(&list_bytes));
        let (mut download, want) = Download::new(&releases, None);
        assert_eq!(want.etag, None);
        download.piece(&mut releases, 0, &list_bytes).unwrap();
        let file_want = match download.ended(&mut releases, Some(&sha_etag)).unwrap() {
            Next::Get(want) => want,
            other => panic!("expected file want, got {other:?}"),
        };
        assert_eq!(file_want.path, packed_file_path(four.list.files[0].name));
        // Only half the file arrives before the download is interrupted.
        download
            .piece(&mut releases, 0, &four.files[0][..8])
            .unwrap();
        drop(download);

        // Next look MUST NOT send `If-None-Match` (so it never skips finishing the download).
        let (mut download, next_want) = Download::new(&releases, None);
        assert_eq!(
            next_want.etag, None,
            "interrupted download must never cache list ETag"
        );
        download.piece(&mut releases, 0, &list_bytes).unwrap();
        let resumed = match download.ended(&mut releases, Some(&sha_etag)).unwrap() {
            Next::Get(want) => want,
            other => panic!("expected resumed file want, got {other:?}"),
        };
        assert_eq!(resumed.path, file_path(four.list.files[0].name));
        assert_eq!(resumed.from, 8);
        download
            .piece(&mut releases, 8, &four.files[0][8..])
            .unwrap();
        assert_eq!(download.ended(&mut releases, None), Ok(Next::Ready));
    }

    #[test]
    fn power_loss_while_writing_etags_never_corrupts_state_or_blocks_updates() {
        let four = release(4, &["four"]);
        let disk = Pretend::new(11);
        let mut server = Server::default();
        server.put(&four);
        let (mut releases, _) = start(&disk, sample());
        assert_eq!(server.look(&mut releases, 5000), Ok(Next::Ready));
        let (mut releases, running) = start(&disk, sample());
        assert_eq!(running, Some(four.clone()));
        releases.shown().unwrap();
        releases.went_well().unwrap();

        let list_bytes = signed(&four.list);
        let sha_etag = format!("\"{}\"", sha256(&list_bytes));
        for _ in 0..8 {
            let (mut download, _) = Download::new(&releases, None);
            download.piece(&mut releases, 0, &list_bytes).unwrap();
            assert_eq!(
                download.ended(&mut releases, Some(&sha_etag)),
                Ok(Next::Nothing)
            );
            disk.world().lose_power();
            disk.world().restart();
            let (mut restarted, running) = start(&disk, sample());
            assert_eq!(running, Some(four.clone()));
            restarted.shown().unwrap();
            restarted.went_well().unwrap();
            let (mut download, want) = Download::new(&restarted, None);
            // Either the cache survived (and 304 works) or it was lost (and 200 works cleanly).
            if want.etag.is_some() {
                assert_eq!(download.unchanged(&mut restarted), Ok(Next::Nothing));
            } else {
                download.piece(&mut restarted, 0, &list_bytes).unwrap();
                assert_eq!(
                    download.ended(&mut restarted, Some(&sha_etag)),
                    Ok(Next::Nothing)
                );
            }
            releases = restarted;
        }
    }

    #[test]
    fn preview_list_flag_only_marks_joined_preview_list_even_for_app_named_preview() {
        let mut inside = sample();
        inside.app = "preview".into();
        let short = inside.made_for.clone();
        let (mut releases, _) = start(&Pretend::new(1), inside);

        let walk = |releases: &mut Releases, channels: Channels| -> Vec<(String, bool, bool)> {
            let (mut download, mut want) = Download::new(releases, Some(&channels));
            let mut seen = Vec::new();
            loop {
                seen.push((want.path.clone(), want.spare, want.preview_list));
                match download.missing(releases).unwrap() {
                    Next::Get(next) => want = next,
                    Next::Nothing | Next::Ready => break,
                }
            }
            seen
        };

        // App named `preview` on its own `main` channel: never marked as preview_list.
        let main_only = walk(
            &mut releases,
            Channels {
                own: "main".into(),
                joined: None,
                chance: b"x".into(),
                facts: Facts::default(),
            },
        );
        assert_eq!(
            main_only,
            vec![
                (format!("preview/main/{short}/0.next"), true, false),
                (format!("preview/main/{short}/0.list"), false, false),
            ]
        );

        // Joined regular channel `beta`: never marked as preview_list.
        let beta = walk(
            &mut releases,
            Channels {
                own: "main".into(),
                joined: Some("beta".into()),
                chance: b"x".into(),
                facts: Facts::default(),
            },
        );
        assert!(beta.iter().all(|(_, _, is_preview)| !is_preview));

        // Joined preview channel `preview/login-fix`: ONLY its `.list` has `preview_list = true`.
        let preview = walk(
            &mut releases,
            Channels {
                own: "main".into(),
                joined: Some("preview/login-fix".into()),
                chance: b"x".into(),
                facts: Facts::default(),
            },
        );
        assert_eq!(
            preview,
            vec![
                (
                    format!("preview/preview/login-fix/{short}/0.next"),
                    true,
                    false
                ),
                (
                    format!("preview/preview/login-fix/{short}/0.list"),
                    true,
                    true
                ),
                (format!("preview/main/{short}/0.next"), true, false),
                (format!("preview/main/{short}/0.list"), false, false),
            ]
        );

        // Own channel (even if hypothetically set to preview/foo in Rust) is never marked preview_list.
        let own_preview = walk(
            &mut releases,
            Channels {
                own: "preview/foo".into(),
                joined: None,
                chance: vec![],
                facts: Facts::default(),
            },
        );
        assert_eq!(
            own_preview,
            vec![(format!("preview/preview/foo/{short}/0.list"), false, false)]
        );
    }

    #[test]
    fn local_group_matches_rule_on_main_and_joined_channel() {
        let (mut server, mut releases) = with_channels(Some("beta"), b"x");
        let four = release(4, &["four"]);
        let five = release(5, &["five"]);
        server.give("main", &four, None);
        server.give_for(
            "beta",
            &five,
            Some(100),
            &super::super::Rule::parse("group qa").unwrap(),
        );

        // Without group: phone skips five on beta.next and gets four from main.list.
        assert_eq!(server.look(&mut releases, 5000), Ok(Next::Ready));
        assert_eq!(ready(&releases), Some(4));

        // With group = "qa": phone matches beta.next and gets five.
        server.channels.as_mut().unwrap().facts.group = "qa".into();
        assert_eq!(server.look(&mut releases, 5000), Ok(Next::Ready));
        assert_eq!(ready(&releases), Some(5));
    }
}
