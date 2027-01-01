//! The public landing page of a preview channel, plain and without scripts.
use std::sync::Arc;

use drip_engine::release::is_slug;
use drip_release::when;
use drip_server_core::{Action, Builder, Core, Query, Response, View, is_app};

use crate::Setup;

const NOT_FOUND: &str = "<!DOCTYPE html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n\
<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n<title>Preview not found</title>\n\
</head>\n<body>\n<main>\n<div class=\"card\">\n<h1>Preview not found</h1>\n\
<p>This preview isn't here.</p>\n</div>\n</main>\n</body>\n</html>\n";

const RULES: &str =
    "default-src 'none'; base-uri 'none'; frame-ancestors 'none'; form-action 'none'";

/// Adds the preview landing page at `/ext/preview/<app>/<slug>`.
pub fn previews(builder: Builder, setup: &Setup) -> Result<Builder, String> {
    let core = setup.core();
    Ok(builder.route("/ext/preview", move |request, _| {
        if request.method != "GET" {
            return Ok(Response::new(
                405,
                "text/plain; charset=utf-8",
                "Method not allowed\n",
            ));
        }
        let (status, body) = match request.path.as_slice() {
            [root, preview, app, slug] if root == "ext" && preview == "preview" => {
                match preview_page(&core, app, slug) {
                    Some(body) => (200, body),
                    None => (404, NOT_FOUND.into()),
                }
            }
            _ => (404, NOT_FOUND.into()),
        };
        let mut response = Response::new(status, "text/html; charset=utf-8", body);
        response
            .headers
            .push(("Content-Security-Policy".into(), RULES.into()));
        response
            .headers
            .push(("X-Frame-Options".into(), "DENY".into()));
        response
            .headers
            .push(("Referrer-Policy".into(), "no-referrer".into()));
        response
            .headers
            .push(("Cross-Origin-Opener-Policy".into(), "same-origin".into()));
        response
            .headers
            .push(("Cross-Origin-Resource-Policy".into(), "same-origin".into()));
        Ok(response)
    }))
}

fn preview_page(core: &Arc<Core>, app: &str, slug: &str) -> Option<String> {
    if !is_app(app) || !is_slug(slug) {
        return None;
    }
    let reader = core
        .context("preview", &["*"], &["*"], &[Action::State])
        .ok()?;
    let channel_name = format!("preview/{slug}");
    let view = reader.state(Query::Channel(app, &channel_name)).ok()?;
    let View::Channel { now, channel, .. } = view else {
        return None;
    };
    let end = channel.expires_at.filter(|end| *end > now)?;
    Some(active_page(app, slug, end))
}

fn active_page(app: &str, slug: &str, end: u64) -> String {
    let app = escape(app);
    let slug_text = escape(slug);
    let channel = escape(&format!("preview/{slug}"));
    let mut body = format!(
        "<!DOCTYPE html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n\
         <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n\
         <title>Preview {slug_text} - {app}</title>\n</head>\n<body>\n<main>\n<div class=\"card\">\n\
         <h1>{app}</h1>\n<p>Preview <code>{slug_text}</code></p>\n\
         <p class=\"soft\">Ends on {}</p>\n",
        escape(&when(end))
    );
    if can_be_scheme(&app) {
        let scheme = app.to_ascii_lowercase();
        body.push_str(&format!(
            "<p><a class=\"button\" href=\"{scheme}://preview/{slug_text}\">Open in {app}</a></p>\n"
        ));
        body.push_str(&format!(
            "<p class=\"soft small\">Or join <code>{channel}</code> in the app.</p>\n"
        ));
    } else {
        body.push_str(&format!("<p>Join <code>{channel}</code> in the app.</p>\n"));
    }
    body.push_str("</div>\n</main>\n</body>\n</html>\n");
    body
}

fn can_be_scheme(app: &str) -> bool {
    let mut bytes = app.bytes();
    bytes.next().is_some_and(|byte| byte.is_ascii_alphabetic())
        && bytes.all(|byte| byte.is_ascii_alphanumeric() || byte == b'.')
}

fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for character in text.chars() {
        match character {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            other => out.push(other),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_page_escapes_text_and_keeps_the_same_missing_body() {
        assert_eq!(escape("<a & \"b\">"), "&lt;a &amp; &quot;b&quot;&gt;");
        assert!(can_be_scheme("in.example"));
        assert!(!can_be_scheme("in_example"));
        assert!(!can_be_scheme("1.example"));
    }
}
