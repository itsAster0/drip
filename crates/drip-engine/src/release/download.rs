//! Gets a release from a plain web server. The engine has no network, so it says which bytes it wants, and the app's native code
//! asks for them. A script has no part in it: a broken one must not be able to stop its own repair.

use super::{Error, File, MAX_LIST, MAX_SIGNATURE, Name, Releases};

/// Where the list for a build is on the server. A phone gets the one that is signed for its first key, so after a change of the key
/// the older phones still find the release that brings the new one.
pub fn list_path(short_name: &str, turn: u32) -> String {
    format!("{short_name}/{turn}.list")
}

/// Where a file of a release is on the server.
pub fn file_path(name: Name) -> String {
    format!("files/{name}")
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
pub struct Download {
    list: Vec<u8>,
    /// What is still missing. The last one is on its way. Nothing before the list is here.
    files: Option<Vec<File>>,
    /// Total bytes of all missing files for this look.
    total: u64,
    /// Bytes of missing files that are already whole.
    done: u64,
    /// Bytes received so far of the file currently being downloaded.
    current: u64,
}

impl Download {
    /// The first thing to ask for.
    pub fn new(releases: &Releases) -> (Self, Want) {
        let download = Download {
            list: Vec::new(),
            files: None,
            total: 0,
            done: 0,
            current: 0,
        };
        let want = Want {
            path: releases.list_path(),
            from: 0,
            most: (4 + MAX_SIGNATURE + MAX_LIST) as u64,
        };
        (download, want)
    }

    /// Bytes loaded so far and total bytes to download, once the list has been accepted and files are needed.
    pub fn progress(&self) -> Option<(u64, u64)> {
        self.files.as_ref()?;
        if self.total == 0 {
            return None;
        }
        let loaded = self.done.saturating_add(self.current).min(self.total);
        Some((loaded, self.total))
    }

    /// Some of the bytes that were asked for, in their order. `at` is the place of the first one. A server that sends the whole
    /// file, although only the rest was asked for, begins again with 0. The page of an error has no place here.
    pub fn piece(&mut self, releases: &mut Releases, at: u64, bytes: &[u8]) -> Result<(), Error> {
        let Some(files) = &self.files else {
            if at != self.list.len() as u64 {
                return Err(Error::NotWanted);
            }
            let room = (4 + MAX_SIGNATURE + MAX_LIST).saturating_sub(self.list.len());
            if bytes.len() > room {
                return Err(Error::List("it's too large"));
            }
            self.list.extend(bytes);
            return Ok(());
        };
        let file = files.last().ok_or(Error::NotWanted)?;
        releases.piece(file, at, bytes)?;
        self.current = at.saturating_add(bytes.len() as u64);
        Ok(())
    }

    /// The server has sent everything. The list is checked before any file is asked for, and each file before the next one.
    pub fn ended(&mut self, releases: &mut Releases) -> Result<Next, Error> {
        match &mut self.files {
            None => match releases.offer(&self.list) {
                Ok(files) => {
                    self.total = files.iter().map(|file| u64::from(file.size)).sum();
                    self.done = 0;
                    self.current = 0;
                    self.files = Some(files);
                }
                // What a server has is the newest one for this build, and that can be the one waiting or already running.
                Err(Error::Here | Error::Older { .. }) => {
                    return Ok(if releases.ready().is_some() {
                        Next::Ready
                    } else {
                        Next::Nothing
                    });
                }
                Err(error) => return Err(error),
            },
            Some(files) => {
                let file = files.last().ok_or(Error::NotWanted)?;
                let size = u64::from(file.size);
                releases.whole(file)?;
                files.pop();
                self.done = self.done.saturating_add(size);
                self.current = 0;
            }
        }
        let next = self.files.as_ref().and_then(|files| files.last());
        let Some(file) = next else {
            releases.finish()?;
            return Ok(Next::Ready);
        };
        let from = releases.begun(file);
        self.current = from;
        Ok(Next::Get(Want {
            path: file_path(file.name),
            from,
            most: u64::from(file.size) - from,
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

        /// Looks for an update. The line is cut after `left` bytes.
        fn look(&mut self, releases: &mut Releases, mut left: usize) -> Result<Next, Error> {
            let (mut download, mut want) = Download::new(releases);
            loop {
                self.asked.push(want.clone());
                let file = &self.files[&want.path];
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
        let (mut download, _) = Download::new(&releases);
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
        let (mut download, want) = Download::new(&releases);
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
        let (mut download, _) = Download::new(&releases);
        assert_eq!(download.progress(), None);
        download
            .piece(&mut releases, 0, &signed(&new.list))
            .unwrap();
        let first = match download.ended(&mut releases).unwrap() {
            Next::Get(want) => want,
            other => panic!("expected file, got {other:?}"),
        };
        assert_eq!(download.progress(), Some((0, 30)));
        let first_bytes = new
            .files
            .iter()
            .find(|bytes| file_path(sha256(bytes)) == first.path)
            .unwrap();
        download.piece(&mut releases, 0, &first_bytes[..5]).unwrap();
        assert_eq!(download.progress(), Some((5, 30)));
        // Cut off and resume on a fresh Download.
        let (mut download, _) = Download::new(&releases);
        download
            .piece(&mut releases, 0, &signed(&new.list))
            .unwrap();
        let resumed = match download.ended(&mut releases).unwrap() {
            Next::Get(want) => want,
            other => panic!("expected resumed file, got {other:?}"),
        };
        assert_eq!(resumed.from, 5);
        assert_eq!(download.progress(), Some((5, 30)));
        download.piece(&mut releases, 5, &first_bytes[5..]).unwrap();
        let done_first = first_bytes.len() as u64;
        assert_eq!(download.progress(), Some((done_first, 30)));
        let second = match download.ended(&mut releases).unwrap() {
            Next::Get(want) => want,
            other => panic!("expected second file, got {other:?}"),
        };
        let second_bytes = new
            .files
            .iter()
            .find(|bytes| file_path(sha256(bytes)) == second.path)
            .unwrap();
        download.piece(&mut releases, 0, second_bytes).unwrap();
        assert_eq!(download.progress(), Some((30, 30)));
        assert_eq!(download.ended(&mut releases), Ok(Next::Ready));
    }
}
