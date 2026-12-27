//! Who does the work of an effect: `answer Http` in a plugin, with functions in Drip or without, and `answer Http with ..` in the app.

use super::does::Asks;
use super::marks::Means;
use super::{Checker, Node};
use crate::error::Note;
use crate::tree;
use crate::typed::*;
use std::collections::HashSet;

impl<'a> Checker<'a> {
    pub(super) fn answer_with(
        &mut self,
        id: Id,
        effect: &'a tree::Path,
        with: Option<&'a tree::Path>,
        parts: &'a [tree::Fn],
    ) {
        let file = self.decls[id].file;
        // Which plugin does the work is said in one place, without a `use` for it.
        let first = &effect.names[0];
        let known = self.own[..self.language]
            .iter()
            .filter_map(|own| own.get(&*first.text).copied())
            .find(|&id| self.decls[id].public && matches!(self.nodes[id], Node::Effect(_)));
        // An app says it once, and may use the effect only later or not any more. Then no file brings the two.
        if let (None, Some(with)) = (known, with)
            && !self.brings(effect, with)
        {
            self.decls[id].kind = DeclKind::Idle;
            return;
        }
        let found = known.or_else(|| {
            self.within(id, |c| {
                c.path(effect, "effect")
                    .filter(|&id| matches!(c.nodes[id], Node::Effect(_)))
            })
        });
        let Some(found) = found else { return };
        if known.is_some() {
            self.mark_in(file, first.span, || Means::Decl(found));
        }
        let mut plugins = (0..self.language).filter(|&at| self.files[at].from == From::Plugin);
        let plugin = match with {
            None if self.files[file].from != From::App => Some(file),
            None => {
                self.error_in(
                    file,
                    "E083",
                    effect.span,
                    format!("This doesn't say which plugin does `{}`", first.text),
                    format!(
                        "write `answer {} with` and the name of the plugin",
                        first.text
                    ),
                );
                None
            }
            Some(with) => {
                let name = &with.names[with.names.len() - 1];
                let plugin = plugins.find(|&at| self.files[at].name == name.text);
                if let Some(plugin) = plugin {
                    self.mark_in(file, name.span, || Means::File(plugin));
                }
                if plugin.is_none() {
                    self.error_in(
                        file,
                        "E002",
                        with.span,
                        format!("There is no plugin called `{}`", name.text),
                        "add the plugin that does the work",
                    );
                }
                plugin
            }
        };
        let Some(plugin) = plugin else { return };
        let parts = if parts.is_empty() {
            vec![]
        } else if with.is_some() || self.files[file].from == From::App {
            let fix = "write the block in the plugin, after `answer` and the name of the effect";
            self.error_in(
                file,
                "E087",
                effect.span,
                "Only a plugin can do an effect",
                fix,
            );
            vec![]
        } else {
            let all = self.answers_in_drip(id, found, parts.len(), false);
            all.into_iter().flatten().collect()
        };
        self.decls[id].kind = DeclKind::Answer {
            effect: found,
            with: plugin,
            parts,
        };
    }

    /// Whether a file declares this effect, or is the plugin that is picked for it.
    fn brings(&self, effect: &tree::Path, with: &tree::Path) -> bool {
        let last = |path: &tree::Path| path.names[path.names.len() - 1].text.clone();
        let (effect, with) = (last(effect), last(with));
        let is_effect = |&id: &Id| matches!(self.nodes[id], Node::Effect(_));
        self.own
            .iter()
            .any(|own| own.get(&*effect).is_some_and(is_effect))
            || self.files.iter().any(|it| it.name == with)
    }

    /// `test answer Jobs { .. }`: it stands beside the effect, so every app with the plugin has it.
    pub(super) fn stand_in(&mut self, id: Id, effect: &'a tree::Path, parts: &'a [tree::Fn]) {
        let file = self.decls[id].file;
        let last = &effect.names[effect.names.len() - 1];
        let name = &last.text;
        let found = self.own[file].get(&**name).copied();
        let found = found.filter(|&id| matches!(self.nodes[id], Node::Effect(_)));
        let Some(found) = found else {
            let message = format!("`{name}` isn't an effect of this file");
            let fix = "write the stand-in for tests beside the effect";
            self.error_in(file, "E087", effect.span, message, fix);
            return;
        };
        self.mark_in(file, last.span, || Means::Decl(found));
        let same =
            |it: &Decl| matches!(it.kind, DeclKind::StandIn { effect, .. } if effect == found);
        if self.decls.iter().any(same) {
            let message = format!("`{name}` has two stand-ins for tests");
            self.error_in(file, "E087", effect.span, message, "leave out one of them");
            return;
        }
        let parts = self.answers_in_drip(id, found, parts.len(), true);
        self.decls[id].kind = DeclKind::StandIn {
            effect: found,
            parts,
        };
    }

    /// Each effect is done by one plugin: the only one that says `answer Http`, or the one that the app picks.
    pub(super) fn who_answers(&mut self) {
        // The effect, the plugin, and the line that says so.
        let (mut does, mut picks) = (vec![], vec![]);
        for (id, decl) in self.decls.iter().enumerate() {
            if let DeclKind::Answer { effect, with, .. } = decl.kind {
                let all = if with == decl.file {
                    &mut does
                } else {
                    &mut picks
                };
                all.push((effect, with, id));
            }
        }
        for (at, &(effect, with, id)) in picks.iter().enumerate() {
            let (file, span) = (self.decls[id].file, self.decls[id].span);
            let (name, plugin) = (
                self.decls[effect].name.clone(),
                self.files[with].name.clone(),
            );
            if let Some(&(_, _, before)) = picks[..at].iter().find(|pick| pick.0 == effect) {
                let (first, place) = (self.decls[before].file, self.decls[before].span);
                self.error_in(
                    file,
                    "E083",
                    span,
                    format!("`{name}` is answered twice"),
                    "leave out one of the two lines",
                )
                .note(first, place, "the first one is here");
            } else if !does.iter().any(|it| (it.0, it.1) == (effect, with)) {
                self.error_in(
                    file,
                    "E083",
                    span,
                    format!("`{plugin}` doesn't say that it does `{name}`"),
                    format!("name another plugin, or write `answer {name}` in `{plugin}.drip` if it does"),
                );
            }
        }
        // One that comes with the effect only counts when there is no other.
        does.retain(|it| it.1 != self.decls[it.0].file);
        for (at, &(effect, with, id)) in does.iter().enumerate() {
            let before = does[..at].iter().find(|it| it.0 == effect);
            let Some(&(_, first, place)) =
                before.filter(|_| !picks.iter().any(|it| it.0 == effect))
            else {
                continue;
            };
            let name = self.decls[effect].name.clone();
            let [one, two] = [first, with].map(|file| self.files[file].name.clone());
            let (file, span) = (self.decls[id].file, self.decls[id].span);
            let (first, place) = (self.decls[place].file, self.decls[place].span);
            self.error_in(
                file,
                "E083",
                span,
                format!("Two plugins do `{name}`: `{one}` and `{two}`"),
                format!("pick one in `app.drip`, as in `answer {name} with {one}`"),
            )
            .note(first, place, "the first one is here");
        }
    }

    /// The functions of `answer Track { event(name: text) { .. } }`, which were declared right after it, in the order of the effect. In a
    /// `test` no phone is needed, so there is none only for what sends or opens something.
    fn answers_in_drip(&mut self, id: Id, effect: Id, count: usize, test: bool) -> Vec<Option<Id>> {
        let DeclKind::Effect { inputs, calls } = &self.decls[effect].kind else {
            return vec![];
        };
        let name = &self.decls[effect].name;
        let mut wrong = vec![];
        let is_log = self.decls[effect].file == self.language && name == "Log";
        let mut native = if is_log {
            Some("hears of lines while the screen is drawn")
        } else {
            (!inputs.is_empty()).then_some("asks for web addresses")
        };
        let mut parts = vec![];
        for call in calls {
            let EffectKind::Call {
                inputs,
                result,
                told,
            } = &call.kind
            else {
                native = Some("sends something");
                parts.push(None);
                continue;
            };
            let (expected_inputs, expected_result) = if opens(inputs) {
                if !test {
                    native = Some("opens something");
                    parts.push(None);
                    continue;
                }
                let Type::OrError(_, kind) = result else {
                    parts.push(None);
                    continue;
                };
                (
                    &inputs[..inputs.len() - 1],
                    Type::OrError(Type::Nil.into(), *kind),
                )
            } else {
                (&inputs[..], result.clone())
            };
            let called = format!("{name}.{}", call.name);
            let Some(part) = (id + 1..=id + count).find(|&it| self.decls[it].name == called) else {
                let message = format!("This doesn't say what `{called}` does");
                wrong.push((
                    self.decls[id].span,
                    message,
                    format!("write `{}(..) {{ .. }}` in the block", call.name),
                ));
                parts.push(None);
                continue;
            };
            parts.push(Some(part));
            let DeclKind::Fn(function) = &self.decls[part].kind else {
                continue;
            };
            let same = |(one, other): (&Input, &Input)| {
                one.name == other.name && one.ty == other.ty && !one.has_default
            };
            let fits = function.generics.is_empty()
                && self.decls[part].scope.is_none()
                && expected_inputs
                    .get(function.inputs.len()..)
                    .is_some_and(|rest| rest.iter().all(|input| input.has_default))
                && function.inputs.iter().zip(expected_inputs).all(same)
                && function.result == expected_result
                && *told == self.gives_no_result(part);
            if !fits {
                let shown = self.look_of(call, test);
                wrong.push((
                    self.decls[part].span,
                    format!("`{called}` looks different in the effect"),
                    format!("write `{shown} {{ .. }}`"),
                ));
            }
        }
        for it in id + 1..=id + count {
            let own = self.decls[it].name.split('.').next_back().unwrap_or("");
            let twice = (id + 1..it).any(|before| self.decls[before].name == self.decls[it].name);
            if twice || !calls.iter().any(|call| call.name == own) {
                let message = if twice {
                    format!("`{own}` is there twice")
                } else {
                    format!("`{name}` has no function `{own}`")
                };
                wrong.push((self.decls[it].span, message, "leave it out".into()));
            }
        }
        if let Some(why) = native.filter(|_| !test) {
            let message = format!("`{name}` {why}, which only native code can answer");
            let fix = "leave out the block, and write the native code in the folder `native` of the plugin";
            wrong = vec![(self.decls[id].span, message, fix.into())];
        }
        let file = self.decls[id].file;
        for (span, message, fix) in wrong {
            self.error_in(file, "E087", span, message, fix);
        }
        parts
    }

    fn gives_no_result(&self, id: Id) -> bool {
        matches!(self.nodes[id], Node::Fn(it) if it.result.is_none())
    }

    /// `get(url: text) -> Page!`
    fn look_of(&self, call: &EffectCall, test: bool) -> String {
        let EffectKind::Call {
            inputs,
            result,
            told,
        } = &call.kind
        else {
            return call.name.clone();
        };
        let (inputs, result) = if test && opens(inputs) {
            let kind = match result {
                Type::OrError(_, kind) => *kind,
                _ => self.known.error,
            };
            (
                &inputs[..inputs.len() - 1],
                Type::OrError(Type::Nil.into(), kind),
            )
        } else {
            (&inputs[..], result.clone())
        };
        let inputs: Vec<String> = inputs
            .iter()
            .map(|it| format!("{}: {}", it.name, self.show(&it.ty)))
            .collect();
        let shown = format!("{}({})", call.name, inputs.join(", "));
        if *told {
            shown
        } else {
            format!("{shown} -> {}", self.show(&result))
        }
    }

    /// An answer in Drip that needs itself, perhaps through other plugins, would never end.
    pub(super) fn answer_circles(&mut self) {
        let mut found = vec![];
        // Those in a circle that was found already.
        let mut known = HashSet::new();
        for id in 0..self.decls.len() {
            let DeclKind::Answer { effect, with, .. } = self.decls[id].kind else {
                continue;
            };
            let Some(doer) = doer(&self.decls, effect)
                .filter(|it| it.file == with && self.decls[id].file == with)
            else {
                continue;
            };
            for &part in doer.parts {
                if known.contains(&part) {
                    continue;
                }
                if let Some(way) = self.way_round(part) {
                    known.extend(way.iter().map(|it| it.2));
                    found.push((part, way));
                }
            }
        }
        for (part, way) in found {
            let decl = &self.decls[part];
            let (file, span, name) = (decl.file, decl.span, decl.name.clone());
            let notes = way.into_iter().map(|(file, span, id)| Note {
                file,
                span,
                message: format!("`{}` is called here", self.decls[id].name),
            });
            let notes = notes.collect();
            self.error_in(
                file,
                "E088",
                span,
                format!("`{name}` needs `{name}` itself"),
                "use another effect here, or do the work in native code",
            )
            .notes = notes;
        }
    }

    /// The calls of effects from this answer back to itself.
    fn way_round(&self, from: Id) -> Option<Vec<Asks>> {
        let mut seen = HashSet::new();
        let mut now = vec![(from, vec![])];
        while let Some((id, way)) = now.pop() {
            for (effect, at, file, span) in self.acts.asked_by(id) {
                let Some(next) = doer(&self.decls, effect).and_then(|it| it.parts.get(at)) else {
                    continue;
                };
                let mut way: Vec<Asks> = way.clone();
                way.push((file, span, *next));
                if *next == from {
                    return Some(way);
                }
                if seen.insert(*next) {
                    now.push((*next, way));
                }
            }
        }
        None
    }
}
