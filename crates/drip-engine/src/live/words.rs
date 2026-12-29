//! What the words of plugins made, such as `job CheckForChanges(every: 2h) { }`. The native half of a plugin asks for them.

use super::{Live, Outside, Value};
use drip_code::border::Interpreter;
use drip_code::told::{word, word_field};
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
        let mut made = None;
        for line in 0..told.len() {
            let text = |at| told.text(line, at).to_owned();
            match self.vm.text(told.to(line)) {
                "word" => {
                    made = Some(Word {
                        word: text(word::WORD),
                        name: text(word::NAME),
                        scope,
                        start: told.start(line, word::START),
                        fields: Vec::new(),
                    });
                }
                "word.field" => {
                    let value = match told.input(line, word_field::VALUE) {
                        Told::Int(value) => Value::Int(value),
                        Told::Num(value) => Value::Num(value),
                        Told::Bool(value) => Value::Bool(value),
                        Told::Text(value) => Value::Text(value.to_owned()),
                        Told::Nil | Told::Start(_) | Told::Nums(_) | Told::Held(_) => continue,
                    };
                    if let Some(word) = &mut made {
                        word.fields.push((text(word_field::NAME), value));
                    }
                }
                _ => {}
            }
        }
        self.views.told = told;
        made
    }
}
