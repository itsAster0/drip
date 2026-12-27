//! Engine capability table generated from `language.drip` and module compatibility checks.

use std::collections::{BTreeMap, BTreeSet};

use drip_code::caps::{LOOK_IDS, OP_DEFS, SETTING_IDS, WHENS_BITS, look_by_id, when_by_bit};
use drip_code::needs::{WORKER, WORKER_GAVE, heard, without_hosts};
use drip_code::{Checked, Op};

include!(concat!(env!("OUT_DIR"), "/capabilities.rs"));

/// The capabilities that an engine build supports.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EngineCaps {
    pub ops: [bool; Op::COUNT as usize],
    pub whens: u64,
    pub looks: BTreeSet<u16>,
    pub settings: BTreeSet<u16>,
    pub caps: BTreeMap<String, u64>,
}

impl EngineCaps {
    /// Capabilities of the current engine binary.
    pub fn current() -> Self {
        let mut ops = [false; Op::COUNT as usize];
        for def in OP_DEFS {
            ops[def.op as usize] = true;
        }
        let mut whens = 0u64;
        for def in WHENS_BITS {
            whens |= 1u64 << def.bit;
        }
        let looks = LOOK_IDS.iter().map(|def| def.id).collect();
        let settings = SETTING_IDS.iter().map(|def| def.id).collect();
        let caps = ENGINE_CAPS
            .iter()
            .map(|&(name, digest)| (name.to_string(), digest))
            .collect();
        Self {
            ops,
            whens,
            looks,
            settings,
            caps,
        }
    }

    /// Refuses a module that uses any instruction, look ID, `Whens` bit, setting, or engine capability
    /// missing from or incompatible with this engine.
    pub fn check_module(&self, module: &Checked) -> Result<(), String> {
        for func in &module.funcs {
            for ins in &func.code {
                if !self.ops[ins.op as usize] {
                    return Err(
                        "this app does not support an instruction that the update uses; install a newer app from the store"
                            .into(),
                    );
                }
            }
        }

        let unknown_whens = module.needs.whens & !self.whens;
        if unknown_whens != 0 {
            let bit = unknown_whens.trailing_zeros() as u8;
            let what = when_by_bit(bit)
                .map(|def| format!("look state `{}`", def.name))
                .unwrap_or_else(|| "a look state".into());
            return Err(format!(
                "this app does not support {what} that the update uses; install a newer app from the store"
            ));
        }

        for &id in &module.needs.looks {
            if !self.looks.contains(&id) {
                let what = look_by_id(id)
                    .map(|def| format!("look field `{}`", def.name))
                    .unwrap_or_else(|| "a look field".into());
                return Err(format!(
                    "this app does not support {what} that the update uses; install a newer app from the store"
                ));
            }
        }

        for (id, _) in module.settings.custom_pairs() {
            if !self.settings.contains(&id) {
                return Err(
                    "this app does not support an app setting that the update uses; install a newer app from the store"
                        .into(),
                );
            }
        }

        for (name, digest) in &module.needs.caps {
            match self.caps.get(name) {
                None => {
                    return Err(format!(
                        "this app does not support `{name}` that the update uses; install a newer app from the store"
                    ));
                }
                Some(&ours) if ours != *digest => {
                    return Err(format!(
                        "`{name}` works differently in this app; install a newer app from the store"
                    ));
                }
                Some(_) => {}
            }
        }

        // Defense in depth: even if a forged module leaves `needs` empty, check its effects and language event starts.
        for effect in &module.effects {
            let (raw, _) = without_hosts(&effect.name);
            let cap = if raw.starts_with(WORKER) || raw == WORKER_GAVE {
                "worker"
            } else {
                raw
            };
            if is_engine_cap(cap) && !self.caps.contains_key(cap) {
                return Err(format!(
                    "this app does not support `{cap}` that the update uses; install a newer app from the store"
                ));
            }
        }

        for start in &module.starts {
            if let Some(event) = heard(&start.name)
                && is_engine_cap(event)
                && !self.caps.contains_key(event)
            {
                return Err(format!(
                    "this app does not support `{event}` that the update uses; install a newer app from the store"
                ));
            }
        }

        Ok(())
    }
}

/// Whether `name` is an engine or built-in language capability from `language.drip`.
pub fn is_engine_cap(name: &str) -> bool {
    ENGINE_CAPS
        .binary_search_by_key(&name, |&(cap, _)| cap)
        .is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use drip_code::{Effect, Func, Ins, Module, ModuleNeeds, Op, Type, check};

    fn sample_checked(needs: ModuleNeeds) -> Checked {
        let mut module = Module {
            types: vec![Type::Int],
            effects: vec![Effect {
                name: "draw.text".into(),
                tells: true,
                inputs: vec![0],
                results: vec![],
            }],
            funcs: vec![Func {
                inputs: 0,
                lent: vec![],
                results: vec![],
                regs: vec![0],
                code: vec![
                    Ins {
                        op: Op::Int,
                        a: 0,
                        b: 0,
                        c: 0,
                        k: 1,
                    },
                    Ins {
                        op: Op::Stop,
                        a: 0,
                        b: 0,
                        c: 0,
                        k: 0,
                    },
                ],
                pauses: false,
                sets: false,
                inside: false,
            }],
            needs,
            ..Module::default()
        };
        module.settings.memory = 256 * drip_code::settings::MB;
        check(module).unwrap()
    }

    #[test]
    fn generated_engine_caps_are_sorted_and_accept_matching_module() {
        assert!(!ENGINE_CAPS.is_empty());
        assert!(ENGINE_CAPS.windows(2).all(|w| w[0].0 < w[1].0));
        let full = EngineCaps::current();
        let draw_text = full.caps["draw.text"];
        let checked = sample_checked(ModuleNeeds {
            whens: 1 << 0,
            looks: vec![0, 12],
            caps: vec![("draw.text".into(), draw_text)],
        });
        assert!(full.check_module(&checked).is_ok());
    }

    #[test]
    fn check_module_refuses_missing_or_changed_capabilities_without_numbers() {
        let full = EngineCaps::current();
        let draw_text = full.caps["draw.text"];
        let checked = sample_checked(ModuleNeeds {
            whens: 1 << 0,
            looks: vec![0, 12],
            caps: vec![("draw.text".into(), draw_text)],
        });

        let assert_plain = |err: String| {
            assert!(
                !err.chars().any(|c| c.is_ascii_digit()),
                "error must not contain numbers or digests: {err}"
            );
        };

        // Missing op.
        let mut no_op = full.clone();
        no_op.ops[Op::Int as usize] = false;
        assert_plain(no_op.check_module(&checked).unwrap_err());

        // Missing when bit.
        let mut no_when = full.clone();
        no_when.whens &= !(1 << 0);
        assert_plain(no_when.check_module(&checked).unwrap_err());

        // Missing look ID.
        let mut no_look = full.clone();
        no_look.looks.remove(&12);
        assert_plain(no_look.check_module(&checked).unwrap_err());

        // Missing setting ID.
        let mut no_setting = full.clone();
        no_setting.settings.remove(&0);
        assert_plain(no_setting.check_module(&checked).unwrap_err());

        // Missing capability.
        let mut no_cap = full.clone();
        no_cap.caps.remove("draw.text");
        assert_plain(no_cap.check_module(&checked).unwrap_err());

        // Changed capability digest (shape change or meaning bump).
        let mut changed_cap = full.clone();
        *changed_cap.caps.get_mut("draw.text").unwrap() ^= 1;
        assert_plain(changed_cap.check_module(&checked).unwrap_err());

        // Forged module with empty `needs` still invokes `draw.text` -> refused.
        let forged = sample_checked(ModuleNeeds::default());
        assert_plain(no_cap.check_module(&forged).unwrap_err());
    }
}
