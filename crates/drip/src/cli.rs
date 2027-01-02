//! What can be written after `drip`. The first line of each comment stands in the list that `drip` alone shows, and all of it in
//! `drip help <command>`.

use crate::complete::{
    app_files, catalog_plugins, channels, codes, commands, docs_names, installed_plugins,
    manifests, releases, switches, test_files, tests, topics,
};
use crate::paint;
use crate::sim::parse_duration;
use clap::builder::styling::{AnsiColor, Styles};
use clap::error::{ContextKind, ContextValue};
use clap::{ArgAction, Args, CommandFactory, FromArgMatches, Parser, Subcommand, ValueEnum};
use clap::{ValueHint, builder::NonEmptyStringValueParser};
use drip_engine::release::Weight;
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Duration;

#[derive(Parser)]
#[command(name = "drip", version = env!("DRIP_VERSION"), disable_help_subcommand = true)]
#[command(max_term_width = 100, styles = STYLES)]
struct Drip {
    #[command(subcommand)]
    command: Command,
}

const STYLES: Styles = Styles::styled()
    .header(paint::HEAD)
    .usage(paint::HEAD)
    .literal(AnsiColor::Cyan.on_default().bold())
    .placeholder(AnsiColor::Cyan.on_default())
    .error(paint::BAD)
    .valid(paint::GOOD)
    .invalid(paint::WARN);

/// The commands in the order in which an app needs them.
const GROUPS: [(&str, &[&str]); 6] = [
    ("Begin", &["new", "plugin", "guide", "explain"]),
    ("Write", &["check", "fix", "fmt", "docs", "expand", "texts"]),
    ("Test", &["test", "show", "run", "sim"]),
    (
        "Look into",
        &["look", "profile", "replay", "bug", "settings", "env"],
    ),
    (
        "Release",
        &[
            "build", "native", "android", "keys", "release", "preview", "built", "rollback",
            "sync", "channel", "switch", "counts",
        ],
    ),
    ("More", &["at", "lsp", "completions", "help"]),
];

#[derive(Subcommand)]
pub enum Command {
    /// Makes an app that runs, with its Android part
    ///
    /// The app has one screen and one test, the plugins for the web and for JSON, the Android part, and tasks for `mise` that get Drip,
    /// run the tests and build an APK. It needs no network, and it never writes into a folder that has files.
    ///
    /// In a terminal it asks for the name and the package when they aren't given. Elsewhere it makes both out of the folder's name.
    #[command(after_help = "Examples:
  drip new my-app
  drip new my-app --name \"My App\" --package com.example.my_app")]
    New(New),

    /// Lists, adds, checks and updates plugins from Drip or other repositories
    ///
    /// Without a subcommand it lists every plugin in this Drip and what this app has. Drip's own
    /// plugins work offline from this binary, and `drip plugin add <address>` adds plugins from a
    /// git repository. `drip.plugins` records commits and hashes so app edits are never overwritten.
    #[command(after_help = "Examples:
  drip plugin
  drip plugin add http
  drip plugin add https://github.com/somebody/charts
  drip plugin status
  drip plugin sync --try
  drip plugin sync")]
    Plugin(Plugin),

    /// Explains the language, or shows where the guide has a word
    ///
    /// Without a topic it shows the whole language on one page, and then the topics. A word that is no topic is looked for on all pages.
    #[command(after_help = "Examples:
  drip guide
  drip guide sources
  drip guide keyboard")]
    Guide {
        /// A topic such as `state`, or any word
        #[arg(add = topics())]
        topic: Option<String>,
    },

    /// Explains a mistake such as E013, with an example
    ///
    /// Shows why it's a mistake, a wrong example and the right one. A warning of a plugin has a code such as `http/1`.
    #[command(after_help = "Example:
  drip explain E013")]
    Explain {
        /// What stands before the message of a mistake
        #[arg(add = codes())]
        code: String,
    },

    /// Finds mistakes in files and in those they use
    ///
    /// Ends with 0 when there are only warnings.
    ///
    /// With --ui it draws each screen that the tests open on other phones, with large letters, in the dark and in each language, and finds
    /// what nobody can read, tap or hear there. The file `ui.txt` next to the app has its settings.
    #[command(after_help = "Examples:
  drip check main.drip
  drip check --ui main.drip
  drip check main.drip --json")]
    Check(Check),

    /// Makes the changes that have only one right answer
    #[command(after_help = "Example:
  drip fix main.drip")]
    Fix(Files),

    /// Formats files
    #[command(after_help = "Examples:
  drip fmt main.drip
  drip fmt --check *.drip")]
    Fmt {
        #[command(flatten)]
        all: Files,
        /// Only say which files it would change, and end with 1 when there are any
        #[arg(long)]
        check: bool,
    },

    /// What a file or a plugin offers to others, or what the language has under a name
    ///
    /// A name without `.drip` is looked for here, in `plugins`, and then in the language.
    #[command(after_help = "Examples:
  drip docs http
  drip docs stops.drip
  drip docs Error")]
    Docs {
        /// A file, a plugin such as `http`, or a name of the language such as `Error`
        #[arg(value_name = "file, plugin or name", add = docs_names())]
        name: String,
        /// One object, for other programs
        #[arg(long)]
        json: bool,
    },

    /// Shows the code that was made for the types of an app
    #[command(after_help = "Examples:
  drip expand main.drip
  drip expand main.drip 'json.decode<Mark>'
  drip expand main.drip outing      for `use form.of(Outing) as outing`")]
    Expand {
        #[command(flatten)]
        app: App,
        /// Only this one, as `json.decode`, `'json.decode<Mark>'`, or the name after `as`
        function: Option<String>,
    },

    /// Adds missing texts, or exports and imports translator files
    #[command(after_help = "Examples:
  drip texts main.drip
  drip texts main.drip hi      begins the file for Hindi
  drip texts main.drip hi --export po > hi.po
  drip texts main.drip --import hi.po")]
    Texts {
        #[command(flatten)]
        app: App,
        /// Languages to begin, such as `hi`
        languages: Vec<String>,
        /// Writes the texts of one language as `json` or `po`
        #[arg(long, value_name = "format", conflicts_with = "import")]
        export: Option<String>,
        /// Reads translations back from a `json` or `po` file
        #[arg(long, value_name = "file", value_hint = ValueHint::FilePath, conflicts_with = "export")]
        import: Option<String>,
    },

    /// Runs the tests of files or folders
    ///
    /// Every test runs on its own, and waiting takes no time. A failed one shows the line with both sides, and what the screen had.
    ///
    /// A folder runs the tests of every file in it, following the app's folders. What isn't a file or folder is a part of a test's name, and then only the tests with one of these names run.
    #[command(after_help = "Examples:
  drip test .
  drip test main.drip
  drip test main.drip \"a tap\"      only the tests with this in their name")]
    Test {
        /// The files or folders, and parts of names of tests
        #[arg(required = true, value_name = "files or tests", add = test_files())]
        files: Vec<String>,
    },

    /// Shows the screen of an app as text
    ///
    /// It's what `main` opens, or what a test has open at its end.
    #[command(after_help = "Examples:
  drip show main.drip
  drip show main.drip \"a tap\"")]
    Show(OneTest),

    /// Calls the `main` of a file and prints what it gives
    #[command(after_help = "Example:
  drip run sums.drip")]
    Run(App),

    /// Runs an app's tests in many other orders, to find timing, order and restart bugs
    ///
    /// The file `sim.txt` next to the app holds settings, for those who want others. With --runs and without --time, all runs are done and
    /// give the same each time, which is what a CI needs. `drip guide sim` says what it disturbs.
    #[command(after_help = "Examples:
  drip sim main.drip
  drip sim main.drip \"a tap\" --runs 200
  drip sim main.drip --seed 7 --time 30s")]
    Sim(Sim),

    /// Looks into a running app: its network, its screen or its theme
    ///
    /// `network` shows what it asked for and what came back. `screen` says why a part can't be seen and what was drawn again. `theme` says
    /// what a colour is and who says so.
    ///
    /// The app is what `main` opens, or a test up to its end. With --from it's a recording that `Replay` wrote on a phone.
    #[command(after_help = "Examples:
  drip look network main.drip
  drip look screen main.drip \"a tap\"
  drip look theme main.drip --set accent=#C0322B
  drip look network main.drip --from report.txt --step 3")]
    Look(Look),

    /// Says what each step of a test takes, and what each line takes
    ///
    /// For each step it also shows what was drawn and fetched, and why.
    #[command(after_help = "Examples:
  drip profile main.drip
  drip profile main.drip \"a tap\"")]
    Profile(OneTest),

    /// Goes through what a user did on a phone, from a recording
    ///
    /// The recording is the text that `Replay` wrote down. It says from where on this app does something else than the phone did.
    #[command(after_help = "Examples:
  drip replay report.txt main.drip
  drip replay report.txt main.drip 4      the screen after step 4
  drip replay report.txt main.drip --test > found.drip")]
    Replay {
        /// The recording
        #[arg(value_hint = ValueHint::FilePath)]
        recording: String,
        #[command(flatten)]
        app: App,
        /// Shows the screen after this step
        step: Option<usize>,
        /// Write all of it as a test
        #[arg(long)]
        test: bool,
    },

    /// Shows the line of a bug on a phone
    ///
    /// A release is `@` for the newest, `@-1` for the good one before it, or a version such as `42.7`. It's looked for in the folder
    /// `release`, so run this next to the app's first file.
    #[command(after_help = "Examples:
  drip bug @ \"Range 12:34 7:5\"
  drip bug out/app.lines \"Range 12:34 7:5\"")]
    Bug {
        /// The file of lines that `drip build` wrote, or a release
        #[arg(value_name = "lines or release", value_hint = ValueHint::FilePath)]
        file: String,
        /// What the phone tells
        report: String,
    },

    /// Lists limits, their ranges, and where each is set
    #[command(after_help = "Example:
  drip settings main.drip")]
    Settings(App),

    /// Lists the environment names of the build, their types, and where they come from
    ///
    /// It never shows a value.
    #[command(after_help = "Examples:
  drip env main.drip
  drip env main.drip --example")]
    Env {
        #[command(flatten)]
        app: App,
        /// Write them into the file `.env.example`, without values
        #[arg(long)]
        example: bool,
    },

    /// Makes the module of an app, to try it on a phone
    ///
    /// Targets that can do the same get one module together. The file with `.lines` next to it is for `drip bug`. It has the sources in it,
    /// so it stays on this computer.
    ///
    /// With --export it builds a pure module with only the named `pub fn`s, for calling from Rust (`drip-embed`). No `fn main()` or screen
    /// is needed.
    #[command(after_help = "Examples:
  drip build main.drip out/app
  drip build main.drip out/app --target android-arm64
  drip build marks.drip out/marks --export read_marks")]
    Build {
        #[command(flatten)]
        app: App,
        /// The file to write
        #[arg(value_name = "module", value_hint = ValueHint::AnyPath)]
        to: String,
        /// Only for one target
        #[arg(long, value_parser = NonEmptyStringValueParser::new(), add = crate::complete::targets())]
        target: Option<String>,
        /// Export a pure `pub fn` (repeatable; e.g. `read_marks` or `marks.read_marks`)
        #[arg(long = "export", value_name = "fn", value_parser = NonEmptyStringValueParser::new())]
        exports: Vec<String>,
        #[command(flatten)]
        strict: Strict,
    },

    /// Writes the types and interfaces for the native code of an app's plugins
    ///
    /// With a manifest it also writes the app's manifest with what the plugins bring.
    #[command(after_help = "Example:
  drip native main.drip out/native android/AndroidManifest.xml")]
    Native {
        #[command(flatten)]
        app: App,
        /// Where it writes
        #[arg(value_name = "folder", value_hint = ValueHint::DirPath)]
        to: String,
        /// The app's own AndroidManifest.xml
        #[arg(add = manifests())]
        manifest: Option<String>,
    },

    /// Writes classes of Android as files in Drip, for the plugin `os`
    ///
    /// Each function of a class is one in Drip, with its types, so a wrong name is a mistake in `drip check`. Classes that name each other go into one
    /// file. It reads the Android SDK in ANDROID_HOME and any `--jar` libraries, and needs `javap` of a JDK.
    #[command(after_help = "Examples:
  drip android android.webkit.WebView android.webkit.WebSettings --to plugins
  drip android --jar library.aar com.example.Client --to plugins")]
    Android {
        /// The whole name of a class, such as `android.webkit.WebView`
        #[arg(value_name = "class", required_unless_present = "list")]
        classes: Vec<String>,
        /// The folder for the files
        #[arg(long, value_name = "folder", value_hint = ValueHint::DirPath)]
        to: String,
        /// One file with this name for all of them, such as for a plugin
        #[arg(long, value_name = "name", conflicts_with = "extend")]
        file: Option<String>,
        /// The folder of the Android SDK. Without it that's ANDROID_HOME
        #[arg(long, value_name = "folder", value_hint = ValueHint::DirPath)]
        sdk: Option<String>,
        /// A `.jar` or `.aar` library to read classes from (repeatable)
        #[arg(long = "jar", value_name = "file", value_hint = ValueHint::FilePath, conflicts_with = "list")]
        jars: Vec<String>,
        /// Write the Kotlin classes that let scripts fill these in, for `plugins/os/native`
        #[arg(long)]
        extend: bool,
        /// Write the list of all classes that a script can fill in, for this program itself
        #[arg(long, hide = true, conflicts_with_all = ["extend", "file", "classes", "jars"])]
        list: bool,
    },

    /// Makes or protects the keys that sign releases
    ///
    /// They go into `.keys` next to the app and are encrypted with a passphrase by default. Git should never see that folder.
    /// Who loses a passphrase can't sign with that key any more; then the second key is the only way. Keep both keys and their
    /// passphrases in a password manager, or in two safe offline places, and move `second.pem` off this computer.
    #[command(after_help = "Examples:
  drip keys main.drip
  drip keys main.drip --protect
  drip keys main.drip --no-passphrase")]
    Keys(Keys),

    /// Makes an update for each app build in use, or says why the store is needed
    ///
    /// It stops when git or the server has a release of somebody else that isn't here yet.
    /// When something new would be signed and written, it shows the plan and asks first (--yes skips the question, --try never asks).
    ///
    /// With --send it also says where the release goes, asks once, and brings it to the server that is named in `release/settings`. The options --share,
    /// --for, --at and --steps are only for that, and count instead of what the channel usually does.
    ///
    /// After a change of the first key, the file of the second one follows the manifest.
    #[command(after_help = "Examples:
  drip release main.drip AndroidManifest.xml --try
  drip release main.drip AndroidManifest.xml --diff
  drip release main.drip AndroidManifest.xml --diff --full
  drip release main.drip AndroidManifest.xml --send --data release.json
  drip release main.drip AndroidManifest.xml --send --share \"10, 100 after 1d\"")]
    Release(Release),

    /// Sends a temporary preview build to `preview/<slug>` with a link and QR code
    ///
    /// Creates or renews `preview/<slug>` for `--ttl` (1h to 90d, default 14d), checks that saved values don't change (unless `--allow-saved`),
    /// signs and sends the build only to that preview channel, and prints the landing page link and terminal QR code.
    #[command(after_help = "Examples:
  drip preview main.drip AndroidManifest.xml login-fix
  drip preview main.drip AndroidManifest.xml login-fix --ttl 7d --yes
  drip preview main.drip AndroidManifest.xml login-fix --try")]
    Preview(Preview),

    /// Says whether the finished app is the one that its list promises
    ///
    /// A phone believes that list. So run this on what goes into the app, before anybody gets it.
    #[command(after_help = "Example:
  drip built main.drip AndroidManifest.xml out/lib/*/libdrip.so out/dex/classes.dex out/assets")]
    Built {
        #[command(flatten)]
        app: AppAndManifest,
        /// Each `libdrip.so`, each `classes.dex`, and the assets folder or `.apk` when the app has bundled files
        #[arg(value_hint = ValueHint::FilePath)]
        files: Vec<String>,
    },

    /// Makes a new release with older code, or brings phones back to the app
    ///
    /// It says what that changes for people and asks first. It always goes to all phones at once, because it's a repair. The files of the app
    /// stay as they are, so repair them before the next `drip release`.
    #[command(after_help = "Examples:
  drip rollback main.drip AndroidManifest.xml --send
  drip rollback main.drip AndroidManifest.xml --send --to main@-1
  drip rollback main.drip AndroidManifest.xml --to-app --send")]
    Rollback(Rollback),

    /// Gets the releases of others from the server, and checks them
    ///
    /// It also gives the server what it has lost. Pruned old modules are skipped unless `--restore` is given.
    #[command(after_help = "Examples:
  drip sync main.drip AndroidManifest.xml
  drip sync main.drip AndroidManifest.xml --restore")]
    Sync(Sync),

    /// Shows what each channel gives to phones, or changes one
    ///
    /// A change says what will happen and asks first. A release on its way keeps its rule and its hours when only the share changes.
    #[command(after_help = "Examples:
  drip channel main.drip
  drip channel main.drip main beta@            what `beta` has goes to `main`
  drip channel main.drip main --share 50       to half of the phones
  drip channel main.drip main --share \"10, 50 after 6h\" --steps \"mon-fri 9-17\"
  drip channel main.drip main 42.7 --at \"2026-12-28 09:00\"
  drip channel main.drip main --stop
  drip channel main.drip main --stop-bad on
  drip channel main.drip main --stop-bad \"5% 3x from 1000\"
  drip channel main.drip main --revert-bad on")]
    Channel(Channel),

    /// Lists switches, or changes a value without making a release
    ///
    /// A change says what will happen and asks first.
    #[command(after_help = "Examples:
  drip switch main.drip
  drip switch main.drip new_list on --share 10 --for \"android 12..\"
  drip switch main.drip limit -5
  drip switch main.drip notice -- \"--soon--\"      a text that begins with a dash
  drip switch main.drip new_list --stop")]
    Switch(Switch),

    /// Shows daily and monthly phones, starts, bugs and memory by release
    #[command(after_help = "Example:
  drip counts main.drip")]
    Counts(Counts),

    /// Says what can stand at a place in a file
    ///
    /// It gives the type, the names that fit, and whether it may pause. Lines and columns begin at 1.
    #[command(after_help = "Example:
  drip at main.drip:12:7 --json")]
    At {
        /// Such as `main.drip:12:7`
        #[arg(value_name = "file:line:column", add = app_files(), value_parser = Place::read)]
        place: Place,
        /// One object, for other programs
        #[arg(long)]
        json: bool,
    },

    /// Answers an editor over standard input and output
    Lsp,

    /// Completes commands, files and names of tests with Tab
    ///
    /// Each of these lines sets it up, once:
    ///
    ///   zsh   drip completions zsh >> ~/.zshrc
    ///
    ///   bash  drip completions bash >> ~/.bashrc
    ///
    ///   fish  drip completions fish > ~/.config/fish/completions/drip.fish
    ///
    /// It works in every new shell from then on. What it writes only asks `drip`, so it never gets old.
    Completions { shell: Shell },

    /// Shows what a command does, with its options and examples
    Help {
        #[arg(add = commands())]
        command: Option<String>,
    },
}

#[derive(Args)]
pub struct New {
    /// The folder to make
    #[arg(value_hint = ValueHint::DirPath)]
    pub folder: PathBuf,
    /// What people see below the icon
    #[arg(long, value_parser = crate::new::name)]
    pub name: Option<String>,
    /// The name that Android knows the app by. It can't change once people have the app
    #[arg(long, value_parser = crate::new::package)]
    pub package: Option<String>,
}

#[derive(Args)]
pub struct Plugin {
    #[command(subcommand)]
    pub action: Option<PluginAction>,
}

#[derive(Subcommand)]
pub enum PluginAction {
    /// Copies plugins from Drip or a git repository, with their native parts and dependencies
    Add {
        /// Plugin names (such as `http`), or a repository address followed by optional plugin names
        #[arg(required = true, value_name = "plugin or address", add = catalog_plugins())]
        names: Vec<String>,
        /// Only say what would be added, without writing anything
        #[arg(long = "try")]
        tries: bool,
        /// Add plugins from a repository without asking
        #[arg(long)]
        yes: bool,
    },
    /// Shows whether each plugin matches its recorded version, is older, or changed
    Status {
        /// Only these plugins (without any, shows all in this app)
        #[arg(value_name = "plugin", add = installed_plugins())]
        names: Vec<String>,
    },
    /// Updates plugins from Drip and their repositories without overwriting app edits unasked
    Sync {
        /// Only these plugins (without any, checks all in this app)
        #[arg(value_name = "plugin", add = installed_plugins())]
        names: Vec<String>,
        /// Only say what would change, without writing anything
        #[arg(long = "try")]
        tries: bool,
        /// Update clean changes without asking (conflicts still stop)
        #[arg(long)]
        yes: bool,
    },
}

#[derive(Args)]
pub struct App {
    /// The app's first file
    #[arg(value_name = "app.drip", add = app_files())]
    pub file: String,
}

#[derive(Args)]
pub struct AppAndManifest {
    #[command(flatten)]
    pub app: App,
    /// The app's AndroidManifest.xml
    #[arg(add = manifests())]
    pub manifest: String,
}

#[derive(Args)]
pub struct Files {
    #[arg(required = true, add = app_files())]
    pub files: Vec<String>,
}

#[derive(Args)]
pub struct OneTest {
    #[command(flatten)]
    pub app: App,
    /// The name of a test, or a part of it
    #[arg(add = tests())]
    pub test: Option<String>,
}

#[derive(Args)]
pub struct Strict {
    /// Take this warning as an error: an optional environment name without a value
    #[arg(long, value_name = "code", value_parser = ["W09"])]
    error: Option<String>,
}

impl Strict {
    pub fn on(&self) -> bool {
        self.error.is_some()
    }
}

#[derive(Args)]
pub struct Check {
    #[command(flatten)]
    pub all: Files,
    /// Look at the screens on other phones instead
    #[arg(long)]
    pub ui: bool,
    /// Also say what has no `tr`
    #[arg(long)]
    pub texts: bool,
    #[command(flatten)]
    pub strict: Strict,
    /// One object, for other programs
    #[arg(long)]
    pub json: bool,
}

#[derive(Args)]
pub struct Sim {
    #[command(flatten)]
    pub one: OneTest,
    /// Where the search begins. The same number gives the same orders
    #[arg(long)]
    pub seed: Option<u64>,
    /// How many orders of each test are tried
    #[arg(long, value_parser = at_least_one)]
    pub runs: Option<usize>,
    /// When it stops, such as `30s`, `500ms` or `2m`. `0` is never
    #[arg(long, value_name = "duration", value_parser = limit)]
    pub time: Option<Limit>,
    /// Where it writes a recording of each fault, for `drip replay`. Without it, that is the folder for temporary files
    #[arg(long, value_name = "folder", value_hint = ValueHint::DirPath)]
    pub replay: Option<PathBuf>,
    /// One object, for other programs
    #[arg(long)]
    pub json: bool,
}

/// Nothing in it is a search without an end.
#[derive(Clone, Copy)]
pub struct Limit(pub Option<Duration>);

fn limit(text: &str) -> Result<Limit, String> {
    let time = parse_duration(text).ok_or("write a time such as `30s`, `500ms` or `2m`")?;
    Ok(Limit(time))
}

fn at_least_one(text: &str) -> Result<usize, String> {
    let number = text.parse().ok().filter(|it| *it > 0);
    number.ok_or_else(|| "write a whole number of at least 1".into())
}

#[derive(Args)]
pub struct Look {
    /// What to look at
    #[arg(value_name = "what")]
    pub view: View,
    #[command(flatten)]
    pub app: App,
    /// The name of a test, or a part of it
    #[arg(add = tests(), conflicts_with = "from")]
    pub test: Option<String>,
    /// Look at what somebody did on a phone, from this recording
    #[arg(long, value_name = "recording", value_hint = ValueHint::FilePath)]
    pub from: Option<String>,
    /// Only up to this step of the recording
    #[arg(long, value_name = "n", requires = "from")]
    pub step: Option<usize>,
    /// Another value for a name of the theme, such as `accent=#C0322B`
    #[arg(long, value_name = "name=value", value_parser = pair)]
    pub set: Vec<(String, String)>,
    /// How many letters of a value are shown
    #[arg(long, value_name = "n", default_value_t = 80)]
    pub long: usize,
    /// One object, for other programs
    #[arg(long)]
    pub json: bool,
}

#[derive(Clone, Copy, ValueEnum)]
pub enum View {
    Network,
    Screen,
    Theme,
}

fn pair(text: &str) -> Result<(String, String), String> {
    let (name, value) = text.split_once('=').ok_or("write it as `name=value`")?;
    Ok((name.into(), value.into()))
}

/// To whom something goes, and when.
#[derive(Args, Default)]
pub struct Rollout {
    /// How many of 100 phones get it, and when more do, such as `10` or `"10, 50 after 6h"`
    #[arg(long)]
    pub share: Option<String>,
    /// Only phones that fit this rule, such as `"android 12.."`, or `all`
    #[arg(long = "for", id = "rule", value_name = "rule")]
    pub rule: Option<String>,
    /// Not before this time, such as `"2026-12-28 09:00"`
    #[arg(long, value_name = "time")]
    pub at: Option<String>,
    /// The hours in which the share may grow, such as `"mon-fri 9-17"`, or `any`
    #[arg(long, value_name = "hours")]
    pub steps: Option<String>,
}

impl Rollout {
    pub fn is_given(&self) -> bool {
        self.share.is_some() || self.rule.is_some() || self.at.is_some() || self.steps.is_some()
    }
}

/// What people hear of a release.
#[derive(Args)]
pub struct About {
    /// How soon people should have it
    #[arg(long)]
    pub weight: Option<HowSoon>,
    /// A JSON file or an object starting with {, up to 4096 bytes without spaces between parts
    #[arg(long, value_name = "json")]
    pub data: Option<String>,
}

#[derive(Clone, Copy, ValueEnum)]
pub enum HowSoon {
    Usual,
    Important,
    Urgent,
}

impl From<HowSoon> for Weight {
    fn from(it: HowSoon) -> Self {
        match it {
            HowSoon::Usual => Weight::Usual,
            HowSoon::Important => Weight::Important,
            HowSoon::Urgent => Weight::Urgent,
        }
    }
}

/// Whether anything happens, and whether somebody is asked before.
#[derive(Args)]
pub struct Doing {
    /// Bring it to the server
    #[arg(long)]
    pub send: bool,
    /// Only say what would happen. It needs no key and writes nothing
    #[arg(long = "try")]
    pub tries: bool,
    /// Don't ask
    #[arg(long)]
    pub yes: bool,
}

#[derive(Args)]
pub struct Keys {
    #[command(flatten)]
    pub app: App,
    /// Leave new keys without a passphrase (for build machines and tests)
    #[arg(long, conflicts_with = "protect")]
    pub no_passphrase: bool,
    /// Put a passphrase on existing keys, or change the passphrase they have
    #[arg(long)]
    pub protect: bool,
}

/// External signing command override (never read from project files).
#[derive(Args, Clone, Default)]
pub struct SignCmd {
    /// Command to sign with the first key (overrides `DRIP_SIGN_CMD` and `.keys/release.pem`)
    #[arg(long, value_name = "command")]
    pub sign_cmd: Option<String>,
}

#[derive(Args)]
pub struct Counts {
    #[command(flatten)]
    pub app: App,
    #[command(flatten)]
    pub sign: SignCmd,
    /// One object, for other programs
    #[arg(long)]
    pub json: bool,
}

#[derive(Args)]
pub struct Release {
    #[command(flatten)]
    pub app: AppAndManifest,
    /// The file of the second key, once after a change of the first one
    #[arg(value_name = "second key", value_hint = ValueHint::FilePath)]
    pub second: Option<PathBuf>,
    #[command(flatten)]
    pub doing: Doing,
    /// Put the newest release for the current native build into `release/app`
    #[arg(long)]
    pub inside: bool,
    /// Show source, size, capability and saved-value changes against the previous release
    #[arg(long)]
    pub diff: bool,
    /// Show line-by-line source differences (use with `--diff`)
    #[arg(long, requires = "diff")]
    pub full: bool,
    /// Give a build that can't run all of the app the files that it can, and leave the others as they were
    #[arg(long)]
    pub partial: bool,
    /// Re-sign the current release with a new number and date without recompiling scripts
    #[arg(
        long,
        conflicts_with_all = [
            "second",
            "inside",
            "diff",
            "full",
            "partial",
            "sign_second_cmd",
            "weight",
            "share",
            "rule",
            "at",
            "steps",
            "error"
        ]
    )]
    pub refresh: bool,
    /// Let the way back lead to the release inside each phone's app, and not to the release before
    #[arg(long, requires = "send", conflicts_with = "no_revert")]
    pub revert_to_app: bool,
    /// Don't sign the way back, so the server can't take this release back by itself
    #[arg(long, requires = "send")]
    pub no_revert: bool,
    #[command(flatten)]
    pub sign: SignCmd,
    /// Command to sign with the second key (overrides `DRIP_SIGN_SECOND_CMD` and a second key file)
    #[arg(long, value_name = "command", conflicts_with = "second")]
    pub sign_second_cmd: Option<String>,
    #[command(flatten)]
    pub rollout: Rollout,
    #[command(flatten)]
    pub about: About,
    #[command(flatten)]
    pub strict: Strict,
    /// One object, for other programs
    #[arg(long)]
    pub json: bool,
}

#[derive(Args)]
pub struct Preview {
    #[command(flatten)]
    pub app: AppAndManifest,
    /// Preview name: 1 to 30 of a-z, 0-9 and `-`, not starting with `-`
    pub slug: String,
    /// How long the preview lasts, from `1h` to `90d` (default `14d`)
    #[arg(long, value_name = "time")]
    pub ttl: Option<String>,
    /// Allow adding, changing or removing saved values (what testers save stays on their phones)
    #[arg(long)]
    pub allow_saved: bool,
    /// Don't sign the way back, so phones keep the preview after it ends
    #[arg(long)]
    pub no_revert: bool,
    /// Only say what would happen. It needs no key and writes nothing
    #[arg(long = "try")]
    pub tries: bool,
    /// Don't ask
    #[arg(long)]
    pub yes: bool,
    /// One object, for other programs
    #[arg(long)]
    pub json: bool,
    /// A JSON file or an object starting with {, up to 4096 bytes without spaces between parts
    #[arg(long, value_name = "json")]
    pub data: Option<String>,
    #[command(flatten)]
    pub sign: SignCmd,
    #[command(flatten)]
    pub strict: Strict,
}

#[derive(Args)]
pub struct Rollback {
    #[command(flatten)]
    pub app: AppAndManifest,
    /// The release to go back to, such as `main@-1` or `42.7`. Without it, that is `@-1`: the good one before the newest
    #[arg(long, value_name = "release", add = releases(), conflicts_with = "to_app")]
    pub to: Option<String>,
    /// Go back to the release inside each phone's app, without a download
    #[arg(long)]
    pub to_app: bool,
    #[command(flatten)]
    pub doing: Doing,
    #[command(flatten)]
    pub sign: SignCmd,
    #[command(flatten)]
    pub about: About,
    /// Only there to say why it can't be. The help leaves these out.
    #[command(flatten)]
    pub rollout: Rollout,
    /// One object, for other programs
    #[arg(long)]
    pub json: bool,
}

#[derive(Args)]
pub struct Sync {
    #[command(flatten)]
    pub app: AppAndManifest,
    /// Also upload old modules that were pruned from the server
    #[arg(long)]
    pub restore: bool,
    #[command(flatten)]
    pub sign: SignCmd,
    /// One object, for other programs
    #[arg(long)]
    pub json: bool,
}

#[derive(Args)]
pub struct Channel {
    #[command(flatten)]
    pub app: App,
    /// The channel to show or to change
    #[arg(add = channels())]
    pub channel: Option<String>,
    /// The release that it gets, such as `beta@` or `42.7`
    #[arg(group = "way", add = releases())]
    pub release: Option<String>,
    #[command(flatten)]
    pub rollout: Rollout,
    /// Stop the release that is on its way
    #[arg(long, group = "way", requires = "channel", conflicts_with_all = ROLLOUT)]
    pub stop: bool,
    /// Stop a release on its way by itself when too many starts are bad: `on`, `off`, or such as `2% 2x from 200`. It needs `use counts`
    #[arg(long, value_name = "when", group = "way", requires = "channel", conflicts_with_all = ROLLOUT)]
    pub stop_bad: Option<String>,
    /// Bring phones that have the newest release back to the code before it
    #[arg(long, group = "way", requires = "channel", conflicts_with_all = ROLLOUT)]
    pub revert: bool,
    /// Also do that by itself when `--stop-bad` stops a release: `on` or `off`
    #[arg(long, value_name = "when", value_parser = ["on", "off"], group = "way", requires = "channel", conflicts_with_all = ROLLOUT)]
    pub revert_bad: Option<String>,
    /// Take back what waits for its time
    #[arg(long, group = "way", requires = "channel", conflicts_with_all = ROLLOUT)]
    pub cancel: bool,
    /// Let new releases go to this channel from now on, with this share, rule and hours
    #[arg(long, group = "way", requires = "channel", conflicts_with = "at")]
    pub new: bool,
    /// Add this channel
    #[arg(long, group = "way", requires = "channel", conflicts_with_all = ROLLOUT)]
    pub add: bool,
    /// Lifetime for a preview channel (`preview/<slug>`), from `1h` to `90d`
    #[arg(long, value_name = "time", requires = "channel", conflicts_with_all = ROLLOUT)]
    pub ttl: Option<String>,
    /// End a preview channel (`preview/<slug>`) now
    #[arg(long, group = "way", requires = "channel", conflicts_with_all = ROLLOUT, conflicts_with = "ttl")]
    pub end: bool,
    /// Don't ask
    #[arg(long)]
    pub yes: bool,
    /// One object, for other programs
    #[arg(long)]
    pub json: bool,
    #[command(flatten)]
    pub sign: SignCmd,
}

const ROLLOUT: [&str; 4] = ["share", "rule", "at", "steps"];

#[derive(Args)]
pub struct Switch {
    #[command(flatten)]
    pub app: App,
    /// The switch to show or to change
    #[arg(value_name = "switch", add = switches())]
    pub name: Option<String>,
    /// Its new value
    #[arg(allow_negative_numbers = true)]
    pub value: Option<String>,
    #[command(flatten)]
    pub rollout: Rollout,
    /// Clear the value, so that each release has its own default again
    #[arg(long, requires = "name", conflicts_with_all = ["value", "cancel"], conflicts_with_all = ROLLOUT)]
    pub stop: bool,
    /// Take back the change that waits
    #[arg(long, requires = "name", conflicts_with = "value", conflicts_with_all = ROLLOUT)]
    pub cancel: bool,
    /// Don't ask
    #[arg(long)]
    pub yes: bool,
    /// One object, for other programs
    #[arg(long)]
    pub json: bool,
    #[command(flatten)]
    pub sign: SignCmd,
}

/// `main.drip:12:7`
#[derive(Clone)]
pub struct Place {
    pub file: String,
    pub line: usize,
    pub column: usize,
}

impl Place {
    fn read(text: &str) -> Result<Self, String> {
        let read = || {
            let (rest, column) = text.rsplit_once(':')?;
            let (file, line) = rest.rsplit_once(':')?;
            Some(Place {
                file: file.into(),
                line: line.parse().ok()?,
                column: column.parse().ok()?,
            })
        };
        read().ok_or_else(|| "write a place such as `main.drip:12:7`".into())
    }
}

#[derive(Clone, Copy, ValueEnum)]
pub enum Shell {
    Zsh,
    Bash,
    Fish,
}

impl Command {
    /// The app that it reads, when a person reads what it says.
    pub fn app(&self) -> Option<&str> {
        let file = match self {
            Command::Check(it) if !it.json => it.all.files.first()?,
            Command::Fix(it) | Command::Fmt { all: it, .. } => it.files.first()?,
            Command::Test { files } => files.first()?,
            Command::Show(it) | Command::Profile(it) => &it.app.file,
            Command::Sim(it) if !it.json => &it.one.app.file,
            Command::Look(it) if !it.json => &it.app.file,
            Command::Switch(it) if !it.json => &it.app.file,
            Command::Release(it) => &it.app.app.file,
            Command::Preview(it) => &it.app.app.file,
            Command::Rollback(it) => &it.app.app.file,
            Command::Sync(it) => &it.app.app.file,
            Command::Built { app: it, .. } => &it.app.file,
            Command::Channel(it) => &it.app.file,
            Command::Keys(it) => &it.app.file,
            Command::Counts(it) => &it.app.file,
            Command::Run(app)
            | Command::Settings(app)
            | Command::Expand { app, .. }
            | Command::Texts { app, .. }
            | Command::Replay { app, .. }
            | Command::Env { app, .. }
            | Command::Build { app, .. }
            | Command::Native { app, .. } => &app.file,
            _ => return None,
        };
        Some(file)
    }
}

/// All commands, as they are read and as their help is shown.
pub fn commands_of_drip() -> clap::Command {
    let mut all = Drip::command().override_help(overview());
    for name in ["channel", "switch", "rollback"] {
        all = all.mut_subcommand(name, |mut it| {
            for option in ROLLOUT {
                it = it.mut_arg(option, |arg| match name {
                    "channel" => arg.requires("channel"),
                    "switch" => arg.requires("name"),
                    _ => arg.hide(true),
                });
            }
            it
        });
    }
    all.mut_subcommands(style_command)
}

fn style_command(it: clap::Command) -> clap::Command {
    // `-h`, `--help` and `drip help` all show the same: every word about the command, and its options close together.
    let about = it.get_long_about().or(it.get_about()).cloned();
    let examples = it.get_after_help().map(ToString::to_string);
    let it = it
        .mut_args(|arg| {
            let names = arg.get_value_names().unwrap_or_default();
            let names: Vec<String> = names.iter().map(|it| it.to_lowercase()).collect();
            match arg.get_action().takes_values() && !names.is_empty() {
                true => arg.value_names(names),
                false => arg,
            }
        })
        .about(about.unwrap_or_default())
        .disable_help_flag(true)
        .arg(
            clap::Arg::new("help")
                .long("help")
                .short('h')
                .action(ArgAction::HelpShort)
                .hide(true),
        )
        .mut_subcommands(style_command);
    match examples.as_deref().and_then(|it| it.split_once(":\n")) {
        Some((head, lines)) => it.after_help(format!("{}\n{lines}", paint::head(head))),
        None => it,
    }
}

/// What was asked for. A question that can't be read ends the program with 2, after it was said what is wrong with it.
pub fn read() -> Command {
    let mut all = commands_of_drip();
    let read = all
        .try_get_matches_from_mut(std::env::args_os())
        .and_then(|it| Drip::from_arg_matches(&it));
    match read {
        Ok(read) => read.command,
        Err(error) => nearest(error).exit(),
    }
}

/// Names only the best guess for a wrong command, which stands last.
fn nearest(mut error: clap::Error) -> clap::Error {
    let kind = ContextKind::SuggestedSubcommand;
    if let Some(ContextValue::Strings(all)) = error.get(kind)
        && let Some(best) = all.last().cloned()
    {
        error.insert(kind, ContextValue::Strings(vec![best]));
    }
    error
}

/// `drip` alone: every command with its first line.
pub fn overview() -> String {
    let commands = Drip::command();
    let mut out = format!(
        "Drip, a small typed language for phone apps\n\n{} drip <command>\n",
        paint::head("Usage")
    );
    for (group, names) in GROUPS {
        out += &format!("\n{}\n", paint::head(group).replace(':', ""));
        for name in names {
            let command = commands.find_subcommand(name);
            let command = command.expect("a test looks at each of them");
            let about = command.get_about().map(ToString::to_string);
            let style = STYLES.get_literal();
            out += &format!(
                "  {style}{name:<12}{style:#} {}\n",
                about.unwrap_or_default()
            );
        }
    }
    let style = STYLES.get_literal();
    out + &format!(
        "\n{style}drip help <command>{style:#} shows one with its options and examples\n"
    )
}

/// `drip help`, also for one command.
pub fn help(command: Option<&str>) -> ExitCode {
    let mut all = commands_of_drip();
    let Some(name) = command else {
        paint::page(&overview());
        return ExitCode::SUCCESS;
    };
    all.build();
    if let Some(command) = all.find_subcommand_mut(name) {
        paint::page(&command.render_help().ansi().to_string());
        return ExitCode::SUCCESS;
    }
    // This names the nearest one, as for a wrong command itself.
    match all.try_get_matches_from_mut(["drip", name]) {
        Err(error) => nearest(error).exit(),
        Ok(_) => ExitCode::from(2),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_overview_has_every_command_once() {
        let mut shown: Vec<&str> = GROUPS.iter().flat_map(|it| it.1).copied().collect();
        shown.sort_unstable();
        let commands = commands_of_drip();
        commands.clone().debug_assert();
        let mut there: Vec<&str> = commands.get_subcommands().map(|it| it.get_name()).collect();
        there.sort_unstable();
        assert_eq!(shown, there);
    }

    #[test]
    fn every_command_says_what_it_does() {
        for command in Drip::command().get_subcommands() {
            let name = command.get_name();
            let about = command.get_about().unwrap().to_string();
            assert!(about.len() <= 84, "{name}: {about}");
            if !matches!(name, "lsp" | "help" | "completions") {
                let examples = command.get_after_help().unwrap().to_string();
                assert!(examples.contains(&format!("\n  drip {name}")), "{name}");
            }
        }
    }
}
