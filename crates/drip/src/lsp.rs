//! `drip lsp`: answers an editor over standard input and output, with the compiler that `drip check` uses. `docs/editor.md` says how.

mod wire;

use crate::app::{App, Open, home_of, load_open};
use crate::json::{self, list, text};
use crate::maker;
use crate::release::Kept;
use drip_compiler::environment::{self, Mode};
use drip_compiler::{
    Choice, Edit, Error, Home, IN_TEXTS, NOT_YET, Outline, Renames, Span, check_types, choices,
    format, meaning, outline, rest, uses,
};
use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, channel};
use wire::{Json, Places, path_of, receive, send, uri_of};

/// Numbers of the protocol for what went wrong.
const NO_JSON: i32 = -32700;
const NO_METHOD: i32 = -32601;
const NOT_BEGUN: i32 = -32002;
const REFUSED: i32 = -32803;
const CANCELLED: i32 = -32800;

/// The messages of the editor in their order. Nothing for one that is no JSON.
struct Input {
    comes: Receiver<Option<Json>>,
    queue: VecDeque<Option<Json>>,
    ended: bool,
}

impl Input {
    /// Takes in what has come, and says whether something waits.
    fn waits(&mut self) -> bool {
        self.queue.extend(self.comes.try_iter());
        !self.queue.is_empty()
    }

    fn next(&mut self) -> Option<Option<Json>> {
        if !self.waits() {
            return self.comes.recv().ok();
        }
        self.queue.pop_front()
    }

    /// Whether this question was still waiting.
    fn cancel(&mut self, id: &Json) -> bool {
        let asks = |it: &Option<Json>| it.as_ref().is_some_and(|it| it.get("id") == id);
        let at = self.queue.iter().position(asks);
        at.is_some_and(|at| self.queue.remove(at).is_some())
    }
}

/// What the editor shows of an app.
#[derive(Default)]
struct Shown {
    /// Each file with its messages, as they were sent.
    all: Messages,
    /// Those of the second step, for as long as the next one isn't done.
    later: Messages,
}

type Messages = BTreeMap<String, Vec<String>>;

type Answer = Result<String, String>;

struct Server {
    open: Open,
    /// As the editor writes them.
    uris: HashMap<PathBuf, String>,
    /// By the folder of the app.
    apps: BTreeMap<PathBuf, Shown>,
    /// The apps that something has changed in.
    changed: BTreeSet<PathBuf>,
    /// For files that are nowhere else, such as the one of the language.
    folder: PathBuf,
    /// The editor can put the cursor between `( )`.
    snippets: bool,
    /// It can say when something else changes a file.
    watches: bool,
}

/// Goes on until the editor says that it's over. Gives whether it did.
pub fn serve() -> bool {
    let (sender, comes) = channel();
    std::thread::spawn(move || {
        let mut from = std::io::stdin().lock();
        while let Some(message) = receive(&mut from) {
            if sender.send(Json::read(&message)).is_err() {
                return;
            }
        }
    });
    let mut input = Input {
        comes,
        queue: VecDeque::new(),
        ended: false,
    };
    let folder = std::env::temp_dir().join(format!("drip-lsp-{}", std::process::id()));
    let mut server = Server {
        open: Open::new(),
        uris: HashMap::new(),
        apps: BTreeMap::new(),
        changed: BTreeSet::new(),
        folder,
        snippets: false,
        watches: false,
    };
    let good = server.run(&mut input).is_ok() && input.ended;
    let _ = std::fs::remove_dir_all(&server.folder);
    good
}

/// The files of an app, to say where something is in them.
struct Files<'a> {
    /// The sources, what was made for types, and then the texts. What was made is no file for an editor.
    all: Vec<(Option<String>, Places<'a>)>,
    made: usize,
}

impl Server {
    /// An error is an editor that doesn't listen any more.
    fn run(&mut self, input: &mut Input) -> std::io::Result<()> {
        let mut begun = false;
        loop {
            if !input.waits()
                && let Some(home) = self.changed.pop_first()
            {
                self.check(&home, input)?;
                if !input.waits() && self.changed.is_empty() {
                    rest();
                }
                continue;
            }
            let Some(message) = input.next() else {
                return Ok(());
            };
            let Some(message) = message else {
                send(&failed(&Json::Null, NO_JSON, "This is no JSON"))?;
                continue;
            };
            let (id, params) = (message.get("id"), message.get("params"));
            let Some(method) = message.get("method").text() else {
                // The answer to a question of the server, which only asked to be told of changes.
                continue;
            };
            let asks = *id != Json::Null;
            match method {
                "exit" => return Ok(()),
                "initialize" => {
                    begun = true;
                    self.begin(params);
                    send(&answer(id, CAN))?;
                }
                _ if !begun || input.ended => {
                    if asks {
                        send(&failed(
                            id,
                            NOT_BEGUN,
                            "`initialize` comes first, and nothing after `shutdown`",
                        ))?;
                    }
                }
                "shutdown" => {
                    input.ended = true;
                    send(&answer(id, "null"))?;
                }
                "initialized" if self.watches => send(WATCH)?,
                "$/cancelRequest" => {
                    let id = params.get("id");
                    if input.cancel(id) {
                        send(&failed(id, CANCELLED, "The editor didn't need it any more"))?;
                    }
                }
                _ if asks => match self.ask(method, params) {
                    Some(Ok(result)) => send(&answer(id, &result))?,
                    Some(Err(why)) => send(&failed(id, REFUSED, &why))?,
                    None => send(&failed(id, NO_METHOD, "The server doesn't know this"))?,
                },
                _ => self.hear(method, params)?,
            }
        }
    }

    fn begin(&mut self, params: &Json) {
        let can = params.get("capabilities");
        let item = can
            .get("textDocument")
            .get("completion")
            .get("completionItem");
        self.snippets = item.get("snippetSupport").is_true();
        let files = can.get("workspace").get("didChangeWatchedFiles");
        self.watches = files.get("dynamicRegistration").is_true();
    }

    /// Something that the editor tells.
    fn hear(&mut self, method: &str, params: &Json) -> std::io::Result<()> {
        if method == "workspace/didChangeWatchedFiles" {
            return self.refresh();
        }
        let document = params.get("textDocument");
        let uri = document.get("uri").text().unwrap_or("");
        let Some(path) = path_of(uri).filter(|it| !it.starts_with(&self.folder)) else {
            return Ok(());
        };
        match method {
            "textDocument/didOpen" => {
                let text = document.get("text").text().unwrap_or("").to_string();
                self.uris.insert(path.clone(), uri.to_string());
                self.open.insert(path.clone(), text);
            }
            "textDocument/didChange" => {
                let Some(text) = self.open.get_mut(&path) else {
                    return Ok(());
                };
                for change in params.get("contentChanges").list() {
                    let new = change.get("text").text().unwrap_or("");
                    match Places::new(text).span(change.get("range")) {
                        Some(span) => text.replace_range(span.start..span.end, new),
                        None => *text = new.to_string(),
                    }
                }
            }
            "textDocument/didClose" => {
                self.open.remove(&path);
                self.uris.remove(&path);
                return self.refresh();
            }
            "textDocument/didSave" => {}
            _ => return Ok(()),
        }
        if method == "textDocument/didOpen"
            && (path.ends_with("main.drip") || path.ends_with("app.drip"))
        {
            return self.refresh();
        }
        let home = home(&path, &self.open);
        self.apps.entry(home.clone()).or_default();
        self.changed.insert(home);
        Ok(())
    }

    /// Moving an entry file can change which app owns an open document.
    fn refresh(&mut self) -> std::io::Result<()> {
        let homes: BTreeSet<_> = self.open.keys().map(|p| home(p, &self.open)).collect();
        let gone: Vec<_> = self
            .apps
            .keys()
            .filter(|p| !homes.contains(*p))
            .cloned()
            .collect();
        for folder in gone {
            self.publish(&folder, Messages::new())?;
            self.apps.remove(&folder);
        }
        for folder in &homes {
            self.apps.entry(folder.clone()).or_default();
        }
        self.changed = homes;
        Ok(())
    }

    fn uri(&self, path: &str) -> String {
        let path = Path::new(path);
        self.uris.get(path).cloned().unwrap_or_else(|| uri_of(path))
    }

    fn files<'a>(&self, app: &'a App) -> Files<'a> {
        let file = |it: &'a crate::app::File| (Some(self.uri(&it.path)), Places::new(&it.text));
        let mut all: Vec<_> = app.files.iter().map(file).collect();
        let made = app.made.get().map_or(&[][..], |it| it);
        all.extend(made.iter().map(|it| (None, Places::new(&it.text))));
        all.extend(app.texts.iter().map(file));
        Files {
            all,
            made: app.files.len(),
        }
    }

    // What is wrong.

    /// Says what is wrong in an app. The second half waits when there is something else to do.
    fn check(&mut self, home: &Path, input: &mut Input) -> std::io::Result<()> {
        let app = match load_open(home, &self.open) {
            Ok(app) if app.files.is_empty() => return self.publish(home, Messages::new()),
            Ok(app) => app,
            Err(problem) => {
                let mut messages = Messages::new();
                let range = Places::new("").range(Span::default());
                let why = text(&problem.message);
                for path in problem.paths {
                    let uri = self.uri(&path.to_string_lossy());
                    messages.insert(uri, vec![format!(r#"{{"range":{range},"severity":1,"code":"E001","source":"drip","message":{why}}}"#)]);
                }
                return self.publish(home, messages);
            }
        };
        let sources = app.sources();
        let env_inputs = app.env_inputs(Mode::Build, false);
        let begun =
            environment::with_inputs(env_inputs.clone(), || check_types(&sources, &maker::run));
        let good = begun.is_good();
        let mut first = Messages::new();
        if good {
            first = self.messages(&app, begun.errors());
            let mut all = first.clone();
            if let Some(shown) = self.apps.get(home) {
                for (uri, later) in &shown.later {
                    all.entry(uri.clone())
                        .or_default()
                        .extend(later.iter().cloned());
                }
            }
            self.publish(home, all)?;
            if input.waits() {
                self.changed.insert(home.to_path_buf());
                return Ok(());
            }
        }
        let (typed, mut errors) = app.translated(environment::with_inputs(env_inputs, || {
            begun.finish(&maker::run)
        }));
        if let Some(typed) = typed {
            errors.extend(app.more(&typed));
        }
        let all = self.messages(&app, &errors);
        if good && let Some(shown) = self.apps.get_mut(home) {
            shown.later = all.clone();
            for (uri, later) in &mut shown.later {
                let first = first.get(uri);
                later.retain(|it| !first.is_some_and(|first| first.contains(it)));
            }
        }
        self.publish(home, all)
    }

    fn messages(&self, app: &App, errors: &[Error]) -> Messages {
        let files = self.files(app);
        let mut all = Messages::new();
        for error in errors {
            if let Some((uri, message)) = files.message(error) {
                all.entry(uri).or_default().push(message);
            }
        }
        all
    }

    /// Sends the messages of the files that have other ones now.
    fn publish(&mut self, home: &Path, all: Messages) -> std::io::Result<()> {
        let Some(shown) = self.apps.get_mut(home) else {
            return Ok(());
        };
        let before = std::mem::replace(&mut shown.all, all);
        let gone = before.keys().filter(|it| !shown.all.contains_key(*it));
        let none = vec![];
        let gone = gone.map(|uri| (uri, &none));
        for (uri, messages) in shown.all.iter().chain(gone) {
            if before.get(uri) != Some(messages) {
                let (uri, messages) = (text(uri), messages.join(","));
                tell(
                    "textDocument/publishDiagnostics",
                    &format!("{{\"uri\":{uri},\"diagnostics\":[{messages}]}}"),
                )?;
            }
        }
        Ok(())
    }

    // What the editor asks.

    /// Nothing for a question that the server doesn't know.
    fn ask(&mut self, method: &str, params: &Json) -> Option<Answer> {
        let known = [
            "textDocument/hover",
            "textDocument/definition",
            "textDocument/references",
            "textDocument/prepareRename",
            "textDocument/rename",
            "textDocument/completion",
            "textDocument/formatting",
            "textDocument/documentSymbol",
            "textDocument/codeAction",
        ];
        if !known.contains(&method) {
            return None;
        }
        let answer = self.asked(method, params);
        Some(answer.unwrap_or(Ok("null".into())))
    }

    /// Nothing where there is nothing to say.
    fn asked(&mut self, method: &str, params: &Json) -> Option<Answer> {
        let path = path_of(params.get("textDocument").get("uri").text()?)?;
        let own = self.open.get(&path)?;
        match method {
            "textDocument/formatting" => return Some(Ok(formatted(own))),
            "textDocument/documentSymbol" => {
                let places = Places::new(own);
                return Some(Ok(symbols(&outline(own), &places)));
            }
            _ => {}
        }
        let mut app = load_open(&home(&path, &self.open), &self.open).ok()?;
        let file = app
            .files
            .iter()
            .position(|it| Path::new(&it.path) == path)?;
        if method == "textDocument/codeAction" {
            return Some(Ok(self.fixes(&mut app, file, params)?));
        }
        let (sources, files) = (app.sources(), self.files(&app));
        let at = files.all[file].1.byte_of(params.get("position"))?;
        let run = &maker::run;
        let env_inputs = app.env_inputs(Mode::Build, false);
        environment::with_inputs(env_inputs, || {
            Some(Ok(match method {
                "textDocument/hover" => {
                    let it = meaning(&sources, file, at, run)?;
                    let range = files.all[file].1.range(it.span);
                    let shown = it.text.map(|it| format!("```drip\n{it}\n```\n"));
                    let may = it.may.map_or(String::new(), |it| format!(". It {it}"));
                    let doc = it.doc.map_or(String::new(), |it| format!("\n\n{it}"));
                    let shown = format!("{}{}{may}{doc}", shown.unwrap_or_default(), it.what);
                    format!(
                        "{{\"contents\":{{\"kind\":\"markdown\",\"value\":{}}},\"range\":{range}}}",
                        text(&shown)
                    )
                }
                "textDocument/definition" => match meaning(&sources, file, at, run)?.made? {
                    Home::Given(file, span) => files.location(file, span)?,
                    Home::Other(name, code, span) => {
                        let uri = text(&uri_of(&self.write(&name, &code)?));
                        let range = Places::new(&code).range(span);
                        format!("{{\"uri\":{uri},\"range\":{range}}}")
                    }
                },
                "textDocument/references" => {
                    let with = params.get("context").get("includeDeclaration").is_true();
                    let all = uses(&sources, file, at, run).into_iter();
                    let all = all.filter(|it| with || !it.made);
                    list(all.filter_map(|it| files.location(it.file, it.span)))
                }
                "textDocument/completion" => {
                    let own = &app.files[file].text;
                    let names = used_names(&app, file, own, at);
                    let all = names.unwrap_or_else(|| choices(&sources, file, at, run));
                    self.items(&all, own, at)
                }
                _ => {
                    let released = match released(&app.folder) {
                        Ok(released) => released,
                        Err(why) => return Some(Err(why)),
                    };
                    let texts = app.languages();
                    let renames = Renames {
                        sources: &sources,
                        texts: &texts,
                        released: &released,
                        run,
                    };
                    if method == "textDocument/prepareRename" {
                        match renames.at(file, at) {
                            Ok(span) => files.all[file].1.range(span),
                            Err(why) => return Some(Err(why)),
                        }
                    } else {
                        let renamed = match renames.to(file, at, params.get("newName").text()?) {
                            Ok(renamed) => renamed,
                            Err(why) => return Some(Err(why)),
                        };
                        if !renamed.also.is_empty() {
                            let all = renamed.also.join("`, `");
                            let why = format!(
                                "`{all}` writes this name into a text, so that text is another one now"
                            );
                            tell(
                                "window/showMessage",
                                &format!("{{\"type\":3,\"message\":{}}}", text(&why)),
                            )
                            .ok()?;
                        }
                        files.changes(&renamed.edits)
                    }
                }
            }))
        })
    }

    /// Writes a file that is only there to be looked at.
    fn write(&self, name: &str, code: &str) -> Option<PathBuf> {
        if !self.folder.is_dir() {
            // It fails when somebody else has made it.
            std::fs::create_dir(&self.folder).ok()?;
        }
        let name = name.replace(|c: char| !c.is_alphanumeric() && c != '.', "_");
        let path = self.folder.join(format!("{name}.drip"));
        if std::fs::read_to_string(&path).is_ok_and(|it| it == code) {
            return Some(path);
        }
        let _ = std::fs::remove_file(&path);
        std::fs::write(&path, code).ok()?;
        let mut may = std::fs::metadata(&path).ok()?.permissions();
        may.set_readonly(true);
        std::fs::set_permissions(&path, may).ok()?;
        Some(path)
    }

    /// The changes that come with the mistakes in a range, and all of `drip fix` when the user asks for actions.
    fn fixes(&self, app: &mut App, file: usize, params: &Json) -> Option<String> {
        let (typed, mut errors) = app.check();
        if let Some(typed) = typed {
            errors.extend(app.more(&typed));
        }
        let files = self.files(app);
        let asked = files.all[file].1.span(params.get("range"))?;
        let context = params.get("context");
        let only: Vec<&str> = context
            .get("only")
            .list()
            .iter()
            .filter_map(Json::text)
            .collect();
        // `source` asks for `source.fixAll` too.
        let wants = |kind: &str| {
            only.is_empty()
                || only
                    .iter()
                    .any(|it| kind == *it || kind.starts_with(&format!("{it}.")))
        };
        let mut all = vec![];
        let here = |it: &&Error| {
            it.file == file
                && it.code != IN_TEXTS
                && it.span.start <= asked.end
                && asked.start <= it.span.end
        };
        if wants("quickfix") {
            for error in errors.iter().filter(here).filter(|it| !it.edits.is_empty()) {
                let title = text(error.fix.as_deref().unwrap_or(&error.message));
                let (_, message) = files.message(error)?;
                let edit = files.changes(&error.edits);
                all.push(format!("{{\"title\":{title},\"kind\":\"quickfix\",\"isPreferred\":true,\"diagnostics\":[{message}],\"edit\":{edit}}}"));
            }
        }
        // An editor also asks by itself, for the lamp beside a line. This is too much work for that.
        let by_itself = context.get("triggerKind").number() == Some(2);
        if wants("source.fixAll") && !by_itself && errors.iter().any(|it| !it.edits.is_empty()) {
            let fixed = app.fixed(&self.open).ok()?;
            let files = self.files(app);
            let edits = fixed.into_iter().enumerate().zip(&app.files);
            let edits = edits.filter(|((_, new), old)| *new != old.text);
            let edits = edits.map(|((file, text), old)| {
                let span = Span {
                    start: 0,
                    end: old.text.len(),
                };
                Edit { file, span, text }
            });
            let edit = files.changes(&edits.collect::<Vec<_>>());
            all.push(format!("{{\"title\":\"Make all changes that have only one right answer\",\"kind\":\"source.fixAll\",\"edit\":{edit}}}"));
        }
        Some(list(all.into_iter()))
    }

    /// What can stand at this place, as the editor wants it.
    fn items(&self, all: &[Choice], own: &str, at: usize) -> String {
        let is_word = |c: char| c.is_alphanumeric() || c == '_';
        let start = own[..at].trim_end_matches(is_word).len();
        let places = Places::new(own);
        let items = all.iter().enumerate().map(|(turn, it)| {
            // The dot of `.Tue` can be there already.
            let dot = it.name.starts_with('.') && own[..start].ends_with('.');
            let range = places.range(Span { start: start - usize::from(dot), end: at });
            let name = it.name.strip_suffix("(..)");
            let called = name.is_some() && self.snippets && !own[at..].starts_with('(');
            let name = name.unwrap_or(&it.name);
            let (new, form) = if called { (format!("{name}($0)"), 2) } else { (name.to_string(), 1) };
            let doc = json::or_null(it.doc.as_deref());
            let doc = if it.doc.is_some() { format!(",\"documentation\":{{\"kind\":\"markdown\",\"value\":{doc}}}") } else { String::new() };
            format!(
                "{{\"label\":{},\"kind\":{},\"detail\":{},\"sortText\":\"{turn:05}\",\"filterText\":{},\"insertTextFormat\":{form},\"textEdit\":{{\"range\":{range},\"newText\":{}}}{doc}}}",
                text(&it.name),
                kind_of_item(it.kind),
                text(&it.ty),
                text(name),
                text(&new)
            )
        });
        list(items)
    }
}

impl Files<'_> {
    fn location(&self, file: usize, span: Span) -> Option<String> {
        let (uri, places) = self.all.get(file)?;
        let (uri, range) = (text(uri.as_ref()?), places.range(span));
        Some(format!("{{\"uri\":{uri},\"range\":{range}}}"))
    }

    /// The file and what stands there. What is wrong in something that was made is said where the app asks for it.
    fn message(&self, error: &Error) -> Option<(String, String)> {
        let own = |file: usize| self.all.get(file).is_some_and(|it| it.0.is_some());
        let (file, span) = if own(error.file) {
            (error.file, error.span)
        } else {
            let note = error.notes.iter().rev().find(|it| own(it.file))?;
            (note.file, note.span)
        };
        let (uri, places) = &self.all[file];
        let notes = error.notes.iter().filter_map(|it| {
            let (place, said) = (self.location(it.file, it.span)?, text(&it.message));
            Some(format!("{{\"location\":{place},\"message\":{said}}}"))
        });
        let mut said = error.message.clone();
        if let Some(fix) = &error.fix {
            said += &format!("\nFix: {fix}");
        }
        // As in `drip check --json`: what can't run yet is no mistake either.
        let severity = if error.warning || error.code == NOT_YET {
            2
        } else {
            1
        };
        let message = format!(
            "{{\"range\":{},\"severity\":{severity},\"code\":{},\"source\":\"drip\",\"message\":{},\"relatedInformation\":{}}}",
            places.range(span),
            text(&error.code),
            text(&said),
            list(notes)
        );
        Some((uri.clone()?, message))
    }

    /// Changes in the sources, and in the texts that count on after those.
    fn changes(&self, edits: &[Edit]) -> String {
        let mut all: BTreeMap<&str, Vec<String>> = BTreeMap::new();
        for edit in edits {
            let made = self.all.iter().filter(|it| it.0.is_none()).count();
            let file = if edit.file < self.made {
                edit.file
            } else {
                edit.file + made
            };
            let Some((Some(uri), places)) = self.all.get(file) else {
                continue;
            };
            let (range, new) = (places.range(edit.span), text(&edit.text));
            all.entry(uri)
                .or_default()
                .push(format!("{{\"range\":{range},\"newText\":{new}}}"));
        }
        let all = all
            .iter()
            .map(|(uri, edits)| format!("{}:[{}]", text(uri), edits.join(",")));
        format!("{{\"changes\":{{{}}}}}", all.collect::<Vec<_>>().join(","))
    }
}

/// What the server can do.
const CAN: &str = r#"{"capabilities":{"positionEncoding":"utf-16","textDocumentSync":{"openClose":true,"change":2,"save":true},"hoverProvider":true,"definitionProvider":true,"referencesProvider":true,"renameProvider":{"prepareProvider":true},"completionProvider":{"triggerCharacters":["."]},"documentFormattingProvider":true,"documentSymbolProvider":true,"codeActionProvider":{"codeActionKinds":["quickfix","source.fixAll"]}},"serverInfo":{"name":"drip"}}"#;

/// Asks to be told when something else changes a file.
const WATCH: &str = r#"{"jsonrpc":"2.0","id":"watch","method":"client/registerCapability","params":{"registrations":[{"id":"files","method":"workspace/didChangeWatchedFiles","registerOptions":{"watchers":[{"globPattern":"**/*.drip"},{"globPattern":"**/texts/*.txt"},{"globPattern":"**/.env"},{"globPattern":"**/.gitignore"}]}}]}}"#;

fn answer(id: &Json, result: &str) -> String {
    format!(
        "{{\"jsonrpc\":\"2.0\",\"id\":{},\"result\":{result}}}",
        id.write()
    )
}

fn failed(id: &Json, code: i32, why: &str) -> String {
    let (id, why) = (id.write(), text(why));
    format!("{{\"jsonrpc\":\"2.0\",\"id\":{id},\"error\":{{\"code\":{code},\"message\":{why}}}}}")
}

fn tell(method: &str, params: &str) -> std::io::Result<()> {
    send(&format!(
        "{{\"jsonrpc\":\"2.0\",\"method\":\"{method}\",\"params\":{params}}}"
    ))
}

/// The folder of the app of a file, which can also be one of its texts.
fn home(path: &Path, open: &Open) -> PathBuf {
    let folder = path.parent().filter(|it| it.ends_with("texts"));
    let texts = folder.filter(|_| path.extension().is_some_and(|it| it == "txt"));
    match texts.and_then(Path::parent) {
        Some(home) => home.to_path_buf(),
        None => home_of(path, open).0,
    }
}

/// What releases have saved on phones.
fn released(home: &Path) -> Result<Vec<String>, String> {
    let folder = home.join("release");
    if !folder.is_dir() {
        return Ok(vec![]);
    }
    let kept = Kept::read(&folder).map_err(|why| {
        let why: Vec<String> = why.iter().map(|it| it.to_string()).collect();
        format!("What phones have saved can't be read: {}", why.join(". "))
    })?;
    Ok(kept.saved())
}

/// The files that a `use` can name. Nothing when the place isn't in one.
fn used_names(app: &App, file: usize, own: &str, at: usize) -> Option<Vec<Choice>> {
    let line = own[..at].rsplit('\n').next()?;
    let begun = line.strip_prefix("use ")?;
    if !begun.chars().all(|c| c.is_alphanumeric() || c == '_') {
        return None;
    }
    let names = |files: &BTreeMap<String, PathBuf>, what: &str| {
        files
            .keys()
            .filter(|name| **name != app.files[file].name)
            .map(|name| Choice {
                name: name.clone(),
                ty: what.into(),
                kind: "file",
                doc: None,
                fits: true,
            })
            .collect::<Vec<_>>()
    };
    let mut all = names(&app.index.files, "a file of the app");
    all.extend(names(&app.index.plugins, "a plugin"));
    all.sort_by(|a, b| a.name.cmp(&b.name));
    Some(all)
}

/// The lines that `drip fmt` changes, from the first one to the last. So the cursor stays where it is in all others.
fn formatted(own: &str) -> String {
    let Ok(new) = format(own) else {
        // The mistakes are there already.
        return "[]".into();
    };
    if new == own {
        return "[]".into();
    }
    let same = |a: &mut dyn Iterator<Item = &str>, b: &mut dyn Iterator<Item = &str>| -> usize {
        a.zip(b)
            .take_while(|(a, b)| a == b)
            .map(|it| it.0.len())
            .sum()
    };
    let start = same(
        &mut own.split_inclusive('\n'),
        &mut new.split_inclusive('\n'),
    );
    let (old_rest, new_rest) = (&own[start..], &new[start..]);
    let end = same(
        &mut old_rest.split_inclusive('\n').rev(),
        &mut new_rest.split_inclusive('\n').rev(),
    );
    let span = Span {
        start,
        end: own.len() - end,
    };
    let range = Places::new(own).range(span);
    let new = text(&new_rest[..new_rest.len() - end]);
    format!("[{{\"range\":{range},\"newText\":{new}}}]")
}

fn symbols(all: &[Outline], places: &Places) -> String {
    list(all.iter().map(|it| {
        let kind = match it.kind {
            "fn" => 12,
            "type" => 23,
            "enum" => 10,
            "case" => 22,
            "field" => 8,
            "rule" => 17,
            "effect" => 11,
            "event" | "on" => 24,
            "scope" => 3,
            "screen" | "view" => 5,
            "let" | "env" => 14,
            "test" | "always" => 6,
            _ => 13,
        };
        let name = if it.name.is_empty() { it.kind } else { &it.name };
        format!(
            "{{\"name\":{},\"detail\":\"{}\",\"kind\":{kind},\"range\":{},\"selectionRange\":{},\"children\":{}}}",
            text(name),
            it.kind,
            places.range(it.span),
            places.range(it.at),
            symbols(&it.inside, places)
        )
    }))
}

fn kind_of_item(kind: &str) -> u8 {
    match kind {
        "function" => 3,
        "field" | "member" => 5,
        "view" | "screen" => 7,
        "effect" => 8,
        "file" | "scope" => 9,
        "look" | "theme" => 12,
        "enum" => 13,
        "word" => 14,
        "case" => 20,
        "let" | "env" => 21,
        "type" | "record" | "handle" => 22,
        "generic" => 25,
        _ => 6,
    }
}
