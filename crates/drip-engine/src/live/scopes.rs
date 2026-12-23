//! Which scopes there are, what is inside what, and which are still open.

use drip_code::border::APP;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    Open,
    /// A view that isn't shown any more. Nothing new begins there, but what waits goes on.
    Left,
    /// Closed, and `Out::Closed` comes next.
    Closing,
    /// Goes when the running task waits or ends.
    Closed,
}

/// Who keeps a scope.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Stay {
    /// It's open until somebody closes it.
    Always,
    /// It holds a source for one set of inputs, and a screen shows it.
    Shown,
    /// No screen shows it. The number grows with time.
    Left(u64),
}

#[derive(Clone, Copy)]
pub struct Scope {
    pub number: u64,
    /// 0 for the app.
    pub parent: u64,
    pub kind: u32,
    pub key: u64,
    pub stage: Stage,
    pub stay: Stay,
}

/// By number, so what is inside a scope comes after it.
pub struct Scopes(pub Vec<Scope>);

impl Scopes {
    pub fn new() -> Self {
        let mut scopes = Scopes(Vec::new());
        scopes.add(APP, 0, 0, 0);
        scopes
    }

    pub fn add(&mut self, number: u64, parent: u64, kind: u32, key: u64) {
        self.0.push(Scope {
            number,
            parent,
            kind,
            key,
            stage: Stage::Open,
            stay: Stay::Always,
        });
    }

    fn place(&self, number: u64) -> Option<usize> {
        self.0.binary_search_by_key(&number, |s| s.number).ok()
    }

    pub fn get(&self, number: u64) -> Option<&Scope> {
        self.place(number).map(|at| &self.0[at])
    }

    pub fn keep(&mut self, number: u64, stay: Stay) {
        if let Some(at) = self.place(number) {
            self.0[at].stay = stay;
        }
    }

    /// A scope and those around it.
    pub fn around(&self, scope: u64) -> impl Iterator<Item = &Scope> {
        std::iter::successors(self.get(scope), |s| self.get(s.parent))
    }

    pub fn is_in(&self, scope: u64, outer: u64) -> bool {
        self.around(scope).any(|s| s.number == outer)
    }

    pub fn is_open(&self, scope: u64) -> bool {
        self.get(scope).is_some_and(|s| s.stage == Stage::Open)
    }

    /// Tasks can still wait there.
    pub fn is_live(&self, scope: u64) -> bool {
        self.get(scope)
            .is_some_and(|s| matches!(s.stage, Stage::Open | Stage::Left))
    }

    pub fn open(&self) -> impl Iterator<Item = &Scope> {
        self.0.iter().filter(|s| s.stage == Stage::Open)
    }

    /// The open scope of this kind right inside `parent`.
    pub fn current(&self, parent: u64, kind: u32) -> Option<&Scope> {
        self.open().find(|s| s.parent == parent && s.kind == kind)
    }

    /// The first one to close, and all inside it. Those that were open are `Closing` after this.
    pub fn mark(&mut self, first: usize) {
        for at in first + 1..self.0.len() {
            let Scope { parent, stage, .. } = self.0[at];
            if !self.is_live(parent) {
                self.0[at].stage = match stage {
                    Stage::Open | Stage::Closing => Stage::Closing,
                    _ => Stage::Closed,
                };
            }
        }
    }
}
