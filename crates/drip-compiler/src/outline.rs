//! The shape of a file: what it declares, for the list that an editor shows beside it.

use crate::docs::name_of;
use crate::error::Span;
use crate::memo::read_once;
use crate::tree::{EffectKind, Item, ItemKind, Name, StmtKind, TypeKind};

/// Something that a file declares.
pub struct Outline {
    pub name: String,
    /// The word that declares it, or `field`, `case`, `event` or `rule`.
    pub kind: &'static str,
    /// All of it, and its name.
    pub span: Span,
    pub at: Span,
    pub inside: Vec<Outline>,
}

/// What is in a file, as far as it can be read.
pub fn outline(text: &str) -> Vec<Outline> {
    let read = read_once(text);
    read.file
        .items
        .iter()
        .filter_map(|it| of(it, text))
        .collect()
}

fn of(item: &Item, text: &str) -> Option<Outline> {
    let kind = match &item.kind {
        ItemKind::Env { .. } => "env",
        ItemKind::Let(_) => "let",
        ItemKind::State(it) if it.saved.is_some() => "saved",
        ItemKind::State(_) => "state",
        ItemKind::Source(_) => "source",
        ItemKind::Scope(_) => "scope",
        ItemKind::Fn(_) => "fn",
        ItemKind::Type(_) => "type",
        ItemKind::Enum(_) => "enum",
        ItemKind::Effect(_) => "effect",
        ItemKind::Screen(_) => "screen",
        ItemKind::View(_) => "view",
        ItemKind::Behavior(_) => "behavior",
        ItemKind::Theme(_) => "theme",
        ItemKind::Look(_) => "look",
        ItemKind::On(_) => "on",
        ItemKind::Test(_) => "test",
        ItemKind::Always(_) => "always",
        ItemKind::Word(_) => "word",
        _ => return None,
    };
    let inner = |name: &Name, kind, span| Outline {
        name: name.text.clone(),
        kind,
        span,
        at: name.span,
        inside: vec![],
    };
    let inside = match &item.kind {
        ItemKind::Scope(it) => it.items.iter().filter_map(|it| of(it, text)).collect(),
        ItemKind::Type(it) => {
            let fields = match &it.kind {
                TypeKind::Record(fields) => &**fields,
                TypeKind::New(_) => &[],
            };
            let fields = fields.iter().map(|it| inner(&it.name, "field", it.span));
            let rules = it.rules.iter().flat_map(|it| &it.each);
            let rules = rules.filter_map(|rule| {
                // What it looks at is the only line of its function.
                let StmtKind::Expr { value, .. } = &rule.test.body.statements.first()?.kind else {
                    return None;
                };
                let (span, name) = (value.span, &text[value.span.start..value.span.end]);
                let text = name.to_string();
                Some(inner(&Name { text, span }, "rule", rule.span))
            });
            let mut all: Vec<Outline> = fields.chain(rules).collect();
            all.sort_by_key(|it| it.span.start);
            all
        }
        ItemKind::Enum(it) => it
            .cases
            .iter()
            .map(|it| inner(&it.name, "case", it.span))
            .collect(),
        ItemKind::Effect(it) => {
            let part = |it: &crate::tree::EffectPart| {
                let kind = if matches!(it.kind, EffectKind::Event(_)) {
                    "event"
                } else {
                    "fn"
                };
                inner(&it.name, kind, it.span)
            };
            it.parts.iter().map(part).collect()
        }
        _ => vec![],
    };
    // Those without a name have what stands after their word: `button.main`, or the text of a test.
    let (name, at) = match (&item.kind, name_of(&item.kind)) {
        (_, Some(name)) => (name.text.clone(), name.span),
        (ItemKind::Word(it), _) => (it.name.text.clone(), it.name.span),
        (ItemKind::Test(it), _) | (ItemKind::Always(it), _) => (it.name.clone(), item.span),
        (ItemKind::On(it), _) => (
            text[it.event.span.start..it.event.span.end].to_string(),
            it.event.span,
        ),
        (ItemKind::Look(it), _) => {
            let of = it.of.as_ref()?;
            (text[of.span.start..of.span.end].to_string(), of.span)
        }
        _ => return None,
    };
    Some(Outline {
        name,
        kind,
        span: item.span,
        at,
        inside,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shown(all: &[Outline], deep: usize) -> String {
        let line = |it: &Outline| {
            format!(
                "{}{} {}\n{}",
                "  ".repeat(deep),
                it.kind,
                it.name,
                shown(&it.inside, deep + 1)
            )
        };
        all.iter().map(line).collect()
    }

    #[test]
    fn it_has_what_a_file_declares() {
        let text = "saved pins = 0\ntype Stop { id: int, rule id > 0, \"No\", name: text }\nenum Day { Mon, Tue }\nscope Account(key id: text) { state open = false }\n\
                    on open { }\ntest \"it opens\" { }\nfn f() { }\nfn broken( {\n";
        let want = "saved pins\ntype Stop\n  field id\n  rule id > 0\n  field name\nenum Day\n  case Mon\n  case Tue\nscope Account\n  state open\non open\ntest it opens\nfn f\n";
        assert_eq!(shown(&outline(text), 0), want);
    }
}
