//! Which web addresses an effect may reach. `needs Http("example.com")` at the top of a file counts for the calls in that file.
//!
//! The addresses are part of the effect's name in the module: `http.Http.get a.com *.b.com`. So calls from files with other
//! `needs` are different effects, and nothing else in a module or an interpreter has to know about it. An effect has them
//! exactly when it's declared with `(host: text)`, and then its first input is the address that the script asks for.

use crate::border::Value;

/// The name of an effect as the module has it. `hosts` are in order, and none is there twice.
pub fn with_hosts(effect: &str, hosts: &[&str]) -> String {
    [&[effect], hosts].concat().join(" ")
}

/// After the name of an effect that opens something for a block.
const BLOCK: &str = "{}";

/// Marks an effect whose addresses use `wss://` instead of `https://`. No host begins with `@`.
const WSS: &str = "@wss";

/// The name of an effect as the module has it, for one whose addresses use `wss://`.
pub fn with_wss(effect: &str, hosts: &[&str]) -> String {
    [&[effect, WSS], hosts].concat().join(" ")
}

/// Whether an effect expects `wss://` addresses rather than `https://`.
pub fn is_wss(name: &str) -> bool {
    name.strip_prefix(TELL)
        .unwrap_or(name)
        .split(' ')
        .skip(1)
        .any(|it| it == WSS)
}

/// The name of an effect that stays open after its answer, as in `Camera.open() { camera => .. }`.
pub fn with_block(effect: &str) -> String {
    format!("{effect} {BLOCK}")
}

/// Whether an answer to this effect opens something. The engine closes it, by cancelling the call.
pub fn has_block(name: &str) -> bool {
    name.split(' ').nth(1) == Some(BLOCK)
}

/// Before the name of an effect that nobody waits for. Native code does it.
pub const TELL: &str = "tell ";

/// Before the name of an effect that nobody waits for, when its work is done in Drip. A start has the same name.
pub const ANSWER: &str = "answer ";

/// Before the name of a `worker fn`'s effect and matching start. No space after it, so `without_hosts` and replays keep it whole.
pub const WORKER: &str = "worker:";

/// Before the event that `happen` sends. In an app it comes after [`TELL`]. No space after it, for the same reason.
pub const HAPPEN: &str = "happen:";

/// The internal effect by which a worker start hands its results back to its worker thread.
pub const WORKER_GAVE: &str = "worker.gave";

/// A slash can't be part of the file name of an app or plugin.
pub const LANGUAGE_ON: &str = "/language.on ";

/// The event of an effect that a start hears, as in `main.on 1 camera.Camera.code(text)` for an `on Camera.code`.
pub fn heard(start: &str) -> Option<&str> {
    let mut words = start.splitn(3, ' ');
    words.next().filter(|first| first.ends_with(".on"))?;
    words.nth(1)?.split('(').next()
}

pub fn is_for_a_plugin(name: &str) -> bool {
    name.starts_with(TELL) || name.starts_with(ANSWER)
}

/// Before the places in [`marks`]. No host begins with it.
const HIDDEN: &str = " ~";

/// Comes last in the name of an effect or a record and in what a state means, when something in its values is private: ` ~2,5` says that the
/// third and the sixth are, and ` ~` alone that something is in the records inside. Only a recording of what a user did looks at it, which is
/// in docs/replay.md.
pub fn marks(hides: &[bool]) -> String {
    let all = hides.iter().enumerate().filter(|it| *it.1);
    let all: Vec<String> = all.map(|it| it.0.to_string()).collect();
    format!("{HIDDEN}{}", all.join(","))
}

/// The same for the record of an `enum`, whose cases share their places: ` ~4:1` says that the second value is private in the case 4, which
/// the first value tells. `cases` has the places of each.
pub fn case_marks(cases: &[Vec<bool>]) -> String {
    let mut all = vec![];
    for (case, hides) in cases.iter().enumerate() {
        let own = hides.iter().enumerate().filter(|it| *it.1);
        all.extend(own.map(|(at, _)| format!("{case}:{at}")));
    }
    format!("{HIDDEN}{}", all.join(","))
}

/// Which values are private, as in [`marks`] and [`case_marks`].
#[derive(Clone, Default, PartialEq, Eq, Debug)]
pub struct Hides {
    always: Vec<bool>,
    /// A case and a place.
    cases: Vec<(i64, usize)>,
}

impl Hides {
    /// Everything, for values that nobody knows more about.
    pub fn all() -> Self {
        Hides {
            always: vec![true; MOST_VALUES],
            cases: vec![],
        }
    }

    /// Whether the one at this place is private. `first` is the first of them. When it doesn't say which case it is, it may be any.
    pub fn at(&self, at: usize, first: Option<&Value>) -> bool {
        let is_it = |case: i64| !matches!(first, Some(Value::Int(it)) if *it != case);
        self.always.get(at).copied().unwrap_or(false)
            || self.cases.iter().any(|it| it.1 == at && is_it(it.0))
    }

    pub fn any(&self) -> bool {
        self.always.contains(&true) || !self.cases.is_empty()
    }
}

/// The places after a name that has marks, and nothing for one where nothing is private. Marks that nobody can read hide everything.
pub fn hidden(name: &str) -> Option<Hides> {
    let marks = name.rsplit_once(HIDDEN)?.1;
    let mut all = Hides::default();
    for mark in marks.split(',').filter(|it| !it.is_empty()) {
        let (case, at) = match mark.split_once(':') {
            Some((case, at)) => (Some(case.parse()), at),
            None => (None, mark),
        };
        match (case, at.parse()) {
            (None, Ok(at)) if at < MOST_VALUES => {
                all.always.resize(all.always.len().max(at + 1), false);
                all.always[at] = true;
            }
            (Some(Ok(case)), Ok(at)) if at < MOST_VALUES => all.cases.push((case, at)),
            _ => return Some(Hides::all()),
        }
    }
    Some(all)
}

/// No record has more fields.
const MOST_VALUES: usize = 256;

/// The effect alone, and the hosts that it may reach. Nothing after it means that it has nothing to do with the web.
pub fn without_hosts(name: &str) -> (&str, Vec<&str>) {
    let mut parts = name.strip_prefix(TELL).unwrap_or(name).split(' ');
    let effect = parts.next().unwrap_or("");
    let hosts = parts.filter(|it| *it != BLOCK && *it != WSS && !it.starts_with('~'));
    (effect, hosts.collect())
}

/// The name for a plugin that may ask servers itself, such as one that follows where the first sends it: the effect and its hosts.
pub fn for_plugin(name: &str) -> String {
    let (effect, hosts) = without_hosts(name);
    with_hosts(effect, &hosts)
}

/// Has to come before a plugin hears of a call. Gives the name of the effect that the plugin knows, and makes the address in
/// `inputs` a whole one. An error means that the script gets `.Denied`.
pub fn allow<'a>(name: &'a str, inputs: &mut [Value]) -> Result<&'a str, &'static str> {
    let (effect, hosts) = without_hosts(name);
    if hosts.is_empty() {
        return Ok(effect);
    }
    let Some(Value::Text(url)) = inputs.first_mut() else {
        return Err("it has no address");
    };
    *url = whole_for(url, &hosts, is_wss(name))?;
    Ok(effect)
}

/// The whole address, when one of these hosts is in it. One that starts with `/` belongs to the only host.
#[cfg(test)]
fn whole(url: &str, hosts: &[&str]) -> Result<String, &'static str> {
    whole_for(url, hosts, false)
}

fn whole_for(url: &str, hosts: &[&str], wss: bool) -> Result<String, &'static str> {
    let prefix = if wss { "wss://" } else { "https://" };
    let (host, rest) = if url.starts_with('/') {
        match hosts {
            [host] if !host.starts_with('*') => (host.to_string(), url),
            _ => return Err("it doesn't say which of the hosts it's for"),
        }
    } else {
        let after = url.strip_prefix(prefix);
        let after = after.ok_or(if wss {
            "it doesn't start with `wss://` or `/`"
        } else {
            "it doesn't start with `https://` or `/`"
        })?;
        let end = after.find(['/', '?', '#']).unwrap_or(after.len());
        let (host, rest) = after.split_at(end);
        let host = host.to_ascii_lowercase();
        let host = host.strip_suffix(":443").unwrap_or(&host).to_string();
        // Also refuses `a.com@b.com` and `a.com\b.com`, which not every library reads in the same way.
        if host.starts_with('*') || is_host(&host).is_err() {
            return Err("its host can't be read");
        }
        (host, rest)
    };
    let fits = |allowed: &&str| match allowed.strip_prefix('*') {
        Some(end) => host.ends_with(end),
        None => host == *allowed,
    };
    if !hosts.iter().any(fits) {
        return Err("the file doesn't say that it needs this host");
    }
    let mut out = format!("{prefix}{host}");
    // A space or a letter such as `ä` can't be in an address, and a line break in one could become a line of its own.
    for byte in rest.bytes() {
        if byte.is_ascii_graphic() && byte != b'\\' {
            out.push(char::from(byte));
        } else {
            out += &format!("%{byte:02X}");
        }
    }
    Ok(out)
}

/// Whether `needs` can say this: `a.com`, `*.a.com` for everything that ends with `.a.com`, or `a.com:8443`. The error says what
/// is wrong with it.
pub fn is_host(host: &str) -> Result<(), &'static str> {
    if host.contains('/') {
        return Err("it takes only the host, without `https://` and without what follows");
    }
    let (names, port) = host.split_once(':').unwrap_or((host, "1"));
    let digits = port.bytes().all(|c| c.is_ascii_digit()) && !port.starts_with('0');
    if !digits || port.parse::<u16>().is_err() {
        return Err("the port isn't a number from 1 to 65535");
    }
    let names = names.strip_prefix("*.").unwrap_or(names);
    if host.starts_with('*') && !names.contains('.') {
        return Err("`*.` needs a name with a dot after it, such as `*.example.com`");
    }
    let good = |c| matches!(c, b'a'..=b'z' | b'0'..=b'9' | b'-');
    let name = |name: &str| !name.is_empty() && name.bytes().all(good);
    if names.len() > 200 || !names.split('.').all(name) {
        return Err("a host has only small letters without accents, digits, `-` and `.`");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_these_hosts_are_reached() {
        let one = ["a.com"];
        let all = ["*.b.com", "a.com", "c.com:8443"];
        let good = [
            (&one[..], "/", "https://a.com/"),
            (&one, "/x?q=1#top", "https://a.com/x?q=1#top"),
            // Still the same host, whatever a library makes of `//`.
            (&one, "//evil.com/x", "https://a.com//evil.com/x"),
            (
                &one,
                "/a b\u{e4}\r\n\\",
                "https://a.com/a%20b%C3%A4%0D%0A%5C",
            ),
            (&all, "https://a.com", "https://a.com"),
            (&all, "https://A.com:443/X", "https://a.com/X"),
            (&all, "https://a.com?x=@", "https://a.com?x=@"),
            (&all, "https://x.y.b.com/", "https://x.y.b.com/"),
            (&all, "https://c.com:8443/", "https://c.com:8443/"),
        ];
        for (hosts, url, want) in good {
            assert_eq!(whole(url, hosts).as_deref(), Ok(want), "{url}");
        }
        let bad = [
            "/x",
            "",
            "a.com",
            "http://a.com/",
            "HTTPS://a.com/",
            "https:/a.com",
            "https://",
            "https:///a.com",
            "https://evil.com/",
            "https://evil.com/a.com",
            "https://a.com.evil.com/",
            "https://evila.com/",
            "https://a.com@evil.com/",
            "https://a.com:x@evil.com/",
            "https://evil.com\\a.com/",
            "https://evil.com\\@a.com/",
            "https://a.com./",
            "https://a.com:80/",
            "https://a.com:/",
            "https://b.com/",
            "https://evilb.com/",
            "https://*.b.com/",
            "https://c.com/",
            "https://a.com\n.b.com/",
            "https://\u{430}.b.com/",
            " https://a.com/",
        ];
        for url in bad {
            assert!(whole(url, &all).is_err(), "{url:?}");
        }
    }

    #[test]
    fn a_name_says_what_is_private() {
        let name = with_hosts("http.Http.get", &["a.com"]) + &marks(&[false, true, false, true]);
        assert_eq!(name, "http.Http.get a.com ~1,3");
        assert_eq!(without_hosts(&name), ("http.Http.get", vec!["a.com"]));
        let places = |name: &str, first: i64| {
            let all = hidden(name).unwrap();
            let is_hidden = |at: &usize| all.at(*at, Some(&Value::Int(first)));
            (0..256).filter(is_hidden).collect::<Vec<_>>()
        };
        assert_eq!(places(&name, 0), [1, 3]);
        // Only in a record inside.
        assert_eq!(marks(&[false]), " ~");
        assert_eq!(hidden("main.now ~"), Some(Hides::default()));
        assert_eq!(hidden("http.Http.get a.com"), None);
        // In some cases of an `enum`.
        let way = case_marks(&[vec![], vec![false, false, true], vec![false, true, true]]);
        assert_eq!(way, " ~1:2,2:1,2:2");
        assert_eq!(places(&way, 0), []);
        assert_eq!(places(&way, 1), [2]);
        assert_eq!(places(&way, 2), [1, 2]);
        for unknown in [None, Some(&Value::Nil), Some(&Value::Text("1".into()))] {
            let all = hidden(&way).unwrap();
            assert!(!all.at(0, unknown) && all.at(1, unknown) && all.at(2, unknown));
        }
        for damaged in [
            "x ~1,a",
            "x ~-1",
            "x ~99999999999",
            "x ~256",
            "x ~1:a",
            "x ~a:1",
            "x ~1:256",
            "x ~1:2:3",
        ] {
            assert_eq!(hidden(damaged), Some(Hides::all()), "{damaged}");
        }
    }

    #[test]
    fn an_effect_brings_its_hosts_along() {
        let name = with_hosts("http.Http.get", &["*.b.com", "a.com"]);
        assert_eq!(name, "http.Http.get *.b.com a.com");
        let ask = |name: &str, url: &str| {
            let mut inputs = [Value::Text(url.into()), Value::Int(1)];
            let effect = allow(name, &mut inputs).map(str::to_string);
            (effect, inputs[0].clone())
        };
        let get = Ok("http.Http.get".to_string());
        let whole = Value::Text("https://a.com/x".into());
        assert_eq!(
            ask("http.Http.get a.com", "/x"),
            (get.clone(), whole.clone())
        );
        assert_eq!(ask(&name, "https://a.com/x"), (get, whole));
        assert!(ask(&name, "https://c.com/x").0.is_err());
        assert!(allow(&name, &mut []).is_err());
        // What has nothing to do with the web stays as it is.
        let plain = ask("clip.Clipboard.copy", "/x");
        assert_eq!(plain.1, Value::Text("/x".into()));
        assert_eq!(without_hosts("wait"), ("wait", vec![]));
        // A plugin in Kotlin hears of the hosts, and of nothing else that is in the name.
        let marked =
            with_hosts(&with_block("Socket.open"), &["*.b.com", "a.com"]) + &marks(&[true]);
        assert_eq!(for_plugin(&marked), "Socket.open *.b.com a.com");
        assert_eq!(for_plugin("clip.Clipboard.copy"), "clip.Clipboard.copy");
        let open = with_hosts(&with_block("Socket.open"), &["a.com"]);
        assert_eq!(without_hosts(&open), ("Socket.open", vec!["a.com"]));
        assert!(has_block(&open) && !has_block("Http.get a.com"));
        // `wss://` effects only allow `wss://` or `/`, and keep `has_block` and `for_plugin` intact.
        let wss = with_wss(&with_block("sockets.Sockets.open"), &["*.b.com", "a.com"])
            + &marks(&[false, true]);
        assert!(has_block(&wss) && is_wss(&wss) && !is_wss(&open));
        assert_eq!(
            without_hosts(&wss),
            ("sockets.Sockets.open", vec!["*.b.com", "a.com"])
        );
        assert_eq!(for_plugin(&wss), "sockets.Sockets.open *.b.com a.com");
        let single_wss = with_wss(&with_block("sockets.Sockets.open"), &["a.com"]);
        assert_eq!(
            ask(&single_wss, "/chat"),
            (
                Ok("sockets.Sockets.open".into()),
                Value::Text("wss://a.com/chat".into())
            )
        );
        assert_eq!(
            ask(&wss, "wss://A.com:443/chat?room=1"),
            (
                Ok("sockets.Sockets.open".into()),
                Value::Text("wss://a.com/chat?room=1".into())
            )
        );
        for bad in [
            "ws://a.com/chat",
            "https://a.com/chat",
            "http://a.com/chat",
            "wss://evil.com/chat",
        ] {
            assert!(ask(&wss, bad).0.is_err(), "{bad}");
        }
        assert!(ask(&name, "wss://a.com/x").0.is_err());
    }

    #[test]
    fn a_host_has_one_form() {
        let good = [
            "a.com",
            "*.a.com",
            "a-b.co.in",
            "localhost",
            "1.2.3.4",
            "a.com:8443",
        ];
        for host in good {
            assert_eq!(is_host(host), Ok(()), "{host}");
        }
        let bad = [
            "",
            "*",
            "*.",
            "*.com",
            "a.*.com",
            "*a.com",
            "A.com",
            "a..com",
            ".a.com",
            "a.com.",
            "a b.com",
            "a.com ",
            "https://a.com",
            "a.com/x",
            "a.com:",
            "a.com:0",
            "a.com:080",
            "a.com:65536",
            "a.com:x",
            "a.com:1:2",
            "a@b.com",
            "\u{430}.com",
        ];
        for host in bad {
            assert!(is_host(host).is_err(), "{host:?}");
        }
    }
}
