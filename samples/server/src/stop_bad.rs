//! Stops a release by itself when too many of its starts are bad. It's off
//! until somebody turns it on for a channel, and it only stops what is on its
//! way to a part of the phones.
mod json;

use std::collections::HashMap;
use std::fmt;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use drip_engine::release::is_channel;
use drip_server_core::{
    Action, Builder, Command, Context, Core, Query, Request, Response, Trouble, View, is_app,
};

use crate::counts::{Counts, Starts, oldest};
use crate::{Own, Setup, Value};

/// Who stops them, for the log.
pub const COUNTS: &str = "the counts";
/// One phone that can't start the app any more says so again and again. So bad starts of fewer phones than this stop nothing.
const PHONES: u64 = 5;
const DAY: u64 = 86_400;
/// Right after a release nearly nobody has said that all is well, so nothing can be worked out from less time.
const SOONEST: u64 = 600;
const BODY_LIMIT: usize = 64 << 10;
const LOOK_EVERY: Duration = Duration::from_secs(300);

/// What was logged last for each app and channel, so the same trouble isn't a new line at every look.
#[derive(Default)]
pub(crate) struct Logged(Mutex<HashMap<(String, String), String>>);

impl Logged {
    /// Returns whether the line was printed.
    fn once(&self, app: &str, channel: &str, line: String) -> bool {
        let mut lines = self.0.lock().unwrap_or_else(|error| error.into_inner());
        let key = (app.to_string(), channel.to_string());
        if lines.get(&key) == Some(&line) {
            return false;
        }
        eprintln!("{line}");
        lines.insert(key, line);
        true
    }

    fn clear(&self, app: &str, channel: &str) {
        let mut lines = self.0.lock().unwrap_or_else(|error| error.into_inner());
        lines.remove(&(app.to_string(), channel.to_string()));
    }
}

/// What one channel's stopping rule is now, and who changed it last.
#[derive(Clone, Debug)]
pub(crate) struct RuleView {
    pub seen: u64,
    pub guard: Option<Guard>,
    pub take_back: bool,
    pub who: String,
    pub when: u64,
    pub reason: String,
}

/// Reads a channel's stopping rule for a page.
pub(crate) fn rule_view(own: &Own, app: &str, channel: &str) -> std::io::Result<RuleView> {
    let values = own
        .values(app, channel)
        .map_err(|why| std::io::Error::new(std::io::ErrorKind::InvalidInput, why))?;
    let latest = values.latest()?;
    let Some(value) = latest else {
        return Ok(RuleView {
            seen: 0,
            guard: None,
            take_back: false,
            who: String::new(),
            when: 0,
            reason: String::new(),
        });
    };
    let setting = Setting::decode(&value.text)
        .ok_or_else(|| std::io::Error::from(std::io::ErrorKind::InvalidData))?;
    Ok(RuleView {
        seen: value.seen,
        guard: setting.rule,
        take_back: setting.take_back,
        who: value.who,
        when: value.when,
        reason: value.reason,
    })
}

/// Changes a channel's stopping rule from a page.
#[allow(clippy::too_many_arguments)]
pub(crate) fn save_rule(
    own: &Own,
    app: &str,
    channel: &str,
    seen: u64,
    who: &str,
    reason: &str,
    guard: Option<Guard>,
    take_back: bool,
) -> std::io::Result<Value> {
    let values = own
        .values(app, channel)
        .map_err(|why| std::io::Error::new(std::io::ErrorKind::InvalidInput, why))?;
    let setting = Setting {
        rule: guard,
        take_back,
    };
    values.change(seen, who, reason, &setting.text())
}

/// From when on a release is bad.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Guard {
    /// So many of 100 starts are bad.
    pub percent: u64,
    /// And so many times as often as with the release before it.
    pub times: u64,
    /// After so many starts.
    pub from: u64,
}

pub const USUAL: Guard = Guard {
    percent: 2,
    times: 2,
    from: 200,
};

impl fmt::Display for Guard {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "{}% {}x from {}", self.percent, self.times, self.from)
    }
}

/// `off`, `on`, or `2% 2x from 200`.
pub(crate) fn read_guard(text: &str) -> Result<Option<Guard>, String> {
    let words: Vec<&str> = text.split_whitespace().collect();
    let number = |text: &str, most: u64| {
        let digits = !text.is_empty() && text.bytes().all(|it| it.is_ascii_digit());
        let number = text.parse().ok().filter(|_| digits);
        number.filter(|it| (1..=most).contains(it))
    };
    let guard = match words[..] {
        ["off"] => return Ok(None),
        ["on"] => Some(USUAL),
        [percent, times, "from", from] => (|| {
            Some(Guard {
                percent: number(percent.strip_suffix('%')?, 100)?,
                times: number(times.strip_suffix('x')?, 100)?,
                from: number(from, 1_000_000).filter(|it| *it >= 10)?,
            })
        })(),
        _ => None,
    };
    guard.map(Some).ok_or_else(|| {
        format!(
            "`{text}` doesn't say when to stop. Write `on`, `off`, or such as `2% 2x from 200`: when 2 of 100 starts are bad and twice as many as before, from 200 starts on"
        )
    })
}

impl Guard {
    /// ``when 2 of 100 starts are bad, and 2 times as many as with the release before, from 200 starts on``
    pub(crate) fn words(&self) -> String {
        let times = match self.times {
            1 => String::new(),
            n => format!(", and {n} times as many as with the release before"),
        };
        format!(
            "when {} of 100 starts are bad{times}, from {} starts on",
            self.percent, self.from
        )
    }

    /// Whether a release that has had its share for `age` seconds is bad.
    ///
    /// A phone says at once that a start was bad, and only once a day that all is well. So on the first day each good start stands for those
    /// that nobody has heard of yet, or every release would look bad at first.
    pub(crate) fn is_bad(&self, now: &Starts, before: &Starts, age: u64) -> bool {
        let wide = |it: u64| u128::from(it);
        let good = wide(now.all - now.bad) * wide(DAY) / wide(age.clamp(SOONEST, DAY));
        let (bad, all) = (wide(now.bad), wide(now.bad) + good);
        now.all >= self.from
            // Without ids nobody knows how many phones it were.
            && now.phones.unwrap_or(now.bad).min(now.bad) >= PHONES
            && bad * 100 >= wide(self.percent) * all
            // One that hardly anybody used says nothing about how often it was before.
            && (before.all < self.from || bad * wide(before.all) >= wide(self.times) * wide(before.bad) * all)
    }
}

/// The stopping rule of one channel, as the value log holds it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
struct Setting {
    rule: Option<Guard>,
    take_back: bool,
}

impl Setting {
    fn text(&self) -> String {
        let rule = match &self.rule {
            None => "off".to_string(),
            Some(guard) => guard.to_string(),
        };
        format!("rule {rule}\ntake_back {}", self.take_back)
    }

    fn decode(text: &str) -> Option<Self> {
        let mut lines = text.split('\n');
        let rule_text = lines.next()?.strip_prefix("rule ")?;
        let take_back = match lines.next()? {
            "take_back true" => true,
            "take_back false" => false,
            _ => return None,
        };
        if lines.next().is_some() {
            return None;
        }
        let rule = read_guard(rule_text).ok()?;
        Some(Self { rule, take_back })
    }

    fn rule_text(&self) -> String {
        self.rule
            .map_or_else(|| "off".into(), |guard| guard.to_string())
    }
}

/// Adds the stopping rule's clock job and its `/ext/stop_bad/<app>/<channel>` route.
pub fn stop_bad(builder: Builder, setup: &Setup) -> Result<Builder, String> {
    setup.mark("stop_bad");
    let own = setup.own("stop_bad")?;
    let counts = setup.counts_with(None)?;
    let core = setup.core();
    let route_own = own.clone();
    let job_own = own;
    let logged = Logged::default();
    let actor = setup.job(COUNTS, &[Action::State, Action::Stop, Action::Revert]);
    Ok(builder
        .route("/ext/stop_bad", move |request, caller| {
            route(&route_own, &core, request, caller)
        })
        .every(LOOK_EVERY, actor, move |caller| {
            look(caller, &job_own, &counts, &logged);
            Ok(())
        }))
}

fn watched(channel: &drip_server_core::Channel, guard: Guard) -> Option<(Guard, u64, u64, u64)> {
    let going = channel.going.as_ref()?;
    let release = going.release;
    if channel.stopped.contains(&release) {
        return None;
    }
    Some((guard, release, channel.at(), going.since))
}

struct Ready {
    channel: String,
    seen: u64,
    now: u64,
    guard: Guard,
    release: u64,
    before: u64,
    since: u64,
    take_back: bool,
    back: Option<u64>,
}

/// Looks at each release that is on its way, channel by channel. An app or channel that has trouble doesn't keep the others back.
pub(crate) fn look(caller: &Context<'_>, own: &Own, counts: &Counts, logged: &Logged) {
    let apps = match caller.state(Query::Apps) {
        Ok(View::Apps(apps)) => apps,
        Ok(_) => return,
        Err(why) => {
            logged.once("*", "*", format!("stop_bad: {why}"));
            return;
        }
    };
    for app in apps {
        let (now, state) = match caller.state(Query::App(&app)) {
            Ok(View::App { now, state, .. }) => (now, state),
            Ok(_) => continue,
            Err(why) => {
                logged.once(&app, "*", format!("stop_bad: {app}: {why}"));
                continue;
            }
        };
        let channels: Vec<String> = state.channels.keys().cloned().collect();
        let mut ready = vec![];
        for channel in channels {
            let Some(rule) = setting_for(own, logged, &app, &channel) else {
                continue;
            };
            let Some(guard) = rule.rule else {
                logged.clear(&app, &channel);
                continue;
            };
            let (seen, channel_now, channel_state, back) =
                match caller.state(Query::Channel(&app, &channel)) {
                    Ok(View::Channel {
                        seen,
                        now,
                        channel,
                        back,
                        ..
                    }) => (seen, now, channel, back),
                    Ok(_) => continue,
                    Err(why) => {
                        logged.once(&app, &channel, format!("stop_bad: {app}, {channel}: {why}"));
                        continue;
                    }
                };
            let Some((guard, release, before, since)) = watched(&channel_state, guard) else {
                logged.clear(&app, &channel);
                continue;
            };
            ready.push(Ready {
                channel,
                seen,
                now: channel_now,
                guard,
                release,
                before,
                since,
                take_back: rule.take_back,
                back,
            });
        }
        if ready.is_empty() {
            continue;
        }
        let report = match counts.report(&app, now, oldest(now)) {
            Ok(report) => report,
            Err(why) => {
                logged.once(&app, "*", format!("stop_bad: {app}: {why}"));
                continue;
            }
        };
        for item in ready {
            let (is, was) = (report.starts(item.release), report.starts(item.before));
            if !item
                .guard
                .is_bad(&is, &was, item.now.saturating_sub(item.since))
            {
                logged.clear(&app, &item.channel);
                continue;
            }
            let command = if item.take_back && item.back == Some(item.release) {
                Command::Revert(item.release)
            } else {
                Command::Stop
            };
            let reason = format!(
                "{} of {} starts were bad, and {} of {} with the one before",
                is.bad, is.all, was.bad, was.all
            );
            match caller.change(&app, item.seen, &item.channel, command, &reason) {
                Ok(_) | Err(Trouble::Changed(_)) => {
                    logged.clear(&app, &item.channel);
                }
                Err(why) => {
                    logged.once(
                        &app,
                        &item.channel,
                        format!("stop_bad: {app}, {}: {why}", item.channel),
                    );
                }
            }
        }
    }
}

fn setting_for(own: &Own, logged: &Logged, app: &str, channel: &str) -> Option<Setting> {
    let values = match own.values(app, channel) {
        Ok(values) => values,
        Err(why) => {
            logged.once(app, channel, format!("stop_bad: {app}, {channel}: {why}"));
            return None;
        }
    };
    match values.latest() {
        Ok(None) => Some(Setting::default()),
        Ok(Some(value)) => match Setting::decode(&value.text) {
            Some(setting) => Some(setting),
            None => {
                logged.once(
                    app,
                    channel,
                    format!("stop_bad: damaged rule for {app}, {channel}"),
                );
                None
            }
        },
        Err(why) => {
            logged.once(app, channel, format!("stop_bad: {app}, {channel}: {why}"));
            None
        }
    }
}

fn setting_json(seen: u64, setting: Setting, value: Option<&Value>) -> String {
    let mut out = String::new();
    out.push_str("{\"seen\":");
    out.push_str(&seen.to_string());
    out.push_str(",\"rule\":");
    escape_into(&mut out, &setting.rule_text());
    out.push_str(",\"take_back\":");
    out.push_str(if setting.take_back { "true" } else { "false" });
    out.push_str(",\"who\":");
    escape_into(&mut out, value.map_or("", |it| it.who.as_str()));
    out.push_str(",\"when\":");
    out.push_str(&value.map_or(0, |it| it.when).to_string());
    out.push_str(",\"reason\":");
    escape_into(&mut out, value.map_or("", |it| it.reason.as_str()));
    out.push('}');
    out
}

fn escape_into(out: &mut String, value: &str) {
    use std::fmt::Write;
    out.push('"');
    for character in value.chars() {
        match character {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            character if character < ' ' => {
                let _ = write!(out, "\\u{:04x}", character as u32);
            }
            other => out.push(other),
        }
    }
    out.push('"');
}

fn json_response(status: u16, body: String) -> Response {
    Response::new(status, "application/json", body)
}

fn error_response(status: u16, why: &str) -> Response {
    let mut out = String::from("{\"error\":");
    escape_into(&mut out, &status_word(status));
    out.push_str(",\"why\":");
    escape_into(&mut out, why);
    out.push('}');
    json_response(status, out)
}

fn status_word(status: u16) -> String {
    match status {
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        409 => "Conflict",
        413 => "Content Too Large",
        422 => "Unprocessable Content",
        500 => "Internal Server Error",
        503 => "Service Unavailable",
        _ => "Error",
    }
    .into()
}

fn exists(core: &Arc<Core>, app: &str, channel: &str) -> Result<bool, Trouble> {
    let reader = core.context("stop_bad", &["*"], &["*"], &[Action::State])?;
    match reader.state(Query::Channel(app, channel)) {
        Ok(_) => Ok(true),
        Err(Trouble::Missing(_)) => Ok(false),
        Err(why) => Err(why),
    }
}

fn route(
    own: &Own,
    core: &Arc<Core>,
    request: Request,
    caller: Option<&Context<'_>>,
) -> Result<Response, drip_server_core::Failed> {
    let path = request.path.as_slice();
    if path.len() != 4 || path[0] != "ext" || path[1] != "stop_bad" {
        return Ok(error_response(404, "There is nothing here"));
    }
    let (app, channel) = (path[2].as_str(), path[3].as_str());
    if !is_app(app) || !is_channel(channel) {
        return Ok(error_response(404, "There is nothing here"));
    }
    let Some(caller) = caller else {
        return Ok(error_response(401, "This needs a login"));
    };
    match request.method.as_str() {
        "GET" => {
            if !caller.may(app, channel, Action::State) {
                return Ok(error_response(403, "Permission denied"));
            }
            match caller.state(Query::Channel(app, channel)) {
                Ok(_) => {}
                Err(Trouble::Missing(_)) => {
                    return Ok(error_response(404, "There is nothing here"));
                }
                Err(Trouble::Denied) => {
                    return Ok(error_response(403, "Permission denied"));
                }
                Err(why) => return Ok(error_response(500, &why.to_string())),
            }
            let values = match own.values(app, channel) {
                Ok(values) => values,
                Err(why) => return Ok(error_response(500, &why)),
            };
            let latest = match values.latest() {
                Ok(latest) => latest,
                Err(why) => {
                    return Ok(error_response(
                        500,
                        &format!("The stopping rule can't be read: {why}"),
                    ));
                }
            };
            let setting = match &latest {
                None => Setting::default(),
                Some(value) => match Setting::decode(&value.text) {
                    Some(setting) => setting,
                    None => {
                        return Ok(error_response(500, "The stopping rule is damaged"));
                    }
                },
            };
            let seen = latest.as_ref().map_or(0, |value| value.seen);
            Ok(json_response(
                200,
                setting_json(seen, setting, latest.as_ref()),
            ))
        }
        "POST" => {
            if !caller.may(app, channel, Action::Stop) {
                return Ok(error_response(403, "Permission denied"));
            }
            match exists(core, app, channel) {
                Ok(true) => {}
                Ok(false) => return Ok(error_response(404, "There is nothing here")),
                Err(why) => return Ok(error_response(500, &why.to_string())),
            }
            if request.body.len() > BODY_LIMIT {
                return Ok(error_response(413, "It's too large"));
            }
            let Some(json::Json::Object(mut fields)) = json::read(&request.body) else {
                return Ok(error_response(
                    400,
                    "Expected a JSON object with distinct fields",
                ));
            };
            let seen = match fields.remove("seen") {
                Some(json::Json::Number(seen)) => seen,
                _ => return Ok(error_response(400, "Expected an unsigned integer for seen")),
            };
            let rule_text = match fields.remove("rule") {
                Some(json::Json::Text(text)) => text,
                _ => return Ok(error_response(400, "Expected text for rule")),
            };
            let take_back = match fields.remove("take_back") {
                Some(json::Json::Bool(value)) => value,
                _ => return Ok(error_response(400, "Expected a boolean for take_back")),
            };
            let reason = match fields.remove("reason") {
                None | Some(json::Json::Null) => None,
                Some(json::Json::Text(text)) => Some(text),
                _ => return Ok(error_response(400, "Expected text for reason")),
            };
            if !fields.is_empty() {
                return Ok(error_response(400, "Unexpected field"));
            }
            let rule = match read_guard(&rule_text) {
                Ok(rule) => rule,
                Err(why) => return Ok(error_response(422, &why)),
            };
            if take_back && !caller.may(app, channel, Action::Revert) {
                return Ok(error_response(403, "Permission denied"));
            }
            let reason = reason.unwrap_or_else(|| "changed the stopping rule".into());
            if reason.is_empty()
                || reason.trim() != reason
                || reason.len() > 240
                || reason.chars().any(char::is_control)
            {
                return Ok(error_response(422, "The reason must be one plain line"));
            }
            let values = match own.values(app, channel) {
                Ok(values) => values,
                Err(why) => return Ok(error_response(500, &why)),
            };
            let current = match values.latest() {
                Ok(Some(value)) => value.seen,
                Ok(None) => 0,
                Err(why) => {
                    return Ok(error_response(
                        500,
                        &format!("The stopping rule can't be read: {why}"),
                    ));
                }
            };
            if current != seen {
                return Ok(error_response(
                    409,
                    "The stopping rule has changed. Look again",
                ));
            }
            let setting = Setting { rule, take_back };
            match values.change(seen, caller.actor(), &reason, &setting.text()) {
                Ok(value) => Ok(json_response(
                    200,
                    setting_json(value.seen, setting, Some(&value)),
                )),
                Err(why) if why.kind() == std::io::ErrorKind::AlreadyExists => Ok(error_response(
                    409,
                    "The stopping rule has changed. Look again",
                )),
                Err(why) if why.kind() == std::io::ErrorKind::InvalidInput => Ok(error_response(
                    422,
                    "The stopping rule or its reason isn't valid",
                )),
                Err(why) => Ok(error_response(
                    500,
                    &format!("The stopping rule can't be saved: {why}"),
                )),
            }
        }
        _ => Ok(error_response(405, "Method not allowed")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn starts(bad: u64, all: u64, phones: u64) -> Starts {
        Starts {
            bad,
            all,
            phones: Some(phones),
        }
    }

    #[test]
    fn there_is_one_way_to_write_a_guard() {
        assert_eq!(read_guard("on"), Ok(Some(USUAL)));
        assert_eq!(read_guard("off"), Ok(None));
        let some = read_guard("5%  3x from 1000").unwrap().unwrap();
        assert_eq!(some.to_string(), "5% 3x from 1000");
        assert_eq!(read_guard(&some.to_string()), Ok(Some(some)));
        for wrong in [
            "",
            "on off",
            "2%",
            "2 2x from 200",
            "0% 2x from 200",
            "101% 2x from 200",
            "2% 0x from 200",
            "2% 2x from 9",
            "+2% 2x from 200",
            "2% 2x from 1000001",
            "2% 2x from -5",
            "2% 2x until 200",
        ] {
            assert!(read_guard(wrong).is_err(), "{wrong}");
        }
    }

    #[test]
    fn only_a_worse_release_that_many_use_is_bad() {
        let before = starts(10, 5000, 9);
        let bad = |is: Starts, age| USUAL.is_bad(&is, &before, age);
        assert!(!bad(starts(4, 200, 9), DAY), "too few phones could say so");
        assert!(bad(starts(8, 400, 8), DAY));
        assert!(!bad(starts(8, 401, 8), DAY));
        assert!(!bad(starts(150, 199, 90), DAY));
        // One phone that starts it again and again.
        assert!(!bad(starts(50, 250, 1), DAY));
        // As bad as it always was.
        assert!(!USUAL.is_bad(&starts(8, 400, 8), &starts(60, 5000, 50), DAY));
        assert!(USUAL.is_bad(&starts(10, 400, 8), &starts(60, 5000, 50), DAY));
        // Nothing before it to compare with.
        assert!(USUAL.is_bad(&starts(8, 400, 8), &starts(100, 199, 50), DAY));
        // Without ids.
        let no_ids = |bad| Starts {
            bad,
            all: 200,
            phones: None,
        };
        assert!(bad(no_ids(5), DAY) && !bad(no_ids(4), DAY));
    }

    #[test]
    fn a_good_start_counts_for_more_on_the_first_day() {
        let none = Starts::default();
        let bad = |is: Starts, age| USUAL.is_bad(&is, &none, age);
        // After 6 hours, 392 good starts stand for 1,568.
        assert!(!bad(starts(8, 400, 8), DAY / 4));
        assert!(bad(starts(32, 400, 30), DAY / 4));
        // When it can't start at all, there are no good ones.
        assert!(bad(starts(200, 200, 60), 0));
        assert!(!bad(starts(40, 400, 30), 60));
    }

    #[test]
    fn settings_round_trip_while_off_keeps_its_other_value() {
        for setting in [
            Setting::default(),
            Setting {
                rule: Some(USUAL),
                take_back: false,
            },
            Setting {
                rule: read_guard("5% 3x from 1000").unwrap(),
                take_back: true,
            },
            Setting {
                rule: None,
                take_back: true,
            },
        ] {
            assert_eq!(Setting::decode(&setting.text()), Some(setting));
        }
        assert_eq!(Setting::decode("rule on\ntake_back maybe"), None);
        assert_eq!(Setting::decode("rule bad"), None);
    }

    #[test]
    fn a_failed_change_is_logged_once_until_it_changes_or_is_cleared() {
        let logged = Logged::default();
        let line = "stop_bad: in.example, main: the store failed".to_string();
        assert!(logged.once("in.example", "main", line.clone()));
        assert!(!logged.once("in.example", "main", line.clone()));
        assert!(logged.once(
            "in.example",
            "main",
            "stop_bad: in.example, main: another failure".into()
        ));
        logged.clear("in.example", "main");
        assert!(logged.once("in.example", "main", line));
    }
}
