//! Which line each instruction of a module comes from. The module has none, so the app on the phone never loads them. A release keeps
//! them in a file of the developer, and `drip bug` reads that.

use crate::error::{Span, place, show_place};
use crate::ir::{Place, Site};
use drip_code::Bug;

/// How many callers of a bug are shown.
const CALLERS: usize = 8;

/// What a file of lines begins with, and the version of its bytes.
const START: &[u8] = b"DRIPLINE\x02";

#[derive(PartialEq, Debug)]
pub struct Lines {
    /// The path and the text of each file. The text is here too, because it may have changed since the release.
    pub(crate) files: Vec<(String, String)>,
    /// What each declaration is called.
    pub(crate) names: Vec<String>,
    /// Why the code stops, for [`Bug::Stop`].
    pub(crate) stops: Vec<String>,
    /// In the order of the module.
    pub(crate) funcs: Vec<Func>,
    /// The instructions where a range error refers to text.
    pub(crate) slices: Vec<(usize, usize)>,
}

#[derive(PartialEq, Debug)]
pub(crate) struct Func {
    /// The declaration that it comes from.
    pub owner: Option<usize>,
    /// One for each instruction.
    pub places: Vec<Place>,
    /// The calls that were replaced by what they do.
    pub sites: Vec<Site>,
}

impl Lines {
    /// The path and the text of each file, as they were then.
    pub fn files(&self) -> &[(String, String)] {
        &self.files
    }

    /// What the phone tells of a bug, such as `Range 12:34 7:5`: what it is, and the function and instruction of each place. The
    /// first one had the bug, and the others called it. `None` when it can't be read.
    pub fn explain(&self, report: &str) -> Option<String> {
        let mut words = report.split_whitespace();
        let bug = match words.next()? {
            "Overflow" => Bug::Overflow,
            "DivZero" => Bug::DivZero,
            "Range" => Bug::Range,
            "NoRecord" => Bug::NoRecord,
            "Time" => Bug::Time,
            "Copies" => Bug::Copies,
            "Memory" => Bug::Memory,
            "Depth" => Bug::Depth,
            stop => {
                let number = stop.strip_prefix("Stop(")?.strip_suffix(')')?;
                Bug::Stop(number.parse().ok()?)
            }
        };
        let places = words.map(|word| {
            let (func, at) = word.split_once(':')?;
            Some((func.parse().ok()?, at.parse().ok()?))
        });
        Some(self.show(bug, &places.collect::<Option<Vec<_>>>()?))
    }

    /// The bug with its line and with the lines of its callers.
    pub fn show(&self, bug: Bug, places: &[(usize, usize)]) -> String {
        let why = match bug {
            Bug::Overflow => "A whole number got too large",
            Bug::DivZero => "Something was divided by zero",
            Bug::Range
                if places
                    .first()
                    .is_some_and(|at| self.slices.binary_search(at).is_ok()) =>
            {
                "The text is shorter than the slice asks for, or its bounds are out of order or negative"
            }
            Bug::Range => "There is no item at this place of a list",
            Bug::NoRecord => "A record or function that isn't there was used",
            Bug::Time => "It ran for too long",
            Bug::Copies => {
                "It copied a list or map again and again, until an event may copy no more"
            }
            Bug::Memory => "It used too much memory",
            Bug::Depth => "Too many functions called each other",
            Bug::Stop(number) => usize::try_from(number)
                .ok()
                .and_then(|at| self.stops.get(at))
                .map_or("The compiler lost its way", String::as_str),
        };
        let lines = self.lines(places);
        let Some(&(first, name)) = lines.first() else {
            return format!("{why}\n");
        };
        let files: Vec<(&str, &str)> = self.files.iter().map(|(a, b)| (&**a, &**b)).collect();
        let mut out = show_place(&files, first.file, first.span, why);
        if bug == Bug::Copies {
            out += "  Fix: change a `var`, and put it back once after the loop. `drip explain W08` shows how\n";
        }
        out += &format!("  in `{name}`\n");
        for &(at, name) in lines.iter().skip(1).take(CALLERS) {
            let (file, text) = files[at.file];
            let (row, _) = place(text, at.span.start);
            out += &format!("  called at {file}:{row} in `{name}`\n");
        }
        if lines.len() > CALLERS + 1 {
            out += "  ..\n";
        }
        out
    }

    /// The places in the source, each with the function or test that it's in. One that was built in has its line too. What only the
    /// language has is left out.
    pub fn lines(&self, places: &[(usize, usize)]) -> Vec<(Place, &str)> {
        let mut lines = vec![];
        for &(func, at) in places {
            let Some(func) = self.funcs.get(func) else {
                continue;
            };
            let mut place = func.places.get(at).copied();
            // Sites never go round in a circle, but a file can say anything.
            for _ in 0..=func.sites.len() {
                let Some(at) = place else { break };
                let site = (at.site as usize)
                    .checked_sub(1)
                    .and_then(|it| func.sites.get(it));
                let owner = site.map_or(func.owner, |site| site.owner);
                if let Some(name) = owner.and_then(|it| self.names.get(it))
                    && at.file < self.files.len()
                {
                    lines.push((at, &**name));
                }
                place = site.map(|site| site.call);
            }
        }
        lines
    }

    pub fn encode(&self) -> Vec<u8> {
        let mut out = START.to_vec();
        number(&mut out, self.files.len());
        for (path, source) in &self.files {
            text(&mut out, path);
            text(&mut out, source);
        }
        for list in [&self.names, &self.stops] {
            number(&mut out, list.len());
            list.iter().for_each(|it| text(&mut out, it));
        }
        number(&mut out, self.funcs.len());
        for func in &self.funcs {
            owner(&mut out, func.owner);
            number(&mut out, func.sites.len());
            for site in &func.sites {
                owner(&mut out, site.owner);
                spot(&mut out, &site.call);
            }
            number(&mut out, func.places.len());
            func.places.iter().for_each(|it| spot(&mut out, it));
        }
        number(&mut out, self.slices.len());
        for &(func, at) in &self.slices {
            number(&mut out, func);
            number(&mut out, at);
        }
        out
    }

    /// `None` when these aren't the bytes of `encode`.
    pub fn decode(bytes: &[u8]) -> Option<Lines> {
        let mut from = Reader(bytes.strip_prefix(START)?);
        let files = from.list(|from| Some((from.text()?, from.text()?)))?;
        let names = from.list(Reader::text)?;
        let stops = from.list(Reader::text)?;
        let funcs = from.list(|from| {
            Some(Func {
                owner: from.owner()?,
                sites: from.list(|from| {
                    Some(Site {
                        owner: from.owner()?,
                        call: from.spot(&files)?,
                    })
                })?,
                places: from.list(|from| from.spot(&files))?,
            })
        })?;
        let slices = from.list(|r| Some((r.number()?, r.number()?)))?;
        from.0.is_empty().then_some(Lines {
            slices,
            files,
            names,
            stops,
            funcs,
        })
    }
}

fn number(out: &mut Vec<u8>, number: usize) {
    let number = u32::try_from(number).expect("sources are shorter than 4 GB");
    out.extend(number.to_le_bytes());
}

fn text(out: &mut Vec<u8>, text: &str) {
    number(out, text.len());
    out.extend(text.as_bytes());
}

/// 0 is none.
fn owner(out: &mut Vec<u8>, owner: Option<usize>) {
    number(out, owner.map_or(0, |it| it + 1));
}

fn spot(out: &mut Vec<u8>, place: &Place) {
    number(out, place.file);
    number(out, place.span.start);
    number(out, place.span.end);
    number(out, place.site as usize);
}

struct Reader<'a>(&'a [u8]);

impl Reader<'_> {
    fn number(&mut self) -> Option<usize> {
        let (number, rest) = self.0.split_first_chunk()?;
        self.0 = rest;
        usize::try_from(u32::from_le_bytes(*number)).ok()
    }

    fn text(&mut self) -> Option<String> {
        let len = self.number()?;
        let (text, rest) = self.0.split_at_checked(len)?;
        self.0 = rest;
        String::from_utf8(text.to_vec()).ok()
    }

    fn list<T>(&mut self, mut item: impl FnMut(&mut Self) -> Option<T>) -> Option<Vec<T>> {
        (0..self.number()?).map(|_| item(self)).collect()
    }

    fn owner(&mut self) -> Option<Option<usize>> {
        Some(self.number()?.checked_sub(1))
    }

    /// A place that is in the text of its file, or in the language.
    fn spot(&mut self, files: &[(String, String)]) -> Option<Place> {
        let file = self.number()?;
        let span = Span {
            start: self.number()?,
            end: self.number()?,
        };
        if let Some((_, text)) = files.get(file) {
            text.get(span.start..span.end)?;
        }
        Some(Place {
            file,
            span,
            site: self.number()? as u32,
        })
    }
}
