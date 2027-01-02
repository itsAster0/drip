//! The stopping rule of a channel: how many starts may be bad, how much worse than before, and after how many starts.
use std::fmt;

/// From when on a release is bad.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Guard {
    /// So many of 100 starts are bad.
    pub percent: u64,
    /// And so many times as often as with the release before it.
    pub times: u64,
    /// After so many starts.
    pub from: u64,
}

pub const USUAL: Guard = Guard {
    percent: 2,
    times: 2,
    from: 200,
};

impl fmt::Display for Guard {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "{}% {}x from {}", self.percent, self.times, self.from)
    }
}

/// `off`, `on`, or `2% 2x from 200`.
pub fn read_guard(text: &str) -> Result<Option<Guard>, String> {
    let words: Vec<&str> = text.split_whitespace().collect();
    let number = |text: &str, most: u64| {
        let digits = !text.is_empty() && text.bytes().all(|it| it.is_ascii_digit());
        let number = text.parse().ok().filter(|_| digits);
        number.filter(|it| (1..=most).contains(it))
    };
    let guard = match words[..] {
        ["off"] => return Ok(None),
        ["on"] => Some(USUAL),
        [percent, times, "from", from] => (|| {
            Some(Guard {
                percent: number(percent.strip_suffix('%')?, 100)?,
                times: number(times.strip_suffix('x')?, 100)?,
                from: number(from, 1_000_000).filter(|it| *it >= 10)?,
            })
        })(),
        _ => None,
    };
    guard.map(Some).ok_or_else(|| {
        format!(
            "`{text}` doesn't say when to stop. Write `on`, `off`, or such as `2% 2x from 200`: when 2 of 100 starts are bad and twice as many as before, from 200 starts on"
        )
    })
}

impl Guard {
    /// ``when 2 of 100 starts are bad, and 2 times as many as with the release before, from 200 starts on``
    pub fn words(&self) -> String {
        let times = match self.times {
            1 => String::new(),
            n => format!(", and {n} times as many as with the release before"),
        };
        format!(
            "when {} of 100 starts are bad{times}, from {} starts on",
            self.percent, self.from
        )
    }
}

/// ``a release of `main` stops by itself when ..``
pub fn guarded(name: &str, rule: Option<&Guard>, take_back: bool) -> String {
    match rule {
        Some(guard) => {
            let back = match take_back {
                true => ". Phones that have it go back by themselves",
                false => "",
            };
            format!(
                "a release of `{name}` stops by itself {}{back}",
                guard.words()
            )
        }
        None => format!("no release of `{name}` stops by itself"),
    }
}
