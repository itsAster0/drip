//! What a type is called, what it can do and what fits where.

use super::{Checker, Node};
use crate::typed::{Ability, Expr, ExprKind, Generic, Id, Type};
use std::rc::Rc;

impl Type {
    pub fn list(of: Type) -> Type {
        Type::List(Rc::new(of))
    }

    /// `private` goes to the outside, because what holds a private value is private.
    pub fn maybe(of: Type) -> Type {
        match of {
            Type::Private(of) => Type::private(Type::maybe((*of).clone())),
            Type::Maybe(_) | Type::Wrong => of,
            of => Type::Maybe(Rc::new(of)),
        }
    }

    pub fn private(of: Type) -> Type {
        match of {
            Type::Private(_) | Type::Wrong | Type::Never => of,
            of => Type::Private(Rc::new(of)),
        }
    }

    pub fn named(id: Id, of: &[Type]) -> Type {
        Type::Named(id, of.into())
    }

    /// The type without `private`, and whether it had one.
    pub fn open(&self) -> (&Type, bool) {
        match self {
            Type::Private(of) => (of, true),
            of => (of, false),
        }
    }

    pub fn is_wrong(&self) -> bool {
        matches!(self, Type::Wrong | Type::Never)
    }

    /// Whether some part of it does this.
    pub fn any(&self, test: &mut impl FnMut(&Type) -> bool) -> bool {
        if test(self) {
            return true;
        }
        match self {
            Type::List(of) | Type::Maybe(of) | Type::OrError(of, _) | Type::Private(of) => {
                of.any(test)
            }
            Type::Map(key, value) => key.any(test) || value.any(test),
            Type::Fn(inputs, result) => inputs.iter().any(|ty| ty.any(test)) || result.any(test),
            Type::Named(_, of) => of.iter().any(|ty| ty.any(test)),
            _ => false,
        }
    }

    /// A copy where `change` says what some parts become.
    pub fn with(&self, change: &mut impl FnMut(&Type) -> Option<Type>) -> Type {
        if let Some(new) = change(self) {
            return new;
        }
        match self {
            Type::List(of) => Type::list(of.with(change)),
            Type::Maybe(of) => Type::maybe(of.with(change)),
            Type::OrError(of, kind) => Type::OrError(Rc::new(of.with(change)), *kind),
            Type::Private(of) => Type::private(of.with(change)),
            Type::Map(key, value) => {
                Type::Map(Rc::new(key.with(change)), Rc::new(value.with(change)))
            }
            Type::Fn(inputs, result) => Type::Fn(
                inputs.iter().map(|ty| ty.with(change)).collect(),
                Rc::new(result.with(change)),
            ),
            Type::Named(id, of) if !of.is_empty() => {
                Type::Named(*id, of.iter().map(|ty| ty.with(change)).collect())
            }
            same => same.clone(),
        }
    }

    /// With these types for the `T`s of a declaration.
    pub fn fill(&self, owner: Id, types: &[Type]) -> Type {
        if types.is_empty() {
            return self.clone();
        }
        self.with(&mut |ty| match ty {
            Type::Generic(id, at) if *id == owner => types.get(*at).cloned(),
            _ => None,
        })
    }

    pub fn has_open(&self) -> bool {
        self.any(&mut |ty| matches!(ty, Type::Open(_)))
    }
}

impl Checker<'_> {
    /// How a type is written in the file that is being checked.
    pub fn show(&self, ty: &Type) -> String {
        match ty {
            Type::Wrong | Type::Never => "?".into(),
            Type::Nil => "nil".into(),
            Type::Int => "int".into(),
            Type::Num => "num".into(),
            Type::Bool => "bool".into(),
            Type::Text => "text".into(),
            Type::Duration => "duration".into(),
            Type::Time => "time".into(),
            Type::Date => "date".into(),
            Type::View => "view".into(),
            Type::List(of) => format!("[{}]", self.show(of)),
            Type::Map(key, value) => format!("[{}: {}]", self.show(key), self.show(value)),
            Type::Maybe(of) if matches!(**of, Type::Fn(..)) => format!("({})?", self.show(of)),
            Type::Maybe(of) => format!("{}?", self.show(of)),
            Type::OrError(of, kind) if *kind == self.known.error => format!("{}!", self.show(of)),
            Type::OrError(of, kind) => format!("{}!{}", self.show(of), self.path_of(*kind)),
            Type::Private(of) => format!("private {}", self.show(of)),
            Type::Fn(inputs, result) => {
                let inputs: Vec<_> = inputs.iter().map(|ty| self.show(ty)).collect();
                format!("({}) -> {}", inputs.join(", "), self.show(result))
            }
            Type::Named(id, of) if of.is_empty() => self.path_of(*id),
            Type::Named(id, of) => {
                let of: Vec<_> = of.iter().map(|ty| self.show(ty)).collect();
                format!("{}<{}>", self.path_of(*id), of.join(", "))
            }
            Type::Look(_) => "look".into(),
            Type::Generic(id, at) => self
                .generics(*id)
                .get(*at)
                .map_or("?".into(), |generic| generic.name.clone()),
            Type::Open(at) => match self.opens.get(*at) {
                Some(Some(ty)) => self.show(ty),
                _ => "?".into(),
            },
        }
    }

    /// Its name for the phone, wherever it's read: the one of the file, and its own.
    pub fn full_path(&self, id: Id) -> String {
        let decl = &self.decls[id];
        format!("{}.{}", self.files[decl.file].name, decl.name)
    }

    /// The name of a declaration, with its file when that is another one.
    pub fn path_of(&self, id: Id) -> String {
        let decl = &self.decls[id];
        if decl.file == self.language
            && let Some((of, name)) = decl.name.split_once('_')
        {
            let of = of[..1].to_uppercase() + &of[1..];
            let of = self.own[self.language].get(&*of);
            if of.is_some_and(|&of| self.belongs_to(of, name) == Some(id)) {
                return format!(
                    "{}.{name}",
                    self.decls[*of.expect("it was just there")].name
                );
            }
        }
        let here = self.is_here(decl.file) || decl.file == self.language;
        // Something of a plugin that is written without the plugin's name.
        let direct = self.uses[self.home()].contains(&decl.file) && self.sees_directly(id);
        if here || direct {
            decl.name.clone()
        } else {
            format!("{}.{}", self.called(decl.file), decl.name)
        }
    }

    /// What a type or an effect of the language has besides its own parts: `Language.use` is `language_use` in its file.
    pub fn belongs_to(&self, id: Id, name: &str) -> Option<Id> {
        let of = &self.decls[id];
        let full = format!("{}_{name}", of.name.to_lowercase());
        let own = || self.own[self.language].get(&*full).copied();
        (of.file == self.language).then(own)?
    }

    /// What to write when two plugins have the same name.
    pub fn one_of_two(&self, first: Id, second: Id) -> String {
        let [first, second] = [first, second].map(|id| {
            let decl = &self.decls[id];
            format!("`{}.{}`", self.files[decl.file].name, decl.name)
        });
        format!("write {first} or {second}")
    }

    /// The type with everything that is known by now.
    pub fn known(&self, ty: &Type) -> Type {
        if !ty.has_open() {
            return ty.clone();
        }
        ty.with(&mut |ty| match ty {
            Type::Open(at) => self.opens[*at].as_ref().map(|ty| self.known(ty)),
            _ => None,
        })
    }

    /// Learns what the open parts of `want` are from a value of type `got`.
    pub fn learn(&mut self, want: &Type, got: &Type) {
        // A `nil` alone can be the start of any `T?`. Inside another type it's an answer.
        if *got != Type::Nil || !matches!(want, Type::Open(_) | Type::Maybe(_)) {
            self.learn_parts(want, got);
        }
    }

    /// The same for what a function gives. One that gives nothing has said so, unless it says `nil`.
    pub fn learn_result(&mut self, want: &Type, value: Option<&Expr>) {
        match value {
            Some(Expr {
                kind: ExprKind::Nil,
                ..
            }) => {}
            value => {
                let got = value.map_or(Type::Nil, |value| value.ty.clone());
                match want {
                    Type::OrError(of, _) if got == Type::Nil => self.learn_parts(of, &got),
                    _ => self.learn_parts(want, &got),
                }
            }
        }
    }

    fn learn_parts(&mut self, want: &Type, got: &Type) {
        if !want.has_open() || *got == Type::Never {
            return;
        }
        match (want, got) {
            // After a mistake everything that depends on it is wrong too, so that it isn't reported again.
            (_, Type::Wrong) => {
                want.any(&mut |ty| {
                    if let Type::Open(at) = ty {
                        self.opens[*at].get_or_insert(Type::Wrong);
                    }
                    false
                });
            }
            (Type::Open(at), _) => match self.opens[*at].clone() {
                None => {
                    // A type can't stand for itself.
                    let itself = Type::Open(*at);
                    let got = self.known(got);
                    if !got.any(&mut |ty| *ty == itself) {
                        self.opens[*at] = Some(got);
                    }
                }
                Some(Type::Int) if *got == Type::Num => self.opens[*at] = Some(Type::Num),
                Some(old) => self.learn_parts(&old, got),
            },
            (Type::Maybe(want), Type::Maybe(got))
            | (Type::List(want), Type::List(got))
            | (Type::Private(want), Type::Private(got))
            | (Type::OrError(want, _), Type::OrError(got, _)) => self.learn_parts(want, got),
            (Type::Maybe(want) | Type::Private(want) | Type::OrError(want, _), got) => {
                self.learn(want, got);
            }
            (Type::Map(k, v), Type::Map(k2, v2)) => {
                self.learn_parts(k, k2);
                self.learn_parts(v, v2);
            }
            (Type::Fn(inputs, result), Type::Fn(inputs2, result2)) => {
                for (want, got) in inputs.iter().zip(inputs2.iter()) {
                    self.learn_parts(want, got);
                }
                self.learn_parts(result, result2);
            }
            (Type::Named(id, of), Type::Named(id2, of2)) if id == id2 => {
                for (want, got) in of.iter().zip(of2.iter()) {
                    self.learn_parts(want, got);
                }
            }
            _ => {}
        }
    }

    pub fn generics(&self, id: Id) -> Rc<[Generic]> {
        self.generics.get(&id).cloned().unwrap_or_default()
    }

    pub fn has_ability(&self, ty: &Type, ability: Ability) -> bool {
        let inside = |ty: &Type| self.has_ability(ty, ability);
        match (ty, ability) {
            (Type::Wrong | Type::Never | Type::Open(_), _) => true,
            (Type::Generic(id, at), _) => {
                let own = self.generics(*id).get(*at).and_then(|g| g.ability);
                own == Some(ability)
                    // What can be saved, be a key or put in order can also be compared.
                    || ability == Ability::Equal
                        && matches!(
                            own,
                            Some(Ability::Key | Ability::Order | Ability::Number | Ability::Save)
                        )
                    || ability == Ability::Save
                        && matches!(own, Some(Ability::Key | Ability::Order | Ability::Number))
                    || ability == Ability::Order && own == Some(Ability::Number)
            }
            (Type::Private(of), _) => inside(of),
            (Type::Fn(..) | Type::View | Type::Look(_), _) => false,
            (Type::Maybe(of) | Type::List(of), Ability::Equal | Ability::Save) => inside(of),
            (Type::Map(key, value), Ability::Equal | Ability::Save) => inside(key) && inside(value),
            (Type::Named(id, _), _) => match (&self.nodes[*id], ability) {
                (Node::New(_), Ability::Order | Ability::Number) => false,
                (Node::New(_), _) => match self.inside.get(id) {
                    Some(of) => inside(of),
                    None => true,
                },
                (Node::Enum(tree), Ability::Key) => {
                    tree.cases.iter().all(|case| case.values.is_empty())
                }
                // Records are compared by which one it is. Their fields are asked about when they are saved.
                (_, Ability::Equal) => true,
                (Node::Record(_) | Node::Enum(_), Ability::Save) => {
                    !self.is_handle(*id) && self.unsaved_part(ty).is_none()
                }
                _ => false,
            },
            (_, Ability::Equal | Ability::Save) => true,
            (
                Type::Int | Type::Num | Type::Text | Type::Date | Type::Time | Type::Duration,
                Ability::Order,
            ) => true,
            (Type::Int | Type::Text, Ability::Key) => true,
            (Type::Int | Type::Num | Type::Duration, Ability::Number) => true,
            _ => false,
        }
    }

    /// Whether comparing two values of this type says something about a private one inside. Records are only compared by which one it is,
    /// except those of a `value type`.
    pub fn compares_private(&self, ty: &Type) -> bool {
        let mut left = vec![ty.clone()];
        let mut seen = vec![];
        while let Some(ty) = left.pop() {
            match &ty {
                Type::Private(_) => return true,
                Type::List(of) | Type::Maybe(of) => left.push((**of).clone()),
                Type::Map(key, value) => left.extend([(**key).clone(), (**value).clone()]),
                Type::Named(id, _) if !seen.contains(id) => {
                    seen.push(*id);
                    left.extend(self.inside.get(id).cloned());
                    let cases = self.cases(*id);
                    let values = cases.iter().flat_map(|case| &case.values);
                    left.extend(values.map(|(_, ty)| ty.clone()));
                    if self.is_value(*id) {
                        left.extend(self.fields(*id).iter().map(|field| field.ty.clone()));
                    }
                }
                _ => {}
            }
        }
        false
    }

    /// How a type gets a `key`, for one that needs it. A `value type` can't have one.
    pub(super) fn key_fix(&self, ty: &Type, where_: &str) -> String {
        match ty.open().0 {
            Type::Named(id, _) if self.is_value(*id) => {
                format!("leave out `value` before its type, and write `key` before {where_}")
            }
            _ => format!("write `key` before {where_}"),
        }
    }

    /// A `value type`, which never changes and is compared by what is inside.
    pub fn is_value(&self, id: Id) -> bool {
        matches!(&self.nodes[id], Node::Record(tree) if tree.is_value)
    }

    /// The part of a field that isn't a value: another place can change it, or nobody can compare what is inside.
    pub(super) fn changing_part(&self, ty: &Type) -> Option<String> {
        self.part_where(ty, &|ty| match ty {
            Type::Fn(..) | Type::View | Type::Look(_) => Some((self.show(ty), "")),
            Type::Named(id, _) if self.is_handle(*id) => Some((self.path_of(*id), "")),
            Type::Named(id, _) if matches!(self.nodes[*id], Node::Record(_)) => {
                (!self.is_value(*id)).then(|| (self.path_of(*id), ""))
            }
            _ => None,
        })
    }

    pub fn is_handle(&self, id: Id) -> bool {
        matches!(&self.nodes[id], Node::Record(tree) if matches!(&tree.kind, crate::tree::TypeKind::Record(fields) if fields.is_empty()))
            || matches!(self.nodes[id], Node::Scope(_))
    }

    /// The part of a type that can't be saved, such as a function, and the field that it's in.
    pub fn unsaved_part(&self, ty: &Type) -> Option<String> {
        self.part_where(ty, &|ty| match ty {
            Type::Fn(..) | Type::View | Type::Look(_) => Some((self.show(ty), "")),
            Type::Named(id, _) if self.is_handle(*id) => Some((self.path_of(*id), "")),
            Type::Generic(..) if !self.has_ability(ty, Ability::Save) => {
                Some((self.show(ty), ", which can be anything"))
            }
            _ => None,
        })
    }

    /// The part of a type that is private, and the field that it's in.
    pub fn private_part(&self, ty: &Type) -> Option<String> {
        self.part_where(ty, &|ty| {
            matches!(ty, Type::Private(_)).then(|| (self.show(ty), ""))
        })
    }

    /// The first part that `found` knows, by its name, then the field that it's in and what `found` adds.
    pub(super) fn part_where(
        &self,
        ty: &Type,
        found: &dyn Fn(&Type) -> Option<(String, &'static str)>,
    ) -> Option<String> {
        // With a list of its own, because types can hold each other in a long chain. Each one has the field it was found in.
        let mut left = vec![(ty.clone(), None)];
        let mut seen = vec![];
        while let Some((ty, field)) = left.pop() {
            if let Some((name, more)) = found(&ty) {
                let place = field.map_or(String::new(), |field| format!(" in {field}"));
                return Some(format!("`{name}`{place}{more}"));
            }
            match &ty {
                Type::List(of) | Type::Maybe(of) | Type::Private(of) => {
                    left.push(((**of).clone(), field));
                }
                Type::Map(key, value) => {
                    left.push(((**value).clone(), field.clone()));
                    left.push(((**key).clone(), field));
                }
                Type::Named(id, of) => {
                    if !seen.contains(id) {
                        seen.push(*id);
                        let path = self.path_of(*id);
                        let parts = self.parts_of(*id);
                        let parts = parts
                            .iter()
                            .rev()
                            .map(|(name, ty)| (ty.fill(*id, of), Some(format!("`{path}.{name}`"))));
                        left.extend(parts);
                        left.extend(self.inside.get(id).map(|ty| (ty.clone(), field.clone())));
                    }
                    // Also those of a type that was there before with others.
                    left.extend(of.iter().rev().map(|ty| (ty.clone(), field.clone())));
                }
                _ => {}
            }
        }
        None
    }

    /// The first `T?` in a list or a map, or inside another `T?`.
    pub fn badly_nested(&self, ty: &Type) -> bool {
        ty.any(&mut |ty| match ty {
            Type::List(of) => matches!(of.open().0, Type::Maybe(_)),
            Type::Map(_, of) => matches!(of.open().0, Type::Maybe(_)),
            _ => false,
        })
    }
}
