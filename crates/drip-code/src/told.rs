//! What the engine understands when a script tells it something: a button, a look, `go`. Each has a name, and each of its inputs a number.
//! The compiler writes these numbers into [`Tell`](crate::Tell), and the engine reads them.
//!
//! A number never means anything else later, and a new input gets a new one. An input that isn't told is 0, `false`, an empty text or
//! nothing, and has to mean the same as before there was such an input. So an app only needs a newer engine when it uses something new.

use crate::{Given, Module, To, Type};

/// What an input is.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Int,
    Num,
    Bool,
    Text,
    /// A `[num]` that the engine reads. The interpreter gives it the numbers and doesn't keep the list.
    Nums,
    /// Which case of an `enum` with so many.
    Case(u8),
    /// When a look counts: a bit for each of [`WHENS`].
    Whens,
    /// A function, a list or a record. The engine keeps it and doesn't look inside.
    Kept,
    /// The start that calls a function: [`Given::Start`](crate::Given::Start).
    Start,
    /// Any of these, or nothing.
    Any,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Input {
    pub at: u16,
    /// As the view in the file of the language calls it. One that takes more places has the others right after it.
    pub name: &'static str,
    pub kind: Kind,
}

/// Something that the engine can be told.
#[derive(Clone, Copy, Debug)]
pub struct Thing {
    pub name: &'static str,
    pub inputs: &'static [Input],
    /// It takes the fields of a look too.
    pub dressed: bool,
    /// From this number on, it takes as many as there are.
    pub more: Option<u16>,
}

/// Which call in the source told a part. It has the same number in every version.
pub const SITE: u16 = 0;
/// The number of the look that a part names, or -1.
pub const NAMED: u16 = 1;

/// Where the fields of a look begin. Each has room for [`SLOTS`].
pub const LOOKS: u16 = 256;
pub const SLOTS: u16 = 8;
/// Where the values of a native view begin: for each its value, the start that calls it when it's a function, and what is
/// [private](crate::needs::marks) in what that gets.
pub const VALUES: u16 = 1024;
pub const EACH_VALUE: u16 = 3;

macro_rules! first {
    () => {
        None
    };
    ($one:literal) => {
        Some($one)
    };
}

macro_rules! things {
    ($($(#[$doc:meta])* $thing:ident $name:literal $(dressed $dressed:literal)? $(from $more:literal)? {
        $($(#[$about:meta])* $input:ident $at:literal, $called:literal $kind:ident $(($cases:literal))?;)*
    })*) => {
        $($(#[$doc])* pub mod $thing {
            $($(#[$about])* pub const $input: u16 = $at;)*
        })*
        /// Everything that the engine understands besides what [a plugin](crate::needs::is_for_a_plugin) hears.
        pub const THINGS: &[Thing] = &[$(Thing {
            name: $name,
            inputs: &[$(Input { at: $at, name: $called, kind: Kind::$kind $(($cases))? },)*],
            dressed: false $(|| $dressed)?,
            more: first!($($more)?),
        },)*];
    };
}

things! {
    // Parts that hold others, up to their `end`.
    end "draw.end" {}
    boxed "draw.box" dressed true { SITE 0, "site" Int; NAMED 1, "look" Int; }
    column "draw.column" dressed true { SITE 0, "site" Int; NAMED 1, "look" Int; }
    row "draw.row" dressed true { SITE 0, "site" Int; NAMED 1, "look" Int; }
    stack "draw.stack" dressed true { SITE 0, "site" Int; NAMED 1, "look" Int; }
    card "draw.card" dressed true { SITE 0, "site" Int; NAMED 1, "look" Int; }
    paragraph "draw.paragraph" dressed true {
        SITE 0, "site" Int; NAMED 1, "look" Int;
        /// Whether any piece is an `icon` or `image`, for `has paragraph.pictures`.
        PICTURES 2, "" Bool;
        SELECTABLE 3, "selectable" Bool;
    }
    scroll "draw.scroll" dressed true {
        SITE 0, "site" Int; NAMED 1, "look" Int;
        ACROSS 2, "across" Bool;
        /// What something follows it by.
        NUMBER 3, "scroll" Int;
        CLIP_CROSS 4, "clip_cross" Bool;
        /// Whether Android's scroll bar is shown.
        BARS 5, "bars" Bool;
    }
    grid "draw.grid" dressed true { SITE 0, "site" Int; NAMED 1, "look" Int; COLUMNS 2, "columns" Int; }
    /// The box around a view that has a look.
    around "draw.dressed" dressed true {
        SITE 0, "site" Int; NAMED 1, "look" Int;
        /// The number of the name of that view.
        PART 2, "part" Int;
    }
    themed "draw.themed" dressed true { SITE 0, "site" Int; NAMED 1, "look" Int; THEME 2, "theme" Text; }
    above "draw.above" dressed true {
        SITE 0, "site" Int; NAMED 1, "look" Int;
        CLOSE 2, "close" Kept; BESIDE 3, "beside" Bool; SHADE 4, "shade" Num;
        EDGE 5, "edge" Num; OFFSET 6, "offset" Num;
    }
    pages "draw.pages" dressed true {
        SITE 0, "site" Int; NAMED 1, "look" Int;
        AT 2, "at" Int; SET 3, "set" Kept; TICK 4, "tick" Bool;
        /// Whether there is one, and then as in a look.
        SETTLE 5, "settle" Bool; SETTLE_CASE 6, "" Case(2); SETTLE_TIME 7, "" Int; STIFFNESS 8, "" Num; DAMPING 9, "" Num;
        /// What something follows it by.
        NUMBER 10, "scroll" Int;
    }
    zooms "draw.zooms" dressed true {
        SITE 0, "site" Int; NAMED 1, "look" Int; MOST 2, "most" Num;
        AT 3, "at" Num; SET 4, "set" Kept;
    }
    arranged "draw.arranged" dressed true {
        SITE 0, "site" Int; NAMED 1, "look" Int;
        ACROSS 2, "across" Kept; DOWN 3, "down" Kept; START 4, "" Start;
    }
    labels "draw.labels" dressed true { SITE 0, "site" Int; NAMED 1, "look" Int; AT 2, "at" Kept; START 3, "" Start; }
    /// A native view that holds others.
    holder "draw.holder" dressed true from 1024 { SITE 0, "site" Int; NAMED 1, "look" Int; CLASS 2, "class" Text; }

    // Parts that hold nothing.
    text "draw.text" dressed true {
        SITE 0, "site" Int; NAMED 1, "look" Int;
        VALUE 2, "value" Text; BOLD 3, "bold" Bool; SELECTABLE 4, "selectable" Bool;
    }
    link "draw.link" dressed true { SITE 0, "site" Int; NAMED 1, "look" Int; LABEL 2, "label" Text; RUN 3, "run" Kept; }
    counting "draw.counting" dressed true {
        SITE 0, "site" Int; NAMED 1, "look" Int;
        VALUE 2, "value" Num; STYLE 3, "style" Case(2);
        /// Each of these two has before it whether it's there.
        DIGITS 4, "digits" Bool; HOW_MANY 5, "" Int; FROM 6, "from" Bool; BEGINS 7, "" Num;
        BOLD 8, "bold" Bool;
        /// What `counting_words` gives.
        WORDS 9, "" Text;
    }
    space "draw.space" dressed true { SITE 0, "site" Int; NAMED 1, "look" Int; SIZE 2, "size" Num; }
    button "draw.button" dressed true {
        SITE 0, "site" Int; NAMED 1, "look" Int;
        LABEL 2, "label" Text; DISABLED 3, "disabled" Bool; ABOUT 4, "about" Text; RUN 5, "run" Kept;
    }
    input "draw.input" dressed true {
        SITE 0, "site" Int; NAMED 1, "look" Int;
        VALUE 2, "value" Text; KEYBOARD 3, "keyboard" Case(5); HINT 4, "hint" Text; SECRET 5, "secret" Bool;
        PURPOSE 6, "purpose" Case(5); MOST 7, "most" Int; CORRECTS 8, "corrects" Bool; CAPITALS 9, "capitals" Bool;
        ENTER 10, "enter" Case(6); DISABLED 11, "disabled" Bool; AUTOFOCUS 12, "autofocus" Bool; ABOUT 13, "about" Text;
        /// Only the ones that the app gave.
        SUBMIT 14, "submit" Kept; LEAVE 15, "leave" Kept; FOCUS 16, "focus" Kept;
        SET 17, "set" Kept;
        /// Whether `selection` was given, then its `from` and `to`.
        HAS_SELECTION 18, "selection" Bool; FROM 19, "" Int; TO 20, "" Int;
        SELECT 21, "select" Kept; SELECT_START 22, "" Start;
    }
    icon "draw.icon" dressed true { SITE 0, "site" Int; NAMED 1, "look" Int; NAME 2, "name" Text; ABOUT 3, "about" Text; }
    image "draw.image" dressed true {
        SITE 0, "site" Int; NAMED 1, "look" Int;
        FROM 2, "from" Text; ABOUT 3, "about" Text; FIT 4, "fit" Case(3);
    }
    canvas "draw.canvas" dressed true {
        SITE 0, "site" Int; NAMED 1, "look" Int;
        ABOUT 2, "about" Text; DRAW 3, "draw" Kept; START 4, "" Start;
    }
    phone "draw.phone" dressed true from 1024 { SITE 0, "site" Int; NAMED 1, "look" Int; CLASS 2, "class" Text; }
    list "draw.list" dressed true {
        SITE 0, "site" Int; NAMED 1, "look" Int;
        ITEMS 2, "items" Kept; ROW 3, "row" Kept; START 4, "" Start;
        /// What something follows it by.
        NUMBER 5, "scroll" Int;
        /// Which rows stay at the top.
        STAYS 6, "stays" Nums;
        /// Which slot of an item has the key for `scroll.show`: -1 is the item itself, and -2 none.
        KEY 7, "" Int;
        /// Whether Android's scroll bar is shown.
        BARS 8, "bars" Bool;
    }

    // What a view says about the part around it.
    tap "draw.tap" { SITE 0, "site" Int; NAMED 1, "look" Int; RUN 2, "run" Kept; }
    tap_at "draw.tap_at" { SITE 0, "site" Int; NAMED 1, "look" Int; RUN 2, "run" Kept; START 3, "" Start; }
    hold "draw.hold" { SITE 0, "site" Int; NAMED 1, "look" Int; RUN 2, "run" Kept; }
    swipe "draw.swipe" { SITE 0, "site" Int; NAMED 1, "look" Int; CLOSE 2, "close" Kept; }
    action "draw.action" { SITE 0, "site" Int; NAMED 1, "look" Int; NAME 2, "name" Text; RUN 3, "run" Kept; }
    tip "draw.tip" { SITE 0, "site" Int; NAMED 1, "look" Int; ABOUT 2, "about" Text; }
    says "draw.says" {
        SITE 0, "site" Int; NAMED 1, "look" Int;
        ROLE 2, "role" Case(11); LABEL 3, "label" Text; VALUE 4, "value" Text;
        ON 5, "on" Bool; DISABLED 6, "disabled" Bool; LIVE 7, "live" Bool;
    }
    /// A look for it.
    wears "draw.wears" dressed true { SITE 0, "site" Int; WHEN 1, "" Whens; }
    drag "draw.drag" {
        SITE 0, "site" Int; NUMBER 1, "" Int; WAY 2, "way" Case(3); REST 3, "rest" Nums;
        PLACED 4, "place" Bool; PLACE 5, "" Num; TICK 6, "tick" Bool;
        SETTLE 7, "settle" Bool; SETTLE_CASE 8, "" Case(2); SETTLE_TIME 9, "" Int; STIFFNESS 10, "" Num; DAMPING 11, "" Num;
        STOPS 12, "stops" Nums;
    }
    slip "draw.slip" { SITE 0, "site" Int; NUMBER 1, "" Int; HEIGHT 2, "height" Num; FIRST 3, "first" Bool; STAY 4, "stay" Bool; }

    // Loops, and what a view does.
    each "draw.loop" { SITE 0, "site" Int; }
    /// The values of its key.
    item "draw.item" from 0 {}
    /// Something private is on the screen.
    private "draw.private" {}
    on_open "on.open" { SITE 0, "site" Int; START 1, "" Start; RUN 2, "" Kept; PRIVATE 3, "" Text; }
    on_back "on.back" { SITE 0, "site" Int; START 1, "" Start; RUN 2, "" Kept; PRIVATE 3, "" Text; }
    on_every "on.every" { SITE 0, "site" Int; START 1, "" Start; RUN 2, "" Kept; PRIVATE 3, "" Text; TIME 4, "" Int; }
    on_change "on.change" {
        SITE 0, "site" Int; START 1, "" Start; RUN 2, "" Kept; PRIVATE 3, "" Text;
        /// How often the value was another one.
        TIMES 4, "" Int;
        AFTER 5, "" Int;
    }
    on_sent "on.sent" { SITE 0, "site" Int; START 1, "" Start; RUN 2, "" Kept; PRIVATE 3, "" Text; EVENT 4, "" Text; }
    on_drag "on.drag" {
        SITE 0, "site" Int; START 1, "" Start; RUN 2, "" Kept; PRIVATE 3, "" Text;
        NUMBER 4, "" Int;
        /// 0 it begins, 1 it moves, 2 it ends, 3 the part has come to rest.
        WHICH 5, "" Case(4);
    }
    on_past "on.past" {
        SITE 0, "site" Int; START 1, "" Start; RUN 2, "" Kept; PRIVATE 3, "" Text;
        NUMBER 4, "" Int; AT 5, "" Num;
    }
    on_turned "on.turned" { SITE 0, "site" Int; START 1, "" Start; RUN 2, "" Kept; PRIVATE 3, "" Text; NUMBER 4, "" Int; }
    on_first "on.first" { SITE 0, "site" Int; START 1, "" Start; RUN 2, "" Kept; PRIVATE 3, "" Text; NUMBER 4, "" Int; }
    kept_begin "kept.begin" { NUMBER 0, "" Int; INPUTS 1, "" Bool; }
    kept_end "kept.end" {}
    kept_used "kept.used" { NUMBER 0, "" Int; }

    // What a function of a part gives.
    placed "draw.placed" { PLACED 0, "" Kept; }
    shapes "draw.shapes" { FIGURES 0, "" Kept; }
    anchors "draw.anchors" { ANCHORS 0, "" Kept; }

    // Looks and themes.
    look "look" { THEME 0, "" Int; NUMBER 1, "" Int; }
    look_set "look.set" dressed true { WHEN 0, "" Whens; }
    theme "theme" { NUMBER 0, "" Int; FROM 1, "" Int; }
    theme_color "theme.color" { NAME 0, "" Int; VALUE 1, "" Int; DARK 2, "" Bool; }
    theme_space "theme.space" { NAME 0, "" Int; VALUE 1, "" Num; }
    theme_corner "theme.corner" { NAME 0, "" Int; VALUE 1, "" Num; }
    theme_font "theme.font" {
        NAME 0, "" Int;
        /// The slots of a font, as in a look.
        FONT 1, "" Text; SIZE 2, "" Num; BOLD 3, "" Bool; WEIGHT 4, "" Int; LINE_HEIGHT 5, "" Num; SPACING 6, "" Num; SLANTED 7, "" Bool;
    }
    theme_view "theme.view" { VIEW 0, "" Text; OWN 1, "" Text; }
    theme_use "theme.use" { THEME 0, "" Text; }
    shader "shader.def" { NUMBER 0, "" Int; SOURCE 1, "" Text; }
    /// An event of a plugin that moves something.
    event "event.def" { NUMBER 0, "" Int; NAME 1, "" Text; }

    // Screens.
    go "screen.go" { SCREEN 0, "" Kept; }
    open "screen.open" { SCREEN 0, "" Kept; }
    ask "screen.ask" { SCREEN 0, "" Kept; }
    back "screen.back" { ANSWER 0, "" Kept; }
    over "screen.over" {}
    toast "screen.toast" { SCREEN 0, "" Kept; }
    still "screen.still" { SCREEN 0, "" Kept; WIDTH 1, "" Num; HEIGHT 2, "" Num; DARK 3, "" Bool; }
    scroll_show "scroll.show" { NUMBER 0, "" Int; KEY 1, "" Any; AT 2, "" Case(3); PRIVATE 3, "" Bool; INSET 4, "inset" Num; }
    slip_show "slip.show" { NUMBER 0, "" Int; }
    display "display.size" { SIZE 0, "" Case(4); }

    // The rest.
    close "close" { HANDLE 0, "" Int; }
    unlock "lock.give" { NAME 0, "" Text; }
    always_begins "always.begins" { RUN 0, "" Kept; }
    always_ends "always.ends" {}
    log "log" { TEXT 0, "" Text; }
    span_begins "span.begins" { TEXT 0, "" Text; }
    span_ends "span.ends" {}
    /// The word that an app made, its own name, and the start that runs it.
    word "word" { WORD 0, "" Text; NAME 1, "" Text; START 2, "" Start; }
    word_field "word.field" { NAME 0, "" Text; VALUE 1, "" Any; }
    /// A `canvas` uses `joined` paths.
    joined "draw.joined" {}
    /// Captures a marked part on screen as a `Still`.
    capture "screen.capture" { MARK 0, "" Text; }
    /// Measures a text with a look of `text` and a width.
    measure "text.measure" dressed true { NAMED 1, "look" Int; VALUE 2, "value" Text; WIDTH 3, "width" Num; }
    touch "draw.touch" { SITE 0, "site" Int; NAMED 1, "look" Int; DOWN 2, "down" Kept; UP 3, "up" Kept; START 4, "" Start; }
    tap_twice "draw.tap_twice" { SITE 0, "site" Int; NAMED 1, "look" Int; ABOUT 2, "about" Text; RUN 3, "run" Kept; START 4, "" Start; }
    carry "draw.carry" { SITE 0, "site" Int; NAMED 1, "look" Int; WORDS 2, "words" Text; }
    takes "draw.takes" { SITE 0, "site" Int; NAMED 1, "look" Int; RUN 2, "run" Kept; START 3, "" Start; }
    strokes "draw.strokes" { SITE 0, "site" Int; NAMED 1, "look" Int; RUN 2, "run" Kept; START 3, "" Start; }
    edges "window.edges" {}
    behind_bars "draw.behind_bars" dressed true { SITE 0, "site" Int; NAMED 1, "look" Int; }
    in_sight "draw.in_sight" { SITE 0, "site" Int; NAMED 1, "look" Int; }
    sized "draw.sized" dressed true { SITE 0, "site" Int; NAMED 1, "look" Int; BODY 2, "body" Kept; START 3, "" Start; }
    clipped "draw.clipped" {
        SITE 0, "site" Int;
        NAMED 1, "look" Int;
        BY 2, "by" Kept;
        TO 3, "to" Kept;
        AT_CASE 4, "at" Case(2);
        AT_NUM 5, "" Num;
        AT_TRACK 6, "" Nums;
        START 7, "" Start;
    }
    outline "draw.outline" { STEPS 0, "" Any; }
}

/// When a part of a look counts, by the number of its bit.
pub const WHENS: [&str; 7] = [
    "pressed",
    "focused",
    "selected",
    "disabled",
    "dark",
    "wide",
    "less_motion",
];

/// What each field of a look is, in slots.
pub mod slots {
    use super::Kind::{self, *};

    pub const NUM: &[Kind] = &[Num];
    pub const INT: &[Kind] = &[Int];
    pub const BOOL: &[Kind] = &[Bool];
    /// Which case, and its number.
    pub const SIZE: &[Kind] = &[Case(5), Num];
    pub const SHADOW: &[Kind] = &[Case(2), Num];
    pub const ALIGN: &[Kind] = &[Case(5)];
    pub const MOTION: &[Kind] = &[Case(4)];
    /// A number, or [a track](super::track) that it goes along.
    pub const MOVING: &[Kind] = &[Case(2), Num, Nums];
    /// A time in milliseconds, or how stiff a spring is and how it's damped.
    pub const TRANSITION: &[Kind] = &[Case(2), Int, Num, Num];
    /// Name, size, whether it's bold, weight, line height, letter spacing, and whether it's slanted.
    pub const FONT: &[Kind] = &[Text, Num, Bool, Int, Num, Num, Bool];
    /// A colour, [a shader](super::uniform), and which case of `Brush`, when only the script knows.
    pub const FILL: &[Kind] = &[Int, Nums, Case(5)];
    pub const KEY: &[Kind] = &[Any];
    pub const NUMS: &[Kind] = &[Nums];
}

/// A track is a `[num]`: what it goes along, the number of that, another number to begin again, and 1 when it repeats. Then places and values
/// in turns. `language.drip` writes it.
pub mod track {
    pub const TIME: i64 = 0;
    /// A list or a scroll.
    pub const LIST: i64 = 1;
    /// A drag, in its own way.
    pub const FINGER: i64 = 2;
    pub const FINGER_ACROSS: i64 = 3;
    pub const FINGER_DOWN: i64 = 4;
    /// What goes along with the scrolls around it.
    pub const SLIP: i64 = 5;
    /// An event of a plugin, by its [number](super::event) in this module.
    pub const EVENT: i64 = 6;
}

/// A shader is a `[num]`: its number, and the colour for a phone without shaders. Then each input as one of these and its value. A colour is two
/// numbers, how often [`PART`] is in it and the rest, because one with a name and an opacity is larger than a `num` can hold exactly.
pub mod uniform {
    pub const PART: i64 = 4096;
    pub const FLOAT: i64 = 0;
    pub const INT: i64 = 1;
    pub const COLOR: i64 = 2;
    /// How many numbers its [track](super::track) has, and then these.
    pub const TRACK: i64 = 3;
}

/// An effect list is a flat `[num]` written by `effects_nums` in `language.drip`.
pub mod effect {
    pub const BLUR: i64 = 0;
    pub const COLORS: i64 = 1;
    pub const SHADER: i64 = 2;
    pub const STATIC: i64 = 0;
    pub const TRACK: i64 = 1;
    pub const MOST: usize = 8;
}

/// A field of a look. Its inputs are at [`LOOKS`] + [`SLOTS`] times its number.
#[derive(Clone, Copy, Debug)]
pub struct Field {
    pub id: u16,
    pub name: &'static str,
    pub slots: &'static [Kind],
}

macro_rules! fields {
    ($($field:ident $id:literal $name:literal $slots:ident;)*) => {
        /// The numbers of the fields.
        pub mod field {
            $(pub const $field: u16 = $id;)*
        }
        /// Each at the place of its number.
        pub const FIELDS: [Field; 0 $(+ { let _ = $id; 1 })*] = [
            $(Field { id: $id, name: $name, slots: slots::$slots },)*
        ];
    };
}

fields! {
    PAD 0 "pad" NUM;
    PAD_X 1 "pad_x" NUM;
    PAD_Y 2 "pad_y" NUM;
    PAD_START 3 "pad_start" NUM;
    PAD_END 4 "pad_end" NUM;
    PAD_TOP 5 "pad_top" NUM;
    PAD_BOTTOM 6 "pad_bottom" NUM;
    GAP 7 "gap" NUM;
    WIDTH 8 "width" SIZE;
    HEIGHT 9 "height" SIZE;
    ALIGN 10 "align" ALIGN;
    JUSTIFY 11 "justify" ALIGN;
    FILL 12 "fill" FILL;
    GRADIENT 13 "gradient" INT;
    GRADIENT_ANGLE 14 "gradient_angle" NUM;
    OPACITY 15 "opacity" MOVING;
    BLUR 16 "blur" NUM;
    CORNERS 17 "corners" NUM;
    CORNERS_TOP 18 "corners_top" NUM;
    CORNERS_BOTTOM 19 "corners_bottom" NUM;
    CORNERS_START 20 "corners_start" NUM;
    CORNERS_END 21 "corners_end" NUM;
    CORNERS_TOP_START 22 "corners_top_start" NUM;
    CORNERS_TOP_END 23 "corners_top_end" NUM;
    CORNERS_BOTTOM_START 24 "corners_bottom_start" NUM;
    CORNERS_BOTTOM_END 25 "corners_bottom_end" NUM;
    BORDER 26 "border" NUM;
    BORDER_DASH 27 "border_dash" NUM;
    SHADOW 28 "shadow" SHADOW;
    CLIP 29 "clip" BOOL;
    INK 30 "ink" INT;
    FONT 31 "font" FONT;
    TEXT_ALIGN 32 "text_align" ALIGN;
    LINES 33 "lines" INT;
    ENTER 34 "enter" MOTION;
    EXIT 35 "exit" MOTION;
    TRANSITION 36 "transition" TRANSITION;
    SCALE 37 "scale" MOVING;
    MOVE_X 38 "move_x" MOVING;
    MOVE_Y 39 "move_y" MOVING;
    ROTATE 40 "rotate" MOVING;
    LEAST_WIDTH 41 "least_width" NUM;
    LEAST_HEIGHT 42 "least_height" NUM;
    MOST_WIDTH 43 "most_width" NUM;
    MOST_HEIGHT 44 "most_height" NUM;
    // What a call says besides its look.
    SHARED 45 "shared" KEY;
    MARK 46 "mark" KEY;
    SLANTED 47 "slanted" BOOL;
    UNDERLINE 48 "underline" BOOL;
    STRIKE 49 "strike" BOOL;
    EVEN_DIGITS 50 "even_digits" BOOL;
    SHRINK_TO 51 "shrink_to" NUM;
    EFFECTS 52 "effects" NUMS;
    CUT_TOP 53 "cut_top" MOVING;
    CUT_BOTTOM 54 "cut_bottom" MOVING;
    ABOVE_FLIGHTS 55 "above_flights" BOOL;
}

/// Whether it's a field of `Look`, and not what a call says besides. New ones go to the end, so they stand behind those.
pub const fn is_look(field: u16) -> bool {
    (field as usize) < FIELDS.len()
        && field != field::SHARED
        && field != field::MARK
        && field != field::ABOVE_FLIGHTS
}

/// The slots of [`field::FILL`].
pub const FILL_COLOR: u16 = 0;
pub const FILL_SHADER: u16 = 1;
pub const FILL_CASE: u16 = 2;

/// Where this slot of a field is.
pub const fn slot(field: u16, slot: u16) -> u16 {
    LOOKS + field * SLOTS + slot
}

/// The field and the slot that an input is, when it's one of a look.
pub fn look_of(at: u16) -> Option<(&'static Field, u16)> {
    let at = at.checked_sub(LOOKS)?;
    Some((FIELDS.get(usize::from(at / SLOTS))?, at % SLOTS))
}

pub fn field_named(name: &str) -> Option<&'static Field> {
    FIELDS.iter().find(|it| it.name == name)
}

pub fn when(name: &str) -> Option<usize> {
    WHENS.iter().position(|it| *it == name)
}

pub fn thing(name: &str) -> Option<&'static Thing> {
    THINGS.iter().find(|it| it.name == name)
}

impl Thing {
    /// What the input with this number is. Nothing when there is none.
    pub fn kind(&self, at: u16) -> Option<Kind> {
        if let Ok(own) = self.inputs.binary_search_by_key(&at, |it| it.at) {
            return Some(self.inputs[own].kind);
        }
        let look = look_of(at).filter(|_| self.dressed);
        let look = look.and_then(|(field, slot)| field.slots.get(usize::from(slot)));
        look.copied()
            .or(self.more.filter(|&from| at >= from).map(|_| Kind::Any))
    }

    /// Where the input of a view with this name is.
    pub fn input(&self, name: &str) -> Option<u16> {
        self.inputs
            .iter()
            .find(|it| it.name == name)
            .map(|it| it.at)
    }

    /// Whether 0 there says no more than leaving it out. Of a field of a look one slot has to be there, or it isn't set. So this needs the
    /// number of the input that was told before it.
    pub fn may_leave_out(&self, at: u16, before: Option<u16>) -> bool {
        if self.name == "draw.scroll" && at == scroll::CLIP_CROSS {
            return false;
        }
        match look_of(at).filter(|_| self.dressed) {
            Some((field, _)) => {
                if field.id == field::ABOVE_FLIGHTS {
                    return true;
                }
                let set = before.and_then(look_of);
                set.is_some_and(|it| it.0.id == field.id) && self.kind(at) != Some(Kind::Any)
            }
            None => (self.inputs.iter()).any(|it| it.at == at && it.kind != Kind::Any),
        }
    }
}

/// The first value that a module tells the engine as something else than the engine reads there. Only a mistake in the compiler does that,
/// and it says nothing about what an engine [can do](crate::can::Can).
pub fn misfit(module: &Module) -> Option<String> {
    let told = module.tells.iter().filter_map(|tell| match tell.to {
        To::Effect(at) => Some((thing(&module.effects.get(at as usize)?.name)?, tell)),
        To::Start(_) => None,
    });
    let mut inputs = told.flat_map(|(thing, tell)| tell.inputs.iter().map(move |it| (thing, it)));
    let wrong =
        inputs.find(|(thing, it)| thing.kind(it.at).is_none_or(|kind| !kind.fits(module, it)));
    wrong.map(|(thing, it)| format!("input {} of {}", it.at, thing.name))
}

/// Whether the engine reads the numbers of this input, which is told to an effect with this name.
pub fn reads_nums(name: &str, types: &[Type], input: &crate::Input) -> bool {
    is_nums(types, input.ty) && thing(name).and_then(|it| it.kind(input.at)) == Some(Kind::Nums)
}

fn is_nums(types: &[Type], ty: u16) -> bool {
    let of = match types.get(usize::from(ty)) {
        Some(Type::List(of)) => types.get(usize::from(*of)),
        _ => None,
    };
    of == Some(&Type::Num)
}

impl Kind {
    fn fits(self, module: &Module, input: &crate::Input) -> bool {
        let ty = module.types.get(usize::from(input.ty));
        if self == Kind::Nums {
            return is_nums(&module.types, input.ty);
        }
        let plain = match self {
            Kind::Any => return true,
            Kind::Start => return matches!(input.given, Some(Given::Start(_))),
            Kind::Nums | Kind::Kept => {
                return !matches!(
                    ty,
                    None | Some(Type::Int | Type::Num | Type::Bool | Type::Text)
                );
            }
            Kind::Int | Kind::Case(_) | Kind::Whens => Type::Int,
            Kind::Num => Type::Num,
            Kind::Bool => Type::Bool,
            Kind::Text => Type::Text,
        };
        ty == Some(&plain) && !matches!(input.given, Some(Given::Start(_)))
    }
}

const _: () = {
    let mut at = 0;
    while at < FIELDS.len() {
        assert!(FIELDS[at].id as usize == at);
        assert!(FIELDS[at].slots.len() <= SLOTS as usize);
        at += 1;
    }
    assert!(LOOKS as usize + FIELDS.len() * SLOTS as usize <= VALUES as usize);
};

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn each_thing_and_input_is_there_once() {
        let names: HashSet<&str> = THINGS.iter().map(|it| it.name).collect();
        assert_eq!(names.len(), THINGS.len());
        for thing in THINGS {
            let in_order = thing.inputs.windows(2).all(|two| two[0].at < two[1].at);
            assert!(in_order, "{}", thing.name);
            assert!(
                thing.inputs.iter().all(|it| it.at < LOOKS),
                "{}",
                thing.name
            );
        }
    }

    #[test]
    fn finds_what_an_input_is() {
        let button = thing("draw.button").unwrap();
        assert_eq!(button.kind(button::DISABLED), Some(Kind::Bool));
        assert_eq!(button.input("run"), Some(button::RUN));
        assert_eq!(button.kind(6), None);
        assert_eq!(button.kind(slot(field::WIDTH, 1)), Some(Kind::Num));
        assert_eq!(button.kind(slot(field::WIDTH, 2)), None);
        assert_eq!(button.kind(VALUES), None);
        assert_eq!(
            thing("draw.phone").unwrap().kind(VALUES + 7),
            Some(Kind::Any)
        );
        assert_eq!(thing("draw.tap").unwrap().kind(slot(field::PAD, 0)), None);
        assert_eq!(look_of(slot(field::FONT, 6)).unwrap().0.name, "font");
        assert_eq!(look_of(255).map(|it| it.1), None);
    }

    #[test]
    fn a_zero_is_left_out_when_that_says_the_same() {
        let button = thing("draw.button").unwrap();
        assert!(button.may_leave_out(button::DISABLED, None));
        // Without any of its slots, a field isn't set.
        let width = [0, 1].map(|at| slot(field::WIDTH, at));
        assert!(!button.may_leave_out(width[0], Some(button::RUN)));
        assert!(!button.may_leave_out(width[1], Some(slot(field::PAD, 0))));
        assert!(button.may_leave_out(width[1], Some(width[0])));
        // Whatever these are, the engine has to hear of it.
        assert!(!button.may_leave_out(slot(field::MARK, 0), None));
        assert!(button.may_leave_out(slot(field::ABOVE_FLIGHTS, 0), None));
        assert!(!is_look(field::ABOVE_FLIGHTS));
        let phone = thing("draw.phone").unwrap();
        assert!(!phone.may_leave_out(VALUES, Some(phone::CLASS)));
        assert!(!thing("draw.item").unwrap().may_leave_out(0, None));
        let scroll = thing("draw.scroll").unwrap();
        assert!(!scroll.may_leave_out(scroll::CLIP_CROSS, Some(scroll::NUMBER)));
        assert!(scroll.may_leave_out(scroll::BARS, Some(scroll::NUMBER)));
        assert_eq!(scroll.kind(scroll::BARS), Some(Kind::Bool));
        let list = thing("draw.list").unwrap();
        assert_eq!(list.kind(list::BARS), Some(Kind::Bool));
    }
}
