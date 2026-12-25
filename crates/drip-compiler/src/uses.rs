//! Warnings from plugins: what is `checked by` a function has that function look at each of its uses in the app.
//!
//! It gets what is written at the inputs and nothing else, so equal uses are looked at once. This runs only for `drip check` and
//! `drip fix`, after the app was found to be right. So nothing in it can stop a build.

use crate::build::build_fast;
use crate::check::{Of, Seen, Source, Written, check_helper};
use crate::error::{Edit, Error, Note, Span};
use crate::made::{Runs, Shapes, Stopped, each_value, names_for, quoted, used_by};
use crate::tree::{ItemKind, Unary};
use crate::typed::*;
use drip_code::border::Value;
use std::collections::{BTreeMap, HashMap, HashSet};

/// A longer message is cut. Nobody reads more in a terminal.
const LONGEST: usize = 500;

/// So many warnings about one use are shown. More are a mistake of the plugin.
const MOST: usize = 10;

/// The warnings that this file turns off with `ignore http/1`.
pub fn ignored(text: &str) -> Vec<String> {
    let read = crate::read_once(text);
    let codes = read.file.items.iter().filter_map(|item| match &item.kind {
        ItemKind::Ignore(it) => Some(format!("{}/{}", it.plugin.text, it.code)),
        _ => None,
    });
    codes.collect()
}

/// The targets that this file lists with `targets android-arm64, android-arm32`.
pub fn targets(text: &str) -> Vec<String> {
    let read = crate::read_once(text);
    let names = read.file.items.iter().flat_map(|item| match &item.kind {
        ItemKind::Targets(names) => names.iter().map(|it| it.text.clone()).collect(),
        _ => vec![],
    });
    names.collect()
}

/// A place in the app that uses something of a plugin.
struct Found<'t> {
    /// What is used.
    of: Id,
    file: usize,
    span: Span,
    inputs: Vec<(&'t str, Given<'t>)>,
    /// Which of the different questions this is.
    question: usize,
}

#[derive(Clone, Copy)]
enum Given<'t> {
    Written(&'t Expr),
    LeftOut,
    Unknown,
}

/// What the function said about a use, or why it said nothing.
type Answer = Result<Vec<Said>, Stopped>;

/// A `UseWarning`
struct Said {
    code: i64,
    message: String,
    input: Option<String>,
    fix: Option<String>,
    write: Option<String>,
}

/// What the plugins warn about in an app without mistakes. `made` is what was made for it, and `ignored` has the codes that it turns off.
pub fn warnings(
    app: &App,
    sources: &[Source],
    made: &[Written],
    ignored: &[String],
    run: Runs,
) -> Vec<Error> {
    let homes = app.checked_by.values().map(|it| app.decls[*it].file);
    let mut homes: Vec<usize> = homes.filter(|it| *it < sources.len()).collect();
    homes.sort_unstable();
    homes.dedup();
    let mut errors = vec![];
    for home in homes {
        let mut asked = Asked {
            app,
            sources,
            shapes: Shapes::new(app, sources, made, home),
            home,
            types: HashMap::new(),
            questions: vec![],
            numbers: HashMap::new(),
        };
        let found = asked.find();
        if found.is_empty() {
            continue;
        }
        let answers = asked.answers(made, run);
        // One that has a bug is told once, and not at each use.
        let mut told = HashSet::new();
        for it in &found {
            match &answers[it.question] {
                Ok(all) => errors.extend(all.iter().map(|said| asked.error(it, said))),
                Err(stopped) => {
                    if told.insert(app.checked_by[&it.of]) {
                        errors.push(asked.stopped(it, stopped));
                    }
                }
            }
        }
    }
    errors.retain(|error| !ignored.iter().any(|it| *it == error.code));
    errors.sort_by(|a, b| {
        let place = |it: &Error| (it.file, it.span.start, it.span.end);
        place(a).cmp(&place(b)).then_with(|| a.code.cmp(&b.code))
    });
    errors.dedup();
    errors
}

/// The uses of what one file has, as questions to its functions.
struct Asked<'a> {
    app: &'a App,
    sources: &'a [Source<'a>],
    shapes: Shapes<'a>,
    home: usize,
    /// The number of the function that gives the shape of a type, by its name.
    types: HashMap<String, usize>,
    /// The function that is asked, and the `Use` as it's written in Drip.
    questions: Vec<(Id, String)>,
    numbers: HashMap<(Id, String), usize>,
}

impl<'a> Asked<'a> {
    fn find(&mut self) -> Vec<Found<'a>> {
        let app = self.app;
        let mut all = vec![];
        for decl in &app.decls {
            // Whoever reads the warning has to be able to do something about it.
            let own = self.sources.get(decl.file).is_some_and(|it| !it.plugin);
            if !own || decl.file == self.home {
                continue;
            }
            each_value(decl, &mut |value| all.extend(self.used(decl.file, value)));
        }
        all
    }

    /// The use that this value is, if it's one of something that is checked.
    fn used(&mut self, file: usize, value: &'a Expr) -> Option<Found<'a>> {
        let app = self.app;
        let named = |inputs: &'a [Input], given: &'a [Option<Expr>]| {
            let given = inputs.iter().zip(given);
            let given = given.map(|(input, it)| {
                let it = it.as_ref().map_or(Given::LeftOut, Given::Written);
                (&*input.name, it)
            });
            given.collect::<Vec<_>>()
        };
        let (of, types, inputs) = match &value.kind {
            ExprKind::Call(call) => {
                let Target::Decl(id) = call.to else {
                    return None;
                };
                let (DeclKind::Fn(it)
                | DeclKind::Screen(it)
                | DeclKind::View(it)
                | DeclKind::Behavior(it)) = &app.decls[id].kind
                else {
                    return None;
                };
                (id, &call.of[..], named(&it.inputs, &call.inputs))
            }
            ExprKind::Record { of, from, fields } => {
                let DeclKind::Record { fields: all, .. } = &app.decls[*of].kind else {
                    return None;
                };
                // The rest comes from another record.
                let otherwise = match from {
                    Some(_) => Given::Unknown,
                    None => Given::LeftOut,
                };
                let given = |at: usize| fields.iter().find(|it| it.0 == at);
                let inputs = all.iter().enumerate().map(|(at, input)| {
                    let it = given(at).map_or(otherwise, |it| Given::Written(&it.1));
                    (&*input.name, it)
                });
                (*of, types_of(&value.ty), inputs.collect())
            }
            ExprKind::New(inside) => {
                let Type::Named(id, types) = &value.ty else {
                    return None;
                };
                (*id, &types[..], vec![("raw", Given::Written(inside))])
            }
            _ => return None,
        };
        let by = *app.checked_by.get(&of)?;
        if app.decls[of].file != self.home {
            return None;
        }
        let types: Vec<String> = types.iter().map(|ty| self.shape(ty)).collect();
        let values = inputs.iter().map(|(name, it)| {
            let value = self.value(file, *it);
            format!("UseInput {{ name: {}, value: {value} }}", quoted(name))
        });
        let values: Vec<String> = values.collect();
        let text = format!(
            "Use {{ name: {}, types: [{}], inputs: [{}] }}",
            quoted(&app.decls[of].name),
            types.join(", "),
            values.join(", ")
        );
        let next = self.questions.len();
        let question = *self.numbers.entry((by, text.clone())).or_insert(next);
        if question == next {
            self.questions.push((by, text));
        }
        Some(Found {
            of,
            file,
            span: value.span,
            inputs,
            question,
        })
    }

    /// The call that gives the shape of this type.
    fn shape(&mut self, ty: &Type) -> String {
        let next = self.types.len();
        let number = *self.types.entry(self.shapes.name(ty)).or_insert(next);
        if number == next {
            self.shapes
                .shape(&Of::Type(ty.clone()), &number.to_string());
        }
        format!("shape_{number}()")
    }

    /// What is written there, as a `UseValue`. A number is the same text again, so it has the same value.
    fn value(&self, file: usize, given: Given) -> String {
        let value = match given {
            Given::Written(value) => value,
            Given::LeftOut => return ".LeftOut".into(),
            Given::Unknown => return ".Unknown".into(),
        };
        let text = self.sources[file].text;
        let text = text.get(value.span.start..value.span.end).unwrap_or("");
        let number = text.starts_with(|c: char| c.is_ascii_digit() || c == '-');
        match &value.kind {
            ExprKind::ToNum(inside) if number => match self.value(file, Given::Written(inside)) {
                it if it.starts_with(".Int(") => it.replacen(".Int(", ".Num(", 1),
                it => it,
            },
            ExprKind::Some(inside) => self.value(file, Given::Written(inside)),
            ExprKind::Nil => ".Nil".into(),
            ExprKind::Bool(value) => format!(".Bool({value})"),
            ExprKind::Int(_) if number => format!(".Int({text})"),
            ExprKind::Num(_) if number => format!(".Num({text})"),
            ExprKind::Duration(_) if number => format!(".Duration({text})"),
            ExprKind::Unary(Unary::Minus, of) if number => match of.kind {
                ExprKind::Int(_) => format!(".Int({text})"),
                ExprKind::Num(_) => format!(".Num({text})"),
                ExprKind::Duration(_) => format!(".Duration({text})"),
                _ => ".Unknown".into(),
            },
            ExprKind::Text(pieces) => {
                let pieces = pieces.iter().map(|it| match it {
                    Piece::Text(text) => Some(&**text),
                    Piece::Value(_) => None,
                });
                match pieces.collect::<Option<String>>() {
                    Some(text) => format!(".Text({})", quoted(text)),
                    None => ".Unknown".into(),
                }
            }
            ExprKind::Case { case, .. } => match &value.ty {
                Type::Named(id, _) => match &self.app.decls[*id].kind {
                    DeclKind::Enum { cases, .. } => {
                        format!(".Case({})", quoted(&cases[*case].name))
                    }
                    _ => ".Unknown".into(),
                },
                _ => ".Unknown".into(),
            },
            _ => ".Unknown".into(),
        }
    }

    /// Asks all questions. A function that stopped isn't asked again: one that never ends would take its whole time at each.
    fn answers(&mut self, made: &[Written], run: Runs) -> Vec<Answer> {
        const BATCH: usize = 64;
        let mut text = std::mem::take(&mut self.shapes.out);
        let module = self.sources[self.home].name;
        let files = used_by(self.sources, self.home);
        let alone = files.iter().position(|&at| at == self.home);
        let alone = alone.expect("it's the first of them");
        let mut sees = vec![];
        let mut seen_by = HashSet::new();
        for (at, (by, question)) in self.questions.iter().enumerate() {
            let name = &self.app.decls[*by].name;
            text += &format!(
                "fn check_{at}() -> [UseWarning] {{ return {module}.{name}({question}) }}\n"
            );
            if seen_by.insert(*by) {
                sees.push(Seen {
                    module: module.to_string(),
                    name: name.clone(),
                    file: alone,
                });
            }
        }
        let batches = self.questions.len().div_ceil(BATCH);
        // One that changes state would find what it did at the last use.
        let changes = |by: &Id| match &self.app.decls[*by].kind {
            DeclKind::Fn(function) => function.does.changes,
            _ => true,
        };
        let together = self.questions.len() > 4 && !seen_by.iter().any(changes);
        if together {
            for batch in 0..batches {
                let start = batch * BATCH;
                let end = (start + BATCH).min(self.questions.len());
                text += &format!(
                    "fn check_batch_{batch}() -> [[UseWarning]] {{\n  var all: [[UseWarning]] = []\n"
                );
                for at in start..end {
                    text += &format!("  all.push(check_{at}())\n");
                }
                text += "  return all\n}\n";
            }
        }
        let sources: Vec<Source> = files.iter().map(|&at| self.sources[at]).collect();
        let mut around = vec![Written {
            name: "check".into(),
            text,
            home: None,
            sees,
            of: String::new(),
            used_as: vec![],
        }];
        around.extend(names_for(&files, self.sources.len(), made));
        let checked = check_helper(&sources, &around);
        let nothing = |errors: &[Error]| {
            let why = errors.iter().find(|it| !it.warning);
            let why = why.map_or("it can't run".into(), |it| it.message.clone());
            let stopped = || Stopped {
                why: why.clone(),
                place: None,
            };
            self.questions.iter().map(|_| Err(stopped())).collect()
        };
        let Some(app) = &checked.app else {
            return nothing(&checked.errors);
        };
        let own: HashMap<&str, Id> = app
            .decls
            .iter()
            .enumerate()
            .filter(|(_, it)| it.file == files.len())
            .map(|(id, it)| (it.name.as_str(), id))
            .collect();
        // Each batch in one VM start, and one after the other if anything is wrong with one of them.
        if together {
            let batch_starts: Vec<Id> = (0..batches)
                .map(|batch| own[format!("check_batch_{batch}").as_str()])
                .collect();
            if let Ok(built) = build_fast(app, &batch_starts)
                && built.runs.iter().all(|it| it.func.is_ok())
            {
                let mut all: Vec<Answer> = Vec::with_capacity(self.questions.len());
                let mut ok = true;
                for (batch, start) in built.runs.iter().enumerate() {
                    let count = ((batch + 1) * BATCH).min(self.questions.len()) - batch * BATCH;
                    match run(&built, &start.start) {
                        Ok(given) => match given.as_slice() {
                            [Value::List(groups)] if groups.len() == count => {
                                for group in groups {
                                    let answer = said(std::slice::from_ref(group));
                                    ok &= answer.is_ok();
                                    all.push(answer);
                                }
                            }
                            _ => {
                                ok = false;
                                break;
                            }
                        },
                        Err(_) => {
                            ok = false;
                            break;
                        }
                    }
                }
                if ok {
                    return all;
                }
            }
        }
        let starts: Vec<Id> = (0..self.questions.len())
            .map(|at| own[format!("check_{at}").as_str()])
            .collect();
        let built = match build_fast(app, &starts) {
            Ok(built) => built,
            Err(errors) => return nothing(&errors),
        };
        let mut stopped: BTreeMap<Id, String> = BTreeMap::new();
        let questions = self.questions.iter().zip(&built.runs);
        let answers = questions.map(|((by, _), start)| {
            if let Some(why) = stopped.get(by) {
                return Err(Stopped {
                    why: why.clone(),
                    place: None,
                });
            }
            let given = match &start.func {
                Ok(_) => run(&built, &start.start),
                Err(errors) => Err(Stopped {
                    why: errors
                        .first()
                        .map_or(String::new(), |it| it.message.clone()),
                    place: None,
                }),
            };
            let answer = given.and_then(|given| said(&given)).map_err(|mut it| {
                it.place = it.place.filter(|place| place.file < files.len());
                if let Some(place) = &mut it.place {
                    place.file = files[place.file];
                }
                it
            });
            if let Err(it) = &answer {
                stopped.insert(*by, it.why.clone());
            }
            answer
        });
        answers.collect()
    }

    /// The warning at the place in the app.
    fn error(&self, found: &Found, said: &Said) -> Error {
        let text = self.sources[found.file].text;
        let plugin = self.sources[self.home].name;
        let mut error = Error {
            code: format!("{plugin}/{}", said.code).into(),
            warning: true,
            file: found.file,
            span: found.span,
            message: said.message.clone(),
            fix: said.fix.clone(),
            ..Error::default()
        };
        let name = &self.app.decls[found.of].name;
        let input = said.input.as_ref();
        let input = input.and_then(|name| found.inputs.iter().find(|it| it.0 == name));
        // Where `write` goes, and how that is said.
        let (place, how) = match (input, &said.write) {
            (Some((_, Given::Written(value))), write) => {
                error.span = value.span;
                (Some(value.span), write.clone())
            }
            (Some((name, _)), write) => (None, write.as_ref().map(|it| format!("{name}: {it}"))),
            (None, write) => {
                let place = name_in(text, found.span, name);
                let before = place.map_or("", |it| &text[found.span.start..it.start]);
                let how = write.as_ref().map(|it| format!("{before}{it}"));
                (place, how)
            }
        };
        if let Some((write, span)) = said.write.as_ref().zip(place) {
            let changed = [&text[..span.start], write, &text[span.end..]].concat();
            // Nobody wants a change after which the file can't be read.
            if !crate::read(&changed).errors.is_empty() {
                return error;
            }
            error.edits.push(Edit {
                file: found.file,
                span,
                text: write.clone(),
            });
        }
        if error.fix.is_none() {
            error.fix = how.map(|how| format!("write `{how}`"));
        }
        error
    }

    /// The function had a bug or never ended.
    fn stopped(&self, found: &Found, stopped: &Stopped) -> Error {
        let plugin = self.sources[self.home].name;
        let by = &self.app.decls[self.app.checked_by[&found.of]].name;
        let used = self.app.path(found.of);
        let note = stopped.place.as_ref().map(|place| Note {
            file: place.file,
            span: place.span,
            message: format!("`{by}` stopped here"),
        });
        Error {
            code: format!("{plugin}/0").into(),
            warning: true,
            file: found.file,
            span: found.span,
            message: format!("Nobody looks at the uses of `{used}`: {}", stopped.why),
            fix: Some(format!(
                "tell the author of `{plugin}`, or write `ignore {plugin}/0` in `app.drip`. Your code can be right"
            )),
            notes: note.into_iter().collect(),
            ..Error::default()
        }
    }
}

fn types_of(ty: &Type) -> &[Type] {
    match ty {
        Type::Named(_, types) => types,
        _ => &[],
    }
}

/// Where the name of what is used stands, in `http.load("/stops")`. Nothing after a value, as in `page.load()`.
fn name_in(text: &str, span: Span, name: &str) -> Option<Span> {
    let used = &text[span.start..span.end];
    let end = used.find(|c: char| !c.is_ascii_alphanumeric() && !"_.".contains(c));
    let path = &used[..end.unwrap_or(used.len())];
    let end = span.start + path.len();
    (path.rsplit('.').next() == Some(name)).then(|| Span {
        start: end - name.len(),
        end,
    })
}

/// The list of warnings that the function gave.
fn said(given: &[Value]) -> Answer {
    let wrong = |why: String| Err(Stopped { why, place: None });
    let [Value::List(all)] = given else {
        return wrong("it gave no list".into());
    };
    let mut warnings = vec![];
    for one in all.iter().take(MOST) {
        let Value::Record(fields) = one else {
            return wrong("it gave no warning".into());
        };
        let text = |at: usize| match fields.get(at) {
            Some(Value::Text(text)) => Some(cut(text)),
            _ => None,
        };
        let code = match fields.first() {
            Some(Value::Int(code)) if *code > 0 => *code,
            _ => return wrong("the code of a warning is a number from 1 on".into()),
        };
        warnings.push(Said {
            code,
            message: text(1).unwrap_or_default(),
            input: text(2),
            fix: text(3),
            write: text(4),
        });
    }
    Ok(warnings)
}

/// One line, without what could do something to a terminal.
fn cut(text: &str) -> String {
    let clean = text.chars().map(|c| if c.is_control() { ' ' } else { c });
    clean.take(LONGEST).collect()
}
