//! The bytes of docs/screen.md: every value that crosses, written and read by one description of it.

/// Bytes that break a rule of docs/screen.md, and where.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Mistake {
    pub at: usize,
    pub what: &'static str,
}

pub(super) struct Reader<'a> {
    pub bytes: &'a [u8],
    pub at: usize,
}

impl<'a> Reader<'a> {
    pub fn new(bytes: &'a [u8]) -> Self {
        Reader { bytes, at: 0 }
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
numbers!(u8 u16 u32 i32);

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
}

/// A record whose fields cross in the order they are written here.
macro_rules! records {
    ($($(#[$about:meta])* $name:ident { $($(#[$note:meta])* $field:ident: $type:ty,)* })*) => { $(
        $(#[$about])*
        #[derive(Clone, PartialEq, Debug)]
        pub struct $name { $($(#[$note])* pub $field: $type,)* }

        impl Wire for $name {
            fn put(&self, out: &mut Vec<u8>) {
                $(self.$field.put(out);)*
            }
            fn get(r: &mut Reader) -> Result<Self, Mistake> {
                Ok($name { $($field: Wire::get(r)?,)* })
            }
        }
    )* };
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
    InputKind { Text = 0, Number = 1, Email = 2, Password = 3, Web = 4, Phone = 5, Search = 6, }
    Role {
        None = 0, Button = 1, Switch = 2, Checkbox = 3, Radio = 4, Heading = 5, Image = 6, Link = 7, Slider = 8,
        Tab = 9,
    }
    DragState { Begins = 0, Moves = 1, Ends = 2, TakenAway = 3, }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Color {
    #[default]
    None,
    /// `0xAARRGGBB`
    Is(u32),
    /// A place in the table of colours.
    Named(u32),
}

impl Wire for Color {
    fn put(&self, out: &mut Vec<u8>) {
        let (kind, value) = match *self {
            Color::None => (0u8, 0),
            Color::Is(value) => (1, value),
            Color::Named(place) => (2, place),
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
            2 => Ok(Color::Named(value)),
            _ => r.wrong(at, "an unknown kind of colour"),
        }
    }
}

records! {
    #[derive(Default)]
    Style {
        /// Empty is the phone's own.
        font: String,
        /// Pixels, with the user's font scale.
        size: f32,
        weight: u16,
        slanted: bool,
        /// 0 is the font's own.
        line_height: f32,
        spacing: f32,
        color: Color,
        /// 1 underline, 2 strike through.
        lines: u8,
    }

    Piece {
        text: String,
        style: Style,
    }

    /// While a finger is on it.
    Pressed {
        opacity: f32,
        scale: f32,
        fill: Color,
    }

    /// How a box is drawn. Lengths are pixels.
    Look {
        fill: Color,
        gradient: Color,
        angle: f32,
        /// Top left, top right, bottom right, bottom left.
        corners: [f32; 4],
        border: f32,
        border_color: Color,
        shadow: f32,
        shadow_down: f32,
        shadow_color: Color,
        opacity: f32,
        scale: f32,
        blur: f32,
        cut_off: bool,
        pressed: Option<Pressed>,
    }

    /// For screen readers.
    #[derive(Default)]
    Says {
        role: Role,
        /// 1 can be on, 2 is on, 4 selected, 8 disabled, 16 hidden.
        state: u8,
        label: String,
        value: String,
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
    }

    Shape {
        form: Form,
        fill: Color,
        line: Color,
        width: f32,
        round: bool,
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
            shadow: 0.0,
            shadow_down: 0.0,
            shadow_color: Color::None,
            opacity: 1.0,
            scale: 1.0,
            blur: 0.0,
            cut_off: false,
            pressed: None,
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
    pub pieces: Vec<Piece>,
}

impl Wire for Paragraph {
    fn put(&self, out: &mut Vec<u8>) {
        self.style.put(out);
        self.align.put(out);
        self.lines.put(out);
        put_short(&self.pieces, out);
    }
    fn get(r: &mut Reader) -> Result<Self, Mistake> {
        Ok(Paragraph {
            style: Wire::get(r)?,
            align: Wire::get(r)?,
            lines: Wire::get(r)?,
            pieces: get_short(r)?,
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
}

impl Wire for Form {
    fn put(&self, out: &mut Vec<u8>) {
        match self {
            Form::Line(line) => (1u8.put(out), line.put(out)),
            Form::Rectangle(rectangle) => (2u8.put(out), rectangle.put(out)),
            Form::Circle(circle) => (3u8.put(out), circle.put(out)),
            Form::Path(steps) => (4u8.put(out), steps.put(out)),
        };
    }
    fn get(r: &mut Reader) -> Result<Self, Mistake> {
        let at = r.at;
        Ok(match u8::get(r)? {
            1 => Form::Line(Wire::get(r)?),
            2 => Form::Rectangle(Wire::get(r)?),
            3 => Form::Circle(Wire::get(r)?),
            4 => Form::Path(Wire::get(r)?),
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
            Motion::Time { ms, curve } => (1u8.put(out), ms.put(out), curve.put(out)),
            Motion::Spring { stiffness, damping } => {
                (2u8.put(out), stiffness.put(out), damping.put(out))
            }
        };
    }
    fn get(r: &mut Reader) -> Result<Self, Mistake> {
        let at = r.at;
        Ok(match u8::get(r)? {
            1 => Motion::Time {
                ms: Wire::get(r)?,
                curve: Wire::get(r)?,
            },
            2 => Motion::Spring {
                stiffness: Wire::get(r)?,
                damping: Wire::get(r)?,
            },
            _ => return r.wrong(at, "an unknown kind of motion"),
        })
    }
}

/// What the user or the phone did: one block of `deliver`.
#[derive(Clone, PartialEq, Debug)]
pub enum Event {
    Tap(u32),
    Long(u32),
    /// How far since it began, and the speed in pixels a second.
    Drag {
        node: u32,
        state: DragState,
        by: [f32; 2],
        speed: [f32; 2],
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
}

impl Event {
    pub fn read(bytes: &[u8]) -> Result<Event, Mistake> {
        let r = &mut Reader::new(bytes);
        let event = match u8::get(r)? {
            1 => Event::Tap(Wire::get(r)?),
            2 => Event::Long(Wire::get(r)?),
            3 => Event::Drag {
                node: Wire::get(r)?,
                state: Wire::get(r)?,
                by: Wire::get(r)?,
                speed: Wire::get(r)?,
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
            _ => return r.wrong(0, "an unknown event"),
        };
        r.done()?;
        Ok(event)
    }
}
