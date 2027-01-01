//! A small channel server for `tools/android-channels`: one login, a job that runs due steps, and a look
//! that knows one key. The folder holds `store/`, and the files `key` (the allowed private text) and `fail`
//! (when present, the look function fails). Run with `<folder> <token> <address>`.

use drip_server_core::{
    Action, Actor, Builder, Channels, Command, Core, Failed, Folder, Query, View,
};
use std::path::PathBuf;
use std::time::Duration;

const ALL: &[Action] = &[
    Action::State,
    Action::Events,
    Action::Parts,
    Action::Put,
    Action::Register,
    Action::Release,
    Action::Override,
    Action::Create,
    Action::Give,
    Action::Share,
    Action::Defaults,
    Action::Cancel,
    Action::Stop,
    Action::Revert,
    Action::Preview,
    Action::Advance,
];

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().collect();
    let [_, folder, token, address] = args.as_slice() else {
        eprintln!("usage: channels <folder> <token> <address>");
        std::process::exit(2);
    };
    let folder = PathBuf::from(folder.as_str());
    let store = Folder::new(&folder.join("store"))?;
    let core = Core::open(Box::new(store))?;
    let token = token.to_string();
    let address = address.to_string();
    let owner = Actor::new("owner", &["*"], &["*"], ALL);
    let clock = Actor::new("clock", &["*"], &["*"], &[Action::State, Action::Advance]);
    let looks = folder.clone();
    let running = Builder::new(core)
        .auth(move |given| Ok((given == token).then(|| owner.clone())))
        .look(move |look| {
            if looks.join("fail").exists() {
                return Err(Failed);
            }
            let key = std::fs::read_to_string(looks.join("key")).unwrap_or_default();
            let key = key.trim();
            if !key.is_empty() && look.data == key {
                Ok(Channels {
                    default: "beta".into(),
                    allowed: vec!["beta".into()],
                })
            } else {
                Ok(Channels {
                    default: "main".into(),
                    allowed: vec![],
                })
            }
        })
        .every(Duration::from_secs(1), clock, |caller| {
            let View::Apps(apps) = caller.state(Query::Apps)? else {
                return Ok(());
            };
            for app in apps {
                while let View::App {
                    seen, now, state, ..
                } = caller.state(Query::App(&app))?
                {
                    let due = state
                        .channels
                        .iter()
                        .find(|(_, channel)| channel.begin_ready(now) || channel.step_ready(now))
                        .map(|(name, _)| name.clone());
                    let Some(name) = due else {
                        break;
                    };
                    if caller
                        .change(&app, seen, &name, Command::Advance, "due")
                        .is_err()
                    {
                        break;
                    }
                }
            }
            Ok(())
        })
        .start(address.as_str())?;
    println!("listening on {address}");
    running.wait();
    Ok(())
}
