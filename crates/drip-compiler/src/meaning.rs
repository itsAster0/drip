//! Answers what an editor asks about a name: what it is, where it's made and who uses it. The app may have mistakes.

use crate::check::marks::{At, Mark, Marks, Means, fields_of, generics_of};
use crate::check::{Checker, Node, Source, Written, read_with};
use crate::error::Span;
use crate::made::{Runs, make_names};
use crate::tree::{self, ItemKind};
use crate::typed::*;

/// What a name is.
pub struct Meaning {
    /// The name that was asked for.
    pub span: Span,
    /// As it's declared, without a body. Nothing for a word that only the language knows.
    pub text: Option<String>,
    /// Such as "an input of `Card`".
    pub what: String,
    pub doc: Option<String>,
    /// `may pause, may fail`
    pub may: Option<String>,
    pub made: Option<Home>,
}

/// The place where something gets its name.
pub enum Home {
    /// One of the files that were given.
    Given(usize, Span),
    /// A file that a plugin wrote, or the one of the language, with its name and its text.
    Other(String, String, Span),
}

/// A name in one of the given files.
#[derive(Clone, Copy, Debug)]
pub struct Use {
    pub file: usize,
    pub span: Span,
    /// It gets its name here.
    pub made: bool,
}

/// What stands in the last lines of a long declaration says less than a screen that shows the rest.
const LINES: usize = 30;

/// The app after a check that noted each name, with those names in the order of the source.
pub(crate) struct Noted<'c, 'a> {
    pub c: &'c mut Checker<'a>,
    pub names: Vec<Named>,
}

#[derive(Clone, Debug)]
pub(crate) struct Named {
    pub file: usize,
    pub span: Span,
    pub means: Means,
    /// Where it's made. All names with the same place are one name.
    pub place: Option<At>,
}

/// What has to be noted.
#[derive(Clone, Copy)]
pub(crate) enum Which<'w> {
    All,
    /// The name at this byte of a file.
    At(usize, usize),
    /// The names with one of these texts.
    Called(&'w [String]),
}

pub(crate) fn noted<T>(
    sources: &[Source],
    written: &[Written],
    which: Which,
    work: impl FnOnce(Noted) -> T,
) -> T {
    let (trees, _) = read_with(sources, written);
    let mut checker = Checker::new(sources, written, &trees);
    checker.marks = Some(Marks::new(|file, span| match which {
        Which::All => true,
        Which::At(own, at) => file == own && span.start <= at && at <= span.end,
        Which::Called(names) => {
            let text = sources
                .get(file)
                .and_then(|it| it.text.get(span.start..span.end));
            names.iter().any(|it| Some(&**it) == text)
        }
    }));
    match which {
        Which::All => checker.run(),
        Which::At(file, _) => checker.run_in(&[file]),
        Which::Called(names) => {
            let has = |it: &Source| names.iter().any(|name| it.text.contains(&**name));
            let files = (0..sources.len()).filter(|&it| has(&sources[it]));
            checker.run_in(&files.collect::<Vec<_>>());
        }
    }
    let same = checker.same_places();
    let names = checker.all_marks().into_iter().map(|mark| {
        let Mark { file, span, means } = mark;
        let place = checker.place_of(&means);
        let place = place.map(|it| same.get(&it).copied().unwrap_or(it));
        Named {
            file,
            span,
            means,
            place,
        }
    });
    let mut names: Vec<Named> = names.collect();
    // `Item { id }` says two things with one name. The field comes first, as in `id: id`.
    let field = |it: &Named| matches!(it.means, Means::Field(..) | Means::Held(..));
    names.sort_by_key(|it| (it.file, it.span.start, it.span.end, !field(it)));
    work(Noted {
        c: &mut checker,
        names,
    })
}

impl Noted<'_, '_> {
    /// The name around or right before this place. Of two, it's the value and not the field.
    pub fn at(&self, file: usize, at: usize) -> Option<&Named> {
        let around = |it: &&Named| it.file == file && it.span.start <= at && at <= it.span.end;
        self.names.iter().rev().find(around)
    }
}

/// What the name at this byte of a file is.
pub fn meaning(sources: &[Source], file: usize, at: usize, run: Runs) -> Option<Meaning> {
    let (written, _) = make_names(sources, run);
    noted(sources, &written, Which::At(file, at), |noted| {
        let named = noted.at(file, at)?.clone();
        let c = noted.c;
        if let Means::Decl(id) = named.means {
            c.does_alone(id);
        }
        c.ctx.file = file;
        let (text, what, doc, may) = c.describe(&named.means);
        let made = named.place.map(|(at, span)| {
            if at < sources.len() {
                return Home::Given(at, span);
            }
            Home::Other(c.files[at].name.clone(), c.texts[at].to_string(), span)
        });
        Some(Meaning {
            span: named.span,
            text: text.map(|it| shortened(&it)),
            what,
            doc,
            may,
            made,
        })
    })
}

/// Everywhere where the name at this byte is used, and where it's made when that is in one of these files.
pub fn uses(sources: &[Source], file: usize, at: usize, run: Runs) -> Vec<Use> {
    let (written, _) = make_names(sources, run);
    // One name can be written in two ways, such as `App.wide`, which the language calls `app_wide`.
    let found = noted(sources, &written, Which::At(file, at), |noted| {
        let named = noted.at(file, at)?.clone();
        let (made, span) = named.place?;
        let text = |file: usize, span: Span| noted.c.texts[file][span.start..span.end].to_string();
        let names = [text(file, named.span), text(made, span)];
        Some((named.means, named.place, names))
    });
    let Some((means, place, names)) = found else {
        return vec![];
    };
    // Each file has its own name for another one.
    let which = match means {
        Means::File(_) => Which::All,
        _ => Which::Called(&names),
    };
    noted(sources, &written, which, |noted| {
        let Some(place) = place else { return vec![] };
        let all = noted.names.iter().filter(|it| it.place == Some(place));
        let all = all.map(|it| Use {
            file: it.file,
            span: it.span,
            made: (it.file, it.span) == place,
        });
        all.collect()
    })
}

/// Without the spaces that only stand there because the declaration is inside something, and without what is too long.
fn shortened(text: &str) -> String {
    let last = text.lines().last().unwrap_or("");
    let margin = last.len() - last.trim_start().len();
    let lines = text.lines().enumerate();
    let lines = lines.map(|(at, line)| {
        let there = line.len() - line.trim_start().len();
        &line[if at == 0 { 0 } else { margin.min(there) }..]
    });
    let mut lines: Vec<&str> = lines.collect();
    if lines.len() > LINES {
        lines.truncate(LINES);
        lines.push("..");
    }
    lines.join("\n")
}

type Described = (Option<String>, String, Option<String>, Option<String>);

impl<'a> Checker<'a> {
    fn text_of(&self, id: Id, span: Span) -> String {
        self.texts[self.decls[id].file][span.start..span.end].to_string()
    }

    /// Which file something is from, when that isn't this one.
    fn from(&self, id: Id) -> String {
        let file = self.decls[id].file;
        if file == self.ctx.file {
            String::new()
        } else if file == self.language {
            ", part of the language".into()
        } else {
            format!(", from `{}`", self.called(file))
        }
    }

    /// The text, what it is, its `///`, and what a call may do.
    fn describe(&mut self, means: &Means) -> Described {
        match means {
            Means::Decl(id) => self.describe_decl(*id),
            Means::File(file) => {
                let what = self.describe_file(*file);
                (None, what, None, None)
            }
            Means::Local(_, span, kind, ty) => {
                let ty = self.known(ty);
                let name = &self.texts[self.ctx.file][span.start..span.end];
                let shown = self.show(&ty);
                let (word, what) = match kind {
                    LocalKind::Let => ("let ", "a `let`"),
                    LocalKind::Var => ("var ", "a `var`"),
                    LocalKind::Input => ("", "an input"),
                    LocalKind::State => ("state ", "a state"),
                    LocalKind::Source => ("source ", "a source"),
                };
                (
                    Some(format!("{word}{name}: {shown}")),
                    what.into(),
                    None,
                    None,
                )
            }
            Means::Field(id, at) => {
                let (node, of) = (self.nodes[*id], self.path_of(*id));
                let Some(field) = fields_of(node).get(*at) else {
                    return (None, String::new(), None, None);
                };
                let kind = if matches!(node, Node::Record(_)) {
                    "a field"
                } else {
                    "an input"
                };
                self.describe_field(*id, field, format!("{kind} of `{of}`{}", self.from(*id)))
            }
            Means::Case(id, at) => {
                let case = self.case_tree(*id, *at);
                let what = format!("a case of `{}`{}", self.path_of(*id), self.from(*id));
                let text = case.map(|it| self.text_of(*id, it.span));
                (text, what, case.and_then(|it| it.doc.clone()), None)
            }
            Means::Held(id, at, n) => {
                let case = self.case_tree(*id, *at);
                let value = case.and_then(|it| it.values.get(*n));
                let text = value.and_then(|it| {
                    let ty = self.text_of(*id, it.ty.span);
                    Some(format!("{}: {ty}", it.name.as_ref()?.text))
                });
                let name = case.map_or("", |it| &it.name.text);
                let what = format!(
                    "a value of `{}.{name}`{}",
                    self.path_of(*id),
                    self.from(*id)
                );
                (text, what, None, None)
            }
            Means::Part(id, at) => {
                let part = self.part_tree(*id, *at);
                let event = matches!(part.map(|it| &it.kind), Some(tree::EffectKind::Event(_)));
                let kind = if event { "an event" } else { "a function" };
                let what = format!("{kind} of `{}`{}", self.path_of(*id), self.from(*id));
                let may = part.and_then(|it| match &it.kind {
                    tree::EffectKind::Call { result, .. } => result.as_ref(),
                    tree::EffectKind::Event(_) => None,
                });
                let may = may.map(|result| match result.kind {
                    tree::TyKind::OrError(..) => "may pause, may fail".into(),
                    _ => "may pause".into(),
                });
                let text = part.map(|it| self.text_of(*id, it.span));
                (text, what, part.and_then(|it| it.doc.clone()), may)
            }
            Means::PartInput(id, at, n) => {
                let part = self.part_tree(*id, *at);
                let field = part.and_then(|it| match &it.kind {
                    tree::EffectKind::Call { inputs, .. } => inputs.get(*n),
                    tree::EffectKind::Event(_) => None,
                });
                let (Some(part), Some(field)) = (part, field) else {
                    return (None, String::new(), None, None);
                };
                let what = format!("an input of `{}.{}`", self.path_of(*id), part.name.text);
                self.describe_field(*id, field, what + &self.from(*id))
            }
            Means::Look(part, name) => {
                let of = self.path_of(*part);
                let place = self.place_of(means);
                let whole = place.and_then(|(file, span)| {
                    let item = self.trees[file].file.items.iter();
                    let around =
                        |it: &&tree::Item| it.span.start <= span.start && span.end <= it.span.end;
                    let item = item.clone().find(around)?;
                    let whole = item.span;
                    // A look inside a theme is a part of something larger.
                    let look = matches!(item.kind, ItemKind::Look(_));
                    let text = &self.texts[file][whole.start..whole.end];
                    look.then(|| (text.to_string(), item.doc.clone()))
                });
                let (text, doc) = whole.map_or((None, None), |it| (Some(it.0), it.1));
                let text = text.or_else(|| Some(format!("look {of}.{name}")));
                (text, format!("a look of `{of}`"), doc, None)
            }
            Means::Theme(group, name) => {
                let place = self.place_of(means);
                let value = place.and_then(|(file, span)| {
                    let line = self.texts[file][span.start..].lines().next()?;
                    Some(
                        line.trim_end()
                            .trim_end_matches([',', '}'])
                            .trim()
                            .to_string(),
                    )
                });
                let text = value.unwrap_or_else(|| name.clone());
                let what = format!("a name in the `{group}` of a theme");
                (Some(text), what, None, None)
            }
            Means::Generic(id, at) => {
                let generic = generics_of(self.nodes[*id]).get(*at);
                let text = generic.map(|it| match &it.ability {
                    Some(ability) => format!("{}: {}", it.name.text, ability.text),
                    None => it.name.text.clone(),
                });
                let what = format!("any type, which each use of `{}` picks", self.path_of(*id));
                (text, what, None, None)
            }
            Means::Setting(idx) => {
                let Some(s) = self.plugin_settings.get(*idx) else {
                    return (None, String::new(), None, None);
                };
                let text = format!("{}: {} = {}", s.name, s.ty, s.shown);
                let what = format!("a setting of `{}`", self.called(s.file));
                let doc = (!s.doc.is_empty()).then(|| s.doc.clone());
                (Some(text), what, doc, None)
            }
            Means::Word(what) => (None, (*what).into(), None, None),
        }
    }

    fn describe_field(&mut self, id: Id, field: &tree::Field, what: String) -> Described {
        let text = self.text_of(id, field.span);
        (Some(text), what, field.doc.clone(), None)
    }

    fn describe_file(&self, file: usize) -> String {
        let name = self.called(file);
        if let Some(it) = self.written_at(file) {
            return format!("What `{}` made", it.name);
        }
        let what = match self.files.get(file).map(|it| it.from) {
            Some(From::Plugin) => "a plugin",
            _ => "a file of the app",
        };
        let about = self.texts.get(file).and_then(|it| crate::docs::about(it));
        match about {
            Some(about) => format!("`{name}` is {what}.\n\n{about}"),
            None => format!("`{name}` is {what}"),
        }
    }

    fn describe_decl(&mut self, id: Id) -> Described {
        let decl = &self.decls[id];
        let (file, span) = (decl.file, decl.span);
        let from = self.from(id);
        let what = self.what(id);
        let within = decl.scope.map(|scope| self.path_of(scope));
        let mut what = match within {
            Some(scope) => format!("{what} in `{scope}`{from}"),
            None => format!("{what}{from}"),
        };
        let own = |it: &&'a tree::Item| {
            crate::docs::name_of(&it.kind).is_some_and(|name| name.span == span)
        };
        let items = &self.trees[file].file.items;
        let inner = items.iter().flat_map(|it| match &it.kind {
            ItemKind::Scope(scope) => scope.items.iter(),
            _ => [].iter(),
        });
        let item = items.iter().chain(inner).find(own);
        let before = std::mem::replace(&mut self.ctx.file, file);
        let offer = item.and_then(|item| self.offer(item, Some(id)));
        let described = match offer {
            Some(offer) => {
                let may = offer.may();
                (Some(offer.text), what, offer.doc, may)
            }
            None => {
                let ty = self.value_types.get(&id).cloned().unwrap_or(Type::Wrong);
                let word = match self.nodes[id] {
                    Node::Word(it) => {
                        what = format!("made by `{}`", self.source(it.word.span));
                        format!("{} ", self.source(it.word.span))
                    }
                    _ => String::new(),
                };
                let text = format!("{word}{}: {}", self.decls[id].name, self.show(&ty));
                (Some(text), what, self.decls[id].doc.clone(), None)
            }
        };
        self.ctx.file = before;
        described
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::words::split;
    use std::path::Path;

    /// A question about one place looks only at a part of the app. It has to find the same there.
    #[test]
    fn a_part_of_the_app_is_enough() {
        for (name, text) in apps() {
            let source = |name, text, plugin| Source { name, text, plugin };
            let sources = [source("main", &*text, false), source("net", NET, true)];
            let all = noted(&sources, &[], Which::All, |noted| noted.names);
            let each = names_in(&text).into_iter().enumerate();
            // One of a few is enough, and each of them in the whole.
            for (_, (word, span)) in each.filter(|it| it.0 % 7 == 0) {
                let of = |it: &&Named| {
                    it.file == 0 && it.span.start <= span.start && span.start <= it.span.end
                };
                let shown = |it: &Named| format!("{:?} {:?}", it.span, it.place);
                let want: Vec<String> = all.iter().filter(of).map(shown).collect();
                let got = noted(&sources, &[], Which::At(0, span.start), |noted| {
                    noted.names.iter().map(shown).collect::<Vec<_>>()
                });
                assert_eq!(got, want, "{word} in {name}");
            }
        }
    }

    /// They mean something only where they stand, so elsewhere they can be names.
    const WORDS: [&str; 56] = [
        "KB", "MB", "_", "always", "answer", "as", "at", "behavior", "by", "cache", "checked",
        "colors", "corners", "dark", "device", "effect", "enum", "fonts", "fresh", "from", "has",
        "ignore", "keep", "key", "look", "made", "most", "needs", "new", "on", "over", "private",
        "pub", "rule", "saved", "scope", "screen", "settings", "single", "source", "space",
        "state", "targets", "test", "theme", "to", "together", "type", "undo", "use", "value",
        "view", "was", "with", "word", "worker",
    ];

    const NET: &str = "\
/// The network.
pub effect Net {
  /// Gets a page.
  get(path: text) -> text!
}
pub type Wire { }
pub effect Wires {
  open<T>(path: text, run: (Wire) -> T!) -> T!
  next(wire: Wire) -> [text]!
}
";

    fn read(folder: &str) -> Vec<(String, String)> {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let files = std::fs::read_dir(root.join(folder)).unwrap();
        let mut paths: Vec<_> = files.map(|it| it.unwrap().path()).collect();
        paths.retain(|it| it.extension().is_some_and(|it| it == "drip"));
        paths.sort();
        let file = |path: &std::path::PathBuf| {
            let name = path.file_stem().unwrap().to_string_lossy().into_owned();
            (name, std::fs::read_to_string(path).unwrap())
        };
        paths.iter().map(file).collect()
    }

    fn apps() -> Vec<(String, String)> {
        let mut apps = read("docs/examples");
        for (name, text) in read("crates/drip-compiler/tests") {
            if name == "programs" {
                let each = text.split("\n// = ").skip(1);
                apps.extend(each.map(|it| (name.clone(), format!("// {it}"))));
            } else {
                apps.push((name, text));
            }
        }
        apps
    }

    #[test]
    fn a_setting_can_override_an_enum_default() {
        let app = "use counts\nsettings counts { phones: .Off }";
        let plugin = "pub enum Phones {\nOff\nMonth\n}\npub settings {\n/// How long a phone id lasts.\nphones: Phones = .Month\n}";
        let sources = [
            Source {
                name: "app",
                text: app,
                plugin: false,
            },
            Source {
                name: "counts",
                text: plugin,
                plugin: true,
            },
        ];
        for (file, name) in [(0, "Off"), (1, "Month")] {
            let at = sources[file].text.rfind(name).unwrap();
            noted(&sources, &[], Which::At(file, at), |noted| {
                let (made, span) = noted.at(file, at).expect(name).place.expect(name);
                assert_eq!((made, span.start), (1, plugin.find(name).unwrap()));
            });
        }
    }

    /// Every name in these apps means something, and its place has the same name.
    #[test]
    fn every_name_is_known() {
        let mut plugins = read("crates/drip-compiler/tests/plugins");
        // `tests/plugins/background.drip` is a stub without `Jobs`, so skip `outbox` here (it uses the real `background`).
        // `web` and `webkit` have a test of their own.
        let bridge = read("plugins/os").into_iter().filter(|it| it.0 == "os");
        for (name, text) in read("plugins").into_iter().chain(bridge) {
            if !["outbox", "web", "webkit"].contains(&&*name)
                && !plugins.iter().any(|it| it.0 == name)
            {
                plugins.push((name, text));
            }
        }
        plugins.push(("net".to_string(), NET.to_string()));
        all_known(&apps(), &plugins);
    }

    #[test]
    fn every_name_of_the_bridge_is_known() {
        let mut plugins = read("plugins/os");
        plugins.retain(|it| it.0 == "os");
        let own = |it: &(String, String)| ["web", "webkit"].contains(&&*it.0);
        plugins.extend(read("plugins").into_iter().filter(own));
        assert_eq!(plugins.len(), 3);
        let mut app = read("android/demo");
        app.retain(|it| it.0 == "site");
        assert_eq!(app.len(), 1);
        all_known(&app, &plugins);
    }

    fn all_known(apps: &[(String, String)], plugins: &[(String, String)]) {
        let mut missing: Vec<_> = apps.iter().flat_map(|it| unknown(it, plugins)).collect();
        missing.sort();
        missing.dedup();
        assert!(
            missing.is_empty(),
            "{}\n{}",
            missing.len(),
            missing.join("\n")
        );
    }

    /// The names in an app and in its plugins that mean nothing, or whose place has another name.
    fn unknown(own: &(String, String), plugins: &[(String, String)]) -> Vec<String> {
        let mut missing = vec![];
        let all: Vec<_> = std::iter::once(own).chain(plugins).collect();
        let mut sources: Vec<Source> = vec![];
        for (name, text) in all.iter().copied() {
            let plugin = !sources.is_empty();
            // One of the apps has the name of a plugin.
            let name = if plugin { name } else { "main" };
            sources.push(Source { name, text, plugin });
        }
        noted(&sources, &[], Which::All, |noted| {
            for named in &noted.names {
                let text = &sources[named.file].text[named.span.start..named.span.end];
                if let Some((file, span)) = named.place
                    && span != Span::default()
                {
                    let made = &noted.c.texts[file][span.start..span.end];
                    // `App.wide` is `app_wide`, and `outing` is made from `Outing`.
                    let same = made == text || made.to_lowercase() == text.replace('_', "");
                    if !same && !made.ends_with(&format!("_{text}")) {
                        missing.push(format!("{}: `{text}` is `{made}`", all[named.file].0));
                    }
                }
            }
            for (file, source) in sources.iter().enumerate() {
                let words = names_in(source.text);
                for it in noted.names.iter().filter(|it| it.file == file) {
                    // The compiler writes code too, as if it stood where something else does. `in` is a word that an input can have.
                    let text = &source.text[it.span.start..it.span.end];
                    if text != "in" && !words.iter().any(|word| word.1 == it.span) {
                        missing.push(format!("{}: `{text}` is no name", source.name));
                    }
                }
                for (text, span) in words {
                    let there = |it: &Named| it.file == file && it.span == span;
                    if !WORDS.contains(&&*text) && !noted.names.iter().any(there) {
                        let line = source.text[..span.start].matches('\n').count();
                        let line = source.text.lines().nth(line).unwrap_or("");
                        missing.push(format!("{}: `{text}` in {}", source.name, line.trim()));
                    }
                }
            }
        });
        missing
    }

    fn names_in(text: &str) -> Vec<(String, Span)> {
        let words = split(text).words.into_iter();
        let words = words.filter(|it| it.kind == crate::words::Kind::Name);
        let word = |it: crate::words::Word| {
            let (start, end) = (it.start, it.end);
            (text[start..end].to_string(), Span { start, end })
        };
        words.map(word).collect()
    }
}
