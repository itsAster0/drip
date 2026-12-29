//! A module as bytes, by `docs/module.md`.

use crate::settings::Settings;
use crate::{
    Case, Effect, Exported, Field, Func, FuncCase, Given, Input, Ins, Is, Module, ModuleNeeds, Of,
    Op, Part, Place, Record, Refused, Scope, ScopeState, Shape, Source, Start, Tell, To, Turn,
    Type, Values, Was,
};

const START: &[u8; 4] = b"DRIP";
/// Module container format version. Bumped only when the container framing itself changes,
/// not when an instruction, look field, setting, or engine effect is added.
pub const FORMAT: u32 = 19;
/// Trailing tagged section carrying engine capability needs.
const TAG_NEEDS: u8 = 1;
/// Trailing tagged section carrying exported pure functions for external callers.
const TAG_EXPORTS: u8 = 2;

/// Every instruction, at the place of its number.
pub const OPS: [Op; Op::COUNT as usize] = [
    Op::Int,
    Op::IntK,
    Op::Num,
    Op::Bool,
    Op::Text,
    Op::Move,
    Op::Take,
    Op::Lend,
    Op::AddI,
    Op::SubI,
    Op::MulI,
    Op::DivI,
    Op::RemI,
    Op::AddIK,
    Op::MulIK,
    Op::RemIK,
    Op::AddN,
    Op::SubN,
    Op::MulN,
    Op::DivN,
    Op::RemN,
    Op::ToNum,
    Op::Floor,
    Op::ScaleN,
    Op::MulAddN,
    Op::EqI,
    Op::LtI,
    Op::LeI,
    Op::EqN,
    Op::LtN,
    Op::LeN,
    Op::EqT,
    Op::LtT,
    Op::EqR,
    Op::Not,
    Op::Jump,
    Op::Back,
    Op::JumpIf,
    Op::JumpNot,
    Op::JumpLtI,
    Op::JumpLeI,
    Op::JumpLtIK,
    Op::Loop,
    Op::Some,
    Op::Nil,
    Op::JumpNil,
    Op::Call,
    Op::Ret,
    Op::Stop,
    Op::New,
    Op::NoRow,
    Op::GetF,
    Op::SetF,
    Op::NewL,
    Op::LenL,
    Op::GetL,
    Op::TryL,
    Op::GetLF,
    Op::Each,
    Op::SumF,
    Op::SetL,
    Op::Push,
    Op::Insert,
    Op::Append,
    Op::RemoveL,
    Op::SortL,
    Op::NewM,
    Op::LenM,
    Op::TryM,
    Op::SetM,
    Op::RemoveM,
    Op::KeyM,
    Op::Join,
    Op::JoinL,
    Op::LenT,
    Op::IntT,
    Op::NumT,
    Op::FindT,
    Op::CutT,
    Op::SplitT,
    Op::CharT,
    Op::CodesT,
    Op::ReadN,
    Op::GetS,
    Op::SetS,
    Op::KeyS,
    Op::Outer,
    Op::Current,
    Op::Open,
    Op::Close,
    Op::Ask,
    Op::Single,
    Op::Together,
    Op::Undo,
    Op::Quit,
    Op::Forget,
    Op::NewF,
    Op::CallF,
    Op::AddF,
    Op::AddS,
    Op::MoveW,
    Op::TakeW,
    Op::LendW,
    Op::Tell,
    Op::Now,
];

const _: () = {
    let mut at = 0;
    while at < OPS.len() {
        assert!(OPS[at] as usize == at);
        at += 1;
    }
};

/// The length of each list has to fit in 32 bits.
pub fn encode(module: &Module) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend(START);
    out.extend(FORMAT.to_le_bytes());
    list(&mut out, &module.types, |out, t| {
        let (case, x, y) = match *t {
            Type::Int => (0, 0, 0),
            Type::Num => (1, 0, 0),
            Type::Bool => (2, 0, 0),
            Type::Text => (3, 0, 0),
            Type::List(item) => (4, item, 0),
            Type::Map(key, value) => (5, key, value),
            Type::Record(r) => (6, r, 0),
            Type::Opt(t) => (7, t, 0),
            Type::Scope(kind) => (8, kind, 0),
            Type::Func(of) => (9, of, 0),
        };
        out.push(case);
        u16_out(out, &x);
        u16_out(out, &y);
    });
    list(&mut out, &module.records, |out, r| {
        text(out, &r.name);
        list(out, &r.fields, u16_out);
    });
    list(&mut out, &module.values, |out, it| {
        text(out, &it.name);
        list(out, &it.inputs, u16_out);
        list(out, &it.lent, |out, lent| out.push(u8::from(*lent)));
        list(out, &it.results, u16_out);
        list(out, &it.cases, |out, case| {
            u32_out(out, &case.func);
            maybe(out, case.takes.as_ref(), u16_out);
        });
    });
    list(&mut out, &module.scopes, |out, scope| {
        text(out, &scope.name);
        u16_out(out, &scope.parent);
        list(out, &scope.key, u16_out);
        out.push(scope.many.into());
    });
    list(&mut out, &module.states, |out, state| {
        u16_out(out, &state.scope);
        text(out, &state.name);
        text(out, &state.means);
        maybe(out, state.saved.as_ref(), u16_out);
        out.push(u8::from(state.private));
        out.push(state.place as u8);
        u32_out(out, &state.first);
    });
    list(&mut out, &module.shapes, |out, shape| {
        list(out, &shape.slots, u16_out);
        match &shape.is {
            Is::Plain(name) => {
                out.push(0);
                text(out, name);
            }
            Is::List(item) => {
                out.push(1);
                u16_out(out, item);
            }
            Is::Map(key, value) => {
                out.push(2);
                u16_out(out, key);
                u16_out(out, value);
            }
            Is::Maybe(of) => {
                out.push(3);
                u16_out(out, of);
            }
            Is::Record { name, fields } => {
                out.push(4);
                text(out, name);
                list(out, fields, |out, field| {
                    text(out, &field.name);
                    u16_out(out, &field.shape);
                    maybe(out, field.default.as_ref(), u32_out);
                });
            }
            Is::Enum { name, error, cases } => {
                out.push(5);
                text(out, name);
                out.push(u8::from(*error));
                list(out, cases, |out, case| {
                    text(out, &case.name);
                    list(out, &case.values, |out, part| {
                        u16_out(out, &part.shape);
                        list(out, &part.slots, |out, slot| out.push(*slot));
                    });
                });
            }
        }
    });
    list(&mut out, &module.effects, |out, effect| {
        text(out, &effect.name);
        out.push(effect.tells.into());
        list(out, &effect.inputs, u16_out);
        list(out, &effect.results, u16_out);
    });
    list(&mut out, &module.tells, |out, tell| {
        let (kind, at) = match tell.to {
            To::Effect(at) => (0, at),
            To::Start(at) => (1, at),
        };
        out.push(kind);
        u32_out(out, &at);
        list(out, &tell.inputs, |out, input| {
            u16_out(out, &input.at);
            u16_out(out, &input.ty);
            match input.given {
                None => out.push(0),
                Some(Given::Zero) => out.push(1),
                Some(Given::Bool(is)) => out.push(2 + u8::from(is)),
                Some(Given::Int(n)) => match i32::try_from(n) {
                    Ok(n) => {
                        out.push(4);
                        out.extend(n.to_le_bytes());
                    }
                    Err(_) => {
                        out.push(5);
                        out.extend(n.to_le_bytes());
                    }
                },
                Some(Given::Num(n)) => {
                    out.push(6);
                    out.extend(n.to_bits().to_le_bytes());
                }
                Some(Given::Text(at)) => {
                    out.push(7);
                    u32_out(out, &at);
                }
                Some(Given::Start(at)) => {
                    out.push(8);
                    u32_out(out, &at);
                }
            }
        });
    });
    list(&mut out, &module.starts, |out, start| {
        text(out, &start.name);
        u32_out(out, &start.func);
        out.push(start.after.into());
        out.push(start.every.into());
    });
    list(&mut out, &module.sources, |out, source| {
        for at in [source.fetch, source.value, source.updated] {
            u32_out(out, &at);
        }
        u32_out(out, &source.old);
        u32_out(out, &source.loading);
        u32_out(out, &source.error);
        for at in [source.fresh, source.keep] {
            u32_out(out, &at.map_or(0, |at| at.wrapping_add(1)));
        }
        list(out, &source.changed, u32_out);
    });
    list(&mut out, &module.groups, |out, parts| {
        list(out, parts, u32_out);
    });
    list(&mut out, &module.was, |out, was| {
        let (case, at) = match was.of {
            Of::Scope(kind) => (0, kind.into()),
            Of::State(at) => (1, at),
        };
        out.push(case);
        u32_out(out, &at);
        text(out, &was.name);
        maybe(out, was.turn.as_ref(), |out, turn| {
            u16_out(out, &turn.shape);
            u32_out(out, &turn.func);
        });
    });
    list(&mut out, &module.ints, |out, n| out.extend(n.to_le_bytes()));
    list(&mut out, &module.nums, |out, n| {
        out.extend(n.to_bits().to_le_bytes());
    });
    list(&mut out, &module.texts, |out, it| text(out, it));
    list(&mut out, &module.funcs, |out, f| {
        out.push(f.inputs);
        out.extend([f.pauses, f.sets, f.inside].map(u8::from));
        list(out, &f.lent, |out, lent| out.push(u8::from(*lent)));
        list(out, &f.results, u16_out);
        list(out, &f.regs, u16_out);
        list(out, &f.code, |out, ins| {
            out.extend([ins.op as u8, ins.a, ins.b, ins.c]);
            out.extend(ins.k.to_le_bytes());
        });
    });
    let custom = module.settings.custom_pairs();
    list(&mut out, &custom, |out, (id, value)| {
        u16_out(out, id);
        u32_out(out, value);
    });
    if !module.needs.is_empty() {
        let mut body = Vec::new();
        body.extend(module.needs.whens.to_le_bytes());
        list(&mut body, &module.needs.looks, u16_out);
        list(&mut body, &module.needs.caps, |out, (name, digest)| {
            text(out, name);
            out.extend(digest.to_le_bytes());
        });
        out.push(TAG_NEEDS);
        out.extend(fits!(body.len(), u32).to_le_bytes());
        out.extend(body);
    }
    if !module.exports.is_empty() {
        let mut body = Vec::new();
        list(&mut body, &module.exports, |out, exp| {
            text(out, &exp.name);
            u32_out(out, &exp.start);
            list(out, &exp.inputs, |out, (name, shape)| {
                text(out, name);
                u16_out(out, shape);
            });
            maybe(out, exp.result.as_ref(), u16_out);
            maybe(out, exp.error.as_ref(), u16_out);
        });
        out.push(TAG_EXPORTS);
        out.extend(fits!(body.len(), u32).to_le_bytes());
        out.extend(body);
    }
    out
}

fn u16_out(out: &mut Vec<u8>, n: &u16) {
    out.extend(n.to_le_bytes());
}

fn u32_out(out: &mut Vec<u8>, n: &u32) {
    out.extend(n.to_le_bytes());
}

fn maybe<T>(out: &mut Vec<u8>, value: Option<&T>, write: impl Fn(&mut Vec<u8>, &T)) {
    out.push(value.is_some().into());
    if let Some(value) = value {
        write(out, value);
    }
}

fn text(out: &mut Vec<u8>, text: &str) {
    list(out, text.as_bytes(), |out, byte| out.push(*byte));
}

fn list<T>(out: &mut Vec<u8>, items: &[T], mut item: impl FnMut(&mut Vec<u8>, &T)) {
    out.extend(fits!(items.len(), u32).to_le_bytes());
    for one in items {
        item(out, one);
    }
}

/// Whether this is a module of an older format. Nothing here can read more of it, and only an engine of its time runs it.
pub fn is_older(bytes: &[u8]) -> bool {
    let version = bytes.strip_prefix(START).and_then(|it| it.first_chunk());
    version.is_some_and(|it| u32::from_le_bytes(*it) < FORMAT)
}

/// Reads what `encode` wrote. It only looks at the bytes; `check` looks at what they mean.
pub fn decode(bytes: &[u8]) -> Result<Module, Refused> {
    let mut r = Reader { bytes, at: 0 };
    if r.take()? != *START {
        return Err(r.refused("this isn't a module"));
    }
    if r.u32()? != FORMAT {
        return Err(r.refused("the version is unknown"));
    }
    // The fields are read in the order in which they are written here.
    let module = Module {
        types: r.list(5, Reader::type_entry)?,
        records: r.list(8, |r| {
            Ok(Record {
                name: r.text()?,
                fields: r.list(2, Reader::u16)?,
            })
        })?,
        values: r.list(20, |r| {
            Ok(Values {
                name: r.text()?,
                inputs: r.list(2, Reader::u16)?,
                lent: r.list(1, Reader::bool)?,
                results: r.list(2, Reader::u16)?,
                cases: r.list(5, |r| {
                    Ok(FuncCase {
                        func: r.u32()?,
                        takes: r.maybe(Reader::u16)?,
                    })
                })?,
            })
        })?,
        scopes: r.list(11, |r| {
            Ok(Scope {
                name: r.text()?,
                parent: r.u16()?,
                key: r.list(2, Reader::u16)?,
                many: r.bool()?,
            })
        })?,
        states: r.list(17, |r| {
            Ok(ScopeState {
                scope: r.u16()?,
                name: r.text()?,
                means: r.text()?,
                saved: r.maybe(Reader::u16)?,
                private: r.bool()?,
                place: r.place()?,
                first: r.u32()?,
            })
        })?,
        shapes: r.list(7, |r| {
            Ok(Shape {
                slots: r.list(2, Reader::u16)?,
                is: r.is()?,
            })
        })?,
        effects: r.list(13, |r| {
            Ok(Effect {
                name: r.text()?,
                tells: r.bool()?,
                inputs: r.list(2, Reader::u16)?,
                results: r.list(2, Reader::u16)?,
            })
        })?,
        tells: r.list(9, |r| {
            Ok(Tell {
                to: r.to()?,
                inputs: r.list(5, |r| {
                    Ok(Input {
                        at: r.u16()?,
                        ty: r.u16()?,
                        given: r.given()?,
                    })
                })?,
            })
        })?,
        starts: r.list(10, |r| {
            Ok(Start {
                name: r.text()?,
                func: r.u32()?,
                after: r.bool()?,
                every: r.bool()?,
            })
        })?,
        sources: r.list(36, |r| {
            Ok(Source {
                fetch: r.u32()?,
                value: r.u32()?,
                updated: r.u32()?,
                old: r.u32()?,
                loading: r.u32()?,
                error: r.u32()?,
                fresh: r.u32()?.checked_sub(1),
                keep: r.u32()?.checked_sub(1),
                changed: r.list(4, Reader::u32)?,
            })
        })?,
        groups: r.list(4, |r| r.list(4, Reader::u32))?,
        was: r.list(10, |r| {
            let (is_state, at) = (r.bool()?, r.u32()?);
            let kind = u16::try_from(at).map(Of::Scope);
            Ok(Was {
                of: match is_state {
                    true => Of::State(at),
                    false => kind.map_err(|_| r.refused("there is no such kind of scope"))?,
                },
                name: r.text()?,
                turn: r.maybe(|r| {
                    Ok(Turn {
                        shape: r.u16()?,
                        func: r.u32()?,
                    })
                })?,
            })
        })?,
        ints: r.list(8, |r| Ok(i64::from_le_bytes(r.take()?)))?,
        nums: r.list(8, |r| Ok(f64::from_bits(u64::from_le_bytes(r.take()?))))?,
        texts: r.list(4, Reader::text)?,
        funcs: r.list(20, Reader::func)?,
        settings: {
            let pairs = r.list(6, |r| Ok((r.u16()?, r.u32()?)))?;
            let mut settings = Settings::default();
            let mut prev: Option<u16> = None;
            for (id, value) in pairs {
                if prev.is_some_and(|last| id <= last) {
                    return Err(r.refused("settings aren't in order"));
                }
                prev = Some(id);
                settings
                    .set_by_id(id, value)
                    .map_err(|why| r.refused(why))?;
            }
            settings
        },
        needs: ModuleNeeds::default(),
        exports: Vec::new(),
    };
    let mut module = module;
    let mut seen_needs = false;
    let mut seen_exports = false;
    while r.at < bytes.len() {
        let [tag] = r.take()?;
        let len = r.u32()? as usize;
        if len > bytes.len() - r.at {
            return Err(r.refused("a section is longer than the bytes"));
        }
        let mut sub = Reader {
            bytes: &bytes[r.at..r.at + len],
            at: 0,
        };
        r.at += len;
        match tag {
            TAG_NEEDS => {
                if seen_needs {
                    return Err(r.refused("a section is there twice"));
                }
                seen_needs = true;
                let whens = u64::from_le_bytes(sub.take()?);
                let looks = sub.list(2, Reader::u16)?;
                if !looks.windows(2).all(|w| w[0] < w[1]) {
                    return Err(sub.refused("looks aren't in order"));
                }
                let caps = sub.list(12, |r| Ok((r.text()?, u64::from_le_bytes(r.take()?))))?;
                if !caps.windows(2).all(|w| w[0].0 < w[1].0) {
                    return Err(sub.refused("capabilities aren't in order"));
                }
                if sub.at != len {
                    return Err(sub.refused("something follows a section"));
                }
                module.needs = ModuleNeeds { whens, looks, caps };
            }
            TAG_EXPORTS => {
                if seen_exports {
                    return Err(r.refused("a section is there twice"));
                }
                seen_exports = true;
                let exports = sub.list(14, |r| {
                    Ok(Exported {
                        name: r.text()?,
                        start: r.u32()?,
                        inputs: r.list(6, |r| Ok((r.text()?, r.u16()?)))?,
                        result: r.maybe(Reader::u16)?,
                        error: r.maybe(Reader::u16)?,
                    })
                })?;
                if !exports.windows(2).all(|w| w[0].name < w[1].name) {
                    return Err(sub.refused("exports aren't in order"));
                }
                if sub.at != len {
                    return Err(sub.refused("something follows a section"));
                }
                module.exports = exports;
            }
            _ => return Err(r.refused("a section is unknown")),
        }
    }
    Ok(module)
}

struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl Reader<'_> {
    fn refused(&self, why: &'static str) -> Refused {
        Refused {
            func: 0,
            at: self.at,
            why,
        }
    }

    fn take<const N: usize>(&mut self) -> Result<[u8; N], Refused> {
        let Some(chunk) = self.bytes[self.at..].first_chunk() else {
            return Err(self.refused("the bytes end too early"));
        };
        self.at += N;
        Ok(*chunk)
    }

    fn u16(&mut self) -> Result<u16, Refused> {
        self.take().map(u16::from_le_bytes)
    }

    fn u32(&mut self) -> Result<u32, Refused> {
        self.take().map(u32::from_le_bytes)
    }

    /// The length of a list whose items take at least `least` bytes each. So a wrong length can't reserve much memory.
    fn len(&mut self, least: usize) -> Result<usize, Refused> {
        let len = self.u32()? as usize;
        if len > (self.bytes.len() - self.at) / least {
            return Err(self.refused("a list is longer than the bytes"));
        }
        Ok(len)
    }

    fn list<T>(
        &mut self,
        least: usize,
        mut item: impl FnMut(&mut Self) -> Result<T, Refused>,
    ) -> Result<Vec<T>, Refused> {
        let len = self.len(least)?;
        let mut items = Vec::with_capacity(len);
        for _ in 0..len {
            items.push(item(self)?);
        }
        Ok(items)
    }

    fn type_entry(&mut self) -> Result<Type, Refused> {
        let [case] = self.take()?;
        let (x, y) = (self.u16()?, self.u16()?);
        Ok(match (case, x, y) {
            (0, 0, 0) => Type::Int,
            (1, 0, 0) => Type::Num,
            (2, 0, 0) => Type::Bool,
            (3, 0, 0) => Type::Text,
            (4, item, 0) => Type::List(item),
            (5, key, value) => Type::Map(key, value),
            (6, r, 0) => Type::Record(r),
            (7, t, 0) => Type::Opt(t),
            (8, kind, 0) => Type::Scope(kind),
            (9, of, 0) => Type::Func(of),
            (0..=9, ..) => return Err(self.refused("an unused part of a type isn't 0")),
            _ => return Err(self.refused("a type is unknown")),
        })
    }

    fn text(&mut self) -> Result<String, Refused> {
        let len = self.len(1)?;
        let Ok(text) = str::from_utf8(&self.bytes[self.at..self.at + len]) else {
            return Err(self.refused("a text isn't UTF-8"));
        };
        self.at += len;
        Ok(text.into())
    }

    fn func(&mut self) -> Result<Func, Refused> {
        let [inputs] = self.take()?;
        Ok(Func {
            inputs,
            pauses: self.bool()?,
            sets: self.bool()?,
            inside: self.bool()?,
            lent: self.list(1, Self::bool)?,
            results: self.list(2, Self::u16)?,
            regs: self.list(2, Self::u16)?,
            code: self.list(8, Self::ins)?,
        })
    }

    fn to(&mut self) -> Result<To, Refused> {
        let [kind] = self.take()?;
        let at = self.u32()?;
        match kind {
            0 => Ok(To::Effect(at)),
            1 => Ok(To::Start(at)),
            _ => Err(self.refused("something is told to nobody known")),
        }
    }

    fn given(&mut self) -> Result<Option<Given>, Refused> {
        let [kind] = self.take()?;
        Ok(Some(match kind {
            0 => return Ok(None),
            1 => Given::Zero,
            2 | 3 => Given::Bool(kind == 3),
            4 => Given::Int(i32::from_le_bytes(self.take()?).into()),
            5 => {
                let n = i64::from_le_bytes(self.take()?);
                // Each value has one form, so that the same module has the same bytes.
                if i32::try_from(n).is_ok() {
                    return Err(self.refused("a small number is written as a large one"));
                }
                Given::Int(n)
            }
            6 => Given::Num(f64::from_bits(u64::from_le_bytes(self.take()?))),
            7 => Given::Text(self.u32()?),
            8 => Given::Start(self.u32()?),
            _ => return Err(self.refused("an input is of an unknown kind")),
        }))
    }

    fn is(&mut self) -> Result<Is, Refused> {
        Ok(match self.take()? {
            [0] => Is::Plain(self.text()?),
            [1] => Is::List(self.u16()?),
            [2] => Is::Map(self.u16()?, self.u16()?),
            [3] => Is::Maybe(self.u16()?),
            [4] => Is::Record {
                name: self.text()?,
                fields: self.list(7, |r| {
                    Ok(Field {
                        name: r.text()?,
                        shape: r.u16()?,
                        default: r.maybe(Self::u32)?,
                    })
                })?,
            },
            [5] => Is::Enum {
                name: self.text()?,
                error: self.bool()?,
                cases: self.list(8, |r| {
                    Ok(Case {
                        name: r.text()?,
                        values: r.list(6, |r| {
                            Ok(Part {
                                shape: r.u16()?,
                                slots: r.list(1, |r| r.take().map(|[slot]| slot))?,
                            })
                        })?,
                    })
                })?,
            },
            _ => return Err(self.refused("a shape is unknown")),
        })
    }

    fn maybe<T>(
        &mut self,
        read: impl FnOnce(&mut Self) -> Result<T, Refused>,
    ) -> Result<Option<T>, Refused> {
        let there = self.bool()?;
        there.then(|| read(self)).transpose()
    }

    fn bool(&mut self) -> Result<bool, Refused> {
        match self.take()? {
            [0] => Ok(false),
            [1] => Ok(true),
            _ => Err(self.refused("a yes or no isn't 1 or 0")),
        }
    }

    fn place(&mut self) -> Result<Place, Refused> {
        let [place] = self.take()?;
        let place = Place::ALL.get(usize::from(place)).copied();
        place.ok_or_else(|| self.refused("a place for saved values is unknown"))
    }

    fn ins(&mut self) -> Result<Ins, Refused> {
        let [op, a, b, c] = self.take()?;
        let Some(&op) = OPS.get(usize::from(op)) else {
            return Err(self.refused("an instruction is unknown"));
        };
        let k = i32::from_le_bytes(self.take()?);
        Ok(Ins { op, a, b, c, k })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Module {
        Module {
            settings: Settings::default(),
            needs: ModuleNeeds::default(),
            exports: Vec::new(),
            types: vec![
                Type::Int,
                Type::Num,
                Type::Bool,
                Type::Text,
                Type::List(1),
                Type::Map(3, 0x1234),
                Type::Record(1),
                Type::Opt(3),
                Type::Scope(0x0203),
                Type::Func(0x0102),
            ],
            records: vec![
                Record {
                    name: "".into(),
                    fields: vec![],
                },
                Record {
                    name: "Kurs é".into(),
                    fields: vec![0, 6],
                },
            ],
            values: vec![Values {
                name: "() -> nil a 1()".into(),
                inputs: vec![0, 4],
                lent: vec![false, true],
                results: vec![3],
                cases: vec![
                    FuncCase {
                        func: 0x0102_0304,
                        takes: Some(0x0102),
                    },
                    FuncCase {
                        func: 1,
                        takes: None,
                    },
                ],
            }],
            scopes: vec![Scope {
                name: "Account".into(),
                parent: 7,
                key: vec![3, 0x0102],
                many: false,
            }],
            states: vec![ScopeState {
                scope: 1,
                name: "login".into(),
                means: "Login?".into(),
                saved: Some(0x0102),
                private: true,
                place: Place::Cache,
                first: 0x0102_0304,
            }],
            shapes: shapes(),
            effects: vec![Effect {
                name: "http.get".into(),
                tells: false,
                inputs: vec![3],
                results: vec![2, 3],
            }],
            tells: vec![
                Tell {
                    to: To::Effect(0x0102_0304),
                    inputs: [
                        None,
                        Some(Given::Zero),
                        Some(Given::Int(-5)),
                        Some(Given::Int(i64::MIN)),
                        Some(Given::Num(-0.5)),
                        Some(Given::Bool(false)),
                        Some(Given::Bool(true)),
                        Some(Given::Text(0x0102_0304)),
                        Some(Given::Start(0x0102_0304)),
                    ]
                    .into_iter()
                    .zip(0x0102..)
                    .map(|(given, at)| Input {
                        at,
                        ty: 0x0304,
                        given,
                    })
                    .collect(),
                },
                Tell {
                    to: To::Start(5),
                    inputs: vec![],
                },
            ],
            starts: vec![
                Start {
                    name: "tap".into(),
                    func: 1,
                    after: false,
                    every: false,
                },
                Start {
                    name: "change".into(),
                    func: 2,
                    after: true,
                    every: false,
                },
                Start {
                    name: "tick".into(),
                    func: 3,
                    after: false,
                    every: true,
                },
            ],
            sources: vec![Source {
                fetch: 1,
                value: 2,
                updated: 3,
                old: 4,
                loading: 0x0102_0304,
                error: 5,
                fresh: None,
                keep: Some(0),
                changed: vec![0x0102_0304],
            }],
            groups: vec![vec![], vec![1, 0x0102_0304]],
            was: vec![
                Was {
                    of: Of::Scope(1),
                    name: "User".into(),
                    turn: None,
                },
                Was {
                    of: Of::State(0x0102_0304),
                    name: "sign_in".into(),
                    turn: Some(Turn {
                        shape: 0x0102,
                        func: 0x0102_0304,
                    }),
                },
            ],
            ints: vec![i64::MIN, -1],
            nums: vec![-0.0, f64::INFINITY],
            texts: vec!["".into(), "é🙂".into()],
            funcs: vec![
                Func {
                    inputs: 2,
                    lent: vec![false, true],
                    results: vec![3, 0x0102],
                    regs: vec![0, 0x0102],
                    code: OPS
                        .iter()
                        .map(|&op| Ins {
                            op,
                            a: 1,
                            b: 2,
                            c: 255,
                            k: -2,
                        })
                        .collect(),
                    pauses: true,
                    sets: false,
                    inside: true,
                },
                Func {
                    inputs: 0,
                    lent: vec![],
                    results: vec![],
                    regs: vec![],
                    code: vec![],
                    pauses: false,
                    sets: true,
                    inside: false,
                },
            ],
        }
    }

    /// One of each kind.
    fn shapes() -> Vec<Shape> {
        let shape = |slots: &[u16], is| Shape {
            slots: slots.to_vec(),
            is,
        };
        let field = |name: &str, shape, default| Field {
            name: name.into(),
            shape,
            default,
        };
        vec![
            shape(&[4], Is::Plain("int".into())),
            shape(&[], Is::List(5)),
            shape(&[], Is::Map(5, 6)),
            shape(&[], Is::Maybe(5)),
            shape(
                &[],
                Is::Record {
                    name: "R".into(),
                    fields: vec![field("a", 5, None), field("b", 6, Some(7))],
                },
            ),
            shape(
                &[],
                Is::Enum {
                    name: "E".into(),
                    error: true,
                    cases: vec![Case {
                        name: "C".into(),
                        values: vec![Part {
                            shape: 5,
                            slots: vec![2, 3],
                        }],
                    }],
                },
            ),
        ]
    }

    /// An empty module: the start and its empty lists.
    fn empty() -> Vec<u8> {
        encode(&Module::default())
    }

    fn why(bytes: &[u8]) -> &'static str {
        decode(bytes).expect_err("it was accepted").why
    }

    #[test]
    fn gives_the_same_module_back() {
        assert_eq!(decode(&encode(&sample())), Ok(sample()));
        let nan = Module {
            nums: vec![f64::from_bits(0x7ff8_0000_0000_0123)],
            ..Module::default()
        };
        let back = decode(&encode(&nan)).unwrap();
        assert_eq!(back.nums[0].to_bits(), 0x7ff8_0000_0000_0123);
    }

    /// Written by hand from `docs/module.md`, so a mistake that `encode` and `decode` share shows up.
    #[test]
    fn has_the_bytes_of_the_document() {
        let module = Module {
            settings: Settings::default(),
            needs: ModuleNeeds::default(),
            exports: Vec::new(),
            types: vec![Type::Map(3, 0x0102)],
            records: vec![Record {
                name: "R".into(),
                fields: vec![5],
            }],
            values: vec![Values {
                name: "f".into(),
                inputs: vec![0x0102],
                lent: vec![true],
                results: vec![3],
                cases: vec![
                    FuncCase {
                        func: 0x0102_0304,
                        takes: Some(0x0506),
                    },
                    FuncCase {
                        func: 7,
                        takes: None,
                    },
                ],
            }],
            scopes: vec![Scope {
                name: "A".into(),
                parent: 0x0102,
                key: vec![3],
                many: true,
            }],
            states: vec![ScopeState {
                scope: 0x0102,
                name: "s".into(),
                means: "m".into(),
                saved: Some(0x0102),
                private: true,
                place: Place::Cache,
                first: 3,
            }],
            shapes: shapes(),
            effects: vec![Effect {
                name: "e".into(),
                tells: false,
                inputs: vec![1],
                results: vec![2],
            }],
            tells: vec![Tell {
                to: To::Start(7),
                inputs: vec![
                    Input {
                        at: 1,
                        ty: 2,
                        given: Some(Given::Bool(true)),
                    },
                    Input {
                        at: 3,
                        ty: 4,
                        given: Some(Given::Int(-2)),
                    },
                    Input {
                        at: 5,
                        ty: 6,
                        given: None,
                    },
                ],
            }],
            starts: vec![Start {
                name: "t".into(),
                func: 4,
                after: true,
                every: false,
            }],
            sources: vec![Source {
                fetch: 1,
                value: 2,
                updated: 3,
                old: 4,
                loading: 5,
                error: 7,
                fresh: Some(6),
                keep: None,
                changed: vec![8],
            }],
            groups: vec![vec![6]],
            was: vec![
                Was {
                    of: Of::Scope(1),
                    name: "O".into(),
                    turn: None,
                },
                Was {
                    of: Of::State(2),
                    name: "o".into(),
                    turn: Some(Turn { shape: 3, func: 4 }),
                },
            ],
            ints: vec![-2],
            nums: vec![1.0],
            texts: vec!["é".into()],
            funcs: vec![Func {
                inputs: 1,
                lent: vec![true],
                results: vec![0x0102, 5],
                regs: vec![7],
                code: vec![Ins {
                    op: Op::IntK,
                    a: 2,
                    b: 3,
                    c: 4,
                    k: -1,
                }],
                pauses: true,
                sets: false,
                inside: true,
            }],
        };
        let bytes: &[&[u8]] = &[
            b"DRIP\x13\0\0\0",
            b"\x01\0\0\0\x05\x03\0\x02\x01",
            b"\x01\0\0\0\x01\0\0\0R\x01\0\0\0\x05\0",
            b"\x01\0\0\0\x01\0\0\0f\x01\0\0\0\x02\x01\x01\0\0\0\x01\x01\0\0\0\x03\0",
            b"\x02\0\0\0\x04\x03\x02\x01\x01\x06\x05\x07\0\0\0\0",
            b"\x01\0\0\0\x01\0\0\0A\x02\x01\x01\0\0\0\x03\0\x01",
            b"\x01\0\0\0\x02\x01\x01\0\0\0s\x01\0\0\0m\x01\x02\x01\x01\x02\x03\0\0\0",
            b"\x06\0\0\0",
            b"\x01\0\0\0\x04\0\x00\x03\0\0\0int",
            b"\0\0\0\0\x01\x05\0",
            b"\0\0\0\0\x02\x05\0\x06\0",
            b"\0\0\0\0\x03\x05\0",
            b"\0\0\0\0\x04\x01\0\0\0R\x02\0\0\0",
            b"\x01\0\0\0a\x05\0\0",
            b"\x01\0\0\0b\x06\0\x01\x07\0\0\0",
            b"\0\0\0\0\x05\x01\0\0\0E\x01\x01\0\0\0",
            b"\x01\0\0\0C\x01\0\0\0\x05\0\x02\0\0\0\x02\x03",
            b"\x01\0\0\0\x01\0\0\0e\0\x01\0\0\0\x01\0\x01\0\0\0\x02\0",
            b"\x01\0\0\0\x01\x07\0\0\0\x03\0\0\0",
            b"\x01\0\x02\0\x03\x03\0\x04\0\x04\xfe\xff\xff\xff\x05\0\x06\0\0",
            b"\x01\0\0\0\x01\0\0\0t\x04\0\0\0\x01\0",
            b"\x01\0\0\0\x01\0\0\0\x02\0\0\0\x03\0\0\0\x04\0\0\0\x05\0\0\0",
            b"\x07\0\0\0",
            b"\x07\0\0\0\0\0\0\0\x01\0\0\0\x08\0\0\0",
            b"\x01\0\0\0\x01\0\0\0\x06\0\0\0",
            b"\x02\0\0\0\0\x01\0\0\0\x01\0\0\0O\0",
            b"\x01\x02\0\0\0\x01\0\0\0o\x01\x03\0\x04\0\0\0",
            b"\x01\0\0\0\xfe\xff\xff\xff\xff\xff\xff\xff",
            b"\x01\0\0\0\0\0\0\0\0\0\xf0\x3f",
            b"\x01\0\0\0\x02\0\0\0\xc3\xa9",
            b"\x01\0\0\0\x01\x01\0\x01",
            b"\x01\0\0\0\x01",
            b"\x02\0\0\0\x02\x01\x05\0",
            b"\x01\0\0\0\x07\0",
            b"\x01\0\0\0\x01\x02\x03\x04\xff\xff\xff\xff",
            b"\0\0\0\0",
        ];
        assert_eq!(encode(&module), bytes.concat());
    }

    #[test]
    fn the_document_has_every_number() {
        let doc = include_str!("../../../docs/module.md");
        let (_, numbers) = doc.split_once("## Numbers of the instructions").unwrap();
        let (numbers, _) = numbers.split_once("\n## ").unwrap();
        for op in OPS {
            assert!(
                numbers.contains(&format!("`{op:?}` {},", op as u8)),
                "{op:?}"
            );
        }
        assert_eq!(numbers.matches(',').count(), OPS.len());
    }

    #[test]
    fn refuses_bytes_that_are_cut_or_go_on() {
        let mut with_needs = sample();
        with_needs.settings.memory = 256 * crate::settings::MB;
        with_needs.needs = ModuleNeeds {
            whens: 0b101,
            looks: vec![0, 12, 41],
            caps: vec![
                ("draw.text".into(), 0x0102_0304_0506_0708),
                ("look.pad".into(), 0x1122_3344_5566_7788),
            ],
        };
        assert_eq!(decode(&encode(&with_needs)), Ok(with_needs.clone()));
        let section_start = encode(&Module {
            needs: ModuleNeeds::default(),
            ..with_needs.clone()
        })
        .len();
        for bytes in [encode(&sample()), encode(&with_needs)] {
            for end in 0..bytes.len() {
                if bytes.len() > section_start && end == section_start {
                    let without_needs = decode(&bytes[..end]).unwrap();
                    assert!(without_needs.needs.is_empty());
                } else {
                    assert!(decode(&bytes[..end]).is_err(), "{end}");
                }
            }
            let more = [&bytes[..], &[0]].concat();
            assert_eq!(why(&more), "the bytes end too early");
            let unknown_tag = [&bytes[..], &[99, 0, 0, 0, 0]].concat();
            assert_eq!(why(&unknown_tag), "a section is unknown");
        }
        // Duplicate `needs` section is refused.
        let mut dup = encode(&with_needs);
        let section = dup[section_start..].to_vec();
        dup.extend_from_slice(&section);
        assert_eq!(why(&dup), "a section is there twice");
        // Trailing byte inside `needs` section is refused.
        let mut extra = encode(&with_needs);
        let len_at = section_start + 1;
        let len = u32::from_le_bytes(extra[len_at..len_at + 4].try_into().unwrap());
        extra[len_at..len_at + 4].copy_from_slice(&(len + 1).to_le_bytes());
        extra.push(0);
        assert_eq!(why(&extra), "something follows a section");
        // Out-of-order looks and caps in `needs` are refused.
        let bad_looks = Module {
            needs: ModuleNeeds {
                whens: 0,
                looks: vec![12, 5],
                caps: vec![],
            },
            ..Module::default()
        };
        assert_eq!(why(&encode(&bad_looks)), "looks aren't in order");
        let bad_caps = Module {
            needs: ModuleNeeds {
                whens: 0,
                looks: vec![],
                caps: vec![("b".into(), 1), ("a".into(), 2)],
            },
            ..Module::default()
        };
        assert_eq!(why(&encode(&bad_caps)), "capabilities aren't in order");
    }

    #[test]
    fn refuses_wrong_bytes() {
        let set = |at: usize, new: &[u8]| {
            let mut bytes = empty();
            bytes.splice(at..at + 4, new.iter().copied());
            bytes
        };
        assert_eq!(why(&set(0, b"DROP")), "this isn't a module");
        for version in [FORMAT - 1, FORMAT + 1] {
            assert_eq!(
                why(&set(4, &version.to_le_bytes())),
                "the version is unknown"
            );
        }
        assert_eq!(
            why(&set(8, &[1, 0, 0, 0, 10, 0, 0, 0, 0])),
            "a type is unknown"
        );
        for unused in [
            [0, 1, 0, 0, 0],
            [3, 0, 0, 1, 0],
            [4, 0, 0, 0, 1],
            [8, 0, 0, 1, 0],
            [9, 0, 0, 1, 0],
        ] {
            let one = [&[1, 0, 0, 0][..], &unused].concat();
            assert_eq!(why(&set(8, &one)), "an unused part of a type isn't 0");
        }
        let text = [1, 0, 0, 0, 1, 0, 0, 0, 0xff];
        assert_eq!(why(&set(64, &text)), "a text isn't UTF-8");
        // pauses, sets, inside and the first of `lent`
        for wrong in [1, 2, 3, 8] {
            let mut func = [0; 21];
            func[0] = 1;
            func[4] = 1;
            func[wrong] = 2;
            let one = [&[1, 0, 0, 0][..], &func].concat();
            assert_eq!(why(&set(68, &one)), "a yes or no isn't 1 or 0", "{wrong}");
        }
        let mut code = encode(&Module {
            funcs: vec![Func {
                inputs: 0,
                lent: vec![],
                results: vec![],
                regs: vec![],
                code: vec![Ins {
                    op: Op::Stop,
                    a: 0,
                    b: 0,
                    c: 0,
                    k: 0,
                }],
                pauses: false,
                sets: false,
                inside: false,
            }],
            ..Module::default()
        });
        let op = code.len() - 12;
        code[op] = Op::COUNT;
        assert_eq!(why(&code), "an instruction is unknown");
        // `Of::Scope` holds a u16 in 4 bytes; anything above 65535 is refused at decode.
        let mut was = encode(&Module {
            was: vec![Was {
                of: Of::Scope(1),
                name: "a".into(),
                turn: None,
            }],
            ..Module::default()
        });
        let scope_at = 8 + 11 * 4 + 4 + 1;
        was[scope_at..scope_at + 4].copy_from_slice(&65536u32.to_le_bytes());
        assert_eq!(why(&was), "there is no such kind of scope");
    }

    /// Each of the lists says it has four billion items. Reserving that would end the test.
    #[test]
    fn a_wrong_length_reserves_nothing() {
        for list in 0..15 {
            let mut bytes = empty();
            let at = 8 + list * 4;
            bytes[at..at + 4].fill(0xff);
            assert_eq!(why(&bytes), "a list is longer than the bytes");
        }
    }

    #[test]
    fn exports_section_round_trips_and_validates() {
        // Empty exports add no bytes to a normal module.
        let plain = encode(&sample());
        assert_eq!(decode(&plain).unwrap().exports, vec![]);

        let mut with_exports = sample();
        with_exports.exports = vec![
            Exported {
                name: "marks.parse".into(),
                start: 0,
                inputs: vec![("raw".into(), 0)],
                result: Some(1),
                error: Some(2),
            },
            Exported {
                name: "marks.reset".into(),
                start: 1,
                inputs: vec![],
                result: None,
                error: None,
            },
        ];
        let encoded = encode(&with_exports);
        assert!(encoded.len() > plain.len());
        assert_eq!(decode(&encoded), Ok(with_exports.clone()));

        // Duplicate exports section is refused.
        let section = encoded[plain.len()..].to_vec();
        let mut dup = encoded.clone();
        dup.extend_from_slice(&section);
        assert_eq!(why(&dup), "a section is there twice");

        // Out-of-order exports are refused.
        let bad_order = Module {
            exports: vec![
                Exported {
                    name: "b.f".into(),
                    start: 0,
                    inputs: vec![],
                    result: None,
                    error: None,
                },
                Exported {
                    name: "a.f".into(),
                    start: 1,
                    inputs: vec![],
                    result: None,
                    error: None,
                },
            ],
            ..Module::default()
        };
        assert_eq!(why(&encode(&bad_order)), "exports aren't in order");
    }
}
