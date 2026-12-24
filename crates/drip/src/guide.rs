//! `drip guide`: the pages of `docs/guide`, built into the command so that they match it and need no network.

const GUIDE: &str = include_str!("../../../docs/guide/guide.md");

/// Name, what it is about, and the page.
const TOPICS: [(&str, &str, &str); 10] = [
    (
        "habits",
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
        "state",
        "State, saved values, scopes and events",
        include_str!("../../../docs/guide/state.md"),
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
        "Effects, permissions and what a plugin can add",
        include_str!("../../../docs/guide/plugins.md"),
    ),
    (
        "tests",
        "Tests and their answers",
        include_str!("../../../docs/guide/tests.md"),
    ),
    (
        "release",
        "New releases, and what people have saved",
        include_str!("../../../docs/guide/release.md"),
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
    Err(format!(
        "There is no topic `{topic}`. The closest is `drip guide {closest}`\n\n{}",
        topics()
    ))
}

fn topics() -> String {
    TOPICS
        .iter()
        .map(|(name, about, _)| format!("drip guide {name:<8}  {about}\n"))
        .collect()
}

/// How many letters have to be added, left out or changed to turn one word into the other.
fn distance(from: &str, to: &str) -> usize {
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
