//! Looks and themes as tables. A look is told once, when its version is loaded, and what counts for a part is looked up here. So no
//! script runs for another theme. `docs/views.md` says what comes before what.

use super::told::Tale;
use crate::layout::{Align, Color, Justify, Size};
use drip_code::told::{
    self, FILL_CASE, FILL_COLOR, FILL_SHADER, LOOKS, SLOTS, WHENS, effect, field, look_of, track,
    uniform,
};
use drip_code::views::{Told, named, number_of, unpack_named_color};
use std::rc::Rc;

/// The fields of a look. The two after them are no part of it.
const FIELDS: usize = told::FIELDS.len();

/// What was told for one field, with `Nil` where nothing was.
type Slots<'t> = [Told<'t>; SLOTS as usize];

/// The bits of `WHENS`.
pub const PRESSED: i64 = 1;
pub const FOCUSED: i64 = 1 << 1;
pub const SELECTED: i64 = 1 << 2;
pub const DISABLED: i64 = 1 << 3;
pub const DARK: i64 = 1 << 4;
pub const WIDE: i64 = 1 << 5;
pub const LESS_MOTION: i64 = 1 << 6;
const _: () = assert!(WHENS.len() == 7);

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
    /// The place of an effect list in `Looks::effects`.
    Effects(u32),
}

/// One effect from `effects: [...]`, before unit scaling and paint allocation.
#[derive(Clone, PartialEq, Debug)]
pub enum EffectItem {
    BlurStatic(f64),
    BlurTrack(Track),
    Colors([f32; 20]),
    Shader(ShaderSpec),
}

/// A list of effects on a look, at most [`effect::MOST`].
#[derive(Clone, PartialEq, Debug)]
pub struct EffectList(pub Vec<EffectItem>);

impl EffectList {
    /// Reads [what `effect_numbers` wrote](drip_code::told::effect).
    pub fn read(nums: &mut dyn Iterator<Item = f64>) -> Option<EffectList> {
        let mut items = Vec::new();
        while let Some(kind) = nums.next() {
            if items.len() >= effect::MOST {
                return None;
            }
            match whole(kind)? {
                effect::BLUR => match whole(nums.next()?)? {
                    effect::STATIC => items.push(EffectItem::BlurStatic(nums.next()?)),
                    effect::TRACK => {
                        let count = usize::try_from(whole(nums.next()?)?).ok()?;
                        items.push(EffectItem::BlurTrack(Track::read(&mut nums.take(count))?));
                    }
                    _ => return None,
                },
                effect::COLORS => {
                    let mut table = [0.0f32; 20];
                    for slot in &mut table {
                        *slot = nums.next()? as f32;
                    }
                    items.push(EffectItem::Colors(table));
                }
                effect::SHADER => {
                    let count = usize::try_from(whole(nums.next()?)?).ok()?;
                    items.push(EffectItem::Shader(ShaderSpec::read(&mut nums.take(count))?));
                }
                _ => return None,
            }
        }
        Some(EffectList(items))
    }
}

/// One input of a shader.
#[derive(Clone, PartialEq, Debug)]
pub enum SpecUniform {
    Float(f64),
    Int(i64),
    Color(i64),
    Track(Track),
}

/// A `Brush.Shader(spec)`, before anybody knows which colours and nodes it means.
#[derive(Clone, PartialEq, Debug)]
pub struct ShaderSpec {
    pub program: u32,
    pub fallback: i64,
    pub uniforms: Vec<SpecUniform>,
}

impl ShaderSpec {
    /// Reads [what the compiler wrote](drip_code::told::uniform).
    pub fn read(nums: &mut dyn Iterator<Item = f64>) -> Option<ShaderSpec> {
        let program = whole(nums.next()?)? as u32;
        let color = |nums: &mut dyn Iterator<Item = f64>, more: f64| {
            let rest = whole(nums.next()?)?;
            whole(more)?.checked_mul(uniform::PART)?.checked_add(rest)
        };
        let more = nums.next()?;
        let fallback = color(nums, more)?;
        let mut uniforms = Vec::new();
        while let Some(kind) = nums.next() {
            let value = nums.next()?;
            uniforms.push(match whole(kind)? {
                uniform::FLOAT => SpecUniform::Float(value),
                uniform::INT => SpecUniform::Int(whole(value)?),
                uniform::COLOR => SpecUniform::Color(color(nums, value)?),
                uniform::TRACK => {
                    let count = usize::try_from(whole(value)?).ok()?;
                    SpecUniform::Track(Track::read(&mut nums.take(count))?)
                }
                _ => return None,
            });
        }
        Some(ShaderSpec {
            program,
            fallback,
            uniforms,
        })
    }
}

/// A number that has no fraction.
fn whole(num: f64) -> Option<i64> {
    let int = num as i64;
    (int as f64 == num).then_some(int)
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
    /// The number that a plugin sends with this event, by its place in `Looks::events`.
    Event(u32),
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
    /// Reads [what the script wrote](drip_code::told::track).
    pub(super) fn read(nums: &mut dyn Iterator<Item = f64>) -> Option<Track> {
        let mut int = || whole(nums.next()?);
        let (along, number, run, again) = (int()?, int()?, int()?, int()?);
        let mut points = Vec::new();
        while let Some(at) = nums.next() {
            points.push([at as f32, nums.next()? as f32]);
        }
        let own = number as u32;
        Some(Track {
            along: match along {
                track::TIME => Trail::Time,
                track::LIST => Trail::List(own),
                track::FINGER => Trail::Finger(own, 0),
                track::FINGER_ACROSS => Trail::Finger(own, 1),
                track::FINGER_DOWN => Trail::Finger(own, 2),
                track::SLIP => Trail::Slip(own),
                track::EVENT => Trail::Event(own),
                _ => return None,
            },
            run: run as u32,
            again: again != 0,
            points,
        })
    }
}

/// What is set, by the numbers in [`field`].
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Set(pub [Option<Got>; FIELDS]);

impl Set {
    pub const NOTHING: Set = Set([None; FIELDS]);

    pub fn got(&self, field: u16) -> Option<Got> {
        self.0[usize::from(field)]
    }

    /// Expands `pad`, `pad_x` and `pad_y` of this layer into the four sides, keeping more specific sides from the same layer.
    fn expand_pad(&mut self) {
        let [all, x, y] =
            [field::PAD, field::PAD_X, field::PAD_Y].map(|at| self.0[usize::from(at)].take());
        let (x, y) = (x.or(all), y.or(all));
        for (field, fallback) in [
            (field::PAD_START, x),
            (field::PAD_END, x),
            (field::PAD_TOP, y),
            (field::PAD_BOTTOM, y),
        ] {
            let side = &mut self.0[usize::from(field)];
            *side = side.or(fallback);
        }
    }

    /// Expands `corners` and its four side pairs of this layer into the four corners, keeping more specific ones from the same layer.
    fn expand_corners(&mut self) {
        let [all, top, bottom, start, end] = [
            field::CORNERS,
            field::CORNERS_TOP,
            field::CORNERS_BOTTOM,
            field::CORNERS_START,
            field::CORNERS_END,
        ]
        .map(|at| self.0[usize::from(at)].take());
        for (field, first, second) in [
            (field::CORNERS_TOP_START, top, start),
            (field::CORNERS_TOP_END, top, end),
            (field::CORNERS_BOTTOM_START, bottom, start),
            (field::CORNERS_BOTTOM_END, bottom, end),
        ] {
            let corner = &mut self.0[usize::from(field)];
            *corner = corner.or(first).or(second).or(all);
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

    fn num(&self, field: u16) -> Option<f64> {
        match self.got(field)? {
            Got::Num(value) => Some(value),
            // Also a `Moving` that stands still.
            Got::Case(0, value) => Some(value),
            _ => None,
        }
    }

    pub fn int(&self, field: u16) -> Option<i64> {
        match self.got(field)? {
            Got::Int(value) | Got::Case(value, _) => Some(value),
            _ => None,
        }
    }

    pub fn bool(&self, field: u16) -> Option<bool> {
        match self.got(field)? {
            Got::Bool(value) => Some(value),
            _ => None,
        }
    }

    pub fn plain(&self, field: u16) -> Option<f32> {
        self.num(field).map(|it| it as f32)
    }

    pub fn size(&self, field: u16) -> Option<Size> {
        match self.got(field)? {
            Got::Case(0, points) => Some(Size::Fixed(points as f32)),
            Got::Case(1, _) => Some(Size::Fill(1.0)),
            Got::Case(3, part) => Some(Size::Part(part as f32)),
            Got::Case(4, _) => Some(Size::Least),
            _ => Some(Size::Fit),
        }
    }

    pub fn align(&self, field: u16) -> Option<Align> {
        match self.int(field)? {
            0 => Some(Align::Start),
            1 => Some(Align::Centre),
            2 => Some(Align::End),
            4 => Some(Align::Baseline),
            _ => None,
        }
    }

    pub fn justify(&self) -> Justify {
        match self.int(field::JUSTIFY) {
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

impl Look {
    fn key(&self) -> (i64, i64) {
        (self.theme, self.number)
    }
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
    /// By their themes and numbers, and those that share both as they came. An app has hundreds, and each part asks for its own.
    looks: Vec<Look>,
    themes: Vec<Theme>,
    families: Vec<String>,
    tracks: Vec<Track>,
    /// How many of those belong to looks, and so stay.
    learnt: usize,
    /// AGSL source for each shader program in the current version.
    pub shaders: Vec<String>,
    /// The events of plugins that tracks go along, by their numbers in the module.
    pub events: Vec<Rc<str>>,
    /// Shader specs referenced by `Got::Shader`.
    specs: Vec<ShaderSpec>,
    /// How many specs belong to looks, and so stay.
    learnt_specs: usize,
    /// Effect lists referenced by `Got::Effects`.
    effects: Vec<EffectList>,
    /// How many effect lists belong to looks, and so stay.
    learnt_effects: usize,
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
    EventDef,
}

impl Looks {
    /// Before those of another version.
    pub fn clear(&mut self) {
        self.looks.clear();
        self.themes.clear();
        self.places.clear();
        self.tracks.clear();
        self.shaders.clear();
        self.events.clear();
        self.specs.clear();
        self.effects.clear();
        self.built.clear();
        self.made.clear();
        self.learnt = 0;
        self.learnt_specs = 0;
        self.learnt_effects = 0;
    }

    /// Reads all that one start told, which `kind` knows the lines of.
    pub fn learn(&mut self, tale: &Tale, mut kind: impl FnMut(u32) -> Option<Kind>) {
        for line in 0..tale.len() {
            let Some(kind) = kind(tale.to(line)) else {
                continue;
            };
            if kind == Kind::View {
                let theme = self.themes.last().map_or(0, |it| it.number);
                let [view, own] = [told::theme_view::VIEW, told::theme_view::OWN]
                    .map(|at| tale.text(line, at).to_owned());
                self.told.push((theme, view, own));
                continue;
            }
            if kind == Kind::ShaderDef {
                if let Ok(idx) = usize::try_from(tale.int(line, told::shader::NUMBER)) {
                    let src = tale.text(line, told::shader::SOURCE).to_owned();
                    if self.shaders.len() <= idx {
                        self.shaders.resize(idx + 1, String::new());
                    }
                    self.shaders[idx] = src;
                }
                continue;
            }
            if kind == Kind::EventDef {
                if tale.int(line, told::event::NUMBER) == self.events.len() as i64 {
                    self.events.push(tale.text(line, told::event::NAME).into());
                }
                continue;
            }
            if kind == Kind::Look {
                self.looks.push(Look {
                    theme: tale.int(line, told::look::THEME),
                    number: tale.int(line, told::look::NUMBER),
                    sets: Vec::new(),
                });
                continue;
            }
            if kind == Kind::Theme {
                self.themes.push(Theme {
                    number: tale.int(line, told::theme::NUMBER),
                    from: tale.int(line, told::theme::FROM),
                    ..Theme::default()
                });
                continue;
            }
            if kind == Kind::Set {
                let mut set = Set::NOTHING;
                self.read(tale.inputs(line, LOOKS), &mut set);
                let when = tale.int(line, told::look_set::WHEN);
                if let Some(look) = self.looks.last_mut() {
                    let all = set.0.iter().enumerate();
                    look.sets
                        .extend(all.filter_map(|(at, got)| Some((when, at, (*got)?))));
                }
                continue;
            }
            // Each value of a theme begins with its name.
            const _: () = assert!(
                told::theme_color::NAME == told::theme_space::NAME
                    && told::theme_color::NAME == told::theme_corner::NAME
                    && told::theme_color::NAME == told::theme_font::NAME
            );
            let name = tale.int(line, told::theme_color::NAME);
            if kind == Kind::Font {
                let first = told::theme_font::FONT;
                let font = self.font(&std::array::from_fn(|at| {
                    tale.input(line, first + at as u16)
                }));
                if let (Some(theme), Some(font)) = (self.themes.last_mut(), font) {
                    theme.fonts.push((name, font));
                }
                continue;
            }
            let (group, value) = match kind {
                Kind::Color if tale.is_true(line, told::theme_color::DARK) => {
                    (Group::Dark, tale.int(line, told::theme_color::VALUE) as f64)
                }
                Kind::Color => (
                    Group::Color,
                    tale.int(line, told::theme_color::VALUE) as f64,
                ),
                Kind::Corner => (Group::Corner, tale.num(line, told::theme_corner::VALUE)),
                _ => (Group::Space, tale.num(line, told::theme_space::VALUE)),
            };
            if let Some(theme) = self.themes.last_mut() {
                theme.values.push((group, name, value));
            }
        }
        self.looks.sort_by_key(Look::key);
        self.learnt = self.tracks.len();
        self.learnt_specs = self.specs.len();
        self.learnt_effects = self.effects.len();
    }

    pub fn track(&self, place: u32) -> &Track {
        &self.tracks[place as usize]
    }

    pub fn spec(&self, place: u32) -> &ShaderSpec {
        &self.specs[place as usize]
    }

    pub fn effects(&self, place: u32) -> &EffectList {
        &self.effects[place as usize]
    }

    /// Forgets the tracks, shader specs and effect lists that views had in this frame. The tree has them now.
    pub fn forget_tracks(&mut self) {
        self.tracks.truncate(self.learnt);
        self.specs.truncate(self.learnt_specs);
        self.effects.truncate(self.learnt_effects);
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

    fn font(&mut self, slots: &Slots) -> Option<Got> {
        let (size, line_height, letter_spacing) = (num(slots[1])?, num(slots[4])?, num(slots[5])?);
        let (bold, slanted) = (is_true(slots[2])?, is_true(slots[6])?);
        let (family, weight) = (text(slots[0])?, int(slots[3])?);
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

    /// Reads the fields among these inputs. One whose value has another type isn't set. Gives the keys for `shared` and `mark` and whether `above_flights` is set.
    pub fn read<'t>(
        &mut self,
        inputs: impl Iterator<Item = (u16, Told<'t>)>,
        set: &mut Set,
    ) -> (Option<String>, Option<String>, bool) {
        let mut keys = (None, None, false);
        let mut slots: Slots = [Told::Nil; SLOTS as usize];
        let mut inputs = inputs
            .filter_map(|(at, told)| Some((look_of(at)?, told)))
            .peekable();
        while let Some(((field, slot), told)) = inputs.next() {
            slots[usize::from(slot)] = told;
            if (inputs.peek()).is_some_and(|((next, _), _)| next.id == field.id) {
                continue;
            }
            match field.id {
                field::SHARED => keys.0 = key(slots[0]),
                field::MARK => keys.1 = key(slots[0]),
                field::ABOVE_FLIGHTS => keys.2 = matches!(slots[0], Told::Bool(true)),
                id => set.0[usize::from(id)] = self.value_of(id, &slots),
            }
            slots.fill(Told::Nil);
        }
        set.expand_pad();
        set.expand_corners();
        keys
    }

    fn value_of(&mut self, field: u16, slots: &Slots) -> Option<Got> {
        match field {
            field::FONT => self.font(slots),
            field::WIDTH | field::HEIGHT | field::SHADOW => {
                Some(Got::Case(int(slots[0])?, num(slots[1])?))
            }
            field::TRANSITION => transition([slots[0], slots[1], slots[2], slots[3]]),
            field::OPACITY
            | field::SCALE
            | field::MOVE_X
            | field::MOVE_Y
            | field::ROTATE
            | field::CUT_TOP
            | field::CUT_BOTTOM => match int(slots[0])? {
                1 => {
                    self.tracks.push(Track::read(&mut nums(slots[2])?)?);
                    Some(Got::Track(self.tracks.len() as u32 - 1))
                }
                case => Some(Got::Case(case, num(slots[1])?)),
            },
            field::FILL => {
                let [color, shader, case] =
                    [FILL_COLOR, FILL_SHADER, FILL_CASE].map(|at| slots[usize::from(at)]);
                let mut shader = nums(shader)?.peekable();
                match (int(case)?, shader.peek()) {
                    (0, None) => Some(Got::Int(int(color)?)),
                    (0 | 4, _) => {
                        self.specs.push(ShaderSpec::read(&mut shader)?);
                        Some(Got::Shader(self.specs.len() as u32 - 1))
                    }
                    _ => None,
                }
            }
            field::EFFECTS => {
                let list = EffectList::read(&mut nums(slots[0])?)?;
                self.effects.push(list);
                Some(Got::Effects(self.effects.len() as u32 - 1))
            }
            _ => match slots[0] {
                Told::Int(value) => Some(Got::Int(value)),
                Told::Num(value) => Some(Got::Num(value)),
                Told::Bool(value) => Some(Got::Bool(value)),
                _ => None,
            },
        }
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
        let key = (theme, number);
        let looks = &self.looks[self.looks.partition_point(|it| it.key() < key)..];
        let looks = &looks[..looks.iter().take_while(|it| it.key() == key).count()];
        for only_sometimes in [true, false] {
            for look in looks.iter().rev() {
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

    pub fn space(&self, theme: i64, set: &Set, field: u16) -> f32 {
        self.length(theme, set, field, Group::Space)
    }

    pub fn corner(&self, theme: i64, set: &Set, field: u16) -> f32 {
        self.length(theme, set, field, Group::Corner)
    }

    fn length(&self, theme: i64, set: &Set, field: u16, group: Group) -> f32 {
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
    pub fn color(&mut self, theme: i64, set: &Set, field: u16) -> Color {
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

// What a slot has. Nothing when it has another type, and 0 when it wasn't told.

fn int(told: Told) -> Option<i64> {
    match told {
        Told::Int(value) => Some(value),
        Told::Nil => Some(0),
        _ => None,
    }
}

fn num(told: Told) -> Option<f64> {
    match told {
        Told::Num(value) => Some(value),
        Told::Nil => Some(0.0),
        _ => None,
    }
}

fn is_true(told: Told) -> Option<bool> {
    match told {
        Told::Bool(value) => Some(value),
        Told::Nil => Some(false),
        _ => None,
    }
}

fn text(told: Told<'_>) -> Option<&str> {
    match told {
        Told::Text(value) => Some(value),
        Told::Nil => Some(""),
        _ => None,
    }
}

fn nums(told: Told<'_>) -> Option<impl Iterator<Item = f64>> {
    let nums = match told {
        Told::Nums(nums) => nums,
        Told::Nil => &[],
        _ => return None,
    };
    Some(nums.iter().map(|&bits| f64::from_bits(bits)))
}

/// What finds a part again. Two keys of different types are never the same.
fn key(told: Told) -> Option<String> {
    match told {
        Told::Text(text) if !text.is_empty() => Some(format!("t:{text}")),
        Told::Int(number) => Some(format!("i:{number}")),
        _ => None,
    }
}

/// A `Transition`, from its four slots.
pub(super) fn transition(slots: [Told; 4]) -> Option<Got> {
    match int(slots[0])? {
        0 => Some(Got::Int(int(slots[1])?)),
        1 => Some(Got::Spring(num(slots[2])?, num(slots[3])?)),
        _ => None,
    }
}

// At the end, so that the lines before it keep their numbers, which are in the library of a phone.
#[cfg(feature = "look")]
mod look;
#[cfg(feature = "look")]
pub use look::{Found, Placed};

#[cfg(test)]
mod word_tests {
    use super::*;

    fn spec(nums: &[f64]) -> Option<ShaderSpec> {
        ShaderSpec::read(&mut nums.iter().copied())
    }

    fn track(nums: &[f64]) -> Option<Track> {
        Track::read(&mut nums.iter().copied())
    }

    #[test]
    fn a_shader_is_read_from_its_numbers() {
        // A colour with a name and an opacity, which a `num` alone can't hold.
        let named = named("accent") - 127 * (1 << 52);
        assert_ne!(named as f64 as i64, named);
        let half = |color: i64| [color / 4096, color % 4096].map(|it| it as f64);
        let ([a, b], [c, d]) = (half(named), half(-99));
        let nums = [
            2.0, c, d, 0.0, 1.5, 1.0, 7.0, 2.0, a, b, 3.0, 8.0, 0.0, 0.0, 3.0, 1.0, 0.0, 0.0,
            100.0, 1.0, 1.0, 9.0,
        ];
        let read = spec(&nums).unwrap();
        assert_eq!((read.program, read.fallback), (2, -99));
        let track = Track {
            along: Trail::Time,
            run: 3,
            again: true,
            points: vec![[0.0, 0.0], [100.0, 1.0]],
        };
        let want = [
            SpecUniform::Float(1.5),
            SpecUniform::Int(7),
            SpecUniform::Color(named),
            SpecUniform::Track(track),
            SpecUniform::Int(9),
        ];
        assert_eq!(read.uniforms, want);
        assert_eq!(spec(&nums[..3]).unwrap().uniforms, []);
        // Without its last number, with another kind, and with a colour that no compiler makes.
        for bad in [
            &nums[..2],
            &nums[..4],
            &nums[..12],
            &[0.0, 0.0, 0.0, 9.0, 0.0],
            &[0.0, 1e300, 0.0],
            &[0.0, f64::NAN, 0.0],
        ] {
            assert_eq!(spec(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn a_track_is_read_from_its_numbers() {
        let along = |nums: &[f64]| track(nums).map(|it| it.along);
        assert_eq!(along(&[1.0, 5.0, 0.0, 0.0]), Some(Trail::List(5)));
        assert_eq!(along(&[2.0, 5.0, 0.0, 0.0]), Some(Trail::Finger(5, 0)));
        assert_eq!(along(&[3.0, 5.0, 0.0, 0.0]), Some(Trail::Finger(5, 1)));
        assert_eq!(along(&[4.0, 5.0, 0.0, 0.0]), Some(Trail::Finger(5, 2)));
        assert_eq!(along(&[5.0, 5.0, 0.0, 0.0]), Some(Trail::Slip(5)));
        let read = track(&[6.0, 2.0, 0.0, 0.0, -20.0, -12.0, 20.0, 12.0]).unwrap();
        assert_eq!(read.along, Trail::Event(2));
        assert_eq!(read.points, [[-20.0, -12.0], [20.0, 12.0]]);
        // Another way, half a number, and a place without its value.
        for bad in [
            &[7.0, 0.0, 0.0, 0.0][..],
            &[1.0, 0.5, 0.0, 0.0],
            &[1.0, 5.0, 0.0],
            &[1.0, 5.0, 0.0, 0.0, 9.0],
        ] {
            assert_eq!(track(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn a_theme_of_a_script_is_read_from_its_text() {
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
