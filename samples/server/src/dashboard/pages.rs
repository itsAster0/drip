//! The pages of the dashboard and what their buttons do.
use super::*;
use drip_code::exports::Constant;
use drip_engine::release::{List, Rule, is_slug, preview_slug};
use drip_release::{BackTo, Slip, Went, when};
use drip_server_core::{
    Batch, ChangeEntry, ChangeKind, Channel, Command, Going, Hours, Item, MAIN, Rollout, Shares,
    State, Waiting, is_plain, shown_span, span,
};

pub(super) fn apps(
    _dash: &Dashboard,
    here: &Here,
    context: &Context<'_>,
) -> Result<String, (u16, String)> {
    let now = words::clock(context);
    let apps = match context.state(Query::Apps) {
        Ok(View::Apps(apps)) => apps,
        Ok(_) => return Err((500, "The server can't read its files".into())),
        Err(why) => return Err(trouble_pair(why)),
    };
    Ok(whole("All apps", Some(here), |out| {
        out.html("<h1>All apps</h1>\n");
        if apps.is_empty() {
            first_steps(out);
            return;
        }
        out.html("<ul>\n");
        for app in apps {
            put!(out; "<li class=\"card\">\n<h2 class=\"top\"><a href=\"/ext/dashboard/" (&app) "\">" (&app) "</a></h2>\n");
            match context.state(Query::App(&app)) {
                Ok(View::App { state, .. }) => {
                    for (name, channel) in &state.channels {
                        if preview_slug(name).is_some() {
                            continue;
                        }
                        out.html("<p class=\"lines\">");
                        out.said(&format!("`{name}` {}", words::has(&state, channel)));
                        out.html("</p>\n");
                        if let Some(warn) = words::behind_warning(&state, name, channel, now) {
                            out.html("<p class=\"bad lines\">");
                            out.said(&warn);
                            out.html("</p>\n");
                        }
                    }
                    let previews = state.preview_count();
                    if previews > 0 {
                        let end = if previews == 1 { "" } else { "s" };
                        put!(out; "<p class=\"soft small\">" (previews) " active preview" (end) "</p>\n");
                    }
                    if may_all(context, &app, drip_server_core::Action::Events)
                        && let Ok(page) = context.changes(&app, None, 1)
                        && let Some(last) = page.items.first()
                    {
                        put!(out; "<p class=\"soft small\">Last change: ");
                        out.text(&last.by);
                        out.html(" ");
                        out.said(&change_text(last, &state));
                        put!(out; ", " (words::ago(last.at, now)) "</p>\n");
                    }
                }
                Ok(_) => {}
                Err(why) => {
                    out.html("<p class=\"bad lines\">");
                    out.said(&trouble_pair(why).1);
                    out.html("</p>\n");
                }
            }
            out.html("</li>\n");
        }
        out.html("</ul>\n");
    }))
}

pub(super) fn first_steps(out: &mut Page) {
    out.html(
        "<p>No app is here yet. The first release adds it. On the computer that has the app and its keys:</p>\n<ol class=\"steps\">\n\
        <li>Put the address of this server into <code>release/settings</code><pre>server https://releases.example.com</pre></li>\n\
        <li>Put your login into <code>.keys/login</code>. It never belongs in git</li>\n\
        <li>Send the release<pre>drip release app.drip AndroidManifest.xml --send</pre></li>\n\
        </ol>\n<p>Then the app is here, with its channel <code>main</code>.</p>\n",
    );
}

fn state_of(context: &Context<'_>, app: &str) -> Result<(u64, u64, State), (u16, String)> {
    match context.state(Query::App(app)) {
        Ok(View::App {
            seen, now, state, ..
        }) => Ok((seen, now, *state)),
        Ok(_) => Err((500, "The server can't read its files".into())),
        Err(why) => Err(trouble_pair(why)),
    }
}

struct Asks<'a> {
    here: &'a Here,
    app: &'a str,
    seen: u64,
}

impl Asks<'_> {
    fn form(&self, out: &mut Page, what: &'static str, fields: impl FnOnce(&mut Page)) {
        put!(out; "<form class=\"ask\" method=\"post\" action=\"/ext/dashboard/" (self.app) "/ask\">\n\
            <input type=\"hidden\" name=\"token\" value=\"" (self.here.token()) "\"><input type=\"hidden\" name=\"seen\" value=\"" (self.seen) "\">\
            <input type=\"hidden\" name=\"what\" value=\"" (what) "\">\n");
        fields(out);
        out.html("\n</form>\n");
    }
}

fn share_field(out: &mut Page, value: &str) {
    put!(out; "<label>Percent of its phones, such as 10, 50 after 6h, 100 after 1d\
        <input name=\"share\" value=\"" (value) "\" autocomplete=\"off\" required></label>\n");
}

fn rule_field(out: &mut Page, value: &str) {
    put!(out; "<label>Only for phones that fit (empty for all), such as android 12.., language hi en\
        <input name=\"rule\" value=\"" (value) "\" autocomplete=\"off\" spellcheck=\"false\"></label>\n");
}

fn at_field(out: &mut Page) {
    out.html(
        "<label>Begin at (UTC, empty for now), such as 2026-12-28 09:00\
        <input name=\"at\" value=\"\" autocomplete=\"off\" spellcheck=\"false\"></label>\n",
    );
}

fn steps_field(out: &mut Page, value: &str) {
    put!(out; "<label>Step hours (empty for any; UTC unless offset given), such as mon-fri 9-17 +05:30\
        <input name=\"steps\" value=\"" (value) "\" autocomplete=\"off\" spellcheck=\"false\"></label>\n");
}

fn in_channel(out: &mut Page, name: &str) {
    put!(out; "<input type=\"hidden\" name=\"channel\" value=\"" (name) "\">");
}

fn bar(out: &mut Page, share: u8) {
    put!(out; "<svg class=\"bar\" viewBox=\"0 0 100 8\" preserveAspectRatio=\"none\" aria-hidden=\"true\">\
        <rect class=\"all\" width=\"100\" height=\"8\"/><rect class=\"part\" width=\"" (share) "\" height=\"8\"/></svg>\n");
}

fn whole_app(context: &Context<'_>, app: &str, action: drip_server_core::Action) -> bool {
    context.may(app, "*", action)
}

fn may_all(context: &Context<'_>, app: &str, action: drip_server_core::Action) -> bool {
    context.may(app, "*", action)
}

fn may_channel(
    context: &Context<'_>,
    app: &str,
    channel: &str,
    action: drip_server_core::Action,
) -> bool {
    context.may(app, channel, action)
}

pub(super) fn app(
    dash: &Dashboard,
    here: &Here,
    context: &Context<'_>,
    app: &str,
) -> Result<String, (u16, String)> {
    let (seen, now, state) = state_of(context, app)?;
    let cards = release_cards(context, &state, u64::MAX, FEW);
    let asks = Asks { here, app, seen };
    Ok(whole(app, Some(here), |out| {
        put!(out; "<h1>" (app) "</h1>\n");
        if dash.has_counts {
            put!(out; "<p><a href=\"/ext/dashboard/" (app) "/counts\">Counts and memory</a></p>\n");
        }
        if dash.has_switches {
            put!(out; "<p><a href=\"/ext/dashboard/" (app) "/switches\">Switches</a></p>\n");
        }
        let count = state.slips.len();
        let end = if count == 1 { "" } else { "s" };
        put!(out; "<p class=\"soft\">" (count) " release" (end) ", " (words::room(state.room)) " of modules</p>\n<h2>Channels</h2>\n");
        for (name, channel) in &state.channels {
            if preview_slug(name).is_none() {
                channel_card(out, &asks, dash, context, &state, name, channel, now);
            }
        }
        out.html("<section class=\"card\">\n<h3>New releases</h3>\n<p>");
        out.said(&words::new_ones(&state));
        out.html(". Going back always goes to all phones</p>\n");
        if whole_app(context, app, drip_server_core::Action::Defaults) {
            out.html("<details><summary>Let them go somewhere else</summary>\n");
            asks.form(out, "new", |out| {
                out.html("<label>Channel<select name=\"channel\">");
                for name in state
                    .channels
                    .keys()
                    .filter(|it| preview_slug(it).is_none())
                {
                    match *name == state.new_to {
                        true => out.html("<option selected>"),
                        false => out.html("<option>"),
                    }
                    put!(out; (name) "</option>");
                }
                out.html("</select></label>\n");
                share_field(out, &state.new_shares.to_string());
                rule_field(out, &state.new_rule.to_string());
                let hours = state.new_hours.map(|h| h.to_string()).unwrap_or_default();
                steps_field(out, &hours);
                out.html("<button>Change it</button>");
            });
            out.html("</details>\n");
        }
        if whole_app(context, app, drip_server_core::Action::Create) {
            out.html("<details><summary>Make a new channel</summary>\n");
            asks.form(out, "channel", |out| {
                out.html("<label>Its name, with a-z, 0-9 and -<input name=\"channel\" maxlength=\"30\" autocomplete=\"off\" autocapitalize=\"off\" \
                    spellcheck=\"false\" required></label>\n<button>Make it</button>");
            });
            out.html("</details>\n");
        }
        out.html("</section>\n");
        out.html("<h2>Previews</h2>\n");
        let previews: Vec<(&String, &str, &Channel)> = state
            .channels
            .iter()
            .filter_map(|(name, channel)| Some((name, preview_slug(name)?, channel)))
            .collect();
        if previews.is_empty() {
            out.html("<p class=\"soft\">None active. <code>drip preview app.drip AndroidManifest.xml &lt;name&gt;</code> starts one.</p>\n");
        } else {
            for (name, slug, channel) in previews {
                preview_card(out, &asks, context, app, &state, name, slug, channel, now);
            }
        }
        out.html("<h2>Releases</h2>\n");
        if state.slips.is_empty() {
            out.html("<p>None yet. This sends the first one:</p>\n<pre>drip release app.drip AndroidManifest.xml --send</pre>\n");
        }
        show_cards(out, &state, &cards, now);
        if count > FEW {
            put!(out; "<p><a href=\"/ext/dashboard/" (app) "/releases\">All " (count) " releases</a></p>\n");
        }
        if dash.has_changes() && may_all(context, app, drip_server_core::Action::Events) {
            out.html("<h2>Changes</h2>\n");
            changes_list(out, context, app, None, FEW, now, &state);
            if seen > FEW as u64 {
                put!(out; "<p><a href=\"/ext/dashboard/" (app) "/changes\">All " (seen) " changes</a></p>\n");
            }
        }
    }))
}

#[allow(clippy::too_many_arguments)]
fn channel_card(
    out: &mut Page,
    asks: &Asks,
    dash: &Dashboard,
    context: &Context<'_>,
    state: &State,
    name: &str,
    channel: &Channel,
    now: u64,
) {
    let action = drip_server_core::Action::Share;
    let can_share = may_channel(context, asks.app, name, action);
    let can_stop = may_channel(context, asks.app, name, drip_server_core::Action::Stop);
    let can_cancel = may_channel(context, asks.app, name, drip_server_core::Action::Cancel);
    let can_revert = whole_app(context, asks.app, drip_server_core::Action::Revert);
    let can_give = may_channel(context, asks.app, name, drip_server_core::Action::Give);
    put!(out; "<section class=\"card\" aria-label=\"" (name) "\">\n<h3>" (name) "</h3>\n<p class=\"lines\">");
    out.said(&format!("It {}", words::has(state, channel)));
    out.html("</p>\n");
    if let Some(going) = &channel.going {
        bar(out, going.share);
    }
    if let Some(due) = channel.due() {
        let due = if due <= now {
            "now".into()
        } else {
            words::ago(due, now)
        };
        put!(out; "<p class=\"soft\">The next step comes " (due) "</p>\n");
    }
    if let Some(waiting) = &channel.waiting {
        let starts = if waiting.at <= now {
            "now".into()
        } else {
            words::ago(waiting.at, now)
        };
        put!(out; "<p class=\"soft\">Release " (waiting.release) " begins " (starts) "</p>\n");
    }
    if let Some(warn) = words::behind_warning(state, name, channel, now) {
        out.html("<p class=\"bad lines\">");
        out.said(&warn);
        out.html("</p>\n");
    }
    let stopped = words::stopped(channel);
    if !stopped.is_empty() {
        let all: Vec<String> = stopped.iter().map(u64::to_string).collect();
        put!(out; "<p class=\"bad\">Stopped: release " (all.join(", ")) "</p>\n");
    }
    out.html("<div class=\"row\">\n");
    match &channel.going {
        Some(going) => {
            if can_share {
                if let Some(next) = going.then.first() {
                    asks.form(out, "next", |out| {
                        in_channel(out, name);
                        put!(out; "<button class=\"main\">Go on to " (next.share) "% now</button>");
                    });
                }
                if going.then.first().is_none_or(|it| it.share < 100) || !going.rule.is_empty() {
                    asks.form(out, "share", |out| {
                        in_channel(out, name);
                        out.html("<input type=\"hidden\" name=\"share\" value=\"100\"><input type=\"hidden\" name=\"rule\" value=\"\"><input type=\"hidden\" name=\"steps\" value=\"\"><button>Give it to all phones</button>");
                    });
                }
            }
        }
        None => {
            if can_give && let Some(last) = stopped.last() {
                asks.form(out, "give", |out| {
                    in_channel(out, name);
                    put!(out; "<input type=\"hidden\" name=\"release\" value=\"" (last) "\">");
                    share_field(out, "10");
                    rule_field(out, "");
                    at_field(out);
                    steps_field(out, "");
                    put!(out; "<button>Go on with release " (last) "</button>");
                });
            }
        }
    }
    if can_cancel && let Some(waiting) = &channel.waiting {
        asks.form(out, "cancel", |out| {
            in_channel(out, name);
            put!(out; "<button>Take back release " (waiting.release) "</button>");
        });
    }
    if can_stop && channel.newest() > 0 {
        asks.form(out, "stop", |out| {
            in_channel(out, name);
            put!(out; "<button class=\"stop\">Stop release " (channel.newest()) "</button>");
        });
    }
    let back = state.can_take_back(name);
    if can_revert && let Ok(release) = back {
        asks.form(out, "revert", |out| {
            in_channel(out, name);
            put!(out; "<input type=\"hidden\" name=\"release\" value=\"" (release) "\"><button class=\"stop\">Bring back phones on release " (release) "</button>");
        });
    }
    out.html("</div>\n");
    if let Err(why) = back
        && channel.top() > 0
    {
        out.html("<p class=\"soft small lines\">");
        out.said(&why);
        out.html("</p>\n");
    }
    if can_share && let Some(going) = &channel.going {
        out.html("<details><summary>Change the share, rule or hours</summary>\n");
        asks.form(out, "share", |out| {
            in_channel(out, name);
            let shares = Shares {
                now: going.share,
                then: going.then.clone(),
            };
            share_field(out, &shares.to_string());
            rule_field(out, &going.rule.to_string());
            at_field(out);
            let hours = going.hours.map(|h| h.to_string()).unwrap_or_default();
            steps_field(out, &hours);
            out.html("<button>Change it</button>");
        });
        out.html("</details>\n");
    }
    if dash.has_stop {
        channel_rule(out, asks, dash, context, name, now);
    }
    if can_give {
        let newer = state.slips.range(channel.at() + 1..).rev().take(MANY);
        let going = channel.going.as_ref().map(|it| it.release);
        let newer: Vec<u64> = newer
            .filter(|(number, (_, slip))| {
                slip.preview.is_none() && !state.taken_back.contains(number)
            })
            .map(|it| *it.0)
            .filter(|it| Some(*it) != going)
            .collect();
        if !newer.is_empty() {
            out.html("<details><summary>Give it another release</summary>\n");
            asks.form(out, "give", |out| {
                in_channel(out, name);
                out.html("<label>Release<select name=\"release\">");
                for it in newer {
                    put!(out; "<option value=\"" (it) "\">" (words::named(state, it)) "</option>");
                }
                out.html("</select></label>\n");
                share_field(
                    out,
                    if name == MAIN {
                        "10, 100 after 1d"
                    } else {
                        "100"
                    },
                );
                rule_field(out, "");
                at_field(out);
                steps_field(out, "");
                out.html("<button>Give it</button>");
            });
            out.html("</details>\n");
        }
    }
    out.html("</section>\n");
}

fn guard_words(guard: Option<crate::stop_bad::Guard>, name: &str, take_back: bool) -> String {
    match guard {
        None => format!("no release of `{name}` stops by itself"),
        Some(guard) => {
            let back = if take_back {
                ". Phones that have it go back by themselves"
            } else {
                ""
            };
            format!(
                "a release of `{name}` stops by itself {}{back}",
                guard.words()
            )
        }
    }
}

fn channel_rule(
    out: &mut Page,
    asks: &Asks,
    dash: &Dashboard,
    context: &Context<'_>,
    name: &str,
    now: u64,
) {
    match crate::stop_bad::rule_view(&dash.stop_own, asks.app, name) {
        Err(_) => {
            out.html("<details><summary>Stop a bad release by itself</summary>\n<p class=\"bad\">The stopping rule is damaged</p>\n</details>\n");
        }
        Ok(view) => {
            out.html("<details><summary>Stop a bad release by itself</summary>\n");
            out.html("<p class=\"soft small\">Now ");
            out.said(&guard_words(view.guard, name, view.take_back));
            out.html("</p>\n");
            if !view.who.is_empty() {
                out.html("<p class=\"soft small\">Last changed by <bdi>");
                out.text(&view.who);
                out.html("</bdi>, ");
                out.text(words::day(view.when, now));
                if !view.reason.is_empty() {
                    out.html(": ");
                    out.text(&view.reason);
                }
                out.html("</p>\n");
            }
            let can_stop = may_channel(context, asks.app, name, drip_server_core::Action::Stop);
            if can_stop {
                let can_revert =
                    may_channel(context, asks.app, name, drip_server_core::Action::Revert);
                asks.form(out, "rule", |out| {
                    in_channel(out, name);
                    put!(out; "<input type=\"hidden\" name=\"rule_seen\" value=\"" (view.seen) "\">");
                    let rule_value = view
                        .guard
                        .map(|guard| guard.to_string())
                        .unwrap_or_else(|| "off".into());
                    put!(out; "<label>When, such as 2% 2x from 200, or off<input name=\"rule\" value=\"" (&rule_value) "\" autocomplete=\"off\" spellcheck=\"false\" required></label>\n");
                    if can_revert {
                        out.html("<label>Also bring back phones that have it<select name=\"take_back\">");
                        for (value, text, on) in [
                            ("no", "Only stop it", !view.take_back),
                            ("yes", "Also bring back phones that have it", view.take_back),
                        ] {
                            match on {
                                true => put!(out; "<option value=\"" (value) "\" selected>" (text) "</option>"),
                                false => put!(out; "<option value=\"" (value) "\">" (text) "</option>"),
                            }
                        }
                        out.html("</select></label>\n");
                    } else {
                        out.html("<input type=\"hidden\" name=\"take_back\" value=\"no\">");
                    }
                    out.html("<label>Why (one short line)<input name=\"reason\" value=\"\" maxlength=\"200\" autocomplete=\"off\"></label>\n<button>Change it</button>");
                });
            }
            out.html("</details>\n");
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn preview_card(
    out: &mut Page,
    asks: &Asks,
    context: &Context<'_>,
    app: &str,
    state: &State,
    name: &str,
    slug: &str,
    channel: &Channel,
    now: u64,
) {
    let can_preview = may_channel(context, app, name, drip_server_core::Action::Preview);
    put!(out; "<section class=\"card\" aria-label=\"" (name) "\">\n<div class=\"top\"><h3>" (name) "</h3>\
        <a href=\"/ext/preview/" (app) "/" (slug) "\">Landing page</a></div>\n<p class=\"lines\">");
    out.said(&format!("It {}", words::has(state, channel)));
    out.html("</p>\n");
    if let Some(end) = channel.expires_at {
        if end <= now {
            put!(out; "<p class=\"soft\">Ended on " (when(end)) "</p>\n");
        } else {
            put!(out; "<p class=\"soft\">Ends " (words::ago(end, now)) ", on " (when(end)) "</p>\n");
        }
    }
    if can_preview {
        out.html("<div class=\"row\">\n");
        asks.form(out, "expire", |out| {
            in_channel(out, name);
            out.html("<button class=\"stop\">End now</button>");
        });
        out.html("</div>\n<details><summary>Give it more time</summary>\n");
        asks.form(out, "preview", |out| {
            in_channel(out, name);
            out.html("<label>Keep for (1h to 90d, such as 14d)<input name=\"ttl\" value=\"14d\" autocomplete=\"off\" spellcheck=\"false\" required></label>\n<button>Give it more time</button>");
        });
        out.html("</details>\n");
    }
    out.html("</section>\n");
}

type Card = (u64, Option<List>);

fn release_cards(context: &Context<'_>, state: &State, last: u64, most: usize) -> Vec<Card> {
    let some: Vec<(
        u64,
        &Slip,
        drip_engine::release::Name,
        drip_server_core::Part,
    )> = state
        .slips
        .range(..=last)
        .rev()
        .take(most)
        .filter_map(|(number, (_, slip))| {
            let listed = slip
                .lists
                .iter()
                .find(|it| matches!(it.went, Went::Air(_)))
                .or_else(|| slip.lists.first())?;
            let paper = match listed.went {
                Went::Air(signed) => signed,
                Went::Inside | Went::Past => listed.list,
            };
            Some((
                *number,
                slip,
                listed.list,
                drip_server_core::Part::Paper(paper),
            ))
        })
        .collect();
    let parts: Vec<_> = some.iter().map(|it| it.3).collect();
    let read = context
        .parts(&state.app, Batch::Read, &parts)
        .map(|items| {
            items
                .into_iter()
                .map(|it| match it {
                    Item::Bytes(bytes) => Some(bytes),
                    _ => None,
                })
                .collect::<Vec<_>>()
        })
        .unwrap_or_else(|_| vec![None; parts.len()]);
    some.into_iter()
        .zip(read)
        .map(|((number, slip, list_name, _), bytes)| {
            let list = bytes
                .and_then(|bytes: Vec<u8>| slip.list(list_name, |_| Ok(bytes.clone())).ok())
                .and_then(|bytes: Vec<u8>| List::decode(&bytes).ok());
            (number, list)
        })
        .collect()
}

pub(super) fn releases(
    dash: &Dashboard,
    here: &Here,
    context: &Context<'_>,
    app: &str,
    last: u64,
) -> Result<String, (u16, String)> {
    let (_, now, state) = state_of(context, app)?;
    let cards = release_cards(context, &state, last, MANY);
    let older = cards.last().and_then(|it| {
        state
            .slips
            .range(..it.0)
            .next_back()
            .map(|(number, _)| *number)
    });
    let _ = dash;
    Ok(whole(&format!("Releases of {app}"), Some(here), |out| {
        put!(out; "<h1>Releases of <a href=\"/ext/dashboard/" (app) "\">" (app) "</a></h1>\n");
        show_cards(out, &state, &cards, now);
        if let Some(number) = older {
            put!(out; "<p><a href=\"/ext/dashboard/" (app) "/releases/" (number) "\">Older ones</a></p>\n");
        }
    }))
}

pub(super) fn changes(
    dash: &Dashboard,
    here: &Here,
    context: &Context<'_>,
    app: &str,
    before: u64,
) -> Result<String, (u16, String)> {
    let _ = dash;
    let (_, now, state) = state_of(context, app)?;
    let page = if before == u64::MAX {
        context.changes(app, None, MANY).map_err(trouble_pair)?
    } else {
        context
            .changes(app, Some(before), MANY)
            .map_err(trouble_pair)?
    };
    Ok(whole(&format!("Changes of {app}"), Some(here), |out| {
        put!(out; "<h1>Changes of <a href=\"/ext/dashboard/" (app) "\">" (app) "</a></h1>\n");
        out.html("<ul class=\"changes\">\n");
        for change in &page.items {
            out.html("<li><bdi>");
            out.text(&change.by);
            out.html("</bdi> ");
            out.said(&change_text(change, &state));
            if !change.reason.is_empty() {
                out.html(" <span class=\"soft small\">\u{2014} ");
                out.text(&change.reason);
                out.html("</span>");
            }
            put!(out; "<br><span class=\"soft small\">" (words::day(change.at, now)) "</span></li>\n");
        }
        out.html("</ul>\n");
        if let Some(next) = page.next {
            put!(out; "<p><a href=\"/ext/dashboard/" (app) "/changes/" (next) "\">Older ones</a></p>\n");
        }
    }))
}

fn changes_list(
    out: &mut Page,
    context: &Context<'_>,
    app: &str,
    before: Option<u64>,
    most: usize,
    now: u64,
    state: &State,
) {
    let page = context.changes(app, before, most).ok();
    out.html("<ul class=\"changes\">\n");
    for change in page.into_iter().flat_map(|page| page.items) {
        out.html("<li><bdi>");
        out.text(&change.by);
        out.html("</bdi> ");
        out.said(&change_text(&change, state));
        if !change.reason.is_empty() {
            out.html(" <span class=\"soft small\">\u{2014} ");
            out.text(&change.reason);
            out.html("</span>");
        }
        put!(out; "<br><span class=\"soft small\">" (words::day(change.at, now)) "</span></li>\n");
    }
    out.html("</ul>\n");
}

fn change_text(change: &ChangeEntry, state: &State) -> String {
    let channel = change.channel.as_deref().unwrap_or("");
    let release = change.release.unwrap_or(0);
    match change.kind {
        ChangeKind::Added => "added the app".into(),
        ChangeKind::Released => {
            let extra = match state.slips.get(&release).map(|it| &it.1) {
                Some(slip) => match (&slip.back_to, &slip.preview, slip.refresh_of) {
                    (Some(BackTo::Release(to)), _, _) => format!(", back to release {to}"),
                    (Some(BackTo::App), _, _) => ", back to the app".into(),
                    (_, Some(slug), _) => format!(", for preview `preview/{slug}`"),
                    (_, _, Some(of)) => format!(", refresh of release {of}"),
                    (None, None, None) => String::new(),
                },
                None => String::new(),
            };
            format!("made {}{extra}", words::named(state, release))
        }
        ChangeKind::Created => format!("made the channel `{channel}`"),
        ChangeKind::Gave => format!("gave {} to `{channel}`", words::named(state, release)),
        ChangeKind::Shared => format!(
            "let {} go to more of `{channel}`",
            words::named(state, release)
        ),
        ChangeKind::Defaults => format!("let new releases go to `{channel}`"),
        ChangeKind::Stopped => format!("stopped {} in `{channel}`", words::named(state, release)),
        ChangeKind::Reverted => format!(
            "took back {} in `{channel}`, so phones that have it go back",
            words::named(state, release)
        ),
        ChangeKind::Cancelled => {
            format!("took back {} in `{channel}`", words::named(state, release))
        }
        ChangeKind::Began => format!("began {} in `{channel}`", words::named(state, release)),
        ChangeKind::Stepped => format!(
            "let {} go to more of `{channel}`",
            words::named(state, release)
        ),
        ChangeKind::Previewed => format!("changed preview `{channel}`"),
        ChangeKind::Expired => format!("ended preview `{channel}`"),
        ChangeKind::Forgot => format!("let the way back from preview `{channel}` go"),
    }
}

pub(super) fn counts(
    dash: &Dashboard,
    here: &Here,
    context: &Context<'_>,
    app: &str,
) -> Result<String, (u16, String)> {
    let Some(counts) = &dash.counts else {
        return Err((404, "There is nothing here".into()));
    };
    if !context.may_app(app, drip_server_core::Action::State) {
        return Err((403, "Permission denied".into()));
    }
    match context.state(Query::App(app)) {
        Ok(View::App { .. }) => {}
        Ok(_) => {}
        Err(Trouble::Denied) => {}
        Err(why) => return Err(trouble_pair(why)),
    }
    let now = dash.core.now();
    let report = counts
        .report(app, now, crate::counts::oldest(now))
        .map_err(|why| trouble_pair(io_trouble(why)))?;
    let (mut rows, phones) =
        report.view(|channel| context.may(app, channel, drip_server_core::Action::State));
    rows.sort_by(|a, b| {
        (b.day.as_str(), b.release, b.channel.as_str()).cmp(&(
            a.day.as_str(),
            a.release,
            a.channel.as_str(),
        ))
    });
    Ok(whole(&format!("Counts for {app}"), Some(here), |out| {
        put!(out; "<h1>Counts for <a href=\"/ext/dashboard/" (app) "\">" (app) "</a></h1>\n");
        if !report.damaged.is_empty() {
            put!(out; "<p class=\"bad\"><strong>Days with a damaged file are left out: ");
            for (at, day) in report.damaged.iter().enumerate() {
                if at > 0 {
                    out.html(", ");
                }
                out.text(day);
            }
            out.html(".</strong></p>\n");
        }
        if rows.is_empty() {
            out.html("<p>No counts yet.</p>\n");
        } else {
            out.html("<h2>Releases</h2><div class=\"counts card\"><table><caption>Newest first, by channel</caption>\
                <thead><tr><th scope=\"col\">Day</th><th scope=\"col\">Release</th><th scope=\"col\">Channel</th><th scope=\"col\">Phones</th><th scope=\"col\">Starts and outcomes</th><th scope=\"col\">Memory</th></tr></thead><tbody>");
            for row in &rows {
                out.html("<tr><th scope=\"row\">");
                out.text(&row.day);
                out.html("</th><td>");
                out.text(row.release);
                out.html("</td><td><code>");
                out.text(&row.channel);
                out.html("</code></td><td>");
                if row.phones_estimated {
                    out.html("about ");
                }
                out.text(row.phones);
                out.html(" phones</td><td>");
                out.text(format!(
                    "{} starts, {} bad, {} with bugs, {} crashes, {} late crashes, {} cut, {} undone",
                    row.starts, row.bad_starts, row.bug_starts, row.crashes, row.late_crashes,
                    row.cut, row.undone
                ));
                out.html("<br><small>Id sources \u{2014} ");
                out.text(format!(
                    "{} keystore, {} random, {} own",
                    row.id_sources[0], row.id_sources[1], row.id_sources[2]
                ));
                out.html("</small></td><td>");
                out.text(format!(
                    "{} of {} starts over the warning, {} stopped, {} lowered",
                    row.memory_warnings, row.starts, row.memory_stops, row.memory_lowered
                ));
                out.html("<br><small>Peak bands (MB) under 32 / 64 / 96 / 128 / higher \u{2014} ");
                out.text(format!(
                    "{} / {} / {} / {} / {}",
                    row.memory_peaks[0],
                    row.memory_peaks[1],
                    row.memory_peaks[2],
                    row.memory_peaks[3],
                    row.memory_peaks[4]
                ));
                out.html("</small></td></tr>");
                if !row.bugs.is_empty() {
                    out.html("<tr><td colspan=\"6\"><details><summary>Bug places in release ");
                    out.text(row.release);
                    out.html("</summary>");
                    for (place, count) in &row.bugs {
                        out.html("<p>");
                        out.text(count);
                        out.html(" starts</p><pre>drip bug app.lines \"");
                        out.text(place);
                        out.html("\"</pre>");
                    }
                    out.html("</details></td></tr>");
                }
            }
            out.html("</tbody></table></div>");
            if !phones.is_empty() {
                out.html("<h2>Reporting phones by day</h2><section class=\"counts card\"><p>Reporting phones per release each UTC day, oldest first. A phone that updates during a day counts in both releases for that day.</p>");
                let peak = phones.iter().map(|it| it.phones).max().unwrap_or(1).max(1);
                let width = phones.len().max(1) * 10;
                put!(out; "<svg class=\"bars\" aria-hidden=\"true\" viewBox=\"0 0 " (width) " 100\" preserveAspectRatio=\"none\">");
                for (at, row) in phones.iter().enumerate() {
                    let height = 100.0 * row.phones as f64 / peak as f64;
                    put!(out; "<rect x=\"" (at*10+1) "\" y=\"" (100.0-height) "\" width=\"8\" height=\"" (height) "\"/>");
                }
                out.html("</svg><table><caption>Reported UTC days, newest first</caption><thead><tr><th scope=\"col\">Day</th><th scope=\"col\">Release</th><th scope=\"col\">Phones</th></tr></thead><tbody>");
                for row in phones.iter().rev() {
                    out.html("<tr><th scope=\"row\">");
                    out.text(&row.day);
                    out.html("</th><td>");
                    out.text(row.release);
                    out.html("</td><td>");
                    if row.phones_estimated {
                        out.html("about ");
                    }
                    out.text(row.phones);
                    out.html("</td></tr>");
                }
                out.html("</tbody></table></section>");
            }
        }
        out.html("<p class=\"soft\">These are reporting phones, not people. Some send no id. Ids can change, and larger counts are estimates (typical error 1.6%). Messages may arrive late, be lost, repeated or forged. A cut is an early exit of unknown cause. A memory stop ends an event. Bands cover sampled VM heap during startup, not total phone memory. Only the most frequent bug places fit.</p>\n");
    }))
}

pub(super) fn switches(
    dash: &Dashboard,
    here: &Here,
    context: &Context<'_>,
    app: &str,
    skip: usize,
) -> Result<String, (u16, String)> {
    let (seen, _now, _state) = state_of(context, app)?;
    let declarations = crate::switches::declarations(&dash.core, app).map_err(problem_pair)?;
    let log = crate::switches::values(&dash.switch_own, app).map_err(|why| (500, why))?;
    let (switch_seen, switches) = crate::switches::read(&log).map_err(problem_pair)?;
    let names = crate::switches::names(&declarations, &switches);
    if skip > names.len() {
        return Err((404, "There is nothing here".into()));
    }
    let asks = Asks { here, app, seen };
    let can_change = whole_app(context, app, drip_server_core::Action::Share);
    Ok(whole("Switches", Some(here), |out| {
        put!(out; "<p><a href=\"/ext/dashboard/" (app) "\">" (app) "</a></p><h1>Switches</h1>\n");
        if names.is_empty() {
            out.html("<p>No release declares a switch.</p>");
            return;
        }
        out.html("<p>All channels share these settings. Anyone can read the values. Outside the share or rule each release uses its own default.</p>\n");
        for name in names.iter().skip(skip).take(MANY) {
            switch_card(
                out,
                &asks,
                &declarations,
                &switches,
                name,
                switch_seen,
                can_change,
            );
        }
        if skip > 0 {
            put!(out; "<a href=\"/ext/dashboard/" (app) "/switches/" (skip.saturating_sub(MANY)) "\">Previous switches</a> ");
        }
        if names.len() - skip > MANY {
            put!(out; "<a href=\"/ext/dashboard/" (app) "/switches/" (skip + MANY) "\">More switches</a>");
        }
    }))
}

fn switch_hidden(out: &mut Page, name: &str, switch_seen: u64) {
    put!(out; "<input type=\"hidden\" name=\"switch\" value=\"" (name) "\"><input type=\"hidden\" name=\"switch_seen\" value=\"" (switch_seen) "\">");
}

fn switch_value_field(out: &mut Page, default: &Constant, value: &Constant) {
    out.html("<label>Value");
    let choices: Vec<&str> = match default {
        Constant::Bool(_) => vec!["on", "off"],
        Constant::Choice { cases, .. } => cases.iter().map(String::as_str).collect(),
        _ => vec![],
    };
    match value {
        Constant::Text(s) => {
            out.html("<textarea name=\"value\" rows=\"2\" maxlength=\"1024\">\n");
            out.text(s);
            out.html("</textarea>");
        }
        Constant::Int(_) | Constant::Num(_) => {
            put!(out; "<input name=\"value\" value=\"" (crate::switches::shown(value)) "\" required>");
        }
        _ => {
            out.html("<select name=\"value\">");
            let selected = crate::switches::shown(value);
            for case in choices {
                if selected.trim_start_matches('.') == case {
                    put!(out; "<option selected>" (case) "</option>");
                } else {
                    put!(out; "<option>" (case) "</option>");
                }
            }
            out.html("</select>");
        }
    }
    out.html("</label>\n");
}

fn switch_card(
    out: &mut Page,
    asks: &Asks,
    declarations: &crate::switches::Declarations,
    switches: &crate::switches::Switches,
    name: &str,
    switch_seen: u64,
    can_change: bool,
) {
    let live = switches
        .values
        .get(name)
        .and_then(|setting| setting.live.as_ref());
    let status = crate::switches::status(switches, declarations, name);
    let details = crate::switches::details(declarations, name);
    out.html("<div class=\"card\"><h2>");
    out.text(name);
    out.html("</h2><p>");
    out.text(&status);
    out.html("</p>\n");
    if let Some(value) = live {
        bar(out, value.plan.shares.now);
    }
    out.html("<p class=\"lines soft\">");
    out.text(&details);
    out.html("</p>\n");
    match declarations.latest(name) {
        Err(_) if live.is_some() => {
            out.html("<p class=\"bad\">You can still clear the old value.</p>")
        }
        Err(_) => {}
        Ok(export) => {
            let current = live.filter(|value| crate::switches::fits(&export.value, &value.value));
            if can_change {
                asks.form(out, "switch-set", |out| {
                    switch_hidden(out, name, switch_seen);
                    switch_value_field(
                        out,
                        &export.value,
                        current.map_or(&export.value, |value| &value.value),
                    );
                    let shares =
                        current.map_or_else(Shares::all, |value| value.plan.shares.clone());
                    share_field(out, &shares.to_string());
                    rule_field(
                        out,
                        &current
                            .map(|value| value.plan.rule.to_string())
                            .unwrap_or_default(),
                    );
                    at_field(out);
                    steps_field(
                        out,
                        &current
                            .and_then(|value| value.plan.hours)
                            .map(|hours| hours.to_string())
                            .unwrap_or_default(),
                    );
                    out.html("<button class=\"main\">Review change</button>");
                });
                if let Some(value) = current {
                    if let Some(step) = value.plan.shares.then.first() {
                        asks.form(out, "switch-next", |out| {
                            switch_hidden(out, name, switch_seen);
                            put!(out; "<button>Go on to " (step.share) "% now</button>");
                        });
                    }
                    if value.plan.shares.now < 100 || !value.plan.rule.is_empty() {
                        asks.form(out, "switch-all", |out| {
                            switch_hidden(out, name, switch_seen);
                            out.html("<button>Give it to all phones</button>");
                        });
                    }
                }
            }
        }
    }
    if let Some(setting) = switches.values.get(name)
        && can_change
    {
        out.html("<div class=\"row\">");
        if setting.waiting.is_some() {
            asks.form(out, "switch-cancel", |out| {
                switch_hidden(out, name, switch_seen);
                out.html("<button>Take back the waiting change</button>");
            });
        }
        asks.form(out, "switch-stop", |out| {
            switch_hidden(out, name, switch_seen);
            put!(out; "<button class=\"stop\">Stop " (name) "</button>");
        });
        out.html("</div>");
    }
    out.html("</div>\n");
}

fn show_cards(out: &mut Page, state: &State, cards: &[Card], now: u64) {
    let newest = state
        .slips
        .iter()
        .rev()
        .find(|(_, (_, slip))| slip.preview.is_none())
        .map(|(number, _)| number);
    out.html("<ul>\n");
    for (number, list) in cards {
        let (_, slip) = &state.slips[number];
        put!(out; "<li class=\"card\">\n<div class=\"top\"><h3>Release " (number) ", version <bdi>" (&slip.version) "</bdi></h3></div>\n");
        put!(out; "<p class=\"soft small\"><bdi>" (&slip.by) "</bdi> made it " (words::day(slip.at, now)) "</p>\n");
        match list {
            None => out.html("<p class=\"bad\">Its list is missing or damaged here. <code>drip sync</code> on a computer that has it brings it back</p>\n"),
            Some(list) => {
                if list.urgent_at == *number {
                    out.html("<p><strong>Urgent</strong></p>\n");
                } else if list.important_at == *number {
                    out.html("<p><strong>Important</strong></p>\n");
                }
                if !list.data.is_empty() {
                    put!(out; "<p><bdi>" (list.short_data()) "</bdi></p>\n");
                }
            }
        }
        if let Some(back) = slip.back_to {
            match back {
                BackTo::Release(to) => {
                    put!(out; "<p>It went back to the code of release " (to) "</p>\n");
                }
                BackTo::App => {
                    out.html(
                        "<p>It went back to the release inside each app, without a download</p>\n",
                    );
                }
            }
        }
        if let Some(slug) = &slip.preview {
            put!(out; "<p>Preview for <code>preview/" (slug) "</code></p>\n");
        }
        if let Some(of) = slip.refresh_of {
            put!(out; "<p>It refreshed release " (of) " with a new date</p>\n");
        }
        let places = words::places(state, *number);
        if !places.is_empty() {
            out.html("<p>");
            out.said(&places);
            out.html("</p>\n");
        }
        if newest != Some(number) && slip.preview.is_none() {
            back_to(out, state, slip);
        }
        out.html("</li>\n");
    }
    out.html("</ul>\n");
}

fn back_to(out: &mut Page, _state: &State, slip: &Slip) {
    if slip.back_to == Some(BackTo::App) {
        out.html("<details><summary>Go back to it</summary>\n<p>That makes a new release that runs what is inside each app, and needs the key of the app. \
            So it's done on the computer that has it:</p>\n<pre>drip rollback app.drip AndroidManifest.xml --to-app --send</pre></details>\n");
    } else if is_plain(&slip.version) {
        put!(out; "<details><summary>Go back to it</summary>\n<p>That makes a new release with this code, and needs the key of the app. \
            So it's done on the computer that has it:</p>\n<pre>drip rollback app.drip AndroidManifest.xml --to " (&slip.version) " --send</pre></details>\n");
    }
}

// --- The changes that buttons ask for ---------------------------------------

#[derive(Clone, Debug, PartialEq, Eq)]
enum Wanted {
    Create {
        channel: String,
    },
    Give {
        channel: String,
        release: u64,
        rollout: Rollout,
    },
    Share {
        channel: String,
        rollout: Rollout,
    },
    Defaults {
        channel: String,
        rollout: Rollout,
    },
    Stop {
        channel: String,
    },
    Revert {
        channel: String,
        release: u64,
    },
    Cancel {
        channel: String,
    },
    Preview {
        channel: String,
        ttl: u64,
    },
    Expire {
        channel: String,
    },
    Rule {
        channel: String,
        guard: Option<crate::stop_bad::Guard>,
        take_back: bool,
        rule_seen: u64,
        reason: String,
    },
    SwitchSet {
        name: String,
        switch_seen: u64,
        value: Constant,
        rollout: Rollout,
    },
    SwitchStop {
        name: String,
        switch_seen: u64,
    },
    SwitchCancel {
        name: String,
        switch_seen: u64,
    },
}

fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        let _ = write!(out, "{byte:02x}");
    }
    out
}

fn unhex(text: &str) -> Option<Vec<u8>> {
    if !text.len().is_multiple_of(2) {
        return None;
    }
    let digit = |it: u8| char::from(it).to_digit(16);
    text.as_bytes()
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| Some((digit(pair[0])? * 16 + digit(pair[1])?) as u8))
        .collect()
}

fn escape_value(text: &str) -> String {
    let mut out = String::new();
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.') {
            out.push(char::from(byte));
        } else {
            use std::fmt::Write;
            let _ = write!(out, "%{byte:02X}");
        }
    }
    out
}

fn unescape_value(text: &str) -> Option<String> {
    let mut bytes = vec![];
    let mut rest = text.bytes();
    while let Some(byte) = rest.next() {
        if byte == b'%' {
            let high = char::from(rest.next()?).to_digit(16)?;
            let low = char::from(rest.next()?).to_digit(16)?;
            bytes.push((high * 16 + low) as u8);
        } else {
            bytes.push(byte);
        }
    }
    String::from_utf8(bytes).ok()
}

impl Wanted {
    fn encode(&self) -> String {
        match self {
            Wanted::Create { channel } => format!("channel {channel}"),
            Wanted::Give {
                channel,
                release,
                rollout,
            } => format!("give {channel} {release} {}", rollout.encode()),
            Wanted::Share { channel, rollout } => format!("share {channel} {}", rollout.encode()),
            Wanted::Defaults { channel, rollout } => {
                format!("new {channel} {}", rollout.encode())
            }
            Wanted::Stop { channel } => format!("stop {channel}"),
            Wanted::Revert { channel, release } => format!("revert {channel} {release}"),
            Wanted::Cancel { channel } => format!("cancel {channel}"),
            Wanted::Preview { channel, ttl } => format!("preview {channel} {}", shown_span(*ttl)),
            Wanted::Expire { channel } => format!("expire {channel}"),
            Wanted::Rule {
                channel,
                guard,
                take_back,
                rule_seen,
                reason,
            } => format!(
                "rule {channel} {} {rule_seen} {} {} {} {}",
                if *take_back { "yes" } else { "no" },
                guard.map_or(0, |guard| guard.percent),
                guard.map_or(0, |guard| guard.times),
                guard.map_or(0, |guard| guard.from),
                escape_value(reason)
            ),
            Wanted::SwitchSet {
                name,
                switch_seen,
                value,
                rollout,
            } => format!(
                "switch-set {name} {switch_seen} {} {}",
                hex(&crate::switches::wire(value)),
                hex(rollout.encode().as_bytes())
            ),
            Wanted::SwitchStop { name, switch_seen } => {
                format!("switch-stop {name} {switch_seen}")
            }
            Wanted::SwitchCancel { name, switch_seen } => {
                format!("switch-cancel {name} {switch_seen}")
            }
        }
    }

    fn decode(text: &str) -> Option<Self> {
        if text.is_empty() || text.contains(['\n', '\r']) || text.trim() != text {
            return None;
        }
        let (word, rest) = text.split_once(' ')?;
        let parse_release = |text: &str| text.parse::<u64>().ok();
        match word {
            "channel" => Some(Wanted::Create {
                channel: rest.to_string(),
            }),
            "give" => {
                let (channel, rest) = rest.split_once(' ')?;
                let (release, rollout) = rest.split_once(' ')?;
                Some(Wanted::Give {
                    channel: channel.into(),
                    release: parse_release(release)?,
                    rollout: Rollout::decode(rollout)?,
                })
            }
            "share" => {
                let (channel, rollout) = rest.split_once(' ')?;
                Some(Wanted::Share {
                    channel: channel.into(),
                    rollout: Rollout::decode(rollout)?,
                })
            }
            "new" => {
                let (channel, rollout) = rest.split_once(' ')?;
                let rollout = Rollout::decode(rollout)?;
                if rollout.at.is_some() {
                    return None;
                }
                Some(Wanted::Defaults {
                    channel: channel.into(),
                    rollout,
                })
            }
            "stop" => Some(Wanted::Stop {
                channel: rest.into(),
            }),
            "revert" => {
                let (channel, release) = rest.split_once(' ')?;
                Some(Wanted::Revert {
                    channel: channel.into(),
                    release: parse_release(release)?,
                })
            }
            "cancel" => Some(Wanted::Cancel {
                channel: rest.into(),
            }),
            "preview" => {
                let (channel, ttl_text) = rest.split_once(' ')?;
                let ttl = span(ttl_text).filter(|it| (3_600..=90 * 86_400).contains(it))?;
                (shown_span(ttl) == ttl_text).then_some(Wanted::Preview {
                    channel: channel.into(),
                    ttl,
                })
            }
            "expire" => Some(Wanted::Expire {
                channel: rest.into(),
            }),
            "rule" => {
                let mut parts = rest.split(' ');
                let channel = parts.next()?;
                let take_back = match parts.next()? {
                    "yes" => true,
                    "no" => false,
                    _ => return None,
                };
                let rule_seen = parts.next()?.parse().ok()?;
                let percent: u64 = parts.next()?.parse().ok()?;
                let times: u64 = parts.next()?.parse().ok()?;
                let from: u64 = parts.next()?.parse().ok()?;
                let reason = unescape_value(parts.next()?)?;
                if parts.next().is_some() {
                    return None;
                }
                let guard = if percent == 0 && times == 0 && from == 0 {
                    None
                } else {
                    crate::stop_bad::read_guard(&format!("{percent}% {times}x from {from}")).ok()?
                };
                Some(Wanted::Rule {
                    channel: channel.into(),
                    guard,
                    take_back,
                    rule_seen,
                    reason,
                })
            }
            "switch-set" => {
                let mut parts = rest.split(' ');
                let name = parts.next()?;
                let switch_seen = parts.next()?.parse().ok()?;
                let value_bytes = unhex(parts.next()?)?;
                let mut rest_bytes = value_bytes.as_slice();
                let value = crate::switches::read_value(&mut rest_bytes)?;
                if !rest_bytes.is_empty() {
                    return None;
                }
                let plan_bytes = unhex(parts.next()?)?;
                let plan = String::from_utf8(plan_bytes).ok()?;
                let rollout = Rollout::decode(&plan)?;
                if parts.next().is_some() {
                    return None;
                }
                Some(Wanted::SwitchSet {
                    name: name.into(),
                    switch_seen,
                    value,
                    rollout,
                })
            }
            "switch-stop" => {
                let (name, switch_seen) = rest.split_once(' ')?;
                if switch_seen.contains(' ') {
                    return None;
                }
                Some(Wanted::SwitchStop {
                    name: name.into(),
                    switch_seen: switch_seen.parse().ok()?,
                })
            }
            "switch-cancel" => {
                let (name, switch_seen) = rest.split_once(' ')?;
                if switch_seen.contains(' ') {
                    return None;
                }
                Some(Wanted::SwitchCancel {
                    name: name.into(),
                    switch_seen: switch_seen.parse().ok()?,
                })
            }
            _ => None,
        }
    }

    fn channel(&self) -> &str {
        match self {
            Wanted::Create { channel }
            | Wanted::Give { channel, .. }
            | Wanted::Share { channel, .. }
            | Wanted::Defaults { channel, .. }
            | Wanted::Stop { channel }
            | Wanted::Revert { channel, .. }
            | Wanted::Cancel { channel }
            | Wanted::Preview { channel, .. }
            | Wanted::Expire { channel }
            | Wanted::Rule { channel, .. } => channel,
            Wanted::SwitchSet { name, .. }
            | Wanted::SwitchStop { name, .. }
            | Wanted::SwitchCancel { name, .. } => name,
        }
    }
}

fn parse_at(text: &str) -> Result<u64, String> {
    let trimmed = text.trim();
    let some = trimmed.strip_suffix(" UTC").unwrap_or(trimmed);
    let mut words = some.split_whitespace();
    let date = words.next().ok_or_else(|| bad_at(text))?;
    let time = words.next().ok_or_else(|| bad_at(text))?;
    if words.next().is_some() {
        return Err(bad_at(text));
    }
    let mut date_parts = date.split('-');
    let (y, m, d) = (
        date_parts.next().ok_or_else(|| bad_at(text))?,
        date_parts.next().ok_or_else(|| bad_at(text))?,
        date_parts.next().ok_or_else(|| bad_at(text))?,
    );
    if date_parts.next().is_some() || y.len() != 4 || m.len() != 2 || d.len() != 2 {
        return Err(bad_at(text));
    }
    let mut time_parts = time.split(':');
    let (hh, mm) = (
        time_parts.next().ok_or_else(|| bad_at(text))?,
        time_parts.next().ok_or_else(|| bad_at(text))?,
    );
    if time_parts.next().is_some() || hh.len() != 2 || mm.len() != 2 {
        return Err(bad_at(text));
    }
    let year: i32 = y.parse().map_err(|_| bad_at(text))?;
    let month: u8 = m.parse().map_err(|_| bad_at(text))?;
    let day: u8 = d.parse().map_err(|_| bad_at(text))?;
    let hour: u8 = hh.parse().map_err(|_| bad_at(text))?;
    let minute: u8 = mm.parse().map_err(|_| bad_at(text))?;
    crate::time::civil_to_unix(year, month, day, hour, minute).ok_or_else(|| bad_at(text))
}

fn bad_at(text: &str) -> String {
    format!(
        "`{text}` isn't a date and time. Write it as `2026-12-28 09:00` or `2026-12-28 09:00 UTC`"
    )
}

fn opt_rule(form: &Form, default: Rule) -> Result<Rule, (u16, String)> {
    match form.get("rule").map(|it| it.trim()) {
        None => Ok(default),
        Some("") | Some("all") => Ok(Rule::all()),
        Some(raw) => Rule::read(raw).map_err(|why| (422, why)),
    }
}

fn opt_steps(form: &Form, default: Option<Hours>) -> Result<Option<Hours>, (u16, String)> {
    match form.get("steps").map(|it| it.trim()) {
        None => Ok(default),
        Some("") => Ok(None),
        Some(raw) => Hours::read(raw, 0).map_err(|why| (422, why)),
    }
}

fn opt_at(form: &Form) -> Result<Option<u64>, (u16, String)> {
    match form.get("at").map(|it| it.trim()) {
        None | Some("") => Ok(None),
        Some(raw) => parse_at(raw).map(Some).map_err(|why| (422, why)),
    }
}

fn field<'a>(form: &'a Form, name: &str) -> Result<&'a str, (u16, String)> {
    form.get(name)
        .map(|it| it.trim())
        .ok_or_else(|| (400, "This isn't a request that this server reads".into()))
}

fn wanted(
    dash: &Dashboard,
    context: &Context<'_>,
    app: &str,
    state: &State,
    now: u64,
    form: &Form,
) -> Result<Wanted, (u16, String)> {
    let what = field(form, "what")?;
    if what.starts_with("switch-") {
        return wanted_switch(dash, context, app, what, form);
    }
    if what == "rule" {
        let channel = field(form, "channel")?.to_string();
        if !state.channels.contains_key(&channel) {
            return Err((422, format!("There is no channel `{channel}`")));
        }
        let guard = crate::stop_bad::read_guard(field(form, "rule")?).map_err(|why| (422, why))?;
        let take_back = match form.get("take_back").map(String::as_str) {
            None => false,
            Some("yes") | Some("on") | Some("true") => true,
            Some("no") | Some("off") | Some("false") => false,
            _ => return Err((400, "Expected yes or no for take_back".into())),
        };
        let rule_seen: u64 = form
            .get("rule_seen")
            .and_then(|it| it.parse().ok())
            .unwrap_or(0);
        let reason = form
            .get("reason")
            .map(|it| it.trim())
            .filter(|it| !it.is_empty())
            .unwrap_or("changed from the dashboard")
            .to_string();
        if reason.len() > 200 || reason.chars().any(char::is_control) {
            return Err((422, "The reason must be one plain line".into()));
        }
        if !context.may(app, &channel, drip_server_core::Action::Stop) {
            return Err((403, "Permission denied".into()));
        }
        if take_back && !context.may(app, &channel, drip_server_core::Action::Revert) {
            return Err((403, "Permission denied".into()));
        }
        return Ok(Wanted::Rule {
            channel,
            guard,
            take_back,
            rule_seen,
            reason,
        });
    }
    let channel = field(form, "channel")?.to_string();
    let check_channel = || -> Result<&Channel, (u16, String)> {
        state
            .channels
            .get(&channel)
            .ok_or_else(|| (422, format!("There is no channel `{channel}`")))
    };
    let shares = || -> Result<Shares, (u16, String)> {
        Shares::read(field(form, "share")?).map_err(|why| (422, why))
    };
    let item = match what {
        "channel" => {
            if channel == "preview" {
                return Err((
                    422,
                    "The name `preview` is reserved for preview channels".into(),
                ));
            }
            if !is_slug(&channel) {
                return Err((
                    422,
                    format!(
                        "`{channel}` can't be a channel. A name has 1 to 30 of a-z, 0-9 and `-`"
                    ),
                ));
            }
            if state.channels.contains_key(&channel) {
                return Err((422, format!("There is a channel `{channel}` already")));
            }
            if !whole_app(
                context,
                state.app.as_str(),
                drip_server_core::Action::Create,
            ) {
                return Err((403, "Permission denied".into()));
            }
            Wanted::Create { channel }
        }
        "new" => {
            check_channel()?;
            if preview_slug(&channel).is_some() {
                return Err((
                    422,
                    "New releases can't go to a preview channel by default".into(),
                ));
            }
            let rollout = Rollout {
                shares: shares()?,
                rule: opt_rule(form, state.new_rule.clone())?,
                hours: opt_steps(form, state.new_hours)?,
                at: None,
            };
            if !whole_app(
                context,
                state.app.as_str(),
                drip_server_core::Action::Defaults,
            ) {
                return Err((403, "Permission denied".into()));
            }
            Wanted::Defaults { channel, rollout }
        }
        "next" => {
            let there = check_channel()?;
            let Some(going) = &there.going else {
                return Err((422, format!("`{channel}` has no plan")));
            };
            let Some((next, then)) = going.then.split_first() else {
                return Err((422, format!("`{channel}` has no plan")));
            };
            if !may_channel(
                context,
                state.app.as_str(),
                &channel,
                drip_server_core::Action::Share,
            ) {
                return Err((403, "Permission denied".into()));
            }
            Wanted::Share {
                channel,
                rollout: Rollout {
                    shares: Shares {
                        now: next.share,
                        then: then.to_vec(),
                    },
                    rule: going.rule.clone(),
                    hours: going.hours,
                    at: None,
                },
            }
        }
        "share" => {
            let there = check_channel()?;
            let Some(going) = &there.going else {
                return Err((
                    422,
                    format!(
                        "`{channel}` has release {} for all phones already, so there is nothing to share out",
                        there.at()
                    ),
                ));
            };
            let rollout = Rollout {
                shares: shares()?,
                rule: opt_rule(form, going.rule.clone())?,
                hours: opt_steps(form, going.hours)?,
                at: opt_at(form)?,
            };
            if !may_channel(
                context,
                state.app.as_str(),
                &channel,
                drip_server_core::Action::Share,
            ) {
                return Err((403, "Permission denied".into()));
            }
            Wanted::Share { channel, rollout }
        }
        "give" => {
            let there = check_channel()?;
            let release: u64 = field(form, "release")?
                .parse()
                .map_err(|_| (400, "This isn't a request that this server reads".into()))?;
            let Some((_, slip)) = state.slips.get(&release) else {
                return Err((422, format!("There is no release {release} here")));
            };
            if release <= there.at() {
                return Err((
                    422,
                    format!(
                        "`{channel}` has release {}, and they take no older one\n  Fix: `drip rollback .. --send` makes a new release with the old code",
                        there.at()
                    ),
                ));
            }
            if state.taken_back.contains(&release) {
                return Err((422, format!("Release {release} was taken back")));
            }
            if let Some(slug) = &slip.preview {
                if preview_slug(&channel) != Some(slug.as_str()) {
                    return Err((
                        422,
                        format!(
                            "Release {release} is a preview for `preview/{slug}` and can't go to `{channel}`"
                        ),
                    ));
                }
            } else if preview_slug(&channel).is_some() {
                return Err((
                    422,
                    format!(
                        "Release {release} isn't a preview for `{channel}` and can't go into a preview channel"
                    ),
                ));
            }
            let rollout = Rollout {
                shares: shares()?,
                rule: opt_rule(form, Rule::all())?,
                hours: opt_steps(form, None)?,
                at: opt_at(form)?,
            };
            if rollout.at.is_some_and(|at| at <= now) {
                return Err((
                    422,
                    "That time has passed already. Leave out `--at` to begin now".into(),
                ));
            }
            if rollout.at.is_some_and(|at| at > now + 90 * 86_400) {
                return Err((422, "`--at` can be at most 90 days ahead".into()));
            }
            if !may_channel(
                context,
                state.app.as_str(),
                &channel,
                drip_server_core::Action::Give,
            ) {
                return Err((403, "Permission denied".into()));
            }
            Wanted::Give {
                channel,
                release,
                rollout,
            }
        }
        "stop" => {
            check_channel()?;
            let there = check_channel()?;
            if there.going.is_none()
                && let Some(waiting) = &there.waiting
            {
                if there.at() > 0 {
                    return Err((
                        422,
                        format!(
                            "Release {} is waiting to begin on {} and hasn't gone to any phone yet.\n  Fix: first take it back (`--cancel`), and if you want to stop release {} too, run `--stop` after that",
                            waiting.release,
                            when(waiting.at),
                            there.at()
                        ),
                    ));
                }
                return Err((
                    422,
                    format!(
                        "Release {} is waiting to begin on {} and hasn't gone to any phone yet. Use `--cancel` to take it back",
                        waiting.release,
                        when(waiting.at)
                    ),
                ));
            }
            if there.going.is_none() && there.had.is_empty() {
                return Err((422, format!("`{channel}` has no release to stop")));
            }
            if !may_channel(
                context,
                state.app.as_str(),
                &channel,
                drip_server_core::Action::Stop,
            ) {
                return Err((403, "Permission denied".into()));
            }
            Wanted::Stop { channel }
        }
        "revert" => {
            let there = check_channel()?;
            let release: u64 = field(form, "release")?
                .parse()
                .map_err(|_| (400, "This isn't a request that this server reads".into()))?;
            let back = state.can_take_back(&channel).map_err(|why| (422, why))?;
            if back != release {
                return Err((422, "Only the newest release can be taken back".into()));
            }
            if !whole_app(
                context,
                state.app.as_str(),
                drip_server_core::Action::Revert,
            ) {
                return Err((403, "Permission denied".into()));
            }
            let _ = there;
            Wanted::Revert { channel, release }
        }
        "cancel" => {
            let there = check_channel()?;
            if there.waiting.is_none() {
                return Err((
                    422,
                    format!("`{channel}` has no waiting release or plan to take back"),
                ));
            }
            if !may_channel(
                context,
                state.app.as_str(),
                &channel,
                drip_server_core::Action::Cancel,
            ) {
                return Err((403, "Permission denied".into()));
            }
            Wanted::Cancel { channel }
        }
        "preview" => {
            check_channel()?;
            if preview_slug(&channel).is_none() {
                return Err((
                    422,
                    format!(
                        "`{channel}` isn't a preview channel. Use `preview/<slug>` with 1 to 30 of a-z, 0-9 and `-`"
                    ),
                ));
            }
            let ttl_text = field(form, "ttl")?;
            let ttl = span(ttl_text)
                .filter(|it| (3_600..=90 * 86_400).contains(it))
                .ok_or_else(|| {
                    (
                        422,
                        format!(
                            "`{ttl_text}` isn't a preview lifetime. Write a time from `1h` to `90d`, such as `14d`"
                        ),
                    )
                })?;
            if !may_channel(
                context,
                state.app.as_str(),
                &channel,
                drip_server_core::Action::Preview,
            ) {
                return Err((403, "Permission denied".into()));
            }
            Wanted::Preview { channel, ttl }
        }
        "expire" => {
            check_channel()?;
            if preview_slug(&channel).is_none() {
                return Err((422, format!("`{channel}` isn't a preview channel")));
            }
            if !may_channel(
                context,
                state.app.as_str(),
                &channel,
                drip_server_core::Action::Preview,
            ) {
                return Err((403, "Permission denied".into()));
            }
            Wanted::Expire { channel }
        }
        _ => return Err((400, "This isn't a request that this server reads".into())),
    };
    Ok(item)
}

fn wanted_switch(
    dash: &Dashboard,
    context: &Context<'_>,
    app: &str,
    what: &str,
    form: &Form,
) -> Result<Wanted, (u16, String)> {
    if !dash.has_switches {
        return Err((404, "There is nothing here".into()));
    }
    if !whole_app(context, app, drip_server_core::Action::Share) {
        return Err((403, "Permission denied".into()));
    }
    let name = field(form, "switch")?.to_string();
    let switch_seen: u64 = field(form, "switch_seen")?
        .parse()
        .map_err(|_| (400, "This isn't a request that this server reads".into()))?;
    let log = crate::switches::values(&dash.switch_own, app).map_err(|why| (500, why))?;
    let (current_seen, switches) = crate::switches::read(&log).map_err(problem_pair)?;
    if current_seen != switch_seen {
        return Err((409, "The switches have changed. Look again".into()));
    }
    let declarations = crate::switches::declarations(&dash.core, app).map_err(problem_pair)?;
    use crate::switches::{Action, Edit};
    let action = match what {
        "switch-set" => {
            let value = form
                .get("value")
                .ok_or((
                    400,
                    "This isn't a request that this server reads".to_string(),
                ))?
                .replace("\r\n", "\n");
            let share = field(form, "share")?;
            let rule = form.get("rule").map(|it| it.trim());
            let steps = form.get("steps").map(|it| it.trim());
            let at = form
                .get("at")
                .map(|it| it.trim())
                .filter(|it| !it.is_empty());
            crate::switches::edit_action(
                &declarations,
                &switches,
                &name,
                Edit {
                    value: Some(&value),
                    share: Some(share),
                    rule,
                    steps,
                    at,
                },
            )
            .map_err(|why| (422, why))?
        }
        "switch-next" => {
            let shares = &switches
                .values
                .get(&name)
                .and_then(|setting| setting.live.as_ref())
                .ok_or((422, format!("`{name}` has no plan to go on with")))?
                .plan
                .shares;
            let (first, then) = shares
                .then
                .split_first()
                .ok_or((422, format!("`{name}` has no plan to go on with")))?;
            let next = Shares {
                now: first.share,
                then: then.to_vec(),
            }
            .to_string();
            crate::switches::edit_action(
                &declarations,
                &switches,
                &name,
                Edit {
                    share: Some(&next),
                    ..Edit::default()
                },
            )
            .map_err(|why| (422, why))?
        }
        "switch-all" => crate::switches::edit_action(
            &declarations,
            &switches,
            &name,
            Edit {
                share: Some("100"),
                rule: Some("all"),
                steps: Some("any"),
                ..Edit::default()
            },
        )
        .map_err(|why| (422, why))?,
        "switch-stop" => Action::Stop,
        "switch-cancel" => Action::Cancel,
        _ => return Err((400, "This isn't a request that this server reads".into())),
    };
    match action {
        Action::Set(value, rollout) => Ok(Wanted::SwitchSet {
            name,
            switch_seen,
            value,
            rollout,
        }),
        Action::Stop => Ok(Wanted::SwitchStop { name, switch_seen }),
        Action::Cancel => Ok(Wanted::SwitchCancel { name, switch_seen }),
        _ => Err((400, "This isn't a request that this server reads".into())),
    }
}

fn switch_action(wanted: &Wanted) -> Option<(String, u64, crate::switches::Action)> {
    use crate::switches::Action;
    match wanted {
        Wanted::SwitchSet {
            name,
            switch_seen,
            value,
            rollout,
        } => Some((
            name.clone(),
            *switch_seen,
            Action::Set(value.clone(), rollout.clone()),
        )),
        Wanted::SwitchStop { name, switch_seen } => {
            Some((name.clone(), *switch_seen, Action::Stop))
        }
        Wanted::SwitchCancel { name, switch_seen } => {
            Some((name.clone(), *switch_seen, Action::Cancel))
        }
        _ => None,
    }
}

fn switch_phones(action: &crate::switches::Action) -> (String, Option<u8>) {
    use crate::switches::Action;
    match action {
        Action::Set(_, plan) => {
            let who = words::audience(plan.shares.now, &plan.rule, None, true);
            let start = if plan.at.is_some() {
                "When it begins"
            } else {
                "At first"
            };
            (
                format!(
                    "{start}, {who} with a matching declaration use this value. Others use their own default."
                ),
                Some(plan.shares.now),
            )
        }
        Action::Stop => (
            "Every release returns to its own default after a good look. This also clears any plan and waiting change.".into(),
            None,
        ),
        Action::Cancel => (
            "Only the waiting change is removed. The current value and plan stay.".into(),
            None,
        ),
        _ => (String::new(), None),
    }
}

fn problem_pair(problem: crate::switches::Problem) -> (u16, String) {
    (problem.status(), problem.message().to_string())
}

fn command(wanted: &Wanted) -> Result<Command, (u16, String)> {
    Ok(match wanted {
        Wanted::Create { .. } => Command::Create,
        Wanted::Give {
            release, rollout, ..
        } => Command::Give {
            release: *release,
            rollout: rollout.clone(),
        },
        Wanted::Share { rollout, .. } => Command::Share(rollout.clone()),
        Wanted::Defaults { rollout, .. } => Command::Defaults(rollout.clone()),
        Wanted::Stop { .. } => Command::Stop,
        Wanted::Revert { release, .. } => Command::Revert(*release),
        Wanted::Cancel { .. } => Command::Cancel,
        Wanted::Preview { ttl, .. } => Command::Preview(*ttl),
        Wanted::Expire { .. } => Command::Expire,
        Wanted::Rule { .. }
        | Wanted::SwitchSet { .. }
        | Wanted::SwitchStop { .. }
        | Wanted::SwitchCancel { .. } => {
            return Err((400, "This is not a channel change".into()));
        }
    })
}

fn simulate(state: &State, wanted: &Wanted, now: u64) -> Option<Channel> {
    match wanted {
        Wanted::Create { .. } => Some(Channel {
            had: state.channels.get(MAIN).map_or(vec![], |it| it.had.clone()),
            ..Channel::default()
        }),
        Wanted::Give {
            channel,
            release,
            rollout,
        } => {
            let mut channel = state.channels.get(channel)?.clone();
            if let Some(at) = rollout.at {
                channel.waiting = Some(Waiting {
                    release: *release,
                    at,
                    shares: rollout.shares.clone(),
                    rule: rollout.rule.clone(),
                    hours: rollout.hours,
                });
            } else {
                channel.give_public(*release, &rollout.shares, &rollout.rule, rollout.hours, now);
            }
            Some(channel)
        }
        Wanted::Share { channel, rollout } => {
            let mut channel = state.channels.get(channel)?.clone();
            let release = channel.going.as_ref()?.release;
            if let Some(at) = rollout.at {
                channel.waiting = Some(Waiting {
                    release,
                    at,
                    shares: rollout.shares.clone(),
                    rule: rollout.rule.clone(),
                    hours: rollout.hours,
                });
            } else {
                channel.give_public(release, &rollout.shares, &rollout.rule, rollout.hours, now);
            }
            Some(channel)
        }
        Wanted::Defaults { .. } => None,
        Wanted::Stop { channel } => {
            let mut channel = state.channels.get(channel)?.clone();
            let stopped = match channel.going.take() {
                Some(going) => Some(going.release),
                None => channel.had.pop(),
            }?;
            if channel
                .waiting
                .as_ref()
                .is_some_and(|it| it.release <= stopped)
            {
                channel.waiting = None;
            }
            channel.behind_since = None;
            channel.stopped.push(stopped);
            Some(channel)
        }
        Wanted::Revert { channel, release } => {
            let mut channel = state.channels.get(channel)?.clone();
            let top = *release;
            channel.going.take_if(|it| it.release == top);
            channel.waiting.take_if(|it| it.release <= top);
            channel.had.retain(|it| *it != top);
            channel.stopped.retain(|it| *it != top);
            channel.stopped.push(top);
            channel.back_from = Some(top);
            channel.behind_since = None;
            Some(channel)
        }
        Wanted::Cancel { channel } => {
            let mut channel = state.channels.get(channel)?.clone();
            channel.waiting = None;
            Some(channel)
        }
        Wanted::Preview { channel, ttl } => {
            let mut channel = state.channels.get(channel).cloned().unwrap_or_default();
            channel.expires_at = Some(now.saturating_add(*ttl));
            Some(channel)
        }
        Wanted::Expire { .. }
        | Wanted::Rule { .. }
        | Wanted::SwitchSet { .. }
        | Wanted::SwitchStop { .. }
        | Wanted::SwitchCancel { .. } => None,
    }
}

trait ChannelGive {
    fn give_public(
        &mut self,
        release: u64,
        shares: &Shares,
        rule: &Rule,
        hours: Option<Hours>,
        now: u64,
    );
}
impl ChannelGive for Channel {
    fn give_public(
        &mut self,
        release: u64,
        shares: &Shares,
        rule: &Rule,
        hours: Option<Hours>,
        now: u64,
    ) {
        self.going = None;
        if self
            .waiting
            .as_ref()
            .is_some_and(|it| it.release <= release)
        {
            self.waiting = None;
        }
        if shares.now == 100 && rule.is_empty() {
            self.had.push(release);
            self.behind_since = None;
        } else {
            self.going = Some(Going {
                release,
                share: shares.now,
                rule: rule.clone(),
                hours,
                since: now,
                then: shares.then.clone(),
            });
            if !rule.is_empty() {
                self.behind_since.get_or_insert(now);
            }
        }
    }
}

fn preview_of(state: &State, now: u64, wanted: &Wanted) -> (String, String, Option<u8>) {
    match wanted {
        Wanted::Defaults { channel, rollout } => {
            let mut out = format!(
                "{} now\nAfter this they go to {}. Going back always goes to all phones\n",
                words::new_ones(state),
                words::to_one(&rollout.shares, &rollout.rule, rollout.hours, channel)
            );
            if !state.new_rule.is_empty() && rollout.rule.is_empty() {
                out += &format!(
                    "  This removes the rule (`{}`) from new releases\n",
                    state.new_rule
                );
            }
            if let Some(was) = state.new_hours
                && rollout.hours.is_none()
            {
                out += &format!("  This removes the step hours (`{was}`) from new releases\n");
            }
            let who = words::audience(rollout.shares.now, &rollout.rule, Some(channel), true);
            let phones = format!(
                "Nothing changes for what is there already. Of 100 phones of {who}, {} get each new release at first",
                rollout.shares.now
            );
            (out, phones, None)
        }
        Wanted::Create { channel } => {
            let after = simulate(state, wanted, now).unwrap_or_default();
            let out = format!(
                "`{channel}` is a new channel, and begins with what `main` has. It {}\nIt can't be taken away again, because an app build may ask for it\n",
                words::has(state, &after)
            );
            (
                out,
                "No phone gets anything else because of this".into(),
                None,
            )
        }
        Wanted::Preview { channel, ttl } => {
            let end = now.saturating_add(*ttl);
            let out = match state.channels.get(channel).and_then(|it| it.expires_at) {
                Some(old) => format!(
                    "Now `{channel}` ends on {}\nAfter this `{channel}` ends on {} (in {})\n",
                    when(old),
                    when(end),
                    shown_span(*ttl)
                ),
                None => format!(
                    "`{channel}` is a new preview channel, ending on {} (in {})\n",
                    when(end),
                    shown_span(*ttl)
                ),
            };
            (
                out,
                "No phone gets anything else because of this".into(),
                None,
            )
        }
        Wanted::Expire { channel } => {
            let was = state.channels.get(channel);
            let mut out = String::new();
            if let Some(was) = was {
                let end = was
                    .expires_at
                    .map(|t| format!(", ending on {}", when(t)))
                    .unwrap_or_default();
                out += &format!("Now `{channel}` {}{end}\n", words::has(state, was));
            }
            out += &format!(
                "After this `{channel}` is ended.\n  Phones that joined `{channel}` leave it on their next look\n"
            );
            let newest = state.channels.get(channel).map_or(0, Channel::newest);
            let phones = if newest > 0 {
                format!(
                    "Phones in `{channel}` leave it on their next look and keep release {newest} until their own channel has a higher number"
                )
            } else {
                format!("Phones in `{channel}` leave it on their next look")
            };
            (out, phones, None)
        }
        Wanted::Rule {
            channel,
            guard,
            take_back,
            ..
        } => {
            let now_text = match guard {
                None => format!("no release of `{channel}` stops by itself"),
                Some(guard) => {
                    let back = if *take_back {
                        ". Phones that have it go back by themselves"
                    } else {
                        ""
                    };
                    format!(
                        "a release of `{channel}` stops by itself {}% {}x from {}{back}",
                        guard.percent, guard.times, guard.from
                    )
                }
            };
            let out = format!("After this {now_text}\n");
            (
                out,
                "It only stops what goes to a part of the phones".into(),
                None,
            )
        }
        _ => {
            let Some(after) = simulate(state, wanted, now) else {
                return (String::new(), String::new(), None);
            };
            let name = wanted.channel();
            let mut out = String::new();
            if let Some(was) = state.channels.get(name) {
                out += &format!("Now `{name}` {}\n", words::has(state, was));
            }
            out += &format!("After this `{name}` {}\n", words::has(state, &after));
            if let Wanted::Revert { release, .. } = wanted {
                out += &format!(
                    "  Phones that have release {release} already go back to the code before it, the next time that they look and start. What people saved stays\n  Nobody gets release {release} any more. The next release ends this, so repair the app first\n"
                );
                let others: Vec<String> = state
                    .still_gives(*release)
                    .iter()
                    .map(|it| format!("`{it}`"))
                    .collect();
                if !others.is_empty() {
                    out += &format!(
                        "  Release {release} stays in {}. Take it back there too\n",
                        others.join(" and ")
                    );
                }
            }
            if matches!(wanted, Wanted::Stop { .. }) {
                let stopped = after.stopped.last().copied().unwrap_or(0);
                let repairs = match state.can_take_back(name) {
                    Ok(it) if it == stopped => "Taking the release back (`--revert`) repairs those",
                    _ => "`drip rollback .. --send` repairs those",
                };
                out += &format!(
                    "  Phones that have release {stopped} already keep it, because they never take an older one. {repairs}\n"
                );
                if let Some(w) = state.channels.get(name).and_then(|it| it.waiting.as_ref()) {
                    if after.waiting.is_none() {
                        out += &format!(
                            "  This also takes back the scheduled change for release {}\n",
                            w.release
                        );
                    } else {
                        out += &format!(
                            "  Release {} still begins on {}. Use `--cancel` to take it back\n",
                            w.release,
                            when(w.at)
                        );
                    }
                }
            }
            if matches!(wanted, Wanted::Cancel { .. })
                && let Some(was) = state.channels.get(name)
                && let Some(w) = was.waiting.as_ref()
            {
                let already_going = was.going.as_ref().is_some_and(|g| g.release == w.release);
                if already_going {
                    out += &format!(
                        "  This takes back the scheduled change for release {}; phones that already have it keep it, and the current rollout goes on\n",
                        w.release
                    );
                } else {
                    out += &format!(
                        "  Release {} hadn't begun yet, so no phone has it\n",
                        w.release
                    );
                }
            }
            if let Wanted::Share { rollout, .. } = wanted
                && rollout.at.is_none()
                && let Some(had) = state.channels.get(name).and_then(|it| it.going.as_ref())
            {
                if !had.rule.is_empty() && rollout.rule.is_empty() {
                    out += &format!("  This removes the rule (`{}`)\n", had.rule);
                }
                if let Some(was_hours) = had.hours
                    && rollout.hours.is_none()
                {
                    out += &format!("  This removes the step hours (`{was_hours}`)\n");
                }
            }
            if let Wanted::Share { rollout, .. } | Wanted::Give { rollout, .. } = wanted
                && let Some(was) = state.channels.get(name)
                && let Some(w) = was.waiting.as_ref()
            {
                if rollout.at.is_some() {
                    out += &format!(
                        "  This replaces waiting {}, which was going to begin on {}\n",
                        words::named(state, w.release),
                        when(w.at)
                    );
                } else if after.waiting.is_none() {
                    out += &format!(
                        "  This also takes back the scheduled change for {}, which was waiting to begin on {}\n",
                        words::named(state, w.release),
                        when(w.at)
                    );
                }
            }
            if let Wanted::Give {
                release, rollout, ..
            } = wanted
            {
                if state
                    .channels
                    .get(name)
                    .is_some_and(|it| it.stopped.contains(release))
                {
                    out += &format!("  Release {release} was stopped here before\n");
                }
                if rollout.at.is_none()
                    && let Some(was) = state.channels.get(name).and_then(|it| it.going.as_ref())
                    && was.release != *release
                    && !was.rule.is_empty()
                {
                    out += &format!(
                        "  Phones with {} that haven't looked yet won't get {} any more and stay on {}\n",
                        was.rule.words(),
                        words::named(state, was.release),
                        words::named(state, state.channels[name].at())
                    );
                }
            }
            let phones = phones_of(state, &after, wanted);
            let share = after.going.as_ref().map(|it| it.share);
            (out, phones, share)
        }
    }
}

fn phones_of(state: &State, after: &Channel, wanted: &Wanted) -> String {
    let name = wanted.channel();
    match wanted {
        Wanted::Stop { .. } => {
            let mut out = format!(
                "Of 100 phones of `{name}`, all 100 get {}",
                words::named(state, after.at())
            );
            if let Some(had) = state.channels.get(name).and_then(|it| it.going.as_ref())
                && after.newest() < had.release
            {
                out += &format!(
                    ". About {} of 100 may have release {} already, and keep it",
                    had.share, had.release
                );
            }
            out
        }
        Wanted::Cancel { .. } => {
            let was = state.channels.get(name);
            let rel = was
                .and_then(|it| it.waiting.as_ref())
                .map_or(0, |it| it.release);
            format!(
                "No phone gets anything else because of this, because release {rel} hasn't begun yet"
            )
        }
        Wanted::Revert { release, .. } => format!(
            "Phones of `{name}` that have release {release} go back, and nobody else gets it"
        ),
        Wanted::Give {
            channel, rollout, ..
        }
        | Wanted::Share {
            channel, rollout, ..
        } if rollout.at.is_some() => {
            let release = channel_release(after);
            let who = words::audience(rollout.shares.now, &rollout.rule, Some(channel), true);
            format!(
                "Nothing changes now. On {}, {who} get {}",
                when(rollout.at.unwrap()),
                words::named(state, release)
            )
        }
        _ => {
            let mut out = match &after.going {
                Some(going) if going.rule.is_empty() => format!(
                    "Of 100 phones of `{name}`, about {} get {}, and the others get {}",
                    going.share,
                    words::named(state, going.release),
                    words::named(state, after.at())
                ),
                Some(going) if going.share == 100 => format!(
                    "All phones of `{name}` with {} get {}, and the others get {}",
                    going.rule.words(),
                    words::named(state, going.release),
                    words::named(state, after.at())
                ),
                Some(going) => format!(
                    "Of 100 phones of `{name}` with {}, about {} get {}, and the others get {}",
                    going.rule.words(),
                    going.share,
                    words::named(state, going.release),
                    words::named(state, after.at())
                ),
                None => format!(
                    "Of 100 phones of `{name}`, all 100 get {}",
                    words::named(state, after.at())
                ),
            };
            if let Some(had) = state.channels.get(name).and_then(|it| it.going.as_ref())
                && (after.newest() < had.release
                    || after.going.as_ref().is_some_and(|it| {
                        it.release != had.release || it.share < had.share || it.rule != had.rule
                    }))
            {
                if had.rule.is_empty() {
                    out += &format!(
                        ". About {} of 100 may have release {} already, and keep it",
                        had.share, had.release
                    );
                } else {
                    out += &format!(
                        ". Phones with {} that took release {} already keep it",
                        had.rule.words(),
                        had.release
                    );
                }
            }
            out
        }
    }
}

fn channel_release(channel: &Channel) -> u64 {
    channel
        .going
        .as_ref()
        .map(|it| it.release)
        .or_else(|| channel.waiting.as_ref().map(|it| it.release))
        .unwrap_or_else(|| channel.at())
}

pub(super) fn before(
    dash: &Dashboard,
    here: &Here,
    actor: &Actor,
    app: &str,
    form: &Form,
) -> Response {
    match before_inner(dash, here, actor, app, form) {
        Ok(response) => response,
        Err((status, why)) => dash.error_page(Some(here), Some(app), status, &why),
    }
}

fn before_inner(
    dash: &Dashboard,
    here: &Here,
    actor: &Actor,
    app: &str,
    form: &Form,
) -> Result<Response, (u16, String)> {
    let seen: u64 = form.get("seen").and_then(|it| it.parse().ok()).ok_or((
        400,
        "This isn't a request that this server reads".to_string(),
    ))?;
    let core = &*dash.core;
    let apps: Vec<&str> = actor.apps.iter().map(String::as_str).collect();
    let channels: Vec<&str> = actor.channels.iter().map(String::as_str).collect();
    let context = core
        .context(&actor.name, &apps, &channels, &actor.actions)
        .map_err(trouble_pair)?;
    let (current, now, state) = state_of(&context, app)?;
    if current != seen {
        return Err((409, "The app has changed. Look again".into()));
    }
    let wanted = wanted(dash, &context, app, &state, now, form)?;
    if let Wanted::Rule {
        channel, rule_seen, ..
    } = &wanted
    {
        let view = crate::stop_bad::rule_view(&dash.stop_own, app, channel)
            .map_err(|why| trouble_pair(io_trouble(why)))?;
        if view.seen != *rule_seen {
            return Err((409, "The stopping rule has changed. Look again".into()));
        }
    }
    let is_switch = switch_action(&wanted).is_some();
    let (preview, phones, share) = if let Some((name, switch_seen, action)) = switch_action(&wanted)
    {
        let log = crate::switches::values(&dash.switch_own, app).map_err(|why| (500, why))?;
        let (current_seen, switches) = crate::switches::read(&log).map_err(problem_pair)?;
        if current_seen != switch_seen {
            return Err((409, "The switches have changed. Look again".into()));
        }
        let declarations = crate::switches::declarations(&dash.core, app).map_err(problem_pair)?;
        let mut after = switches.clone();
        after
            .apply(&declarations, &name, &action, now)
            .map_err(|why| (422, why))?;
        let preview = format!(
            "Now `{name}` uses {}\nAfter this `{name}` uses {}\n{}",
            crate::switches::status(&switches, &declarations, &name),
            crate::switches::status(&after, &declarations, &name),
            crate::switches::details(&declarations, &name),
        );
        let (phones, share) = switch_phones(&action);
        (preview, phones, share)
    } else if let Wanted::Rule {
        channel,
        guard,
        take_back,
        ..
    } = &wanted
    {
        let view = crate::stop_bad::rule_view(&dash.stop_own, app, channel)
            .map_err(|why| trouble_pair(io_trouble(why)))?;
        let mut preview = format!("Now {}\n", guard_words(view.guard, channel, view.take_back));
        if !view.who.is_empty() {
            preview += &format!(
                "Last changed by {} {}, because {}\n",
                view.who,
                words::day(view.when, now),
                view.reason
            );
        }
        preview += &format!("After this {}\n", guard_words(*guard, channel, *take_back));
        (
            preview,
            "It only stops what goes to a part of the phones. Whoever has the release keeps it until it's taken back here or with `drip rollback .. --send`".to_string(),
            None,
        )
    } else {
        preview_of(&state, now, &wanted)
    };
    let back = if is_switch { "/switches" } else { "" };
    let text = whole("Do it?", Some(here), |out| {
        put!(out; "<h1>" (app) ": do it?</h1>\n<div class=\"card\">\n");
        if is_switch {
            out.html("<pre>");
            out.text(&preview);
            out.html("</pre>\n");
        } else {
            let mut open = false;
            for line in preview.lines() {
                match (line.starts_with(' '), open) {
                    (true, _) => out.html("\n"),
                    (false, true) => out.html("</p>\n<p class=\"lines\">"),
                    (false, false) => out.html("<p class=\"lines\">"),
                }
                open = true;
                out.said(line);
            }
            if open {
                out.html("</p>\n");
            }
        }
        out.html("<p><strong>");
        out.said(&phones);
        out.html("</strong></p>\n");
        if let Some(share) = share {
            bar(out, share);
        }
        put!(out; "<form class=\"ask\" method=\"post\" action=\"/ext/dashboard/" (app) "/do\">\n\
            <input type=\"hidden\" name=\"token\" value=\"" (here.token()) "\"><input type=\"hidden\" name=\"seen\" value=\"" (current) "\">\
            <input type=\"hidden\" name=\"change\" value=\"" (&wanted.encode()) "\">\n\
            <button class=\"main\">Yes, do it</button> <a href=\"/ext/dashboard/" (app) (back) "\">No, go back</a>\n</form>\n</div>\n");
    });
    Ok(page(200, text))
}

pub(super) fn change(
    dash: &Dashboard,
    here: &Here,
    actor: &Actor,
    app: &str,
    form: &Form,
) -> Response {
    match change_inner(dash, here, actor, app, form) {
        Ok(response) => response,
        Err((status, why)) => dash.error_page(Some(here), Some(app), status, &why),
    }
}

fn change_inner(
    dash: &Dashboard,
    here: &Here,
    actor: &Actor,
    app: &str,
    form: &Form,
) -> Result<Response, (u16, String)> {
    let seen: u64 = form.get("seen").and_then(|it| it.parse().ok()).ok_or((
        400,
        "This isn't a request that this server reads".to_string(),
    ))?;
    let text = form.get("change").ok_or((
        400,
        "This isn't a request that this server reads".to_string(),
    ))?;
    let wanted = Wanted::decode(text).ok_or((
        400,
        "This isn't a request that this server reads".to_string(),
    ))?;
    let core = &*dash.core;
    let apps: Vec<&str> = actor.apps.iter().map(String::as_str).collect();
    let channels: Vec<&str> = actor.channels.iter().map(String::as_str).collect();
    let context = core
        .context(&actor.name, &apps, &channels, &actor.actions)
        .map_err(trouble_pair)?;
    if let Some((name, switch_seen, action)) = switch_action(&wanted) {
        return change_switch(
            dash,
            here,
            actor,
            app,
            seen,
            &context,
            &name,
            switch_seen,
            &action,
        );
    }
    if let Wanted::Rule {
        channel,
        guard,
        take_back,
        rule_seen,
        reason,
    } = &wanted
    {
        let (_, _, state) = state_of(&context, app)?;
        if !state.channels.contains_key(channel) {
            return Err((422, format!("There is no channel `{channel}`")));
        }
        if !may_channel(&context, app, channel, drip_server_core::Action::Stop) {
            return Err((403, "Permission denied".into()));
        }
        if *take_back && !may_channel(&context, app, channel, drip_server_core::Action::Revert) {
            return Err((403, "Permission denied".into()));
        }
        let rule_text = match guard {
            None => "off".into(),
            Some(guard) => guard.to_string(),
        };
        let value_text = format!(
            "rule {rule_text}\ntake_back {}",
            if *take_back { "true" } else { "false" }
        );
        let values = dash
            .stop_own
            .values(app, channel)
            .map_err(|why| (500, why))?;
        let latest = values
            .latest()
            .map_err(|why| trouble_pair(io_trouble(why)))?;
        let current = latest.as_ref().map_or(0, |it| it.seen);
        if current != *rule_seen {
            let same = latest.as_ref().is_some_and(|value| {
                value.who == actor.name && value.reason == *reason && value.text == value_text
            });
            if same {
                return Ok(done_page(
                    here,
                    app,
                    &format!("changed the stopping rule of `{channel}`"),
                ));
            }
            return Err((409, "The stopping rule has changed. Look again".into()));
        }
        crate::stop_bad::save_rule(
            &dash.stop_own,
            app,
            channel,
            *rule_seen,
            &actor.name,
            reason,
            *guard,
            *take_back,
        )
        .map_err(|why| match why.kind() {
            std::io::ErrorKind::AlreadyExists => {
                (409, "The stopping rule has changed. Look again".into())
            }
            std::io::ErrorKind::InvalidInput => {
                (422, "The stopping rule or its reason isn't valid".into())
            }
            _ => trouble_pair(io_trouble(why)),
        })?;
        return Ok(done_page(
            here,
            app,
            &format!("changed the stopping rule of `{channel}`"),
        ));
    }
    let command = command(&wanted)?;
    let channel = wanted.channel().to_string();
    let reason = if matches!(wanted, Wanted::Create { .. }) {
        "made from the dashboard"
    } else {
        "changed from the dashboard"
    };
    let (_, _, before) = state_of(&context, app)?;
    match context.change(app, seen, &channel, command, reason) {
        Ok(receipt) => {
            let line = done_line(&wanted, &before);
            let mut response = done_page(here, app, &line);
            if receipt.late {
                let text = String::from_utf8(response.body.clone()).unwrap_or_default();
                let insert = "<p class=\"bad lines\">It's written down, and phones get it as soon as the server can</p>\n";
                if let Some(at) = text.find("</div>") {
                    let body = format!("{}{}{}", &text[..at], insert, &text[at..]);
                    response = page(response.status, body);
                }
            }
            Ok(response)
        }
        Err(Trouble::Changed(why)) => {
            let latest = context
                .changes(app, None, 1)
                .ok()
                .and_then(|page| page.items.into_iter().next())
                .filter(|entry| {
                    entry.number == seen + 1
                        && entry.by == actor.name
                        && entry.reason == reason
                        && entry.channel.as_deref() == Some(channel.as_str())
                        && expected_kind(&wanted) == Some(entry.kind)
                        && match &wanted {
                            Wanted::Give { release, .. } | Wanted::Revert { release, .. } => {
                                entry.release == Some(*release)
                            }
                            _ => true,
                        }
                });
            if let Some(entry) = latest {
                let after = state_of(&context, app).map(|it| it.2).unwrap_or(before);
                Ok(done_page(here, app, &change_text(&entry, &after)))
            } else {
                Err((409, why))
            }
        }
        Err(why) => Err(trouble_pair(why)),
    }
}

fn expected_kind(wanted: &Wanted) -> Option<ChangeKind> {
    Some(match wanted {
        Wanted::Create { .. } => ChangeKind::Created,
        Wanted::Give { .. } => ChangeKind::Gave,
        Wanted::Share { .. } => ChangeKind::Shared,
        Wanted::Defaults { .. } => ChangeKind::Defaults,
        Wanted::Stop { .. } => ChangeKind::Stopped,
        Wanted::Revert { .. } => ChangeKind::Reverted,
        Wanted::Cancel { .. } => ChangeKind::Cancelled,
        Wanted::Preview { .. } => ChangeKind::Previewed,
        Wanted::Expire { .. } => ChangeKind::Expired,
        Wanted::Rule { .. }
        | Wanted::SwitchSet { .. }
        | Wanted::SwitchStop { .. }
        | Wanted::SwitchCancel { .. } => return None,
    })
}

fn done_line(wanted: &Wanted, before: &State) -> String {
    match wanted {
        Wanted::Create { channel } => format!("made the channel `{channel}`"),
        Wanted::Defaults { channel, rollout } => format!(
            "let new releases go to {}",
            words::to_one(&rollout.shares, &rollout.rule, rollout.hours, channel)
        ),
        Wanted::Give {
            channel,
            release,
            rollout,
        } => format!(
            "gave {} to {}",
            words::named(before, *release),
            words::to_one(&rollout.shares, &rollout.rule, rollout.hours, channel)
        ),
        Wanted::Share {
            channel, rollout, ..
        } => {
            let release = before
                .channels
                .get(channel)
                .map(channel_release)
                .unwrap_or(0);
            format!(
                "let {} go to {}",
                words::named(before, release),
                words::to_one(&rollout.shares, &rollout.rule, rollout.hours, channel)
            )
        }
        Wanted::Stop { channel } => {
            let channel_state = before.channels.get(channel);
            let release = channel_state
                .and_then(|it| it.going.as_ref().map(|g| g.release))
                .or_else(|| channel_state.and_then(|it| it.had.last().copied()))
                .unwrap_or(0);
            format!("stopped {} in `{channel}`", words::named(before, release))
        }
        Wanted::Revert { channel, release } => format!(
            "took back {} in `{channel}`, so phones that have it go back",
            words::named(before, *release)
        ),
        Wanted::Cancel { channel } => {
            let release = before
                .channels
                .get(channel)
                .and_then(|it| it.waiting.as_ref())
                .map_or(0, |it| it.release);
            format!("took back {} in `{channel}`", words::named(before, release))
        }
        Wanted::Preview { channel, ttl } => {
            if before.channels.contains_key(channel) {
                format!("extended preview `{channel}` for {}", shown_span(*ttl))
            } else {
                format!("made preview `{channel}` for {}", shown_span(*ttl))
            }
        }
        Wanted::Expire { channel } => format!("ended preview `{channel}`"),
        Wanted::Rule { channel, .. } => format!("changed the stopping rule of `{channel}`"),
        Wanted::SwitchSet {
            name,
            value,
            rollout,
            ..
        } => format!(
            "set switch `{name}` to {} ({})",
            crate::switches::shown(value),
            rollout.encode()
        ),
        Wanted::SwitchStop { name, .. } => format!("stopped switch `{name}`"),
        Wanted::SwitchCancel { name, .. } => {
            format!("took back the waiting change to switch `{name}`")
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn change_switch(
    dash: &Dashboard,
    here: &Here,
    actor: &Actor,
    app: &str,
    seen: u64,
    context: &Context<'_>,
    name: &str,
    switch_seen: u64,
    action: &crate::switches::Action,
) -> Result<Response, (u16, String)> {
    if !dash.has_switches {
        return Err((404, "There is nothing here".into()));
    }
    if !whole_app(context, app, drip_server_core::Action::Share) {
        return Err((403, "Permission denied".into()));
    }
    let (current, now, _) = state_of(context, app)?;
    if current != seen {
        return Err((409, "The app has changed. Look again".into()));
    }
    let declarations = if matches!(action, crate::switches::Action::Set(..)) {
        crate::switches::declarations(&dash.core, app).map_err(problem_pair)?
    } else {
        crate::switches::Declarations::default()
    };
    let log = crate::switches::values(&dash.switch_own, app).map_err(|why| (500, why))?;
    let (current_seen, _) = crate::switches::read(&log).map_err(problem_pair)?;
    let reason = "changed from the dashboard";
    let line = match action {
        crate::switches::Action::Set(value, rollout) => format!(
            "set switch `{name}` to {} ({})",
            crate::switches::shown(value),
            rollout.encode()
        ),
        crate::switches::Action::Stop => format!("stopped switch `{name}`"),
        crate::switches::Action::Cancel => {
            format!("took back the waiting change to switch `{name}`")
        }
        _ => return Err((400, "This isn't a request that this server reads".into())),
    };
    if current_seen == switch_seen {
        match crate::switches::change(
            &log,
            &declarations,
            name,
            switch_seen,
            action.clone(),
            &actor.name,
            reason,
            now,
        ) {
            Ok(_) => {
                if let Err(why) = dash.core.notify(app) {
                    eprintln!("dashboard, {app}: can't tell watches about the switch: {why}");
                }
                return Ok(done_switch_page(here, app, &line));
            }
            Err(crate::switches::Problem::Stale(_)) => {}
            Err(problem) => return Err(problem_pair(problem)),
        }
    }
    let latest = log.latest().map_err(|why| trouble_pair(io_trouble(why)))?;
    let Some(latest) = latest else {
        return Err((409, "The switches have changed. Look again".into()));
    };
    if latest.seen == switch_seen + 1
        && latest.who == actor.name
        && latest.reason == reason
        && switch_change_matches(&log, switch_seen, name, action, &declarations, &latest)
    {
        return Ok(done_switch_page(here, app, &line));
    }
    Err((409, "The switches have changed. Look again".into()))
}

fn switch_change_matches(
    log: &crate::Values,
    switch_seen: u64,
    name: &str,
    action: &crate::switches::Action,
    declarations: &crate::switches::Declarations,
    latest: &crate::Value,
) -> bool {
    let mut expected = if switch_seen == 0 {
        crate::switches::Switches::default()
    } else {
        let Some(entry) = log.read(switch_seen).ok().flatten() else {
            return false;
        };
        let Ok(found) = crate::switches::Switches::decode(&entry.text) else {
            return false;
        };
        found
    };
    let Ok(after) = crate::switches::Switches::decode(&latest.text) else {
        return false;
    };
    let now = match action {
        crate::switches::Action::Set(_, plan) => {
            let Some(setting) = after.values.get(name) else {
                return false;
            };
            let chosen = if plan.at.is_some() {
                setting.waiting.as_ref()
            } else {
                setting.live.as_ref()
            };
            let Some(chosen) = chosen else {
                return false;
            };
            chosen.since
        }
        _ => 0,
    };
    expected.apply(declarations, name, action, now).is_ok() && expected.encode() == latest.text
}

fn done_switch_page(here: &Here, app: &str, what: &str) -> Response {
    let text = whole("Done", Some(here), |out| {
        out.html("<h1>Done</h1>\n<div class=\"card\">\n<p><bdi>");
        out.text(&here.name);
        out.html("</bdi> ");
        out.said(what);
        out.html("</p>\n");
        put!(out; "<p><a href=\"/ext/dashboard/" (app) "/switches\">Back to switches</a></p>\n");
        put!(out; "<p><a href=\"/ext/dashboard/" (app) "\">Back to " (app) "</a></p>\n</div>\n");
    });
    page(200, text)
}

fn done_page(here: &Here, app: &str, what: &str) -> Response {
    let text = whole("Done", Some(here), |out| {
        out.html("<h1>Done</h1>\n<div class=\"card\">\n<p><bdi>");
        out.text(&here.name);
        out.html("</bdi> ");
        out.said(what);
        out.html("</p>\n");
        put!(out; "<p><a href=\"/ext/dashboard/" (app) "\">Back to " (app) "</a></p>\n</div>\n");
    });
    page(200, text)
}

pub(super) fn rule_change(
    dash: &Dashboard,
    here: &Here,
    actor: &Actor,
    app: &str,
    form: &Form,
) -> Response {
    match before_inner(dash, here, actor, app, form) {
        Ok(response) => response,
        Err((status, why)) => dash.error_page(Some(here), Some(app), status, &why),
    }
}
