//! Asks a backend beside the server who a Bearer token belongs to, after the server's own logins.
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use drip_engine::release::is_channel;
use drip_engine::release::sha256;
use drip_server_core::{Actor, Builder, Json, is_app, is_plain};

use crate::Setup;
use crate::logins::action_from_word;
use crate::outside::{self, Signer};

/// How long one answer, including nobody, is kept for a token hash.
const KEEP: u64 = 30;
/// The most answers kept in memory.
const MOST: usize = 1024;

struct Kept {
    until: u64,
    actor: Option<Actor>,
}

type Cache = Arc<Mutex<BTreeMap<String, Kept>>>;

fn look(cache: &Cache, key: &str, now: u64) -> Option<Option<Actor>> {
    let cache = cache.lock().unwrap_or_else(|it| it.into_inner());
    let kept = cache.get(key)?;
    (now < kept.until).then(|| kept.actor.clone())
}

fn keep(cache: &Cache, key: String, actor: Option<Actor>, now: u64) {
    let mut cache = cache.lock().unwrap_or_else(|it| it.into_inner());
    if !cache.contains_key(&key) && cache.len() >= MOST {
        cache.retain(|_, kept| now < kept.until);
        if cache.len() >= MOST
            && let Some(first) = cache.keys().next().cloned()
        {
            cache.remove(&first);
        }
    }
    cache.insert(
        key,
        Kept {
            until: now.saturating_add(KEEP),
            actor,
        },
    );
}

fn actor_from(answer: &[u8]) -> Option<Actor> {
    let Json::Object(map) = Json::read(answer)? else {
        return None;
    };
    if map.is_empty() {
        return None;
    }
    if map.len() != 4
        || !["name", "apps", "channels", "may"]
            .iter()
            .all(|name| map.contains_key(*name))
    {
        return None;
    }
    let name = outside::text(&map, "name")?;
    if !is_plain(&name) || name.len() > 80 {
        return None;
    }
    let apps = outside::texts(&map, "apps")?;
    if apps.is_empty() || !apps.iter().all(|app| app == "*" || is_app(app)) {
        return None;
    }
    let channels = outside::texts(&map, "channels")?;
    if channels.is_empty() || !channels.iter().all(|name| name == "*" || is_channel(name)) {
        return None;
    }
    let may = outside::texts(&map, "may")?;
    if may.is_empty() {
        return None;
    }
    let mut actions = vec![];
    for word in may {
        for action in action_from_word(&word)? {
            if !actions.contains(&action) {
                actions.push(action);
            }
        }
    }
    Some(Actor {
        name: format!("outside:{name}"),
        apps,
        channels,
        actions,
    })
}

fn ask(signer: &Signer, address: &str, token: &str, now: u64) -> Option<Actor> {
    let body = BTreeMap::from([("token".to_string(), Json::Text(token.to_string()))]);
    let body = match outside::json(body) {
        Ok(body) => body,
        Err(why) => {
            eprintln!("outside_logins: {why}");
            return None;
        }
    };
    let (status, answer) = match signer.post(address, &body, now, 1) {
        Ok(got) => got,
        Err(why) => {
            eprintln!("outside_logins: {why}");
            return None;
        }
    };
    if !(200..300).contains(&status) {
        eprintln!("outside_logins: the address answered {status}");
        return None;
    }
    let actor = actor_from(&answer);
    if actor.is_none() {
        let nobody = matches!(Json::read(&answer), Some(Json::Object(map)) if map.is_empty());
        if !nobody {
            eprintln!("outside_logins: the answer isn't right");
        }
    }
    actor
}

/// Adds the outside login check joined with the server's own, when `logins_at` is set.
pub fn outside_logins(builder: Builder, setup: &Setup) -> Result<Builder, String> {
    let Some(address) = setup.settings.logins_at.clone() else {
        return Ok(builder);
    };
    let signer = Arc::new(Signer::new(&setup.settings.home));
    let core = setup.core();
    let cache: Cache = Arc::new(Mutex::new(BTreeMap::new()));
    Ok(setup.join_outside_auth(builder, move |token| {
        let now = core.now();
        let key = sha256(token.as_bytes()).to_string();
        if let Some(actor) = look(&cache, &key, now) {
            return actor;
        }
        let actor = ask(&signer, &address, token, now);
        keep(&cache, key, actor.clone(), now);
        actor
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_cache_keeps_at_most_its_limit() {
        let cache: Cache = Arc::new(Mutex::new(BTreeMap::new()));
        for at in 0..MOST + 5 {
            keep(&cache, format!("{at}"), None, 100);
        }
        let cache = cache.lock().unwrap();
        assert_eq!(cache.len(), MOST);
        assert!(cache.contains_key(&format!("{}", MOST + 4)));
    }
}
