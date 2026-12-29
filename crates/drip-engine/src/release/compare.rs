//! Compares two lists by what things look like. A version number or the place in a list never matters.

use std::collections::BTreeSet;
use std::fmt;

use super::list::{Feature, Field, Kind, List, Shape, Type};

/// Something that a release uses and a build doesn't have.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Lack {
    Missing(Feature),
    /// The build has one with this name, but with other types.
    Changed(Feature),
    Permission(String),
}

impl fmt::Display for Lack {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Lack::Missing(feature) => write!(f, "{feature} is missing"),
            Lack::Changed(feature) => write!(f, "{feature} looks different"),
            Lack::Permission(name) => write!(f, "the permission {name} is missing"),
        }
    }
}

/// Everything that `release` uses and `build` can't do.
pub fn lacks(build: &List, release: &List) -> Vec<Lack> {
    let mut out = Vec::new();
    // Without a part of the engine, an input of it is missing too, and says nothing more. In the list it comes after it.
    let mut part = None;
    for (feature, wanted) in &release.features {
        let Some(look) = build.features.get(feature) else {
            if feature.kind == Kind::Engine {
                let of_part = |it: &&str| {
                    feature
                        .name
                        .strip_prefix(*it)
                        .is_some_and(|it| it.starts_with(' '))
                };
                if part.as_ref().is_some_and(of_part) {
                    continue;
                }
                part = Some(&*feature.name);
            }
            out.push(Lack::Missing(feature.clone()));
            continue;
        };
        let mut compare = Compare::new(build, release, false);
        let names = |inputs: &[(String, Type)]| inputs.iter().map(|i| i.0.clone()).collect();
        let (old, new): (Vec<_>, Vec<_>) = (names(&look.inputs), names(&wanted.inputs));
        let same = old == new
            && look
                .inputs
                .iter()
                .zip(&wanted.inputs)
                .all(|(a, b)| compare.same(&a.1, &b.1))
            && compare.same(&look.result, &wanted.result);
        if !same {
            out.push(Lack::Changed(feature.clone()));
        }
    }
    let missing = release.permissions.difference(&build.permissions);
    out.extend(missing.cloned().map(Lack::Permission));
    out
}

/// Why values that `old` saved can't be read by `new`. The rules are in `docs/spec.md`, "When an update changes them": a
/// field may go, and a new one needs a default. Nothing else may change. Under a name from before, a type of the app may be called
/// something else.
pub fn saved_changes(old: &List, new: &List) -> Vec<String> {
    let mut out = Vec::new();
    for (name, ty) in &new.saved {
        let Some(before) = old.saved.get(name) else {
            continue;
        };
        let mut compare = Compare::new(old, new, true);
        compare.names = !new.gone.contains(name);
        if !compare.same(before, ty) {
            let why = compare.why;
            let why = why.unwrap_or_else(|| "it has another type".into());
            out.push(format!("{name}: {why}"));
        }
    }
    out
}

struct Compare<'a> {
    old: &'a List,
    new: &'a List,
    /// Follows the rules for saved values instead of asking for the same type.
    saved: bool,
    /// Whether the types of the app have to have the same names.
    names: bool,
    /// Names that are being compared or were. A type can lead back to itself, and one difference is enough to end it all.
    seen: BTreeSet<(&'a str, &'a str)>,
    /// The innermost place where a saved record or enum differs.
    why: Option<String>,
}

impl<'a> Compare<'a> {
    fn new(old: &'a List, new: &'a List, saved: bool) -> Self {
        Compare {
            old,
            new,
            saved,
            names: true,
            seen: BTreeSet::new(),
            why: None,
        }
    }

    fn same(&mut self, old: &'a Type, new: &'a Type) -> bool {
        match (old, new) {
            // How a value is sealed can change: see "What is private" in `docs/saved.md`.
            (Type::Private(a), b) if self.saved => self.same(a, b),
            (a, Type::Private(b)) if self.saved => self.same(a, b),
            (Type::Named(a), Type::Named(b)) => {
                let own = !self.names && a.contains('.') && b.contains('.');
                (own || a == b) && self.same_shape(a, b)
            }
            (Type::List(a), Type::List(b))
            | (Type::Opt(a), Type::Opt(b))
            | (Type::Private(a), Type::Private(b)) => self.same(a, b),
            (Type::Map(a, b), Type::Map(c, d)) | (Type::Fail(a, b), Type::Fail(c, d)) => {
                self.same(a, c) && self.same(b, d)
            }
            (Type::Func(a, b), Type::Func(c, d)) => self.all_same(a, c) && self.same(b, d),
            // What is left has nothing inside. Two that differ in the case aren't equal either.
            _ => old == new,
        }
    }

    fn all_same(&mut self, old: &'a [Type], new: &'a [Type]) -> bool {
        old.len() == new.len() && old.iter().zip(new).all(|(a, b)| self.same(a, b))
    }

    fn same_shape(&mut self, before: &'a str, name: &'a str) -> bool {
        if !self.seen.insert((before, name)) {
            return true;
        }
        let (Some(old), Some(new)) = (self.old.types.get(before), self.new.types.get(name)) else {
            return false;
        };
        let same = match (old, new) {
            (Shape::Handle, Shape::Handle) => true,
            (Shape::New(a), Shape::New(b)) => self.same(a, b),
            (Shape::Record(a), Shape::Record(b)) if self.saved => self.saved_fields(name, a, b),
            (Shape::Record(a), Shape::Record(b)) => {
                a.len() == b.len()
                    && a.iter().zip(b).all(|(a, b)| {
                        a.name == b.name && a.default == b.default && self.same(&a.ty, &b.ty)
                    })
            }
            (Shape::Enum(a), Shape::Enum(b)) => {
                a.len() == b.len()
                    && a.iter()
                        .zip(b)
                        .all(|(a, b)| a.0 == b.0 && self.all_same(&a.1, &b.1))
            }
            _ => false,
        };
        if !same {
            self.why.get_or_insert_with(|| format!("{name} changed"));
        }
        same
    }

    fn saved_fields(&mut self, record: &str, old: &'a [Field], new: &'a [Field]) -> bool {
        for field in new {
            let name = &field.name;
            let problem = match old.iter().find(|old| old.name == *name) {
                None if field.default => continue,
                None => "is new and has no default",
                Some(old) if !self.same(&old.ty, &field.ty) => "has another type",
                // A value that was saved before the field existed may still be without it.
                Some(old) if old.default && !field.default => "lost its default",
                Some(_) => continue,
            };
            self.why
                .get_or_insert_with(|| format!("{record}.{name} {problem}"));
            return false;
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{feature, sample};
    use super::super::{Kind, Look};
    use super::*;

    fn fields<'a>(list: &'a mut List, name: &str) -> &'a mut Vec<Field> {
        match list.types.get_mut(name) {
            Some(Shape::Record(fields)) => fields,
            other => panic!("{name} is {other:?}"),
        }
    }

    fn field(name: &str, ty: Type, default: bool) -> Field {
        Field {
            name: name.into(),
            ty,
            default,
        }
    }

    #[test]
    fn a_feature_is_what_it_looks_like() {
        let build = sample();
        assert_eq!(lacks(&build, &build), []);
        let changed = |change: &dyn Fn(&mut List)| {
            let mut release = sample();
            change(&mut release);
            lacks(&build, &release)
        };
        let get = feature(Kind::Effect, "Http.get");
        let look = |list: &mut List, change: &dyn Fn(&mut Look)| {
            change(
                list.features
                    .get_mut(&feature(Kind::Effect, "Http.get"))
                    .unwrap(),
            );
        };
        let different = [Lack::Changed(get.clone())];
        assert_eq!(changed(&|l| look(l, &|g| g.result = Type::Text)), different);
        assert_eq!(changed(&|l| look(l, &|g| g.inputs.clear())), different);
        assert_eq!(
            changed(&|l| look(l, &|g| g.inputs[0].0 = "to".into())),
            different
        );
        // `Page` is what both give back, and `Link` is inside that.
        let post = Lack::Changed(feature(Kind::Effect, "Http.post"));
        let both = [different[0].clone(), post];
        assert_eq!(changed(&|l| _ = fields(l, "Page").pop()), both);
        assert_eq!(changed(&|l| fields(l, "Link").reverse()), both);
        // A type that only saved values use is no part of it.
        assert_eq!(changed(&|l| fields(l, "Course").clear()), []);

        let scan = feature(Kind::Effect, "Camera.scan");
        let nothing = Look {
            inputs: vec![],
            result: Type::Nil,
        };
        assert_eq!(
            changed(&|l| _ = l.features.insert(scan.clone(), nothing.clone())),
            [Lack::Missing(scan.clone())]
        );
        // The same name as another kind of thing.
        let part = feature(Kind::Part, "Http.get");
        assert_eq!(
            changed(&|l| _ = l.features.insert(part.clone(), nothing.clone())),
            [Lack::Missing(part.clone())]
        );
        assert_eq!(
            changed(&|l| _ = l.permissions.insert("CAMERA".into())),
            [Lack::Permission("CAMERA".into())]
        );
        assert_eq!(changed(&|l| _ = l.hosts.insert("new.com".into())), []);
        // A release may use less than the build can do.
        assert_eq!(changed(&|l| l.features.clear()), []);
    }

    #[test]
    fn the_short_name_is_only_about_what_a_build_can_do() {
        let name = |change: &dyn Fn(&mut List)| {
            let mut list = sample();
            change(&mut list);
            list.short_name()
        };
        let same = name(&|_| ());
        assert_eq!(same.len(), 16);
        assert_eq!(name(&|l| l.number = 99), same);
        assert_eq!(name(&|l| l.files.clear()), same);
        assert_eq!(name(&|l| l.saved.clear()), same);
        assert_eq!(name(&|l| _ = l.types.remove("Course")), same);
        assert_ne!(name(&|l| l.permissions.clear()), same);
        assert_ne!(name(&|l| _ = l.features.pop_first()), same);
        assert_ne!(name(&|l| _ = fields(l, "Link").pop()), same);
    }

    #[test]
    fn a_saved_type_changes_only_as_the_spec_says() {
        let changed = |change: &dyn Fn(&mut List)| {
            let mut new = sample();
            change(&mut new);
            saved_changes(&sample(), &new)
        };
        let set = |l: &mut List, ty| _ = l.saved.insert("app.courses".into(), ty);
        assert!(changed(&|_| ()).is_empty());
        assert!(changed(&|l| l.saved.clear()).is_empty());
        assert!(changed(&|l| fields(l, "Course").clear()).is_empty());
        assert!(changed(&|l| fields(l, "Course").reverse()).is_empty());
        assert!(changed(&|l| fields(l, "Course").push(field("x", Type::Int, true))).is_empty());
        assert!(changed(&|l| _ = l.saved.insert("app.new".into(), Type::Int)).is_empty());
        let hidden = |l: &mut List| {
            let ty = &mut fields(l, "Course")[0].ty;
            *ty = Type::Private(ty.clone().into());
        };
        assert!(changed(&hidden).is_empty());

        assert_eq!(
            changed(&|l| fields(l, "Course").push(field("x", Type::Int, false))),
            ["app.courses: Course.x is new and has no default"]
        );
        assert_eq!(
            changed(&|l| fields(l, "Course")[0].ty = Type::Num),
            ["app.courses: Course.name has another type"]
        );
        assert_eq!(
            changed(&|l| fields(l, "Course")[1].default = false),
            ["app.courses: Course.seen lost its default"]
        );
        assert_eq!(
            changed(&|l| set(l, Type::Int)),
            ["app.courses: it has another type"]
        );
        assert_eq!(
            changed(&|l| _ = l.types.insert("Standing".into(), Shape::Enum(vec![]))),
            ["app.courses: Standing changed"]
        );
    }

    /// After going back, the older release reads what the newer one saved. `docs/release.md` names the only problem.
    #[test]
    fn going_back_only_misses_a_field_without_a_default() {
        let back = |change: &dyn Fn(&mut List)| {
            let mut new = sample();
            change(&mut new);
            assert!(saved_changes(&sample(), &new).is_empty());
            saved_changes(&new, &sample())
        };
        assert!(back(&|l| fields(l, "Course").push(field("x", Type::Int, true))).is_empty());
        assert!(back(&|l| fields(l, "Course").reverse()).is_empty());
        assert!(back(&|l| _ = l.saved.insert("app.new".into(), Type::Int)).is_empty());
        assert!(back(&|l| l.saved.clear()).is_empty());
        // `seen` has a default, and `name` has none.
        assert!(back(&|l| _ = fields(l, "Course").remove(1)).is_empty());
        assert_eq!(
            back(&|l| _ = fields(l, "Course").remove(0)),
            ["app.courses: Course.name is new and has no default"]
        );
    }

    /// Under a name from before only what is in a type of the app counts. One of the language stays what it is.
    #[test]
    fn a_type_can_be_called_something_else_under_an_old_name() {
        let named = |name: &str| Type::Named(name.into());
        let shape =
            |ty: &str| Shape::Record(vec![field("next", Type::Opt(named(ty).into()), false)]);
        let mut old = sample();
        old.types.insert("app.A".into(), shape("app.A"));
        old.saved.insert("app.a".into(), named("app.A"));
        let mut new = sample();
        new.types.insert("app.Old".into(), shape("app.Old"));
        // The good name has another type now.
        new.types.insert("app.A".into(), Shape::Enum(vec![]));
        new.saved.insert("app.a".into(), named("app.Old"));
        assert_eq!(saved_changes(&old, &new), ["app.a: it has another type"]);
        new.gone.insert("app.a".into());
        assert!(saved_changes(&old, &new).is_empty());
        new.types.insert("app.Old".into(), shape("app.A"));
        assert_eq!(saved_changes(&old, &new), ["app.a: app.A changed"]);
        new.saved.insert("app.a".into(), named("Course"));
        assert_eq!(saved_changes(&old, &new), ["app.a: it has another type"]);
    }

    /// `Course` leads back to itself, and so does this one through another name.
    #[test]
    fn types_that_lead_to_themselves_end() {
        let mut old = sample();
        let named = |name: &str| Type::Named(name.into());
        let shape = |ty| Shape::Record(vec![field("next", ty, false)]);
        old.types.insert("A".into(), shape(named("B")));
        old.types.insert("B".into(), shape(named("A")));
        old.saved.insert("a".into(), named("A"));
        old.saved.insert("b".into(), named("B"));
        assert!(saved_changes(&old, &old).is_empty());
        let mut new = old.clone();
        new.types
            .insert("B".into(), shape(Type::Opt(named("A").into())));
        assert_eq!(saved_changes(&old, &new).len(), 2);
    }
}
