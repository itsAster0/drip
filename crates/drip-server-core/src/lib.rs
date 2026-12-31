//! Storage for signed updates.
mod store;

pub use store::{Dated, Folder, Meta, Store, is_plain, try_out};

mod keeper;
mod pack;
mod patches;
mod prune;
mod state;
#[cfg(test)]
mod tests;
mod time;

pub use keeper::{Part, Trouble};
pub use prune::{PruneDone, PruneOptions, PrunePlan};
pub use state::{Channel, Going, MAIN, Rollout, Shares, State, Step, Waiting, is_app};
pub use time::Hours;

fn clock() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

/// Operator access to a trusted store. Give callers only a scoped context.
pub struct Core {
    keeper: keeper::Keeper,
}

impl Core {
    /// Checks exclusive creation, verifies histories and repairs files for phones.
    pub fn open(store: Box<dyn Store>) -> Result<Self, Trouble> {
        try_out(&*store)?;
        let keeper = keeper::Keeper {
            store,
            now: Box::new(clock),
            seen: Default::default(),
        };
        keeper.begin()?;
        Ok(Self { keeper })
    }

    /// Retries publication and ends expired previews. Run periodically even without plans.
    pub fn repair(&self, app: &str) -> Result<(), Trouble> {
        self.keeper.repair(app)
    }

    /// Lists unreferenced modules and patches old enough to remove.
    pub fn candidates(&self, options: PruneOptions) -> Result<PrunePlan, String> {
        prune::plan(&*self.keeper.store, options, clock())
    }

    /// Scans again before removing anything. Caller-supplied paths are never used.
    pub fn prune(&self, options: PruneOptions) -> Result<PruneDone, String> {
        let plan = self.candidates(options)?;
        prune::apply(&*self.keeper.store, &plan, &clock)
    }
}

mod context;
pub use context::{Action, Batch, Command, Context, Delivery, Item, Query, Receipt, View};
pub use drip_engine::release::{Key, Name, Rule};
pub use prune::Candidate;
