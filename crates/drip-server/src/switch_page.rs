//! The switches page shares the channel forms' login, preview and confirmation.
use super::*;
use crate::switches::{Action, Edit, Switches, fits, shown};
use drip_code::exports::Constant;

impl Server {
    pub(super) fn switches_page(
        &self,
        here: &Here,
        app: &str,
        skip: usize,
    ) -> Result<String, Stop> {
        let book = self.keeper.book(app)?;
        let switches = &book.state.switches;
        let asks = Asks {
            here,
            app,
            seen: book.count(),
        };
        let names = switches.names();
        if skip > names.len() {
            return Err(404.into());
        }
        Ok(whole("Switches", Some(here), |out| {
            put!(out;"<p><a href=\"/dashboard/" (app) "\">" (app) "</a></p><h1>Switches</h1>\n");
            if names.is_empty() {
                out.html("<p>No release declares a switch.</p>");
                return;
            }
            out.html("<p>All channels share these settings. Anyone can read the values. Outside the share or rule each release uses its own default.</p>\n");
            for name in names.iter().skip(skip).take(MANY) {
                card(out, &asks, switches, name);
            }
            if skip > 0 {
                put!(out;"<a href=\"/dashboard/" (app) "/switches/" (skip.saturating_sub(MANY)) "\">Previous switches</a> ");
            }
            if names.len() - skip > MANY {
                put!(out;"<a href=\"/dashboard/" (app) "/switches/" (skip+MANY) "\">More switches</a>");
            }
        }))
    }
}

fn value_field(out: &mut Page, default: &Constant, value: &Constant) {
    put!(out;"<label>Value");
    let choices: Vec<&str> = match default {
        Constant::Bool(_) => vec!["on", "off"],
        Constant::Choice { cases, .. } => cases.iter().map(String::as_str).collect(),
        _ => vec![],
    };
    match value {
        Constant::Text(s) => {
            put!(out;"<textarea name=\"value\" rows=\"2\" maxlength=\"1024\">\n" (s) "</textarea>")
        }
        Constant::Int(_) | Constant::Num(_) => {
            put!(out;"<input name=\"value\" value=\"" (shown(value)) "\" required>")
        }
        _ => {
            out.html("<select name=\"value\">");
            let selected = shown(value);
            for case in choices {
                if selected.trim_start_matches('.') == case {
                    put!(out;"<option selected>" (case) "</option>");
                } else {
                    put!(out;"<option>" (case) "</option>");
                }
            }
            out.html("</select>");
        }
    }
    out.html("</label>\n");
}

fn card(out: &mut Page, asks: &Asks, s: &Switches, name: &str) {
    let live = s.live(name);
    let field =
        |out: &mut Page| put!(out;"<input type=\"hidden\" name=\"switch\" value=\"" (name) "\">");
    put!(out;"<div class=\"card\"><h2>" (name) "</h2><p>" (s.status(name,None)) "</p>\n");
    if let Some(v) = live {
        bar(out, v.plan.shares.now);
    }
    put!(out;"<p class=\"lines soft\">" (s.details(name)) "</p>\n");
    match s.latest(name) {
        Err(_) if live.is_some() => {
            out.html("<p class=\"bad\">You can still clear the old value.</p>")
        }
        Err(_) => {}
        Ok(export) => {
            let current = live.filter(|v| fits(&export.value, &v.value));
            asks.form(out, "switch-set", |out| {
                field(out);
                value_field(
                    out,
                    &export.value,
                    current.map_or(&export.value, |v| &v.value),
                );
                let shares = current.map_or_else(Shares::all, |v| v.plan.shares.clone());
                share_field(out, &shares.to_string());
                rule_field(
                    out,
                    &current.map(|v| v.plan.rule.to_string()).unwrap_or_default(),
                );
                at_field(out);
                steps_field(
                    out,
                    &current
                        .and_then(|v| v.plan.hours)
                        .map(|h| h.to_string())
                        .unwrap_or_default(),
                );
                out.html("<button class=\"main\">Review change</button>");
            });
            if let Some(v) = current {
                if let Some(step) = v.plan.shares.then.first() {
                    asks.form(out, "switch-next", |out| {
                        field(out);
                        put!(out;"<button>Go on to " (step.share) "% now</button>");
                    });
                }
                if v.plan.shares.now < 100 || !v.plan.rule.is_empty() {
                    asks.form(out, "switch-all", |out| {
                        field(out);
                        out.html("<button>Give it to all phones</button>");
                    });
                }
            }
        }
    }
    if let Some(setting) = s.values.get(name) {
        out.html("<div class=\"row\">");
        if setting.waiting.is_some() {
            asks.form(out, "switch-cancel", |out| {
                field(out);
                out.html("<button>Take back the waiting change</button>");
            });
        }
        asks.form(out, "switch-stop", |out| {
            field(out);
            put!(out;"<button class=\"stop\">Stop " (name) "</button>");
        });
        out.html("</div>");
    }
    out.html("</div>\n");
}

pub(super) fn wanted(s: &Switches, what: &str, form: &Form) -> Result<(String, Change), Stop> {
    let name = form.get("switch").ok_or(400)?;
    let field = |k: &str| form.get(k).map(|it| it.trim());
    let action = match what {
        "stop" => Action::Stop,
        "cancel" => Action::Cancel,
        "next" | "all" | "set" => {
            let next;
            let value;
            let edit = match what {
                "next" => {
                    let shares = &s.live(name).ok_or(422)?.plan.shares;
                    let (first, then) = shares.then.split_first().ok_or(422)?;
                    next = Shares {
                        now: first.share,
                        then: then.to_vec(),
                    }
                    .to_string();
                    Edit {
                        share: Some(&next),
                        ..Edit::default()
                    }
                }
                "all" => Edit {
                    share: Some("100"),
                    rule: Some("all"),
                    steps: Some("any"),
                    ..Edit::default()
                },
                _ => {
                    // Browsers turn every line end in a textarea into CRLF. Keep other spaces.
                    value = form.get("value").ok_or(400)?.replace("\r\n", "\n");
                    Edit {
                        value: Some(&value),
                        share: Some(field("share").ok_or(400)?),
                        rule: field("rule"),
                        steps: field("steps"),
                        at: field("at").filter(|t| !t.is_empty()),
                    }
                }
            };
            let change = s
                .edit(name, edit, &LocalZone::utc(), 0)
                .map_err(|why| Stop(422, why))?;
            return Ok((name.clone(), change));
        }
        _ => return Err(400.into()),
    };
    Ok((name.clone(), Change::Switch(name.clone(), action)))
}
