//! Random programs give the same as a second, simple way to work them out: the one in this file, which goes through the tree. They
//! give it with all improvements, with none, and with each one alone.

use drip_compiler::improve::{ALL, Improvement, without};
use drip_compiler::{Source, build, check, typed};
use drip_vm::{Limits, Vm};
use std::fmt::Write;
use std::rc::Rc;

struct Random(u64);

impl Random {
    fn below(&mut self, count: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % count as u64) as usize
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Type {
    Int,
    Bool,
    Text,
    List,
    Maybe,
    Maybes,
    Shape,
    Item,
}

const TYPES: [(Type, &str); 8] = [
    (Type::Int, "int"),
    (Type::Bool, "bool"),
    (Type::Text, "text"),
    (Type::List, "[int]"),
    (Type::Maybe, "int?"),
    (Type::Maybes, "[int?]"),
    (Type::Shape, "Shape"),
    (Type::Item, "Item"),
];

const START: &str = "\
enum Shape { Dot, Line(length: int), Named(name: text, sides: [int], extra: int?) }
type Item { count: int, name: text, all: [int], more: int? }
fn pick(n: int, a: int, b: int) -> int { if n % 2 == 0 { a } else { b } }
fn grow(all: [int], n: int) -> [int] {
  var new = all
  new.push(n)
  return new
}
fn list(all: [int]) -> [int] { all }
fn long(n: int) -> [int] {
  var all: [int] = []
  for i in 0..600 { all.push(i % 13 * n % 11) }
  return all
}
fn maybe(n: int?) -> int? { n }
fn maybes(all: [int?]) -> [int?] { all }
fn add(all: [int?], n: int?) -> [int?] {
  var new = all
  new.push(n)
  return new
}
fn halves(all: [int]) -> [int?] { all.map(n => if n % 2 == 0 { div(n, 2) } else { nil }) }
fn there(all: [int?]) -> [int] {
  var new: [int] = []
  for n in all { if let it = n { new.push(it) } }
  return new
}
fn careful(n: int) -> int! { if n % 3 == 0 { fail(\"no {n}\") } else { n * 2 } }
fn size(shape: Shape) -> int {
  return match shape {
    .Line(length) => length
    .Named(name, sides, extra) => name.len + sides.len + (extra ?? 0)
    _ => 0
  }
}
";

#[derive(Clone, PartialEq, Debug)]
enum Value {
    Int(i64),
    Bool(bool),
    Text(String),
    List(Vec<i64>),
    Maybe(Option<i64>),
    Maybes(Vec<Option<i64>>),
    Dot,
    Line(i64),
    Named(String, Vec<i64>, Option<i64>),
    /// Its place in the heap.
    Item(usize),
}
use Value as V;

/// An expression: how it's written, and its parts.
#[derive(Clone)]
enum Expr {
    Const(Value),
    Name(usize),
    /// What stands before, between and after the parts, and what they give together.
    Of(
        &'static [&'static str],
        fn(&mut Run, &[Value]) -> End,
        Vec<Expr>,
    ),
    /// `if` with one expression in each branch
    If(Box<[Expr; 3]>),
    /// `??` `&&` `||`, whose right side only counts sometimes
    Short(&'static str, Box<[Expr; 2]>),
    /// A small function for each item of a list that uses a name from outside
    Map(Box<Expr>, usize, usize),
    /// A small function with a body of its own for each item of a list: which one of [`TAKES`], the list, the item, the body, and what
    /// that gives.
    Each(usize, Box<Expr>, usize, Vec<Stmt>, Box<Expr>),
    /// A function that was made for this program, and its inputs.
    Call(usize, Vec<Expr>),
}

/// What calls a small function for each item, and what the small one gives.
const TAKES: [(&str, Type); 2] = [("map", Type::Int), ("filter", Type::Bool)];

/// A small function. Each name is there only once in a program, so its names and the ones of `main` never mix.
struct Function {
    inputs: Vec<(usize, Type)>,
    result: Type,
    /// Whether it gives a `T!`.
    fails: bool,
    body: Vec<Stmt>,
    gives: Expr,
}

#[derive(Clone)]
enum Stmt {
    Let(usize, bool, Type, Expr),
    Set(usize, &'static str, Expr),
    Push(usize, Expr),
    SetField(usize, Expr),
    PushField(usize, Expr),
    SetAt(usize, Expr, Expr),
    If(Expr, Vec<Stmt>, Vec<Stmt>),
    /// The name, from where to where, and whether it leaves early.
    For(usize, i64, i64, Expr, Vec<Stmt>),
    /// The name of an item, the name of its place, the list.
    Each(usize, usize, Expr, Vec<Stmt>),
    IfLet(usize, Expr, Vec<Stmt>, Vec<Stmt>),
    /// `let n = careful(..) else err { .. }`: the name, the call, the name of the error, and what is given then. That is the
    /// message in `main`, and the error itself in a function that can fail.
    Careful(usize, Expr, usize, Option<Expr>),
    /// `return` in the middle, when something is true.
    Return(Expr, Expr),
    /// `break` or `continue` in the middle, when something is true.
    Leave(bool, Expr),
    /// One after the other, without a block of their own.
    Many(Vec<Stmt>),
}

/// The name of the bug that ended it.
type End = Result<Value, &'static str>;

/// What a call gives when it fails instead of a value. The message is in [`Run::why`].
const REFUSED: &str = "refused";

/// Some programs double a text or a list in a loop. What they give isn't compared.
const TOO_LARGE: &str = "too large";

#[derive(Default)]
struct Run {
    work: usize,
    names: Vec<Value>,
    items: Vec<(i64, String, Vec<i64>, Option<i64>)>,
    functions: Rc<[Function]>,
    /// The message of the last error.
    why: String,
}

struct Make {
    random: Random,
    /// The type of each name, whether it can be set, and whether it's visible.
    names: Vec<(Type, bool, bool)>,
    /// Whether a `break` or a `continue` can stand here.
    in_loop: bool,
    functions: Vec<Function>,
    /// What the function that is being made gives, and whether it can fail. Nothing in `main`.
    result: Option<(Type, bool)>,
}

fn int(value: &Value) -> i64 {
    match value {
        V::Int(n) => *n,
        _ => panic!("not an int: {value:?}"),
    }
}

fn list(value: &Value) -> &Vec<i64> {
    match value {
        V::List(all) => all,
        _ => panic!("not a list: {value:?}"),
    }
}

fn text(value: &Value) -> &String {
    match value {
        V::Text(text) => text,
        _ => panic!("not a text: {value:?}"),
    }
}

fn maybe(value: &Value) -> Option<i64> {
    match value {
        V::Maybe(n) => *n,
        _ => panic!("not an int?: {value:?}"),
    }
}

fn maybes(value: &Value) -> &Vec<Option<i64>> {
    match value {
        V::Maybes(all) => all,
        _ => panic!("not an [int?]: {value:?}"),
    }
}

fn whole(value: Option<i64>) -> End {
    value.map(V::Int).ok_or("Overflow")
}

fn same(a: &Value, b: &Value) -> End {
    Ok(V::Bool(a == b))
}

/// The parts of a text between each `at`. An empty one gives each character.
fn parts(all: &Value, at: &Value) -> Vec<String> {
    match text(at).as_str() {
        "" => text(all).chars().map(String::from).collect(),
        at => text(all).split(at).map(String::from).collect(),
    }
}

const INTS: [Type; 3] = [Type::Int; 3];

type Form = (
    Type,
    &'static [Type],
    &'static [&'static str],
    fn(&mut Run, &[Value]) -> End,
);

/// Every kind of expression with parts: its type, the types of its parts, how it's written and what it gives.
const FORMS: &[Form] = &[
    (
        Type::Int,
        &[INTS[0], INTS[1]],
        &["(", " + ", ")"],
        |_, v| whole(int(&v[0]).checked_add(int(&v[1]))),
    ),
    (
        Type::Int,
        &[INTS[0], INTS[1]],
        &["(", " - ", ")"],
        |_, v| whole(int(&v[0]).checked_sub(int(&v[1]))),
    ),
    (
        Type::Int,
        &[INTS[0], INTS[1]],
        &["(", " * ", ")"],
        |_, v| whole(int(&v[0]).checked_mul(int(&v[1]))),
    ),
    (
        Type::Int,
        &[INTS[0], INTS[1]],
        &["div(", ", ", ")"],
        |_, v| {
            let (a, b) = (int(&v[0]), int(&v[1]));
            if b == 0 {
                return Err("DivZero");
            }
            let down = a.checked_div_euclid(b).map(|q| {
                if b < 0 && a.rem_euclid(b) != 0 {
                    q - 1
                } else {
                    q
                }
            });
            whole(down)
        },
    ),
    (Type::Int, &[Type::Int], &["(", " % 7)"], |_, v| {
        whole(Some(int(&v[0]).rem_euclid(7)))
    }),
    (Type::Int, &[Type::Int], &["-(", ")"], |_, v| {
        whole(int(&v[0]).checked_neg())
    }),
    (Type::Int, &INTS, &["pick(", ", ", ", ", ")"], |_, v| {
        Ok(v[if int(&v[0]) % 2 == 0 { 1 } else { 2 }].clone())
    }),
    // The inputs by their names, in another order.
    (
        Type::Int,
        &INTS,
        &["pick(b: ", ", n: ", ", a: ", ")"],
        |_, v| Ok(v[if int(&v[1]) % 2 == 0 { 2 } else { 0 }].clone()),
    ),
    (Type::Int, &[Type::List], &["", ".len"], |_, v| {
        whole(Some(list(&v[0]).len() as i64))
    }),
    (Type::Int, &[Type::Text], &["", ".len"], |_, v| {
        whole(Some(text(&v[0]).chars().count() as i64))
    }),
    (Type::Int, &[Type::List], &["", ".sum()"], |_, v| {
        whole(
            list(&v[0])
                .iter()
                .try_fold(0i64, |all, n| all.checked_add(*n)),
        )
    }),
    (
        Type::Int,
        &[Type::List, Type::Int],
        &["", "[", " % 3]"],
        |_, v| {
            let at = int(&v[1]).rem_euclid(3) as usize;
            list(&v[0]).get(at).map(|n| V::Int(*n)).ok_or("Range")
        },
    ),
    (Type::Int, &[Type::Shape], &["size(", ")"], |_, v| {
        whole(Some(match &v[0] {
            V::Line(length) => *length,
            V::Named(name, sides, extra) => {
                let sum = name.chars().count() as i64 + sides.len() as i64;
                return whole(sum.checked_add(extra.unwrap_or(0)));
            }
            _ => 0,
        }))
    }),
    (
        Type::Int,
        &[Type::Item],
        &["", ".count"],
        |run, v| match v[0] {
            V::Item(at) => Ok(V::Int(run.items[at].0)),
            _ => unreachable!(),
        },
    ),
    (
        Type::Bool,
        &[Type::Int, Type::Int],
        &["(", " < ", ")"],
        |_, v| Ok(V::Bool(int(&v[0]) < int(&v[1]))),
    ),
    (
        Type::Bool,
        &[Type::Int, Type::Int],
        &["(", " >= ", ")"],
        |_, v| Ok(V::Bool(int(&v[0]) >= int(&v[1]))),
    ),
    (
        Type::Bool,
        &[Type::Int, Type::Int],
        &["(", " == ", ")"],
        |_, v| same(&v[0], &v[1]),
    ),
    (
        Type::Bool,
        &[Type::Text, Type::Text],
        &["(", " == ", ")"],
        |_, v| same(&v[0], &v[1]),
    ),
    (
        Type::Bool,
        &[Type::List, Type::List],
        &["(", " == ", ")"],
        |_, v| same(&v[0], &v[1]),
    ),
    (
        Type::Bool,
        &[Type::Maybe, Type::Maybe],
        &["(", " == ", ")"],
        |_, v| same(&v[0], &v[1]),
    ),
    (
        Type::Bool,
        &[Type::Shape, Type::Shape],
        &["(", " == ", ")"],
        |_, v| same(&v[0], &v[1]),
    ),
    (
        Type::Bool,
        &[Type::Item, Type::Item],
        &["(", " == ", ")"],
        |_, v| same(&v[0], &v[1]),
    ),
    (Type::Bool, &[Type::Bool], &["!", ""], |_, v| {
        Ok(V::Bool(v[0] == V::Bool(false)))
    }),
    (
        Type::Bool,
        &[Type::List, Type::Int],
        &["", ".has(", ")"],
        |_, v| Ok(V::Bool(list(&v[0]).contains(&int(&v[1])))),
    ),
    (
        Type::Text,
        &[Type::Int, Type::Bool],
        &["\"{", "} and {", "}\""],
        |_, v| match v[1] {
            V::Bool(good) => Ok(V::Text(format!("{} and {good}", int(&v[0])))),
            _ => unreachable!(),
        },
    ),
    (
        Type::Text,
        &[Type::Text, Type::Text],
        &["\"{", "}{", "}\""],
        |_, v| Ok(V::Text(format!("{}{}", text(&v[0]), text(&v[1])))),
    ),
    (
        Type::Text,
        &[Type::Text, Type::Int, Type::Int],
        // Only sometimes a part that isn't there
        &["\"a{", "}\".slice(", " % 2, ", " % 2 + 1)"],
        |_, v| {
            let all = format!("a{}", text(&v[0]));
            let (from, to) = (int(&v[1]).rem_euclid(2), int(&v[2]).rem_euclid(2) + 1);
            if to > all.chars().count() as i64 {
                return Err("Range");
            }
            let part = all.chars().skip(from as usize);
            Ok(V::Text(part.take((to - from) as usize).collect()))
        },
    ),
    (
        Type::Text,
        &[Type::Text, Type::Text, Type::Text],
        &["", ".split(", ").join(", ")"],
        |_, v| Ok(V::Text(parts(&v[0], &v[1]).join(text(&v[2])))),
    ),
    // The characters after those of the text.
    (
        Type::Text,
        &[Type::Text],
        &["", ".codes().map(n => character(n + 1)).join(\"\")"],
        |_, v| {
            let next = |c| char::from_u32(u32::from(c) + 1).ok_or("Range");
            let all: Result<String, _> = text(&v[0]).chars().map(next).collect();
            all.map(V::Text)
        },
    ),
    (Type::Int, &[Type::Text], &["", ".codes().sum()"], |_, v| {
        let codes = text(&v[0]).chars().map(|c| i64::from(u32::from(c)));
        whole(Some(codes.sum()))
    }),
    (
        Type::Text,
        &[Type::Text, Type::Text],
        &["", ".split(", ").sort().join(\"-\")"],
        |_, v| {
            let mut all = parts(&v[0], &v[1]);
            all.sort();
            Ok(V::Text(all.join("-")))
        },
    ),
    (
        Type::Int,
        &[Type::Text, Type::Text],
        &["", ".split(", ").len"],
        |_, v| whole(Some(parts(&v[0], &v[1]).len() as i64)),
    ),
    (
        Type::Bool,
        &[Type::Text, Type::Text],
        &["(", " < ", ")"],
        |_, v| Ok(V::Bool(text(&v[0]) < text(&v[1]))),
    ),
    (
        Type::Bool,
        &[Type::Text, Type::Text],
        &["", ".has(", ")"],
        |_, v| Ok(V::Bool(text(&v[0]).contains(text(&v[1])))),
    ),
    (
        Type::Maybe,
        &[Type::Text, Type::Text],
        &["", ".find(", ")"],
        |_, v| {
            let all = text(&v[0]);
            let at = all.find(text(&v[1]));
            Ok(V::Maybe(at.map(|at| all[..at].chars().count() as i64)))
        },
    ),
    (Type::List, &INTS, &["[", ", ", ", ", "]"], |_, v| {
        Ok(V::List(v.iter().map(int).collect()))
    }),
    (
        Type::List,
        &[Type::List, Type::Int],
        &["grow(", ", ", ")"],
        |_, v| {
            let mut all = list(&v[0]).clone();
            all.push(int(&v[1]));
            Ok(V::List(all))
        },
    ),
    (Type::List, &[Type::List], &["", ".sort()"], |_, v| {
        let mut all = list(&v[0]).clone();
        all.sort_unstable();
        Ok(V::List(all))
    }),
    (Type::List, &[Type::List], &["", ".reverse()"], |_, v| {
        Ok(V::List(list(&v[0]).iter().rev().copied().collect()))
    }),
    (
        Type::Maybe,
        &[Type::List, Type::Int],
        &["", ".get(", ")"],
        |_, v| {
            let at = usize::try_from(int(&v[1])).ok();
            Ok(V::Maybe(at.and_then(|at| list(&v[0]).get(at).copied())))
        },
    ),
    (Type::Maybe, &[Type::List], &["", ".max()"], |_, v| {
        Ok(V::Maybe(list(&v[0]).iter().max().copied()))
    }),
    (
        Type::Maybe,
        &[Type::Maybes, Type::Int],
        &["", ".get(", ")"],
        |_, v| {
            let at = usize::try_from(int(&v[1])).ok();
            let item = at.and_then(|at| maybes(&v[0]).get(at).copied());
            Ok(V::Maybe(item.flatten()))
        },
    ),
    (
        Type::Maybe,
        &[Type::Maybes, Type::Int],
        &["", "[", " % 3]"],
        |_, v| {
            let at = int(&v[1]).rem_euclid(3) as usize;
            maybes(&v[0]).get(at).map(|n| V::Maybe(*n)).ok_or("Range")
        },
    ),
    // `None` comes before all others, as `nil` does.
    (Type::Maybe, &[Type::Maybes], &["", ".min()"], |_, v| {
        Ok(V::Maybe(maybes(&v[0]).iter().min().copied().flatten()))
    }),
    (Type::Maybe, &[Type::Maybes], &["", ".max()"], |_, v| {
        Ok(V::Maybe(maybes(&v[0]).iter().max().copied().flatten()))
    }),
    (
        Type::Maybes,
        &[Type::Maybe, Type::Int, Type::Maybe],
        &["[", ", ", ", ", "]"],
        |_, v| {
            let all = vec![maybe(&v[0]), Some(int(&v[1])), maybe(&v[2])];
            Ok(V::Maybes(all))
        },
    ),
    (
        Type::Maybes,
        &[Type::Maybes, Type::Maybe],
        &["add(", ", ", ")"],
        |_, v| {
            let mut all = maybes(&v[0]).clone();
            all.push(maybe(&v[1]));
            Ok(V::Maybes(all))
        },
    ),
    (Type::Maybes, &[Type::List], &["halves(", ")"], |_, v| {
        let half = |n: &i64| (n % 2 == 0).then_some(n / 2);
        Ok(V::Maybes(list(&v[0]).iter().map(half).collect()))
    }),
    (Type::Maybes, &[Type::Maybes], &["", ".sort()"], |_, v| {
        let mut all = maybes(&v[0]).clone();
        all.sort_unstable();
        Ok(V::Maybes(all))
    }),
    (
        Type::Maybes,
        &[Type::Maybes],
        &["", ".reverse()"],
        |_, v| Ok(V::Maybes(maybes(&v[0]).iter().rev().copied().collect())),
    ),
    (Type::List, &[Type::Maybes], &["there(", ")"], |_, v| {
        Ok(V::List(maybes(&v[0]).iter().flatten().copied().collect()))
    }),
    (Type::Int, &[Type::Maybes], &["", ".len"], |_, v| {
        whole(Some(maybes(&v[0]).len() as i64))
    }),
    (
        Type::Bool,
        &[Type::Maybes, Type::Maybe],
        &["", ".has(", ")"],
        |_, v| Ok(V::Bool(maybes(&v[0]).contains(&maybe(&v[1])))),
    ),
    (
        Type::Bool,
        &[Type::Maybes, Type::Maybes],
        &["(", " == ", ")"],
        |_, v| same(&v[0], &v[1]),
    ),
    (Type::Shape, &[Type::Int], &["Shape.Line(", ")"], |_, v| {
        Ok(V::Line(int(&v[0])))
    }),
    (
        Type::Shape,
        &[Type::Text, Type::List, Type::Maybe],
        &["Shape.Named(", ", ", ", ", ")"],
        |_, v| {
            Ok(V::Named(
                text(&v[0]).clone(),
                list(&v[1]).clone(),
                maybe(&v[2]),
            ))
        },
    ),
    (
        Type::Item,
        &[Type::Int, Type::Text, Type::List, Type::Maybe],
        &["Item { count: ", ", name: ", ", all: ", ", more: ", " }"],
        |run, v| {
            let item = (
                int(&v[0]),
                text(&v[1]).clone(),
                list(&v[2]).clone(),
                maybe(&v[3]),
            );
            run.items.push(item);
            Ok(V::Item(run.items.len() - 1))
        },
    ),
    (
        Type::Item,
        &[Type::Item, Type::Int],
        &["Item { ..", ", count: ", " }"],
        |run, v| {
            let V::Item(at) = v[0] else { unreachable!() };
            let mut item = run.items[at].clone();
            item.0 = int(&v[1]);
            run.items.push(item);
            Ok(V::Item(run.items.len() - 1))
        },
    ),
];

impl Make {
    /// A visible name of this type.
    fn name(&mut self, ty: Type, set: bool) -> Option<usize> {
        let fit: Vec<usize> = (0..self.names.len())
            .filter(|&at| {
                let (own, var, visible) = self.names[at];
                own == ty && visible && (var || !set)
            })
            .collect();
        (!fit.is_empty()).then(|| fit[self.random.below(fit.len())])
    }

    fn new_name(&mut self, ty: Type, var: bool) -> usize {
        self.names.push((ty, var, true));
        self.names.len() - 1
    }

    fn constant(&mut self, ty: Type) -> Expr {
        let n = self.random.below(12) as i64 - 3;
        let words = ["", "a", "žl", "Milk \"1\""];
        Expr::Const(match ty {
            Type::Int if self.random.below(40) == 0 => V::Int(i64::MAX),
            Type::Int => V::Int(n),
            Type::Bool => V::Bool(n > 2),
            Type::Text => V::Text(words[self.random.below(words.len())].into()),
            Type::List => V::List((0..n.max(0)).collect()),
            Type::Maybe => V::Maybe((n > 0).then_some(n)),
            Type::Maybes => V::Maybes((0..n.max(0)).map(|n| (n % 3 > 0).then_some(n)).collect()),
            Type::Shape => V::Dot,
            Type::Item => {
                let form = FORMS.iter().find(|form| form.0 == Type::Item).unwrap();
                let parts = form.1.iter().map(|ty| self.constant(*ty)).collect();
                return Expr::Of(form.2, form.3, parts);
            }
        })
    }

    fn expr(&mut self, ty: Type, deep: usize) -> Expr {
        let kind = self.random.below(10);
        if deep == 0 || kind < 3 {
            return match self.name(ty, false) {
                Some(name) if self.random.below(4) > 0 => Expr::Name(name),
                _ => self.constant(ty),
            };
        }
        if (6..8).contains(&kind)
            && let Some(call) = self.call(ty, false, deep)
        {
            return call;
        }
        if kind == 3 {
            let parts = [Type::Bool, ty, ty].map(|ty| self.expr(ty, deep - 1));
            return Expr::If(Box::new(parts));
        }
        if kind == 5 && matches!(ty, Type::Int | Type::Bool) {
            let (sign, left) = match ty {
                Type::Int => ("??", Type::Maybe),
                _ => (["&&", "||"][self.random.below(2)], ty),
            };
            let parts = [left, ty].map(|ty| self.expr(ty, deep - 1));
            return Expr::Short(sign, Box::new(parts));
        }
        if kind == 4
            && ty == Type::List
            && let Some(outside) = self.name(Type::Int, false)
        {
            let of = self.expr(ty, deep - 1);
            // The name of the item, which only the small function sees.
            let item = self.new_name(Type::Int, false);
            self.names[item].2 = false;
            return Expr::Map(Box::new(of), item, outside);
        }
        let forms: Vec<&Form> = FORMS.iter().filter(|form| form.0 == ty).collect();
        if forms.is_empty() {
            return self.constant(ty);
        }
        let form = forms[self.random.below(forms.len())];
        let parts = form.1.iter().map(|ty| self.expr(*ty, deep - 1)).collect();
        Expr::Of(form.2, form.3, parts)
    }

    /// A call of a function with this result.
    fn call(&mut self, ty: Type, fails: bool, deep: usize) -> Option<Expr> {
        let fit: Vec<usize> = (0..self.functions.len())
            .filter(|&at| (self.functions[at].result, self.functions[at].fails) == (ty, fails))
            .collect();
        if fit.is_empty() {
            return None;
        }
        let at = fit[self.random.below(fit.len())];
        let types: Vec<Type> = self.functions[at].inputs.iter().map(|it| it.1).collect();
        let inputs = types
            .into_iter()
            .map(|ty| self.expr(ty, deep.saturating_sub(1)))
            .collect();
        Some(Expr::Call(at, inputs))
    }

    /// A function that uses only the ones before it.
    fn function(&mut self) {
        let any = |make: &mut Self| TYPES[make.random.below(TYPES.len())].0;
        let result = any(self);
        let fails = self.random.below(3) == 0;
        self.result = Some((result, fails));
        let inputs = (0..1 + self.random.below(3))
            .map(|_| {
                let ty = any(self);
                (self.new_name(ty, false), ty)
            })
            .collect();
        let count = self.random.below(4);
        let body = (0..count).filter_map(|_| self.statement(1)).collect();
        let gives = self.expr(result, 2);
        self.names.iter_mut().for_each(|name| name.2 = false);
        self.result = None;
        self.functions.push(Function {
            inputs,
            result,
            fails,
            body,
            gives,
        });
    }

    fn block(&mut self, deep: usize) -> Vec<Stmt> {
        let seen = self.names.len();
        let count = 1 + self.random.below(4);
        let all = (0..count).filter_map(|_| self.statement(deep)).collect();
        for name in &mut self.names[seen..] {
            name.2 = false;
        }
        all
    }

    /// What runs in each round of a loop.
    fn body(&mut self, deep: usize) -> Vec<Stmt> {
        let before = std::mem::replace(&mut self.in_loop, true);
        let body = self.block(deep);
        self.in_loop = before;
        body
    }

    /// Something that is true in some rounds only, by the number of the round or by an item.
    fn sometimes(&mut self, by: usize) -> Expr {
        let form = FORMS.iter().filter(|form| form.1 == [Type::Int; 2]);
        let form: Vec<&Form> = form.filter(|form| form.0 == Type::Bool).collect();
        let form = form[self.random.below(form.len())];
        let with = Expr::Const(V::Int(self.random.below(5) as i64));
        Expr::Of(form.2, form.3, vec![Expr::Name(by), with])
    }

    /// Something true or false that depends on this name.
    fn test_of(&mut self, name: usize) -> Expr {
        let ty = self.names[name].0;
        if ty == Type::Bool {
            let own = Expr::Name(name);
            return match self.random.below(4) {
                0 | 1 => own,
                2 => {
                    let form = FORMS.iter().find(|form| form.1 == [Type::Bool]).unwrap();
                    Expr::Of(form.2, form.3, vec![own])
                }
                _ => {
                    let sign = ["&&", "||"][self.random.below(2)];
                    let mut parts = [own, self.expr(ty, 1)];
                    if self.random.below(2) == 0 {
                        parts.swap(0, 1);
                    }
                    Expr::Short(sign, Box::new(parts))
                }
            };
        }
        let forms = FORMS.iter().filter(|form| form.0 == Type::Bool);
        let forms: Vec<&Form> = forms.filter(|form| form.1.contains(&ty)).collect();
        let form = forms[self.random.below(forms.len())];
        let at = form.1.iter().position(|it| *it == ty).unwrap();
        let mut parts: Vec<Expr> = form.1.iter().map(|ty| self.expr(*ty, 1)).collect();
        parts[at] = Expr::Name(name);
        Expr::Of(form.2, form.3, parts)
    }

    /// Variables that a loop sets in some rounds and reads in later ones. Most of them are read nowhere else.
    fn rounds(&mut self, deep: usize) -> Stmt {
        let mut all = vec![];
        let count = self.new_name(Type::Int, true);
        all.push(Stmt::Let(count, true, Type::Int, Expr::Const(V::Int(0))));
        let mut vars = vec![];
        for _ in 0..1 + self.random.below(2) {
            let ty = match self.random.below(2) {
                0 => Type::Bool,
                _ => TYPES[self.random.below(TYPES.len())].0,
            };
            let first = self.expr(ty, 1);
            vars.push(self.new_name(ty, true));
            all.push(Stmt::Let(vars[vars.len() - 1], true, ty, first));
        }

        let seen = self.names.len();
        let by = self.new_name(Type::Int, false);
        let before = std::mem::replace(&mut self.in_loop, true);
        let mut body = vec![];
        for _ in 0..2 + self.random.below(4) {
            let var = vars[self.random.below(vars.len())];
            match self.random.below(8) {
                0..=2 => {
                    let test = self.sometimes(by);
                    let ty = self.names[var].0;
                    // Often just the other way round, or what another name has.
                    let to = match (ty, self.random.below(4), self.name(ty, false)) {
                        (Type::Bool, 0, _) => {
                            let form = FORMS.iter().find(|form| form.1 == [ty]).unwrap();
                            Expr::Of(form.2, form.3, vec![self.expr(ty, 1)])
                        }
                        (_, 1, Some(other)) => Expr::Name(other),
                        _ => self.expr(ty, 2),
                    };
                    let set = Stmt::Set(var, "=", to);
                    let other = match self.random.below(3) {
                        0 => self.block(0),
                        _ => vec![],
                    };
                    body.push(match self.random.below(4) {
                        0 => Stmt::If(test, other, vec![set]),
                        _ => Stmt::If(test, vec![set], other),
                    });
                }
                3..=5 => {
                    // A constant, or something that is worked out in each round and that nobody needs after that.
                    let times = self.random.below(3) as i64;
                    let with = ["+=", "-="][self.random.below(2)];
                    let add = |n| {
                        let n = Expr::Const(V::Int(n));
                        let value = match times {
                            0 => n,
                            _ => Expr::Of(
                                &["(", " * ", ")"],
                                |_, v| Ok(V::Int(int(&v[0]) * int(&v[1]))),
                                vec![Expr::Name(by), n],
                            ),
                        };
                        vec![Stmt::Set(count, with, value)]
                    };
                    let other = match self.random.below(2) {
                        0 => add(100),
                        _ => vec![],
                    };
                    body.push(Stmt::If(self.test_of(var), add(1), other));
                }
                6 => body.push(Stmt::Leave(self.random.below(2) == 0, self.sometimes(by))),
                _ if deep > 0 => body.extend(self.statement(deep - 1)),
                _ => {}
            }
        }
        self.in_loop = before;
        for name in &mut self.names[seen..] {
            name.2 = false;
        }

        let to = 2 + self.random.below(5) as i64;
        all.push(match self.random.below(2) {
            0 => Stmt::For(by, 0, to, Expr::Const(V::Bool(false)), body),
            _ => {
                let over = (0..to).map(|_| self.random.below(5) as i64).collect();
                let place = self.new_name(Type::Int, false);
                self.names[place].2 = false;
                let over = match self.random.below(2) {
                    0 => Expr::Const(V::List(over)),
                    // Enough for the interpreter to take many rows at a time.
                    _ => Expr::Of(
                        &["long(", ")"],
                        |_, v| {
                            let n = int(&v[0]);
                            let all = (0..600).map(|i| i % 13 * n % 11);
                            Ok(V::List(all.collect()))
                        },
                        vec![Expr::Const(V::Int(to))],
                    ),
                };
                Stmt::Each(by, place, over, body)
            }
        });
        for var in vars {
            self.names[var].2 = self.random.below(4) == 0;
        }
        Stmt::Many(all)
    }

    /// A list that goes through a small function with a body, often with a loop in it.
    fn each(&mut self, deep: usize) -> Expr {
        let of = self.expr(Type::List, 2);
        let takes = self.random.below(TAKES.len());
        let result = TAKES[takes].1;
        let names = self.names.clone();
        // It can read the names around it but can't set them.
        self.names.iter_mut().for_each(|name| name.1 = false);
        let outside = (
            std::mem::replace(&mut self.in_loop, false),
            self.result.replace((result, false)),
        );
        let item = self.new_name(Type::Int, false);
        let mut body = vec![];
        if self.random.below(2) == 0 {
            body.push(self.rounds(deep - 1));
        }
        for _ in 0..self.random.below(3) {
            body.extend(self.statement(deep - 1));
        }
        let gives = self.expr(result, 2);
        (self.in_loop, self.result) = outside;
        let own = self.names.split_off(names.len());
        self.names = names;
        self.names
            .extend(own.into_iter().map(|(ty, var, _)| (ty, var, false)));
        Expr::Each(takes, Box::new(of), item, body, Box::new(gives))
    }

    fn statement(&mut self, deep: usize) -> Option<Stmt> {
        let ty = TYPES[self.random.below(TYPES.len())].0;
        if let Some((result, _)) = self.result
            && self.random.below(4) == 0
        {
            return Some(Stmt::Return(self.expr(Type::Bool, 2), self.expr(result, 1)));
        }
        if self.in_loop && self.random.below(8) == 0 {
            return Some(Stmt::Leave(
                self.random.below(2) == 0,
                self.expr(Type::Bool, 2),
            ));
        }
        Some(match self.random.below(if deep == 0 { 9 } else { 17 }) {
            0..=2 => {
                let value = self.expr(ty, 3);
                let var = self.random.below(3) > 0;
                Stmt::Let(self.new_name(ty, var), var, ty, value)
            }
            3 | 4 => {
                let name = self.name(ty, true)?;
                let with = if ty == Type::Int {
                    ["=", "+=", "-="][self.random.below(3)]
                } else {
                    "="
                };
                Stmt::Set(name, with, self.expr(ty, 3))
            }
            5 => Stmt::Push(self.name(Type::List, true)?, self.expr(Type::Int, 2)),
            6 => Stmt::SetField(self.name(Type::Item, false)?, self.expr(Type::Int, 2)),
            7 => Stmt::PushField(self.name(Type::Item, false)?, self.expr(Type::Int, 2)),
            8 => {
                let name = self.name(Type::List, true)?;
                Stmt::SetAt(name, self.expr(Type::Int, 1), self.expr(Type::Int, 2))
            }
            9 | 10 => {
                let test = self.expr(Type::Bool, 3);
                Stmt::If(test, self.block(deep - 1), self.block(deep - 1))
            }
            11 => {
                let from = self.random.below(3) as i64;
                // At times enough rounds for many at once, where no other loop is in it.
                let long = deep == 1 && self.random.below(8) == 0;
                let to = from
                    + if long {
                        300
                    } else {
                        self.random.below(5) as i64
                    };
                let seen = self.names.len();
                let name = self.new_name(Type::Int, false);
                let body = self.body(deep - 1);
                let leave = self.expr(Type::Bool, 2);
                self.names[seen].2 = false;
                Stmt::For(name, from, to, leave, body)
            }
            12 => {
                let over = self.expr(Type::List, 2);
                let (item, place) = (
                    self.new_name(Type::Int, false),
                    self.new_name(Type::Int, false),
                );
                let body = self.body(deep - 1);
                self.names[item].2 = false;
                self.names[place].2 = false;
                Stmt::Each(item, place, over, body)
            }
            14 | 15 => self.rounds(deep),
            16 => {
                let value = self.each(deep);
                Stmt::Let(self.new_name(Type::List, true), true, Type::List, value)
            }
            _ if self.random.below(2) == 0 => {
                let of = self.expr(Type::Maybe, 2);
                let name = self.new_name(Type::Int, false);
                let there = self.block(deep - 1);
                self.names[name].2 = false;
                Stmt::IfLet(name, of, there, self.block(deep - 1))
            }
            _ => {
                let (ty, call) = match self.call(ty, true, 2) {
                    Some(call) => (ty, call),
                    None => (
                        Type::Int,
                        Expr::Of(
                            &["careful(", ")"],
                            |_, v| match int(&v[0]) {
                                n if n % 3 == 0 => Err(REFUSED),
                                n => whole(n.checked_mul(2)),
                            },
                            vec![self.expr(Type::Int, 2)],
                        ),
                    ),
                };
                // In a function without a `T!`, something else is given then.
                let other = match self.result {
                    Some((result, false)) => Some(self.expr(result, 1)),
                    _ => None,
                };
                // The error's name comes after the name of the value.
                let name = self.new_name(ty, false);
                let error = self.new_name(Type::Bool, false);
                self.names[error].2 = false;
                Stmt::Careful(name, call, error, other)
            }
        })
    }
}

// How it's written.

fn show(value: &Value) -> String {
    let maybe = |n: &Option<i64>| n.map_or("nil".to_string(), |n| n.to_string());
    match value {
        V::Int(n) => n.to_string(),
        V::Bool(good) => good.to_string(),
        V::Text(text) => format!("{text:?}"),
        // On its own, neither `[]` nor `3` says that it's an `[int]` or an `int?`.
        V::List(all) => format!("list({all:?})"),
        V::Maybe(n) => format!("maybe({})", maybe(n)),
        V::Maybes(all) => {
            let all: Vec<String> = all.iter().map(maybe).collect();
            format!("maybes([{}])", all.join(", "))
        }
        V::Dot => "Shape.Dot".into(),
        V::Line(n) => format!("Shape.Line({n})"),
        V::Named(name, all, n) => format!("Shape.Named({name:?}, {all:?}, {})", maybe(n)),
        V::Item(_) => unreachable!("an item isn't a constant"),
    }
}

fn write_expr(expr: &Expr, out: &mut String) {
    match expr {
        Expr::Const(value) => *out += &show(value),
        Expr::Name(name) => *out += &format!("n{name}"),
        Expr::Of(words, _, parts) => {
            for (word, part) in words.iter().zip(parts) {
                *out += word;
                write_expr(part, out);
            }
            *out += words[parts.len()];
        }
        Expr::If(parts) => {
            for (word, part) in ["(if ", " { ", " } else { "].iter().zip(parts.iter()) {
                *out += word;
                write_expr(part, out);
            }
            *out += " })";
        }
        Expr::Short(sign, parts) => {
            *out += "(";
            write_expr(&parts[0], out);
            *out += &format!(" {sign} ");
            write_expr(&parts[1], out);
            *out += ")";
        }
        Expr::Map(of, item, outside) => {
            write_expr(of, out);
            *out += &format!(".map(n{item} => n{item} - n{outside})");
        }
        Expr::Each(takes, of, item, body, gives) => {
            write_expr(of, out);
            *out += &format!(".{}(n{item} => {{\n", TAKES[*takes].0);
            write_all(body, false, out);
            *out += "return ";
            write_expr(gives, out);
            *out += "\n})";
        }
        Expr::Call(at, inputs) => {
            *out += &format!("f{at}(");
            for (at, input) in inputs.iter().enumerate() {
                *out += if at > 0 { ", " } else { "" };
                write_expr(input, out);
            }
            *out += ")";
        }
    }
}

fn write_all(all: &[Stmt], fails: bool, out: &mut String) {
    let expr = |expr: &Expr| {
        let mut out = String::new();
        write_expr(expr, &mut out);
        out
    };
    for one in all {
        // Writing to a text can't fail.
        _ = match one {
            Stmt::Let(name, var, ty, value) => {
                let word = if *var { "var" } else { "let" };
                let ty = TYPES.iter().find(|it| it.0 == *ty).unwrap().1;
                writeln!(out, "{word} n{name}: {ty} = {}", expr(value))
            }
            Stmt::Set(name, with, value) => writeln!(out, "n{name} {with} {}", expr(value)),
            Stmt::Push(name, value) => writeln!(out, "n{name}.push({})", expr(value)),
            Stmt::SetField(name, value) => writeln!(out, "n{name}.count += {}", expr(value)),
            Stmt::PushField(name, value) => writeln!(out, "n{name}.all.push({})", expr(value)),
            Stmt::SetAt(name, at, value) => {
                writeln!(out, "n{name}[{} % 3] = {}", expr(at), expr(value))
            }
            Stmt::If(test, yes, no) => {
                *out += &format!("if {} {{\n", expr(test));
                write_all(yes, fails, out);
                *out += "} else {\n";
                write_all(no, fails, out);
                writeln!(out, "}}")
            }
            Stmt::For(name, from, to, leave, body) => {
                *out += &format!(
                    "for n{name} in {from}..{to} {{\nif {} {{ break }}\n",
                    expr(leave)
                );
                write_all(body, fails, out);
                writeln!(out, "}}")
            }
            Stmt::Each(item, place, over, body) => {
                *out += &format!("for n{item}, n{place} in {} {{\n", expr(over));
                write_all(body, fails, out);
                writeln!(out, "}}")
            }
            Stmt::IfLet(name, of, yes, no) => {
                *out += &format!("if let n{name} = {} {{\n", expr(of));
                write_all(yes, fails, out);
                *out += "} else {\n";
                write_all(no, fails, out);
                writeln!(out, "}}")
            }
            Stmt::Careful(name, call, error, other) => {
                let call = expr(call);
                match other {
                    Some(other) => {
                        writeln!(
                            out,
                            "let n{name} = {call} else {{ return {} }}",
                            expr(other)
                        )
                    }
                    None if fails => writeln!(out, "let n{name} = {call} else fail"),
                    None => writeln!(
                        out,
                        "let n{name} = {call} else n{error} {{ return n{error}.message }}"
                    ),
                }
            }
            Stmt::Return(test, value) => {
                writeln!(out, "if {} {{ return {} }}", expr(test), expr(value))
            }
            Stmt::Leave(ends, test) => {
                let word = if *ends { "break" } else { "continue" };
                writeln!(out, "if {} {{ {word} }}", expr(test))
            }
            Stmt::Many(all) => {
                write_all(all, fails, out);
                Ok(())
            }
        };
    }
}

// What it gives.

enum Leave {
    Bug(&'static str),
    Give(Value),
    Break,
    Continue,
}

impl From<&'static str> for Leave {
    fn from(bug: &'static str) -> Self {
        Leave::Bug(bug)
    }
}

impl Run {
    fn expr(&mut self, expr: &Expr) -> End {
        match expr {
            Expr::Const(value) => Ok(value.clone()),
            Expr::Name(name) => Ok(self.names[*name].clone()),
            Expr::Of(_, work, parts) => {
                let mut values = vec![];
                for part in parts {
                    values.push(self.expr(part)?);
                }
                let value = work(self, &values).inspect_err(|bug| {
                    if let (&REFUSED, V::Int(n)) = (bug, &values[0]) {
                        self.why = format!("no {n}");
                    }
                })?;
                for value in values.iter().chain([&value]) {
                    self.count(value)?;
                }
                Ok(value)
            }
            Expr::If(parts) => {
                let good = self.expr(&parts[0])? == V::Bool(true);
                self.expr(&parts[if good { 1 } else { 2 }])
            }
            Expr::Short(sign, parts) => {
                let left = self.expr(&parts[0])?;
                match (*sign, left) {
                    ("??", V::Maybe(Some(n))) => Ok(V::Int(n)),
                    ("&&", V::Bool(false)) => Ok(V::Bool(false)),
                    ("||", V::Bool(true)) => Ok(V::Bool(true)),
                    _ => self.expr(&parts[1]),
                }
            }
            Expr::Map(of, _, outside) => {
                let all = self.expr(of)?;
                self.count(&all)?;
                let less = int(&self.names[*outside]);
                let all = list(&all).iter().map(|n| n.checked_sub(less));
                all.collect::<Option<_>>().map(V::List).ok_or("Overflow")
            }
            Expr::Each(_, of, item, body, gives) => {
                let all = self.expr(of)?;
                self.count(&all)?;
                let mut out = vec![];
                for &n in list(&all) {
                    self.set(*item, V::Int(n));
                    match self.body(body, gives)? {
                        V::Bool(true) => out.push(n),
                        V::Bool(false) => {}
                        value => out.push(int(&value)),
                    }
                }
                Ok(V::List(out))
            }
            Expr::Call(at, inputs) => {
                let mut values = vec![];
                for input in inputs {
                    values.push(self.expr(input)?);
                }
                for value in &values {
                    self.count(value)?;
                }
                let functions = self.functions.clone();
                self.call(&functions[*at], values)
            }
        }
    }

    fn call(&mut self, function: &Function, inputs: Vec<Value>) -> End {
        for ((name, _), value) in function.inputs.iter().zip(inputs) {
            self.set(*name, value);
        }
        self.body(&function.body, &function.gives)
    }

    fn body(&mut self, body: &[Stmt], gives: &Expr) -> End {
        match self.all(body) {
            Ok(()) => self.expr(gives),
            Err(Leave::Give(value)) => Ok(value),
            Err(Leave::Bug(bug)) => Err(bug),
            Err(Leave::Break | Leave::Continue) => unreachable!("it's in a loop"),
        }
    }

    /// Whether the loop goes on after this round.
    fn round(&mut self, body: &[Stmt]) -> Result<bool, Leave> {
        match self.all(body) {
            Ok(()) | Err(Leave::Continue) => Ok(true),
            Err(Leave::Break) => Ok(false),
            Err(other) => Err(other),
        }
    }

    fn count(&mut self, value: &Value) -> Result<(), &'static str> {
        self.work += match value {
            V::Text(text) => text.len(),
            V::List(all) => all.len(),
            V::Maybes(all) => all.len(),
            _ => 1,
        };
        if self.work > 200_000 {
            return Err(TOO_LARGE);
        }
        Ok(())
    }

    fn set(&mut self, name: usize, value: Value) {
        if self.names.len() <= name {
            self.names.resize(name + 1, V::Dot);
        }
        self.names[name] = value;
    }

    fn list(&mut self, name: usize) -> &mut Vec<i64> {
        match &mut self.names[name] {
            V::List(all) => all,
            _ => unreachable!(),
        }
    }

    fn all(&mut self, all: &[Stmt]) -> Result<(), Leave> {
        for one in all {
            self.work += 1;
            match one {
                Stmt::Let(name, _, _, value) => {
                    let value = self.expr(value)?;
                    self.set(*name, value);
                }
                Stmt::Set(name, with, value) => {
                    let value = self.expr(value)?;
                    let before = &self.names[*name];
                    let value = match *with {
                        "+=" => whole(int(before).checked_add(int(&value)))?,
                        "-=" => whole(int(before).checked_sub(int(&value)))?,
                        _ => value,
                    };
                    self.set(*name, value);
                }
                Stmt::Push(name, value) => {
                    let value = int(&self.expr(value)?);
                    // It may have to copy the list first.
                    let list = self.names[*name].clone();
                    self.count(&list)?;
                    self.list(*name).push(value);
                }
                Stmt::SetField(name, value) => {
                    let V::Item(at) = self.names[*name] else {
                        unreachable!()
                    };
                    // What the value does to the field in between counts.
                    let value = int(&self.expr(value)?);
                    let sum = self.items[at].0.checked_add(value);
                    self.items[at].0 = sum.ok_or("Overflow")?;
                }
                Stmt::PushField(name, value) => {
                    let V::Item(at) = self.names[*name] else {
                        unreachable!()
                    };
                    let value = int(&self.expr(value)?);
                    self.items[at].2.push(value);
                }
                Stmt::SetAt(name, at, value) => {
                    let at = int(&self.expr(at)?).rem_euclid(3) as usize;
                    let value = int(&self.expr(value)?);
                    let item = self.list(*name).get_mut(at);
                    *item.ok_or("Range")? = value;
                }
                Stmt::If(test, yes, no) => {
                    let good = self.expr(test)? == V::Bool(true);
                    self.all(if good { yes } else { no })?;
                }
                Stmt::For(name, from, to, leave, body) => {
                    for at in *from..*to {
                        self.set(*name, V::Int(at));
                        if self.expr(leave)? == V::Bool(true) {
                            break;
                        }
                        if !self.round(body)? {
                            break;
                        }
                    }
                }
                Stmt::Each(item, place, over, body) => {
                    let over = self.expr(over)?;
                    for (at, n) in list(&over).iter().enumerate() {
                        self.set(*item, V::Int(*n));
                        self.set(*place, V::Int(at as i64));
                        if !self.round(body)? {
                            break;
                        }
                    }
                }
                Stmt::IfLet(name, of, yes, no) => match maybe(&self.expr(of)?) {
                    Some(n) => {
                        self.set(*name, V::Int(n));
                        self.all(yes)?;
                    }
                    None => self.all(no)?,
                },
                Stmt::Careful(name, call, _, other) => match (self.expr(call), other) {
                    (Ok(value), _) => self.set(*name, value),
                    (Err(REFUSED), Some(other)) => {
                        let value = self.expr(other)?;
                        return Err(Leave::Give(value));
                    }
                    // In a function this goes on to its caller, and in `main` to its result.
                    (Err(bug), _) => return Err(Leave::Bug(bug)),
                },
                Stmt::Return(test, value) => {
                    if self.expr(test)? == V::Bool(true) {
                        let value = self.expr(value)?;
                        return Err(Leave::Give(value));
                    }
                }
                Stmt::Leave(ends, test) => {
                    if self.expr(test)? == V::Bool(true) {
                        return Err(if *ends { Leave::Break } else { Leave::Continue });
                    }
                }
                Stmt::Many(all) => self.all(all)?,
            }
        }
        Ok(())
    }

    /// The same text that `END` of the program makes.
    fn shown(&self, name: usize) -> String {
        let maybe = |n: &Option<i64>| n.map_or("nil".to_string(), |n| n.to_string());
        let all = |all: &[i64]| {
            let all: Vec<String> = all.iter().map(i64::to_string).collect();
            all.join(",")
        };
        match &self.names[name] {
            V::Int(n) => n.to_string(),
            V::Bool(good) => good.to_string(),
            V::Text(text) => text.clone(),
            V::List(list) => all(list),
            V::Maybe(n) => maybe(n),
            V::Maybes(all) => {
                let all: Vec<String> = all.iter().map(maybe).collect();
                all.join(",")
            }
            V::Dot => "dot".into(),
            V::Line(n) => format!("line {n}"),
            V::Named(name, sides, n) => format!("{name} {} {}", all(sides), maybe(n)),
            V::Item(at) => {
                let (count, name, list, more) = &self.items[*at];
                format!("{count} {name} {} {}", all(list), maybe(more))
            }
        }
    }
}

const SHOW: &str = "\
fn show_list(all: [int]) -> text { all.map(n => \"{n}\").join(\",\") }
fn show_maybe(n: int?) -> text { if let there = n { \"{there}\" } else { \"nil\" } }
fn show_maybes(all: [int?]) -> text { all.map(show_maybe).join(\",\") }
fn show_shape(shape: Shape) -> text {
  return match shape {
    .Dot => \"dot\"
    .Line(n) => \"line {n}\"
    .Named(name, sides, extra) => \"{name} {show_list(sides)} {show_maybe(extra)}\"
  }
}
fn show_item(it: Item) -> text { \"{it.count} {it.name} {show_list(it.all)} {show_maybe(it.more)}\" }
";

/// One program and what it should give.
fn program(seed: u64) -> (String, Result<String, &'static str>) {
    let mut make = Make {
        random: Random(seed),
        names: vec![],
        in_loop: false,
        functions: vec![],
        result: None,
    };
    // A small program has less around the part that is wrong, so less hides it.
    let small = make.random.below(2) == 0;
    for _ in 0..if small { 1 } else { 6 } {
        make.function();
    }
    let mut body = vec![];
    for (ty, _) in TYPES {
        let value = make.expr(ty, 2);
        body.push(Stmt::Let(make.new_name(ty, true), true, ty, value));
    }
    if small {
        for _ in 0..5 {
            body.push(make.rounds(1));
        }
    } else {
        for _ in 0..8 {
            body.extend(make.statement(3));
        }
    }
    let mut out = format!("{START}{SHOW}");
    let name = |ty: Type| TYPES.iter().find(|it| it.0 == ty).unwrap().1;
    for (at, function) in make.functions.iter().enumerate() {
        let inputs = function.inputs.iter();
        let inputs: Vec<String> = inputs
            .map(|(n, ty)| format!("n{n}: {}", name(*ty)))
            .collect();
        let (result, fails) = (name(function.result), function.fails);
        let sign = if fails { "!" } else { "" };
        out += &format!("fn f{at}({}) -> {result}{sign} {{\n", inputs.join(", "));
        write_all(&function.body, fails, &mut out);
        out += "return ";
        write_expr(&function.gives, &mut out);
        out += "\n}\n";
    }
    out += "fn main() -> text {\n";
    write_all(&body, false, &mut out);
    let visible: Vec<usize> = (0..make.names.len())
        .filter(|&at| make.names[at].2)
        .collect();
    let parts: Vec<String> = visible
        .iter()
        .map(|at| match make.names[*at].0 {
            Type::List => format!("{{show_list(n{at})}}"),
            Type::Maybe => format!("{{show_maybe(n{at})}}"),
            Type::Maybes => format!("{{show_maybes(n{at})}}"),
            Type::Shape => format!("{{show_shape(n{at})}}"),
            Type::Item => format!("{{show_item(n{at})}}"),
            _ => format!("{{n{at}}}"),
        })
        .collect();
    out += &format!("return \"{}\"\n}}\n", parts.join("|"));

    let mut run = Run {
        functions: make.functions.into(),
        ..Run::default()
    };
    let want = match run.all(&body) {
        Ok(()) => {
            let all: Vec<String> = visible.iter().map(|at| run.shown(*at)).collect();
            Ok(all.join("|"))
        }
        Err(Leave::Bug(REFUSED)) => Ok(run.why),
        Err(Leave::Give(_)) => unreachable!("`main` has no `return` of its own"),
        Err(Leave::Break | Leave::Continue) => unreachable!("it's in a loop"),
        Err(Leave::Bug(bug)) => Err(bug),
    };
    (out, want)
}

/// Whether it ends without a bug, and how many calls are gone from its module.
fn try_program(seed: u64) -> (bool, usize) {
    let (text, want) = program(seed);
    let sources = [Source {
        name: "main",
        text: &text,
        plugin: false,
    }];
    let files = [("main", &*text)];
    let checked = check(&sources);
    let shown: String = checked.errors.iter().map(|it| it.show_in(&files)).collect();
    let app = checked.app.unwrap_or_else(|| panic!("{text}\n{shown}"));
    let (good, want) = (want.is_ok(), want.map_err(str::to_string));
    let too_large = want == Err(TOO_LARGE.to_string());
    let alone = ALL.map(|one| ALL.into_iter().filter(|it| *it != one).collect());
    let built_in = give(&app, &text, &[], (!too_large).then_some(&want));
    for off in alone.iter().chain([&ALL.to_vec()]) {
        give(&app, &text, off, (!too_large).then_some(&want));
    }
    (good, built_in)
}

/// Builds it without the improvements in `off`, compares what it gives, and says how many calls are gone.
fn give(
    app: &typed::App,
    text: &str,
    off: &[Improvement],
    want: Option<&Result<String, String>>,
) -> usize {
    let shown = |errors: &[drip_compiler::Error]| {
        let all = errors.iter().map(|it| it.show_in(&[("main", text)]));
        all.collect::<String>()
    };
    let main = app.decls.iter().position(|it| it.name == "main").unwrap();
    let built = without(off, || build(app, &[main]))
        .unwrap_or_else(|errors| panic!("{text}\nwithout {off:?}\n{}", shown(&errors)));
    let func = match built.runs[0].func.clone() {
        Ok(func) => func,
        // Each improvement saves registers, so with one of them off, some programs are too large.
        Err(errors) if !off.is_empty() && errors.iter().all(|it| it.code == "E101") => return 0,
        Err(errors) => panic!("{text}\nwithout {off:?}\n{}", shown(&errors)),
    };
    let Some(want) = want else {
        return 0;
    };
    let run_in = |piece, steps, event, clean_always, many_from| {
        let limits = Limits {
            steps,
            depth: 1000,
            // The second way has no such limit. A loop that pushes into a list of a record copies it each time.
            copies: 2_000_000_000,
            bytes: 1 << 26,
            event,
        };
        let mut vm = Vm::new(built.module.clone(), limits);
        if clean_always {
            vm.always_clean(Some(1));
        }
        vm.many_from(many_from);
        vm.in_pieces(piece);
        match vm.run(func, &[]) {
            Ok(values) => {
                let hex = vm.show(values[0], built.module.funcs[func].results[0]);
                let hex = hex.trim_matches('"');
                let bytes = (0..hex.len() / 2)
                    .map(|at| u8::from_str_radix(&hex[2 * at..2 * at + 2], 16).unwrap())
                    .collect();
                Ok(String::from_utf8(bytes).unwrap())
            }
            Err(failure) => Err(failure),
        }
    };
    let run = |steps, event, clean, from| run_in(u64::MAX, steps, event, clean, from);
    const STEPS: u64 = 10_000_000;
    let got = run(STEPS, 1 << 20, false, None);
    // Many rows at a time also have to end with the same bug at the same place, when the steps run out too.
    for (steps, least) in [(STEPS, 1), (STEPS, 8), (700, 1), (3000, 8)] {
        let one = match steps {
            STEPS => got.clone(),
            _ => run(steps, 1 << 20, false, None),
        };
        let many = run(steps, 1 << 20, false, Some(least));
        assert!(
            one == many,
            "{text}\nwithout {off:?}, {steps} steps\ngave {one:?}\nand with rows from {least} on at a time {many:?}"
        );
    }
    // Room for 18 texts, 4 lists and 1 map, and the smallest pieces of cleanup at every chance.
    let cleaned = run(STEPS, 9216, true, None);
    assert!(
        got == cleaned,
        "{text}\nwithout {off:?}\ngave {got:?}\nand with cleanup {cleaned:?}"
    );
    // As a worker runs it.
    let pieces = run_in(1000, STEPS, 1 << 20, false, Some(8));
    assert!(
        got == pieces,
        "{text}\nwithout {off:?}\ngave {got:?}\nand in pieces {pieces:?}"
    );
    let got = got.map_err(|failure| format!("{:?}", failure.bug));
    assert!(
        got == *want,
        "{text}\nwithout {off:?}\ngave {got:?}\nnot  {want:?}"
    );
    built.built_in
}

fn try_many(first: u64) {
    let all: Vec<(bool, usize)> = (0..400).map(|at| try_program(first + at)).collect();
    let good = all.iter().filter(|it| it.0).count();
    let gone: usize = all.iter().map(|it| it.1).sum();
    let with = all.iter().filter(|it| it.1 > 0).count();
    println!(
        "{good} of 400 end without a bug, {with} have small functions built in, {gone} calls are gone"
    );
    // Most programs should get to their end.
    assert!(good > 150, "only {good} of 400 end without a bug");
    assert!(
        with > 350 && gone > 10_000,
        "small functions are built in too rarely"
    );
}

#[test]
fn random_programs_1() {
    try_many(0x9e37_79b9_7f4a_7c15);
}

#[test]
fn random_programs_2() {
    try_many(0x2545_f491_4f6c_dd1d);
}

/// Many more, for a change to an improvement: `cargo test --release -p drip-compiler --test random -- --ignored`. It takes most of an hour,
/// so it goes on after a mistake and shows the shortest program at the end.
#[test]
#[ignore]
fn many_random_programs() {
    let threads = std::thread::available_parallelism().unwrap().get() as u64;
    let count = 200_000 / threads;
    let tries = |thread| {
        let first = 0x6a09_e667_f3bc_c908 + thread * count;
        let tries = (0..count).map(|at| std::panic::catch_unwind(|| try_program(first + at)));
        // A panic without a message of its own is shown where it happens.
        let wrong = tries.filter_map(|it| Some(it.err()?.downcast().map_or("?".into(), |it| *it)));
        wrong.collect::<Vec<String>>()
    };
    let wrong = std::thread::scope(|scope| {
        let all: Vec<_> = (0..threads)
            .map(|at| scope.spawn(move || tries(at)))
            .collect();
        let all = all.into_iter().flat_map(|it| it.join().unwrap());
        all.collect::<Vec<String>>()
    });
    let shortest = wrong.iter().min_by_key(|it| it.len());
    assert!(
        wrong.is_empty(),
        "{} are wrong. The shortest:\n{}",
        wrong.len(),
        shortest.unwrap()
    );
}
