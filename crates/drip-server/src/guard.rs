//! Stops a release by itself when too many of its starts end with a bug or a crash. It's off until somebody turns it on for a channel, and
//! it only stops what is on its way to a part of the phones. `docs/server.md` has the rules.

use std::fmt;

use crate::counts::{Counts, report::Starts};
use crate::state::{Change, State};
use crate::{Book, Keeper, Server, Trouble};

/// Who stops them, for the log.
pub const COUNTS: &str = "the counts";
/// One phone that can't start the app any more says so again and again. So bad starts of fewer phones than this stop nothing.
const PHONES: u64 = 5;
const DAY: u64 = 86_400;
/// Right after a release nearly nobody has said that all is well, so nothing can be worked out from less time.
const SOONEST: u64 = 600;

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
        format!("`{text}` doesn't say when to stop. Write `on`, `off`, or such as `2% 2x from 200`: when 2 of 100 starts are bad and twice as many as before, from 200 starts on")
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

    /// Whether a release that has had its share for `age` seconds is bad.
    ///
    /// A phone says at once that a start was bad, and only once a day that all is well. So on the first day each good start stands for those
    /// that nobody has heard of yet, or every release would look bad at first.
    pub(crate) fn is_bad(&self, now: &Starts, before: &Starts, age: u64) -> bool {
        let wide = |it: u64| u128::from(it);
        let good = wide(now.all - now.bad) * wide(DAY) / wide(age.clamp(SOONEST, DAY));
        let (bad, all) = (wide(now.bad), wide(now.bad) + good);
        now.all >= self.from
            // Without ids nobody knows how many phones it were.
            && now.phones.unwrap_or(now.bad).min(now.bad) >= PHONES
            && bad * 100 >= wide(self.percent) * all
            // One that hardly anybody used says nothing about how often it was before.
            && (before.all < self.from || bad * wide(before.all) >= wide(self.times) * wide(before.bad) * all)
    }
}

impl Server {
    /// Looks at each release that is on its way. An app with trouble doesn't keep the others back.
    pub(crate) fn stop_bad(&self) {
        let apps = match self.keeper.apps() {
            Ok(apps) => apps,
            Err(why) => return self.say(&why.to_string()),
        };
        for app in apps {
            if let Err(why) = self.counts.stop_bad(&self.keeper, &app, self.oldest()) {
                self.say(&format!("{app}: {why}"));
            }
        }
    }
}

impl Counts {
    pub(crate) fn stop_bad(&self, keeper: &Keeper, app: &str, oldest: u64) -> Result<(), Trouble> {
        let book = keeper.book(app)?;
        let names = book.state.channels.keys();
        let names: Vec<String> = names
            .filter(|it| watched(&book.state, it).is_some())
            .cloned()
            .collect();
        if names.is_empty() {
            return Ok(());
        }
        let report = self.report(keeper, app, oldest)?;
        let bad = |book: &Book, name: &str| {
            let (guard, release, before, since) = watched(&book.state, name)?;
            let (is, was) = (report.starts(release), report.starts(before));
            let age = (keeper.now)().saturating_sub(since);
            guard.is_bad(&is, &was, age).then(|| Change::Bad {
                channel: name.into(),
                release,
                now: (is.bad, is.all),
                before: (was.bad, was.all),
            })
        };
        for name in names {
            if bad(&book, &name).is_some() {
                keeper.by_itself(app, COUNTS, |book| bad(book, &name))?;
            }
        }
        Ok(())
    }
}

/// What a channel is about to give to more phones, when it may be stopped: the guard, the release, the one before it, and since when. One that
/// was stopped and that a person gave again goes on, because they have decided.
fn watched(state: &State, name: &str) -> Option<(Guard, u64, u64, u64)> {
    let channel = state.channels.get(name)?;
    let going = channel.going.as_ref()?;
    let again = channel.stopped.contains(&going.release);
    let guard = channel.guard.filter(|_| !again)?;
    Some((guard, going.release, channel.at(), going.since))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn starts(bad: u64, all: u64, phones: u64) -> Starts {
        Starts {
            bad,
            all,
            phones: Some(phones),
        }
    }

    #[test]
    fn there_is_one_way_to_write_a_guard() {
        assert_eq!(read_guard("on"), Ok(Some(USUAL)));
        assert_eq!(read_guard("off"), Ok(None));
        let some = read_guard("5%  3x from 1000").unwrap().unwrap();
        assert_eq!(some.to_string(), "5% 3x from 1000");
        assert_eq!(read_guard(&some.to_string()), Ok(Some(some)));
        for wrong in [
            "",
            "on off",
            "2%",
            "2 2x from 200",
            "0% 2x from 200",
            "101% 2x from 200",
            "2% 0x from 200",
            "2% 2x from 9",
            "+2% 2x from 200",
            "2% 2x from 1000001",
            "2% 2x from -5",
            "2% 2x until 200",
        ] {
            assert!(read_guard(wrong).is_err(), "{wrong}");
        }
    }

    #[test]
    fn only_a_worse_release_that_many_use_is_bad() {
        let before = starts(10, 5000, 9);
        let bad = |is: Starts, age| USUAL.is_bad(&is, &before, age);
        assert!(!bad(starts(4, 200, 9), DAY), "too few phones could say so");
        assert!(bad(starts(8, 400, 8), DAY));
        assert!(!bad(starts(8, 401, 8), DAY));
        assert!(!bad(starts(150, 199, 90), DAY));
        // One phone that starts it again and again.
        assert!(!bad(starts(50, 250, 1), DAY));
        // As bad as it always was.
        assert!(!USUAL.is_bad(&starts(8, 400, 8), &starts(60, 5000, 50), DAY));
        assert!(USUAL.is_bad(&starts(10, 400, 8), &starts(60, 5000, 50), DAY));
        // Nothing before it to compare with.
        assert!(USUAL.is_bad(&starts(8, 400, 8), &starts(100, 199, 50), DAY));
        // Without ids.
        let no_ids = |bad| Starts {
            bad,
            all: 200,
            phones: None,
        };
        assert!(bad(no_ids(5), DAY) && !bad(no_ids(4), DAY));
    }

    #[test]
    fn a_good_start_counts_for_more_on_the_first_day() {
        let none = Starts::default();
        let bad = |is: Starts, age| USUAL.is_bad(&is, &none, age);
        // After 6 hours, 392 good starts stand for 1,568.
        assert!(!bad(starts(8, 400, 8), DAY / 4));
        assert!(bad(starts(32, 400, 30), DAY / 4));
        // When it can't start at all, there are no good ones.
        assert!(bad(starts(200, 200, 60), 0));
        assert!(!bad(starts(40, 400, 30), 60));
    }
}
