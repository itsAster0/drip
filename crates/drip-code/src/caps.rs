//! Permanent IDs, meaning versions, and build-time shape digests shared between the compiler and the engine.
//!
//! Rules:
//! - Existing IDs in `OP_DEFS`, `LOOK_IDS`, `WHENS_BITS`, and `SETTING_IDS` never change and are never reused.
//!   Append new items at the end with the next unused number.
//! - Every look field, `when` bit, setting, mini-protocol, and engine effect has a small meaning version starting at `1`.
//!   Raise it whenever an existing capability changes its unit, default, order, grammar, or semantics while keeping the
//!   same shape. An instruction never changes its meaning: add a new opcode number instead.

#![forbid(unsafe_code)]

use crate::Op;
use std::collections::{BTreeMap, BTreeSet};

/// A look field or special look entry (`shared`, `mark`, `shader_fill`, `dynamic_fill`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct LookDef {
    pub id: u16,
    pub name: &'static str,
    /// Meaning version, starting at 1. Raise if the same shape changes semantics.
    pub meaning: u16,
    /// Dense slot in `looks::Set`, or `None` for special look entries.
    pub slot: Option<u8>,
}

/// Number of dense look-field slots in `looks::Set`.
pub const LOOK_FIELD_COUNT: usize = 45;

/// Permanent IDs for special look entries (replacing the old `-1..-4` sentinels).
pub const LOOK_SHARED: u16 = 41;
pub const LOOK_MARK: u16 = 42;
pub const LOOK_SHADER_FILL: u16 = 43;
pub const LOOK_DYNAMIC_FILL: u16 = 44;

/// Permanent IDs for every look field and special look entry. Append only; never reorder or reuse IDs.
pub const LOOK_IDS: &[LookDef] = &[
    LookDef {
        id: 0,
        name: "pad",
        meaning: 1,
        slot: Some(0),
    },
    LookDef {
        id: 1,
        name: "pad_x",
        meaning: 1,
        slot: Some(1),
    },
    LookDef {
        id: 2,
        name: "pad_y",
        meaning: 1,
        slot: Some(2),
    },
    LookDef {
        id: 3,
        name: "pad_start",
        meaning: 1,
        slot: Some(3),
    },
    LookDef {
        id: 4,
        name: "pad_end",
        meaning: 1,
        slot: Some(4),
    },
    LookDef {
        id: 5,
        name: "pad_top",
        meaning: 1,
        slot: Some(5),
    },
    LookDef {
        id: 6,
        name: "pad_bottom",
        meaning: 1,
        slot: Some(6),
    },
    LookDef {
        id: 7,
        name: "gap",
        meaning: 1,
        slot: Some(7),
    },
    LookDef {
        id: 8,
        name: "width",
        meaning: 1,
        slot: Some(8),
    },
    LookDef {
        id: 9,
        name: "height",
        meaning: 1,
        slot: Some(9),
    },
    LookDef {
        id: 10,
        name: "align",
        meaning: 1,
        slot: Some(10),
    },
    LookDef {
        id: 11,
        name: "justify",
        meaning: 1,
        slot: Some(11),
    },
    LookDef {
        id: 12,
        name: "fill",
        meaning: 1,
        slot: Some(12),
    },
    LookDef {
        id: 13,
        name: "gradient",
        meaning: 1,
        slot: Some(13),
    },
    LookDef {
        id: 14,
        name: "gradient_angle",
        meaning: 1,
        slot: Some(14),
    },
    LookDef {
        id: 15,
        name: "opacity",
        meaning: 1,
        slot: Some(15),
    },
    LookDef {
        id: 16,
        name: "blur",
        meaning: 1,
        slot: Some(16),
    },
    LookDef {
        id: 17,
        name: "corners",
        meaning: 1,
        slot: Some(17),
    },
    LookDef {
        id: 18,
        name: "corners_top",
        meaning: 1,
        slot: Some(18),
    },
    LookDef {
        id: 19,
        name: "corners_bottom",
        meaning: 1,
        slot: Some(19),
    },
    LookDef {
        id: 20,
        name: "corners_start",
        meaning: 1,
        slot: Some(20),
    },
    LookDef {
        id: 21,
        name: "corners_end",
        meaning: 1,
        slot: Some(21),
    },
    LookDef {
        id: 22,
        name: "corners_top_start",
        meaning: 1,
        slot: Some(22),
    },
    LookDef {
        id: 23,
        name: "corners_top_end",
        meaning: 1,
        slot: Some(23),
    },
    LookDef {
        id: 24,
        name: "corners_bottom_start",
        meaning: 1,
        slot: Some(24),
    },
    LookDef {
        id: 25,
        name: "corners_bottom_end",
        meaning: 1,
        slot: Some(25),
    },
    LookDef {
        id: 26,
        name: "border",
        meaning: 1,
        slot: Some(26),
    },
    LookDef {
        id: 27,
        name: "border_dash",
        meaning: 1,
        slot: Some(27),
    },
    LookDef {
        id: 28,
        name: "shadow",
        meaning: 1,
        slot: Some(28),
    },
    LookDef {
        id: 29,
        name: "clip",
        meaning: 1,
        slot: Some(29),
    },
    LookDef {
        id: 30,
        name: "ink",
        meaning: 1,
        slot: Some(30),
    },
    LookDef {
        id: 31,
        name: "font",
        meaning: 1,
        slot: Some(31),
    },
    LookDef {
        id: 32,
        name: "text_align",
        meaning: 1,
        slot: Some(32),
    },
    LookDef {
        id: 33,
        name: "lines",
        meaning: 1,
        slot: Some(33),
    },
    LookDef {
        id: 34,
        name: "enter",
        meaning: 1,
        slot: Some(34),
    },
    LookDef {
        id: 35,
        name: "exit",
        meaning: 1,
        slot: Some(35),
    },
    LookDef {
        id: 36,
        name: "transition",
        meaning: 1,
        slot: Some(36),
    },
    LookDef {
        id: 37,
        name: "scale",
        meaning: 1,
        slot: Some(37),
    },
    LookDef {
        id: 38,
        name: "move_x",
        meaning: 1,
        slot: Some(38),
    },
    LookDef {
        id: 39,
        name: "move_y",
        meaning: 1,
        slot: Some(39),
    },
    LookDef {
        id: 40,
        name: "rotate",
        meaning: 1,
        slot: Some(40),
    },
    LookDef {
        id: LOOK_SHARED,
        name: "shared",
        meaning: 1,
        slot: None,
    },
    LookDef {
        id: LOOK_MARK,
        name: "mark",
        meaning: 1,
        slot: None,
    },
    LookDef {
        id: LOOK_SHADER_FILL,
        name: "shader_fill",
        meaning: 1,
        slot: None,
    },
    LookDef {
        id: LOOK_DYNAMIC_FILL,
        name: "dynamic_fill",
        meaning: 1,
        slot: None,
    },
    LookDef {
        id: 45,
        name: "least_width",
        meaning: 1,
        slot: Some(41),
    },
    LookDef {
        id: 46,
        name: "least_height",
        meaning: 1,
        slot: Some(42),
    },
    LookDef {
        id: 47,
        name: "most_width",
        meaning: 1,
        slot: Some(43),
    },
    LookDef {
        id: 48,
        name: "most_height",
        meaning: 1,
        slot: Some(44),
    },
];

/// Permanent bit position for each `Whens` condition. Append only; never shift or reuse bits.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct WhenDef {
    pub bit: u8,
    pub name: &'static str,
    pub meaning: u16,
}

pub const WHENS_BITS: &[WhenDef] = &[
    WhenDef {
        bit: 0,
        name: "pressed",
        meaning: 1,
    },
    WhenDef {
        bit: 1,
        name: "focused",
        meaning: 1,
    },
    WhenDef {
        bit: 2,
        name: "selected",
        meaning: 1,
    },
    WhenDef {
        bit: 3,
        name: "disabled",
        meaning: 1,
    },
    WhenDef {
        bit: 4,
        name: "dark",
        meaning: 1,
    },
    WhenDef {
        bit: 5,
        name: "wide",
        meaning: 1,
    },
    WhenDef {
        bit: 6,
        name: "less_motion",
        meaning: 1,
    },
];

/// Permanent ID for each `Settings` field. Append only; never reorder or reuse IDs.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct SettingDef {
    pub id: u16,
    pub name: &'static str,
    pub meaning: u16,
}

pub const SETTING_IDS: &[SettingDef] = &[
    SettingDef {
        id: 0,
        name: "memory",
        meaning: 1,
    },
    SettingDef {
        id: 1,
        name: "memory warn at",
        meaning: 1,
    },
    SettingDef {
        id: 2,
        name: "memory lower",
        meaning: 1,
    },
    SettingDef {
        id: 3,
        name: "saved",
        meaning: 1,
    },
    SettingDef {
        id: 4,
        name: "saved each",
        meaning: 1,
    },
    SettingDef {
        id: 5,
        name: "saved warn at",
        meaning: 1,
    },
    SettingDef {
        id: 6,
        name: "workers",
        meaning: 1,
    },
    SettingDef {
        id: 7,
        name: "workers memory",
        meaning: 1,
    },
    SettingDef {
        id: 8,
        name: "workers waiting",
        meaning: 1,
    },
    SettingDef {
        id: 9,
        name: "script steps",
        meaning: 1,
    },
    SettingDef {
        id: 10,
        name: "source kept",
        meaning: 1,
    },
    SettingDef {
        id: 11,
        name: "display width",
        meaning: 1,
    },
    SettingDef {
        id: 12,
        name: "display limit",
        meaning: 1,
    },
];

/// Permanent byte code and name for each VM instruction. Append only; never change meaning or reuse codes.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct OpDef {
    pub code: u8,
    pub op: Op,
    pub name: &'static str,
}

macro_rules! op_defs {
    ($($code:literal => $op:ident,)*) => {
        pub const OP_DEFS: &[OpDef] = &[
            $(OpDef { code: $code, op: Op::$op, name: stringify!($op) },)*
        ];
    };
}

op_defs! {
    0 => Int, 1 => IntK, 2 => Num, 3 => Bool, 4 => Text,
    5 => Move, 6 => Take, 7 => Lend,
    8 => AddI, 9 => SubI, 10 => MulI, 11 => DivI, 12 => RemI, 13 => AddIK, 14 => MulIK, 15 => RemIK,
    16 => AddN, 17 => SubN, 18 => MulN, 19 => DivN, 20 => RemN, 21 => ToNum, 22 => Floor, 23 => ScaleN, 24 => MulAddN,
    25 => EqI, 26 => LtI, 27 => LeI, 28 => EqN, 29 => LtN, 30 => LeN, 31 => EqT, 32 => LtT, 33 => EqR, 34 => Not,
    35 => Jump, 36 => Back, 37 => JumpIf, 38 => JumpNot, 39 => JumpLtI, 40 => JumpLeI, 41 => JumpLtIK, 42 => Loop,
    43 => Some, 44 => Nil, 45 => JumpNil,
    46 => Call, 47 => Ret, 48 => Stop,
    49 => New, 50 => NoRow, 51 => GetF, 52 => SetF,
    53 => NewL, 54 => LenL, 55 => GetL, 56 => TryL, 57 => GetLF, 58 => Each, 59 => SumF, 60 => SetL,
    61 => Push, 62 => Insert, 63 => Append, 64 => RemoveL, 65 => SortL,
    66 => NewM, 67 => LenM, 68 => TryM, 69 => SetM, 70 => RemoveM, 71 => KeyM,
    72 => Join, 73 => JoinL, 74 => LenT, 75 => IntT, 76 => NumT, 77 => FindT, 78 => CutT, 79 => SplitT,
    80 => CharT, 81 => CodesT, 82 => ReadN,
    83 => GetS, 84 => SetS, 85 => KeyS, 86 => Outer, 87 => Current, 88 => Open, 89 => Close,
    90 => Ask, 91 => Single, 92 => Together, 93 => Undo, 94 => Quit, 95 => Forget,
    96 => NewF, 97 => CallF, 98 => AddF, 99 => AddS,
    100 => MoveW, 101 => TakeW, 102 => LendW, 103 => Tell, 104 => Now,
}

/// String/list mini-protocols whose grammar isn't visible in Drip types. Raise on any grammar change.
pub const MINI_PROTOCOLS: &[(&str, u16)] = &[
    ("phone_table", 1),
    ("rests_words", 1),
    ("shader_spec", 1),
    ("stays_words", 1),
    ("theme_words", 1),
    ("track", 1),
];

/// Meaning versions above 1 for engine effects/parts whose semantics changed while keeping the same shape.
/// Anything not listed here has meaning version `1`.
pub const EFFECT_MEANINGS: &[(&str, u16)] = &[];

/// O(1) lookup from look ID to dense index in `LOOK_IDS`.
const LOOK_INDEX: [Option<u8>; 64] = {
    assert!(LOOK_IDS.len() <= u8::MAX as usize);
    let mut table = [None; 64];
    let mut i = 0;
    while i < LOOK_IDS.len() {
        let id = LOOK_IDS[i].id as usize;
        assert!(id < table.len());
        assert!(table[id].is_none());
        #[allow(clippy::cast_possible_truncation)]
        {
            table[id] = Some(i as u8);
        }
        i += 1;
    }
    table
};

const _: () = {
    assert!(OP_DEFS.len() == Op::COUNT as usize);
    let mut i = 0;
    while i < OP_DEFS.len() {
        assert!(OP_DEFS[i].code as usize == i);
        assert!(OP_DEFS[i].op as u8 == OP_DEFS[i].code);
        i += 1;
    }
    let mut j = 0;
    while j < LOOK_IDS.len() {
        assert!(LOOK_IDS[j].meaning >= 1);
        if let Some(slot) = LOOK_IDS[j].slot {
            assert!((slot as usize) < LOOK_FIELD_COUNT);
        }
        j += 1;
    }
    let mut k = 0;
    while k < WHENS_BITS.len() {
        assert!(WHENS_BITS[k].bit < 64);
        assert!(WHENS_BITS[k].meaning >= 1);
        k += 1;
    }
    let mut s = 0;
    while s < SETTING_IDS.len() {
        assert!(SETTING_IDS[s].meaning >= 1);
        s += 1;
    }
};

pub fn look_by_id(id: u16) -> Option<&'static LookDef> {
    let idx = (*LOOK_INDEX.get(usize::from(id))?)?;
    Some(&LOOK_IDS[usize::from(idx)])
}

pub fn look_by_name(name: &str) -> Option<&'static LookDef> {
    LOOK_IDS.iter().find(|it| it.name == name)
}

pub fn look_id(name: &str) -> Option<u16> {
    look_by_name(name).map(|it| it.id)
}

pub fn look_slot(id: u16) -> Option<usize> {
    look_by_id(id)?.slot.map(usize::from)
}

pub fn when_by_name(name: &str) -> Option<&'static WhenDef> {
    WHENS_BITS.iter().find(|it| it.name == name)
}

pub fn when_by_bit(bit: u8) -> Option<&'static WhenDef> {
    WHENS_BITS.iter().find(|it| it.bit == bit)
}

pub fn when_bit(name: &str) -> Option<u8> {
    when_by_name(name).map(|it| it.bit)
}

pub fn setting_by_id(id: u16) -> Option<&'static SettingDef> {
    SETTING_IDS.iter().find(|it| it.id == id)
}

pub fn setting_by_name(name: &str) -> Option<&'static SettingDef> {
    SETTING_IDS.iter().find(|it| it.name == name)
}

pub fn op_name(op: Op) -> &'static str {
    OP_DEFS[op as usize].name
}

pub fn op_by_name(name: &str) -> Option<Op> {
    OP_DEFS.iter().find(|it| it.name == name).map(|it| it.op)
}

pub fn mini_protocol_version(name: &str) -> Option<u16> {
    MINI_PROTOCOLS.iter().find(|it| it.0 == name).map(|it| it.1)
}

pub fn effect_meaning(name: &str) -> u16 {
    EFFECT_MEANINGS
        .iter()
        .find(|it| it.0 == name)
        .map_or(1, |it| it.1)
}

/// 64-bit FNV-1a digest for canonical shape descriptions.
pub fn digest64(text: &str) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    for byte in text.bytes() {
        hash = (hash ^ u64::from(byte)).wrapping_mul(0x100_0000_01b3);
    }
    hash
}

/// Maps each internal engine effect/part (`MEANS` and `own_effects`) to the `language.drip`
/// declarations (`view:<name>`, `fn:<name>`, `type:<name>`) and mini-protocols (`proto:<name>`)
/// that define its wire shape.
pub const ENGINE_EFFECT_DEPS: &[(&str, &[&str])] = &[
    ("close", &[]),
    ("display.size", &["type:DisplaySize"]),
    ("draw.above", &["view:above"]),
    ("draw.action", &["view:action"]),
    ("draw.anchors", &["view:labels"]),
    ("draw.arranged", &["view:arranged"]),
    ("draw.box", &["view:box"]),
    ("draw.button", &["view:button"]),
    ("draw.canvas", &["view:canvas", "proto:shader_spec"]),
    ("draw.card", &["view:card"]),
    ("draw.column", &["view:column"]),
    ("draw.counting", &["view:counting", "proto:phone_table"]),
    ("draw.drag", &["fn:drag", "proto:rests_words"]),
    ("draw.dressed", &[]),
    ("draw.end", &[]),
    ("draw.grid", &["view:grid"]),
    ("draw.hold", &["view:hold"]),
    ("draw.holder", &["view:phone"]),
    ("draw.icon", &["view:icon"]),
    ("draw.image", &["view:image"]),
    ("draw.input", &["view:input"]),
    ("draw.item", &[]),
    ("draw.labels", &["view:labels"]),
    ("draw.link", &["view:link"]),
    ("draw.list", &["view:list", "proto:stays_words"]),
    ("draw.loop", &[]),
    ("draw.pages", &["view:pages"]),
    ("draw.paragraph", &["view:paragraph"]),
    ("draw.phone", &["view:phone"]),
    ("draw.placed", &["view:arranged"]),
    ("draw.row", &["view:row"]),
    ("draw.says", &["view:says"]),
    ("draw.scroll", &["view:scroll"]),
    ("draw.shapes", &["view:canvas", "proto:shader_spec"]),
    ("draw.slip", &["fn:slip", "type:Slip"]),
    ("draw.space", &["view:space"]),
    ("draw.stack", &["view:stack"]),
    ("draw.swipe", &["view:swipe"]),
    ("draw.tap", &["view:tap"]),
    ("draw.tap_at", &["view:tap_at"]),
    ("draw.text", &["view:text"]),
    ("draw.themed", &["view:themed", "proto:theme_words"]),
    ("draw.tip", &["view:tip"]),
    ("draw.wears", &["proto:track"]),
    ("draw.zooms", &["view:zooms"]),
    ("every", &["fn:every"]),
    ("kept.begin", &[]),
    ("kept.end", &[]),
    ("kept.used", &[]),
    ("always.begins", &["fn:always"]),
    ("always.ends", &["fn:always"]),
    ("lock.give", &["fn:lock_give"]),
    ("lock.take", &["fn:lock_take"]),
    ("log", &["fn:log"]),
    ("look", &[]),
    ("look.set", &["proto:track"]),
    ("on.back", &[]),
    ("on.change", &["fn:change"]),
    ("on.drag", &["fn:drag"]),
    ("on.every", &["fn:every"]),
    ("on.open", &[]),
    ("on.past", &["fn:past"]),
    ("on.sent", &[]),
    ("on.turned", &["fn:turned"]),
    ("screen.answer", &[]),
    ("screen.ask", &[]),
    ("screen.back", &[]),
    ("screen.go", &[]),
    ("screen.open", &[]),
    ("screen.over", &[]),
    ("screen.toast", &[]),
    ("screen.still", &[]),
    ("screen.drawn_still", &["type:StillDrawn"]),
    ("draw.private", &[]),
    ("scroll.show", &["type:Scrolled", "type:ScrollAt"]),
    ("slip.show", &["type:Slip"]),
    ("shader.def", &["proto:shader_spec"]),
    ("span.begins", &["fn:span_begins"]),
    ("span.ends", &["fn:span_ends"]),
    ("theme", &[]),
    ("theme.color", &["type:Color"]),
    ("theme.corner", &["type:Corner"]),
    ("theme.font", &["type:Font"]),
    ("theme.space", &["type:Space"]),
    ("theme.use", &["type:Theme", "proto:theme_words"]),
    ("theme.view", &[]),
    ("wait", &["fn:wait"]),
    ("wait.until", &["fn:wait_until"]),
    ("word", &[]),
    ("word.done", &[]),
    ("word.failed", &[]),
    ("word.field", &[]),
    ("worker", &[]),
];

/// Extra mini-protocols attached to language `effect` calls/events.
pub const LANGUAGE_EFFECT_PROTOS: &[(&str, &[&str])] = &[("Phone.language", &["phone_table"])];

/// Parsed declarations and canonical per-capability digests derived directly from `language.drip`.
#[derive(Clone, Debug)]
pub struct LanguageCaps {
    /// Built-in `type` and `enum` declarations by name.
    pub types: BTreeMap<String, String>,
    /// Empty-body `view` declarations by name.
    pub views: BTreeMap<String, String>,
    /// Empty-body `fn` declarations by name (overloads joined).
    pub fns: BTreeMap<String, String>,
    /// Language `effect` calls and events (`Effect.member` -> canonical signature).
    pub effects: BTreeMap<String, String>,
    /// Fields of `type Look` in declaration order: `(name, type_text)`.
    pub look_fields: Vec<(String, String)>,
    /// Fields of `type Whens` in declaration order.
    pub when_fields: Vec<String>,
    /// Sorted `(capability_name, canonical_digest)` for every engine capability, look, when, setting, and language effect.
    pub digests: BTreeMap<String, u64>,
}

/// Parses `crates/drip-compiler/src/language.drip` with pure `std` and computes per-capability digests.
pub fn parse_language_caps(language_drip: &str) -> LanguageCaps {
    let mut types = BTreeMap::new();
    let mut views = BTreeMap::new();
    let mut fns: BTreeMap<String, String> = BTreeMap::new();
    let mut effects = BTreeMap::new();
    let mut look_fields = Vec::new();
    let mut when_fields = Vec::new();

    let clean_lines: Vec<String> = language_drip.lines().map(strip_comment).collect();
    let mut i = 0;
    while i < clean_lines.len() {
        if clean_lines[i].starts_with([' ', '\t']) {
            i += 1;
            continue;
        }
        let line = clean_lines[i].trim();
        let rest = line.strip_prefix("pub ").unwrap_or(line);
        let first = rest.split_whitespace().next().unwrap_or("");
        if !matches!(first, "type" | "enum" | "effect" | "view" | "fn") {
            i += 1;
            continue;
        }
        // Collect balanced `{ ... }` block (or single-line `= new ...`).
        let mut block = String::from(rest);
        let mut depth = brace_delta(rest);
        let mut saw_brace = rest.contains('{');
        while (depth > 0 || (!saw_brace && !rest.contains(" = new "))) && i + 1 < clean_lines.len()
        {
            i += 1;
            let next = clean_lines[i].trim();
            if next.is_empty() {
                continue;
            }
            block.push(' ');
            block.push_str(next);
            if next.contains('{') {
                saw_brace = true;
            }
            depth += brace_delta(next);
        }
        let norm = normalize_ws(&block);
        let name = decl_name(&norm);
        match first {
            "type" | "enum" => {
                if name == "Look" {
                    look_fields = parse_record_fields(&norm);
                } else if name == "Whens" {
                    when_fields = parse_record_fields(&norm)
                        .into_iter()
                        .map(|(n, _)| n)
                        .collect();
                }
                types.insert(name, norm);
            }
            "effect" => {
                parse_effect_members(&name, &norm, &mut effects);
            }
            "view" if norm.ends_with("{ }") => {
                views.insert(name, norm);
            }
            "fn" => {
                let header = norm
                    .split_once('{')
                    .map_or(norm.as_str(), |(h, _)| h)
                    .trim()
                    .to_string();
                fns.entry(name)
                    .and_modify(|prev| {
                        prev.push_str(" ; ");
                        prev.push_str(&header);
                    })
                    .or_insert(header);
            }
            _ => {}
        }
        i += 1;
    }

    let mut digests = BTreeMap::new();

    // 1. Engine-handled internal effects & parts.
    for &(name, deps) in ENGINE_EFFECT_DEPS {
        let mut parts = vec![format!("cap:{name}#{}", effect_meaning(name))];
        let mut ref_types = BTreeSet::new();
        for &dep in deps {
            if let Some(vname) = dep.strip_prefix("view:") {
                let sig = views.get(vname).unwrap_or_else(|| {
                    panic!("ENGINE_EFFECT_DEPS[{name}]: view `{vname}` not found in language.drip")
                });
                parts.push(sig.clone());
                collect_type_refs(sig, &types, &mut ref_types);
            } else if let Some(fname) = dep.strip_prefix("fn:") {
                let sig = fns.get(fname).unwrap_or_else(|| {
                    panic!("ENGINE_EFFECT_DEPS[{name}]: fn `{fname}` not found in language.drip")
                });
                parts.push(sig.clone());
                collect_type_refs(sig, &types, &mut ref_types);
            } else if let Some(tname) = dep.strip_prefix("type:") {
                assert!(
                    types.contains_key(tname),
                    "ENGINE_EFFECT_DEPS[{name}]: type `{tname}` not found in language.drip"
                );
                ref_types.insert(tname.to_string());
            } else if let Some(pname) = dep.strip_prefix("proto:") {
                let ver = mini_protocol_version(pname).unwrap_or_else(|| {
                    panic!(
                        "ENGINE_EFFECT_DEPS[{name}]: mini-protocol `{pname}` missing from MINI_PROTOCOLS"
                    )
                });
                parts.push(format!("proto:{pname}#{ver}"));
            } else {
                panic!("ENGINE_EFFECT_DEPS[{name}]: unknown dependency `{dep}`");
            }
        }
        expand_types(&types, &mut ref_types);
        for t in ref_types {
            let def = types.get(&t).unwrap_or_else(|| {
                panic!(
                    "ENGINE_EFFECT_DEPS[{name}]: referenced type `{t}` missing from language.drip"
                )
            });
            parts.push(def.clone());
        }
        digests.insert(name.to_string(), digest64(&parts.join("|")));
    }

    // Validate every `LANGUAGE_EFFECT_PROTOS` and `EFFECT_MEANINGS` entry exists.
    for &(eff_name, protos) in LANGUAGE_EFFECT_PROTOS {
        assert!(
            effects.contains_key(eff_name),
            "LANGUAGE_EFFECT_PROTOS: effect `{eff_name}` not found in language.drip"
        );
        for &proto in protos {
            assert!(
                mini_protocol_version(proto).is_some(),
                "LANGUAGE_EFFECT_PROTOS[{eff_name}]: mini-protocol `{proto}` missing from MINI_PROTOCOLS"
            );
        }
    }
    for &(eff_name, _) in EFFECT_MEANINGS {
        assert!(
            ENGINE_EFFECT_DEPS.iter().any(|it| it.0 == eff_name) || effects.contains_key(eff_name),
            "EFFECT_MEANINGS: unknown capability `{eff_name}`"
        );
    }

    // 2. Language `effect` calls and events.
    for (name, sig) in &effects {
        let mut parts = vec![format!("eff:{name}#{}", effect_meaning(name)), sig.clone()];
        let mut ref_types = BTreeSet::new();
        collect_type_refs(sig, &types, &mut ref_types);
        if let Some((_, protos)) = LANGUAGE_EFFECT_PROTOS.iter().find(|it| it.0 == name) {
            for &proto in *protos {
                let ver = mini_protocol_version(proto).unwrap_or_else(|| {
                    panic!(
                        "LANGUAGE_EFFECT_PROTOS[{name}]: mini-protocol `{proto}` missing from MINI_PROTOCOLS"
                    )
                });
                parts.push(format!("proto:{proto}#{ver}"));
            }
        }
        expand_types(&types, &mut ref_types);
        for t in ref_types {
            let def = types.get(&t).unwrap_or_else(|| {
                panic!("effect `{name}`: referenced type `{t}` missing from language.drip")
            });
            parts.push(def.clone());
        }
        digests.insert(name.clone(), digest64(&parts.join("|")));
    }

    // 3. Look fields & special look entries.
    let look_map: BTreeMap<&str, &str> = look_fields
        .iter()
        .map(|(n, t)| (n.as_str(), t.as_str()))
        .collect();
    for def in LOOK_IDS {
        let mut parts = vec![format!("look:{}={}#{}", def.name, def.id, def.meaning)];
        let mut ref_types = BTreeSet::new();
        match def.id {
            // Plain `fill` on the wire carries only `Color` (`Int`), not `Brush`.
            12 => {
                assert!(
                    types.contains_key("Color"),
                    "type `Color` missing from language.drip"
                );
                parts.push("wire:Color".into());
                ref_types.insert("Color".into());
            }
            LOOK_SHARED | LOOK_MARK => {
                parts.push("wire:key".into());
            }
            LOOK_SHADER_FILL => {
                let ver = mini_protocol_version("shader_spec")
                    .expect("mini-protocol `shader_spec` missing from MINI_PROTOCOLS");
                parts.push(format!("proto:shader_spec#{ver}"));
            }
            LOOK_DYNAMIC_FILL => {
                let ver = mini_protocol_version("shader_spec")
                    .expect("mini-protocol `shader_spec` missing from MINI_PROTOCOLS");
                assert!(
                    types.contains_key("Brush"),
                    "type `Brush` missing from language.drip"
                );
                parts.push(format!("proto:shader_spec#{ver}"));
                ref_types.insert("Brush".into());
            }
            _ => {
                let &ty_text = look_map.get(def.name).unwrap_or_else(|| {
                    panic!(
                        "LOOK_IDS: field `{}` not found in `type Look` of language.drip",
                        def.name
                    )
                });
                parts.push(format!("wire:{ty_text}"));
                collect_type_refs(ty_text, &types, &mut ref_types);
                if ty_text == "Moving" {
                    let ver = mini_protocol_version("track")
                        .expect("mini-protocol `track` missing from MINI_PROTOCOLS");
                    parts.push(format!("proto:track#{ver}"));
                }
            }
        }
        expand_types(&types, &mut ref_types);
        for t in ref_types {
            let tdef = types.get(&t).unwrap_or_else(|| {
                panic!(
                    "LOOK_IDS[{}]: referenced type `{t}` missing from language.drip",
                    def.name
                )
            });
            parts.push(tdef.clone());
        }
        digests.insert(format!("look:{}", def.name), digest64(&parts.join("|")));
    }

    // 4. `Whens` bits.
    for def in WHENS_BITS {
        let text = format!("when:{}={}#{}", def.name, def.bit, def.meaning);
        digests.insert(format!("when:{}", def.name), digest64(&text));
    }

    // 5. `Settings` IDs.
    for def in SETTING_IDS {
        let text = format!("setting:{}={}#{}", def.name, def.id, def.meaning);
        digests.insert(format!("setting:{}", def.name), digest64(&text));
    }

    LanguageCaps {
        types,
        views,
        fns,
        effects,
        look_fields,
        when_fields,
        digests,
    }
}

fn strip_comment(line: &str) -> String {
    let bytes = line.as_bytes();
    let mut in_str = false;
    let mut esc = false;
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if in_str {
            if esc {
                esc = false;
            } else if b == b'\\' {
                esc = true;
            } else if b == b'"' {
                in_str = false;
            }
        } else if b == b'"' {
            in_str = true;
        } else if b == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'/' {
            return line[..i].to_string();
        }
        i += 1;
    }
    line.to_string()
}

fn brace_delta(line: &str) -> i32 {
    let mut delta = 0;
    let mut in_str = false;
    let mut esc = false;
    for b in line.bytes() {
        if in_str {
            if esc {
                esc = false;
            } else if b == b'\\' {
                esc = true;
            } else if b == b'"' {
                in_str = false;
            }
        } else if b == b'"' {
            in_str = true;
        } else if b == b'{' {
            delta += 1;
        } else if b == b'}' {
            delta -= 1;
        }
    }
    delta
}

fn normalize_ws(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn decl_name(norm: &str) -> String {
    let after_kw = norm.split_once(' ').map_or("", |it| it.1);
    after_kw
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
        .collect()
}

fn parse_record_fields(norm: &str) -> Vec<(String, String)> {
    let Some((_, rest)) = norm.split_once('{') else {
        return Vec::new();
    };
    let body = rest.rsplit_once('}').map_or(rest, |it| it.0).trim();
    if body.is_empty() {
        return Vec::new();
    }
    // Split on top-level commas or field boundaries `name: Type`.
    let tokens: Vec<&str> = body.split_whitespace().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < tokens.len() {
        let tok = tokens[i].trim_end_matches(',');
        if let Some(name) = tok.strip_suffix(':') {
            let mut ty_parts = Vec::new();
            i += 1;
            while i < tokens.len() {
                let next = tokens[i];
                if next.ends_with(':') || next == "=" {
                    break;
                }
                ty_parts.push(next.trim_end_matches(','));
                let ended = next.ends_with(',');
                i += 1;
                if ended {
                    break;
                }
            }
            if !name.is_empty() && !ty_parts.is_empty() {
                out.push((name.to_string(), ty_parts.join(" ")));
            }
        } else {
            i += 1;
        }
    }
    out
}

fn parse_effect_members(effect_name: &str, norm: &str, out: &mut BTreeMap<String, String>) {
    let Some((_, rest)) = norm.split_once('{') else {
        return;
    };
    let body = rest.rsplit_once('}').map_or(rest, |it| it.0).trim();
    if body.is_empty() {
        return;
    }
    // Split members cleanly: either `on <name>: <type>` or `<name>(...) [-> <type>]`.
    let bytes = body.as_bytes();
    let mut pos = 0;
    while pos < bytes.len() {
        while pos < bytes.len() && bytes[pos].is_ascii_whitespace() {
            pos += 1;
        }
        if pos >= bytes.len() {
            break;
        }
        let start = pos;
        if body[pos..].starts_with("on ") {
            pos += 3;
            let name_start = pos;
            while pos < bytes.len() && (bytes[pos].is_ascii_alphanumeric() || bytes[pos] == b'_') {
                pos += 1;
            }
            let member = &body[name_start..pos];
            // Advance until next member start (`on ` or `<ident>(`).
            while pos < bytes.len() {
                if bytes[pos].is_ascii_whitespace() {
                    let next = skip_ws(body, pos);
                    if looks_like_member(&body[next..]) {
                        break;
                    }
                }
                pos += 1;
            }
            let sig = normalize_ws(&body[start..pos]);
            out.insert(format!("{effect_name}.{member}"), sig);
        } else {
            let name_start = pos;
            while pos < bytes.len() && (bytes[pos].is_ascii_alphanumeric() || bytes[pos] == b'_') {
                pos += 1;
            }
            let member = &body[name_start..pos];
            if pos < bytes.len() && bytes[pos] == b'(' {
                let mut depth = 0;
                while pos < bytes.len() {
                    if bytes[pos] == b'(' {
                        depth += 1;
                    } else if bytes[pos] == b')' {
                        depth -= 1;
                        if depth == 0 {
                            pos += 1;
                            break;
                        }
                    }
                    pos += 1;
                }
                let after = skip_ws(body, pos);
                if body[after..].starts_with("->") {
                    pos = after + 2;
                    while pos < bytes.len() {
                        if bytes[pos].is_ascii_whitespace() {
                            let next = skip_ws(body, pos);
                            if looks_like_member(&body[next..]) {
                                break;
                            }
                        }
                        pos += 1;
                    }
                }
                let sig = normalize_ws(&body[start..pos]);
                out.insert(format!("{effect_name}.{member}"), sig);
            } else {
                pos += 1;
            }
        }
    }
}

fn skip_ws(s: &str, mut pos: usize) -> usize {
    let bytes = s.as_bytes();
    while pos < bytes.len() && bytes[pos].is_ascii_whitespace() {
        pos += 1;
    }
    pos
}

fn looks_like_member(s: &str) -> bool {
    if s.starts_with("on ") {
        return true;
    }
    let mut chars = s.chars().peekable();
    let Some(&first) = chars.peek() else {
        return false;
    };
    if !(first.is_ascii_lowercase() || first == '_') {
        return false;
    }
    while let Some(&c) = chars.peek() {
        if c.is_ascii_alphanumeric() || c == '_' {
            chars.next();
        } else {
            return c == '(';
        }
    }
    false
}

fn collect_type_refs(text: &str, known: &BTreeMap<String, String>, out: &mut BTreeSet<String>) {
    let mut word = String::new();
    for ch in text.chars() {
        if ch.is_ascii_alphanumeric() || ch == '_' {
            word.push(ch);
        } else {
            if word.starts_with(|c: char| c.is_ascii_uppercase()) && known.contains_key(&word) {
                out.insert(word.clone());
            }
            word.clear();
        }
    }
    if word.starts_with(|c: char| c.is_ascii_uppercase()) && known.contains_key(&word) {
        out.insert(word);
    }
}

fn expand_types(known: &BTreeMap<String, String>, set: &mut BTreeSet<String>) {
    let mut queue: Vec<String> = set.iter().cloned().collect();
    while let Some(name) = queue.pop() {
        if let Some(def) = known.get(&name) {
            let mut found = BTreeSet::new();
            collect_type_refs(def, known, &mut found);
            for next in found {
                if set.insert(next.clone()) {
                    queue.push(next);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[should_panic(expected = "not found in language.drip")]
    fn parse_language_caps_panics_on_missing_dependency() {
        let _ = parse_language_caps("type Color = new int\n");
    }
}
