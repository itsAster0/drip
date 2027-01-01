//! Due starts and steps of plans, run from a job of the clock.
use drip_server_core::{Action, Builder, Command, Context, Query, Trouble, View};

use crate::Setup;

/// Runs the clock job that starts waits and steps plans when they are due.
pub fn plans(builder: Builder, setup: &Setup) -> Result<Builder, String> {
    let actor = setup.job("the plan", &[Action::State, Action::Advance]);
    Ok(builder.every(setup.settings.look, actor, |caller| {
        advance_due(caller);
        Ok(())
    }))
}

/// Advances every channel that has a due start or step. Another server may win a change;
/// then it is retried at the next turn of the clock.
pub(crate) fn advance_due(caller: &Context<'_>) {
    let apps = match caller.state(Query::Apps) {
        Ok(View::Apps(apps)) => apps,
        Ok(_) => return,
        Err(why) => {
            eprintln!("plans: {why}");
            return;
        }
    };
    for app in apps {
        loop {
            let view = match caller.state(Query::App(&app)) {
                Ok(view) => view,
                Err(why) => {
                    eprintln!("{app}: {why}");
                    break;
                }
            };
            let View::App {
                seen, now, state, ..
            } = view
            else {
                break;
            };
            let Some(channel) = state
                .channels
                .iter()
                .find(|(_, channel)| {
                    !channel.expired_at(now)
                        && (channel.begin_ready(now) || channel.step_ready(now))
                })
                .map(|(name, _)| name.clone())
            else {
                break;
            };
            match caller.change(&app, seen, &channel, Command::Advance, "due") {
                Ok(_) => {}
                Err(Trouble::Changed(_)) => break,
                Err(why) => {
                    eprintln!("{app}: {why}");
                    break;
                }
            }
        }
    }
}
