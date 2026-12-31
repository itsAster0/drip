//! What a release or an app build is, and its bytes. There is one way to write each list, so that two lists are the same
//! exactly when their bytes are.
//!
//! Apps in the field read the lists of every later Drip. So a new part goes to the end, where they skip it, and nothing before it changes.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use drip_code::can::Can;

use super::{MAX_FILE, MAX_FILES, MAX_LIST, MAX_RELEASE, Name, is_slug};

const START: &[u8; 4] = b"DREL";
/// Goes up only when older apps must not follow a list any more.
const VERSION: u32 = 7;
/// The one before, which still said of each feature how it looked as a hash. No app and no release follows it, but the tools compare what
/// it saved, so that nobody loses that with a new app.
const BEFORE: u32 = 2;
/// The signature was right, so it isn't damaged.
const NEWER: &str = "it's for a newer app, which only the store has";
const OLDER: &str = "it's from an older Drip, which this one doesn't read any more";
/// How many types may be inside each other. Reading them uses the stack.
const DEPTH: usize = 16;
/// The most characters in a note.
pub const MAX_NOTE_CHARS: usize = 300;
/// No character has more than 4 bytes.
const MAX_NOTE_BYTES: usize = MAX_NOTE_CHARS * 4;

/// How much a release matters. It only tells the script, which shows it to the user.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug, Default)]
pub enum Weight {
    #[default]
    Usual,
    Important,
    Urgent,
}

/// For a release, `features` and `permissions` are what it uses. For an app build they are everything that the build can
/// do, and the rest describes the release that is inside the app.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct List {
    pub app: String,
    /// Goes up with each release.
    pub number: u64,
    /// The short name of the builds that this is for. A build's own list has its own short name here.
    pub made_for: String,
    /// When it was made, in seconds since 1970.
    pub made_at: u64,
    /// The first key, as it is from this release on.
    pub key: Key,
    /// Every type that has a name. `Type::Named` leads here.
    pub types: BTreeMap<String, Shape>,
    pub features: BTreeMap<Feature, Look>,
    /// Saved values by their whole name, with their types.
    pub saved: BTreeMap<String, Type>,
    /// Those that may leave the phone. The developer said that one may be lost, or it's a name from before and in `saved` too: then this
    /// release still reads it, and it goes once its value is there under the new name.
    pub gone: BTreeSet<String>,
    /// Web addresses that the scripts may ask.
    pub hosts: BTreeSet<String>,
    pub permissions: BTreeSet<String>,
    /// The modules, in the order in which the compiler numbers them. Two may be the same file.
    pub files: Vec<File>,
    /// The newest release up to this one that is `Important` or `Urgent`, or 0. So a phone that skips releases learns of all of them.
    pub important_at: u64,
    /// The same for `Urgent` alone.
    pub urgent_at: u64,
    /// By language. Nobody has to write one.
    pub notes: BTreeMap<String, String>,
    /// Whether this release runs the module inside the app build instead of downloaded files.
    pub to_app: bool,
    /// Pictures shipped over the air on demand, by their asset path (`pictures/...`).
    pub air_assets: BTreeMap<String, AirAsset>,
    /// Set in the way back that is signed together with a release. Only a phone that has that release follows it.
    pub way_back: Option<WayBack>,
    /// The name of the preview that this belongs to, or `None`. Only a phone that joined that preview takes it.
    pub preview: Option<String>,
    /// Saved values that get back what they were before a bad release: by name, the first and the last one that saved them wrongly.
    pub restore: BTreeMap<String, (u64, u64)>,
    /// Build-time constants for tools. A phone skips their contents.
    pub exports: Vec<drip_code::exports::Export>,
}

/// Takes a phone from one release to the code before it. The list has the number of the release that it takes back, so a
/// server that holds it can do that one thing and nothing else.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct WayBack {
    /// The release that is taken back.
    pub from: u64,
    /// The release whose code runs then, or 0 for the one inside the app. The phone calls itself by it.
    pub to: u64,
}

/// The most pictures over the air in one release.
pub const MAX_AIR_ASSETS: usize = 64;
/// The most bytes of all pictures over the air in one release.
pub const MAX_AIR_ASSETS_TOTAL: u64 = 32 << 20;
/// The longest side of a picture over the air, in pixels.
pub const MAX_AIR_ASSET_SIDE: u32 = 16_384;
/// The most pixels of a picture over the air.
pub const MAX_AIR_ASSET_PIXELS: u64 = 16_000_000;

/// One picture shipped over the air on demand. Width and height reserve its box before it arrives.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct AirAsset {
    pub name: Name,
    pub size: u32,
    pub width: u32,
    pub height: u32,
}

/// Whether `path` is a clean picture path (`pictures/...`) with no `..`, leading `/`, backslashes, hidden segments or control characters.
pub fn is_air_asset_path(path: &str) -> bool {
    let Some(rest) = path.strip_prefix("pictures/") else {
        return false;
    };
    !rest.is_empty()
        && path.len() <= usize::from(u8::MAX)
        && !path.contains('\\')
        && !path.contains(char::is_control)
        && rest
            .split('/')
            .all(|part| !part.is_empty() && !part.starts_with('.'))
}

/// The key that signs releases. Only the second key can put another one in its place.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Key {
    /// How often it was replaced. A higher turn wins.
    pub turn: u32,
    /// The public half, as the phone's ECDSA reads it.
    pub public: Vec<u8>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct File {
    pub name: Name,
    pub size: u32,
}

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub struct Feature {
    pub kind: Kind,
    /// Such as `Camera.scan`. For `Code` it's the version as a number.
    pub name: String,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Kind {
    /// Module container format version
    Code,
    Effect,
    Part,
    Event,
    /// An effect that is only told something. Nobody waits for it.
    Tell,
    /// A bundled file in the APK: `fonts/<name>.ttf`, `pictures/<name>` or `icons/<name>.png`.
    Asset,
    /// Something that the engine itself does, by the [key](drip_code::can::Can::key) of that.
    Engine,
    /// A package or a class of Android that scripts may use by its name, such as `android.webkit`, or `all`.
    Android,
    /// A class in the APK that extends this one of Android, so that a script can fill it in.
    Extends,
}

impl Kind {
    /// Whether it can look different and still have the same name.
    fn has_look(self) -> bool {
        matches!(self, Kind::Effect | Kind::Part | Kind::Event | Kind::Tell)
    }
}

/// What a feature looks like from the script.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Look {
    pub inputs: Vec<(String, Type)>,
    pub result: Type,
}

impl Look {
    pub fn plain(inputs: Vec<(String, Type)>, result: Type) -> Self {
        Self { inputs, result }
    }

    pub fn empty() -> Self {
        Self::plain(vec![], Type::Nil)
    }
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Type {
    Nil,
    Int,
    Num,
    Bool,
    Text,
    Duration,
    Time,
    Date,
    List(Box<Type>),
    Opt(Box<Type>),
    Private(Box<Type>),
    Map(Box<Type>, Box<Type>),
    /// `T!`: the value and the error.
    Fail(Box<Type>, Box<Type>),
    Func(Vec<Type>, Box<Type>),
    Named(String),
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Shape {
    Handle,
    /// `type CourseId = new text`
    New(Type),
    Record(Vec<Field>),
    Enum(Vec<(String, Vec<Type>)>),
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Field {
    pub name: String,
    pub ty: Type,
    /// Whether the type gives a value for it, so that it can be left out.
    pub default: bool,
}

impl fmt::Display for Feature {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self.kind {
            Kind::Code => write!(f, "a newer module format"),
            Kind::Effect | Kind::Tell => write!(f, "the effect {}", self.name),
            Kind::Part => write!(f, "the part {}", self.name),
            Kind::Event => write!(f, "the event {}", self.name),
            Kind::Asset => write!(f, "the file {}", self.name),
            Kind::Android => write!(f, "leave to use {}", self.name),
            Kind::Extends => write!(f, "a class that extends {}", self.name),
            Kind::Engine => match Can::all().iter().find(|it| it.key() == self.name) {
                Some(can) => write!(f, "{can}"),
                None => write!(f, "something newer in the engine"),
            },
        }
    }
}

impl Type {
    /// The types right inside this one.
    fn inner(&self) -> Vec<&Type> {
        match self {
            Type::List(a) | Type::Opt(a) | Type::Private(a) => vec![a],
            Type::Map(a, b) | Type::Fail(a, b) => vec![a, b],
            Type::Func(inputs, result) => inputs.iter().chain([&**result]).collect(),
            _ => Vec::new(),
        }
    }
}

impl Shape {
    fn inner(&self) -> Vec<&Type> {
        match self {
            Shape::Handle => Vec::new(),
            Shape::New(ty) => vec![ty],
            Shape::Record(fields) => fields.iter().map(|field| &field.ty).collect(),
            Shape::Enum(cases) => cases.iter().flat_map(|case| &case.1).collect(),
        }
    }
}

impl List {
    /// The highest weight of all releases after `running` up to this one.
    pub fn weight_since(&self, running: u64) -> Weight {
        if self.urgent_at > running {
            Weight::Urgent
        } else if self.important_at > running {
            Weight::Important
        } else {
            Weight::Usual
        }
    }

    /// Follows every rule that `decode` checks, or says which one is broken.
    pub fn encode(&self) -> Result<Vec<u8>, &'static str> {
        let mut out = self.write();
        out.bytes.extend(drip_code::exports::encode(&self.exports)?);
        if out.bad_text {
            return Err("a text or the key is empty or longer than 255 bytes");
        }
        List::decode(&out.bytes)?;
        Ok(out.bytes)
    }

    /// The short name of what a build can do. Builds with the same one get the same releases. An app in the field asks the server for it, so
    /// it has nothing else in it: a new part of the list must not change it.
    pub fn short_name(&self) -> String {
        // The types of saved values say nothing about what a build can do.
        let names = self.names_from(self.types_of_features());
        let types = self.types.iter().filter(|(name, _)| names.contains(*name));
        let mut can = Writer::default();
        can.types(types.collect::<Vec<_>>());
        can.features(&self.features);
        can.list(&self.permissions, |out, name| out.text(name));
        super::sha256(&can.bytes).to_string()[..16].into()
    }

    /// The name of what will run in a build with this list inside, whatever the number, date and words are. A build lists all its capabilities, while a release lists
    /// only those it uses. Both have the same modules and rules for saved values.
    pub fn code(&self, inside: &List) -> Name {
        let names = self.names_from(self.saved.values().collect());
        let mut list = self.clone();
        list.number = 0;
        list.made_at = 0;
        list.important_at = 0;
        list.urgent_at = 0;
        list.way_back = None;
        list.preview = None;
        list.notes.clear();
        list.features.clear();
        list.permissions.clear();
        list.types.retain(|name, _| names.contains(name));
        if list.to_app {
            list.files.clone_from(&inside.files);
        }
        super::sha256(&list.write().bytes)
    }

    /// Takes out what would be put back under a name that this release doesn't save.
    pub fn keep_saved(&mut self) {
        let saved = &self.saved;
        self.restore.retain(|name, _| saved.contains_key(name));
    }

    fn types_of_features(&self) -> Vec<&Type> {
        let looks = self.features.values();
        looks
            .flat_map(|l| l.inputs.iter().map(|i| &i.1).chain([&l.result]))
            .collect()
    }

    /// Every name that these types lead to, also through other names.
    fn names_from<'a>(&'a self, mut open: Vec<&'a Type>) -> BTreeSet<&'a String> {
        let mut names = BTreeSet::new();
        while let Some(ty) = open.pop() {
            open.extend(ty.inner());
            if let Type::Named(name) = ty
                && names.insert(name)
                && let Some(shape) = self.types.get(name)
            {
                open.extend(shape.inner());
            }
        }
        names
    }

    fn write(&self) -> Writer {
        let mut out = Writer::default();
        out.bytes.extend(START);
        out.bytes.extend(VERSION.to_le_bytes());
        out.text(&self.app);
        out.bytes.extend(self.number.to_le_bytes());
        out.text(&self.made_for);
        out.bytes.extend(self.made_at.to_le_bytes());
        out.bytes.extend(self.key.turn.to_le_bytes());
        out.short(&self.key.public);
        out.types(&self.types);
        out.features(&self.features);
        out.list(&self.saved, |out, (name, ty)| {
            out.text(name);
            out.ty(ty);
        });
        out.list(&self.gone, |out, name| out.text(name));
        out.list(&self.hosts, |out, name| out.text(name));
        out.list(&self.permissions, |out, name| out.text(name));
        out.list(&self.files, |out, file| {
            out.bytes.extend(file.name.0);
            out.bytes.extend(file.size.to_le_bytes());
        });
        out.bytes.extend(self.important_at.to_le_bytes());
        out.bytes.extend(self.urgent_at.to_le_bytes());
        out.list(&self.notes, |out, (lang, note)| {
            out.text(lang);
            out.note(note);
        });
        out.bytes.push(self.to_app.into());
        out.list(&self.air_assets, |out, (path, asset)| {
            out.text(path);
            out.bytes.extend(asset.name.0);
            out.bytes.extend(asset.size.to_le_bytes());
            out.bytes.extend(asset.width.to_le_bytes());
            out.bytes.extend(asset.height.to_le_bytes());
        });
        let WayBack { from, to } = self.way_back.unwrap_or(WayBack { from: 0, to: 0 });
        out.bytes.extend(from.to_le_bytes());
        out.bytes.extend(to.to_le_bytes());
        out.list(&self.preview, |out, name| out.text(name));
        out.list(&self.restore, |out, (name, (from, to))| {
            out.text(name);
            out.bytes.extend(from.to_le_bytes());
            out.bytes.extend(to.to_le_bytes());
        });
        out
    }

    /// Never panics, whatever the bytes are.
    pub fn decode(bytes: &[u8]) -> Result<List, &'static str> {
        Self::read(bytes, true)
    }

    /// The signature covers all bytes, but the phone needs only the module's own defaults.
    pub fn for_phone(bytes: &[u8]) -> Result<List, &'static str> {
        Self::read(bytes, false)
    }

    fn read(bytes: &[u8], tools: bool) -> Result<List, &'static str> {
        if bytes.len() > MAX_LIST {
            return Err("it's too large");
        }
        let mut r = Reader(bytes);
        if r.take()? != *START {
            return Err("this isn't a list");
        }
        let mut older = false;
        match u32::from_le_bytes(r.take()?) {
            VERSION => {}
            BEFORE if tools => older = true,
            ..VERSION => return Err(OLDER),
            _ => return Err(NEWER),
        }
        // The fields are read in the order in which they are written here.
        let list = List {
            app: r.text()?,
            number: u64::from_le_bytes(r.take()?),
            made_for: r.text()?,
            made_at: u64::from_le_bytes(r.take()?),
            key: Key {
                turn: u32::from_le_bytes(r.take()?),
                public: r.short()?.into(),
            },
            types: r.sorted(|r| Ok((r.text()?, r.shape()?)))?,
            features: r.sorted(|r| {
                if older {
                    r.older_feature()
                } else {
                    r.feature()
                }
            })?,
            saved: r.sorted(|r| Ok((r.text()?, r.ty(DEPTH)?)))?,
            gone: r.sorted(|r| Ok((r.text()?, ())))?.into_keys().collect(),
            hosts: r.sorted(|r| Ok((r.host()?, ())))?.into_keys().collect(),
            permissions: r.sorted(|r| Ok((r.text()?, ())))?.into_keys().collect(),
            files: r.list(Reader::file)?,
            important_at: u64::from_le_bytes(r.take()?),
            urgent_at: u64::from_le_bytes(r.take()?),
            notes: r.sorted(|r| Ok((r.text()?, r.note()?)))?,
            to_app: if older {
                false
            } else {
                match r.take()? {
                    [0] => false,
                    [1] => true,
                    _ => return Err("a yes or no is neither"),
                }
            },
            air_assets: if older {
                BTreeMap::new()
            } else {
                r.sorted(Reader::air_asset)?
            },
            way_back: if older { None } else { r.way_back()? },
            preview: if older { None } else { r.preview()? },
            restore: if older {
                BTreeMap::new()
            } else {
                r.sorted(Reader::bad)?
            },
            exports: if tools {
                drip_code::exports::decode(r.0)?
            } else {
                drip_code::exports::frame(r.0)?;
                vec![]
            },
        };
        // What follows is from a newer Drip, and an app can do without it.
        if list.urgent_at > list.important_at || list.important_at > list.number {
            return Err("the weights don't fit");
        }
        let mut types = list.types_of_features();
        types.extend(list.saved.values());
        types.extend(list.types.values().flat_map(Shape::inner));
        let names = list.names_from(types);
        if names.iter().any(|name| !list.types.contains_key(*name)) {
            return Err("a type isn't described");
        }
        if list.to_app && (!list.files.is_empty() || !list.gone.is_empty()) {
            return Err("a release back to the app can't have files or gone values");
        }
        for (name, &(from, to)) in &list.restore {
            if from == 0 || from > to || to >= list.number {
                return Err("a value is put back from before the wrong releases");
            }
            if !list.saved.contains_key(name) {
                return Err("a value is put back that isn't saved");
            }
        }
        if let Some(back) = list.way_back {
            if back.from != list.number || back.to >= back.from {
                return Err("a way back has the wrong numbers");
            }
            if (back.to == 0) != list.to_app {
                return Err("a way back doesn't say whose code it brings");
            }
            // It only repairs, so it asks for nobody's attention.
            if list.important_at != 0 || !list.notes.is_empty() {
                return Err("a way back can't have weights or notes");
            }
            // It was signed before anybody knew what is wrong.
            if !list.restore.is_empty() {
                return Err("a way back can't put values back");
            }
        }
        if list.files.len() > MAX_FILES {
            return Err("it has too many files");
        }
        let size: u64 = list.files.iter().map(|file| u64::from(file.size)).sum();
        if size > MAX_RELEASE || list.files.iter().any(|file| file.size > MAX_FILE) {
            return Err("the files are too large");
        }
        if list.air_assets.len() > MAX_AIR_ASSETS {
            return Err("it has too many pictures over the air");
        }
        let mut air_total = 0u64;
        let mut seen_air: BTreeMap<Name, AirAsset> = BTreeMap::new();
        for (path, asset) in &list.air_assets {
            if !is_air_asset_path(path) {
                return Err("a picture over the air has a path that isn't allowed");
            }
            if asset.size == 0 || asset.size > MAX_FILE {
                return Err("a picture over the air is empty or too large");
            }
            if asset.width == 0
                || asset.height == 0
                || asset.width > MAX_AIR_ASSET_SIDE
                || asset.height > MAX_AIR_ASSET_SIDE
                || u64::from(asset.width) * u64::from(asset.height) > MAX_AIR_ASSET_PIXELS
            {
                return Err("a picture over the air has an invalid size");
            }
            if let Some(prev) = seen_air.insert(asset.name, *asset)
                && prev != *asset
            {
                return Err("two pictures over the air share a hash with different details");
            }
            air_total = air_total.saturating_add(u64::from(asset.size));
        }
        if air_total > MAX_AIR_ASSETS_TOTAL {
            return Err("the pictures over the air are too large");
        }
        Ok(list)
    }
}

#[derive(Default)]
struct Writer {
    bytes: Vec<u8>,
    /// A text or the key didn't fit, so the bytes are worth nothing.
    bad_text: bool,
}

impl Writer {
    fn text(&mut self, text: &str) {
        self.short(text.as_bytes());
    }

    fn short(&mut self, bytes: &[u8]) {
        self.bad_text |= bytes.is_empty() || bytes.len() > usize::from(u8::MAX);
        self.bytes.push(bytes.len() as u8);
        self.bytes.extend(bytes);
    }

    /// One that is too long gets a length that nobody reads.
    fn note(&mut self, text: &str) {
        let length = u16::try_from(text.len()).unwrap_or(u16::MAX);
        self.bytes.extend(length.to_le_bytes());
        self.bytes.extend(text.as_bytes());
    }

    fn list<T>(
        &mut self,
        items: impl IntoIterator<Item = T, IntoIter: ExactSizeIterator>,
        mut item: impl FnMut(&mut Self, T),
    ) {
        let items = items.into_iter();
        self.bytes.extend((items.len() as u32).to_le_bytes());
        items.for_each(|one| item(self, one));
    }

    fn types<'a>(
        &mut self,
        types: impl IntoIterator<Item = (&'a String, &'a Shape), IntoIter: ExactSizeIterator>,
    ) {
        self.list(types, |out, (name, shape)| {
            out.text(name);
            out.shape(shape);
        });
    }

    fn features(&mut self, features: &BTreeMap<Feature, Look>) {
        self.list(features, |out, (feature, look)| {
            out.bytes.push(feature.kind as u8);
            out.text(&feature.name);
            if feature.kind.has_look() {
                out.list(&look.inputs, |out, (name, ty)| {
                    out.text(name);
                    out.ty(ty);
                });
                out.ty(&look.result);
            }
        });
    }

    fn ty(&mut self, ty: &Type) {
        self.bytes.push(match ty {
            Type::Nil => 0,
            Type::Int => 1,
            Type::Num => 2,
            Type::Bool => 3,
            Type::Text => 4,
            Type::Duration => 5,
            Type::Time => 6,
            Type::Date => 7,
            Type::List(_) => 8,
            Type::Opt(_) => 9,
            Type::Private(_) => 10,
            Type::Map(..) => 11,
            Type::Fail(..) => 12,
            Type::Func(..) => 13,
            Type::Named(_) => 14,
        });
        match ty {
            Type::Named(name) => self.text(name),
            Type::Func(inputs, result) => {
                self.list(inputs, Self::ty);
                self.ty(result);
            }
            _ => ty.inner().into_iter().for_each(|ty| self.ty(ty)),
        }
    }

    fn shape(&mut self, shape: &Shape) {
        match shape {
            Shape::Handle => self.bytes.push(0),
            Shape::New(ty) => {
                self.bytes.push(1);
                self.ty(ty);
            }
            Shape::Record(fields) => {
                self.bytes.push(2);
                self.list(fields, |out, field| {
                    out.text(&field.name);
                    out.ty(&field.ty);
                    out.bytes.push(field.default.into());
                });
            }
            Shape::Enum(cases) => {
                self.bytes.push(3);
                self.list(cases, |out, (name, types)| {
                    out.text(name);
                    out.list(types, Self::ty);
                });
            }
        }
    }
}

type Read<T> = Result<T, &'static str>;

/// The bytes that are left.
struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn take<const N: usize>(&mut self) -> Read<[u8; N]> {
        let (chunk, rest) = self.0.split_first_chunk().ok_or("it ends too early")?;
        self.0 = rest;
        Ok(*chunk)
    }

    fn short(&mut self) -> Read<&'a [u8]> {
        let [length] = self.take()?;
        let (bytes, rest) = self
            .0
            .split_at_checked(length.into())
            .ok_or("it ends too early")?;
        self.0 = rest;
        if bytes.is_empty() {
            return Err("a text or the key is empty");
        }
        Ok(bytes)
    }

    fn text(&mut self) -> Read<String> {
        let text = str::from_utf8(self.short()?).map_err(|_| "a text isn't UTF-8")?;
        // They are shown to the developer, who shouldn't see something else than what is there.
        if text.contains(char::is_control) {
            return Err("a text has a character that can't be seen");
        }
        Ok(text.into())
    }

    fn note(&mut self) -> Read<String> {
        let length = usize::from(u16::from_le_bytes(self.take()?));
        if length == 0 || length > MAX_NOTE_BYTES {
            return Err("a note is empty or too long");
        }
        let (bytes, rest) = self.0.split_at_checked(length).ok_or("it ends too early")?;
        self.0 = rest;
        let text = str::from_utf8(bytes).map_err(|_| "a note isn't UTF-8")?;
        if text.contains(char::is_control) {
            return Err("a note has a character that can't be seen");
        }
        if text.chars().count() > MAX_NOTE_CHARS {
            return Err("a note has more than 300 characters");
        }
        Ok(text.into())
    }

    /// Names in other alphabets have to be written as `xn--`, so that two that look the same are never mixed up.
    fn host(&mut self) -> Read<String> {
        let host = self.text()?;
        let good = |c| matches!(c, b'a'..=b'z' | b'0'..=b'9' | b'.' | b'-' | b':' | b'*');
        if !host.bytes().all(good) {
            return Err("a web address has a character that isn't allowed");
        }
        Ok(host)
    }

    /// Reserves nothing, because the length may be wrong. Every item takes at least a byte.
    fn list<T>(&mut self, mut item: impl FnMut(&mut Self) -> Read<T>) -> Read<Vec<T>> {
        let length = u32::from_le_bytes(self.take()?);
        let mut items = Vec::new();
        for _ in 0..length {
            items.push(item(self)?);
        }
        Ok(items)
    }

    fn sorted<K: Ord, V>(
        &mut self,
        item: impl FnMut(&mut Self) -> Read<(K, V)>,
    ) -> Read<BTreeMap<K, V>> {
        let items = self.list(item)?;
        if !items.is_sorted_by(|a, b| a.0 < b.0) {
            return Err("names aren't in order, or one is there twice");
        }
        Ok(items.into_iter().collect())
    }

    fn kind_and_name(&mut self) -> Read<(Kind, String)> {
        let kind = match self.take()? {
            [0] => Kind::Code,
            [1] => Kind::Effect,
            [2] => Kind::Part,
            [3] => Kind::Event,
            [4] => Kind::Tell,
            [5] => Kind::Asset,
            [6] => Kind::Engine,
            [7] => Kind::Android,
            [8] => Kind::Extends,
            _ => return Err(NEWER),
        };
        Ok((kind, self.text()?))
    }

    fn look(&mut self) -> Read<Look> {
        let inputs = self.list(|r| Ok((r.text()?, r.ty(DEPTH)?)))?;
        Ok(Look::plain(inputs, self.ty(DEPTH)?))
    }

    fn feature(&mut self) -> Read<(Feature, Look)> {
        let (kind, name) = self.kind_and_name()?;
        let look = if kind.has_look() {
            self.look()?
        } else {
            Look::empty()
        };
        Ok((Feature { kind, name }, look))
    }

    fn older_feature(&mut self) -> Read<(Feature, Look)> {
        let [kind] = *self.0.first_chunk().ok_or("it ends too early")?;
        let own = (6..=8).contains(&kind);
        let feature = if own {
            self.0 = &self.0[1..];
            let name = format!("{kind} {}", self.text()?);
            Feature {
                kind: Kind::Engine,
                name,
            }
        } else {
            let (kind, name) = self.kind_and_name()?;
            Feature { kind, name }
        };
        let look = self.look()?;
        self.take::<8>()?;
        Ok((feature, look))
    }

    fn file(&mut self) -> Read<File> {
        Ok(File {
            name: Name(self.take()?),
            size: u32::from_le_bytes(self.take()?),
        })
    }

    fn way_back(&mut self) -> Read<Option<WayBack>> {
        let from = u64::from_le_bytes(self.take()?);
        let to = u64::from_le_bytes(self.take()?);
        match (from, to) {
            (0, 0) => Ok(None),
            (0, _) => Err("a way back has the wrong numbers"),
            _ => Ok(Some(WayBack { from, to })),
        }
    }

    fn preview(&mut self) -> Read<Option<String>> {
        let mut names = self.list(Self::text)?;
        if names.len() > 1 || names.iter().any(|name| !is_slug(name)) {
            return Err("a preview has a name that isn't allowed");
        }
        Ok(names.pop())
    }

    fn bad(&mut self) -> Read<(String, (u64, u64))> {
        let name = self.text()?;
        let from = u64::from_le_bytes(self.take()?);
        Ok((name, (from, u64::from_le_bytes(self.take()?))))
    }

    fn air_asset(&mut self) -> Read<(String, AirAsset)> {
        let path = self.text()?;
        let name = Name(self.take()?);
        let size = u32::from_le_bytes(self.take()?);
        let width = u32::from_le_bytes(self.take()?);
        let height = u32::from_le_bytes(self.take()?);
        Ok((
            path,
            AirAsset {
                name,
                size,
                width,
                height,
            },
        ))
    }

    /// `depth` is how many types may still be inside each other.
    fn ty(&mut self, depth: usize) -> Read<Type> {
        let Some(depth) = depth.checked_sub(1) else {
            return Err("too many types are inside each other");
        };
        let [case] = self.take()?;
        let mut inner = || self.ty(depth).map(Box::new);
        Ok(match case {
            0 => Type::Nil,
            1 => Type::Int,
            2 => Type::Num,
            3 => Type::Bool,
            4 => Type::Text,
            5 => Type::Duration,
            6 => Type::Time,
            7 => Type::Date,
            8 => Type::List(inner()?),
            9 => Type::Opt(inner()?),
            10 => Type::Private(inner()?),
            11 => Type::Map(inner()?, inner()?),
            12 => Type::Fail(inner()?, inner()?),
            13 => Type::Func(self.list(|r| r.ty(depth))?, Box::new(self.ty(depth)?)),
            14 => Type::Named(self.text()?),
            _ => return Err(NEWER),
        })
    }

    fn shape(&mut self) -> Read<Shape> {
        Ok(match self.take()? {
            [0] => Shape::Handle,
            [1] => Shape::New(self.ty(DEPTH)?),
            [2] => Shape::Record(self.fields()?),
            [3] => Shape::Enum(self.cases()?),
            _ => return Err(NEWER),
        })
    }

    fn cases(&mut self) -> Read<Vec<(String, Vec<Type>)>> {
        let cases = self.list(|r| Ok((r.text()?, r.list(|r| r.ty(DEPTH))?)))?;
        let names: BTreeSet<&String> = cases.iter().map(|case| &case.0).collect();
        if names.len() < cases.len() {
            return Err("an enum has two cases with one name");
        }
        Ok(cases)
    }

    fn fields(&mut self) -> Read<Vec<Field>> {
        let fields = self.list(|r| {
            Ok(Field {
                name: r.text()?,
                ty: r.ty(DEPTH)?,
                default: match r.take()? {
                    [0] => false,
                    [1] => true,
                    _ => return Err("a yes or no is neither"),
                },
            })
        })?;
        // Saved records are compared field by field, by name.
        let names: BTreeSet<&String> = fields.iter().map(|field| &field.name).collect();
        if names.len() < fields.len() {
            return Err("a record has two fields with one name");
        }
        Ok(fields)
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::sample;
    use super::*;

    #[test]
    fn plugin_defaults_are_signed_but_only_tools_need_their_values() {
        use drip_code::exports::{Constant, Export};
        let mut list = sample();
        let old = list.encode().unwrap();
        list.exports.push(Export {
            plugin: "other".into(),
            name: "show".into(),
            maker: "of".into(),
            value: Constant::Bool(true),
        });
        let bytes = list.encode().unwrap();
        assert_eq!(
            &bytes[old.len()..],
            b"DPL1\x14\0\x01\0\x05other\x04show\x02of\x01\x01\0\x01"
        );
        assert_eq!(list.short_name(), sample().short_name());
        assert_eq!(List::decode(&bytes), Ok(list));
        assert_eq!(List::for_phone(&bytes), Ok(sample()));
        for at in old.len() + 1..bytes.len() {
            assert!(List::decode(&bytes[..at]).is_err());
            assert!(List::for_phone(&bytes[..at]).is_err());
        }
        let signed = crate::release::join(b"signature", &bytes);
        let verify = move |_: &[u8], given: &[u8], _: &[u8]| given == bytes;
        assert!(crate::release::open(&signed, b"a", b"b", &verify).is_ok());
        let mut changed = signed;
        *changed.last_mut().unwrap() = 2;
        assert!(crate::release::open(&changed, b"a", b"b", &verify).is_err());
        assert!(List::decode(&changed[13..]).is_err());
        assert_eq!(List::for_phone(&changed[13..]), Ok(sample()));
    }

    #[test]
    fn gives_the_same_list_back() {
        let bytes = sample().encode().unwrap();
        assert_eq!(List::decode(&bytes), Ok(sample()));
    }

    #[test]
    fn bundled_files_are_part_of_what_a_build_can_do() {
        let mut with_font = sample();
        with_font.features.insert(
            Feature {
                kind: Kind::Asset,
                name: "fonts/Inter.ttf".into(),
            },
            Look {
                inputs: vec![],
                result: Type::Nil,
            },
        );
        let bytes = with_font.encode().unwrap();
        assert_eq!(List::decode(&bytes), Ok(with_font.clone()));
        assert_ne!(with_font.short_name(), sample().short_name());
        assert_eq!(
            crate::release::lacks(&sample(), &with_font),
            [crate::release::Lack::Missing(Feature {
                kind: Kind::Asset,
                name: "fonts/Inter.ttf".into(),
            })]
        );
        assert_eq!(crate::release::lacks(&with_font, &sample()), []);
    }

    /// Written by hand from `docs/release.md`, so a mistake that both sides share shows up.
    #[test]
    fn has_the_bytes_of_the_document() {
        let named = |name: &str| Type::Named(name.into());
        let list = List {
            app: "a.b".into(),
            number: 7,
            made_for: "ab".into(),
            made_at: 259,
            key: Key {
                turn: 5,
                public: vec![8, 9],
            },
            types: BTreeMap::from([
                (
                    "Id".into(),
                    Shape::New(Type::Map(Type::Text.into(), Type::Int.into())),
                ),
                (
                    "R".into(),
                    Shape::Record(vec![Field {
                        name: "x".into(),
                        ty: named("Id"),
                        default: true,
                    }]),
                ),
            ]),
            features: BTreeMap::from([(
                Feature {
                    kind: Kind::Effect,
                    name: "C.s".into(),
                },
                Look {
                    inputs: vec![("u".into(), Type::Opt(Type::Bool.into()))],
                    result: Type::Func(vec![Type::Num], Type::Nil.into()),
                },
            )]),
            saved: BTreeMap::from([("s".into(), named("R"))]),
            gone: BTreeSet::from(["g".into()]),
            hosts: BTreeSet::from(["h.io".into()]),
            permissions: BTreeSet::from(["P".into()]),
            files: vec![File {
                name: Name([9; 32]),
                size: 258,
            }],
            important_at: 6,
            urgent_at: 4,
            to_app: false,
            air_assets: BTreeMap::from([(
                "pictures/a.webp".into(),
                AirAsset {
                    name: Name([7; 32]),
                    size: 513,
                    width: 640,
                    height: 480,
                },
            )]),
            way_back: None,
            preview: Some("p".into()),
            restore: BTreeMap::from([("s".into(), (5, 6))]),
            exports: vec![],
            notes: BTreeMap::from([("en".into(), "Hi".into()), ("hi".into(), "\u{928}".into())]),
        };
        let bytes: &[&[u8]] = &[
            b"DREL\x07\0\0\0",
            b"\x03a.b\x07\0\0\0\0\0\0\0",
            b"\x02ab\x03\x01\0\0\0\0\0\0\x05\0\0\0\x02\x08\x09",
            b"\x02\0\0\0\x02Id\x01\x0b\x04\x01",
            b"\x01R\x02\x01\0\0\0\x01x\x0e\x02Id\x01",
            b"\x01\0\0\0\x01\x03C.s\x01\0\0\0\x01u\x09\x03\x0d\x01\0\0\0\x02\0",
            b"\x01\0\0\0\x01s\x0e\x01R",
            b"\x01\0\0\0\x01g",
            b"\x01\0\0\0\x04h.io",
            b"\x01\0\0\0\x01P",
            b"\x01\0\0\0",
            &[9; 32],
            b"\x02\x01\0\0",
            b"\x06\0\0\0\0\0\0\0\x04\0\0\0\0\0\0\0",
            b"\x02\0\0\0\x02en\x02\0Hi\x02hi\x03\0\xe0\xa4\xa8",
            b"\0",
            b"\x01\0\0\0\x0fpictures/a.webp",
            &[7; 32],
            b"\x01\x02\0\0\x80\x02\0\0\xe0\x01\0\0",
            &[0; 16],
            b"\x01\0\0\0\x01p",
            b"\x01\0\0\0\x01s\x05\0\0\0\0\0\0\0\x06\0\0\0\0\0\0\0",
        ];
        assert_eq!(list.encode().unwrap(), bytes.concat());
    }

    /// Each byte with each bit changed, and as the numbers next to it. What can still be read has exactly one way to write it.
    #[test]
    fn damaged_bytes_never_panic() {
        let bytes = sample().encode().unwrap();
        let mut read = 0;
        for at in 0..bytes.len() {
            assert!(List::decode(&bytes[..at]).is_err());
            let bits = (0..8).map(|bit| bytes[at] ^ 1 << bit);
            for other in bits.chain([bytes[at].wrapping_add(1), bytes[at].wrapping_sub(1)]) {
                let mut bad = bytes.clone();
                bad[at] = other;
                if let Ok(list) = List::decode(&bad) {
                    assert_eq!(list.encode().unwrap(), bad);
                    read += 1;
                }
            }
        }
        assert!(read > 0);
    }

    /// An app stays on phones for years, while the lists for it come from ever newer versions of Drip.
    #[test]
    fn an_app_reads_the_lists_of_a_newer_drip() {
        let bytes = sample().encode().unwrap();
        let more = [&bytes[..], b"\x03\0\0\0 something new"].concat();
        assert_eq!(List::decode(&more), Ok(sample()));

        // What it can't leave out, it names: a later version, and a kind of feature and a type that it doesn't know.
        let changed = |part: &[u8], at: usize| {
            let start = bytes.windows(part.len()).position(|it| it == part);
            let mut bytes = bytes.clone();
            bytes[start.unwrap() + at] = 99;
            List::decode(&bytes)
        };
        assert_eq!(changed(b"DREL", 4), Err(NEWER));
        assert_eq!(changed(b"\x01\x0aClock.wait", 0), Err(NEWER));
        assert_eq!(changed(b"\x04time\x05", 5), Err(NEWER));
    }

    /// Apps in the field ask for these names. If this test fails, the change needs another way, or no app finds its releases any more.
    #[test]
    fn the_short_name_never_changes() {
        let name = sample().short_name();
        let other = List {
            app: "another".into(),
            number: 9,
            important_at: 9,
            notes: BTreeMap::from([("en".into(), "Hi".into())]),
            ..sample()
        };
        assert_eq!(other.short_name(), name);
        assert_eq!(name, "3ad4eca956def9c3");
    }

    #[test]
    fn everything_has_a_limit() {
        let why = |change: &dyn Fn(&mut List)| {
            let mut list = sample();
            change(&mut list);
            list.encode().unwrap_err()
        };
        let file = |size| File {
            name: Name([1; 32]),
            size,
        };
        let long = "a text or the key is empty or longer than 255 bytes";
        assert_eq!(why(&|l| l.app = "x".repeat(256)), long);
        assert_eq!(why(&|l| l.app.clear()), long);
        assert_eq!(why(&|l| l.made_for.clear()), long);
        assert_eq!(why(&|l| l.key.public.clear()), long);
        let unseen = "a text has a character that can't be seen";
        assert_eq!(why(&|l| l.app = "a\nb".into()), unseen);
        assert_eq!(
            why(&|l| l.files = vec![file(1); MAX_FILES + 1]),
            "it has too many files"
        );
        assert_eq!(
            why(&|l| l.files = vec![file(MAX_FILE + 1)]),
            "the files are too large"
        );
        assert_eq!(
            why(&|l| l.files = vec![file(MAX_FILE); 5]),
            "the files are too large"
        );
        let host = "a web address has a character that isn't allowed";
        for bad in ["Bad.com", "b\u{430}nk.com", "a.com/x", "a.com b.com"] {
            assert_eq!(why(&|l| _ = l.hosts.insert(bad.into())), host);
        }
        assert_eq!(
            why(&|l| l.hosts = (0..20_000).map(|n| format!("{n}.example.com")).collect()),
            "it's too large"
        );
        let nested = |depth| (1..depth).fold(Type::Int, |ty, _| Type::List(ty.into()));
        let save = |l: &mut List, ty| _ = l.saved.insert("deep".into(), ty);
        assert_eq!(
            why(&|l| save(l, nested(DEPTH + 1))),
            "too many types are inside each other"
        );
        let mut list = sample();
        save(&mut list, nested(DEPTH));
        assert!(list.encode().is_ok());
        assert_eq!(
            why(&|l| save(l, Type::Named("Gone".into()))),
            "a type isn't described"
        );
    }

    #[test]
    fn notes_count_letters_and_weights_cover_skipped_releases() {
        let mut list = sample();
        list.number = 6;
        list.important_at = 5;
        list.urgent_at = 4;
        assert_eq!(list.weight_since(3), Weight::Urgent);
        assert_eq!(list.weight_since(4), Weight::Important);
        assert_eq!(list.weight_since(5), Weight::Usual);

        // 300 Hindi characters (~900 UTF-8 bytes) fit; 301 do not.
        let hindi_300: String = "क".repeat(MAX_NOTE_CHARS);
        assert_eq!(hindi_300.len(), 900);
        list.notes.insert("hi".into(), hindi_300.clone());
        list.notes.insert("en".into(), "Fixes".into());
        let bytes = list.encode().unwrap();
        let read = List::decode(&bytes).unwrap();
        assert_eq!(read, list);

        // 300 4-byte characters (1200 bytes) fit; 301 characters are refused.
        let mut emoji_ok = list.clone();
        emoji_ok
            .notes
            .insert("en".into(), "🎉".repeat(MAX_NOTE_CHARS));
        assert!(emoji_ok.encode().is_ok());

        let mut too_many_chars = list.clone();
        too_many_chars
            .notes
            .insert("en".into(), "a".repeat(MAX_NOTE_CHARS + 1));
        assert_eq!(
            too_many_chars.encode(),
            Err("a note has more than 300 characters")
        );

        let mut too_many_hindi = list.clone();
        too_many_hindi
            .notes
            .insert("hi".into(), "क".repeat(MAX_NOTE_CHARS + 1));
        assert_eq!(
            too_many_hindi.encode(),
            Err("a note has more than 300 characters")
        );

        // Longer than its length can say.
        let mut far_too_long = list.clone();
        (far_too_long.notes).insert("en".into(), "a".repeat((1 << 16) + 5));
        assert_eq!(far_too_long.encode(), Err("a note is empty or too long"));

        let mut bad_order = sample();
        bad_order.number = 6;
        bad_order.important_at = 4;
        bad_order.urgent_at = 5;
        assert_eq!(bad_order.encode(), Err("the weights don't fit"));

        let mut future = sample();
        future.number = 6;
        future.important_at = 7;
        assert_eq!(future.encode(), Err("the weights don't fit"));

        let mut control = list.clone();
        control.notes.insert("en".into(), "a\nb".into());
        assert_eq!(
            control.encode(),
            Err("a note has a character that can't be seen")
        );
    }

    #[test]
    fn what_the_engine_does_has_only_a_name() {
        let mut build = sample();
        let feature = |name: &str| Feature {
            kind: Kind::Engine,
            name: name.into(),
        };
        let all = Can::all().iter().map(|it| feature(&it.key()));
        build.features.extend(all.map(|it| (it, Look::empty())));
        let bytes = build.encode().unwrap();
        assert_eq!(List::decode(&bytes), Ok(build.clone()));
        let words = ["run SortL", "look blur", "when dark", "draw.wheel 3"]
            .map(|it| feature(it).to_string());
        let want = [
            "the instruction SortL",
            "the look `blur`",
            "the look for `dark`",
            "something newer in the engine",
        ];
        assert_eq!(words, want);
        let mut older = build.clone();
        older.features.remove(&feature("look blur"));
        assert_ne!(older.short_name(), build.short_name());
        let lacks = crate::release::lacks(&older, &build);
        assert_eq!(lacks, [crate::release::Lack::Missing(feature("look blur"))]);
    }

    #[test]
    fn the_tools_still_read_what_an_older_app_saved() {
        let mut list = sample();
        list.features.retain(|it, _| it.kind != Kind::Asset);
        let mut old = list.encode().unwrap();
        let mut types = Writer::default();
        types.types(&list.types);
        let found = old
            .windows(types.bytes.len())
            .position(|it| it == types.bytes);
        let from = found.unwrap() + types.bytes.len();
        let mut now = Writer::default();
        now.features(&list.features);
        let mut before = Writer::default();
        before.list(&list.features, |out, (feature, look)| {
            out.bytes.push(feature.kind as u8);
            out.text(&feature.name);
            out.list(&look.inputs, |out, (name, ty)| {
                out.text(name);
                out.ty(ty);
            });
            out.ty(&look.result);
            out.bytes.extend([7; 8]);
        });
        old.splice(from..from + now.bytes.len(), before.bytes);
        old.truncate(old.len() - 5); // v2 had no `to_app` byte or `air_assets` list
        old[4] = 2;
        assert_eq!(List::decode(&old), Ok(list));
        assert_eq!(List::for_phone(&old), Err(OLDER));
        // v3 is no longer kept on either side.
        old[4] = 3;
        assert_eq!(List::decode(&old), Err(OLDER));
        assert_eq!(List::for_phone(&old), Err(OLDER));
        old[4] = 1;
        assert_eq!(List::decode(&old), Err(OLDER));
    }

    #[test]
    fn only_an_older_release_can_have_saved_something_wrongly() {
        let mut list = sample();
        list.number = 9;
        let name = list.saved.keys().next().unwrap().clone();
        let with = |from, to| {
            let mut list = list.clone();
            list.restore.insert(name.clone(), (from, to));
            list
        };
        for good in [with(1, 1), with(3, 8)] {
            let bytes = good.encode().unwrap();
            assert_eq!(List::decode(&bytes), Ok(good.clone()));
            assert_eq!(List::for_phone(&bytes), Ok(good.clone()));
            assert_eq!(good.short_name(), list.short_name());
            // A release that failed without it may work with it.
            assert_ne!(good.code(&list), list.code(&list));
        }
        for bad in [with(0, 3), with(4, 3), with(3, 9), with(9, 9)] {
            let why = "a value is put back from before the wrong releases";
            assert_eq!(bad.encode(), Err(why));
        }
        let mut other = list.clone();
        other.restore.insert("nobody".into(), (3, 3));
        assert_eq!(other.encode(), Err("a value is put back that isn't saved"));
    }

    #[test]
    fn to_app_roundtrip_and_hostile_refusals() {
        let mut list = sample();
        list.to_app = true;
        list.files.clear();
        list.gone.clear();
        let bytes = list.encode().unwrap();
        assert_eq!(List::decode(&bytes), Ok(list.clone()));
        assert_eq!(List::for_phone(&bytes), Ok(list.clone()));
        assert_eq!(list.short_name(), sample().short_name());

        // `to_app` may carry `air_assets` (pictures inside the app are still fetched on demand).
        let mut with_air = list.clone();
        with_air.air_assets.insert(
            "pictures/hero.webp".into(),
            AirAsset {
                name: Name([3; 32]),
                size: 1024,
                width: 800,
                height: 600,
            },
        );
        let air_bytes = with_air.encode().unwrap();
        assert_eq!(List::decode(&air_bytes), Ok(with_air.clone()));
        assert_eq!(List::for_phone(&air_bytes), Ok(with_air));

        // Hostile: `to_app` with files or `gone` is refused when encoded or decoded.
        let mut with_files = sample();
        with_files.gone.clear();
        let mut raw_files = with_files.encode().unwrap();
        let flag_at = raw_files.len() - 29;
        raw_files[flag_at] = 1;
        assert_eq!(
            List::decode(&raw_files),
            Err("a release back to the app can't have files or gone values")
        );
        assert_eq!(
            List::for_phone(&raw_files),
            Err("a release back to the app can't have files or gone values")
        );
        with_files.to_app = true;
        assert!(with_files.encode().is_err());

        let mut with_gone = sample();
        with_gone.files.clear();
        let mut raw_gone = with_gone.encode().unwrap();
        let flag_at = raw_gone.len() - 29;
        raw_gone[flag_at] = 1;
        assert_eq!(
            List::decode(&raw_gone),
            Err("a release back to the app can't have files or gone values")
        );
        assert_eq!(
            List::for_phone(&raw_gone),
            Err("a release back to the app can't have files or gone values")
        );
        with_gone.to_app = true;
        assert!(with_gone.encode().is_err());

        // Hostile: invalid flag byte (> 1).
        let mut bad_flag = bytes.clone();
        let flag_at = bad_flag.len() - 29;
        bad_flag[flag_at] = 2;
        assert_eq!(List::decode(&bad_flag), Err("a yes or no is neither"));
        assert_eq!(List::for_phone(&bad_flag), Err("a yes or no is neither"));

        // Hostile: truncated before `to_app` byte or inside `air_assets` count.
        assert_eq!(
            List::decode(&bytes[..bytes.len() - 5]),
            Err("it ends too early")
        );
        assert_eq!(
            List::decode(&bytes[..bytes.len() - 1]),
            Err("it ends too early")
        );
    }

    #[test]
    fn air_assets_roundtrip_and_refuses_fonts_icons_sounds_and_traversal() {
        let asset = |byte: u8| AirAsset {
            name: Name([byte; 32]),
            size: 12_345,
            width: 800,
            height: 600,
        };
        let mut list = sample();
        list.air_assets
            .insert("pictures/hero.webp".into(), asset(1));
        list.air_assets
            .insert("pictures/onboarding/step1.png".into(), asset(2));
        // Two paths may share the exact same file hash and details.
        list.air_assets
            .insert("pictures/hero_copy.webp".into(), asset(1));
        let bytes = list.encode().unwrap();
        assert_eq!(List::decode(&bytes), Ok(list.clone()));
        assert_eq!(List::for_phone(&bytes), Ok(list.clone()));
        assert_eq!(list.short_name(), sample().short_name());

        // Hostile: two paths with the same hash but different size or dimensions.
        let mut conflict = list.clone();
        conflict.air_assets.insert(
            "pictures/hero_copy.webp".into(),
            AirAsset {
                size: 999,
                ..asset(1)
            },
        );
        assert_eq!(
            conflict.encode(),
            Err("two pictures over the air share a hash with different details")
        );
        let mut diff_dims = list.clone();
        diff_dims.air_assets.insert(
            "pictures/hero_copy.webp".into(),
            AirAsset {
                width: 400,
                ..asset(1)
            },
        );
        assert_eq!(
            diff_dims.encode(),
            Err("two pictures over the air share a hash with different details")
        );

        // Hostile paths: fonts, icons, sounds, traversal, absolute paths, hidden segments, backslash.
        for bad in [
            "fonts/Inter.ttf",
            "icons/bell.png",
            "sounds/tick.wav",
            "pictures/",
            "pictures/../secret.png",
            "pictures/a/../../secret.png",
            "pictures/./a.png",
            "pictures/.hidden.png",
            "/pictures/hero.png",
            "/etc/passwd",
            "pictures//hero.png",
            "pictures/a\\b.png",
            "hero.png",
        ] {
            let mut wrong = sample();
            wrong.air_assets.insert(bad.into(), asset(3));
            assert_eq!(
                wrong.encode(),
                Err("a picture over the air has a path that isn't allowed"),
                "{bad}"
            );
        }

        // Hostile dimensions: zero, over 16384 side, or over 16M pixels.
        for (width, height) in [
            (0, 100),
            (100, 0),
            (MAX_AIR_ASSET_SIDE + 1, 10),
            (10, MAX_AIR_ASSET_SIDE + 1),
            (5_000, 5_000),
        ] {
            let mut wrong = sample();
            wrong.air_assets.insert(
                "pictures/bad.png".into(),
                AirAsset {
                    name: Name([4; 32]),
                    size: 100,
                    width,
                    height,
                },
            );
            assert_eq!(
                wrong.encode(),
                Err("a picture over the air has an invalid size"),
                "{width}x{height}"
            );
        }
    }

    #[test]
    fn air_assets_enforces_count_file_and_total_size_caps() {
        let entry = |i: usize, size: u32| {
            let mut hash = [0u8; 32];
            hash[0] = i as u8;
            (
                format!("pictures/p{i:03}.webp"),
                AirAsset {
                    name: Name(hash),
                    size,
                    width: 64,
                    height: 64,
                },
            )
        };

        // 64 entries fit; 65 are refused.
        let mut sixty_four = sample();
        for i in 0..MAX_AIR_ASSETS {
            let (path, asset) = entry(i, 100);
            sixty_four.air_assets.insert(path, asset);
        }
        assert!(sixty_four.encode().is_ok());

        let mut sixty_five = sixty_four.clone();
        let (path, asset) = entry(MAX_AIR_ASSETS, 100);
        sixty_five.air_assets.insert(path, asset);
        assert_eq!(
            sixty_five.encode(),
            Err("it has too many pictures over the air")
        );

        // 0 bytes or over 4 MB per file are refused.
        for bad_size in [0, MAX_FILE + 1] {
            let mut wrong = sample();
            let (path, asset) = entry(0, bad_size);
            wrong.air_assets.insert(path, asset);
            assert_eq!(
                wrong.encode(),
                Err("a picture over the air is empty or too large"),
                "{bad_size}"
            );
        }

        // 8 x 4 MB = 32 MB fits; 8 x 4 MB + 1 byte is refused.
        let mut exact_max = sample();
        for i in 0..8 {
            let (path, asset) = entry(i, MAX_FILE);
            exact_max.air_assets.insert(path, asset);
        }
        assert!(exact_max.encode().is_ok());

        let mut over_max = exact_max;
        let (path, asset) = entry(8, 1);
        over_max.air_assets.insert(path, asset);
        assert_eq!(
            over_max.encode(),
            Err("the pictures over the air are too large")
        );
    }
}
