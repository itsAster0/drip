//! Another name for something, in every place that uses it. The app does the same after it, also with what phones have saved. When that
//! can't be, nothing changes, and the reason says what to do.

use crate::check::marks::{At, Means};
use crate::check::{Checked, Node, Source};
use crate::error::{Edit, Error, Span};
use crate::made::{Runs, check_and_make};
use crate::meaning::{Named, Which, noted};
use crate::memo::read_once;
use crate::texts::{Texts, renamed};
use crate::tree::{ItemKind, Stmt, StmtKind, Was};
use crate::typed::*;
use crate::words::{Kind, split};
use std::collections::HashSet;

/// What a new name has to look after.
#[derive(Clone, Copy)]
pub struct Renames<'a> {
    pub sources: &'a [Source<'a>],
    pub texts: &'a [Texts<'a>],
    /// What releases have saved on phones, as in `main.pins in main.Account(text)`.
    pub released: &'a [String],
    pub run: Runs<'a>,
}

/// What a new name changes.
pub struct Renamed {
    /// Those in the files of the texts count on after the sources.
    pub edits: Vec<Edit>,
    /// What else has another text now, because a plugin writes this name into it.
    pub also: Vec<String>,
}

/// The name that was asked for, in an app without mistakes.
struct Asked {
    app: App,
    made: Vec<crate::Written>,
    names: Vec<Named>,
    target: Named,
    old: String,
}

type Why<T> = Result<T, String>;

impl Renames<'_> {
    /// The name at this byte, when it can have another one.
    pub fn at(&self, file: usize, at: usize) -> Why<Span> {
        Ok(self.asked(file, at)?.target.span)
    }

    /// Gives the name at this byte of a file a new one.
    pub fn to(&self, file: usize, at: usize, new: &str) -> Why<Renamed> {
        let asked = self.asked(file, at)?;
        let words = split(new).words;
        if !matches!(words.as_slice(), [it, ..] if it.kind == Kind::Name && it.end == new.len()) {
            return Err(format!(
                "`{new}` can't be a name. A name has letters, digits and `_`, begins with a letter, and is no word of the language"
            ));
        }
        if new == asked.old {
            return Ok(Renamed {
                edits: vec![],
                also: vec![],
            });
        }
        let mut edits = self.uses(&asked, new)?;
        let plain = self.after(&edits)?;
        self.means_the_same(&asked, &edits, new, &plain)?;
        // Only what stands in texts matters outside of the app. The names in made code follow by themselves.
        let mut after = plain;
        if let Some(edit) = self.outside(&asked) {
            let mut with = edits.clone();
            add(&mut with, edit);
            let kept = self.after(&with)?;
            if said(&kept.made) != said(&after.made) {
                (edits, after) = (with, kept);
            }
        }
        if let Some(edit) = self.saved(&asked)? {
            add(&mut edits, edit);
            after = self.after(&edits)?;
        }
        let (before, now) = (&asked.made, &after.made);
        let also = before
            .iter()
            .zip(now)
            .filter(|(a, b)| texts_in(&a.text) != texts_in(&b.text));
        let also = also.map(|it| it.1.name.clone()).collect();
        if let Some(app) = &after.app {
            for (at, texts) in self.texts.iter().enumerate() {
                let all = renamed(&asked.app.words, &app.words, texts.text);
                let file = self.sources.len() + at;
                edits.extend(
                    all.into_iter()
                        .map(|(span, text)| Edit { file, span, text }),
                );
            }
        }
        edits.sort_by_key(|it| (it.file, it.span.start));
        Ok(Renamed { edits, also })
    }

    fn asked(&self, file: usize, at: usize) -> Why<Asked> {
        let checked = check_and_make(self.sources, self.run);
        if let Some(error) = checked.errors.iter().find(|it| !it.warning) {
            let place = self.place(error);
            let why = "With a mistake in the app, some places that use this name can't be known";
            return Err(format!("{why}. First repair {place}: {}", error.message));
        }
        let Some(app) = checked.app else {
            return Err("The app can't be checked".into());
        };
        let made = checked.made;
        noted(self.sources, &made, Which::All, |noted| {
            let target = noted.at(file, at).ok_or("There is no name here")?.clone();
            let old = self.sources[file].text[target.span.start..target.span.end].to_string();
            let place = match target.means {
                // The name after `as` counts only in this file.
                Means::File(it) if it >= self.sources.len() => (file, target.span),
                Means::File(_) => {
                    return Err(format!("`{old}` is the name of a file. Give the file another name, and change each `use {old}`"));
                }
                _ => target.place.ok_or(format!("`{old}` is part of the language"))?,
            };
            if (self.sources.len()..self.sources.len() + made.len()).contains(&place.0) {
                let name = &made[place.0 - self.sources.len()].name;
                return Err(format!("`{old}` was made by `{name}`. Give a new name to what it's made from"));
            }
            let olds = noted.c.nodes.iter().enumerate();
            let mut olds = olds.filter_map(|(id, node)| match node {
                Node::Turn(it, _) => Some((noted.c.decls[id].file, it.inputs[0].name.span)),
                _ => None,
            });
            if olds.any(|it| it == place) {
                return Err(format!("Phones have a value under the name `{old}`, so it stays"));
            }
            let home = noted.c.files.get(place.0);
            match home.map(|it| it.from) {
                Some(From::Language) => return Err(format!("`{old}` is part of the language")),
                Some(From::Plugin) if place.0 != file => {
                    let plugin = &home.expect("it's there").name;
                    return Err(format!("`{old}` is from the plugin `{plugin}`, which other apps can use too. It gets a new name only in its own file"));
                }
                _ => {}
            }
            Ok(Asked { app, names: noted.names, target, old, made: vec![] })
        })
        .map(|asked| Asked { made, ..asked })
    }

    fn place(&self, error: &Error) -> String {
        let Some(source) = self.sources.get(error.file) else {
            return "what a plugin made".into();
        };
        let line = source.text[..error.span.start].matches('\n').count() + 1;
        format!("`{}.drip` in line {line}", source.name)
    }

    /// The new name in every place that has the old one.
    fn uses(&self, asked: &Asked, new: &str) -> Why<Vec<Edit>> {
        let (target, old) = (&asked.target, &asked.old);
        let alias = matches!(target.means, Means::File(_));
        // `let { name } = item` is the place of a name and one more use of the field, which has to have the same name.
        let apart = asked.names.windows(2).filter_map(|two| {
            let here = Some((two[1].file, two[1].span));
            let is_one = matches!(two[0].means, Means::Field(..))
                && here == Some((two[0].file, two[0].span))
                && matches!(two[1].means, Means::Local(..))
                && here == two[1].place;
            is_one.then_some((two[0].place, two[1].place))
        });
        let apart: Vec<_> = apart.collect();
        if apart.iter().any(|it| it.1 == target.place) {
            return Err(format!(
                "`{old}` has the name of the field that is taken here. Write `let {new} = ..{old}` on a line of its own for another one"
            ));
        }
        let with = apart.iter().filter(|it| it.0 == target.place);
        let with: HashSet<Option<At>> = with.map(|it| it.1).collect();
        let is_it = |it: &Named| match alias {
            true => it.file == target.file && it.means == target.means,
            // What a plugin made from this has the same name there, and gets the new one too.
            false => {
                it.place == target.place || with.contains(&it.place) || self.follows(asked, it)
            }
        };
        let mut edits: Vec<Edit> = vec![];
        for (at, named) in asked.names.iter().enumerate() {
            if !is_it(named) {
                continue;
            }
            let there = &self.sources[named.file].text[named.span.start..named.span.end];
            if there != old {
                return Err(format!(
                    "`{old}` is also written `{there}`, which can't follow by itself"
                ));
            }
            // `Item { id }` and `Row(id:)` are `id: id`, and only one of them changes.
            let same = |it: &&Named| (it.file, it.span) == (named.file, named.span) && !is_it(it);
            let before = at.checked_sub(1).and_then(|at| asked.names.get(at));
            let text = if asked.names.get(at + 1).filter(same).is_some() {
                format!("{new}: {old}")
            } else if before.filter(same).is_some() {
                format!("{old}: {new}")
            } else {
                new.to_string()
            };
            let mut span = named.span;
            let after = &self.sources[named.file].text[span.end..];
            let rest = after.trim_start();
            if text.contains(':') && rest.starts_with(':') {
                span.end += after.len() - rest.len() + 1;
            }
            let edit = Edit {
                file: named.file,
                span,
                text,
            };
            if edits.last() != Some(&edit) {
                edits.push(edit);
            }
        }
        Ok(edits)
    }

    /// Whether this name comes from a file that a plugin wrote, with the old name because it's made from that.
    fn follows(&self, asked: &Asked, named: &Named) -> bool {
        let Some((file, _)) = named.place else {
            return false;
        };
        let made = file
            .checked_sub(self.sources.len())
            .and_then(|it| asked.made.get(it));
        let text = &self.sources[named.file].text[named.span.start..named.span.end];
        // A case, a field or a screen of the types that it's made from.
        let from_types = matches!(
            asked.target.means,
            Means::Field(..) | Means::Case(..) | Means::Held(..) | Means::Decl(_)
        );
        from_types && text == asked.old && made.is_some_and(|it| self.is_made_from(asked, it))
    }

    fn is_made_from(&self, asked: &Asked, made: &crate::Written) -> bool {
        let id = match asked.target.means {
            Means::Field(id, _) | Means::Case(id, _) | Means::Held(id, ..) | Means::Decl(id) => id,
            _ => return false,
        };
        let decl = &asked.app.decls[id];
        made.sees
            .iter()
            .any(|it| (it.file, &it.name) == (decl.file, &decl.name))
    }

    /// The app with these changes. A mistake in it is the reason why they can't be.
    fn after(&self, edits: &[Edit]) -> Why<Checked> {
        let texts = self.changed(edits);
        let sources = self.sources.iter().zip(&texts);
        let sources: Vec<Source> = sources.map(|(it, text)| Source { text, ..*it }).collect();
        let checked = check_and_make(&sources, self.run);
        match checked.errors.iter().find(|it| !it.warning) {
            Some(error) => Err(format!("This name can't be used: {}", error.message)),
            None => Ok(checked),
        }
    }

    fn changed(&self, edits: &[Edit]) -> Vec<String> {
        let mut texts: Vec<String> = self.sources.iter().map(|it| it.text.to_string()).collect();
        for edit in edits.iter().rev() {
            texts[edit.file].replace_range(edit.span.start..edit.span.end, &edit.text);
        }
        texts
    }

    /// Every other name has to mean what it did. A `let` in between could catch the new one.
    fn means_the_same(&self, asked: &Asked, edits: &[Edit], new: &str, after: &Checked) -> Why<()> {
        let texts = self.changed(edits);
        let sources = self.sources.iter().zip(&texts);
        let sources: Vec<Source> = sources.map(|(it, text)| Source { text, ..*it }).collect();
        let own = self.sources.len();
        // How far what stands here has moved.
        let moved = |(file, span): At| {
            let before = edits
                .iter()
                .filter(|it| it.file == file && it.span.end <= span.start);
            before.fold(span.start, |at, it| {
                at + it.text.len() - (it.span.end - it.span.start)
            })
        };
        let there = |named: &Named| {
            let at = moved((named.file, named.span));
            let place = named.place.map(|place| {
                if place.0 < own {
                    (place.0, moved(place))
                } else {
                    (place.0, 0)
                }
            });
            (named.file, at, place)
        };
        // Both names in `id: new` were one before.
        let start = |it: &(usize, usize, Option<(usize, usize)>)| (it.0, it.2);
        let mut before: Vec<_> = asked.names.iter().map(there).map(|it| start(&it)).collect();
        noted(&sources, &after.made, Which::All, |noted| {
            let now = noted.names.iter().map(|it| {
                let place = it
                    .place
                    .map(|(file, span)| (file, if file < own { span.start } else { 0 }));
                (it.file, place)
            });
            let mut now: Vec<_> = now.collect();
            before.sort();
            now.sort();
            match before == now {
                true => Ok(()),
                false => Err(format!(
                    "`{new}` means something else already where `{}` is used",
                    asked.old
                )),
            }
        })
    }

    /// Where it's made, when that is no file that a plugin wrote.
    fn own_place(&self, asked: &Asked) -> Option<At> {
        asked.target.place.filter(|it| it.0 < self.sources.len())
    }

    /// ` as "old"` for a field or a case: the name that it keeps outside of the app.
    fn outside(&self, asked: &Asked) -> Option<Edit> {
        if asked.made.is_empty() {
            return None;
        }
        let (file, span) = self.own_place(asked)?;
        let read = read_once(self.sources[file].text);
        let at = read.file.items.iter().find_map(|item| {
            let ItemKind::Type(it) = &item.kind else {
                return match &item.kind {
                    ItemKind::Enum(it) => {
                        let case = it.cases.iter().find(|it| it.name.span == span)?;
                        case.outside.is_none().then_some(case.span.end)
                    }
                    _ => None,
                };
            };
            let crate::tree::TypeKind::Record(fields) = &it.kind else {
                return None;
            };
            let field = fields.iter().find(|it| it.name.span == span)?;
            field.outside.is_none().then_some(field.ty.span.end)
        })?;
        let text = format!(" as \"{}\"", asked.old);
        Some(Edit {
            file,
            span: Span { start: at, end: at },
            text,
        })
    }

    /// ` was old` where phones have something under the old name. Some names have no such word, and keep what they have.
    fn saved(&self, asked: &Asked) -> Why<Option<Edit>> {
        let (app, old) = (&asked.app, &asked.old);
        let Some(place) = self.own_place(asked) else {
            return Ok(None);
        };
        let ids =
            (0..app.decls.len()).filter(|&id| (app.decls[id].file, app.decls[id].span) == place);
        let paths: Vec<String> = ids.map(|id| app.path(id)).collect();
        let names = self.released.iter().flat_map(|it| it.split(" in "));
        let names = names.map(|it| it.split('(').next().unwrap_or(it));
        let names: HashSet<&str> = names.collect();
        for path in &paths {
            let inside = format!("{path}.");
            if let Some(name) = names.iter().find(|it| it.starts_with(&inside)) {
                return Err(format!(
                    "Phones have saved `{name}`, and would lose it with another name for `{old}`"
                ));
            }
        }
        if let Some(name) = saved_with(app, &names, &asked.target.means) {
            return Err(format!(
                "Phones have saved `{name}` with this name in it, and would lose it. Only a new `saved` can have another type"
            ));
        }
        if !paths.iter().any(|it| names.contains(&**it)) {
            return Ok(None);
        }
        let (at, was) = self
            .place_for_was(place)
            .ok_or("There is no place for `was`")?;
        let text = if was {
            format!("{old}, ")
        } else {
            format!(" was {old}")
        };
        Ok(Some(Edit {
            file: place.0,
            span: Span { start: at, end: at },
            text,
        }))
    }

    /// Where the old name goes, and whether others stand there already.
    fn place_for_was(&self, (file, span): At) -> Option<(usize, bool)> {
        let text = self.sources[file].text;
        let after = |was: &[Was], end: usize| match was {
            [first, ..] => (first.path.span.start, true),
            [] => (end, false),
        };
        let statement = |it: &Stmt| match &it.kind {
            StmtKind::State(own) if own.name.span == span => Some(after(&own.was, it.span.end)),
            _ => None,
        };
        let read = read_once(text);
        let items = read.file.items.iter();
        let all = items.flat_map(|it| match &it.kind {
            ItemKind::Scope(scope) => std::iter::once(it).chain(&scope.items),
            _ => std::iter::once(it).chain(&[]),
        });
        all.into_iter().find_map(|item| match &item.kind {
            ItemKind::State(it) if it.name.span == span => Some(after(&it.was, item.span.end)),
            ItemKind::Source(it) if it.name.span == span => Some(after(&it.was, item.span.end)),
            ItemKind::Scope(it) if it.name.span == span => {
                let inputs = it.inputs.last().map(|it| it.span.end);
                let mut end = it
                    .within
                    .as_ref()
                    .map(|it| it.span.end)
                    .or(inputs)
                    .unwrap_or(span.end);
                if it.within.is_none() && inputs.is_some() {
                    end += text[end..].find(')')? + 1;
                }
                Some(after(&it.was, end))
            }
            ItemKind::View(it) => it.body.statements.iter().find_map(statement),
            ItemKind::Screen(it) => it.body.statements.iter().find_map(statement),
            _ => None,
        })
    }
}

/// Puts it where it belongs, after a change that ends there.
fn add(edits: &mut Vec<Edit>, edit: Edit) {
    let place = |it: &Edit| (it.file, it.span.start);
    let at = edits.partition_point(|it| place(it) <= place(&edit));
    match at.checked_sub(1).and_then(|at| edits.get_mut(at)) {
        // Two changes that touch each other have no order for an editor.
        Some(before) if (before.file, before.span.end) == (edit.file, edit.span.start) => {
            before.text += &edit.text
        }
        _ => edits.insert(at, edit),
    }
}

/// The texts in the code that plugins wrote.
fn said(made: &[crate::Written]) -> Vec<Vec<String>> {
    made.iter().map(|it| texts_in(&it.text)).collect()
}

fn texts_in(code: &str) -> Vec<String> {
    let words = split(code).words.into_iter();
    let words = words.filter(|it| it.kind == Kind::Piece);
    words.map(|it| code[it.start..it.end].to_string()).collect()
}

/// A released `saved` whose type has this type, field or case in it.
fn saved_with(app: &App, names: &HashSet<&str>, means: &Means) -> Option<String> {
    let wanted = match means {
        Means::Field(id, _) | Means::Case(id, _) | Means::Decl(id) => *id,
        _ => return None,
    };
    let released = |id: Id| {
        let was = app.decls[id].was.iter().map(|it| &*it.name);
        names.contains(&*app.path(id)) || was.into_iter().any(|it| names.contains(it))
    };
    // The old types count too: a phone can still have a value of one. Only what such a record or an enum is called says nothing.
    let is_called = matches!(means, Means::Decl(_))
        && matches!(
            app.decls[wanted].kind,
            DeclKind::Record { .. } | DeclKind::Enum { .. }
        );
    let mut all = crate::build::saved(app).into_iter();
    let found = all.find(|it| {
        let was = it.was.iter().filter(|_| !is_called);
        released(it.id) && was.chain([&it.now]).any(|ty| holds(app, ty, wanted))
    });
    found.map(|it| app.path(it.id))
}

/// Whether a value of this type has one of that declaration somewhere in it.
fn holds(app: &App, ty: &Type, wanted: Id) -> bool {
    let (mut left, mut seen) = (vec![ty.clone()], HashSet::new());
    while let Some(ty) = left.pop() {
        let found = ty.any(&mut |ty| {
            let Type::Named(id, _) = ty else { return false };
            if seen.insert(*id) {
                match &app.decls[*id].kind {
                    DeclKind::New(ty) => left.push(ty.clone()),
                    DeclKind::Record { fields, .. } => {
                        left.extend(fields.iter().map(|it| it.ty.clone()))
                    }
                    DeclKind::Enum { cases, .. } => {
                        left.extend(
                            cases
                                .iter()
                                .flat_map(|it| &it.values)
                                .map(|it| it.1.clone()),
                        );
                    }
                    _ => {}
                }
            }
            *id == wanted
        });
        if found {
            return true;
        }
    }
    false
}
