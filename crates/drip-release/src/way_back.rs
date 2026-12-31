//! The way back from a release, signed together with it. A server that holds it can bring phones from this one release to the code before it,
//! without any key. `docs/release.md` has the rules, in "A way back that is signed in advance".

use std::collections::{BTreeMap, BTreeSet};

use drip_engine::release::{List, Name, Signer, Verify, WayBack, accept, open};

use crate::{
    About, Before, Build, History, Keys, Plan, Sent, SignKey, SignKind, Signed, Way, alike, back,
    back_to_app, sign,
};

/// For the builds with one short name: the list that takes them back, or why there is none.
pub type WaysBack = BTreeMap<String, Result<List, Vec<String>>>;

/// Which way back a release gets.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Leads {
    /// Always to the release inside the app.
    pub to_app: bool,
    /// The release that this one refreshes. What comes before that is what matters.
    pub refresh_of: Option<u64>,
    /// Releases that a server has taken back. Nobody goes back to one of those.
    pub taken_back: BTreeSet<u64>,
}

/// The way back from each release over the air that `plan` has. Each follows the rules of a rollback right after this release, so
/// one that a rollback would refuse, or that needs a person to say yes, isn't there. `file` gives a module by its name.
pub fn ways_back(
    builds: &[Build],
    before: &Before,
    plan: &Plan,
    leads: &Leads,
    mut file: impl FnMut(Name) -> Result<Vec<u8>, String>,
) -> WaysBack {
    let sent = Sent {
        version: plan.version.clone(),
        refresh_of: leads.refresh_of,
        ..Sent::default()
    };
    let history = before.history.with(plan.number, sent);
    let mut all = WaysBack::new();
    for (short_name, same) in alike(builds) {
        let group = plan.groups.iter().find(|it| it.short_name == short_name);
        let Some(Way::Air(release)) = group.map(|it| &it.way) else {
            continue;
        };
        let from = &release.list;
        // It counts as an ordinary release here, also when it's a preview: phones have it, and saved with it.
        let mut now = from.clone();
        now.preview = None;
        let past: Vec<List> = before.past.iter().cloned().chain([now]).collect();
        let after = Before {
            past: &past,
            history: &history,
            moved: before.moved,
        };
        let same: Vec<Build> = same.into_iter().cloned().collect();
        let to = match leads.to_app {
            true => 0,
            false => target(&same, before, from, leads),
        };
        let about = About::default();
        let made = match to {
            0 => back_to_app(&same, &from.key, &after, from.made_at, &about, &mut file),
            to => back(
                &same,
                &from.key,
                &after,
                to,
                from.made_at,
                &about,
                &mut file,
            ),
        };
        let list = made.and_then(|it| {
            let mut groups = it.plan.groups.into_iter();
            match groups.next().map(|it| it.way) {
                Some(Way::Air(release)) => Ok(release.list),
                Some(Way::Store(why)) => Err(why),
                _ => Err(vec!["the code before it is the same".into()]),
            }
        });
        let list = list.and_then(|mut list| {
            list.number = from.number;
            list.important_at = 0;
            list.urgent_at = 0;
            list.preview.clone_from(&from.preview);
            list.way_back = Some(WayBack {
                from: from.number,
                to,
            });
            list.encode().map_err(|why| vec![why.to_string()])?;
            Ok(list)
        });
        all.insert(short_name, list);
    }
    all
}

/// The release whose code these builds ran before `from`, or 0 for the one inside them.
fn target(same: &[Build], before: &Before, from: &List, leads: &Leads) -> u64 {
    let history = before.history.without(&leads.taken_back);
    for &number in history.good().iter().rev() {
        let sent = before
            .past
            .iter()
            .find(|it| it.number == number && it.made_for == from.made_for);
        // They could get nothing from it.
        let Some(sent) = sent else {
            continue;
        };
        if same.iter().any(|it| it.app.list.number >= number) {
            return 0;
        }
        let code = |it: &List| (it.to_app, it.files.clone(), it.air_assets.clone());
        if leads.refresh_of.is_some() && code(sent) == code(from) {
            continue;
        }
        return if sent.to_app { 0 } else { number };
    }
    0
}

/// Signs each way back with the first key, and checks it again as a phone would that has this release.
pub fn sign_ways_back(
    ways: &WaysBack,
    keys: &Keys,
    plan: &Plan,
    builds: &[Build],
) -> Result<Vec<Signed>, String> {
    let second = keys.second_public()?;
    let verify: Box<Verify> = Box::new(sign::verify);
    let mut out = vec![];
    for (short_name, list) in ways {
        let Ok(list) = list else { continue };
        let bytes = list.encode()?;
        let bytes = keys.signed_for(
            SignKind::Revert,
            &list.app,
            SignKey::First,
            None,
            &list.key.public,
            &bytes,
        )?;
        let (signer, _, read) =
            open(&bytes, &list.key.public, &second, &*verify).map_err(|why| why.to_string())?;
        let group = plan.groups.iter().find(|it| it.short_name == *short_name);
        let Some(Way::Air(release)) = group.map(|it| &it.way) else {
            return Err("this way back is from no release".into());
        };
        let ours = builds
            .iter()
            .filter(|it| it.app.list.short_name() == *short_name);
        for build in ours {
            let inside = &build.app.list;
            if signer != Signer::First {
                return Err("the second key can't sign a way back".into());
            }
            accept(inside, &release.list, &list.key, signer, &read)
                .map_err(|why| format!("build {} would refuse it: {why}", build.number))?;
        }
        out.push(Signed {
            short_name: short_name.clone(),
            bytes,
        });
    }
    Ok(out)
}

/// What `drip release` says about the ways back before it asks.
pub fn said(ways: &WaysBack, number: u64, history: &History) -> String {
    let mut out = String::new();
    let mut to: Vec<u64> = ways
        .values()
        .filter_map(|it| it.as_ref().ok()?.way_back)
        .map(|it| it.to)
        .collect();
    to.sort_unstable();
    to.dedup();
    for to in to {
        let what = match to {
            0 => "the release inside the app".into(),
            _ => format!("release {to}, version {}", history.version(to)),
        };
        out += &format!(
            "It also signs the way back from release {number} to {what}. The server can use that without a key (`--no-revert` leaves it out)\n"
        );
    }
    let mut whys: Vec<&String> = ways
        .values()
        .filter_map(|it| it.as_ref().err())
        .flatten()
        .collect();
    whys.sort_unstable();
    whys.dedup();
    if !whys.is_empty() {
        out += &format!("Warning: a server can't take back release {number} by itself\n");
        for why in whys {
            out += &format!("  {}\n", why.replace('\n', "\n  "));
        }
    }
    out
}
