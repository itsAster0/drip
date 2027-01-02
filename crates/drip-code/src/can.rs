//! What an engine can do, and what a module asks of one. A release goes to an app only when the engine in it can do all that the release
//! uses, so nobody has to count versions, and what an app doesn't use never stands in the way.
//!
//! Both sides are the same list, made here. That only works because a name or a number never means anything else later: something that is
//! told in a new way gets a new one, in [`told`] or among the instructions.

use crate::needs::{WORKER, WORKER_GAVE, is_for_a_plugin};
use crate::settings::Settings;
use crate::told::{self, FIELDS, Kind, SLOTS, THINGS, WHENS, field, look_of};
use crate::{Given, Input, Module, OPS, Op, To};
use std::borrow::Cow;
use std::collections::BTreeSet;
use std::fmt;
use std::sync::LazyLock;

type Name = Cow<'static, str>;

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Can {
    /// An instruction, by its number.
    Run(u8),
    /// Understand what is told or asked for under this name, such as `draw.button` or `wait`.
    Hear(Name),
    /// Understand this input of it, and in an `enum` this case.
    Take(Name, u16, Option<u8>),
    /// Understand this slot of a field of a look, and in an `enum` this case.
    Look(u16, u16, Option<u8>),
    /// Know when this is so, such as `dark`.
    When(u8),
    /// Follow a setting, by its place in [`Settings::fields`].
    Set(u16),
    /// Fetch signed pictures over the air on demand.
    AirAssets,
}

/// What the engine itself is asked for, besides what it's [told](THINGS). What waits for a block at the end of something open is `close`.
pub const ASKED: [&str; 11] = [
    "every",
    "lock.take",
    "screen.answer",
    "screen.captured",
    "screen.drawn_still",
    "text.measured",
    "wait",
    "wait.until",
    "word.done",
    "word.failed",
    "worker",
];

impl Can {
    /// Everything that this engine can do.
    pub fn all() -> &'static BTreeSet<Can> {
        static ALL: LazyLock<BTreeSet<Can>> = LazyLock::new(Can::collect);
        &ALL
    }

    fn collect() -> BTreeSet<Can> {
        let ops = OPS.iter().map(|&op| Can::Run(op as u8));
        let names = THINGS.iter().map(|it| it.name).chain(ASKED);
        let inputs = THINGS.iter().flat_map(|thing| {
            let of = |it: &told::Input| (it.at, it.kind);
            let inputs = thing.inputs.iter().map(of);
            inputs.flat_map(move |(at, kind)| {
                cases(kind).map(move |case| Can::Take(thing.name.into(), at, case))
            })
        });
        let looks = FIELDS.iter().flat_map(|field| {
            let slots = (0..).zip(field.slots);
            slots.flat_map(move |(slot, &kind)| {
                cases(kind).map(move |case| Can::Look(field.id, slot, case))
            })
        });
        let whens = (0..).zip(WHENS).map(|it| Can::When(it.0));
        let settings = Settings::default().fields();
        let settings = (0..).zip(settings).map(|it| Can::Set(it.0));
        ops.chain(names.map(|it| Can::Hear(it.into())))
            .chain(inputs)
            .chain(looks)
            .chain(whens)
            .chain(settings)
            .chain([Can::AirAssets])
            .collect()
    }

    /// What it's called in the list of a release. That never changes, and no two have the same.
    pub fn key(&self) -> String {
        let case = |it: &Option<u8>| it.map_or(String::new(), |it| format!(" {it}"));
        match self {
            Can::Run(op) => match OPS.get(usize::from(*op)) {
                Some(op) => format!("run {op:?}"),
                None => format!("run {op}"),
            },
            Can::Hear(name) => name.to_string(),
            Can::Take(name, at, of) => format!("{name} {at}{}", case(of)),
            Can::Look(id, slot, of) => {
                let name = FIELDS.get(usize::from(*id)).map_or("", |it| it.name);
                match (slot, of) {
                    (0, None) => format!("look {name}"),
                    _ => format!("look {name} {slot}{}", case(of)),
                }
            }
            Can::When(bit) => match WHENS.get(usize::from(*bit)) {
                Some(name) => format!("when {name}"),
                None => format!("when {bit}"),
            },
            Can::Set(id) => match Settings::default().fields().get(usize::from(*id)) {
                Some(field) => format!("set {}", field.0),
                None => format!("set {id}"),
            },
            Can::AirAssets => "air_assets".into(),
        }
    }

    /// What this module uses that an engine can't do, for the user: they can only get a newer app.
    pub fn lacks(engine: &BTreeSet<Can>, module: &Module) -> Result<(), String> {
        let used = Can::used(module);
        match used.difference(engine).next() {
            Some(it) => Err(format!(
                "this app is too old for {it}, install a newer one from the store"
            )),
            None => Ok(()),
        }
    }

    /// Everything that a module uses of its engine. What it wants from plugins isn't here.
    pub fn used(module: &Module) -> BTreeSet<Can> {
        // Each start goes through all of the code here.
        let mut ops = [false; 256];
        for ins in module.funcs.iter().flat_map(|it| &it.code) {
            ops[usize::from(ins.op as u8)] = true;
        }
        let ops = (0..=u8::MAX).filter(|op| ops[usize::from(*op)]);
        let mut all: BTreeSet<Can> = ops.map(Can::Run).collect();
        // A large app tells the same few things thousands of times. So each name is looked up once.
        let heard = module.effects.iter().map(|it| Can::heard(&it.name));
        let heard: Vec<Option<Can>> = heard.collect();
        for tell in &module.tells {
            let To::Effect(at) = tell.to else { continue };
            if let Some(Some(Can::Hear(name))) = heard.get(at as usize) {
                Can::told(name, &tell.inputs, &mut |it| _ = all.insert(it));
            }
        }
        all.extend(heard.into_iter().flatten());
        let settings = module.settings.custom_pairs().into_iter();
        all.extend(settings.map(|it| Can::Set(it.0)));
        all
    }

    /// The effect with this name, when it's one of the engine. Those of plugins and the ones that the phone answers have the name of an
    /// `effect` in them, which begins with a capital.
    pub fn heard(effect: &str) -> Option<Can> {
        if effect.starts_with(WORKER) || effect == WORKER_GAVE {
            return Some(Can::Hear("worker".into()));
        }
        let own = !is_for_a_plugin(effect) && !effect.contains(|c: char| c.is_ascii_uppercase());
        own.then(|| Can::Hear(known(effect)))
    }

    /// What this instruction uses, when it's one of the module.
    pub fn of(module: &Module, op: Op, k: i32, each: &mut dyn FnMut(Can)) {
        each(Can::Run(op as u8));
        let at = usize::try_from(k).unwrap_or(usize::MAX);
        match op {
            Op::Ask => {
                if let Some(effect) = module.effects.get(at) {
                    Can::heard(&effect.name).into_iter().for_each(each);
                }
            }
            Op::Tell => {
                if let Some(tell) = module.tells.get(at)
                    && let To::Effect(at) = tell.to
                    && let Some(effect) = module.effects.get(at as usize)
                    && let Some(Can::Hear(name)) = Can::heard(&effect.name)
                {
                    Can::told(&name, &tell.inputs, each);
                    each(Can::Hear(name));
                }
            }
            _ => {}
        }
    }

    /// What the engine has to know of these inputs of something that it hears.
    fn told(name: &Name, inputs: &[Input], each: &mut dyn FnMut(Can)) {
        let thing = told::thing(name);
        for input in inputs {
            let look = look_of(input.at).filter(|_| thing.is_some_and(|it| it.dressed));
            let kind = thing.and_then(|it| it.kind(input.at));
            if kind == Some(Kind::Whens) {
                let Some(Given::Int(whens)) = input.given else {
                    continue;
                };
                let bits = (0..64).filter(|bit| whens >> bit & 1 != 0);
                bits.for_each(|bit| each(Can::When(bit)));
            }
            // From there on it's as many as there are.
            let more = thing.and_then(|it| it.more);
            if more.is_some_and(|more| input.at >= more) {
                continue;
            }
            let mut take = |case| {
                each(match look {
                    Some((field, slot)) => Can::Look(field.id, slot, case),
                    None => Can::Take(name.clone(), input.at, case),
                });
            };
            take(None);
            match (kind, input.given) {
                (Some(Kind::Case(_)), Some(Given::Int(case))) if case != 0 => {
                    take(Some(u8::try_from(case).unwrap_or(u8::MAX)));
                }
                (Some(Kind::Case(_)), Some(_)) => {}
                // Only the script knows which one. So it can be any that there was when it was built.
                (Some(kind @ Kind::Case(_)), None) => cases(kind).skip(1).for_each(take),
                _ => {}
            }
        }
    }
}

/// An input alone, and with each of its cases but the first, which it always had.
fn cases(kind: Kind) -> impl Iterator<Item = Option<u8>> {
    let count = match kind {
        Kind::Case(count) => count,
        _ => 0,
    };
    std::iter::once(None).chain((1..count).map(Some))
}

fn known(name: &str) -> Name {
    let own = THINGS.iter().map(|it| it.name).chain(ASKED);
    let mut own = own.filter(|it| *it == name);
    own.next().map_or_else(|| name.to_owned().into(), Cow::from)
}

/// For whoever writes the app.
impl fmt::Display for Can {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let part = |name: &str| name.strip_prefix("draw.").unwrap_or(name).to_owned();
        match self {
            Can::Run(op) => match OPS.get(usize::from(*op)) {
                Some(op) => write!(f, "the instruction {op:?}"),
                None => write!(f, "a newer instruction"),
            },
            Can::Hear(name) => write!(f, "`{}`", part(name)),
            Can::Take(name, at, case) => {
                let input =
                    told::thing(name).and_then(|it| it.inputs.iter().find(|it| it.at == *at));
                let of = part(name);
                match (input.map_or("", |it| it.name), case) {
                    ("", None) => write!(f, "a newer form of `{of}`"),
                    ("", Some(_)) => write!(f, "a newer choice of `{of}`"),
                    (input, None) => write!(f, "`{input}` of `{of}`"),
                    (input, Some(_)) => write!(f, "a newer choice for `{input}` of `{of}`"),
                }
            }
            Can::Look(id, slot, case) => {
                let name = FIELDS.get(usize::from(*id)).map_or("", |it| it.name);
                match (*id, *slot, case) {
                    _ if name.is_empty() => write!(f, "a newer look"),
                    (field::ABOVE_FLIGHTS, 0, None) => write!(f, "`{name}`"),
                    (_, 0, None) => write!(f, "the look `{name}`"),
                    (field::FILL, 1, None) => write!(f, "a shader for the look `{name}`"),
                    _ => write!(f, "a newer form of the look `{name}`"),
                }
            }
            Can::When(bit) => match WHENS.get(usize::from(*bit)) {
                Some(name) => write!(f, "the look for `{name}`"),
                None => write!(f, "a newer state for a look"),
            },
            Can::Set(id) => match Settings::default().fields().get(usize::from(*id)) {
                Some(field) => write!(f, "the setting `{}`", field.0),
                None => write!(f, "a newer setting"),
            },
            Can::AirAssets => write!(f, "pictures over the air"),
        }
    }
}

const _: () = assert!(SLOTS <= 256);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::told::{input, look_set, slot};
    use crate::{Effect, Tell, Type};

    fn tells(name: &str, inputs: &[(u16, u16, Option<Given>)]) -> BTreeSet<Can> {
        let input = |&(at, ty, given): &(u16, u16, _)| Input { at, ty, given };
        let module = Module {
            types: vec![Type::Int, Type::Text],
            effects: vec![Effect {
                name: name.into(),
                tells: true,
                inputs: vec![],
                results: vec![],
            }],
            tells: vec![Tell {
                to: To::Effect(0),
                inputs: inputs.iter().map(input).collect(),
            }],
            ..Module::default()
        };
        Can::used(&module)
    }

    #[test]
    fn a_module_uses_what_it_tells() {
        let used = tells(
            "draw.input",
            &[
                (input::VALUE, 1, None),
                (input::KEYBOARD, 0, Some(Given::Int(3))),
                (slot(field::WIDTH, 0), 0, Some(Given::Int(0))),
                (slot(field::HEIGHT, 0), 0, Some(Given::Zero)),
            ],
        );
        let of = || Name::from("draw.input");
        let want = [
            Can::Hear(of()),
            Can::Take(of(), input::VALUE, None),
            Can::Take(of(), input::KEYBOARD, None),
            Can::Take(of(), input::KEYBOARD, Some(3)),
            Can::Look(field::WIDTH, 0, None),
            Can::Look(field::HEIGHT, 0, None),
        ];
        assert_eq!(used, want.into());
        assert!(used.is_subset(Can::all()));
        let names: Vec<String> = used.iter().map(Can::to_string).collect();
        assert_eq!(
            names,
            [
                "`input`",
                "`value` of `input`",
                "`keyboard` of `input`",
                "a newer choice for `keyboard` of `input`",
                "the look `width`",
                "the look `height`",
            ]
        );
    }

    #[test]
    fn each_has_a_name_of_its_own() {
        let names: BTreeSet<String> = Can::all().iter().map(Can::key).collect();
        assert_eq!(names.len(), Can::all().len());
        for name in [
            "run SortL",
            "draw.input 3 4",
            "look width 0 3",
            "look blur",
            "when dark",
            "set display width",
        ] {
            assert!(names.contains(name), "{name}");
        }
        let words: BTreeSet<String> = Can::all().iter().map(Can::to_string).collect();
        assert!(
            words
                .iter()
                .all(|it| !it.is_empty() && !it.contains(|c: char| c.is_ascii_digit()))
        );
    }

    #[test]
    fn a_case_that_only_the_script_knows_can_be_any() {
        let used = tells("draw.image", &[(told::image::FIT, 0, None)]);
        let case = |it| Can::Take("draw.image".into(), told::image::FIT, Some(it));
        assert!(used.contains(&case(1)) && used.contains(&case(2)));
        assert!(!used.contains(&case(0)));
    }

    #[test]
    fn what_a_newer_drip_tells_is_missing_here() {
        let missing = |name, inputs: &[_]| {
            let used = tells(name, inputs);
            let missing: Vec<String> = (used.difference(Can::all()).map(Can::to_string)).collect();
            missing.join(", ")
        };
        assert_eq!(
            missing("draw.wheel", &[(2, 0, None)]),
            "`wheel`, a newer form of `wheel`"
        );
        assert_eq!(
            missing("draw.input", &[(200, 0, None)]),
            "a newer form of `input`"
        );
        assert_eq!(
            missing("draw.box", &[(slot(60, 0), 0, None)]),
            "a newer form of `box`"
        );
        let keyboard = (input::KEYBOARD, 0, Some(Given::Int(77)));
        assert_eq!(
            missing("draw.input", &[keyboard]),
            "a newer choice for `keyboard` of `input`"
        );
        let when = (look_set::WHEN, 0, Some(Given::Int(1 << 4 | 1 << 20)));
        assert_eq!(missing("look.set", &[when]), "a newer state for a look");
        // Plugins aren't part of the engine, and the values of a native view are its own matter.
        assert_eq!(missing("tell track.Track.event", &[(0, 1, None)]), "");
        assert_eq!(missing("draw.phone", &[(told::VALUES + 90, 1, None)]), "");
    }
}
