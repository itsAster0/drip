//! Looks and themes as tables. A look is told once, when its version is loaded, and what counts for a part is looked up here. So no
//! script runs for another theme. `docs/views.md` says what comes before what.

use super::told::Tale;
use crate::layout::{Align, Color, Justify, Size};
use drip_code::caps::{
    LOOK_DYNAMIC_FILL, LOOK_FIELD_COUNT, LOOK_MARK, LOOK_SHADER_FILL, LOOK_SHARED, WHENS_BITS,
    look_by_id, look_by_name,
};
use drip_code::views::{Told, named, number_of, unpack_named_color};
use std::rc::Rc;

const FIELDS: usize = LOOK_FIELD_COUNT;

/// The bits of `WHENS_BITS`.
pub const PRESSED: i64 = 1;
pub const FOCUSED: i64 = 1 << 1;
pub const SELECTED: i64 = 1 << 2;
pub const DISABLED: i64 = 1 << 3;
pub const DARK: i64 = 1 << 4;
pub const WIDE: i64 = 1 << 5;
pub const LESS_MOTION: i64 = 1 << 6;
const _: () = assert!(WHENS_BITS.len() == 7);

/// A colour of a script has no opacity, and the renderer wants one in front.
/// Decodes a Drip `Color` integer (inverted alpha in bits 24..31: `0` = opaque, `255` = clear)
/// into wire `0xAARRGGBB`.
pub(super) fn decode_argb(value: i64) -> u32 {
    let inv_a = ((value >> 24) & 0xff) as u32;
    let a = 255 - inv_a;
    (a << 24) | ((value as u32) & 0x00ff_ffff)
}

/// Alpha-composites `fg` over opaque `bg` (`0xAARRGGBB`).
fn blend_over(fg: u32, bg: u32) -> u32 {
    let a = fg >> 24;
    if a == 255 {
        return fg;
    }
    if a == 0 {
        return bg;
    }
    let inv = 255 - a;
    let r = (((fg >> 16) & 0xff) * a + ((bg >> 16) & 0xff) * inv + 127) / 255;
    let g = (((fg >> 8) & 0xff) * a + ((bg >> 8) & 0xff) * inv + 127) / 255;
    let b = ((fg & 0xff) * a + (bg & 0xff) * inv + 127) / 255;
    0xff00_0000 | (r << 16) | (g << 8) | b
}

/// A font as a look says it. All of it stands in the `Got`, so that a size which changes all the time leaves nothing behind.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct FontSpec {
    /// The place of the name in `Looks::families`.
    family: u32,
    size: f32,
    line_height: f32,
    letter_spacing: f32,
    weight: u16,
    slanted: bool,
}

// Every field of every look has one of these.
const _: () = assert!(size_of::<Got>() == 24);

/// The value of one field. A name of the theme is still a negative number in it.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Got {
    Int(i64),
    Num(f64),
    Bool(bool),
    /// Which case of an `enum`, and the number in it.
    Case(i64, f64),
    Font(FontSpec),
    /// A theme font name (`named(...)`), resolved against the active theme.
    NamedFont(i64),
    /// The place of a track in `Looks::tracks`.
    Track(u32),
    /// A spring transition: stiffness and damping ratio.
    Spring(f64, f64),
    /// The place of a shader spec in `Looks::specs`.
    Shader(u32),
}

/// One uniform value parsed from a lowered `Brush.Shader(spec)` string.
#[derive(Clone, PartialEq, Debug)]
pub enum SpecUniform {
    Float(f64),
    Int(i64),
    Color(i64),
    Track(Track),
}

/// A shader invocation parsed from `Brush.Shader(spec)`, before resolving theme colors and scroll/drag nodes.
#[derive(Clone, PartialEq, Debug)]
pub struct ShaderSpec {
    pub program: u32,
    pub fallback: i64,
    pub uniforms: Vec<SpecUniform>,
}

impl ShaderSpec {
    /// Parses `"{program}\n{fallback}\n{uniforms...}"`.
    pub fn read(text: &str) -> Option<ShaderSpec> {
        let mut lines = text.split('\n');
        let program = lines.next()?.parse::<u32>().ok()?;
        let fallback = lines.next()?.parse::<i64>().ok()?;
        let mut uniforms = Vec::new();
        for line in lines {
            if let Some(rest) = line.strip_prefix("f:") {
                let v = rest.parse::<f64>().unwrap_or(0.0);
                uniforms.push(SpecUniform::Float(v));
            } else if let Some(rest) = line.strip_prefix("i:") {
                let v = rest.parse::<i64>().ok()?;
                uniforms.push(SpecUniform::Int(v));
            } else if let Some(rest) = line.strip_prefix("c:") {
                let v = rest.parse::<i64>().ok()?;
                uniforms.push(SpecUniform::Color(v));
            } else if let Some(rest) = line.strip_prefix("t:") {
                let track = Track::read(rest)?;
                uniforms.push(SpecUniform::Track(track));
            } else if !line.is_empty() {
                return None;
            }
        }
        Some(ShaderSpec {
            program,
            fallback,
            uniforms,
        })
    }
}

/// What a track runs along, with the numbers that the compiler gave.
#[derive(Clone, PartialEq, Debug)]
pub enum Trail {
    Time,
    List(u32),
    /// A drag, and which way of it: 0 is its own, 1 across, 2 down.
    Finger(u32, u8),
    /// What goes along with the scrolls around it.
    Slip(u32),
    /// The number that a plugin sends with this event.
    Event(Rc<str>),
}

/// Points that a value goes along.
#[derive(Clone, PartialEq, Debug)]
pub struct Track {
    pub along: Trail,
    /// Another number begins it again.
    pub run: u32,
    pub again: bool,
    /// Milliseconds or units, and the value there.
    pub points: Vec<[f32; 2]>,
}

impl Track {
    /// Reads what `track` in the file of the language writes.
    fn read(words: &str) -> Option<Track> {
        let mut words = words.split(' ');
        let first = words.next()?;
        let mut int = || words.next()?.parse::<i64>().ok();
        let (run, again) = (int()?, int()?);
        let mut points = Vec::new();
        while let Some(at) = words.next() {
            points.push([at.parse().ok()?, words.next()?.parse().ok()?]);
        }
        Some(Track {
            along: match first.parse::<i64>() {
                // The name of an event has dots in it.
                Err(_) if first.contains('.') => Trail::Event(first.into()),
                Err(_) => return None,
                Ok(0) => Trail::Time,
                Ok(along @ 1..) => Trail::List(along as u32),
                Ok(along) => {
                    let along = along.unsigned_abs();
                    let number = (along / 4) as u32;
                    match along % 4 {
                        3 => Trail::Slip(number),
                        way => Trail::Finger(number, way as u8),
                    }
                }
            },
            run: run as u32,
            again: again != 0,
            points,
        })
    }
}

/// What is set, by the place in [`LOOK`].
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Set(pub [Option<Got>; FIELDS]);

impl Set {
    pub const NOTHING: Set = Set([None; FIELDS]);

    pub fn got(&self, name: &str) -> Option<Got> {
        let at = usize::from(
            look_by_name(name)
                .and_then(|it| it.slot)
                .expect("a field of `Look`"),
        );
        self.0[at]
    }

    /// Expands `pad`, `pad_x` and `pad_y` of this layer into the four sides, keeping more specific sides from the same layer.
    fn expand_pad(&mut self) {
        let at = |name| {
            usize::from(
                look_by_name(name)
                    .and_then(|it| it.slot)
                    .expect("a field of `Look`"),
            )
        };
        let all = self.0[at("pad")].take();
        let x = self.0[at("pad_x")].take().or(all);
        let y = self.0[at("pad_y")].take().or(all);
        for (name, fallback) in [
            ("pad_start", x),
            ("pad_end", x),
            ("pad_top", y),
            ("pad_bottom", y),
        ] {
            let slot = &mut self.0[at(name)];
            *slot = slot.or(fallback);
        }
    }

    /// Expands `corners` and its four side pairs of this layer into the four corners, keeping more specific ones from the same layer.
    fn expand_corners(&mut self) {
        let at = |name| {
            usize::from(
                look_by_name(name)
                    .and_then(|it| it.slot)
                    .expect("a field of `Look`"),
            )
        };
        let all = self.0[at("corners")].take();
        let top = self.0[at("corners_top")].take();
        let bottom = self.0[at("corners_bottom")].take();
        let start = self.0[at("corners_start")].take();
        let end = self.0[at("corners_end")].take();
        for (name, first, second) in [
            ("corners_top_start", top, start),
            ("corners_top_end", top, end),
            ("corners_bottom_start", bottom, start),
            ("corners_bottom_end", bottom, end),
        ] {
            let slot = &mut self.0[at(name)];
            *slot = slot.or(first).or(second).or(all);
        }
    }

    /// Adds what these say about anything that is still open. The last one comes first, and one that only counts sometimes before the others.
    pub fn fill(&mut self, sets: &[(i64, Set)], when: i64) {
        for only_sometimes in [true, false] {
            for &(needs, set) in sets.iter().rev() {
                if (needs != 0) != only_sometimes || needs & when != needs {
                    continue;
                }
                for (field, got) in set.0.into_iter().enumerate() {
                    self.0[field] = self.0[field].or(got);
                }
            }
        }
    }

    fn num(&self, name: &str) -> Option<f64> {
        match self.got(name)? {
            Got::Num(value) => Some(value),
            // Also a `Moving` that stands still.
            Got::Case(0, value) => Some(value),
            _ => None,
        }
    }

    pub fn int(&self, name: &str) -> Option<i64> {
        match self.got(name)? {
            Got::Int(value) | Got::Case(value, _) => Some(value),
            _ => None,
        }
    }

    pub fn bool(&self, name: &str) -> Option<bool> {
        match self.got(name)? {
            Got::Bool(value) => Some(value),
            _ => None,
        }
    }

    pub fn plain(&self, name: &str) -> Option<f32> {
        self.num(name).map(|it| it as f32)
    }

    pub fn size(&self, name: &str) -> Option<Size> {
        match self.got(name)? {
            Got::Case(0, points) => Some(Size::Fixed(points as f32)),
            Got::Case(1, _) => Some(Size::Fill(1.0)),
            Got::Case(3, part) => Some(Size::Part(part as f32)),
            _ => Some(Size::Fit),
        }
    }

    pub fn align(&self, name: &str) -> Option<Align> {
        match self.int(name)? {
            0 => Some(Align::Start),
            1 => Some(Align::Centre),
            2 => Some(Align::End),
            4 => Some(Align::Baseline),
            _ => None,
        }
    }

    pub fn justify(&self) -> Justify {
        match self.int("justify") {
            Some(1) => Justify::Centre,
            Some(2) => Justify::End,
            Some(3 | 4) => Justify::Between,
            _ => Justify::Start,
        }
    }
}

struct Look {
    /// 0 for one outside of a theme.
    theme: i64,
    /// The number of its part, or of its part and name.
    number: i64,
    sets: Vec<(i64, usize, Got)>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Group {
    Color,
    Dark,
    Space,
    Corner,
}

#[derive(Default)]
struct Theme {
    number: i64,
    from: i64,
    values: Vec<(Group, i64, f64)>,
    fonts: Vec<(i64, Got)>,
    /// How much larger the spaces, the corners and the letters are than in the one that it comes from. Only a [`Made`] one has these
    scales: Option<[f64; 3]>,
}

/// A theme that the app put together with `Base.with(..)`. It comes to the engine as words, because its tables belong to one version.
struct Made {
    number: i64,
    words: String,
}

/// From how many of those the ones that nobody has any more are thrown away
const MANY: usize = 16;

/// The theme of a place whose theme is gone
const GONE: i64 = i64::MIN;

/// A colour of a theme, by its place in the table of the renderer.
#[derive(Clone, Copy, PartialEq)]
struct Place {
    /// 0 is the one that the app has now.
    theme: i64,
    name: i64,
    /// Opacity multiplier in `0..=255` (`255` leaves the theme's own opacity as is).
    alpha: u8,
}

/// Resolved font values in units (before `unit * font_scale`).
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct FontOut<'a> {
    pub family: &'a str,
    pub size: f32,
    pub weight: u16,
    pub slanted: bool,
    pub line_height: f32,
    pub letter_spacing: f32,
}

#[derive(Default)]
pub struct Looks {
    looks: Vec<Look>,
    themes: Vec<Theme>,
    families: Vec<String>,
    tracks: Vec<Track>,
    /// How many of those belong to looks, and so stay.
    learnt: usize,
    /// AGSL source for each shader program in the current version.
    pub shaders: Vec<String>,
    /// Shader specs referenced by `Got::Shader`.
    specs: Vec<ShaderSpec>,
    /// How many specs belong to looks, and so stay.
    learnt_specs: usize,
    places: Vec<Place>,
    /// Views that a theme builds in another way: the theme, the path of the view and that of its own
    pub told: Vec<(i64, String, String)>,
    /// The same by their starts, one for each set of types
    pub built: Vec<(i64, u32, u32)>,
    made: Vec<Made>,
    /// How many there may be before the next look at which are still used
    room: usize,
    /// What the app asked for with `Theme.use`, or nothing
    asked: String,
    /// The theme of the app.
    theme: i64,
    /// Which of `WHENS` hold for the whole window.
    pub now: i64,
}

/// What a line tells.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Theme,
    Color,
    Space,
    Corner,
    Font,
    View,
    Look,
    Set,
    ShaderDef,
}

impl Looks {
    /// Before those of another version.
    pub fn clear(&mut self) {
        self.looks.clear();
        self.themes.clear();
        self.places.clear();
        self.tracks.clear();
        self.shaders.clear();
        self.specs.clear();
        self.built.clear();
        self.made.clear();
        self.learnt = 0;
        self.learnt_specs = 0;
    }

    /// Reads all that one start told, which `kind` knows the lines of.
    pub fn learn(&mut self, tale: &Tale, mut kind: impl FnMut(u32) -> Option<Kind>) {
        for line in 0..tale.len() {
            let Some(kind) = kind(tale.effect(line)) else {
                continue;
            };
            if kind == Kind::View {
                let theme = self.themes.last().map_or(0, |it| it.number);
                let [view, own] = [0, 1].map(|at| tale.text(line, at).to_owned());
                self.told.push((theme, view, own));
                continue;
            }
            if kind == Kind::ShaderDef {
                if let Ok(idx) = usize::try_from(tale.int(line, 0)) {
                    let src = tale.text(line, 1).to_owned();
                    if self.shaders.len() <= idx {
                        self.shaders.resize(idx + 1, String::new());
                    }
                    self.shaders[idx] = src;
                }
                continue;
            }
            let number = tale.int(line, 0);
            if kind == Kind::Look {
                self.looks.push(Look {
                    theme: number,
                    number: tale.int(line, 1),
                    sets: Vec::new(),
                });
            } else if kind == Kind::Theme {
                self.themes.push(Theme {
                    number,
                    from: tale.int(line, 1),
                    ..Theme::default()
                });
            } else if kind == Kind::Set {
                let mut set = Set::NOTHING;
                self.read(&mut tale.inputs(line).skip(1), &mut set);
                if let Some(look) = self.looks.last_mut() {
                    let all = set.0.iter().enumerate();
                    look.sets
                        .extend(all.filter_map(|(at, got)| Some((number, at, (*got)?))));
                }
            } else if kind == Kind::Font {
                let font = self.font(&mut tale.inputs(line).skip(1));
                if let (Some(theme), Some(font)) = (self.themes.last_mut(), font) {
                    theme.fonts.push((number, font));
                }
            } else if let Some(theme) = self.themes.last_mut() {
                let value = match tale.input(line, 1) {
                    Told::Int(value) => value as f64,
                    Told::Num(value) => value,
                    _ => continue,
                };
                let dark = tale.input(line, 2) == Told::Bool(true);
                let group = match kind {
                    Kind::Color if dark => Group::Dark,
                    Kind::Color => Group::Color,
                    Kind::Corner => Group::Corner,
                    _ => Group::Space,
                };
                theme.values.push((group, number, value));
            }
        }
        self.learnt = self.tracks.len();
        self.learnt_specs = self.specs.len();
    }

    pub fn track(&self, place: u32) -> &Track {
        &self.tracks[place as usize]
    }

    pub fn spec(&self, place: u32) -> &ShaderSpec {
        &self.specs[place as usize]
    }

    /// Forgets the tracks and shader specs that views had in this frame. The tree has them now.
    pub fn forget_tracks(&mut self) {
        self.tracks.truncate(self.learnt);
        self.specs.truncate(self.learnt_specs);
    }

    /// What `Theme.use` told. Before the first screen, no theme is known yet.
    pub fn ask(&mut self, words: &str) {
        words.clone_into(&mut self.asked);
        self.choose();
    }

    /// What the app asked for last.
    pub fn asked(&self) -> &str {
        &self.asked
    }

    /// The theme of the app, after those of a version were learnt or it asked for one.
    pub fn choose(&mut self) {
        let asked = std::mem::take(&mut self.asked);
        self.theme = match self.number(&asked) {
            0 => self.first(),
            number => number,
        };
        self.asked = asked;
    }

    /// Without a word from the app, the last theme counts that doesn't come from another one. The app's own are the last.
    fn first(&self) -> i64 {
        let first = self.themes.iter().rev().find(|it| it.from == 0);
        first.map_or(0, |it| it.number)
    }

    /// The number of a theme that was told: only its path, or with what the app changed in it. 0 for one that isn't there, so that the
    /// theme of the app counts.
    pub fn number(&mut self, words: &str) -> i64 {
        if self.themes.is_empty() {
            return 0;
        }
        let Some((path, changes)) = words.split_once('\n') else {
            let number = number_of(words);
            let is = self.themes.iter().any(|it| it.number == number);
            return if is { number } else { 0 };
        };
        if let Some(made) = self.made.iter().find(|it| it.words == words) {
            return made.number;
        }
        let number = number_of(words);
        let from = match self.number(path) {
            0 => self.first(),
            from => from,
        };
        let mut theme = Theme {
            number,
            from,
            ..Theme::default()
        };
        let mut scales = [1.0; 3];
        // It can come from anywhere, and whatever is in it, the app has to stay usable.
        for (name, value) in changes.lines().filter_map(|it| it.split_once('=')) {
            let Some(value) = value.parse::<f64>().ok().filter(|it| it.is_finite()) else {
                continue;
            };
            let color = (name.split_once(' ')).filter(|_| (0.0..=4_294_967_295.0).contains(&value));
            match (name, color) {
                (_, Some(("light", name))) => theme.values.push((Group::Color, named(name), value)),
                (_, Some(("dark", name))) => theme.values.push((Group::Dark, named(name), value)),
                ("space", _) => scales[0] = value.clamp(0.0, 10.0),
                ("corners", _) => scales[1] = value.clamp(0.0, 10.0),
                ("fonts", _) => scales[2] = value.clamp(0.1, 10.0),
                _ => {}
            }
        }
        theme.scales = Some(scales);
        self.themes.push(theme);
        let words = words.to_owned();
        self.made.push(Made { number, words });
        number
    }

    /// Whether it's worth to look which of the themes that the app put together are still used.
    pub fn are_many(&self) -> bool {
        self.made.len() > self.room.max(MANY)
    }

    /// Keeps only these, and the one of the app.
    pub fn keep(&mut self, used: &[i64]) {
        let own = self.theme;
        let stays = |number: i64| number == own || used.contains(&number);
        for made in self.made.iter().filter(|it| !stays(it.number)) {
            self.themes.retain(|it| it.number != made.number);
            for place in self.places.iter_mut().filter(|it| it.theme == made.number) {
                place.theme = GONE;
            }
        }
        self.made.retain(|it| stays(it.number));
        self.room = self.made.len() * 2;
    }

    fn font<'t>(&mut self, inputs: &mut impl Iterator<Item = Told<'t>>) -> Option<Got> {
        let (family, size, bold, weight, line_height, letter_spacing, slanted) = (
            inputs.next()?,
            inputs.next()?,
            inputs.next()?,
            inputs.next()?,
            inputs.next()?,
            inputs.next()?,
            inputs.next()?,
        );
        let (
            Told::Text(family),
            Told::Num(size),
            Told::Bool(bold),
            Told::Int(weight),
            Told::Num(line_height),
            Told::Num(letter_spacing),
            Told::Bool(slanted),
        ) = (
            family,
            size,
            bold,
            weight,
            line_height,
            letter_spacing,
            slanted,
        )
        else {
            return None;
        };
        if size < 0.0 && family.is_empty() {
            return Some(Got::NamedFont(size as i64));
        }
        let place = self.families.iter().position(|it| it == family);
        let place = place.unwrap_or_else(|| {
            self.families.push(family.to_owned());
            self.families.len() - 1
        });
        let clean = |v: f64| if v.is_finite() { v as f32 } else { 0.0 };
        let weight = if weight > 0 {
            weight.clamp(1, 1000) as u16
        } else if bold {
            700
        } else {
            400
        };
        Some(Got::Font(FontSpec {
            family: place as u32,
            size: clean(size),
            line_height: clean(line_height).max(0.0),
            letter_spacing: clean(letter_spacing),
            weight,
            slanted,
        }))
    }

    /// Reads fields with their values, until something doesn't fit. Gives `(shared, mark)` keys when present.
    pub fn read<'t>(
        &mut self,
        inputs: &mut impl Iterator<Item = Told<'t>>,
        set: &mut Set,
    ) -> (Option<String>, Option<String>) {
        let (mut shared, mut mark) = (None, None);
        while let Some(Told::Int(field)) = inputs.next() {
            let Ok(id) = u16::try_from(field) else {
                set.expand_pad();
                set.expand_corners();
                return (shared, mark);
            };
            if id == LOOK_SHARED || id == LOOK_MARK {
                let target = if id == LOOK_SHARED {
                    &mut shared
                } else {
                    &mut mark
                };
                match inputs.next() {
                    Some(Told::Text(text)) if !text.is_empty() => {
                        *target = Some(format!("t:{text}"));
                    }
                    Some(Told::Text(_)) => {}
                    Some(Told::Int(number)) => {
                        *target = Some(format!("i:{number}"));
                    }
                    _ => return (shared, mark),
                }
                continue;
            }
            if id == LOOK_SHADER_FILL || id == LOOK_DYNAMIC_FILL {
                let fill_at = usize::from(
                    look_by_name("fill")
                        .and_then(|it| it.slot)
                        .expect("a field of `Look`"),
                );
                let got = if id == LOOK_SHADER_FILL {
                    match inputs.next() {
                        Some(Told::Text(spec)) => ShaderSpec::read(spec).map(|spec| {
                            self.specs.push(spec);
                            Got::Shader(self.specs.len() as u32 - 1)
                        }),
                        _ => None,
                    }
                } else {
                    match (inputs.next(), inputs.next(), inputs.next()) {
                        (Some(Told::Int(0)), Some(Told::Int(color)), Some(Told::Text(_))) => {
                            Some(Got::Int(color))
                        }
                        (Some(Told::Int(4)), Some(Told::Int(_)), Some(Told::Text(spec))) => {
                            ShaderSpec::read(spec).map(|spec| {
                                self.specs.push(spec);
                                Got::Shader(self.specs.len() as u32 - 1)
                            })
                        }
                        (Some(Told::Int(1..=3)), Some(Told::Int(_)), Some(Told::Text(_))) => {
                            continue;
                        }
                        _ => None,
                    }
                };
                if got.is_none() {
                    set.expand_pad();
                    set.expand_corners();
                    return (shared, mark);
                }
                set.0[fill_at] = got;
                continue;
            }
            let Some(def) = look_by_id(id) else {
                set.expand_pad();
                set.expand_corners();
                return (shared, mark);
            };
            let Some(at) = def.slot.map(usize::from) else {
                set.expand_pad();
                set.expand_corners();
                return (shared, mark);
            };
            let name = def.name;
            let got = match name {
                "font" => self.font(inputs),
                "width" | "height" | "shadow" => case(inputs),
                "transition" => transition(inputs),
                "opacity" | "scale" | "move" | "move_down" | "rotate" => {
                    let is = case(inputs);
                    match (is, inputs.next()) {
                        (Some(Got::Case(1, _)), Some(Told::Text(words))) => {
                            Track::read(words).map(|track| {
                                self.tracks.push(track);
                                Got::Track(self.tracks.len() as u32 - 1)
                            })
                        }
                        (is, _) => is,
                    }
                }
                _ => match inputs.next() {
                    Some(Told::Int(value)) => Some(Got::Int(value)),
                    Some(Told::Num(value)) => Some(Got::Num(value)),
                    Some(Told::Bool(value)) => Some(Got::Bool(value)),
                    _ => None,
                },
            };
            if got.is_none() {
                set.expand_pad();
                set.expand_corners();
                return (shared, mark);
            }
            set.0[at] = got;
        }
        set.expand_pad();
        set.expand_corners();
        (shared, mark)
    }

    /// The themes that count for this one: itself, and those that it comes from. The first one of all is that of the language, for names that
    /// no other has.
    fn chain(&self, theme: i64) -> impl Iterator<Item = &Theme> {
        let find = |number: i64| self.themes.iter().find(move |it| it.number == number);
        let first = find(if theme == 0 { self.theme } else { theme });
        // One that comes from itself doesn't build, but a module can say so.
        let own = std::iter::successors(first, move |it| find(it.from)).take(self.themes.len());
        own.chain(self.themes.first())
    }

    /// The start of a view as this theme builds it, when it does that in its own way.
    pub fn builds(&self, theme: i64, start: u32) -> Option<u32> {
        let mut themes = self.chain(theme);
        themes.find_map(|theme| {
            let mut built = self.built.iter();
            let found = built.find(|it| (it.0, it.1) == (theme.number, start));
            found.map(|it| it.2)
        })
    }

    /// Adds what the looks of this part say about anything that is still open.
    pub fn fill(&self, set: &mut Set, theme: i64, part: i64, name: i64, when: i64) {
        for number in [name, part] {
            if number < 0 {
                continue;
            }
            for theme in self.chain(theme).map(|it| it.number) {
                self.fill_from(set, theme, number, when);
            }
            self.fill_from(set, 0, number, when);
        }
    }

    fn fill_from(&self, set: &mut Set, theme: i64, number: i64, when: i64) {
        for only_sometimes in [true, false] {
            let looks = self.looks.iter().rev();
            for look in looks.filter(|it| it.theme == theme && it.number == number) {
                for &(needs, field, got) in look.sets.iter().rev() {
                    if (needs != 0) == only_sometimes && needs & when == needs {
                        set.0[field].get_or_insert(got);
                    }
                }
            }
        }
    }

    /// The others that come from nothing. A plugin's theme has names that the app's own doesn't have to know.
    fn others(&self) -> impl Iterator<Item = &Theme> {
        self.themes.iter().rev().filter(|it| it.from == 0)
    }

    fn value(&self, theme: i64, name: i64, group: Group) -> Option<f64> {
        let of = |theme: &Theme, group| {
            let mut values = theme.values.iter();
            let found = values.find(|it| it.0 == group && it.1 == name);
            found.map(|it| it.2)
        };
        let found = self.chain(theme).find_map(|it| of(it, group));
        // By day and by night from the same one.
        let own = |it: &Theme| of(it, Group::Color).is_some();
        let found = found.or_else(|| match group {
            Group::Dark if self.chain(theme).any(own) => None,
            _ => self.others().find_map(|it| of(it, group)),
        });
        let scales = self.chain(theme).next().and_then(|it| it.scales);
        found.map(|value| match (group, scales) {
            (Group::Space, Some([scale, ..])) | (Group::Corner, Some([_, scale, _])) => {
                value * scale
            }
            _ => value,
        })
    }

    pub fn space(&self, theme: i64, set: &Set, field: &str) -> f32 {
        self.length(theme, set, field, Group::Space)
    }

    pub fn corner(&self, theme: i64, set: &Set, field: &str) -> f32 {
        self.length(theme, set, field, Group::Corner)
    }

    fn length(&self, theme: i64, set: &Set, field: &str, group: Group) -> f32 {
        let value = set.num(field).unwrap_or(0.0);
        let value = if value < 0.0 {
            self.value(theme, value as i64, group).unwrap_or(0.0)
        } else {
            value
        };
        value as f32
    }

    /// The colour that was set, as itself or as its place in the table.
    /// For a shader fill on a part that only takes a plain colour, returns the shader's fallback colour.
    pub fn color(&mut self, theme: i64, set: &Set, field: &str) -> Color {
        match set.got(field) {
            Some(Got::Int(value) | Got::Case(value, _)) => self.color_of(theme, value),
            Some(Got::Shader(at)) => {
                let fallback = self.specs[at as usize].fallback;
                self.color_of(theme, fallback)
            }
            _ => Color::None,
        }
    }

    pub fn color_of(&mut self, theme: i64, value: i64) -> Color {
        if value >= 0 {
            return Color::Is(decode_argb(value));
        }
        let (name, alpha) = unpack_named_color(value);
        // The app's own theme can change, and then only the table does.
        let theme = if theme == self.theme { 0 } else { theme };
        let place = Place { theme, name, alpha };
        let at = self.places.iter().position(|it| *it == place);
        let gone = || self.places.iter().position(|it| it.theme == GONE);
        let at = at.or_else(gone).unwrap_or(self.places.len());
        match self.places.get_mut(at) {
            Some(free) => *free = place,
            None => self.places.push(place),
        }
        Color::Named(at as u32)
    }

    /// Resolves one theme colour place against the active light/dark mode, multiplying any `with_alpha` opacity.
    fn resolve(&self, place: Place) -> u32 {
        let dark = self.now & DARK != 0;
        let of = |group| self.value(place.theme, place.name, group);
        // A dark one is only there when it's another one.
        let value = dark.then(|| of(Group::Dark)).flatten();
        let argb = decode_argb(value.or_else(|| of(Group::Color)).unwrap_or(0.0) as i64);
        if place.alpha == 255 {
            argb
        } else {
            let a = ((argb >> 24) * u32::from(place.alpha) + 127) / 255;
            (a << 24) | (argb & 0x00ff_ffff)
        }
    }

    /// The table for the renderer.
    pub fn colors(&self) -> impl Iterator<Item = u32> + Clone {
        self.places.iter().map(|place| self.resolve(*place))
    }

    /// Whether the page of the app is light, as an eye sees it.
    /// What is behind the bars is in `color`, or else it's the page of the theme.
    pub fn is_light(&self, color: Option<Color>) -> bool {
        let dark = self.now & DARK != 0;
        let page = || {
            let argb = self.resolve(Place {
                theme: 0,
                name: named("page"),
                alpha: 255,
            });
            let backdrop = if dark { 0xff00_0000 } else { 0xffff_ffff };
            blend_over(argb, backdrop)
        };
        let color = match color {
            Some(Color::Is(argb)) => blend_over(argb, page()),
            Some(Color::Named(place)) => {
                let argb = self.colors().nth(place as usize).unwrap_or_else(page);
                blend_over(argb, page())
            }
            _ => page(),
        };
        let [_, red, green, blue] = color.to_be_bytes().map(u32::from);
        red * 299 + green * 587 + blue * 114 > 128_000
    }

    /// The resolved font fields in units.
    pub fn font_of(&self, theme: i64, font: Option<Got>) -> FontOut<'_> {
        let fallback = FontOut {
            family: "",
            size: 16.0,
            weight: 400,
            slanted: false,
            line_height: 0.0,
            letter_spacing: 0.0,
        };
        let mut got = font.unwrap_or(Got::NamedFont(named("body")));
        let mut scale = 1.0;
        if let Got::NamedFont(name) = got {
            let mut themes = self.chain(theme).chain(self.others());
            let found = themes.find_map(|theme| {
                let found = theme.fonts.iter().find(|it| it.0 == name);
                found.map(|it| it.1)
            });
            let Some(found) = found else {
                return fallback;
            };
            got = found;
            if let Some([_, _, font_scale]) = self.chain(theme).next().and_then(|it| it.scales) {
                scale = font_scale;
            }
        }
        let Got::Font(spec) = got else {
            return fallback;
        };
        let family = self.families.get(spec.family as usize);
        FontOut {
            family: family.map_or("", String::as_str),
            size: (f64::from(spec.size) * scale) as f32,
            weight: spec.weight,
            slanted: spec.slanted,
            line_height: (f64::from(spec.line_height) * scale) as f32,
            letter_spacing: (f64::from(spec.letter_spacing) * scale) as f32,
        }
    }
}

fn case<'t>(inputs: &mut impl Iterator<Item = Told<'t>>) -> Option<Got> {
    match (inputs.next()?, inputs.next()?) {
        (Told::Int(case), Told::Num(value)) => Some(Got::Case(case, value)),
        _ => None,
    }
}

pub(super) fn transition<'t>(inputs: &mut impl Iterator<Item = Told<'t>>) -> Option<Got> {
    match (
        inputs.next()?,
        inputs.next()?,
        inputs.next()?,
        inputs.next()?,
    ) {
        (Told::Int(0), Told::Int(ms), Told::Num(_), Told::Num(_)) => Some(Got::Int(ms)),
        (Told::Int(1), Told::Int(_), Told::Num(stiffness), Told::Num(damping)) => {
            Some(Got::Spring(stiffness, damping))
        }
        _ => None,
    }
}

// At the end, so that the lines before it keep their numbers, which are in the library of a phone.
#[cfg(feature = "look")]
mod look;
#[cfg(feature = "look")]
pub use look::{Found, Placed};

#[cfg(test)]
mod mini_protocol_tests {
    use super::*;
    use drip_code::caps::mini_protocol_version;

    /// Fixed-example grammar checks for string/list mini-protocols.
    /// Raise the matching tag in `drip_code::caps::MINI_PROTOCOLS` whenever any grammar changes.
    #[test]
    fn mini_protocol_grammars_match_their_version_tags() {
        assert_eq!(mini_protocol_version("shader_spec"), Some(1));
        let spec = ShaderSpec::read("2\n-99\nf:1.5\ni:7\nc:255\nt:0 3 1 0 0 100 1").unwrap();
        assert_eq!(spec.program, 2);
        assert_eq!(spec.fallback, -99);
        assert_eq!(spec.uniforms.len(), 4);
        assert!(matches!(spec.uniforms[0], SpecUniform::Float(v) if (v - 1.5).abs() < 1e-9));
        assert_eq!(spec.uniforms[1], SpecUniform::Int(7));
        assert_eq!(spec.uniforms[2], SpecUniform::Color(255));
        assert!(matches!(
            &spec.uniforms[3],
            SpecUniform::Track(t) if t.along == Trail::Time && t.run == 3 && t.again && t.points == [[0.0, 0.0], [100.0, 1.0]]
        ));
        assert!(ShaderSpec::read("2\n0\nx:1").is_none());

        assert_eq!(mini_protocol_version("track"), Some(1));
        let scroll_track = Track::read("5 0 0 0 0 200 1").unwrap();
        assert_eq!(scroll_track.along, Trail::List(5));
        assert_eq!(scroll_track.points, [[0.0, 0.0], [200.0, 1.0]]);
        let event_track = Track::read("sensors.Sensors.roll 0 0 -20 -12 20 12").unwrap();
        assert_eq!(
            event_track.along,
            Trail::Event("sensors.Sensors.roll".into())
        );
        assert_eq!(event_track.points, [[-20.0, -12.0], [20.0, 12.0]]);
        assert!(Track::read("nothing 0 0").is_none());

        let finger_track = Track::read("-9 2 1 -10 0.5 10 1").unwrap();
        assert_eq!(finger_track.along, Trail::Finger(2, 1));
        assert!(finger_track.again);

        assert_eq!(mini_protocol_version("theme_words"), Some(1));
        let mut looks = Looks::default();
        looks.themes.push(Theme {
            number: number_of("main.Plain"),
            ..Theme::default()
        });
        let made = looks.number("main.Plain\nlight accent=255\ndark accent=16711680\nspace=1.25\ncorners=0.5\nfonts=1.1");
        assert_ne!(made, 0);
        assert_eq!(
            looks.value(made, named("accent"), Group::Color),
            Some(255.0)
        );
        assert_eq!(
            looks.value(made, named("accent"), Group::Dark),
            Some(16_711_680.0)
        );

        assert_eq!(mini_protocol_version("stays_words"), Some(1));
        let stays: Vec<usize> = " 0 3 9"
            .split_whitespace()
            .filter_map(|it| it.parse().ok())
            .collect();
        assert_eq!(stays, [0, 3, 9]);

        assert_eq!(mini_protocol_version("rests_words"), Some(1));
        let rests: Vec<f64> = "0 120.5 300"
            .split(' ')
            .filter_map(|it| it.parse().ok())
            .collect();
        assert_eq!(rests, [0.0, 120.5, 300.0]);
    }

    #[test]
    fn named_color_with_alpha_multiplies_theme_alpha_in_light_dark_and_nested() {
        const SPAN: i64 = 1 << 52;
        let encode = |name: &str, alpha: u8| named(name) - i64::from(255 - alpha) * SPAN;
        let mut looks = Looks::default();
        let base_id = number_of("main.Base");
        let nested_id = number_of("main.Nested");
        looks.themes.push(Theme {
            number: base_id,
            from: 0,
            values: vec![
                // Opaque blue in light, opaque orange in dark.
                (Group::Color, named("accent"), f64::from(0x0010_2030u32)),
                (Group::Dark, named("accent"), f64::from(0x00F0_8040u32)),
                // 50% translucent red in light (inv_a = 127 => alpha = 128).
                (
                    Group::Color,
                    named("tint"),
                    f64::from((127u32 << 24) | 0x00FF_0000),
                ),
            ],
            ..Theme::default()
        });
        looks.themes.push(Theme {
            number: nested_id,
            from: base_id,
            values: vec![
                (Group::Color, named("accent"), f64::from(0x0022_8844u32)),
                (Group::Dark, named("accent"), f64::from(0x0044_CC88u32)),
            ],
            ..Theme::default()
        });
        looks.choose();

        let Color::Named(base_half) = looks.color_of(0, encode("accent", 128)) else {
            panic!("expected Color::Named");
        };
        let Color::Named(tint_half) = looks.color_of(0, encode("tint", 128)) else {
            panic!("expected Color::Named");
        };
        let Color::Named(nested_quarter) = looks.color_of(nested_id, encode("accent", 64)) else {
            panic!("expected Color::Named");
        };

        // Light mode.
        let light: Vec<u32> = looks.colors().collect();
        assert_eq!(light[base_half as usize], 0x8010_2030);
        // 128 * 128 / 255 = 64 (0x40).
        assert_eq!(light[tint_half as usize], 0x40FF_0000);
        assert_eq!(light[nested_quarter as usize], 0x4022_8844);

        // Dark mode switches without changing indices.
        looks.now |= DARK;
        let dark: Vec<u32> = looks.colors().collect();
        assert_eq!(dark[base_half as usize], 0x80F0_8040);
        assert_eq!(dark[tint_half as usize], 0x40FF_0000);
        assert_eq!(dark[nested_quarter as usize], 0x4044_CC88);
    }
}
