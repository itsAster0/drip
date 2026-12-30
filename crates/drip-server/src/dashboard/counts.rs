//! The exact numbers and the bug commands are in the tables. The picture can be skipped.
use super::*;
use crate::counts::report::{NOTE, Period, Report, grouped};
use std::collections::BTreeSet;

/// Number of individual release bands in the 14-day stacked chart before grouping the rest as "older".
const BANDS: usize = 5;

impl Server {
    pub(super) fn counts_page(&self, here: &Here, app: &str) -> Result<String, Stop> {
        let report = self.count_report(app)?;
        Ok(whole(&format!("Counts for {app}"), Some(here), |out| {
            put!(out; "<h1>Counts for <a href=\"/dashboard/" (app) "\">" (app) "</a></h1>");
            for warning in report.warnings() {
                put!(out;"<p class=\"bad\"><strong>" (warning) "</strong></p>");
            }
            if report.days.is_empty() {
                out.html("<p>No counts yet.</p>");
            } else {
                releases(out, &report);
                releases_by_day(out, &report);
                periods(out, "Days", &report.days);
                periods(out, "Months", &report.months);
            }
            put!(out;"<p class=\"soft\">" (NOTE) "</p>");
        }))
    }
}

fn releases(out: &mut Page, report: &Report) {
    out.html("<h2>Releases</h2><div class=\"counts card\"><table><caption>Newest first, across all channels</caption>\
        <thead><tr><th scope=\"col\">Release</th><th scope=\"col\">Phones</th><th scope=\"col\">Starts and outcomes</th><th scope=\"col\">Memory</th></tr></thead><tbody>");
    for (r, cells, bugs) in report.rows() {
        let phones = report.release_phones(r);
        put!(out;"<tr><th scope=\"row\">" (r) "</th><td>" (phones.label()));
        if phones.total > 0 {
            bar(out, phones.share);
        }
        put!(out;"</td><td>" (&cells[0]) "<br>" (&cells[1]) "<br><small>" (&cells[4])
             "</small></td><td>" (&cells[2]) "<br><small>" (&cells[3]) "</small></td></tr>");
        if !bugs.is_empty() || cells.len() > 5 {
            put!(out;"<tr><td colspan=\"4\"><details><summary>Bug places in release " (r) "</summary>");
            for (command, count) in bugs {
                put!(out;"<p>" (count) " starts</p><pre>" (command) "</pre>");
            }
            if let Some(other) = cells.get(5) {
                put!(out;"<p>" (other) "</p>");
            }
            out.html("</details></td></tr>");
        }
    }
    out.html("</tbody></table></div>");
}

fn releases_by_day(out: &mut Page, report: &Report) {
    let by_day = report.day_releases();
    if by_day.is_empty() {
        return;
    }
    let mut seen: BTreeSet<u64> = BTreeSet::new();
    for counts in by_day.values() {
        seen.extend(counts.keys().copied());
    }
    let newest_first: Vec<u64> = seen.into_iter().rev().collect();
    let shown: Vec<u64> = newest_first.iter().copied().take(BANDS).collect();
    let has_older = newest_first.len() > BANDS;

    out.html(
        "<h2>Releases by day (last 14 days)</h2><section class=\"counts card\">\
        <p>Reporting phones per release each UTC day, oldest first. \
        A phone that updates during a day counts in both releases for that day.</p><ul class=\"legend\">",
    );
    for (slot, release) in shown.iter().enumerate() {
        put!(out; "<li><span class=\"swatch " (band_class(slot)) "\" aria-hidden=\"true\"></span>Release " (release) "</li>");
    }
    if has_older {
        out.html("<li><span class=\"swatch seg5\" aria-hidden=\"true\"></span>Older releases</li>");
    }
    out.html("</ul>");

    let peak = by_day
        .values()
        .map(|counts| counts.values().copied().fold(0u64, u64::saturating_add))
        .max()
        .unwrap_or(0)
        .max(1);
    let width = by_day.len() * 10;
    put!(out; "<svg class=\"stack\" aria-hidden=\"true\" viewBox=\"0 0 " (width) " 100\" preserveAspectRatio=\"none\">");
    for (day_index, counts) in by_day.values().enumerate() {
        let mut stacked_y = 100.0;
        let x = day_index * 10 + 1;
        // Draw oldest at the bottom and newest at the top.
        if has_older {
            let older_total: u64 = counts
                .iter()
                .filter(|(r, _)| !shown.contains(r))
                .map(|(_, count)| *count)
                .fold(0, u64::saturating_add);
            if older_total > 0 {
                let height = 100.0 * older_total as f64 / peak as f64;
                stacked_y -= height;
                put!(out; "<rect class=\"seg5\" x=\"" (x) "\" y=\"" (stacked_y) "\" width=\"8\" height=\"" (height) "\"/>");
            }
        }
        for (slot, release) in shown.iter().enumerate().rev() {
            let count = counts.get(release).copied().unwrap_or(0);
            if count > 0 {
                let height = 100.0 * count as f64 / peak as f64;
                stacked_y -= height;
                put!(out; "<rect class=\"" (band_class(slot)) "\" x=\"" (x) "\" y=\"" (stacked_y) "\" width=\"8\" height=\"" (height) "\"/>");
            }
        }
    }
    out.html(
        "</svg><table><caption>Last 14 reported UTC days, newest first</caption><thead><tr>\
        <th scope=\"col\">Day</th><th scope=\"col\">Phones by release</th></tr></thead><tbody>",
    );
    for (date, counts) in by_day.iter().rev() {
        put!(out; "<tr><th scope=\"row\">" (date) "</th><td>");
        for (index, (release, count)) in counts.iter().rev().enumerate() {
            if index > 0 {
                out.html(" &middot; ");
            }
            put!(out; "Release " (release) ": " (grouped(*count)));
        }
        out.html("</td></tr>");
    }
    out.html("</tbody></table></section>");
}

fn band_class(slot: usize) -> &'static str {
    match slot {
        0 => "seg0",
        1 => "seg1",
        2 => "seg2",
        3 => "seg3",
        4 => "seg4",
        _ => "seg5",
    }
}

fn periods(out: &mut Page, title: &str, periods: &BTreeMap<String, Period>) {
    put!(out;"<h2>" (title) "</h2><section class=\"counts card\"><p>Starts and phones, oldest first</p>");
    let peak = periods
        .values()
        .map(|p| p.starts.max(p.phones()))
        .max()
        .unwrap_or(0)
        .max(1);
    let width = periods.len() * 10;
    put!(out;"<svg class=\"bars\" aria-hidden=\"true\" viewBox=\"0 0 " (width) " 100\" preserveAspectRatio=\"none\">");
    for (i, p) in periods.values().enumerate() {
        for (offset, n) in [(1, p.starts), (5, p.phones())] {
            let height = 100.0 * n as f64 / peak as f64;
            put!(out;"<rect x=\"" (i*10+offset) "\" y=\"" (100.0-height) "\" width=\"4\" height=\"" (height) "\"/>");
        }
    }
    out.html("</svg><table><caption>Reported periods in UTC, newest first</caption><thead><tr>\
        <th scope=\"col\">Period</th><th scope=\"col\">Starts</th><th scope=\"col\">Phones</th></tr></thead><tbody>");
    for (date, p) in periods.iter().rev() {
        put!(out;"<tr><th scope=\"row\">" (date) "</th><td>" (p.starts) "</td><td>" (p.label()) "</td></tr>");
    }
    out.html("</tbody></table></section>");
}
