//! Where a part of the screen is, for a recording of what a user did. In another run its node has another number, so it's named by the calls
//! in the source that drew it. See `docs/replay.md`.

use std::fmt;

/// From the outside in.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Way {
    pub steps: Vec<Step>,
    /// Where the node is inside of its part: which child, and which one in that.
    pub inside: Vec<usize>,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Step {
    /// Which call in the source it was. The last bit says that it gets something private.
    pub site: i64,
    /// How many of the same call come before it in its view, as in a `for`.
    pub nth: usize,
    /// For a `list`: the row in it that the next step is in.
    pub row: Option<usize>,
}

impl Way {
    /// Whether the part itself gets something private. One that no call in the source drew may be.
    pub fn is_private(&self) -> bool {
        self.steps
            .last()
            .is_none_or(|it| it.site & 1 == 1 || it.site == 0)
    }

    pub fn read(text: &str) -> Option<Way> {
        let (steps, inside) = text.split_once('+').unwrap_or((text, ""));
        let step = |step: &str| {
            let (step, row) = match step.split_once('#') {
                Some((step, row)) => (step, Some(row.parse().ok()?)),
                None => (step, None),
            };
            let (site, nth) = step.split_once('.')?;
            Some(Step {
                site: i64::from_str_radix(site, 16).ok()?,
                nth: nth.parse().ok()?,
                row,
            })
        };
        let inside = inside.split('.').filter(|it| !it.is_empty());
        Some(Way {
            steps: steps.split('/').map(step).collect::<Option<_>>()?,
            inside: inside.map(|it| it.parse().ok()).collect::<Option<_>>()?,
        })
    }
}

/// Such as `4f2a.0/99.0#3/77.1+0`.
impl fmt::Display for Way {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        for (at, step) in self.steps.iter().enumerate() {
            let before = if at == 0 { "" } else { "/" };
            write!(f, "{before}{:x}.{}", step.site, step.nth)?;
            if let Some(row) = step.row {
                write!(f, "#{row}")?;
            }
        }
        for (at, child) in self.inside.iter().enumerate() {
            write!(f, "{}{child}", if at == 0 { '+' } else { '.' })?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_way_is_read_as_it_was_written() {
        for text in ["4f2a.0", "4f2a.0/99.0#3/77.1", "4f2b.2+0.12"] {
            assert_eq!(Way::read(text).unwrap().to_string(), text);
        }
        for damaged in ["", "x", "4.", "4.x", "4.0#", "4.0//5.0", "4.0+x", "g.0"] {
            assert_eq!(Way::read(damaged), None, "{damaged}");
        }
        assert!(Way::read("8.0/9.0").unwrap().is_private());
        assert!(!Way::read("9.0/8.0").unwrap().is_private());
        assert!(Way::default().is_private());
    }
}
