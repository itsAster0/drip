//! Switch declarations come from the signed lists of the releases.
use std::collections::{BTreeMap, BTreeSet};

use drip_code::exports::Export;
use drip_engine::release::{List, Name};
use drip_release::{Went, unsigned};
use drip_server_core::{Action, Batch, Core, Item, Part, Query, Trouble, View, is_app};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Declarations {
    /// By release number, then switch name, with one entry for each declaration.
    pub releases: BTreeMap<u64, BTreeMap<String, Vec<Export>>>,
}

impl Declarations {
    /// Reads every release's checked lists from the core.
    pub fn load(core: &Core, app: &str) -> Result<Self, Trouble> {
        if !is_app(app) {
            return Err(Trouble::Missing(format!("There is no app {app} here")));
        }
        let reader = core.context("switches", &["*"], &["*"], &[Action::State, Action::Parts])?;
        let state = match reader.state(Query::App(app))? {
            View::App { state, .. } => state,
            _ => return Err(Trouble::Damaged("The app state isn't here".into())),
        };
        let mut papers: BTreeMap<Name, bool> = BTreeMap::new();
        for (_, (_, slip)) in &state.slips {
            let air: BTreeMap<Name, Name> = slip
                .lists
                .iter()
                .filter_map(|listed| match listed.went {
                    Went::Air(signed) => Some((listed.list, signed)),
                    Went::Inside | Went::Past => None,
                })
                .collect();
            for listed in &slip.lists {
                match listed.went {
                    Went::Air(signed) => {
                        papers.insert(signed, true);
                    }
                    Went::Inside | Went::Past => {
                        if !air.contains_key(&listed.list) {
                            papers.insert(listed.list, false);
                        }
                    }
                }
            }
        }
        let names: Vec<Name> = papers.keys().copied().collect();
        let mut bytes: BTreeMap<Name, (bool, Vec<u8>)> = BTreeMap::new();
        for some in names.chunks(64) {
            let parts: Vec<Part> = some.iter().copied().map(Part::Paper).collect();
            let got = reader.parts(app, Batch::Read, &parts)?;
            for (name, item) in some.iter().copied().zip(got) {
                match item {
                    Item::Bytes(raw) => {
                        bytes.insert(name, (papers[&name], raw));
                    }
                    Item::Missing | Item::Present => {
                        return Err(Trouble::Damaged(format!(
                            "A list of {app} is missing from the server"
                        )));
                    }
                }
            }
        }
        let mut releases = BTreeMap::new();
        for (&number, (_, slip)) in &state.slips {
            let mut fields: BTreeMap<String, Vec<Export>> = BTreeMap::new();
            for listed in &slip.lists {
                let paper = match listed.went {
                    Went::Air(signed) => signed,
                    Went::Inside | Went::Past => {
                        if let Some(signed) =
                            slip.lists.iter().find_map(|other| match other.went {
                                Went::Air(signed) if other.list == listed.list => Some(signed),
                                _ => None,
                            })
                        {
                            signed
                        } else {
                            listed.list
                        }
                    }
                };
                let Some((signed, raw)) = bytes.get(&paper) else {
                    return Err(Trouble::Damaged(format!(
                        "A list of {app} is missing from the server"
                    )));
                };
                let plain: &[u8] = if *signed {
                    unsigned(raw).ok_or_else(|| {
                        Trouble::Damaged(format!("A list of {app} is damaged on the server"))
                    })?
                } else {
                    raw
                };
                let list = List::decode(plain).map_err(|why| {
                    Trouble::Damaged(format!("A list of {app} can't be read: {why}"))
                })?;
                for item in list.exports.into_iter().filter(|it| it.plugin == "switches") {
                    let items = fields.entry(item.name.clone()).or_default();
                    if !items.contains(&item) {
                        items.push(item);
                    }
                }
            }
            releases.insert(number, fields);
        }
        Ok(Self { releases })
    }

    /// The one declaration of a name in the newest release.
    pub fn latest(&self, field: &str) -> Result<&Export, String> {
        let Some((_, names)) = self.releases.last_key_value() else {
            return Err("No release yet".into());
        };
        match names.get(field).map(Vec::as_slice) {
            Some([one]) if matches!(one.maker.as_str(), "of" | "live") => Ok(one),
            Some(_) => Err(format!(
                "The newest builds disagree about `{field}` or use an unknown timing"
            )),
            None => Err(format!("The newest release has no switch `{field}`")),
        }
    }

    /// Every name that any release declares.
    pub fn names(&self) -> BTreeSet<&str> {
        self.releases
            .values()
            .flat_map(|fields| fields.keys().map(String::as_str))
            .collect()
    }

    /// Checks that some release declares the name.
    pub fn check_name(&self, field: &str) -> Result<(), String> {
        let all = self.names();
        if all.contains(field) {
            return Ok(());
        }
        Err(format!("No release declares switch {field:?}"))
    }

    /// Releases that declare a name, oldest first.
    pub fn has(&self, field: &str) -> Vec<u64> {
        self.releases
            .iter()
            .filter(|(_, fields)| fields.contains_key(field))
            .map(|(number, _)| *number)
            .collect()
    }
}
