//! `drip texts`: writes what isn't translated yet into the files of the translators.

use crate::app::{File, load};
use crate::count;
use drip_compiler::{Texts, missing};
use std::path::Path;

/// Each file in `texts`, and one for each of these languages that has none yet.
pub fn texts(file: &String, languages: &[&String]) -> bool {
    let (apps, problems) = load(&[file]);
    for problem in &problems {
        eprintln!("{problem}");
    }
    let Some(app) = apps.into_iter().next().filter(|_| problems.is_empty()) else {
        return false;
    };
    // A mistake of a translator is no reason to add nothing. It's shown at the end.
    let checked = drip_compiler::check(&app.sources());
    let Some(typed) = checked.app else {
        for error in checked.errors.iter().filter(|error| !error.warning) {
            eprintln!("{}", error.show_in(&app.shown()));
        }
        return false;
    };
    let folder = Path::new(file)
        .parent()
        .unwrap_or(Path::new(""))
        .join("texts");
    let new = languages
        .iter()
        .filter(|it| app.texts.iter().all(|file| file.name != ***it));
    let new = new.map(|name| File {
        path: folder.join(format!("{name}.txt")).display().to_string(),
        name: name.to_string(),
        text: String::new(),
        plugin: false,
    });
    let mut files: Vec<File> = new.collect();
    files.extend(app.texts);
    files.sort_by(|a, b| a.name.cmp(&b.name));
    if files.is_empty() {
        eprintln!(
            "There is no file in `texts` yet. Begin one with its language, such as `drip texts {file} hi`"
        );
        return false;
    }
    let mut good = true;
    for file in &files {
        let of = Texts {
            language: &file.name,
            text: &file.text,
        };
        let missing = match missing(&typed, of) {
            Ok(missing) => missing,
            Err(why) => {
                eprintln!("{}: {why}", file.path);
                good = false;
                continue;
            }
        };
        if !missing.add.is_empty() {
            let written = std::fs::create_dir_all(&folder)
                .and_then(|()| std::fs::write(&file.path, format!("{}{}", file.text, missing.add)));
            if let Err(error) = written {
                eprintln!("{}: {error}", file.path);
                good = false;
                continue;
            }
        }
        for (line, text) in &missing.unused {
            println!("{}:{line}: nothing uses \"{text}\" any more", file.path);
        }
        let left = match missing.count + missing.empty {
            0 => "all translated".to_string(),
            left => format!("{} to translate", count(left, "text")),
        };
        println!("{}: {} added, {left}", file.path, missing.count);
    }
    good
}
