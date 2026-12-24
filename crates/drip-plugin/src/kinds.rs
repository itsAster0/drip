//! How each type of a plugin goes over the border. A value takes one or more slots, as the compiler lays it out.

use crate::Error;
use drip_code::border::Value;

/// A type that a script and native code can give each other. `drip native` writes this for the types of a plugin.
pub trait Kind: Sized {
    /// How many slots a value takes.
    const SIZE: usize;
    /// Its one slot can also be empty, so that `T?` needs no other one.
    const EMPTY: bool = false;

    fn read(from: &mut Slots) -> Self;
    fn write(self, to: &mut Vec<Value>);
    /// What stands there while there is no value.
    fn zeros(to: &mut Vec<Value>);
}

/// Values that are read one after the other.
pub struct Slots<'a>(pub &'a [Value]);

impl<'a> Slots<'a> {
    pub fn one(&mut self) -> &'a Value {
        let (first, rest) = self
            .0
            .split_first()
            .expect("the compiler wrote the types of both sides");
        self.0 = rest;
        first
    }

    /// The fields of a record.
    pub fn record(&mut self) -> Slots<'a> {
        match self.one() {
            Value::Record(fields) => Slots(fields),
            _ => wrong(),
        }
    }

    pub fn read<T: Kind>(&mut self) -> T {
        T::read(self)
    }
}

/// The value itself stays out of the message, because it may be private.
pub fn wrong() -> ! {
    panic!("a value of another type than the compiler wrote down")
}

pub fn zeros<T: Kind>() -> Vec<Value> {
    let mut all = vec![];
    T::zeros(&mut all);
    all
}

/// In a list or a map each value takes one slot.
fn read_item<T: Kind>(item: &Value) -> T {
    match (T::SIZE, item) {
        (0 | 1, item) => T::read(&mut Slots(std::slice::from_ref(item))),
        (_, Value::Record(fields)) => T::read(&mut Slots(fields)),
        _ => wrong(),
    }
}

fn write_item<T: Kind>(value: T) -> Value {
    let mut slots = Vec::with_capacity(T::SIZE);
    value.write(&mut slots);
    match T::SIZE {
        0 => Value::Int(0),
        1 => slots.remove(0),
        _ => Value::Record(slots),
    }
}

impl Kind for () {
    const SIZE: usize = 0;
    fn read(_: &mut Slots) -> Self {}
    fn write(self, _: &mut Vec<Value>) {}
    fn zeros(_: &mut Vec<Value>) {}
}

macro_rules! plain {
    ($ty:ty, $case:ident, $empty:expr, $zero:expr) => {
        impl Kind for $ty {
            const SIZE: usize = 1;
            const EMPTY: bool = $empty;
            fn read(from: &mut Slots) -> Self {
                match from.one() {
                    Value::$case(value) => value.clone(),
                    _ => wrong(),
                }
            }
            fn write(self, to: &mut Vec<Value>) {
                to.push(Value::$case(self));
            }
            fn zeros(to: &mut Vec<Value>) {
                to.push(Value::$case($zero));
            }
        }
    };
}

plain!(i64, Int, false, 0);
plain!(f64, Num, false, 0.0);
plain!(bool, Bool, false, false);
plain!(String, Text, true, String::new());

/// A picture in a file that this plugin keeps, for `image` in a script. When the file is gone, nothing is shown.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Image(String);

impl Image {
    /// The whole path. Another picture needs another name, because what is shown is kept by its name.
    pub fn file(path: &std::path::Path) -> Self {
        Image(path.to_string_lossy().into_owned())
    }

    pub fn path(&self) -> &str {
        &self.0
    }
}

impl Kind for Image {
    const SIZE: usize = 1;
    const EMPTY: bool = true;
    fn read(from: &mut Slots) -> Self {
        Image(String::read(from))
    }
    fn write(self, to: &mut Vec<Value>) {
        self.0.write(to);
    }
    fn zeros(to: &mut Vec<Value>) {
        String::zeros(to);
    }
}

impl<T: Kind> Kind for Vec<T> {
    const SIZE: usize = 1;
    const EMPTY: bool = true;
    fn read(from: &mut Slots) -> Self {
        match from.one() {
            Value::List(items) => items.iter().map(read_item).collect(),
            _ => wrong(),
        }
    }
    fn write(self, to: &mut Vec<Value>) {
        to.push(Value::List(self.into_iter().map(write_item).collect()));
    }
    fn zeros(to: &mut Vec<Value>) {
        to.push(Value::List(vec![]));
    }
}

/// `[K: V]`, in the order of the script. A key comes only once.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Map<K, V>(pub Vec<(K, V)>);

impl<K: Kind, V: Kind> Kind for Map<K, V> {
    const SIZE: usize = 1;
    const EMPTY: bool = true;
    fn read(from: &mut Slots) -> Self {
        let Value::Map(items) = from.one() else {
            wrong()
        };
        let key = |key: &Value| K::read(&mut Slots(std::slice::from_ref(key)));
        Map(items.iter().map(|(k, v)| (key(k), read_item(v))).collect())
    }
    fn write(self, to: &mut Vec<Value>) {
        let items = self.0.into_iter().map(|(key, value)| {
            // Of an `enum`, a map only keeps which case it is.
            let mut slots = vec![];
            key.write(&mut slots);
            (slots.remove(0), write_item(value))
        });
        to.push(Value::Map(items.collect()));
    }
    fn zeros(to: &mut Vec<Value>) {
        to.push(Value::Map(vec![]));
    }
}

impl<T: Kind> Kind for Option<T> {
    const SIZE: usize = if T::EMPTY { 1 } else { 1 + T::SIZE };
    fn read(from: &mut Slots) -> Self {
        if T::EMPTY {
            let empty = matches!(from.0.first(), Some(Value::Nil));
            return if empty {
                from.one();
                None
            } else {
                Some(T::read(from))
            };
        }
        let there = bool::read(from);
        // The zeros are there also when the value isn't.
        let (slots, rest) = from.0.split_at(T::SIZE);
        from.0 = rest;
        there.then(|| T::read(&mut Slots(slots)))
    }
    fn write(self, to: &mut Vec<Value>) {
        match self {
            None => Self::zeros(to),
            Some(value) => {
                if !T::EMPTY {
                    to.push(Value::Bool(true));
                }
                value.write(to);
            }
        }
    }
    fn zeros(to: &mut Vec<Value>) {
        if T::EMPTY {
            to.push(Value::Nil);
        } else {
            to.push(Value::Bool(false));
            T::zeros(to);
        }
    }
}

/// For a field that leads back to its own type.
impl<T: Kind> Kind for Box<T> {
    const SIZE: usize = T::SIZE;
    const EMPTY: bool = T::EMPTY;
    fn read(from: &mut Slots) -> Self {
        Box::new(T::read(from))
    }
    fn write(self, to: &mut Vec<Value>) {
        T::write(*self, to);
    }
    fn zeros(to: &mut Vec<Value>) {
        T::zeros(to);
    }
}

/// The slots of an `enum`: first which case it is, and then values, for which the cases share slots.
pub struct Shared(Vec<Value>);

impl Shared {
    /// `boxed` says that all are in one record.
    pub fn read(from: &mut Slots, boxed: bool, size: usize) -> Self {
        let slots = if boxed {
            from.record().0
        } else {
            let (slots, rest) = from.0.split_at(size);
            from.0 = rest;
            slots
        };
        Shared(slots.to_vec())
    }

    pub fn new(zeros: Vec<Value>) -> Self {
        Shared(zeros)
    }

    pub fn is_case(&self) -> i64 {
        match self.0.first() {
            Some(Value::Int(case)) => *case,
            _ => wrong(),
        }
    }

    pub fn case(&mut self, case: i64) {
        self.0[0] = Value::Int(case);
    }

    pub fn get<T: Kind>(&self, places: &[usize]) -> T {
        let slots: Vec<Value> = places.iter().map(|&at| self.0[at].clone()).collect();
        T::read(&mut Slots(&slots))
    }

    pub fn put<T: Kind>(&mut self, places: &[usize], value: T) {
        let mut slots = vec![];
        value.write(&mut slots);
        for (&at, slot) in places.iter().zip(slots) {
            self.0[at] = slot;
        }
    }

    pub fn write(self, to: &mut Vec<Value>, boxed: bool) {
        if boxed {
            to.push(Value::Record(self.0));
        } else {
            to.extend(self.0);
        }
    }
}

/// Which case, the text of a `fail(err, "why")`, and the message of the last case.
impl Kind for Error {
    const SIZE: usize = 3;
    fn read(from: &mut Slots) -> Self {
        let case = i64::read(from);
        from.one();
        let text = String::read(from);
        match case {
            0 => Error::Offline,
            1 => Error::TimedOut,
            2 => Error::Denied,
            3 => Error::Full,
            _ => Error::Failed(text),
        }
    }
    fn write(self, to: &mut Vec<Value>) {
        let case = self.case();
        let text = match self {
            Error::Failed(text) => text,
            _ => String::new(),
        };
        to.extend([Value::Int(case), Value::Nil, Value::Text(text)]);
    }
    fn zeros(to: &mut Vec<Value>) {
        to.extend([Value::Int(0), Value::Nil, Value::Text(String::new())]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn goes<T: Kind + Clone + PartialEq + std::fmt::Debug>(value: T, slots: usize) {
        let mut all = vec![];
        value.clone().write(&mut all);
        assert_eq!((all.len(), T::SIZE), (slots, slots));
        assert_eq!(zeros::<T>().len(), slots);
        let mut from = Slots(&all);
        assert_eq!(T::read(&mut from), value);
        assert!(from.0.is_empty());
    }

    #[test]
    fn every_type_comes_back_as_it_went() {
        goes((), 0);
        goes(7, 1);
        goes(true, 1);
        goes(1.5, 1);
        goes(Some("a".to_string()), 1);
        goes(None::<String>, 1);
        goes(Some(3), 2);
        goes(None::<i64>, 2);
        goes(Some(None::<String>), 2);
        goes(vec![Some(3), None], 1);
        goes(Some(vec![vec![1], vec![]]), 1);
        goes(Map(vec![("a".to_string(), Some(1)), ("b".into(), None)]), 1);
        goes(Error::Failed("no".into()), 3);
        goes(Some(Error::Full), 4);
    }
}
