//! What a release or an app build is, and its bytes. There is one way to write each list, so that two lists are the same
//! exactly when their bytes are.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use super::{MAX_FILE, MAX_FILES, MAX_LIST, MAX_RELEASE, Name};

const START: &[u8; 4] = b"DREL";
const VERSION_1: u32 = 1;
const VERSION_2: u32 = 2;
/// How many types may be inside each other. Reading them uses the stack.
const DEPTH: usize = 16;
/// The most characters in a release note, for the writer.
pub const MAX_NOTE_CHARS: usize = 300;
/// The most UTF-8 bytes in a release note (300 4-byte characters).
pub const MAX_NOTE_BYTES: usize = MAX_NOTE_CHARS * 4;
/// The most languages that a release can carry notes for.
pub const MAX_NOTES: usize = 128;

/// How much a release matters, as `drip release --weight` set it. No weight restarts the app by itself.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug, Default)]
pub enum Weight {
    #[default]
    Usual,
    Important,
    Urgent,
}

impl Weight {
    pub fn as_u8(self) -> u8 {
        match self {
            Weight::Usual => 0,
            Weight::Important => 1,
            Weight::Urgent => 2,
        }
    }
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
    /// Highest release number up to `number` whose weight is `Important` or `Urgent`, or 0.
    pub important_at: u64,
    /// Highest release number up to `number` whose weight is `Urgent`, or 0.
    pub urgent_at: u64,
    /// Optional short release note for each language (at most 300 characters each).
    pub notes: BTreeMap<String, String>,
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
    /// A version of the instructions
    Code,
    Effect,
    Part,
    Event,
    /// An effect that is only told something. Nobody waits for it.
    Tell,
}

/// What a feature looks like from the script.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Look {
    pub inputs: Vec<(String, Type)>,
    pub result: Type,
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
            Kind::Code => write!(f, "version {} of the instructions", self.name),
            Kind::Effect | Kind::Tell => write!(f, "the effect {}", self.name),
            Kind::Part => write!(f, "the part {}", self.name),
            Kind::Event => write!(f, "the event {}", self.name),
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
    /// The weight of this release alone.
    pub fn weight(&self) -> Weight {
        if self.number > 0 && self.urgent_at == self.number {
            Weight::Urgent
        } else if self.number > 0 && self.important_at == self.number {
            Weight::Important
        } else {
            Weight::Usual
        }
    }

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

    /// The note for `language`, falling back to its base tag and then `main`.
    pub fn note(&self, language: &str, main: &str) -> Option<&str> {
        if let Some(note) = self.notes.get(language) {
            return Some(note);
        }
        if let Some((base, _)) = language.split_once('-')
            && let Some(note) = self.notes.get(base)
        {
            return Some(note);
        }
        self.notes.get(main).map(String::as_str)
    }

    /// Whether this list needs version 2 bytes.
    pub fn has_v2(&self) -> bool {
        self.important_at > 0 || self.urgent_at > 0 || !self.notes.is_empty()
    }

    /// Follows every rule that `decode` checks, or says which one is broken.
    pub fn encode(&self) -> Result<Vec<u8>, &'static str> {
        let out = self.write();
        if out.bad_text {
            return Err("a text or the key is empty or longer than 255 bytes");
        }
        if out.bad_note {
            return Err("a note is empty or longer than 1200 bytes");
        }
        List::decode(&out.bytes)?;
        Ok(out.bytes)
    }

    /// The short name of what a build can do. Builds with the same one get the same releases.
    pub fn short_name(&self) -> String {
        // The types of saved values say nothing about what a build can do.
        let names = self.names_from(self.types_of_features());
        let types = self.types.iter().filter(|(name, _)| names.contains(*name));
        let can = List {
            types: types.map(|(n, shape)| (n.clone(), shape.clone())).collect(),
            features: self.features.clone(),
            permissions: self.permissions.clone(),
            ..List::default()
        };
        super::sha256(&can.write().bytes).to_string()[..16].into()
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
        let v2 = self.has_v2();
        let version = if v2 { VERSION_2 } else { VERSION_1 };
        out.bytes.extend(START);
        out.bytes.extend(version.to_le_bytes());
        out.text(&self.app);
        out.bytes.extend(self.number.to_le_bytes());
        out.text(&self.made_for);
        out.bytes.extend(self.made_at.to_le_bytes());
        out.bytes.extend(self.key.turn.to_le_bytes());
        out.short(&self.key.public);
        out.list(&self.types, |out, (name, shape)| {
            out.text(name);
            out.shape(shape);
        });
        out.list(&self.features, |out, (feature, look)| {
            out.bytes.push(feature.kind as u8);
            out.text(&feature.name);
            out.list(&look.inputs, |out, (name, ty)| {
                out.text(name);
                out.ty(ty);
            });
            out.ty(&look.result);
        });
        out.list(&self.saved, |out, (name, ty)| {
            out.text(name);
            out.ty(ty);
        });
        out.list(&self.gone, |out, name| out.text(name));
        out.list(&self.hosts, |out, host| out.text(host));
        out.list(&self.permissions, |out, name| out.text(name));
        out.list(&self.files, |out, file| {
            out.bytes.extend(file.name.0);
            out.bytes.extend(file.size.to_le_bytes());
        });
        if v2 {
            out.bytes.extend(self.important_at.to_le_bytes());
            out.bytes.extend(self.urgent_at.to_le_bytes());
            out.list(&self.notes, |out, (lang, note)| {
                out.text(lang);
                out.note(note);
            });
        }
        out
    }

    /// Never panics, whatever the bytes are.
    pub fn decode(bytes: &[u8]) -> Result<List, &'static str> {
        if bytes.len() > MAX_LIST {
            return Err("it's too large");
        }
        let mut r = Reader(bytes);
        if r.take()? != *START {
            return Err("this isn't a list");
        }
        let version = u32::from_le_bytes(r.take()?);
        if version != VERSION_1 && version != VERSION_2 {
            return Err("the version is unknown");
        }
        // The fields are read in the order in which they are written here.
        let mut list = List {
            app: r.text()?,
            number: u64::from_le_bytes(r.take()?),
            made_for: r.text()?,
            made_at: u64::from_le_bytes(r.take()?),
            key: Key {
                turn: u32::from_le_bytes(r.take()?),
                public: r.short()?.into(),
            },
            types: r.sorted(|r| Ok((r.text()?, r.shape()?)))?,
            features: r.sorted(Reader::feature)?,
            saved: r.sorted(|r| Ok((r.text()?, r.ty(DEPTH)?)))?,
            gone: r.sorted(|r| Ok((r.text()?, ())))?.into_keys().collect(),
            hosts: r.sorted(|r| Ok((r.host()?, ())))?.into_keys().collect(),
            permissions: r.sorted(|r| Ok((r.text()?, ())))?.into_keys().collect(),
            files: r.list(Reader::file)?,
            important_at: 0,
            urgent_at: 0,
            notes: BTreeMap::new(),
        };
        if version == VERSION_2 {
            list.important_at = u64::from_le_bytes(r.take()?);
            list.urgent_at = u64::from_le_bytes(r.take()?);
            list.notes = r.sorted(|r| Ok((r.text()?, r.note()?)))?;
            if list.notes.len() > MAX_NOTES {
                return Err("it has too many notes");
            }
            if list.urgent_at > list.important_at || list.important_at > list.number {
                return Err("the weights don't fit");
            }
            if !list.has_v2() {
                return Err("version 2 has nothing new");
            }
        }
        if !r.0.is_empty() {
            return Err("something follows it");
        }
        let mut types = list.types_of_features();
        types.extend(list.saved.values());
        types.extend(list.types.values().flat_map(Shape::inner));
        let names = list.names_from(types);
        if names.iter().any(|name| !list.types.contains_key(*name)) {
            return Err("a type isn't described");
        }
        if list.files.len() > MAX_FILES {
            return Err("it has too many files");
        }
        let size: u64 = list.files.iter().map(|file| u64::from(file.size)).sum();
        if size > MAX_RELEASE || list.files.iter().any(|file| file.size > MAX_FILE) {
            return Err("the files are too large");
        }
        Ok(list)
    }
}

#[derive(Default)]
struct Writer {
    bytes: Vec<u8>,
    /// A text or the key didn't fit, so the bytes are worth nothing.
    bad_text: bool,
    /// A release note didn't fit, so the bytes are worth nothing.
    bad_note: bool,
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

    fn note(&mut self, text: &str) {
        let bytes = text.as_bytes();
        self.bad_note |= bytes.is_empty() || bytes.len() > MAX_NOTE_BYTES;
        let len = u16::try_from(bytes.len()).unwrap_or(u16::MAX);
        self.bytes.extend(len.to_le_bytes());
        self.bytes.extend(bytes);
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

    fn feature(&mut self) -> Read<(Feature, Look)> {
        let kind = match self.take()? {
            [0] => Kind::Code,
            [1] => Kind::Effect,
            [2] => Kind::Part,
            [3] => Kind::Event,
            [4] => Kind::Tell,
            _ => return Err("a kind of feature is unknown"),
        };
        let name = self.text()?;
        let inputs = self.list(|r| Ok((r.text()?, r.ty(DEPTH)?)))?;
        let result = self.ty(DEPTH)?;
        Ok((Feature { kind, name }, Look { inputs, result }))
    }

    fn file(&mut self) -> Read<File> {
        Ok(File {
            name: Name(self.take()?),
            size: u32::from_le_bytes(self.take()?),
        })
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
            _ => return Err("a type is unknown"),
        })
    }

    fn shape(&mut self) -> Read<Shape> {
        Ok(match self.take()? {
            [0] => Shape::Handle,
            [1] => Shape::New(self.ty(DEPTH)?),
            [2] => Shape::Record(self.fields()?),
            [3] => Shape::Enum(self.list(|r| Ok((r.text()?, r.list(|r| r.ty(DEPTH))?)))?),
            _ => return Err("a kind of type is unknown"),
        })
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
    fn gives_the_same_list_back() {
        let bytes = sample().encode().unwrap();
        assert_eq!(List::decode(&bytes), Ok(sample()));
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
            important_at: 0,
            urgent_at: 0,
            notes: BTreeMap::new(),
        };
        let bytes: &[&[u8]] = &[
            b"DREL\x01\0\0\0",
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
        assert!(List::decode(&[&bytes[..], &[0]].concat()).is_err());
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
    fn v2_has_the_bytes_of_the_document_and_unique_encoding() {
        let mut list = sample();
        list.number = 6;
        list.important_at = 5;
        list.urgent_at = 4;
        list.notes = BTreeMap::from([
            ("en".into(), "Fixes sign-in".into()),
            ("hi".into(), "साइन-इन ठीक किया".into()),
        ]);
        let bytes = list.encode().unwrap();
        assert_eq!(&bytes[0..8], b"DREL\x02\0\0\0");
        assert_eq!(List::decode(&bytes), Ok(list.clone()));
        // Every single bit flip or truncation either fails or decodes to a canonical list.
        for at in 0..bytes.len() {
            assert!(List::decode(&bytes[..at]).is_err());
            for bit in 0..8 {
                let mut bad = bytes.clone();
                bad[at] ^= 1 << bit;
                if let Ok(decoded) = List::decode(&bad) {
                    assert_eq!(decoded.encode().unwrap(), bad);
                }
            }
        }
        // All-default v2 is refused, so every list has only one valid encoding.
        let mut v1 = sample().encode().unwrap();
        v1[4] = 2;
        v1.extend(0u64.to_le_bytes());
        v1.extend(0u64.to_le_bytes());
        v1.extend(0u32.to_le_bytes());
        assert_eq!(List::decode(&v1), Err("version 2 has nothing new"));
    }

    #[test]
    fn notes_count_letters_and_weights_cover_skipped_releases() {
        let mut list = sample();
        list.number = 6;
        list.important_at = 5;
        list.urgent_at = 4;
        assert_eq!(list.weight(), Weight::Usual);
        assert_eq!(list.weight_since(3), Weight::Urgent);
        assert_eq!(list.weight_since(4), Weight::Important);
        assert_eq!(list.weight_since(5), Weight::Usual);
        list.important_at = 6;
        assert_eq!(list.weight(), Weight::Important);
        list.urgent_at = 6;
        assert_eq!(list.weight(), Weight::Urgent);

        // 300 Hindi characters (~900 UTF-8 bytes) fit; 301 do not.
        let hindi_300: String = "क".repeat(MAX_NOTE_CHARS);
        assert_eq!(hindi_300.len(), 900);
        list.notes.insert("hi".into(), hindi_300.clone());
        list.notes.insert("en".into(), "Fixes".into());
        let bytes = list.encode().unwrap();
        let read = List::decode(&bytes).unwrap();
        assert_eq!(read.note("hi", "en"), Some(hindi_300.as_str()));
        assert_eq!(read.note("hi-IN", "en"), Some(hindi_300.as_str()));
        assert_eq!(read.note("fr", "en"), Some("Fixes"));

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
}
