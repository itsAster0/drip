//! Makes the changes that have only one right answer.

use crate::check::{Source, check};
use crate::error::{Edit, Error};
use crate::made::{Runs, check_and_make};
use crate::uses::warnings;

/// One change can bring out the next mistake. More rounds than this would mean that two changes undo each other.
const ROUNDS: usize = 20;

/// Gives the new text of each file. Plugins stay as they are, because they belong to someone else. `ignored` has the warnings that the
/// app turns off.
pub fn fix(sources: &[Source], ignored: &[String], run: Runs) -> Vec<String> {
    let mut texts: Vec<String> = sources.iter().map(|it| it.text.to_string()).collect();
    for _ in 0..ROUNDS {
        let edits = apart(check(&with(sources, &texts)).errors, sources).concat();
        if edits.is_empty() {
            break;
        }
        texts = changed(&texts, edits);
    }
    for _ in 0..ROUNDS {
        let now = with(sources, &texts);
        let checked = check_and_make(&now, run);
        let Some(app) = &checked.app else { break };
        let found = apart(warnings(app, &now, &checked.made, ignored, run), sources);
        if found.is_empty() {
            break;
        }
        // Its author can't know each place where a change goes, so it only counts when the app is still right with it.
        let good = |edits: Vec<Edit>| {
            let texts = changed(&texts, edits);
            let good = check_and_make(&with(sources, &texts), run).app.is_some();
            good.then_some(texts)
        };
        let mut next = good(found.concat());
        if next.is_none() {
            let mut kept = vec![];
            for edits in found.iter().cloned() {
                let more = [kept.clone(), edits].concat();
                if let Some(texts) = good(more.clone()) {
                    kept = more;
                    next = Some(texts);
                }
            }
        }
        match next {
            Some(next) if next != texts => texts = next,
            _ => break,
        }
    }
    texts
}

fn with<'a>(sources: &[Source<'a>], texts: &'a [String]) -> Vec<Source<'a>> {
    let all = sources.iter().zip(texts);
    all.map(|(source, text)| Source { text, ..*source })
        .collect()
}

/// The changes for each mistake. Those that touch each other wait for the next round. A change is made as a whole or not at all.
fn apart(errors: Vec<Error>, sources: &[Source]) -> Vec<Vec<Edit>> {
    let mut all: Vec<Vec<Edit>> = vec![];
    for error in errors {
        let fits = error.edits.iter().all(|new| {
            let apart = |old: &Edit| {
                old.file != new.file
                    || old.span.end < new.span.start
                    || new.span.end < old.span.start
            };
            !sources[new.file].plugin && all.iter().flatten().all(apart)
        });
        if fits && !error.edits.is_empty() {
            all.push(error.edits);
        }
    }
    all
}

fn changed(texts: &[String], mut edits: Vec<Edit>) -> Vec<String> {
    let mut texts = texts.to_vec();
    // From the end, so that the places before stay right.
    edits.sort_by_key(|edit| std::cmp::Reverse(edit.span.start));
    for Edit { file, span, text } in edits {
        texts[file].replace_range(span.start..span.end, &text);
    }
    texts
}
