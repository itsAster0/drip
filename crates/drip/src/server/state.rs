//! Reads the state the server gives and takes off the newest signed slip for checking.
use super::*;
use drip_server_core::{Json, State};

pub struct Book {
    pub state: State,
    pub seen: u64,
    /// The newest slip with its signature, as it was sent.
    pub newest: Option<Vec<u8>>,
}

impl Book {
    pub fn count(&self) -> u64 {
        self.seen
    }
}

pub(super) trait Field {
    fn field(&self, key: &str) -> Option<&Json>;
    fn string(&self, key: &str) -> Option<&str>;
    fn number(&self, key: &str) -> Option<u64>;
    fn object(&self) -> Option<&BTreeMap<String, Json>>;
}

impl Field for Json {
    fn field(&self, key: &str) -> Option<&Json> {
        self.object()?.get(key)
    }

    fn string(&self, key: &str) -> Option<&str> {
        if let Text(s) = self.field(key)? {
            Some(s)
        } else {
            None
        }
    }

    fn number(&self, key: &str) -> Option<u64> {
        number(self.field(key)?)
    }

    fn object(&self) -> Option<&BTreeMap<String, Json>> {
        if let Object(m) = self { Some(m) } else { None }
    }
}

pub(super) fn number(j: &Json) -> Option<u64> {
    if let Number(n) = j { Some(*n) } else { None }
}

impl Book {
    pub(super) fn read(bytes: &[u8], app: &str) -> Option<Self> {
        let answer = Json::response(bytes)?;
        let state = State::from_json(answer.field("state")?)?;
        if state.app != app {
            return None;
        }
        Some(Self {
            newest: state.newest_signed(),
            state,
            seen: answer.number("seen")?,
        })
    }
}
