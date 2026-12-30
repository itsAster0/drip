//! Gets a release from a plain web server. The engine has no network, so it says which bytes it wants, and the app's native code
//! asks for them. A script has no part in it: a broken one must not be able to stop its own repair.

use super::rule::{Facts, NEXT_HEAD, decode_next};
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
    /// Another list comes after it. So any error that the server answers with only means that it isn't there.
    pub spare: bool,
}

/// Where a list may be.
struct Place {
    path: String,
    /// The first byte says to how many of 100 phones it goes.
    is_share: bool,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Next {
    Get(Want),
    /// The release is whole and runs from the next start on.
    Ready,
    /// The phone has the newest one.
    Nothing,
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
    chance: Vec<u8>,
    facts: Facts,
    best: Option<Offer>,
    /// Why a list can't be used.
    why: Option<Error>,
    /// What is still missing. The last one is on its way. Nothing before the lists are here.
    files: Option<Vec<File>>,
    /// The request in flight is for the pre-packed `.gz` copy of the current file.
    trying_packed: bool,
    /// The current file already tried its `.gz` copy, so a fallback asks for plain once.
    tried_packed: bool,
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
                let path = format!("{}/{channel}/{list}", releases.app());
                let next = path.strip_suffix(".list").map(|it| format!("{it}.next"));
                places.push(Place {
                    path,
                    is_share: false,
                });
                // The one with a share is the newer one, so it comes before.
                if let Some(path) = next.filter(|_| !chance.is_empty()) {
                    places.push(Place {
                        path,
                        is_share: true,
                    });
                }
            }
        } else {
            places.push(Place {
                path: list,
                is_share: false,
            });
        }
        let download = Download {
            list: Vec::new(),
            places,
            chance,
            facts,
            best: None,
            why: None,
            files: None,
            trying_packed: false,
            tried_packed: false,
            total: 0,
            done: 0,
            current: 0,
        };
        let want = download.list_wanted().expect("each look has a list");
        (download, want)
    }

    fn list_wanted(&self) -> Option<Want> {
        let place = self.places.last()?;
        let head = if place.is_share { NEXT_HEAD } else { 0 };
        Some(Want {
            path: place.path.clone(),
            from: 0,
            most: (MOST + head) as u64,
            spare: self.places.len() > 1,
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
        releases.piece(file, at, bytes)?;
        self.current = at + bytes.len() as u64;
        Ok(())
    }

    /// The server has sent everything. A list is checked before any file is asked for, and each file before the next one.
    pub fn ended(&mut self, releases: &mut Releases) -> Result<Next, Error> {
        let Some(files) = &mut self.files else {
            self.compare(releases);
            return self.next_list(releases);
        };
        let file = files.last().cloned().ok_or(Error::NotWanted)?;
        let size = u64::from(file.size);
        match releases.whole(&file) {
            Ok(()) => {
                files.pop();
                self.trying_packed = false;
                self.tried_packed = false;
                self.done += size;
                self.current = 0;
                self.next_file(releases)
            }
            // A broken or wrong `.gz` falls back to the plain file once, never looping.
            Err(Error::Damaged | Error::Missing(_)) if self.trying_packed => {
                releases.abandon_part(&file);
                self.trying_packed = false;
                self.current = 0;
                self.next_file(releases)
            }
            Err(error) => Err(error),
        }
    }

    /// The server hasn't the list or pre-packed file that was asked for.
    pub fn missing(&mut self, releases: &mut Releases) -> Result<Next, Error> {
        if let Some(files) = &self.files {
            if !self.trying_packed {
                return Err(Error::NotWanted);
            }
            let file = files.last().cloned().ok_or(Error::NotWanted)?;
            releases.abandon_part(&file);
            self.trying_packed = false;
            self.current = 0;
            return self.next_file(releases);
        }
        self.places.pop();
        self.next_list(releases)
    }

    /// Keeps the list that has come, when it's newer than the best one so far.
    fn compare(&mut self, releases: &Releases) {
        let list = std::mem::take(&mut self.list);
        let Some(Place { is_share, .. }) = self.places.pop() else {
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
        match releases.check(signed) {
            Ok(offer) => {
                if share.is_some_and(|it| !is_in(&self.chance, offer.number(), it)) {
                    return;
                }
                if share.is_some() {
                    // What the same channel has for all is older.
                    self.places.pop();
                }
                let is_newer = |best: &Offer| offer.age() > best.age();
                if self.best.as_ref().is_none_or(is_newer) {
                    self.best = Some(offer);
                }
            }
            // What a server has is the newest one for this build, and that can be the one inside the app, or one that waits already.
            Err(Error::Here) if share.is_some() => _ = self.places.pop(),
            Err(Error::Here | Error::Older { .. }) => {}
            // Nobody signs a share, so whatever is wrong with one is no reason to say that the look failed.
            Err(why) if share.is_none() || why == Error::Failed => self.why = Some(why),
            Err(_) => {}
        }
    }

    fn next_list(&mut self, releases: &mut Releases) -> Result<Next, Error> {
        if let Some(want) = self.list_wanted() {
            return Ok(Next::Get(want));
        }
        let Some(offer) = self.best.take() else {
            return match self.why.take() {
                Some(why) => Err(why),
                None if releases.ready().is_some() => Ok(Next::Ready),
                None => Ok(Next::Nothing),
            };
        };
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
        if from == 0 && !self.tried_packed {
            self.trying_packed = true;
            self.tried_packed = true;
            return Ok(Next::Get(Want {
                path: packed_file_path(file.name),
                from: 0,
                most: u64::from(file.size),
                spare: true,
            }));
        }
        self.trying_packed = false;
        Ok(Next::Get(Want {
            path: file_path(file.name),
            from,
            most: u64::from(file.size) - from,
            spare: false,
        }))
    }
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
                match download.ended(releases)? {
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
        download.ended(&mut releases).unwrap();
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
        let first = match download.ended(&mut releases).unwrap() {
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
        let resumed = match download.ended(&mut releases).unwrap() {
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
        let second = match download.ended(&mut releases).unwrap() {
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
        assert_eq!(download.ended(&mut releases), Ok(Next::Ready));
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
                assert_eq!(parts.len(), 5, "line {}: {line}", line_no + 1);
                let facts = Facts {
                    android: parts[0].parse().unwrap(),
                    language: parts[1].into(),
                    cpu: parts[2].into(),
                    maker: parts[3].into(),
                    model: parts[4].into(),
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
        let first = match download.ended(&mut releases).unwrap() {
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
        assert_eq!(download.ended(&mut releases), Ok(Next::Ready));

        // 2. Wrong bytes from `.gz` fall back to plain once; wrong plain fails cleanly without looping.
        let (mut releases, _) = start(&Pretend::new(1), sample());
        let (mut download, _) = Download::new(&releases, None);
        download
            .piece(&mut releases, 0, &signed(&new.list))
            .unwrap();
        let first = match download.ended(&mut releases).unwrap() {
            Next::Get(want) => want,
            other => panic!("expected .gz want, got {other:?}"),
        };
        assert_eq!(first.path, gz_path);
        let wrong = vec![b'X'; new.files[0].len()];
        download.piece(&mut releases, 0, &wrong).unwrap();
        let fallback = match download.ended(&mut releases).unwrap() {
            Next::Get(want) => want,
            other => panic!("expected plain fallback after damaged .gz, got {other:?}"),
        };
        assert_eq!(
            (&fallback.path, fallback.from, fallback.spare),
            (&plain_path, 0, false)
        );
        download.piece(&mut releases, 0, &wrong).unwrap();
        assert_eq!(download.ended(&mut releases), Err(Error::Damaged));

        // 3. A cut `.gz` download that wrote partial plain bytes resumes from the plain file with `Range`.
        let (mut releases, _) = start(&Pretend::new(1), sample());
        let (mut download, _) = Download::new(&releases, None);
        download
            .piece(&mut releases, 0, &signed(&new.list))
            .unwrap();
        let first = match download.ended(&mut releases).unwrap() {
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
        let resumed = match download.ended(&mut releases).unwrap() {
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
        assert_eq!(download.ended(&mut releases), Ok(Next::Ready));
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
        let want = match download.ended(&mut releases).unwrap() {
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
        assert_eq!(download.ended(&mut releases), Ok(Next::Ready));
    }
}
