//! The exact numbers and the bug commands are in the tables. The picture can be skipped.
use super::*;
use crate::counts::report::{NOTE, Period, Report};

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
                periods(out, "Days", &report.days);
                periods(out, "Months", &report.months);
            }
            put!(out;"<p class=\"soft\">" (NOTE) "</p>");
        }))
    }
}

fn releases(out: &mut Page, report: &Report) {
    out.html("<h2>Releases</h2><div class=\"counts card\"><table><caption>Newest first, across all channels</caption>\
        <thead><tr><th scope=\"col\">Release</th><th scope=\"col\">Starts and outcomes</th><th scope=\"col\">Memory</th></tr></thead><tbody>");
    for (r, cells, bugs) in report.rows() {
        put!(out;"<tr><th scope=\"row\">" (r) "</th><td>" (&cells[0]) "<br>" (&cells[1]) "<br><small>" (&cells[4])
             "</small></td><td>" (&cells[2]) "<br><small>" (&cells[3]) "</small></td></tr>");
        if !bugs.is_empty() || cells.len() > 5 {
            put!(out;"<tr><td colspan=\"3\"><details><summary>Bug places in release " (r) "</summary>");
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

fn periods(out: &mut Page, title: &str, periods: &BTreeMap<String, Period>) {
    put!(out;"<h2>" (title) "</h2><section class=\"counts card\"><p>Starts and phones, oldest first</p>");
    let peak = periods
        .values()
        .map(|p| p.starts.max(p.phones()))
        .max()
        .unwrap_or(0)
        .max(1);
    let width = periods.len() * 10;
    put!(out;"<svg aria-hidden=\"true\" viewBox=\"0 0 " (width) " 100\" preserveAspectRatio=\"none\">");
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
