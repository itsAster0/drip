//! Makes the changes that have only one right answer.

use crate::check::{Source, check};
use crate::error::Edit;

/// One change can bring out the next mistake. More rounds than this would mean that two changes undo each other.
const ROUNDS: usize = 20;

/// Gives the new text of each file. Plugins stay as they are, because they belong to someone else.
pub fn fix(sources: &[Source]) -> Vec<String> {
    let mut texts: Vec<String> = sources.iter().map(|it| it.text.to_string()).collect();
    for _ in 0..ROUNDS {
        let now: Vec<Source> = sources
            .iter()
            .zip(&texts)
            .map(|(source, text)| Source { text, ..*source })
            .collect();
        let mut edits: Vec<Edit> = vec![];
        for error in check(&now).errors {
            let fits = error.edits.iter().all(|new| {
                let apart = |old: &Edit| {
                    old.file != new.file
                        || old.span.end < new.span.start
                        || new.span.end < old.span.start
                };
                !sources[new.file].plugin && edits.iter().all(apart)
            });
            // Changes that touch each other wait for the next round. A change is made as a whole or not at all.
            if fits {
                edits.extend(error.edits);
            }
        }
        if edits.is_empty() {
            break;
        }
        // From the end, so that the places before stay right.
        edits.sort_by_key(|edit| std::cmp::Reverse(edit.span.start));
        for Edit { file, span, text } in edits {
            texts[file].replace_range(span.start..span.end, &text);
        }
    }
    texts
}
