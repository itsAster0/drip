//! Checked plugin constants in a release list. The compiler and release tools share these bytes.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Export {
    pub plugin: String,
    pub name: String,
    pub maker: String,
    pub value: Constant,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Constant {
    Bool(bool),
    Int(i64),
    /// The bits of a finite f64, including the sign of zero.
    Num(u64),
    Text(String),
    Choice {
        ty: String,
        case: String,
        cases: Vec<String>,
    },
}

type Result<T> = std::result::Result<T, &'static str>;
const BAD: &str = "invalid plugin defaults in the release list";
const LIMIT: usize = 65536;
const MAGIC: &[u8] = b"DPL1";

fn name(out: &mut Vec<u8>, s: &str) -> Result<()> {
    let tag = s.as_bytes();
    if tag.is_empty()
        || tag.len() > 64
        || !tag[0].is_ascii_alphabetic()
        || !tag.iter().all(|b| b.is_ascii_alphanumeric() || *b == b'_')
    {
        return Err("a plugin export needs a name of 1 to 64 bytes");
    }
    short(out, s)
}

fn short(out: &mut Vec<u8>, s: &str) -> Result<()> {
    out.push(u8::try_from(s.len()).map_err(|_| BAD)?);
    out.extend(s.as_bytes());
    Ok(())
}

/// Empty when the app publishes no defaults.
pub fn encode(all: &[Export]) -> Result<Vec<u8>> {
    if all.is_empty() {
        return Ok(vec![]);
    }
    if all.len() > 128 {
        return Err("at most 128 plugin defaults fit in a release");
    }
    let mut out = Vec::from(*b"DPL1\0\0");
    out.extend((u16::try_from(all.len()).map_err(|_| BAD)?).to_le_bytes());
    let mut last = None;
    for one in all {
        let key = (&one.plugin, &one.name);
        if last >= Some(key) {
            return Err("duplicate or unordered plugin default");
        }
        last = Some(key);
        name(&mut out, &one.plugin)?;
        name(&mut out, &one.name)?;
        name(&mut out, &one.maker)?;
        let at = out.len();
        out.extend([0; 3]);
        let kind = match &one.value {
            Constant::Bool(b) => {
                out.push(u8::from(*b));
                1
            }
            Constant::Int(n) => {
                out.extend(n.to_le_bytes());
                2
            }
            Constant::Num(bits) => {
                if !f64::from_bits(*bits).is_finite() {
                    return Err("a plugin default must be finite");
                }
                out.extend(bits.to_le_bytes());
                3
            }
            Constant::Text(s) => {
                if s.len() > 1024 {
                    return Err("a plugin text default can have at most 1024 bytes");
                }
                out.extend(s.as_bytes());
                4
            }
            Constant::Choice { ty, case, cases } => {
                if !ty.contains('.')
                    || ty.split('.').any(|part| {
                        part.is_empty()
                            || !part.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
                    })
                    || cases.len() > 64
                    || !cases.contains(case)
                    || cases.windows(2).any(|pair| pair[0] >= pair[1])
                {
                    return Err(
                        "a plugin default needs a named enum with at most 64 distinct cases",
                    );
                }
                short(&mut out, ty)?;
                name(&mut out, case)?;
                5
            }
        };
        out[at] = kind;
        let len = u16::try_from(out.len() - at - 3).map_err(|_| BAD)?;
        out[at + 1..at + 3].copy_from_slice(&len.to_le_bytes());
        if let Constant::Choice { cases, .. } = &one.value {
            out.push(u8::try_from(cases.len()).map_err(|_| BAD)?);
            for case in cases {
                name(&mut out, case)?;
            }
        }
        if out.len() > LIMIT {
            return Err("plugin defaults take more than 64 KiB");
        }
    }
    let len = u16::try_from(out.len() - 6).map_err(|_| BAD)?;
    out[4..6].copy_from_slice(&len.to_le_bytes());
    Ok(out)
}

struct Reader<'a>(&'a [u8]);
impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8]> {
        let (value, rest) = self.0.split_at_checked(n).ok_or(BAD)?;
        self.0 = rest;
        Ok(value)
    }
    fn byte(&mut self) -> Result<u8> {
        Ok(self.take(1)?[0])
    }
    fn count(&mut self) -> Result<usize> {
        Ok(usize::from(u16::from_le_bytes(
            self.take(2)?.try_into().map_err(|_| BAD)?,
        )))
    }
    fn name(&mut self) -> Result<String> {
        let n = self.byte()?;
        Ok(str::from_utf8(self.take(n.into())?)
            .map_err(|_| BAD)?
            .into())
    }
    fn entry(&mut self) -> Result<Export> {
        let plugin = self.name()?;
        let name = self.name()?;
        let maker = self.name()?;
        let kind = self.byte()?;
        let size = self.count()?;
        let bytes = self.take(size)?;
        let value = match (kind, bytes) {
            (1, [b @ 0..=1]) => Constant::Bool(*b == 1),
            (2, _) => Constant::Int(i64::from_le_bytes(bytes.try_into().map_err(|_| BAD)?)),
            (3, _) => Constant::Num(u64::from_le_bytes(bytes.try_into().map_err(|_| BAD)?)),
            (4, _) if size <= 1024 => {
                Constant::Text(str::from_utf8(bytes).map_err(|_| BAD)?.into())
            }
            (5, _) => {
                let mut item = Reader(bytes);
                let ty = item.name()?;
                let case = item.name()?;
                let n = self.byte()?;
                if n > 64 || !item.0.is_empty() {
                    return Err(BAD);
                }
                let cases = (0..n).map(|_| self.name()).collect::<Result<_>>()?;
                Constant::Choice { ty, case, cases }
            }
            _ => return Err(BAD),
        };
        Ok(Export {
            plugin,
            name,
            maker,
            value,
        })
    }
}

/// The phone only checks the extent of the section. Unknown later sections follow the list's usual rule.
pub fn frame(rest: &[u8]) -> Result<&[u8]> {
    if rest.is_empty() {
        return Ok(&[]);
    }
    if MAGIC.starts_with(rest) {
        return Err(BAD);
    }
    let Some(body) = rest.strip_prefix(MAGIC) else {
        return Ok(&[]);
    };
    let mut r = Reader(body);
    let len = r.count()?;
    if !(2..=LIMIT - 6).contains(&len) {
        return Err(BAD);
    }
    rest.get(..len + 6).ok_or(BAD)
}

pub fn decode(rest: &[u8]) -> Result<Vec<Export>> {
    let bytes = frame(rest)?;
    if bytes.is_empty() {
        return Ok(vec![]);
    }
    let mut r = Reader(&bytes[6..]);
    let n = r.count()?;
    if !(1..=128).contains(&n) {
        return Err(BAD);
    }
    let all = (0..n).map(|_| r.entry()).collect::<Result<Vec<_>>>()?;
    if !r.0.is_empty() || encode(&all)? != bytes {
        return Err(BAD);
    }
    Ok(all)
}
