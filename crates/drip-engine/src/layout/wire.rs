//! The bytes of docs/screen.md: every value that crosses, written and read by one description of it.

use crate::values;
use drip_code::border::Value;

/// Bytes that break a rule of docs/screen.md, and where.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Mistake {
    pub at: usize,
    pub what: &'static str,
}

pub(super) struct Reader<'a> {
    pub bytes: &'a [u8],
    pub at: usize,
    /// The highest place in the table of colours that was read, and where.
    pub highest_color: Option<(u32, usize)>,
    /// The highest place in the table of shader fills (`paints`) that was read, and where.
    pub highest_paint: Option<(u32, usize)>,
}

impl<'a> Reader<'a> {
    pub fn new(bytes: &'a [u8]) -> Self {
        Reader {
            bytes,
            at: 0,
            highest_color: None,
            highest_paint: None,
        }
    }

    pub fn wrong<T>(&self, at: usize, what: &'static str) -> Result<T, Mistake> {
        Err(Mistake { at, what })
    }

    pub fn is_done(&self) -> bool {
        self.at == self.bytes.len()
    }

    pub fn done(&self) -> Result<(), Mistake> {
        if self.is_done() {
            Ok(())
        } else {
            self.wrong(self.at, "more bytes than expected")
        }
    }

    fn take(&mut self, count: usize) -> Result<&'a [u8], Mistake> {
        let Some(found) = self.bytes[self.at..].get(..count) else {
            return self.wrong(self.at, "the bytes end too early");
        };
        self.at += count;
        Ok(found)
    }
}

pub(super) trait Wire: Sized {
    fn put(&self, out: &mut Vec<u8>);
    fn get(r: &mut Reader) -> Result<Self, Mistake>;

    /// How long the table of colours has to be for it.
    fn colors(&self) -> usize {
        0
    }
}

/// A number that has to stay in its limits. Writing moves it there, because a script can work out anything. Reading refuses it.
pub(super) trait Limited: Wire + Copy + PartialEq {
    type Limit: Copy;
    fn within(self, least: Self::Limit, most: Self::Limit) -> Self;

    fn get_within(r: &mut Reader, least: Self::Limit, most: Self::Limit) -> Result<Self, Mistake> {
        let at = r.at;
        let found = Self::get(r)?;
        if found == found.within(least, most) {
            Ok(found)
        } else {
            r.wrong(at, "a number outside its limits")
        }
    }
}

macro_rules! limited {
    ($($type:ty)*) => { $(
        impl Limited for $type {
            type Limit = $type;
            fn within(self, least: $type, most: $type) -> $type {
                // Also what isn't a number becomes the least.
                if self >= least { self.min(most) } else { least }
            }
        }
    )* };
}
limited!(u8 u16 i32 f32);

impl<const N: usize> Limited for [f32; N] {
    type Limit = f32;
    fn within(self, least: f32, most: f32) -> Self {
        self.map(|item| item.within(least, most))
    }
}

macro_rules! numbers {
    ($($type:ty)*) => { $(
        impl Wire for $type {
            fn put(&self, out: &mut Vec<u8>) {
                out.extend(self.to_le_bytes());
            }
            fn get(r: &mut Reader) -> Result<Self, Mistake> {
                let mut bytes = [0; size_of::<$type>()];
                bytes.copy_from_slice(r.take(size_of::<$type>())?);
                Ok(<$type>::from_le_bytes(bytes))
            }
        }
    )* };
}
numbers!(u8 u16 u32 i32 u64);

/// A script can divide by zero, so what isn't a number goes out as 0. Nothing but numbers comes in.
impl Wire for f32 {
    fn put(&self, out: &mut Vec<u8>) {
        let good = if self.is_finite() { *self } else { 0.0 };
        good.to_bits().put(out);
    }
    fn get(r: &mut Reader) -> Result<Self, Mistake> {
        let at = r.at;
        let found = f32::from_bits(u32::get(r)?);
        if found.is_finite() {
            Ok(found)
        } else {
            r.wrong(at, "not a number")
        }
    }
}

impl Wire for f64 {
    fn put(&self, out: &mut Vec<u8>) {
        let good = if self.is_finite() { *self } else { 0.0 };
        good.to_bits().put(out);
    }
    fn get(r: &mut Reader) -> Result<Self, Mistake> {
        let at = r.at;
        let found = f64::from_bits(u64::get(r)?);
        if found.is_finite() {
            Ok(found)
        } else {
            r.wrong(at, "not a number")
        }
    }
}

impl Wire for bool {
    fn put(&self, out: &mut Vec<u8>) {
        out.push(u8::from(*self));
    }
    fn get(r: &mut Reader) -> Result<Self, Mistake> {
        let at = r.at;
        match u8::get(r)? {
            0 => Ok(false),
            1 => Ok(true),
            _ => r.wrong(at, "a bool that isn't 0 or 1"),
        }
    }
}

impl Wire for String {
    fn put(&self, out: &mut Vec<u8>) {
        (self.len() as u32).put(out);
        out.extend(self.as_bytes());
    }
    fn get(r: &mut Reader) -> Result<Self, Mistake> {
        let len = u32::get(r)? as usize;
        let at = r.at;
        match std::str::from_utf8(r.take(len)?) {
            Ok(text) => Ok(text.to_owned()),
            Err(_) => r.wrong(at, "a text that isn't UTF-8"),
        }
    }
}

impl<T: Wire> Wire for Vec<T> {
    fn put(&self, out: &mut Vec<u8>) {
        (self.len() as u32).put(out);
        self.iter().for_each(|item| item.put(out));
    }
    fn get(r: &mut Reader) -> Result<Self, Mistake> {
        // Without room made from the count, which can be damaged.
        let count = u32::get(r)?;
        (0..count).map(|_| T::get(r)).collect()
    }
    fn colors(&self) -> usize {
        self.iter().map(T::colors).max().unwrap_or(0)
    }
}

/// A list whose count is only a `u16`. What is too much is left out.
pub(super) fn put_short<T: Wire>(items: &[T], out: &mut Vec<u8>) {
    let items = &items[..items.len().min(u16::MAX as usize)];
    (items.len() as u16).put(out);
    items.iter().for_each(|item| item.put(out));
}

pub(super) fn get_short<T: Wire>(r: &mut Reader) -> Result<Vec<T>, Mistake> {
    let count = u16::get(r)?;
    (0..count).map(|_| T::get(r)).collect()
}

impl<T: Wire + Copy + Default, const N: usize> Wire for [T; N] {
    fn put(&self, out: &mut Vec<u8>) {
        self.iter().for_each(|item| item.put(out));
    }
    fn get(r: &mut Reader) -> Result<Self, Mistake> {
        let mut found = [T::default(); N];
        for item in &mut found {
            *item = T::get(r)?;
        }
        Ok(found)
    }
}

impl<T: Wire> Wire for Option<T> {
    fn put(&self, out: &mut Vec<u8>) {
        self.is_some().put(out);
        if let Some(value) = self {
            value.put(out);
        }
    }
    fn get(r: &mut Reader) -> Result<Self, Mistake> {
        Ok(if bool::get(r)? {
            Some(T::get(r)?)
        } else {
            None
        })
    }
    fn colors(&self) -> usize {
        self.as_ref().map_or(0, T::colors)
    }
}

/// A record whose fields cross in the order they are written here. Some have limits, which are those of the renderer.
macro_rules! records {
    ($($(#[$about:meta])* $name:ident { $($(#[$note:meta])* $field:ident: $type:ty $(= $least:literal to $most:literal)?,)* })*) => { $(
        $(#[$about])*
        #[derive(Clone, PartialEq, Debug)]
        pub struct $name { $($(#[$note])* pub $field: $type,)* }

        impl Wire for $name {
            fn put(&self, out: &mut Vec<u8>) {
                $(self.$field$(.within($least, $most))?.put(out);)*
            }
            fn get(r: &mut Reader) -> Result<Self, Mistake> {
                Ok($name { $($field: records!(@get r $($least $most)?),)* })
            }
            fn colors(&self) -> usize {
                0 $(.max(self.$field.colors()))*
            }
        }
    )* };
    (@get $r:ident) => { Wire::get($r)? };
    (@get $r:ident $least:literal $most:literal) => { Limited::get_within($r, $least, $most)? };
}

/// Names for a `u8`. The first one is what counts when nothing is said.
macro_rules! codes {
    ($($(#[$about:meta])* $name:ident { $first:ident = $zero:literal, $($case:ident = $number:literal,)* })*) => { $(
        $(#[$about])*
        #[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
        pub enum $name { #[default] $first = $zero, $($case = $number,)* }

        impl Wire for $name {
            fn put(&self, out: &mut Vec<u8>) {
                out.push(*self as u8);
            }
            fn get(r: &mut Reader) -> Result<Self, Mistake> {
                let at = r.at;
                match u8::get(r)? {
                    $zero => Ok($name::$first),
                    $($number => Ok($name::$case),)*
                    _ => r.wrong(at, concat!("an unknown number for ", stringify!($name))),
                }
            }
        }
    )* };
}

codes! {
    TextAlign { Start = 0, Centre = 1, End = 2, }
    Fit { Fit = 0, Fill = 1, Stretch = 2, }
    InputKind { Text = 0, Number = 1, Email = 2, Web = 4, Phone = 5, Search = 6, }
    Purpose { Any = 0, UserName = 1, Password = 2, NewPassword = 3, Code = 4, }
    Enter { Auto = 0, Next = 1, Done = 2, Go = 3, Search = 4, Send = 5, }
    Role {
        None = 0, Button = 1, Switch = 2, Checkbox = 3, Radio = 4, Heading = 5, Image = 6, Link = 7, Slider = 8,
        Tab = 9, Progress = 10,
    }
    DragState { Begins = 0, Moves = 1, Ends = 2, TakenAway = 3, }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Color {
    #[default]
    None,
    /// `0xAARRGGBB`
    Is(u32),
    /// A place in the table of colours. One that nothing is in can't be seen.
    Named(u32),
    /// A place in the table of shader fills (`paints`).
    Shader(u32),
}

/// The last place that a table with a `u16` as its count can have.
const MOST_COLORS: u32 = u16::MAX as u32 - 1;

impl Color {
    /// Reads a plain colour (never a shader fill) for shader fallbacks and colour uniforms.
    pub(super) fn get_plain(r: &mut Reader) -> Result<Self, Mistake> {
        let at = r.at;
        let color = Color::get(r)?;
        if matches!(color, Color::Shader(_)) {
            return r.wrong(at, "a shader can't be inside another shader");
        }
        Ok(color)
    }
}

impl Wire for Color {
    fn put(&self, out: &mut Vec<u8>) {
        let (kind, value) = match *self {
            Color::None => (0u8, 0),
            Color::Is(value) => (1, value),
            Color::Named(place) if place <= MOST_COLORS => (2, place),
            Color::Shader(place) if place <= MOST_COLORS => (3, place),
            Color::Named(_) | Color::Shader(_) => (0, 0),
        };
        kind.put(out);
        value.put(out);
    }
    fn get(r: &mut Reader) -> Result<Self, Mistake> {
        let at = r.at;
        let (kind, value) = (u8::get(r)?, u32::get(r)?);
        match kind {
            0 => Ok(Color::None),
            1 => Ok(Color::Is(value)),
            2 if value <= MOST_COLORS => {
                if r.highest_color.is_none_or(|(highest, _)| value > highest) {
                    r.highest_color = Some((value, at));
                }
                Ok(Color::Named(value))
            }
            2 => r.wrong(at, "a place that no table of colours has"),
            3 if value <= MOST_COLORS => {
                if r.highest_paint.is_none_or(|(highest, _)| value > highest) {
                    r.highest_paint = Some((value, at));
                }
                Ok(Color::Shader(value))
            }
            3 => r.wrong(at, "a place that no table of shaders has"),
            _ => r.wrong(at, "an unknown kind of colour"),
        }
    }
    fn colors(&self) -> usize {
        match *self {
            Color::Named(place) if place <= MOST_COLORS => place as usize + 1,
            _ => 0,
        }
    }
}

/// A track driving a `num` uniform of a shader.
#[derive(Clone, PartialEq, Debug)]
pub struct ShaderTrack {
    pub along: super::moves::Along,
    pub again: bool,
    pub points: Vec<[f32; 2]>,
}

/// One uniform value of a shader fill.
#[derive(Clone, PartialEq, Debug)]
pub enum ShaderUniform {
    Float(f32),
    Color(Color),
    Track(ShaderTrack),
    Int(i32),
}

/// A shader fill in the `paints` table, referenced by `Color::Shader(index)`.
#[derive(Clone, PartialEq, Debug)]
pub struct ShaderFill {
    pub program: u16,
    pub fallback: Color,
    pub uniforms: Vec<ShaderUniform>,
}

/// Maximum number of uniforms on a single shader fill.
pub const MAX_SHADER_UNIFORMS: usize = 32;

/// Most effects on one box, and limits for blur and colour matrices.
pub const MOST_EFFECTS: usize = 8;
pub const MOST_BLUR_EFFECT: f32 = 200.0;
pub const MOST_COLOR_MATRIX: f32 = 100.0;

/// One visual effect on a box and its content (`effects` change 38).
#[derive(Clone, PartialEq, Debug)]
pub enum Effect {
    /// Blur radius in pixels (`0..=200`).
    Blur(f32),
    /// 4 by 5 colour table in 0..1 offset space (each number in `-100..=100`).
    Colors([f32; 20]),
    /// Place in the `paints` table for an effect shader.
    Shader(u16),
}

impl Wire for Effect {
    fn put(&self, out: &mut Vec<u8>) {
        match self {
            Effect::Blur(radius) => {
                0u8.put(out);
                radius.within(0.0, MOST_BLUR_EFFECT).put(out);
            }
            Effect::Colors(table) => {
                1u8.put(out);
                table.within(-MOST_COLOR_MATRIX, MOST_COLOR_MATRIX).put(out);
            }
            Effect::Shader(paint) => {
                2u8.put(out);
                paint.put(out);
            }
        }
    }
    fn get(r: &mut Reader) -> Result<Self, Mistake> {
        let at = r.at;
        match u8::get(r)? {
            0 => Ok(Effect::Blur(Limited::get_within(r, 0.0, MOST_BLUR_EFFECT)?)),
            1 => Ok(Effect::Colors(Limited::get_within(
                r,
                -MOST_COLOR_MATRIX,
                MOST_COLOR_MATRIX,
            )?)),
            2 => {
                let paint_at = r.at;
                let paint = u16::get(r)?;
                let place = u32::from(paint);
                if r.highest_paint.is_none_or(|(highest, _)| place > highest) {
                    r.highest_paint = Some((place, paint_at));
                }
                Ok(Effect::Shader(paint))
            }
            _ => r.wrong(at, "an unknown kind of effect"),
        }
    }
}

impl Wire for ShaderUniform {
    fn put(&self, out: &mut Vec<u8>) {
        match self {
            ShaderUniform::Float(v) => {
                0u8.put(out);
                v.put(out);
            }
            ShaderUniform::Color(c) => {
                1u8.put(out);
                let plain = if matches!(c, Color::Shader(_)) {
                    Color::None
                } else {
                    *c
                };
                plain.put(out);
            }
            ShaderUniform::Track(t) => {
                2u8.put(out);
                super::moves::put_track(t.along, t.again, &t.points, out);
            }
            ShaderUniform::Int(v) => {
                3u8.put(out);
                v.put(out);
            }
        }
    }
    fn get(r: &mut Reader) -> Result<Self, Mistake> {
        let at = r.at;
        match u8::get(r)? {
            0 => Ok(ShaderUniform::Float(f32::get(r)?)),
            1 => Ok(ShaderUniform::Color(Color::get_plain(r)?)),
            2 => {
                let (along, again, points) = super::moves::get_track(r)?;
                Ok(ShaderUniform::Track(ShaderTrack {
                    along,
                    again,
                    points,
                }))
            }
            3 => Ok(ShaderUniform::Int(i32::get(r)?)),
            _ => r.wrong(at, "an unknown kind of shader uniform"),
        }
    }
    fn colors(&self) -> usize {
        match self {
            ShaderUniform::Color(c) => c.colors(),
            _ => 0,
        }
    }
}

impl Wire for ShaderFill {
    fn put(&self, out: &mut Vec<u8>) {
        self.program.put(out);
        let fallback = if matches!(self.fallback, Color::Shader(_)) {
            Color::None
        } else {
            self.fallback
        };
        fallback.put(out);
        let count = self.uniforms.len().min(MAX_SHADER_UNIFORMS);
        (count as u8).put(out);
        for u in &self.uniforms[..count] {
            u.put(out);
        }
    }
    fn get(r: &mut Reader) -> Result<Self, Mistake> {
        let program = u16::get(r)?;
        let fallback = Color::get_plain(r)?;
        let at = r.at;
        let count = usize::from(u8::get(r)?);
        if count > MAX_SHADER_UNIFORMS {
            return r.wrong(at, "too many shader uniforms");
        }
        let mut uniforms = Vec::with_capacity(count);
        for _ in 0..count {
            uniforms.push(ShaderUniform::get(r)?);
        }
        Ok(ShaderFill {
            program,
            fallback,
            uniforms,
        })
    }
    fn colors(&self) -> usize {
        self.fallback
            .colors()
            .max(self.uniforms.iter().map(Wire::colors).max().unwrap_or(0))
    }
}

records! {
    Style {
        /// Empty is the phone's own.
        font: String,
        /// Pixels, with the user's font scale.
        size: f32 = 0.01 to 10_000.0,
        weight: u16 = 1 to 1000,
        slanted: bool,
        /// 0 is the font's own.
        line_height: f32 = 0.0 to 100_000.0,
        spacing: f32 = -10_000.0 to 10_000.0,
        color: Color,
        /// Behind the letters.
        behind: Color,
        /// 1 underline, 2 strike through, 4 digits of the same width.
        lines: u8 = 0 to 7,
    }

    /// An inline icon or image inside a paragraph.
    InlinePicture {
        source: String,
        width: f32 = 0.01 to 10_000.0,
        height: f32 = 0.01 to 10_000.0,
        fit: Fit,
        tint: Color,
        /// Top left, top right, bottom right, bottom left.
        corners: [f32; 4] = 0.0 to 100_000.0,
    }

    /// While a finger is on it.
    Pressed {
        opacity: f32 = 0.0 to 1.0,
        scale: f32 = 0.0 to 1000.0,
        fill: Color,
        corners: [f32; 4] = 0.0 to 100_000.0,
        shift: [f32; 2] = -1_000_000.0 to 1_000_000.0,
        turn: f32 = -1_000_000.0 to 1_000_000.0,
    }

    /// How a box is drawn. Lengths are pixels.
    Look {
        fill: Color,
        gradient: Color,
        angle: f32,
        /// Top left, top right, bottom right, bottom left.
        corners: [f32; 4] = 0.0 to 100_000.0,
        border: f32 = 0.0 to 100_000.0,
        border_color: Color,
        border_dash: f32 = 0.0 to 100_000.0,
        shadow: f32 = 0.0 to 100_000.0,
        shadow_down: f32,
        shadow_color: Color,
        opacity: f32 = 0.0 to 1.0,
        scale: f32 = 0.0 to 1000.0,
        /// To the right and down from its place.
        shift: [f32; 2] = -1_000_000.0 to 1_000_000.0,
        /// Degrees, clockwise around the middle.
        turn: f32 = -1_000_000.0 to 1_000_000.0,
        blur: f32 = 0.0 to 100_000.0,
        cut_off: bool,
        cut_top: f32 = 0.0 to 100_000.0,
        cut_bottom: f32 = 0.0 to 100_000.0,
        pressed: Option<Pressed>,
    }

    /// For screen readers.
    #[derive(Default)]
    Says {
        role: Role,
        /// 1 can be on, 2 is on, 4 selected, 8 disabled, 16 hidden, 32 over the rest of the screen, 64 told when it changes.
        state: u8 = 0 to 127,
        label: String,
        value: String,
    }

    /// What the renderer needs to write a number on its way as `show` writes the last one.
    #[derive(Default)]
    Count {
        /// Another one begins a new count, from the number that is seen.
        run: u32,
        /// 0 shows the last words at once.
        motion: u16,
        from: f64,
        to: f64,
        decimals: u8 = 0 to 18,
        /// 0 to 9 as the phone's language writes them.
        digits: String,
        point: String,
        group: String,
        /// How many digits the last group and the others have, and how many have to be in front of the last one.
        groups: [u8; 3],
        minus: String,
        /// Around the number, such as a percent sign.
        before: String,
        after: String,
    }

    #[derive(Default)]
    Input {
        /// The last one the engine heard in `typed`.
        run: u32,
        value: String,
        hint: String,
        style: Style,
        hint_color: Color,
        kind: InputKind,
        /// 0 is no limit.
        lines: u16,
        on: bool,
        /// What it's for, so that the phone can fill it in.
        purpose: Purpose,
        /// 1 the text is hidden, 2 the keyboard corrects nothing, 4 each sentence begins with a capital, 8 reports selection changes.
        bits: u8 = 0 to 15,
        /// How many letters fit. 0 is no limit.
        most: u16,
        /// What the enter key says and does.
        enter: Enter,
    }

    Shape {
        form: Form,
        fill: Color,
        line: Color,
        width: f32 = 0.0 to 100_000.0,
        round: bool,
        fill_gradient: Gradient,
        line_gradient: Gradient,
        dash: Dash,
    }

    /// What the phone tells about its window. Lengths are pixels.
    Window {
        width: i32,
        height: i32,
        /// Pixels for one unit of a script.
        unit: f32,
        font_scale: f32,
        /// Left, top, right, bottom.
        free_edges: [i32; 4],
        keyboard: i32,
        dark: bool,
        less_motion: bool,
        right_to_left: bool,
        /// Short side of the physical display in pixels; 0 means `min(width, height)`.
        short_side: i32,
    }
}

impl Default for Style {
    fn default() -> Self {
        Style {
            font: String::new(),
            size: 16.0,
            weight: 400,
            slanted: false,
            line_height: 0.0,
            spacing: 0.0,
            color: Color::None,
            behind: Color::None,
            lines: 0,
        }
    }
}

impl Style {
    pub const UNDERLINE: u8 = 1;
    pub const STRIKE: u8 = 2;
    pub const SAME_WIDTH: u8 = 4;
}

impl Input {
    pub const HIDDEN: u8 = 1;
    pub const PLAIN: u8 = 2;
    pub const CAPITALS: u8 = 4;
    pub const HEARS_SELECT: u8 = 8;

    /// Nobody may read it, keep it or show it anywhere.
    pub fn is_hidden(&self) -> bool {
        self.bits & Self::HIDDEN != 0
    }
}

impl Default for Look {
    fn default() -> Self {
        Look {
            fill: Color::None,
            gradient: Color::None,
            angle: 0.0,
            corners: [0.0; 4],
            border: 0.0,
            border_color: Color::None,
            border_dash: 0.0,
            shadow: 0.0,
            shadow_down: 0.0,
            shadow_color: Color::None,
            opacity: 1.0,
            scale: 1.0,
            shift: [0.0; 2],
            turn: 0.0,
            blur: 0.0,
            cut_off: false,
            cut_top: 0.0,
            cut_bottom: 0.0,
            pressed: None,
        }
    }
}

/// One part of a paragraph: either styled text (kind 0 on the wire) or an inline picture (kind 1).
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Piece {
    /// Words of a text piece, or the spoken description (`about`) of a picture piece.
    pub text: String,
    pub style: Style,
    /// What `link` says when it's tapped. 0 is no link, and pieces with the same number are one.
    pub link: u16,
    /// Present for an inline picture piece (kind 1 on the wire).
    pub picture: Option<InlinePicture>,
}

impl Wire for Piece {
    fn put(&self, out: &mut Vec<u8>) {
        match &self.picture {
            None => {
                0u8.put(out);
                self.text.put(out);
                self.style.put(out);
                self.link.put(out);
            }
            Some(picture) => {
                1u8.put(out);
                picture.put(out);
                self.text.put(out);
            }
        }
    }

    fn get(r: &mut Reader) -> Result<Self, Mistake> {
        let at = r.at;
        match u8::get(r)? {
            0 => Ok(Piece {
                text: Wire::get(r)?,
                style: Wire::get(r)?,
                link: Wire::get(r)?,
                picture: None,
            }),
            1 => {
                let picture = InlinePicture::get(r)?;
                let about = String::get(r)?;
                Ok(Piece {
                    text: about,
                    style: Style::default(),
                    link: 0,
                    picture: Some(picture),
                })
            }
            _ => r.wrong(at, "an unknown kind of piece"),
        }
    }

    fn colors(&self) -> usize {
        match &self.picture {
            Some(picture) => picture.colors(),
            None => self.style.colors(),
        }
    }
}

#[derive(Clone, PartialEq, Debug, Default)]
pub struct Paragraph {
    /// For an empty text.
    pub style: Style,
    pub align: TextAlign,
    /// 0 is no limit.
    pub lines: u16,
    /// Whether the user can mark and copy the words.
    pub selectable: bool,
    pub pieces: Vec<Piece>,
}

impl Wire for Paragraph {
    fn put(&self, out: &mut Vec<u8>) {
        self.style.put(out);
        self.align.put(out);
        self.lines.put(out);
        self.selectable.put(out);
        put_short(&self.pieces, out);
    }
    fn get(r: &mut Reader) -> Result<Self, Mistake> {
        Ok(Paragraph {
            style: Wire::get(r)?,
            align: Wire::get(r)?,
            lines: Wire::get(r)?,
            selectable: Wire::get(r)?,
            pieces: get_short(r)?,
        })
    }
    fn colors(&self) -> usize {
        self.style.colors().max(self.pieces.colors())
    }
}

/// Maximum boolean path operations in one `joined` shape, and maximum path steps in one shape.
pub const MOST_JOINED: usize = 64;
pub const MOST_PATH_STEPS: usize = 50_000;

/// How another path is combined with the path so far in [`Form::Joined`], from left to right.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Joining {
    And,
    Without,
    Common,
    Either,
}

impl Wire for Joining {
    fn put(&self, out: &mut Vec<u8>) {
        match self {
            Joining::And => 0u8,
            Joining::Without => 1u8,
            Joining::Common => 2u8,
            Joining::Either => 3u8,
        }
        .put(out);
    }
    fn get(r: &mut Reader) -> Result<Self, Mistake> {
        let at = r.at;
        Ok(match u8::get(r)? {
            0 => Joining::And,
            1 => Joining::Without,
            2 => Joining::Common,
            3 => Joining::Either,
            _ => return r.wrong(at, "an unknown path joining"),
        })
    }
}

#[derive(Clone, PartialEq, Debug)]
pub enum Form {
    Line([f32; 4]),
    /// Left, top, width, height, and the corner.
    Rectangle([f32; 5]),
    Circle([f32; 3]),
    Path(Vec<Step>),
    Joined {
        first: Vec<Step>,
        joinings: Vec<(Joining, Vec<Step>)>,
    },
}

fn read_steps_limited(r: &mut Reader, limit: usize) -> Result<Vec<Step>, Mistake> {
    let at = r.at;
    let count = u32::get(r)? as usize;
    if count > limit {
        return r.wrong(at, "a path has too many steps");
    }
    let mut steps = Vec::with_capacity(count.min(1024));
    for _ in 0..count {
        steps.push(Step::get(r)?);
    }
    Ok(steps)
}

impl Wire for Form {
    fn put(&self, out: &mut Vec<u8>) {
        match self {
            Form::Line(line) => (1u8.put(out), line.put(out)),
            Form::Rectangle(rectangle) => (2u8.put(out), rectangle.put(out)),
            Form::Circle(circle) => (3u8.put(out), circle.put(out)),
            Form::Path(steps) => (4u8.put(out), steps.put(out)),
            Form::Joined { first, joinings } => {
                5u8.put(out);
                first.put(out);
                let count = joinings.len().min(MOST_JOINED);
                (count as u8).put(out);
                for (joining, steps) in &joinings[..count] {
                    joining.put(out);
                    steps.put(out);
                }
                ((), ())
            }
        };
    }
    fn get(r: &mut Reader) -> Result<Self, Mistake> {
        let at = r.at;
        Ok(match u8::get(r)? {
            1 => Form::Line(Wire::get(r)?),
            2 => Form::Rectangle(Wire::get(r)?),
            3 => Form::Circle(Wire::get(r)?),
            4 => Form::Path(read_steps_limited(r, MOST_PATH_STEPS)?),
            5 => {
                let first = read_steps_limited(r, MOST_PATH_STEPS)?;
                let mut total = first.len();
                let count_at = r.at;
                let count = usize::from(u8::get(r)?);
                if count == 0 || count > MOST_JOINED {
                    return r.wrong(count_at, "a joined path needs 1 to 64 operations");
                }
                let mut joinings = Vec::with_capacity(count);
                for _ in 0..count {
                    let joining = Joining::get(r)?;
                    let steps = read_steps_limited(r, MOST_PATH_STEPS - total)?;
                    total += steps.len();
                    joinings.push((joining, steps));
                }
                Form::Joined { first, joinings }
            }
            _ => return r.wrong(at, "an unknown shape"),
        })
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Step {
    Move([f32; 2]),
    Line([f32; 2]),
    Curve([f32; 6]),
    Close,
}

impl Wire for Step {
    fn put(&self, out: &mut Vec<u8>) {
        match self {
            Step::Move(to) => (0u8.put(out), to.put(out)),
            Step::Line(to) => (1u8.put(out), to.put(out)),
            Step::Curve(points) => (2u8.put(out), points.put(out)),
            Step::Close => (3u8.put(out), ()),
        };
    }
    fn get(r: &mut Reader) -> Result<Self, Mistake> {
        let at = r.at;
        Ok(match u8::get(r)? {
            0 => Step::Move(Wire::get(r)?),
            1 => Step::Line(Wire::get(r)?),
            2 => Step::Curve(Wire::get(r)?),
            3 => Step::Close,
            _ => return r.wrong(at, "an unknown step of a path"),
        })
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Stop {
    pub at: f32,
    pub color: Color,
}

/// The most stops in a canvas gradient, the most intervals in a dash pattern, and the most steps in a still or moving outline path.
pub const MOST_STOPS: usize = 32;
pub const MOST_DASH: usize = 32;
pub const MOST_OUTLINE_STEPS: usize = 50_000;
pub const MOST_MOVING_OUTLINE_STEPS: usize = 2_000;

/// Clip path (and optional target path for morphing) for a box, sent in change 37 (`outline`).
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Outline {
    /// Static morph position from 0 to 1 when no follow drives it.
    pub at: f32,
    pub first: Vec<Step>,
    pub second: Vec<Step>,
}

fn put_steps(steps: &[Step], out: &mut Vec<u8>) {
    (steps.len() as u32).put(out);
    for step in steps {
        step.put(out);
    }
}

fn get_outline_steps(r: &mut Reader) -> Result<Vec<Step>, Mistake> {
    let count_at = r.at;
    let count = u32::get(r)? as usize;
    if count > MOST_OUTLINE_STEPS {
        return r.wrong(count_at, "too many steps in an outline");
    }
    let mut steps = Vec::with_capacity(count.min(256));
    for _ in 0..count {
        let step_at = r.at;
        let step = match u8::get(r)? {
            0 => Step::Move([
                f32::get_within(r, -100_000.0, 100_000.0)?,
                f32::get_within(r, -100_000.0, 100_000.0)?,
            ]),
            1 => Step::Line([
                f32::get_within(r, -100_000.0, 100_000.0)?,
                f32::get_within(r, -100_000.0, 100_000.0)?,
            ]),
            2 => Step::Curve([
                f32::get_within(r, -100_000.0, 100_000.0)?,
                f32::get_within(r, -100_000.0, 100_000.0)?,
                f32::get_within(r, -100_000.0, 100_000.0)?,
                f32::get_within(r, -100_000.0, 100_000.0)?,
                f32::get_within(r, -100_000.0, 100_000.0)?,
                f32::get_within(r, -100_000.0, 100_000.0)?,
            ]),
            3 => Step::Close,
            _ => return r.wrong(step_at, "an unknown step of a path"),
        };
        steps.push(step);
    }
    Ok(steps)
}

impl Wire for Outline {
    fn put(&self, out: &mut Vec<u8>) {
        self.at.within(0.0, 1.0).put(out);
        put_steps(&self.first, out);
        put_steps(&self.second, out);
    }

    fn get(r: &mut Reader) -> Result<Self, Mistake> {
        let start = r.at;
        let at = f32::get_within(r, 0.0, 1.0)?;
        let first = get_outline_steps(r)?;
        let second = get_outline_steps(r)?;
        if first.is_empty() && !second.is_empty() {
            return r.wrong(start, "an outline needs a first path before a second");
        }
        if !second.is_empty() && first.len() + second.len() > MOST_MOVING_OUTLINE_STEPS {
            return r.wrong(start, "too many steps in a moving outline");
        }
        Ok(Outline { at, first, second })
    }
}

#[derive(Clone, PartialEq, Debug, Default)]
pub enum Gradient {
    #[default]
    None,
    Linear {
        points: [f32; 4],
        stops: Vec<Stop>,
    },
    Radial {
        center: [f32; 2],
        radius: f32,
        stops: Vec<Stop>,
    },
    Sweep {
        center: [f32; 2],
        from: f32,
        by: f32,
        stops: Vec<Stop>,
    },
}

impl Gradient {
    fn put_stops(stops: &[Stop], out: &mut Vec<u8>) {
        let count = stops.len().min(MOST_STOPS);
        (count as u8).put(out);
        let mut prev = 0.0f32;
        for stop in &stops[..count] {
            let at = stop.at.within(0.0, 1.0).max(prev);
            prev = at;
            at.put(out);
            stop.color.put(out);
        }
    }

    fn get_stops(r: &mut Reader) -> Result<Vec<Stop>, Mistake> {
        let at = r.at;
        let count = u8::get(r)? as usize;
        if !(2..=MOST_STOPS).contains(&count) {
            return r.wrong(at, "a gradient needs 2 to 32 stops");
        }
        let mut stops = Vec::with_capacity(count);
        let mut prev = 0.0f32;
        for _ in 0..count {
            let pos_at = r.at;
            let pos: f32 = Limited::get_within(r, 0.0, 1.0)?;
            if pos < prev {
                return r.wrong(pos_at, "gradient stops must not go backwards");
            }
            prev = pos;
            stops.push(Stop {
                at: pos,
                color: Color::get(r)?,
            });
        }
        Ok(stops)
    }

    pub fn stops(&self) -> &[Stop] {
        match self {
            Gradient::None => &[],
            Gradient::Linear { stops, .. }
            | Gradient::Radial { stops, .. }
            | Gradient::Sweep { stops, .. } => stops,
        }
    }
}

impl Wire for Gradient {
    fn put(&self, out: &mut Vec<u8>) {
        match self {
            Gradient::None => 0u8.put(out),
            Gradient::Linear { points, stops } if stops.len() >= 2 => {
                1u8.put(out);
                points.within(-100_000.0, 100_000.0).put(out);
                Self::put_stops(stops, out);
            }
            Gradient::Radial {
                center,
                radius,
                stops,
            } if stops.len() >= 2 => {
                2u8.put(out);
                center.within(-100_000.0, 100_000.0).put(out);
                radius.within(0.001, 100_000.0).put(out);
                Self::put_stops(stops, out);
            }
            Gradient::Sweep {
                center,
                from,
                by,
                stops,
            } if stops.len() >= 2 && by.is_finite() && by.abs() >= 0.001 => {
                3u8.put(out);
                center.within(-100_000.0, 100_000.0).put(out);
                from.within(-1_000_000.0, 1_000_000.0).put(out);
                by.within(-360.0, 360.0).put(out);
                Self::put_stops(stops, out);
            }
            _ => 0u8.put(out),
        }
    }

    fn get(r: &mut Reader) -> Result<Self, Mistake> {
        let at = r.at;
        Ok(match u8::get(r)? {
            0 => Gradient::None,
            1 => Gradient::Linear {
                points: [
                    Limited::get_within(r, -100_000.0, 100_000.0)?,
                    Limited::get_within(r, -100_000.0, 100_000.0)?,
                    Limited::get_within(r, -100_000.0, 100_000.0)?,
                    Limited::get_within(r, -100_000.0, 100_000.0)?,
                ],
                stops: Self::get_stops(r)?,
            },
            2 => Gradient::Radial {
                center: [
                    Limited::get_within(r, -100_000.0, 100_000.0)?,
                    Limited::get_within(r, -100_000.0, 100_000.0)?,
                ],
                radius: Limited::get_within(r, 0.001, 100_000.0)?,
                stops: Self::get_stops(r)?,
            },
            3 => {
                let center = [
                    Limited::get_within(r, -100_000.0, 100_000.0)?,
                    Limited::get_within(r, -100_000.0, 100_000.0)?,
                ];
                let from = Limited::get_within(r, -1_000_000.0, 1_000_000.0)?;
                let by_at = r.at;
                let by: f32 = Limited::get_within(r, -360.0, 360.0)?;
                if by.abs() < 0.001 {
                    return r.wrong(by_at, "a sweep gradient needs a non-zero sweep");
                }
                Gradient::Sweep {
                    center,
                    from,
                    by,
                    stops: Self::get_stops(r)?,
                }
            }
            _ => return r.wrong(at, "an unknown kind of gradient"),
        })
    }

    fn colors(&self) -> usize {
        self.stops()
            .iter()
            .map(|stop| stop.color.colors())
            .max()
            .unwrap_or(0)
    }
}

/// Alternating dash and gap lengths in pixels for a canvas shape stroke. Empty is solid.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Dash(pub Vec<f32>);

impl Wire for Dash {
    fn put(&self, out: &mut Vec<u8>) {
        let len = self.0.len().min(MOST_DASH) & !1;
        let valid = len >= 2
            && self.0[..len]
                .iter()
                .all(|&v| v.is_finite() && (0.0..=100_000.0).contains(&v))
            && self.0[..len].iter().any(|&v| v > 0.0);
        if !valid {
            0u8.put(out);
            return;
        }
        (len as u8).put(out);
        for &v in &self.0[..len] {
            v.put(out);
        }
    }

    fn get(r: &mut Reader) -> Result<Self, Mistake> {
        let at = r.at;
        let count = u8::get(r)? as usize;
        if count == 0 {
            return Ok(Dash(Vec::new()));
        }
        if !(2..=MOST_DASH).contains(&count) || !count.is_multiple_of(2) {
            return r.wrong(at, "a dash pattern needs an even count from 2 to 32");
        }
        let mut out = Vec::with_capacity(count);
        let mut any = false;
        for _ in 0..count {
            let v: f32 = Limited::get_within(r, 0.0, 100_000.0)?;
            if v > 0.0 {
                any = true;
            }
            out.push(v);
        }
        if !any {
            return r.wrong(at, "a dash pattern needs a length above zero");
        }
        Ok(Dash(out))
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Motion {
    /// Milliseconds, and a curve as `cubic-bezier` in CSS.
    Time {
        ms: f32,
        curve: [f32; 4],
    },
    Spring {
        stiffness: f32,
        damping: f32,
    },
}

impl Wire for Motion {
    fn put(&self, out: &mut Vec<u8>) {
        match self {
            Motion::Time {
                ms,
                curve: [x1, y1, x2, y2],
            } => {
                1u8.put(out);
                ms.within(0.0, 60_000.0).put(out);
                x1.within(0.0, 1.0).put(out);
                y1.within(-10.0, 10.0).put(out);
                x2.within(0.0, 1.0).put(out);
                y2.within(-10.0, 10.0).put(out);
            }
            Motion::Spring { stiffness, damping } => {
                2u8.put(out);
                stiffness.within(0.01, 1e6).put(out);
                damping.within(0.01, 1e6).put(out);
            }
        }
    }
    fn get(r: &mut Reader) -> Result<Self, Mistake> {
        let at = r.at;
        Ok(match u8::get(r)? {
            1 => Motion::Time {
                ms: Limited::get_within(r, 0.0, 60_000.0)?,
                curve: [
                    Limited::get_within(r, 0.0, 1.0)?,
                    Limited::get_within(r, -10.0, 10.0)?,
                    Limited::get_within(r, 0.0, 1.0)?,
                    Limited::get_within(r, -10.0, 10.0)?,
                ],
            },
            2 => Motion::Spring {
                stiffness: Limited::get_within(r, 0.01, 1e6)?,
                damping: Limited::get_within(r, 0.01, 1e6)?,
            },
            _ => return r.wrong(at, "an unknown kind of motion"),
        })
    }
}

/// The most UTF-16 code units a dropped text may have, matching the clipboard.
pub const MOST_DROPPED: usize = 100_000;

/// The most points in one `strokes` event. Older points in between are thinned out while the first and last stay.
pub const MOST_STROKE_POINTS: usize = 256;

/// One point of a `strokes` event, in pixels from the left and top of the box, force `0..=1`, and milliseconds since the stroke began.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct StrokePoint {
    pub x: f32,
    pub y: f32,
    pub force: f32,
    pub time: i32,
}

impl Wire for StrokePoint {
    fn put(&self, out: &mut Vec<u8>) {
        self.x.put(out);
        self.y.put(out);
        self.force.within(0.0, 1.0).put(out);
        self.time.within(0, i32::MAX).put(out);
    }

    fn get(r: &mut Reader) -> Result<Self, Mistake> {
        Ok(StrokePoint {
            x: Wire::get(r)?,
            y: Wire::get(r)?,
            force: Limited::get_within(r, 0.0, 1.0)?,
            time: Limited::get_within(r, 0, i32::MAX)?,
        })
    }
}

/// What the user or the phone did: one block of `deliver`.
#[derive(Clone, PartialEq, Debug)]
pub enum Event {
    /// Where it was, from the left and the top of the box. Without a finger it's the middle.
    Tap {
        node: u32,
        at: [f32; 2],
    },
    Long(u32),
    /// How far since it began, the speed in pixels a second when let go (0 before), and where in the box the finger went down.
    Drag {
        node: u32,
        state: DragState,
        by: [f32; 2],
        speed: [f32; 2],
        from: [f32; 2],
    },
    Scrolled {
        node: u32,
        to: [i32; 2],
    },
    Typed {
        node: u32,
        run: u32,
        value: String,
    },
    Submit(u32),
    Focus {
        node: u32,
        on: bool,
    },
    Back,
    Window(Window),
    /// An image is ready. `None` is a failure.
    Pictured {
        node: u32,
        size: Option<[i32; 2]>,
    },
    /// A finger has let go, and the part goes to this one of its places to rest.
    Rests {
        node: u32,
        place: u16,
    },
    /// A tap on a link in a text.
    Link {
        node: u32,
        link: u16,
    },
    /// One of the names of `offers` was picked, counted from 0.
    Offer {
        node: u32,
        which: u8,
    },
    /// The phone's back gesture begins, or was given up. When the user goes through with it, `Back` comes.
    Backs {
        on: bool,
        from_right: bool,
    },
    /// A part that a finger let go of has come to its place.
    Arrives(u32),
    /// Two fingers made what is in a box so much larger.
    Zoomed {
        node: u32,
        scale: f32,
    },
    /// The view of a plugin calls one of the functions that it was given.
    Called {
        node: u32,
        function: i64,
        inputs: Vec<Value>,
    },
    /// A scroll crossed one of its marks: `true` when past it, `false` when back before it.
    Passed {
        node: u32,
        which: u16,
        past: bool,
    },
    /// What goes along with the scrolls of a box goes to one of its ends, where it's away or all there.
    Slipped {
        node: u32,
        away: bool,
    },
    /// A pager has come all the way to this page, and nothing moves it.
    Stands {
        node: u32,
        place: u16,
    },
    /// The cursor or marked range of an input changed, counted in Unicode code points.
    Selected {
        node: u32,
        run: u32,
        from: i32,
        to: i32,
    },
    /// A finger went down on the box (`down = true`) or left it (`down = false`).
    Touched {
        node: u32,
        down: bool,
        at: [f32; 2],
    },
    /// Two taps in a row on the box.
    TappedTwice {
        node: u32,
        at: [f32; 2],
    },
    /// Plain text was dropped onto the box from a drag-and-drop.
    Dropped {
        node: u32,
        words: String,
    },
    /// One frame's batch of finger points on a box with `strokes`.
    Strokes {
        node: u32,
        points: Vec<StrokePoint>,
    },
    /// A screen capture finished with a file path (`ok: true`) or an error message (`ok: false`).
    Captured {
        token: u32,
        ok: bool,
        text: String,
    },
}

impl Event {
    pub fn read(bytes: &[u8]) -> Result<Event, Mistake> {
        let r = &mut Reader::new(bytes);
        let event = match u8::get(r)? {
            1 => Event::Tap {
                node: Wire::get(r)?,
                at: Wire::get(r)?,
            },
            2 => Event::Long(Wire::get(r)?),
            3 => Event::Drag {
                node: Wire::get(r)?,
                state: Wire::get(r)?,
                by: Wire::get(r)?,
                speed: Wire::get(r)?,
                from: Wire::get(r)?,
            },
            4 => Event::Scrolled {
                node: Wire::get(r)?,
                to: Wire::get(r)?,
            },
            5 => Event::Typed {
                node: Wire::get(r)?,
                run: Wire::get(r)?,
                value: Wire::get(r)?,
            },
            6 => Event::Submit(Wire::get(r)?),
            7 => Event::Focus {
                node: Wire::get(r)?,
                on: Wire::get(r)?,
            },
            8 => Event::Back,
            9 => {
                let at = r.at;
                let window = Window::get(r)?;
                if window.width < 0
                    || window.height < 0
                    || window.unit <= 0.0
                    || window.font_scale <= 0.0
                    || window.short_side < 0
                {
                    return r.wrong(at, "a window without a size");
                }
                Event::Window(window)
            }
            10 => {
                let node = Wire::get(r)?;
                let at = r.at;
                let size = match <[i32; 2]>::get(r)? {
                    [0, 0] => None,
                    [width, height] if width > 0 && height > 0 => Some([width, height]),
                    _ => return r.wrong(at, "a picture without a size"),
                };
                Event::Pictured { node, size }
            }
            11 => Event::Rests {
                node: Wire::get(r)?,
                place: Wire::get(r)?,
            },
            12 => Event::Link {
                node: Wire::get(r)?,
                link: Wire::get(r)?,
            },
            13 => Event::Offer {
                node: Wire::get(r)?,
                which: Wire::get(r)?,
            },
            14 => Event::Backs {
                on: Wire::get(r)?,
                from_right: Wire::get(r)?,
            },
            15 => Event::Arrives(Wire::get(r)?),
            16 => Event::Zoomed {
                node: Wire::get(r)?,
                scale: Limited::get_within(r, 1.0, 100.0)?,
            },
            17 => {
                let node = Wire::get(r)?;
                let mut left = values::Reader::new(r.bytes, r.at);
                let mut read = || Ok((i64::from_le_bytes(left.take()?), left.all(0)?));
                let read: Result<_, usize> = read();
                let wrong = |at| Mistake {
                    at,
                    what: "a value that nobody can read",
                };
                let (function, inputs) = read.map_err(wrong)?;
                r.at = left.at;
                Event::Called {
                    node,
                    function,
                    inputs,
                }
            }
            18 => Event::Passed {
                node: Wire::get(r)?,
                which: Wire::get(r)?,
                past: Wire::get(r)?,
            },
            19 => Event::Slipped {
                node: Wire::get(r)?,
                away: Wire::get(r)?,
            },
            20 => Event::Stands {
                node: Wire::get(r)?,
                place: Wire::get(r)?,
            },
            21 => Event::Selected {
                node: Wire::get(r)?,
                run: Wire::get(r)?,
                from: Limited::get_within(r, 0, super::FAR)?,
                to: Limited::get_within(r, 0, super::FAR)?,
            },
            22 => Event::Touched {
                node: Wire::get(r)?,
                down: Wire::get(r)?,
                at: Wire::get(r)?,
            },
            23 => Event::TappedTwice {
                node: Wire::get(r)?,
                at: Wire::get(r)?,
            },
            24 => {
                let node = Wire::get(r)?;
                let at = r.at;
                let words: String = Wire::get(r)?;
                if words.is_empty() {
                    return r.wrong(at, "dropped text is empty");
                }
                if words.encode_utf16().count() > MOST_DROPPED {
                    return r.wrong(at, "dropped text is too long");
                }
                Event::Dropped { node, words }
            }
            25 => {
                let node = Wire::get(r)?;
                let at = r.at;
                let count = usize::from(u16::get(r)?);
                if count == 0 || count > MOST_STROKE_POINTS {
                    return r.wrong(at, "wrong count of stroke points");
                }
                let mut points = Vec::with_capacity(count);
                for _ in 0..count {
                    points.push(StrokePoint::get(r)?);
                }
                Event::Strokes { node, points }
            }
            26 => {
                let token_at = r.at;
                let token = u32::get(r)?;
                if token == 0 {
                    return r.wrong(token_at, "a capture token can't be 0");
                }
                Event::Captured {
                    token,
                    ok: Wire::get(r)?,
                    text: Wire::get(r)?,
                }
            }
            _ => return r.wrong(0, "an unknown event"),
        };
        r.done()?;
        Ok(event)
    }
}
