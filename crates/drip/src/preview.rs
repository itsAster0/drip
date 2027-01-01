//! `drip preview`: sends a build to a self-expiring preview channel `preview/<slug>` and prints a
//! landing page address and terminal QR code. Refuses saved-value changes unless `--allow-saved`
//! is given.

use crate::cli;
use crate::lists::{add_saved, all_sources, saved_names};
use crate::load;
use crate::needs;
use crate::older::shown;
use crate::paint;
use crate::qr;
use crate::release::{
    Result, Revert, Scripts, no_key, note, now, one, read, say, serve_preview, write_ways_back,
};
use crate::rollback::ask;
use crate::send::{self, make_waiting};
use crate::targets;
use drip_compiler::environment::Mode;
use drip_compiler::saved;
use drip_engine::release::{List, is_slug};
use drip_release::{
    About, Keys, Manifest, Release, Sent, SignerConfig, Way, WaysBack, gone, lost, plan_preview,
    sign_ways_back, stays, swapped,
};
use drip_server::words::moment;
use drip_server::{DEFAULT_PREVIEW_TTL, LocalZone, read_preview_ttl, shown_span};
use std::collections::BTreeSet;
use std::path::Path;

struct Done {
    text: String,
    json: String,
}

pub fn command(it: cli::Preview) -> bool {
    paint::json_mode(it.json);
    let json = it.json;
    let result = preview(it);
    if json {
        return match result {
            Ok(done) => {
                say(Ok(done.text));
                println!("{}", done.json);
                true
            }
            Err(errors) => {
                let messages = errors.clone();
                say(Err(errors));
                println!("{}", crate::json::failed(&messages));
                false
            }
        };
    }
    say(result.map(|it| it.text))
}

fn preview_json(
    channel: &str,
    number: u64,
    version: &str,
    url: &str,
    page: Option<u16>,
    ends_at: u64,
    sent: bool,
) -> String {
    crate::json::good(&[
        ("channel", crate::json::text(channel)),
        ("release", number.to_string()),
        ("version", crate::json::text(version)),
        (
            "link",
            if page == Some(404) {
                "null".into()
            } else {
                crate::json::text(url)
            },
        ),
        ("ends_at", ends_at.to_string()),
        ("sent", sent.to_string()),
    ])
}

fn preview(it: cli::Preview) -> Result<Done> {
    let slug = it.slug.as_str();
    if !is_slug(slug) {
        return Err(one(format!(
            "`{slug}` isn't a preview name. Use 1 to 30 of a-z, 0-9 and `-`, not starting with `-`"
        )));
    }
    let ttl = match &it.ttl {
        Some(text) => read_preview_ttl(text).map_err(one)?,
        None => DEFAULT_PREVIEW_TTL,
    };
    let about = About {
        data: crate::release::data::read(it.data)?,
        ..About::default()
    };
    let file = &it.app.app.file;
    crate::release::require_login(file, !it.tries, it.tries)?;
    let manifest_path = Path::new(&it.app.manifest);
    let (apps, problems) = load(std::slice::from_ref(file));
    let Some(app) = apps.first().filter(|_| problems.is_empty()) else {
        return Err(problems);
    };
    let (typed, check_errors) = app.check_with(Mode::Build, it.strict.on());
    for error in &check_errors {
        if !error.warning || error.code == "W10" {
            paint::err(shown(app, error));
        }
    }
    let mut typed = typed.ok_or(vec![])?;
    typed.asks_user = needs::asked(app, &typed)?;
    targets::one_release(app)?;
    let manifest = Manifest::read(&read(manifest_path)?);
    let manifest = manifest.map_err(|why| one(format!("{}: {why}", manifest_path.display())))?;
    let scripts = Scripts::new(app, &typed, &manifest)?;
    let project = &app.folder;
    let signer = SignerConfig::from_cli(it.sign.sign_cmd, None).map_err(one)?;
    let keys = Keys::new(project).with_signer(signer);
    let command = format!("{file} {}", manifest_path.display());
    let (kept, online) = send::begin(
        project,
        &manifest.app,
        &command,
        !it.tries,
        None,
        false,
        &keys,
    )?;
    let online = online.ok_or_else(|| {
        one("No server is named\n  Fix: write `server https://..` with the address of your server into the file `release/settings`".into())
    })?;
    if online.book.is_none() && !online.deferred() {
        return Err(one(format!(
            "{} doesn't know {} yet\n  Fix: send the first release with `drip release {command} --send` first",
            online.server.address, manifest.app
        )));
    }

    let no_key = no_key(file);
    let has_key = keys.can_sign_first();
    let key = kept.key_for(&keys, file, false, it.tries)?;
    let now_app = scripts.build(&manifest, key)?;
    let warnings = scripts.permissions(&now_app.list, &manifest)?;

    let old =
        || {
            let inside = kept.builds.iter().map(|build| &build.app.list);
            let sent = kept.sent.iter();
            inside.chain(sent.filter(|it| {
                !kept.history.went_back(it.number) && !kept.history.is_refresh(it.number)
            }))
        };
    let mut in_source = List::default();
    let all_saved = saved(&typed);
    add_saved(&mut in_source, &typed, &all_saved);
    let there = in_source.saved.keys().cloned().chain(all_sources(&typed));
    let gone_names = gone(&there.collect(), old(), &kept.gone);
    let now_s = now();
    let planned = plan_preview(
        &kept.builds,
        &now_app,
        &kept.sent,
        &kept.history,
        &in_source,
        slug,
        now_s,
        &about,
        |can, who| {
            let mut made = match scripts.take_cached(can) {
                Some(made) => made,
                None => scripts.compile(can, who)?.made,
            };
            made.list.gone.extend(gone_names.iter().cloned());
            Ok(made)
        },
    )?;

    let mut may_go = kept.gone.clone();
    may_go.extend(all_sources(&typed));
    let moved = kept.moved();
    let mut missing_saved = lost(&in_source, old(), &may_go, &moved);
    let names: Vec<_> = all_saved
        .iter()
        .map(|s| saved_names(&typed, s.id))
        .collect();
    missing_saved.extend(swapped(names.iter(), old()));
    if !missing_saved.is_empty() {
        return Err(missing_saved);
    }

    if !planned.saved_changes.is_empty() && !it.allow_saved {
        let mut lines = vec!["A preview can't change saved values:".to_string()];
        for line in &planned.saved_changes {
            lines.push(format!("  {line}"));
        }
        lines.push(
            "  Fix: undo those saved changes, or pass `--allow-saved` (what testers save will stay on their phones, and later releases will be checked against it)"
                .into(),
        );
        return Err(one(lines.join("\n")));
    }

    let air: Vec<&Release> = planned
        .plan
        .groups
        .iter()
        .filter_map(|group| match &group.way {
            Way::Air(release) => Some(&**release),
            _ => None,
        })
        .collect();
    if air.is_empty() {
        return Err(one(format!(
            "No existing app build can run this preview over the air\n{}",
            planned.plan
        )));
    }

    let channel_name = format!("preview/{slug}");
    let url = format!(
        "{}/ext/preview/{}/{slug}",
        online.server.address, manifest.app
    );
    let (zone, zone_note) = LocalZone::system_or_utc();
    if let Some(msg) = zone_note {
        eprintln!("{msg}");
    }
    let end_at = now_s.saturating_add(ttl);
    let number = planned.plan.number;
    let version = planned.plan.version.clone();

    let mut said = planned.plan.to_string() + &warnings;
    said += &scripts.asset_warnings();
    said += &stays(names.iter(), old(), &moved, planned.plan.number);
    if !planned.saved_changes.is_empty() {
        said += "Warning: this preview changes saved values (`--allow-saved`):\n";
        for line in &planned.saved_changes {
            said += &format!("  {line}\n");
        }
        said +=
            "What testers save stays on their phones, and later releases are checked against it\n";
    }
    said += &format!(
        "Preview `{channel_name}` goes to {} for {}, ending on {}\n",
        online.server.address,
        shown_span(ttl),
        moment(end_at, Some(&zone))
    );
    let revert = if it.no_revert {
        Revert::None
    } else {
        Revert::Before
    };
    let ways = kept.ways_back(&planned.plan, revert, None, &online);
    let after = after_end(&channel_name, planned.plan.number, &ways, air.len());
    said += &after;
    if it.tries {
        // The page isn't there before the preview is, so nobody can ask for it yet.
        let page = None;
        said += &share_block(&url, &channel_name, page);
        said += "This was only a try: nothing is signed or written\n";
        if !has_key {
            said += &no_key;
        }
        let json = preview_json(&channel_name, number, &version, &url, page, end_at, false);
        return Ok(Done { text: said, json });
    }
    if !has_key {
        return Err(one(no_key));
    }
    paint::out(said.trim_end());
    if !it.yes {
        ask("Send preview?")?;
    }

    let signed = planned.plan.sign(&keys, &kept.builds).map_err(one)?;
    let back = sign_ways_back(&ways, &keys, &planned.plan, &kept.builds).map_err(one)?;
    let to = make_waiting(project)?;
    write_ways_back(&to, planned.plan.number, &back)?;
    let turn = now_app.list.key.turn;
    serve_preview(&to, slug, &air, &signed, turn..turn + 1)?;
    let sent = Sent {
        version: planned.plan.version.clone(),
        back_to: None,
        preview: Some(slug.into()),
        refresh_of: None,
    };
    let lines = scripts.lines.borrow();
    note(&to, &sent, &air, |release| {
        release
            .modules
            .keys()
            .next()
            .and_then(|module| lines.get(module).cloned())
    })?;
    let mut done = online.send_preview(project, &kept, &now_app.list.key, ttl)?;
    done += &format!(
        "Preview `{channel_name}` ends on {}\n",
        moment(end_at, Some(&zone))
    );
    done += &after;
    crate::patches::write(
        &project.join("release"),
        &kept,
        air.iter().map(|it| (&it.list, Some(slug))),
    );
    let page = online.server.preview_page(&manifest.app, slug);
    done += &share_block(&url, &channel_name, page);
    let json = preview_json(&channel_name, number, &version, &url, page, end_at, true);
    Ok(Done { text: done, json })
}

/// What phones do when the preview is over. `all` is how many kinds of builds get it.
fn after_end(channel: &str, number: u64, ways: &WaysBack, all: usize) -> String {
    let good = ways.values().filter(|it| it.is_ok()).count();
    if good == all {
        return format!(
            "After it ends, phones leave `{channel}` on their next look and go back to what they had before it\n"
        );
    }
    let some = if good == 0 { "phones" } else { "some phones" };
    let mut out = format!(
        "After it ends, phones leave `{channel}` on their next look, and {some} keep release {number} until their own channel has a higher number\n"
    );
    let whys = ways.values().filter_map(|it| it.as_ref().err()).flatten();
    let whys: BTreeSet<&String> = whys.collect();
    for why in whys {
        out += &format!("  {}\n", why.replace('\n', "\n  "));
    }
    out
}

fn share_block(url: &str, channel: &str, page: Option<u16>) -> String {
    if page == Some(404) {
        return format!("Channel: {channel}\n");
    }
    match qr::render(url) {
        Ok(code) => format!("Link: {url}\n{code}"),
        Err(why) => format!("{why}\nLink: {url}\n"),
    }
}
