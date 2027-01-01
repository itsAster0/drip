//! `--send`: brings a new release to the server. Until the server has taken it, it waits in `release/waiting`, so nothing in `release` ever
//! says that something was sent that wasn't. Somebody else may get the number first, and the network may end before the answer.

use crate::native::files_in;
use crate::others;
use crate::release::{Kept, Result, at, one, read, write};
use crate::server::{Book, Server};
use drip_engine::release::{Key, List, Name, Rule, Signer, sha256};
use drip_release::{
    BackTo, Keys, Listed, Release, SignKey, SignKind, Slip, Went, called, same_content, signed_by,
    verify, went_by_air, when,
};
use drip_server::words::{moment, named, replaced_warning, shown_shares};
use drip_server::{Hours, LocalZone, Part, Rollout, Shares, State, parse_moment};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

/// What the server knew when this began.
pub struct Online {
    pub server: Server,
    /// `None` when the app is new there.
    pub book: Option<Book>,
    /// The releases that are only here.
    unsent: Vec<u64>,
    /// Reading this server itself needs a signature. Wait for "Send it?".
    deferred: bool,
}

fn waiting(project: &Path) -> PathBuf {
    project.join("release/waiting")
}

/// Before anything is planned: looks for the releases of others, in git and on the server, and reads what is here.
pub fn begin(
    project: &Path,
    app: &str,
    command: &str,
    send: bool,
    second: Option<&Path>,
    use_second: bool,
    keys: &Keys,
) -> Result<(Kept, Option<Online>)> {
    let Some(server) = Server::of(project, app)? else {
        if send {
            return Err(one(
                "Nobody said where to send it\n  Fix: write `server https://..` with the address of your server into the file `release/settings`"
                    .into(),
            ));
        }
        others::look(project, false)?;
        return Ok((Kept::read(&project.join("release"))?, None));
    };
    let last = Kept::read(&project.join("release"))?;
    let server = server
        .with(second, use_second)
        .with_keys(keys.clone())
        .with_known_first(last.last_key().map(|it| it.public.clone()));
    if !server.has_login() {
        if waiting(project).join("slip").exists() {
            return Err(one(format!(
                "{}\nThe last release was on its way to the server when something stopped, and nobody knows whether it arrived. Run `drip sync` or send with a login to find out",
                server.login_needed()
            )));
        }
        if send {
            server.need_login()?;
        }
        others::look(project, false)?;
        eprintln!(
            "Nobody else's releases were looked for on the server: {}",
            server.login_needed()
        );
        return Ok((
            last,
            Some(Online {
                server,
                book: None,
                unsent: vec![],
                deferred: true,
            }),
        ));
    }
    let book = match server.book(last.last_key()) {
        Ok(book) => {
            others::look(project, true)?;
            settle(project, book.as_ref())?;
            book
        }
        Err(no) if send => return Err(no.into()),
        Err(no) => {
            if waiting(project).join("slip").exists() {
                return Err(one(format!(
                    "{}\nThe last release was on its way there when something stopped, and nobody knows whether it arrived. Try again when the server can be asked",
                    no.why
                )));
            }
            others::look(project, false)?;
            eprintln!(
                "Nobody else's releases were looked for on the server: {}",
                no.why
            );
            return Ok((last, None));
        }
    };
    let kept = Kept::read(&project.join("release"))?;
    let unsent = compare(&server, book.as_ref(), &kept, command)?;
    let online = Online {
        server,
        book,
        unsent,
        deferred: false,
    };
    Ok((kept, Some(online)))
}

/// What waits is moved to its place when it did arrive. Otherwise nobody has it, so it's as if it had never been made.
pub fn settle(project: &Path, book: Option<&Book>) -> Result<()> {
    let waiting = waiting(project);
    if !waiting.exists() {
        return Ok(());
    }
    let signed = waiting.join("slip");
    if signed.exists() {
        let name = sha256(&read(&signed)?);
        let there = book.into_iter().flat_map(|it| it.state.slips.values());
        if let Some((_, slip)) = there.clone().find(|it| it.0 == name) {
            println!(
                "Release {} had arrived when the last try stopped",
                slip.number
            );
            return move_in(project);
        }
    }
    fs::remove_dir_all(&waiting).map_err(|error| at(&waiting, error))
}

/// The SHA-256 of each list of a release that is here.
fn lists_of(kept: &Kept, number: u64) -> BTreeSet<Name> {
    let lists = kept.sent.iter().filter(|it| it.number == number);
    lists
        .filter_map(|it| kept.sent_bytes(it).ok())
        .map(|it| sha256(&it))
        .collect()
}

/// `release 9, version 42.7, of 2026-12-25 18:02 UTC, by Ann`
pub fn described(slip: &Slip) -> String {
    format!(
        "release {}, version {}, of {}, by {}",
        slip.number,
        slip.version,
        when(slip.at),
        slip.by
    )
}

/// The releases that differ between here and the server: those that are missing here, and those that are another one.
pub fn differences<'a>(book: &'a Book, kept: &Kept) -> (Vec<&'a Slip>, Vec<&'a Slip>) {
    let (mut missing, mut other) = (vec![], vec![]);
    for (_, slip) in book.state.slips.values() {
        let ours = lists_of(kept, slip.number);
        let theirs: BTreeSet<Name> = slip.lists.iter().map(|it| it.list).collect();
        if ours.is_empty() {
            missing.push(slip);
        } else if ours != theirs {
            other.push(slip);
        }
    }
    (missing, other)
}

/// What to do when two people made a release with the same number.
pub fn two_made_it(server: &Server, slip: &Slip) -> String {
    format!(
        "{} has {}. The release {} here is another one, so two people made it\n  \
         Fix: move the files `{}-*` and `{}.about` out of `release/sent`, and a build of that release out of `release/builds`. Then get theirs with `drip sync`, and make yours again. It gets the next number",
        server.address,
        described(slip),
        slip.number,
        slip.number,
        slip.number
    )
}

/// Stops when the server has something that isn't here. Gives the releases that are only here.
fn compare(server: &Server, book: Option<&Book>, kept: &Kept, command: &str) -> Result<Vec<u64>> {
    let here: BTreeSet<u64> = kept.sent.iter().map(|it| it.number).collect();
    let Some(book) = book else {
        return Ok(here.into_iter().collect());
    };
    let (missing, other) = differences(book, kept);
    if let Some(slip) = other.first() {
        return Err(one(two_made_it(server, slip)));
    }
    if !missing.is_empty() {
        let all: Vec<String> = missing.iter().map(|it| described(it)).collect();
        return Err(one(format!(
            "{} has {}, and that isn't here\n  Fix: get it first (`drip sync {command}`)",
            server.address,
            all.join(", and ")
        )));
    }
    let there = &book.state.slips;
    Ok(here
        .into_iter()
        .filter(|it| !there.contains_key(it))
        .collect())
}

impl Online {
    /// Check the authenticated history before signing any list. A login lets
    /// us do this before the question, without touching either private key.
    pub fn confirmed(&mut self, kept: &Kept, command: &str, refresh: Option<u64>) -> Result<()> {
        if self.deferred {
            let book = self.server.book(kept.last_key())?;
            if book.is_none() {
                return Err(one("Adding an app needs a login in `.keys/login`".into()));
            }
            self.unsent = compare(&self.server, book.as_ref(), kept, command)?;
            self.book = book;
            self.deferred = false;
        }
        if let Some(of) = refresh {
            self.check_refresh(of)?;
        }
        Ok(())
    }

    /// A refresh may only reach channels that already have the release.
    pub fn check_refresh(&self, of: u64) -> Result<()> {
        let Some(book) = &self.book else {
            return Err(one(
                "No release was sent to this server yet, so there is nothing to refresh".into(),
            ));
        };
        if let Some(why) = book.state.refresh_blocked() {
            return Err(one(why));
        }
        if self.has_unsent() {
            return Err(one(
                "Send the releases made here before refreshing them".into()
            ));
        }
        if book
            .state
            .lands_in(&Slip {
                refresh_of: Some(of),
                ..Slip::default()
            })
            .is_empty()
        {
            return Err(one(format!(
                "No channel has release {of} for all phones, so there is nothing to refresh"
            )));
        }
        Ok(())
    }

    /// The releases that some channel has taken back, as far as it's known by now.
    pub fn taken_back(&self) -> BTreeSet<u64> {
        let taken = self.book.iter().flat_map(|it| &it.state.taken_back);
        taken.copied().collect()
    }

    /// Phones that were brought back from a release refuse its code for good, so sending it again deserves a word.
    pub fn same_as_taken_back(&self, kept: &Kept, air: &[&Release]) -> String {
        let taken = self.taken_back();
        let same = |old: &&List| {
            let is =
                |it: &&Release| it.list.made_for == old.made_for && same_content(&it.list, old);
            taken.contains(&old.number) && air.iter().any(is)
        };
        let numbers: BTreeSet<u64> = kept.sent.iter().filter(same).map(|it| it.number).collect();
        let one = |it: u64| {
            format!(
                "Warning: this is the code of release {it}, which was taken back. Phones that went back from it don't take it again\n"
            )
        };
        numbers.into_iter().map(one).collect()
    }

    /// Whether the history still needs an authenticated read.
    pub fn deferred(&self) -> bool {
        self.deferred
    }

    /// Resolves `--share`, `--for`, `--steps` and `--at` on `drip release --send`, inheriting omitted fields from app defaults.
    pub fn resolve_rollout(
        &self,
        share: Option<&str>,
        rule: Option<&str>,
        steps: Option<&str>,
        at: Option<&str>,
        now_s: u64,
    ) -> Result<Rollout> {
        let (zone, zone_note) = LocalZone::system_or_utc();
        if let Some(msg) = zone_note
            && (steps.is_some() || at.is_some())
        {
            eprintln!("{msg}");
        }
        let default_shares = self
            .book
            .as_ref()
            .map_or_else(Shares::all, |it| it.state.new_shares.clone());
        let default_rule = self
            .book
            .as_ref()
            .map_or_else(Rule::all, |it| it.state.new_rule.clone());
        let default_hours = self.book.as_ref().and_then(|it| it.state.new_hours);
        let shares = match share {
            Some(text) => Shares::read(text).map_err(one)?,
            None => default_shares,
        };
        let rule = match rule {
            Some(text) => Rule::read(text).map_err(one)?,
            None => default_rule,
        };
        let hours = match steps {
            Some(text) => Hours::read(text, zone.offset_at(now_s)).map_err(one)?,
            None => default_hours,
        };
        let at = match at {
            Some(text) => {
                let ts = parse_moment(text, &zone).map_err(one)?;
                if ts <= now_s {
                    return Err(one(
                        "That time has passed already. Leave out `--at` to begin now".into(),
                    ));
                }
                if ts > now_s.saturating_add(90 * 86_400) {
                    return Err(one("`--at` can be at most 90 days ahead".into()));
                }
                Some(ts)
            }
            None => None,
        };
        Ok(Rollout {
            shares,
            rule,
            hours,
            at,
        })
    }

    /// Says where a new release goes and to whom, before anybody is asked. Without a number nothing is new here.
    pub fn will(
        &self,
        new: Option<(u64, Option<BackTo>, Option<u64>, bool)>,
        rollout: Option<&Rollout>,
    ) -> Result<String> {
        let mut out = String::new();
        let address = &self.server.address;
        if self.deferred && rollout.is_none() {
            return Ok(format!(
                "After confirmation, check the releases on {address} and send there with its channel settings. A login in `.keys/login` lets you see them first.\n"
            ));
        }
        if self.book.is_none() && !self.deferred {
            if !self.server.has_login() {
                return Err(one(format!(
                    "{address} doesn't know this app yet, and adding it needs a login\n  \
                     Fix: whoever has the login sends the first release. Or put what `drip-server login` shows into the file `.keys/login`"
                )));
            }
            out += &format!("The app is new on {address}. It's added with its two public keys\n");
        }
        if rollout.is_some() && !self.server.has_login() {
            return Err(one(format!(
                "Sending with `--share`, `--for`, `--at` or `--steps` needs a login of {address}\n  \
                 Fix: put what `drip-server login` shows into the file `.keys/login`, or into `DRIP_LOGIN`"
            )));
        }
        if !self.unsent.is_empty() {
            let all: Vec<String> = self.unsent.iter().map(u64::to_string).collect();
            let (end, goes) = match all.len() {
                1 => ("", "that goes"),
                _ => ("s", "those go"),
            };
            out += &format!(
                "{address} doesn't have release{end} {} yet, so {goes} there first\n",
                all.join(", ")
            );
        }
        let Some((number, back_to, refresh_of, air)) = new else {
            return Ok(out);
        };
        if !air {
            out += &format!(
                "Release {number} goes to {address} for the other developers. Phones get it from the store\n"
            );
            return Ok(out);
        }
        let slip = Slip {
            number,
            back_to,
            refresh_of,
            ..Slip::default()
        };
        let (channels, resolved) = match &self.book {
            Some(book) => (
                book.state.lands_in(&slip),
                book.state.rollout_of(&slip, rollout),
            ),
            None => (
                vec![drip_server::MAIN.to_string()],
                rollout.cloned().unwrap_or(Rollout {
                    shares: Shares::all(),
                    rule: Rule::all(),
                    hours: None,
                    at: None,
                }),
            ),
        };
        let (zone, _) = LocalZone::system_or_utc();
        let when_at = resolved
            .at
            .map(|t| format!(", beginning on {}", moment(t, Some(&zone))))
            .unwrap_or_default();
        out += &format!(
            "Release {number} goes to {address}, to {}{when_at}\n",
            shown_shares(&resolved.shares, &resolved.rule, resolved.hours, &channels)
        );
        if let Some(book) = &self.book {
            let is_all = resolved.shares.now == 100 && resolved.rule.is_empty();
            for channel in &channels {
                if resolved.at.is_none()
                    && let Some(warn) = replaced_warning(&book.state, channel, number, is_all)
                {
                    out += &format!("  {warn}\n");
                }
                if let Some(w) = book
                    .state
                    .channels
                    .get(channel)
                    .and_then(|it| it.waiting.as_ref())
                {
                    if back_to.is_some() || (resolved.at.is_none() && w.release <= number) {
                        out += &format!(
                            "  This also takes back {} in `{channel}`, which was waiting to begin on {}\n",
                            named(&book.state, w.release),
                            moment(w.at, Some(&zone))
                        );
                    } else if resolved.at.is_some() {
                        out += &format!(
                            "  This replaces waiting {} in `{channel}`, which was going to begin on {}\n",
                            named(&book.state, w.release),
                            moment(w.at, Some(&zone))
                        );
                    }
                }
            }
        }
        Ok(out)
    }

    pub fn has_unsent(&self) -> bool {
        self.deferred || !self.unsent.is_empty()
    }

    /// Sends what is missing there, and then the release that waits, if there is one. `second` is the file of the second key when this
    /// release brings a new first one.
    pub fn send(
        &self,
        project: &Path,
        kept: &Kept,
        key: &Key,
        second: Option<&Path>,
        use_second: bool,
        rollout: Option<&Rollout>,
    ) -> Result<String> {
        self.send_inner(project, kept, key, second, use_second, rollout, None)
    }

    /// Sends what is missing there, and then the preview release that waits, creating or extending
    /// its preview channel for `ttl` seconds atomically.
    pub fn send_preview(&self, project: &Path, kept: &Kept, key: &Key, ttl: u64) -> Result<String> {
        self.send_inner(project, kept, key, None, false, None, Some(ttl))
    }

    #[allow(clippy::too_many_arguments)]
    fn send_inner(
        &self,
        project: &Path,
        kept: &Kept,
        key: &Key,
        second: Option<&Path>,
        use_second: bool,
        rollout: Option<&Rollout>,
        preview_ttl: Option<u64>,
    ) -> Result<String> {
        let keys = self.server.keys();
        let by = name_of(project);
        let mut state: Option<&State> = self.book.as_ref().map(|it| &it.state);
        let mut seen = match &self.book {
            Some(book) => book.seen,
            None => {
                let receipt = self.server.add(key, keys.second_public().map_err(one)?)?;
                receipt.seen
            }
        };
        let mut after = state
            .take()
            .and_then(|it| it.slips.last_key_value())
            .map(|it| it.1.0);
        let parcel = |from: &Kept,
                      number: u64,
                      after: Option<Name>,
                      second_file: Option<&Path>,
                      with_second: bool| {
            let (slip, parts) = parcel(from, kept, number, keys, after, &by)?;
            let (sign_key, expected) = if with_second {
                (SignKey::Second, keys.second_public().map_err(one)?)
            } else {
                (SignKey::First, key.public.clone())
            };
            let signed = keys
                .signed_for(
                    SignKind::Slip,
                    &slip.app,
                    sign_key,
                    second_file,
                    &expected,
                    slip.encode().as_bytes(),
                )
                .map_err(one)?;
            Ok::<_, Vec<String>>((slip, parts, signed))
        };
        let mut said = String::new();
        for &number in &self.unsent {
            let (slip, parts, signed) = parcel(kept, number, after, None, false)?;
            let receipt = self.server.send(seen, &parts, &signed, None)?;
            said += &receipt.late_text();
            seen = receipt.seen;
            said += &format!("Sent release {number}, version {}\n", slip.version);
            after = Some(sha256(&signed));
        }
        let waiting = waiting(project);
        if !waiting.exists() {
            return Ok(said);
        }
        let new = Kept::read(&waiting)?;
        let number = new.sent.first().map_or(0, |it| it.number);
        // Who is new there came with this key already.
        let rotate_on_server = use_second
            && self
                .book
                .as_ref()
                .map(|it| it.state.key.turn)
                .is_some_and(|it| it < key.turn);
        let (slip, parts, signed) = parcel(
            &new,
            number,
            after,
            second.filter(|_| rotate_on_server),
            rotate_on_server,
        )?;
        write(&waiting.join("slip"), &signed)?;
        let sent = match preview_ttl {
            Some(ttl) => self.server.send_preview(seen, &parts, &signed, ttl),
            None => self.server.send(seen, &parts, &signed, rollout),
        };
        match sent {
            Ok(receipt) => said += &receipt.late_text(),
            // The answer may have been lost after this release landed. Ask state, not the words.
            Err(no)
                if no.status == Some(409)
                    || no.status.is_none()
                    || no.status.is_some_and(|it| it >= 500) =>
            {
                let checked = self.server.book(Some(key));
                match checked {
                    Ok(Some(book)) => {
                        let name = sha256(&signed);
                        let there = book.state.slips.values().any(|(digest, _)| *digest == name);
                        if there {
                            move_in(project)?;
                            said += &format!("Sent release {number}, version {}\n", slip.version);
                            return Ok(said);
                        }
                        if no.status == Some(409) {
                            fs::remove_dir_all(&waiting).map_err(|error| at(&waiting, error))?;
                            let why = match book.state.slips.get(&number) {
                                Some((_, theirs)) if theirs.number == number => format!(
                                    "Release {number} is there already. {} made it on {}",
                                    theirs.by,
                                    when(theirs.at)
                                ),
                                _ => no.why,
                            };
                            return Err(one(
                                why + "\nYours wasn't sent, and nothing in `release` has changed\n  Fix: get theirs (`drip sync`, and `git pull` for the sources), and make yours again. It gets the next number"
                            ));
                        }
                        if no.status.is_none() || no.status.is_some_and(|it| it >= 500) {
                            return Err(one(format!(
                                "{}\nNobody knows whether release {number} arrived. The next `drip release` or `drip sync` finds out",
                                no.why
                            )));
                        }
                    }
                    _ => {
                        return Err(one(format!(
                            "{}\nNobody knows whether release {number} arrived. The next `drip release` or `drip sync` finds out",
                            no.why
                        )));
                    }
                }
                return Err(one(no.why));
            }
            // The server has refused it, so nobody has it.
            Err(no) if no.status.is_some_and(|it| (400..500).contains(&it)) => {
                fs::remove_dir_all(&waiting).map_err(|error| at(&waiting, error))?;
                return Err(one(
                    no.why + "\nNothing was sent, and nothing in `release` has changed"
                ));
            }
            Err(no) => {
                return Err(one(format!(
                    "{}\nNobody knows whether release {number} arrived. The next `drip release` or `drip sync` finds out",
                    no.why
                )));
            }
        }
        move_in(project)?;
        said += &format!("Sent release {number}, version {}\n", slip.version);
        Ok(said)
    }
}

/// How this person is called in the history of the releases: as in git, or as `DRIP_NAME` says.
fn name_of(project: &Path) -> String {
    if let Ok(name) = std::env::var("DRIP_NAME") {
        return called(&name);
    }
    let folder = if project.as_os_str().is_empty() {
        Path::new(".")
    } else {
        project
    };
    let git = Command::new("git")
        .args(["config", "user.name"])
        .current_dir(folder)
        .output();
    let name = git.ok().filter(|it| it.status.success());
    let name = name.map(|it| String::from_utf8_lossy(&it.stdout).into_owned());
    called(
        &name
            .or_else(|| std::env::var("USER").ok())
            .unwrap_or_default(),
    )
}

/// Everything of a release that the server keeps. `from` has its files, and `all` every release before it.
fn parcel(
    from: &Kept,
    all: &Kept,
    number: u64,
    keys: &Keys,
    after: Option<Name>,
    by: &str,
) -> Result<(Slip, BTreeMap<Part, Vec<u8>>)> {
    let mut parts = BTreeMap::new();
    let mut paper = |bytes: Vec<u8>| {
        let name = sha256(&bytes);
        parts.insert(Part::Paper(name), bytes);
        name
    };
    let mine: Vec<&List> = from.sent.iter().filter(|it| it.number == number).collect();
    let build = from.builds.iter().find(|it| it.app.list.number == number);
    let first = keys.first_public().map_err(one)?;
    let (mut lists, mut ways_back, mut backs) = (vec![], vec![], vec![]);
    for list in &mine {
        let bytes = from.sent_bytes(list)?;
        let name = sha256(&bytes);
        let mut signed = from.signed(list, &bytes)?;
        if signed.is_none()
            && list.key.public == first
            && went_by_air(&all.builds, &all.sent, &all.history, list)
        {
            // Only the newest signed list of each build is kept here. The bytes that are signed are the same, so this one is as good.
            signed = Some(
                keys.signed_for(
                    SignKind::List,
                    &list.app,
                    SignKey::First,
                    None,
                    &list.key.public,
                    &bytes,
                )
                .map_err(one)?,
            );
        }
        let inside = build.is_some_and(|it| it.app.list.made_for == list.made_for);
        if inside {
            lists.push(Listed {
                list: name,
                went: Went::Inside,
            });
        }
        if let Some(signed) = signed {
            lists.push(Listed {
                list: name,
                went: Went::Air(paper(signed)),
            });
            // One that an older first key signed is of no use to phones that know the new one.
            if list.key.public == first
                && let Some(back) = from.way_back(list)?
                && let Some((signer, bytes)) = signed_by(&back, &first, &first, &verify)
                && signer == Signer::First
            {
                backs.push(List::decode(bytes).map_err(|why| one(why.to_string()))?);
                ways_back.push((sha256(bytes), paper(back.clone())));
            }
        } else {
            paper(bytes);
            if !inside {
                lists.push(Listed {
                    list: name,
                    went: Went::Past,
                });
            }
        }
    }
    let build = match build {
        Some(build) => {
            let bytes = from.build_bytes(build)?;
            let native = from.native(build)?;
            Some((build.number, paper(bytes), paper(native)))
        }
        None => None,
    };
    // The server may have cleaned up what only a way back needs.
    let all_lists: Vec<&List> = mine.iter().copied().chain(&backs).collect();
    for file in all_lists.iter().flat_map(|it| &it.files) {
        let bytes = from.module(file.name).or_else(|| all.module(file.name));
        let bytes = bytes.filter(|it| sha256(it) == file.name);
        let bytes = bytes.ok_or_else(|| {
            one(format!(
                "A module of release {number} isn't here: {}\n  Fix: copy it into `release/server/files` from the computer that made the release",
                file.name
            ))
        })?;
        parts.insert(Part::File(file.name), bytes);
    }
    for (rel, asset) in all_lists.iter().flat_map(|it| &it.air_assets) {
        if parts.contains_key(&Part::File(asset.name)) {
            continue;
        }
        let bytes = from.module(asset.name).or_else(|| all.module(asset.name));
        let bytes = bytes.filter(|it| sha256(it) == asset.name);
        let bytes = bytes.ok_or_else(|| {
            one(format!(
                "A picture `{rel}` of release {number} isn't here: {}\n  Fix: copy it into `release/server/files` from the computer that made the release",
                asset.name
            ))
        })?;
        parts.insert(Part::File(asset.name), bytes);
    }
    let first = mine
        .first()
        .ok_or_else(|| one(format!("release/sent has no release {number}")))?;
    let slip = Slip {
        app: first.app.clone(),
        number,
        version: from.history.version(number).into(),
        at: first.made_at,
        by: by.into(),
        after,
        back_to: from.history.back_to(number),
        preview: from.history.preview_of(number).map(Into::into),
        refresh_of: from.history.refresh_of(number),
        lists,
        ways_back,
        build,
    };
    Ok((slip, parts))
}

/// Puts what waits into its place, the lists of `sent` last. When this stops in between, the next one goes on.
fn move_in(project: &Path) -> Result<()> {
    let (release, waiting) = (project.join("release"), waiting(project));
    // Record `--inside` releases in `release/builds` before replacing `release/app` so a stop in
    // the middle never leaves `release/app` holding an unrecorded release.
    let waiting_builds = waiting.join("builds");
    if waiting_builds.is_dir() {
        for path in files_in(&waiting_builds).map_err(one)? {
            if path.extension().is_some_and(|it| it == "inside") {
                let to = release.join(path.strip_prefix(&waiting).expect("it's in there"));
                let folder = to.parent().unwrap_or(Path::new(""));
                let moved = fs::create_dir_all(folder).and_then(|()| fs::rename(&path, &to));
                moved.map_err(|error| at(&to, error))?;
            }
        }
    }
    let app = waiting.join("app");
    if app.exists() {
        Kept::read(&release)?.replace_app(&app)?;
    }
    let mut files = files_in(&waiting).map_err(one)?;
    let is_last = |it: &PathBuf| {
        it.starts_with(waiting.join("sent")) && it.extension().is_some_and(|it| it == "list")
    };
    files.sort_by_key(is_last);
    for path in files {
        let to = path.strip_prefix(&waiting).expect("it's in there");
        if to == Path::new("slip") || to == Path::new(".gitignore") {
            continue;
        }
        let to = release.join(to);
        let folder = to.parent().unwrap_or(Path::new(""));
        let moved = fs::create_dir_all(folder).and_then(|()| fs::rename(&path, &to));
        moved.map_err(|error| at(&to, error))?;
    }
    let slip = waiting.join("slip");
    fs::remove_file(&slip).map_err(|error| at(&slip, error))?;
    fs::remove_dir_all(&waiting).map_err(|error| at(&waiting, error))
}

/// An empty place for a release that isn't sent yet. git leaves it alone.
pub fn make_waiting(project: &Path) -> Result<PathBuf> {
    let waiting = waiting(project);
    if waiting.exists() {
        fs::remove_dir_all(&waiting).map_err(|error| at(&waiting, error))?;
    }
    write(&waiting.join(".gitignore"), b"*\n")?;
    Ok(waiting)
}
