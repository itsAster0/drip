//! Types, and the inputs and fields that have one.

use super::{Reader, Res};
use crate::tree::{Expr, ExprKind, Field, Generic, Name, Path, Piece, Ty, TyKind};
use crate::words::Kind;

impl Reader<'_> {
    pub(super) fn ty(&mut self) -> Res<Ty> {
        self.nested(|r| {
            let start = r.at;
            let mut kind = r.plain_type()?;
            loop {
                // A `private text?` is a private `text?`, so the inner call has taken the sign.
                let found = r.kind();
                if found == Kind::OrElse
                    || found == Kind::Question && matches!(kind, TyKind::Maybe(_))
                {
                    return Err(r.error("A `T?` can't hold another `T?`", "write one `?`"));
                }
                let of = Box::new(Ty {
                    kind,
                    span: r.span(start),
                });
                kind = match found {
                    Kind::Question => {
                        r.tighten();
                        r.bump();
                        TyKind::Maybe(of)
                    }
                    Kind::Bang if matches!(of.kind, TyKind::OrError(..)) => {
                        return Err(r.error("A `T!` can't hold another `T!`", "write one `!`"));
                    }
                    Kind::Bang => {
                        r.tighten();
                        r.bump();
                        TyKind::OrError(of, r.error_kind()?)
                    }
                    _ => return Ok(*of),
                };
                r.wrap()?;
            }
        })
    }

    /// The `LoginError` of `Session!LoginError`. It touches the `!`, because `photo() -> Image!  on code: text` has
    /// something else there.
    fn error_kind(&mut self) -> Res<Option<Path>> {
        let text = self.text(self.at);
        if self.kind() == Kind::Name
            && self.gap() == 1
            && text.starts_with(|c: char| c.is_ascii_uppercase())
        {
            let fix = format!("write `!{text}`");
            return Err(self.error("No space goes between the `!` and the kind of error", &fix));
        }
        if self.kind() != Kind::Name || self.gap() > 0 {
            return Ok(None);
        }
        self.tighten();
        self.path("a kind of error").map(Some)
    }

    fn starts_type(&self, kind: Kind) -> bool {
        matches!(
            kind,
            Kind::Name | Kind::Nil | Kind::ParenOpen | Kind::BracketOpen
        )
    }

    fn plain_type(&mut self) -> Res<TyKind> {
        match self.kind() {
            Kind::Nil => {
                self.bump();
                Ok(TyKind::Nil)
            }
            Kind::Name if self.is("private") && self.starts_type(self.ahead(1)) => {
                self.bump();
                let ty = self.ty()?;
                // A `private text!` is a private text or an error, which isn't private.
                Ok(match ty.kind {
                    TyKind::OrError(of, kind) => {
                        let span = of.span;
                        let kind_of = TyKind::Private(of);
                        TyKind::OrError(
                            Box::new(Ty {
                                kind: kind_of,
                                span,
                            }),
                            kind,
                        )
                    }
                    _ => TyKind::Private(Box::new(ty)),
                })
            }
            Kind::Name if self.is("new") && self.starts_type(self.ahead(1)) => Err(self.error(
                "`new` is only for a type with a name",
                "write `type Name = new text` and use `Name`",
            )),
            Kind::Name => {
                let path = self.path("a type")?;
                let mut of = vec![];
                if self.kind() == Kind::Less {
                    self.angles(|r| {
                        of.push(r.ty()?);
                        Ok(())
                    })?;
                }
                Ok(TyKind::Named { path, of })
            }
            Kind::BracketOpen => {
                let (open, errors) = (self.at, self.errors.len());
                let mut inside = self.list(Kind::BracketClose, |r| {
                    let ty = r.ty()?;
                    let value = if r.eat(Kind::Colon) {
                        r.join();
                        Some(r.ty()?)
                    } else {
                        None
                    };
                    Ok((ty, value))
                });
                match inside.pop() {
                    Some((ty, None)) if inside.is_empty() => Ok(TyKind::List(Box::new(ty))),
                    Some((key, Some(value))) if inside.is_empty() => {
                        Ok(TyKind::Map(Box::new(key), Box::new(value)))
                    }
                    _ if self.errors.len() > errors => Err(super::Stop),
                    _ => {
                        let fix = "write `[T]` for a list or `[K: V]` for a map";
                        Err(self.error_at(self.span(open), "A list holds one type", fix))
                    }
                }
            }
            Kind::ParenOpen => {
                let (open, errors) = (self.at, self.errors.len());
                let mut inputs = self.list(Kind::ParenClose, Self::ty);
                if self.eat(Kind::Arrow) {
                    self.join();
                    return Ok(TyKind::Fn {
                        inputs,
                        result: Box::new(self.ty()?),
                    });
                }
                match inputs.pop() {
                    Some(ty) if inputs.is_empty() => Ok(TyKind::Paren(Box::new(ty))),
                    _ if self.errors.len() > errors => Err(super::Stop),
                    _ => {
                        let fix = "write what it gives, as in `(int) -> text`, or make a `type` with these fields";
                        Err(self.error_at(self.span(open), "This isn't a type", fix))
                    }
                }
            }
            _ => Err(self.expected("a type")),
        }
    }

    /// `<`, things with commas, `>`.
    fn angles(&mut self, mut read: impl FnMut(&mut Self) -> Res<()>) -> Res<()> {
        self.tighten();
        self.bump();
        self.tighten();
        loop {
            read(self)?;
            if !self.eat(Kind::Comma) {
                break;
            }
            self.join();
        }
        self.tighten();
        self.expect(Kind::More, "a `>`")?;
        Ok(())
    }

    /// The `<T: Key>` of a declaration.
    pub(super) fn generics(&mut self) -> Res<Vec<Generic>> {
        let mut generics = vec![];
        if self.kind() == Kind::Less {
            self.angles(|r| {
                let name = r.capital("a type")?;
                let ability = if r.eat(Kind::Colon) {
                    Some(r.name("an ability")?)
                } else {
                    None
                };
                generics.push(Generic { name, ability });
                Ok(())
            })?;
        }
        Ok(generics)
    }

    pub(super) fn inputs(&mut self, key: bool) -> Res<Vec<Field>> {
        if self.kind() != Kind::ParenOpen {
            return Err(self.expected("the inputs in `( )`"));
        }
        self.tighten();
        Ok(self.list(Kind::ParenClose, |r| r.field("an input", key)))
    }

    /// `key name: Type = value`
    pub(super) fn field(&mut self, what: &str, may_be_key: bool) -> Res<Field> {
        let (doc, start) = (self.doc(), self.at);
        let key = self.is("key") && self.ahead(1) == Kind::Name;
        if key {
            if !may_be_key {
                self.error(
                    "Only a field of a `type` and the input of a `scope` or a `view` can be a `key`",
                    "leave out `key`",
                );
            }
            self.bump();
        }
        // Only the language's own empty built-ins keep a reserved input name, as in `t.date(in: zone)`.
        let reserved = self.language
            && what == "an input"
            && crate::words::reserved(self.text(self.at)).is_some()
            && self.ahead(1) == Kind::Colon;
        let name = if reserved {
            let at = self.bump();
            Name {
                text: self.text(at).to_string(),
                span: self.word_span(at),
            }
        } else {
            self.lower(what)?
        };
        if self.is("as") && self.ahead(1) == Kind::Quote {
            let fix = format!(
                "write `{}: text as \"..\"`, or whatever type it has",
                name.text
            );
            return Err(self.error("`as` comes after the type", &fix));
        }
        if !self.eat(Kind::Colon) {
            let (found, name) = (self.found(), &name.text);
            let message = format!("`{name}` needs a type, but found {found}");
            let fix = format!("write `{name}: int`, or whatever it is");
            return Err(self.error(message, &fix));
        }
        self.join();
        let ty = self.ty()?;
        if what == "an input" && self.is("as") && self.ahead(1) == Kind::Quote {
            return Err(self.error(
                "Only a field of a `type` and a case of an `enum` have another name outside",
                "leave out the `as` and its text",
            ));
        }
        let outside = self.outside()?;
        let default = if self.eat(Kind::Set) {
            self.join();
            Some(self.value()?)
        } else {
            None
        };
        if self.is("as") && self.ahead(1) == Kind::Quote {
            let fix = "write it right after the type, and the default after it";
            return Err(self.error("`as` comes before the default", fix));
        }
        Ok(Field {
            doc,
            key,
            name,
            ty,
            outside,
            default,
            span: self.span(start),
        })
    }

    /// `as "firstName"`
    pub(super) fn outside(&mut self) -> Res<Option<Expr>> {
        if !self.is("as") || self.ahead(1) != Kind::Quote {
            return Ok(None);
        }
        self.bump();
        let name = self.text_value()?;
        if let ExprKind::Text(pieces) = &name.kind
            && !matches!(&**pieces, [Piece::Text(text)] if !text.chars().any(char::is_control))
        {
            self.error_at(
                name.span,
                "This can't be a name outside",
                "write a text of one line without values in it, and `\\{` for a brace",
            );
        }
        Ok(Some(name))
    }
}
