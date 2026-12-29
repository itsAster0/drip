//! `drip guide`: the pages of `docs/guide`, built into the command so that they match it and need no network.

const GUIDE: &str = include_str!("../../../docs/guide/guide.md");

/// It has a bit of everything, so any other page says more about a word.
const HABITS: &str = "habits";

/// Name, what it is about, and the page.
pub const TOPICS: [(&str, &str, &str); 25] = [
    (
        HABITS,
        "What people write from other languages, and what to write here",
        include_str!("../../../docs/guide/habits.md"),
    ),
    (
        "types",
        "Records, enums, lists, numbers and text",
        include_str!("../../../docs/guide/types.md"),
    ),
    (
        "errors",
        "What may be missing, what may fail, and kinds of errors",
        include_str!("../../../docs/guide/errors.md"),
    ),
    (
        "sources",
        "Data that is fetched, kept and fetched again",
        include_str!("../../../docs/guide/sources.md"),
    ),
    (
        "connections",
        "Data that a server sends by itself",
        include_str!("../../../docs/guide/connections.md"),
    ),
    (
        "sockets",
        "Web sockets over wss:// and when to use http, lines or sockets",
        include_str!("../../../docs/guide/sockets.md"),
    ),
    (
        "uploads",
        "Choosing photos or files and streaming them to a server",
        include_str!("../../../docs/guide/uploads.md"),
    ),
    (
        "state",
        "State, saved values, scopes and events",
        include_str!("../../../docs/guide/state.md"),
    ),
    (
        "workers",
        "Pure work on background threads",
        include_str!("../../../docs/guide/workers.md"),
    ),
    (
        "slow",
        "When a script holds up the screen, and the ways out",
        include_str!("../../../docs/guide/slow.md"),
    ),
    (
        "screens",
        "Screens, views and the built-in parts",
        include_str!("../../../docs/guide/screens.md"),
    ),
    (
        "looks",
        "Looks and themes",
        include_str!("../../../docs/guide/looks.md"),
    ),
    (
        "plugins",
        "Effects from plugins, permissions and native code",
        include_str!("../../../docs/guide/plugins.md"),
    ),
    (
        "phone",
        "Clipboard, network, battery, other apps and files",
        include_str!("../../../docs/guide/phone.md"),
    ),
    (
        "camera",
        "Live camera preview, QR/barcode scanning, torch and photos",
        include_str!("../../../docs/guide/camera.md"),
    ),
    (
        "web",
        "Websites in the app: look, scripts, messages, cookies and files",
        include_str!("../../../docs/guide/web.md"),
    ),
    (
        "sound",
        "Longer sound from files and the web, also without the app",
        include_str!("../../../docs/guide/sound.md"),
    ),
    (
        "extend",
        "What a plugin can add, and how to write one",
        include_str!("../../../docs/guide/extend.md"),
    ),
    (
        "settings",
        "App limits, plugin settings and build-time environment values",
        include_str!("../../../docs/guide/settings.md"),
    ),
    (
        "tests",
        "Tests and their answers",
        include_str!("../../../docs/guide/tests.md"),
    ),
    (
        "sim",
        "Searching for bad timing and order bugs",
        include_str!("../../../docs/guide/sim.md"),
    ),
    (
        "release",
        "New releases, and what people have saved",
        include_str!("../../../docs/guide/release.md"),
    ),
    (
        "switches",
        "Changing a value without a release",
        include_str!("../../../docs/guide/switches.md"),
    ),
    (
        "channels",
        "Letting people try new versions",
        include_str!("../../../docs/guide/channels.md"),
    ),
    (
        "counts",
        "Counting phones, starts, bugs and crashes",
        include_str!("../../../docs/guide/counts.md"),
    ),
];

/// The page for a topic, or the whole language without one. An unknown topic is an error that names the closest one.
pub fn page(topic: Option<&str>) -> Result<String, String> {
    let Some(topic) = topic else {
        return Ok(format!("{GUIDE}\n## More\n\n{}", topics()));
    };
    if let Some((_, _, page)) = TOPICS.iter().find(|(name, _, _)| *name == topic) {
        return Ok(page.to_string());
    }
    let closest = TOPICS
        .map(|(name, _, _)| name)
        .into_iter()
        .min_by_key(|name| distance(topic, name))
        .unwrap_or_default();
    if distance(topic, closest) > 1
        && let Some(found) = find(topic)
    {
        return Ok(found);
    }
    Err(format!(
        "There is no topic `{topic}`. The closest is `drip guide {closest}`\n\n{}",
        topics()
    ))
}

/// So many places say enough about a word.
const PLACES: usize = 8;

/// Where the guide has this word: the lines that say something of it, those of the page with the most first. Nothing when no page has it.
pub fn find(word: &str) -> Option<String> {
    let mut pages: Vec<(&str, usize, Vec<String>)> = TOPICS
        .iter()
        .map(|&(name, _, page)| (name, page))
        .chain([("", GUIDE)])
        .map(|(name, page)| (name, count(page, word), parts(page, word)))
        .filter(|(_, count, _)| *count > 0)
        .collect();
    pages.sort_by_key(|(name, count, _)| (*name == HABITS, std::cmp::Reverse(*count)));
    if pages.is_empty() {
        return None;
    }
    let mut out = format!("The guide has `{word}` here:\n");
    let mut left = PLACES;
    for (name, _, parts) in pages {
        // Every page gets a place before one has all of them.
        let shown = parts.len().min(3).min(left);
        left -= shown;
        if shown == 0 && !parts.is_empty() {
            continue;
        }
        let gap = if name.is_empty() { "" } else { " " };
        out += &format!("\ndrip guide{gap}{name}\n");
        if parts.is_empty() {
            out += "  only in an example\n";
        }
        for part in &parts[..shown] {
            out += &format!("  {part}\n");
        }
    }
    Some(out)
}

/// The topic for what the language has under a name. `view` says that it's one.
pub fn topic_of(name: &str, view: bool) -> Option<&'static str> {
    let topic = match name {
        "Text" | "Num" | "List" | "Map" | "Zone" | "NumberStyle" | "DateStyle" | "Random" => {
            "types"
        }
        "Color" | "Rgb" | "Space" | "Corner" | "Font" | "Size" | "Shadow" | "Align" | "Justify"
        | "Motion" | "Transition" | "Moving" | "Track" | "Along" | "Theme" | "Look" | "Whens"
        | "spring" | "steps" | "over" => "looks",
        "go" | "open" | "ask" | "toast" | "press_long" | "press_back" | "drag" | "Drag"
        | "slip" | "Slip" | "scrolled" | "Scrolled" | "Role" | "Keyboard" | "ImageFit" => "screens",
        "Source" | "Change" => "sources",
        "Error" => "errors",
        "App" | "Event" | "change" | "every" => "state",
        "earlier" | "older" | "Updates" | "Update" | "UpdateWeight" | "UpdateSetup" => "release",
        "Sim" => "sim",
        _ if view => "screens",
        _ => {
            let all = TOPICS.iter().filter(|(topic, _, _)| *topic != HABITS);
            return all
                .map(|(topic, _, page)| (words(page).filter(|it| *it == name).count(), *topic))
                .filter(|(count, _)| *count > 0)
                .max_by_key(|(count, _)| *count)
                .map(|(_, topic)| topic);
        }
    };
    Some(topic)
}

fn has(text: &str, word: &str) -> bool {
    count(text, word) > 0
}

/// How often a text has a word, also with an `s` at the end or without it.
fn count(text: &str, word: &str) -> usize {
    let plain = |it: &str| {
        let it = it.to_lowercase();
        it.strip_suffix('s').map(String::from).unwrap_or(it)
    };
    let word = plain(word);
    words(text).filter(|it| plain(it) == word).count()
}

fn words(text: &str) -> impl Iterator<Item = &str> {
    let all = text.split(|c: char| !c.is_alphanumeric() && c != '_');
    all.filter(|it| !it.is_empty())
}

/// The points, rows and paragraphs of a page with this word, each on one line, without the examples.
fn parts(page: &str, word: &str) -> Vec<String> {
    let mut parts: Vec<String> = vec![];
    let (mut code, mut new) = (false, true);
    for line in page.lines() {
        if line.starts_with("```") {
            code = !code;
        }
        let numbered = line
            .split_once(". ")
            .is_some_and(|it| it.0.parse::<u8>().is_ok());
        new |= line.starts_with(['-', '|', '#']) || numbered;
        if code || line.is_empty() || line.starts_with("```") {
            new = true;
        } else if new {
            parts.push(line.into());
            new = false;
        } else if let Some(last) = parts.last_mut() {
            *last += &format!(" {}", line.trim());
        }
    }
    parts.retain(|part| !part.starts_with('#') && has(part, word));
    parts
}

fn topics() -> String {
    TOPICS
        .iter()
        .map(|(name, about, _)| format!("drip guide {name:<8}  {about}\n"))
        .collect()
}

/// How many letters have to be added, left out or changed to turn one word into the other.
pub fn distance(from: &str, to: &str) -> usize {
    let to: Vec<char> = to.chars().collect();
    let mut row: Vec<usize> = (0..=to.len()).collect();
    for letter in from.to_lowercase().chars() {
        let mut corner = row[0];
        row[0] += 1;
        for (at, other) in to.iter().enumerate() {
            let changed = corner + usize::from(letter != *other);
            corner = row[at + 1];
            row[at + 1] = changed.min(corner + 1).min(row[at] + 1);
        }
    }
    row[to.len()]
}
