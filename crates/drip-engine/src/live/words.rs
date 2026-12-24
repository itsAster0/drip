//! What the words of plugins made, such as `job CheckForChanges(every: 2h) { }`. The native half of a plugin asks for them.

use super::{Live, Outside, Value};
use drip_code::border::Interpreter;
use drip_code::views::{Draws, Told};

/// Something that the app made with a word.
#[derive(Clone, PartialEq, Debug)]
pub struct Word {
    /// The word, with its plugin: `background.job`.
    pub word: String,
    /// Its name in the app: `main.CheckForChanges`.
    pub name: String,
    /// The scope that it's in.
    pub scope: u64,
    /// What [`Live::event`] starts to run its block. Then the start asks for `word.done`, or for `word.failed` with a message.
    pub start: Option<u32>,
    /// The fields of its record that are one plain value.
    pub fields: Vec<(String, Value)>,
}

impl<I: Interpreter + Draws> Live<I> {
    /// All words of the newest version. Those in a scope are there for each one that is open.
    pub fn words(&mut self, out: &mut impl Outside) -> Vec<Word> {
        let mut words = Vec::new();
        let version = self.versions[0].number;
        for (name, scope) in self.word_places() {
            if self.run_told(out, version, name, scope, &[]) {
                words.extend(self.told_word(scope));
            }
        }
        self.views.forget_told();
        words
    }

    /// The start that tells each word, and the scope it's in. While these stay the same, so do the words, because they read no state.
    pub fn word_places(&mut self) -> Vec<(u32, u64)> {
        let mut places = Vec::new();
        for at in 0.. {
            let name = self.vm.name(&format!("word {at}"));
            let Some(kind) = self.versions[0].start(name).map(|it| it.kind) else {
                break;
            };
            let scopes: Vec<u64> = if kind == 0 {
                vec![super::APP]
            } else {
                let open = self.scopes().filter(|it| it.1 == kind);
                open.map(|it| it.0).collect()
            };
            places.extend(scopes.into_iter().map(|scope| (name, scope)));
        }
        places
    }

    /// The word that a start just told.
    fn told_word(&mut self, scope: u64) -> Option<Word> {
        let told = std::mem::take(&mut self.views.told);
        let mut word = None;
        for line in 0..told.len() {
            let text = |at| told.text(line, at).to_owned();
            match self.vm.text(told.effect(line)) {
                "word" => {
                    let start = Some(text(2)).filter(|it| !it.is_empty());
                    word = Some(Word {
                        word: text(0),
                        name: text(1),
                        scope,
                        start: start.map(|it| self.vm.name(&it)),
                        fields: Vec::new(),
                    });
                }
                "word.field" => {
                    let value = match told.input(line, 1) {
                        Told::Int(value) => Value::Int(value),
                        Told::Num(value) => Value::Num(value),
                        Told::Bool(value) => Value::Bool(value),
                        Told::Text(value) => Value::Text(value.to_owned()),
                        Told::Nil | Told::Held(_) => continue,
                    };
                    if let Some(word) = &mut word {
                        word.fields.push((text(0), value));
                    }
                }
                _ => {}
            }
        }
        self.views.told = told;
        word
    }
}
