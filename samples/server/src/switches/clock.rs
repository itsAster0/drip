//! Due starts and steps of switch plans, run from a job of the clock.
use drip_server_core::{Context, Query, View};

use super::{Declarations, Part, Problem, change, read};

const WHO: &str = "the plan";
const REASON: &str = "due";
const TRIES: usize = 6;

impl Part {
    /// Runs one due start or step for each switch that has one.
    pub(crate) fn advance_due(&self, caller: &Context<'_>) {
        let apps = match caller.state(Query::Apps) {
            Ok(View::Apps(apps)) => apps,
            Ok(_) => return,
            Err(why) => {
                eprintln!("switches: {why}");
                return;
            }
        };
        for app in apps {
            let now = match caller.state(Query::App(&app)) {
                Ok(View::App { now, .. }) => now,
                Ok(_) => continue,
                Err(why) => {
                    eprintln!("switches, {app}: {why}");
                    continue;
                }
            };
            if let Err(why) = self.advance_app(&app, now) {
                eprintln!("switches, {app}: {why}");
            }
        }
    }

    fn advance_app(&self, app: &str, now: u64) -> Result<(), String> {
        let log = self.log(app)?;
        let (mut seen, mut switches) = read(&log).map_err(|why| why.message().to_string())?;
        if switches.values.is_empty() {
            return Ok(());
        }
        let names: Vec<String> = switches.values.keys().cloned().collect();
        for name in names {
            let mut tries = 0;
            loop {
                let Some(action) = switches.due(&name, now) else {
                    break;
                };
                let outcome = change(
                    &log,
                    &Declarations::default(),
                    &name,
                    seen,
                    action.clone(),
                    WHO,
                    REASON,
                    now,
                );
                match outcome {
                    Ok(value) => {
                        seen = value.seen;
                        self.notify(app);
                        // Keep the local copy ready for the other names.
                        let _ = switches.apply(&Declarations::default(), &name, &action, now);
                        break;
                    }
                    Err(Problem::Stale(_)) => {
                        let (latest, fresh) =
                            read(&log).map_err(|why| why.message().to_string())?;
                        seen = latest;
                        switches = fresh;
                        tries += 1;
                        if tries >= TRIES {
                            break;
                        }
                    }
                    Err(why) => {
                        // One switch that can't go on holds up no other.
                        eprintln!("switches, {app}, {name}: {}", why.message());
                        break;
                    }
                }
            }
        }
        Ok(())
    }
}

