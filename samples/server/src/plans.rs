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
        let names = match caller.state(Query::App(&app)) {
            Ok(View::App { state, .. }) => state.channels.keys().cloned().collect::<Vec<_>>(),
            Ok(_) => continue,
            Err(why) => {
                eprintln!("{app}: {why}");
                continue;
            }
        };
        // Each channel for itself, so one that can't go on holds up no other.
        for name in names {
            if let Err(why) = advance_channel(caller, &app, &name) {
                eprintln!("{app}, {name}: {why}");
            }
        }
    }
}

fn advance_channel(caller: &Context<'_>, app: &str, name: &str) -> Result<(), Trouble> {
    while let View::Channel {
        seen, now, channel, ..
    } = caller.state(Query::Channel(app, name))?
    {
        if channel.expired_at(now) || !(channel.begin_ready(now) || channel.step_ready(now)) {
            break;
        }
        match caller.change(app, seen, name, Command::Advance, "due") {
            Ok(_) => {}
            Err(Trouble::Changed(_)) => break,
            Err(why) => return Err(why),
        }
    }
    Ok(())
}
