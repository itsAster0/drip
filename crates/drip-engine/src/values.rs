//! Values as bytes, on their way to native code and back. `android/engine/Values.kt` is the other side, and `android/README.md` has the
//! table. What reads gives the place of the first mistake as its error.

use drip_code::border::Value;

pub fn put_count(out: &mut Vec<u8>, count: usize) {
    out.extend((count as u32).to_le_bytes());
}

pub fn put_text(out: &mut Vec<u8>, text: &str) {
    put_count(out, text.len());
    out.extend(text.as_bytes());
}

pub fn put_all(out: &mut Vec<u8>, values: &[Value]) {
    put_count(out, values.len());
    for value in values {
        put(out, value);
    }
}

pub fn put(out: &mut Vec<u8>, value: &Value) {
    match value {
        // No plugin can do anything with a scope, and the last two are only for the files of `saved`.
        Value::Nil | Value::Scope(_) | Value::Row(_) | Value::Kept(_) => out.push(0),
        Value::Int(value) => {
            out.push(1);
            out.extend(value.to_le_bytes());
        }
        Value::Num(value) => {
            out.push(2);
            out.extend(value.to_bits().to_le_bytes());
        }
        Value::Bool(value) => out.extend([3, u8::from(*value)]),
        Value::Text(text) => {
            out.push(4);
            put_text(out, text);
        }
        Value::List(items) => {
            out.push(5);
            put_all(out, items);
        }
        Value::Map(pairs) => {
            out.push(6);
            put_count(out, pairs.len());
            for (key, value) in pairs {
                put(out, key);
                put(out, value);
            }
        }
        Value::Record(fields) => {
            out.push(7);
            put_all(out, fields);
        }
    }
}

pub struct Reader<'a> {
    bytes: &'a [u8],
    pub at: usize,
}

impl<'a> Reader<'a> {
    pub fn new(bytes: &'a [u8], at: usize) -> Self {
        Reader { bytes, at }
    }

    pub fn take<const N: usize>(&mut self) -> Result<[u8; N], usize> {
        let found = self.bytes[self.at..].first_chunk().ok_or(self.at)?;
        self.at += N;
        Ok(*found)
    }

    pub fn byte(&mut self) -> Result<u8, usize> {
        self.take::<1>().map(|byte| byte[0])
    }

    /// Each item takes a byte or more, so a count that is too large asks for no memory.
    fn count(&mut self) -> Result<usize, usize> {
        let count = u32::from_le_bytes(self.take()?) as usize;
        if count > self.bytes.len() - self.at {
            return Err(self.at - 4);
        }
        Ok(count)
    }

    /// Bytes with their length before them.
    pub fn part(&mut self) -> Result<&'a [u8], usize> {
        let (size, from) = (self.count()?, self.at);
        self.at += size;
        Ok(&self.bytes[from..self.at])
    }

    pub fn text(&mut self) -> Result<String, usize> {
        let part = self.part()?;
        let text = std::str::from_utf8(part);
        Ok(text.map_err(|_| self.at - part.len())?.into())
    }

    pub fn all(&mut self, depth: usize) -> Result<Vec<Value>, usize> {
        (0..self.count()?).map(|_| self.value(depth)).collect()
    }

    fn value(&mut self, depth: usize) -> Result<Value, usize> {
        if depth > Value::DEEPEST {
            return Err(self.at);
        }
        Ok(match self.byte()? {
            0 => Value::Nil,
            1 => Value::Int(i64::from_le_bytes(self.take()?)),
            2 => Value::Num(f64::from_bits(u64::from_le_bytes(self.take()?))),
            3 => Value::Bool(match self.byte()? {
                0 => false,
                1 => true,
                _ => return Err(self.at - 1),
            }),
            4 => Value::Text(self.text()?),
            5 => Value::List(self.all(depth + 1)?),
            6 => {
                let pairs = (0..self.count()?)
                    .map(|_| Ok((self.value(depth + 1)?, self.value(depth + 1)?)));
                Value::Map(pairs.collect::<Result<_, usize>>()?)
            }
            7 => Value::Record(self.all(depth + 1)?),
            _ => return Err(self.at - 1),
        })
    }
}
