//! What the interpreter and the engine ask of each other for screens, besides [`border`](crate::border). `docs/views.md` says what
//! it is for.

use crate::border::{Cell, Value};
use crate::host::Host;

/// A value that the engine keeps, and gives back as it is. `ty` is the number of its type in every version.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Held {
    pub ty: u16,
    pub value: u64,
}

/// An input of an effect that [tells](crate::Effect::tells).
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Told<'a> {
    /// An `Opt` without a value.
    Nil,
    Int(i64),
    Num(f64),
    Bool(bool),
    Text(&'a str),
    /// Anything else. When a start has the name of the effect, all inputs come like this, because they are for that start.
    Held(Held),
}

/// Stands for which scope of this kind is open right inside `parent`. No state has such a number.
pub fn open_in(parent: u64, kind: u32) -> Cell {
    Cell::State {
        scope: parent,
        value: u32::MAX - kind,
    }
}

/// What an engine hears in the middle of a run. One without screens leaves all of it out.
pub trait Hears {
    /// Whether it wants [`reads`](Self::reads). Without it, a run does nothing for them.
    const READS: bool = false;
    /// Comes before a read of a cell. Row 0 of a column, which is no record, stands for all of its rows.
    fn reads(&mut self, _: Cell) {}
    /// So many reads of one column at once. A row can be there twice.
    fn reads_rows(&mut self, column: u32, _count: usize, rows: impl Iterator<Item = u32>) {
        rows.for_each(|row| self.reads(Cell::Field { column, row }));
    }
    /// Comes after [`Engine::changes`](crate::border::Engine::changes), when the cell gets something else than it had. A list or a map that
    /// changed is another one.
    fn differs(&mut self, _: Cell) {}
    /// The task asks for an effect that tells. The run goes on right after it.
    fn tells(&mut self, _effect: u32, _inputs: &mut dyn Iterator<Item = Told<'_>>) {}
    /// The same for one that is a plugin's work, which [`is_for_a_plugin`](crate::needs::is_for_a_plugin) says. It gets copies, because
    /// the script goes on with its records. `scope` is the one that told it: that of the last function which is inside of one, or the app.
    fn tells_plugin(&mut self, _effect: u32, _scope: u64, _inputs: Vec<Value>) {}
    /// The clock and the random numbers for a [`Op::Now`](crate::Op::Now). Without one, the clock is 0 and each number the least one.
    fn host(&mut self) -> Option<&mut Host> {
        None
    }
    /// Every value that it still keeps. Cleanup starts from these too.
    fn held(&self, _each: &mut dyn FnMut(Held)) {}
}

/// What an engine with screens needs of the interpreter.
pub trait Draws {
    /// As [`Interpreter::begin`](crate::border::Interpreter::begin), with values that the engine kept before the others.
    fn begin_held(
        &mut self,
        task: u64,
        version: u64,
        start: u32,
        scope: u64,
        held: &[Held],
        inputs: Vec<Value>,
    ) -> bool;
    /// Whether a view that gets one instead of the other shows the same. A record that a script can change is only like itself.
    fn alike(&self, one: Held, other: Held) -> bool;
    /// The items of a list, each with a number that finds it again in another list.
    fn items(&self, list: Held, each: &mut dyn FnMut(Held, u64));
    /// Finds the first index in `list` whose item (`key_slot == -1`) or record slot `key_slot` matches `key` (`"t:..."` or `"i:..."`).
    fn find_item(&self, _list: Held, _key_slot: i32, _key: &str) -> Option<usize> {
        None
    }
    /// A copy of a value with all its records, for native code. `reads` hears of each cell in it, as of one that the script reads.
    /// Nothing when it's too large or leads to itself.
    fn copied(&self, held: Held, reads: &mut dyn FnMut(Cell)) -> Option<Value>;
}

/// The number that stands for a name, such as that of a look. A module has no list of them, and the same name has the same number in
/// every version.
pub fn number_of(name: &str) -> i64 {
    // FNV-1a
    let mix = |hash: u64, byte: u8| (hash ^ u64::from(byte)).wrapping_mul(0x100_0000_01b3);
    let hash = name.bytes().fold(0xcbf2_9ce4_8422_2325, mix);
    // With so many bits it is exact as a `num` too, and two names never meet by chance.
    (hash >> 12) as i64
}

/// What a value of the theme with this name becomes, as a colour, a space or a corner, and as the size of a font. No value that
/// someone writes is negative there.
pub fn named(name: &str) -> i64 {
    -1 - number_of(name)
}

/// Splits a negative theme colour into its base [`named`] number and its opacity byte (`0..=255`, with `255` meaning unchanged).
/// Plain theme colours sit in `-2^52..=-1`; `with_alpha` stores `255 - alpha` in the bits above `2^52`.
pub fn unpack_named_color(value: i64) -> (i64, u8) {
    const SPAN: i64 = 1 << 52;
    let base = value.rem_euclid(SPAN) - SPAN;
    let inv_alpha = (-(value.div_euclid(SPAN)) - 1).clamp(0, 255) as u8;
    (base, 255 - inv_alpha)
}

/// What a look can set, in the order of `Look` in the file of the language. A part tells the place here, and then the value: a colour, a
/// whole number, and which case of an `enum` as `Int`, the number in a case as `Num`, and of a font its name, size, whether it's bold,
/// weight, line height, letter spacing and whether it's slanted.
pub const LOOK: [&str; 45] = [
    "pad",
    "pad_x",
    "pad_y",
    "pad_start",
    "pad_end",
    "pad_top",
    "pad_bottom",
    "gap",
    "width",
    "height",
    "align",
    "justify",
    "fill",
    "gradient",
    "gradient_angle",
    "opacity",
    "blur",
    "corners",
    "corners_top",
    "corners_bottom",
    "corners_start",
    "corners_end",
    "corners_top_start",
    "corners_top_end",
    "corners_bottom_start",
    "corners_bottom_end",
    "border",
    "border_dash",
    "shadow",
    "clip",
    "ink",
    "font",
    "text_align",
    "lines",
    "enter",
    "exit",
    "transition",
    "scale",
    "move_x",
    "move_y",
    "rotate",
    "least_width",
    "least_height",
    "most_width",
    "most_height",
];

/// How the name of the state ends in which a view has the scope for what is `saved` in it. That scope stays for as long as the view.
pub const PLACE: &str = " saved in";

/// When a part of a look counts. The first is 1, the next 2, then 4, and so on, and all that are in the sum have to be so.
pub const WHENS: [&str; 7] = [
    "pressed",
    "focused",
    "selected",
    "disabled",
    "dark",
    "wide",
    "less_motion",
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unpack_named_color_round_trips_base_and_alpha() {
        const SPAN: i64 = 1 << 52;
        for name in ["accent", "page", "ink", "card", "on_accent", "hint", "line"] {
            let base = named(name);
            assert!((-SPAN..0).contains(&base));
            assert_eq!(unpack_named_color(base), (base, 255));
            for alpha in [0u8, 1, 51, 128, 254, 255] {
                let encoded = base - i64::from(255 - alpha) * SPAN;
                assert!(encoded < 0);
                assert_eq!(unpack_named_color(encoded), (base, alpha));
                // Re-applying with_alpha replaces the earlier opacity cleanly.
                let base_again = encoded.rem_euclid(SPAN) - SPAN;
                assert_eq!(base_again, base);
            }
        }
        // Extreme boundaries of the 52-bit hash range (-1 and -2^52) and forged i64::MIN.
        for base in [-1i64, -SPAN] {
            assert_eq!(unpack_named_color(base), (base, 255));
            let zero = base - 255 * SPAN;
            assert_eq!(unpack_named_color(zero), (base, 0));
        }
        assert_eq!(unpack_named_color(i64::MIN), (-SPAN, 0));
    }
}
