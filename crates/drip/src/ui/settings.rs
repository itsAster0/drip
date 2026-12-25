//! What `drip check --ui` looks at, from the file `ui.txt` next to the app. Without one, the usual phones count.

use super::{CHECKS, Check};
use crate::app::App;
use drip_compiler::ORIGINAL;
use drip_engine::window::Window;
use std::path::Path;

/// A phone with its settings, on which each screen is drawn.
#[derive(Clone, PartialEq, Debug)]
pub struct Phone {
    /// How a message names it, such as `on 320x640`.
    pub name: String,
    pub size: [i32; 2],
    pub letters: f32,
    pub dark: bool,
    pub right_to_left: bool,
    /// Empty for the one that the test has.
    pub language: String,
}

impl Phone {
    /// What it says about its window.
    pub fn window(&self) -> Vec<u8> {
        let mut bytes = Window::event(self.dark, false);
        for (at, size) in [(1, self.size[0]), (5, self.size[1])] {
            bytes[at..at + 4].copy_from_slice(&size.to_le_bytes());
        }
        bytes[13..17].copy_from_slice(&self.letters.to_bits().to_le_bytes());
        *bytes.last_mut().expect("it's long") = u8::from(self.right_to_left);
        bytes
    }
}

pub struct Settings {
    pub phones: Vec<Phone>,
    pub checks: Vec<Check>,
    /// How large a place to tap has to be, and the least contrast of letters.
    pub tap: i32,
    pub contrast: f64,
}

/// The one that all others differ from in one thing.
const USUAL: [i32; 2] = [400, 800];
/// About the smallest that is sold, and a tablet.
const SIZES: [[i32; 2]; 2] = [[320, 640], [800, 1280]];

/// Languages that are written from the right.
const FROM_THE_RIGHT: [&str; 7] = ["ar", "dv", "fa", "he", "ps", "ur", "yi"];

struct Read {
    sizes: Vec<[i32; 2]>,
    letters: Vec<f32>,
    dark: bool,
    right: bool,
    languages: Vec<String>,
    checks: Vec<Check>,
    tap: i32,
    contrast: f64,
}

pub fn read(app: &App) -> Result<Settings, String> {
    let all = app.texts.iter().map(|it| it.name.clone());
    let mut it = Read {
        sizes: SIZES.to_vec(),
        letters: vec![2.0],
        dark: true,
        right: true,
        languages: all.collect(),
        checks: CHECKS.to_vec(),
        tap: 48,
        contrast: 4.5,
    };
    let path = Path::new(&app.files[0].path).with_file_name("ui.txt");
    if let Ok(text) = std::fs::read_to_string(&path) {
        for (number, line) in (1..).zip(text.lines()) {
            let line = line.split("//").next().unwrap_or("").trim();
            if !line.is_empty() {
                it.line(line)
                    .map_err(|why| format!("{}:{number}: {why}", path.display()))?;
            }
        }
    }
    Ok(it.ends())
}

impl Read {
    fn line(&mut self, line: &str) -> Result<(), String> {
        let (name, rest) = line.split_once(' ').unwrap_or((line, ""));
        let words: Vec<&str> = rest
            .split(',')
            .map(str::trim)
            .filter(|it| !it.is_empty())
            .collect();
        let yes = || match rest.trim() {
            "yes" => Ok(true),
            "no" => Ok(false),
            _ => Err(format!("`{name}` is `yes` or `no`")),
        };
        let number = |least: f64, most: f64| {
            let value = rest.trim().parse::<f64>().ok();
            let value = value.filter(|it| (least..=most).contains(it));
            value.ok_or(format!("`{name}` is a number from {least} to {most}"))
        };
        match name {
            "phones" => {
                let size = |word: &&str| {
                    let (width, height) = word.split_once('x')?;
                    let size = [width.parse().ok()?, height.parse().ok()?];
                    size.iter()
                        .all(|it| (100..=4000).contains(it))
                        .then_some(size)
                };
                let sizes = words.iter().map(size).collect::<Option<Vec<_>>>();
                self.sizes = sizes.ok_or("`phones` are sizes such as `320x640, 800x1280`")?;
            }
            "letters" => {
                let size = |word: &&str| {
                    let size: f32 = word.strip_suffix('%')?.parse().ok()?;
                    (50.0..=400.0).contains(&size).then_some(size / 100.0)
                };
                let sizes = words.iter().map(size).collect::<Option<Vec<_>>>();
                self.letters = sizes.ok_or("`letters` are sizes such as `130%, 200%`")?;
            }
            "languages" => self.languages = words.iter().map(|it| it.to_string()).collect(),
            "dark" => self.dark = yes()?,
            "right_to_left" => self.right = yes()?,
            "checks" => {
                let check = |word: &&str| CHECKS.iter().copied().find(|it| it.name() == *word);
                let checks = words.iter().map(check).collect::<Option<Vec<_>>>();
                let all: Vec<&str> = CHECKS.iter().map(|it| it.name()).collect();
                self.checks = checks.ok_or(format!("`checks` are some of {}", all.join(", ")))?;
            }
            "tap" => self.tap = number(0.0, 200.0)? as i32,
            "contrast" => self.contrast = number(1.0, 21.0)?,
            _ => {
                return Err(format!(
                    "`{name}` isn't a setting. There are phones, letters, languages, dark, right_to_left, checks, tap and contrast"
                ));
            }
        }
        Ok(())
    }

    /// The usual phone, and then others that differ from it in one thing. All together would be many, and hardly find more.
    fn ends(self) -> Settings {
        let usual = Phone {
            name: String::new(),
            size: USUAL,
            letters: 1.0,
            dark: false,
            right_to_left: false,
            language: String::new(),
        };
        let mut phones = vec![usual.clone()];
        let mut add = |name: String, change: &dyn Fn(&mut Phone)| {
            let mut phone = Phone {
                name,
                ..usual.clone()
            };
            change(&mut phone);
            phones.push(phone);
        };
        if self.dark {
            add("in the dark".into(), &|it| it.dark = true);
        }
        for size in self.sizes {
            add(format!("on {}x{}", size[0], size[1]), &|it| it.size = size);
        }
        for letters in self.letters {
            add(format!("with letters of {}%", letters * 100.0), &|it| {
                it.letters = letters
            });
        }
        if self.right {
            add("from right to left".into(), &|it| it.right_to_left = true);
        }
        for language in self.languages.iter().filter(|it| *it != ORIGINAL) {
            add(format!("in `{language}`"), &|it| {
                it.language.clone_from(language);
                let first = language.split(['-', '_']).next().unwrap_or("");
                it.right_to_left = FROM_THE_RIGHT.contains(&first);
            });
        }
        Settings {
            phones,
            checks: self.checks,
            tap: self.tap,
            contrast: self.contrast,
        }
    }
}
