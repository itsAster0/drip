//! What the theme says, who says it, and which parts of the screen have it.

use super::{Look, Sight};
use crate::app::App;
use crate::json;
use crate::seen;
use drip_code::views::{named, number_of};
use drip_compiler::place;
use drip_compiler::typed::{self, DeclKind, From};
use drip_engine::layout::{Color, Content, Shown};
use drip_engine::live::Laid;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::OnceLock;

/// In this order.
const GROUPS: [&str; 5] = ["colors", "dark", "space", "corners", "fonts"];

/// Each name of each theme, with its group.
pub fn wanted(typed: &typed::App) -> BTreeSet<(String, String)> {
    let values = typed.decls.iter().filter_map(|it| match &it.kind {
        DeclKind::Theme { values, .. } => Some(values),
        _ => None,
    });
    values
        .flatten()
        .map(|it| (it.group.clone(), it.name.clone()))
        .collect()
}

/// Where a theme says something about a name: its file, and the bytes of the value there.
fn said(
    typed: &typed::App,
    theme: usize,
    group: &str,
    name: &str,
) -> Option<(usize, usize, usize)> {
    let decl = &typed.decls[theme];
    let DeclKind::Theme { values, .. } = &decl.kind else {
        return None;
    };
    let value = values
        .iter()
        .find(|it| it.group == group && it.name == name)?;
    let span = value.value.block.value.as_ref()?.span;
    Some((decl.file, span.start, span.end))
}

/// The declaration of the theme with this number. Nothing for one that the app made with `with(..)`.
fn theme_of(typed: &typed::App, number: i64) -> Option<usize> {
    let mut all = 0..typed.decls.len();
    all.find(|&id| {
        matches!(typed.decls[id].kind, DeclKind::Theme { .. })
            && number_of(&typed.path(id)) == number
    })
}

fn who_says(typed: &typed::App, theme: i64) -> &'static str {
    let from = theme_of(typed, theme).map(|id| typed.files[typed.decls[id].file].from);
    match from {
        None | Some(From::App) => "the app",
        Some(From::Plugin) => "a plugin",
        Some(From::Language) => "the language",
    }
}

/// Another value for a name of the app's themes, or else of a plugin's, as if somebody had written it there.
pub fn set(app: &mut App, name: &str, value: &str) -> Result<(), String> {
    let (typed, _) = app.check();
    let Some(typed) = typed else {
        return Err("`--set` needs an app without mistakes. `drip check` shows them".into());
    };
    let (group, short) = match name.split_once('.') {
        Some((group, name)) => (Some(group), name),
        None => (None, name),
    };
    let mut found: Vec<(From, String, (usize, usize, usize))> = vec![];
    for (id, decl) in typed.decls.iter().enumerate() {
        let from = typed.files[decl.file].from;
        for of in GROUPS {
            // A dark colour has to be named as one.
            if group.map_or(of == "dark", |group| group != of) {
                continue;
            }
            let said = said(&typed, id, of, short).filter(|_| from != From::Language);
            found.extend(said.map(|it| (from, of.to_string(), it)));
        }
    }
    if found.iter().any(|it| it.0 == From::App) {
        found.retain(|it| it.0 == From::App);
    }
    let groups: BTreeSet<&String> = found.iter().map(|it| &it.1).collect();
    if groups.len() > 1 {
        let all: Vec<String> = groups.iter().map(|it| format!("`{it}.{short}`")).collect();
        return Err(format!("Which one? There is {}", all.join(" and ")));
    }
    if found.is_empty() {
        let all = wanted(&typed);
        let all: Vec<&str> = all
            .iter()
            .map(|it| &*it.1)
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        return Err(format!(
            "No theme has the name `{name}`. There are {}",
            all.join(", ")
        ));
    }
    // From the end, so that the places of the others stay.
    found.sort_by_key(|it| std::cmp::Reverse(it.2));
    for (_, _, (file, start, end)) in found {
        app.files[file].text.replace_range(start..end, value);
    }
    app.made = OnceLock::new();
    Ok(())
}

struct Row {
    name: String,
    group: String,
    value: String,
    /// With who says it, when that is another theme.
    dark: Option<(String, Option<&'static str>)>,
    /// Where it's said, and whether that is the app, a plugin or the language.
    from: String,
    who: &'static str,
    /// The parts of the screen that have the colour, by their lines. Nothing for what isn't a colour.
    parts: Option<Vec<String>>,
}

pub fn hex(value: u32) -> String {
    let inv_a = (value >> 24) & 0xff;
    if inv_a == 0 {
        format!("#{:06X}", value & 0xff_ffff)
    } else {
        let pct = ((255 - inv_a) * 100 + 127) / 255;
        format!("#{:06X} ({pct}%)", value & 0xff_ffff)
    }
}

fn rows(look: &Look, sight: &Sight) -> Vec<Row> {
    let typed = look.typed;
    let mut rows = vec![];
    for group in GROUPS.iter().filter(|it| **it != "dark") {
        for (of, name, found) in sight.found.iter().filter(|it| it.0 == *group) {
            let value = match (&found.font, *group) {
                (Some((family, bold)), _) => {
                    let bold = if *bold { ", bold" } else { "" };
                    let family = if family.is_empty() {
                        "the phone's own"
                    } else {
                        family
                    };
                    format!("{family} {}{bold}", found.value)
                }
                (_, "colors") => hex(found.value as u32),
                _ => found.value.to_string(),
            };
            let decl = theme_of(typed, found.theme);
            let dark = sight
                .found
                .iter()
                .find(|it| it.0 == "dark" && it.1 == *name);
            let dark = dark.filter(|_| *group == "colors");
            let who = who_says(typed, found.theme);
            let from = match decl {
                None => "`with(..)` in the app".to_string(),
                Some(id) => {
                    let at = said(typed, id, of, name).and_then(|(file, start, _)| {
                        let file = look.app.files.get(file)?;
                        Some(format!("{}:{}", file.path, place(&file.text, start).0))
                    });
                    at.unwrap_or("the language".into())
                }
            };
            rows.push(Row {
                parts: (*group == "colors").then(|| parts_with(look, sight, named(name))),
                name: name.clone(),
                group: of.clone(),
                value,
                dark: dark.map(|it| {
                    let by = (it.2.theme != found.theme).then(|| who_says(typed, it.2.theme));
                    (hex(it.2.value as u32), by)
                }),
                from,
                who,
            });
        }
    }
    // What the app says comes first in its group.
    rows.sort_by_key(|it| {
        let group = GROUPS.iter().position(|group| *group == it.group);
        let who = ["the app", "a plugin", "the language"]
            .iter()
            .position(|who| *who == it.who);
        (group, who)
    });
    rows
}

/// The lines of the parts that have a colour of the theme.
fn parts_with(look: &Look, sight: &Sight, name: i64) -> Vec<String> {
    let is = |color: &Color| match color {
        Color::Named(at) => {
            let placed = sight.names.get(*at as usize).copied().flatten();
            placed.is_some_and(|it| it.name == name)
        }
        _ => false,
    };
    let has = |node: &Shown| {
        let own = &node.look;
        let mut all = vec![own.fill, own.gradient, own.border_color, own.shadow_color];
        match &node.content {
            Some(Content::Text(text) | Content::Counting { words: text, .. }) => {
                all.extend(
                    text.pieces
                        .iter()
                        .flat_map(|it| [it.style.color, it.style.behind]),
                );
            }
            Some(Content::Input(input)) => all.extend([input.style.color, input.hint_color]),
            Some(Content::Image { tint, .. }) => all.push(*tint),
            Some(Content::Canvas(shapes)) => {
                for shape in shapes {
                    all.push(shape.fill);
                    all.push(shape.line);
                    all.extend(shape.fill_gradient.stops().iter().map(|s| s.color));
                    all.extend(shape.line_gradient.stops().iter().map(|s| s.color));
                }
            }
            _ => {}
        }
        all.iter().any(is)
    };
    let laid = sight.laid.iter();
    let found = laid.filter(|it| sight.nodes.get(&it.0.node).is_some_and(has));
    // No call in a script draws the page behind everything.
    let line = |it: &(Laid, Vec<i64>)| match it.1.is_empty() {
        true => "the page itself".to_string(),
        false => seen::drawn(look.app, look.built, &it.1).0,
    };
    found.map(line).collect()
}

/// The phone, and which theme counts.
fn head(look: &Look, sight: &Sight) -> (String, Option<String>) {
    let (number, words) = &sight.theme;
    let decl = theme_of(look.typed, *number);
    // One with changes has its path in the first line.
    let path = words.split('\n').next().unwrap_or("");
    let name = decl.map_or(path.to_string(), |id| look.typed.path_in(id, 0));
    let at = decl.and_then(|id| {
        let decl = &look.typed.decls[id];
        let file = look.app.files.get(decl.file)?;
        Some(format!(
            "{}:{}",
            file.path,
            place(&file.text, decl.span.start).0
        ))
    });
    (name, at)
}

pub fn text(look: &mut Look) -> String {
    let Some(sight) = look.sight.take() else {
        return "No screen is open\n".into();
    };
    let (name, at) = head(look, &sight);
    let [dark, wide, still] = sight.phone;
    let [width, height] = sight.size;
    let mut out = format!("The theme `{name}`");
    let is_made = theme_of(look.typed, sight.theme.0).is_none();
    out += &match at {
        Some(at) => format!(" of {at}"),
        None if is_made => String::new(),
        None => " of the language".into(),
    };
    out += match (is_made, sight.theme.1.is_empty()) {
        (true, _) => ", changed by the app with `with(..)`\n",
        (_, true) => ", because the app didn't call `Theme.use`\n",
        (_, false) => ", from `Theme.use`\n",
    };
    out += &format!(
        "The phone: {width}x{height}, {}",
        if dark { "dark" } else { "light" }
    );
    out += if wide { ", wide" } else { "" };
    out += if still { ", less motion" } else { "" };
    out += "\n";
    let rows = rows(look, &sight);
    let width = |of: fn(&Row) -> usize| rows.iter().map(of).max().unwrap_or(0);
    let (names, values) = (
        width(|it| it.name.len()),
        width(|it| it.value.chars().count()),
    );
    let from = width(|it| it.from.chars().count());
    let dark = |row: &Row| match &row.dark {
        Some((dark, None)) => format!("dark {dark}"),
        Some((dark, Some(who))) => format!("dark {dark} from {who}"),
        None => String::new(),
    };
    let darks = rows.iter().map(|it| dark(it).len()).max().unwrap_or(0);
    let mut group = "";
    for row in &rows {
        if row.group != group {
            group = &row.group;
            out += &format!("{group}\n");
        }
        let dark = match group {
            "colors" => format!("{:darks$}  ", dark(row)),
            _ => String::new(),
        };
        let who = match row.who {
            "the app" => "",
            _ if row.from == row.who => "",
            who => who,
        };
        let parts = match &row.parts {
            Some(parts) if parts.is_empty() => "not on this screen".into(),
            Some(parts) => {
                let mut lines: Vec<&String> = parts.iter().collect();
                lines.dedup();
                let more = if lines.len() > 1 { ", .." } else { "" };
                format!("{}: {}{more}", crate::count(parts.len(), "part"), lines[0])
            }
            None => String::new(),
        };
        let line = format!(
            "  {:names$}  {:values$}  {dark}{:from$}  {who}{}{parts}",
            row.name,
            row.value,
            row.from,
            if who.is_empty() || parts.is_empty() {
                ""
            } else {
                ", "
            }
        );
        out += line.trim_end();
        out += "\n";
    }
    out
}

pub fn json(look: &mut Look) -> String {
    let Some(sight) = look.sight.take() else {
        return "\"theme\":null".into();
    };
    let (name, at) = head(look, &sight);
    let [dark, wide, still] = sight.phone;
    let [width, height] = sight.size;
    let rows = rows(look, &sight);
    let rows = rows.iter().map(|it| {
        let parts = it.parts.as_ref();
        let parts = parts.map(|all| json::list(all.iter().map(|it| json::text(it))));
        format!(
            "{{\"group\":{},\"name\":{},\"value\":{},\"dark\":{},\"from\":{},\"who\":{},\"parts\":{}}}",
            json::text(&it.group),
            json::text(&it.name),
            json::text(&it.value),
            json::or_null(it.dark.as_ref().map(|it| &*it.0)),
            json::text(&it.from),
            json::text(it.who),
            parts.unwrap_or("null".into())
        )
    });
    format!(
        "\"theme\":{{\"name\":{},\"at\":{},\"used\":{}}},\"phone\":{{\"width\":{width},\"height\":{height},\"dark\":{dark},\"wide\":{wide},\"less_motion\":{still}}},\"names\":{}",
        json::text(&name),
        json::or_null(at.as_deref()),
        !sight.theme.1.is_empty(),
        json::list(rows)
    )
}

/// Where each colour of a theme is declared in the app (`file:line`), keyed by `(theme, group, name)`.
pub type ThemeLines = HashMap<(i64, String, String), String>;

/// Collects the source line of every colour value declared by each theme in the app.
pub fn theme_lines(app: &App, typed: &typed::App) -> ThemeLines {
    let mut seen_themes = HashSet::new();
    let mut lines = HashMap::new();
    for (id, decl) in typed.decls.iter().enumerate() {
        let DeclKind::Theme { values, .. } = &decl.kind else {
            continue;
        };
        let number = number_of(&typed.path(id));
        if !seen_themes.insert(number) {
            continue;
        }
        let Some(file) = app.files.get(decl.file) else {
            continue;
        };
        for it in values {
            let Some(span) = it.value.block.value.as_ref().map(|v| v.span) else {
                continue;
            };
            let line = format!("{}:{}", file.path, place(&file.text, span.start).0);
            lines
                .entry((number, it.group.clone(), it.name.clone()))
                .or_insert(line);
        }
    }
    lines
}

/// The name of a colour that a part has, and the line that says what it is now, unless that is the language.
pub fn named_color(
    lines: &ThemeLines,
    sight: &Sight,
    color: Color,
    dark: bool,
) -> Option<(String, Option<String>)> {
    let Color::Named(at) = color else { return None };
    let placed = sight.names.get(at as usize).copied().flatten()?;
    let of = |group: &str| {
        let mut found = sight.found.iter().filter(|it| it.0 == group);
        found.find(|it| named(&it.1) == placed.name)
    };
    let (group, name, found) = of("dark").filter(|_| dark).or_else(|| of("colors"))?;
    let line = lines
        .get(&(found.theme, group.clone(), name.clone()))
        .cloned();
    Some((name.clone(), line))
}
