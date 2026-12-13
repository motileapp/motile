//! The settings the user has alike on every device, by name. Every server keeps a copy and this
//! device keeps its own, and the account's value of each is the newest among them. The clients
//! say what each one means; the core only keeps them, but for the servers' order, the turns'
//! changes and voice.
//!
//! A device's value from before they were kept here starts as set at time zero, so that it only
//! counts while no device has set one since.

use std::collections::{BTreeMap, HashMap};

use motile_protocol::wire::{Preference, Preferences, Request, ServerInfo, keep_newer};
use serde_json::Value;

/// Where this device keeps its own in the cache.
pub const CACHE_KEY: &str = "preferences";
/// The ids of the servers in the order the user dragged them into.
pub const SERVER_ORDER: &str = "servers.order";
/// Whether a finished turn ends with the files it changed, true unless set.
pub const TURN_CHANGES: &str = "transcript.turnChanges";
/// After how many days of quiet a thread the user has read is archived, 7 unless set; 0 never.
pub const AUTO_ARCHIVE_DAYS: &str = "threads.autoArchiveDays";
const DEFAULT_AUTO_ARCHIVE_DAYS: f64 = 7.0;

/// How long a read thread stays quiet before it is archived, in seconds; `None` when never.
pub fn auto_archive_after(account: &Preferences) -> Option<f64> {
    let days = account
        .get(AUTO_ARCHIVE_DAYS)
        .and_then(|preference| preference.value.as_f64())
        .unwrap_or(DEFAULT_AUTO_ARCHIVE_DAYS);
    (days > 0.0).then_some(days * 86_400.0)
}

/// The account's preferences: the newest of each among this device's own and the servers' copies.
pub fn account<'a>(own: &Preferences, infos: impl Iterator<Item = &'a ServerInfo>) -> Preferences {
    let mut account = own.clone();
    for kept in infos.filter_map(|info| info.preferences.as_ref()) {
        keep_newer(&mut account, kept);
    }
    account
}

pub fn values(account: &Preferences) -> BTreeMap<String, Value> {
    account.iter().map(|(name, preference)| (name.clone(), preference.value.clone())).collect()
}

/// Keeps a device's value from before, unless it has one already.
pub fn seed(own: &mut Preferences, name: String, value: Value) -> bool {
    if own.contains_key(&name) {
        return false;
    }
    own.insert(name, Preference { value, changed_at: 0.0 });
    true
}

/// Gives a server that keeps older copies of some the account's, as the request that does it will.
pub fn catch_up(info: &mut ServerInfo, account: &Preferences) -> Option<Request> {
    let kept = info.preferences.as_mut()?;
    let behind: Preferences = account
        .iter()
        .filter(|(name, preference)| kept.get(*name).is_none_or(|own| preference.newer_than(own)))
        .map(|(name, preference)| (name.clone(), preference.clone()))
        .collect();
    if behind.is_empty() {
        return None;
    }
    keep_newer(kept, &behind);
    Some(Request::SetPreferences { preferences: behind })
}

/// Puts `items` in the servers' order, those it doesn't name after the others as they came.
pub fn arrange<T>(items: &mut [T], account: &Preferences, id: impl Fn(&T) -> &str) {
    let Some(Value::Array(order)) = account.get(SERVER_ORDER).map(|preference| &preference.value) else { return };
    let place: HashMap<&str, usize> =
        order.iter().filter_map(Value::as_str).enumerate().map(|(at, id)| (id, at)).collect();
    items.sort_by_key(|item| place.get(id(item)).copied().unwrap_or(usize::MAX));
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn info(preferences: Option<Preferences>) -> ServerInfo {
        let mut info: ServerInfo = serde_json::from_value(json!({
            "version": "0.1.0",
            "protocol": 0,
            "hostname": "vibe",
            "home": "/home/vibe",
            "agents": [],
            "models": [],
        }))
        .unwrap();
        info.preferences = preferences;
        info
    }

    fn set(pairs: &[(&str, Value, f64)]) -> Preferences {
        pairs
            .iter()
            .map(|(name, value, changed_at)| {
                (name.to_string(), Preference { value: value.clone(), changed_at: *changed_at })
            })
            .collect()
    }

    #[test]
    fn the_account_has_the_newest_of_each() {
        let own = set(&[("send.steers", json!(false), 5.0), ("sidebar.workingShelf", json!(true), 9.0)]);
        let servers = [
            info(Some(set(&[("send.steers", json!(true), 7.0), ("sidebar.workingShelf", json!(false), 2.0)]))),
            info(None),
            info(Some(set(&[("integration.ricrac", json!(true), 1.0)]))),
        ];
        let account = values(&account(&own, servers.iter()));
        let expected = [
            ("integration.ricrac".to_string(), json!(true)),
            ("send.steers".to_string(), json!(true)),
            ("sidebar.workingShelf".to_string(), json!(true)),
        ];
        assert_eq!(account, BTreeMap::from(expected));
    }

    #[test]
    fn a_value_from_before_counts_only_while_none_was_set_since() {
        let mut own = Preferences::new();
        assert!(seed(&mut own, "send.steers".into(), json!(false)));
        assert!(!seed(&mut own, "send.steers".into(), json!(true)), "a device seeds each once");
        let unset = account(&own, [info(Some(Preferences::new()))].iter());
        assert_eq!(unset["send.steers"].value, json!(false));
        let set_since = account(&own, [info(Some(set(&[("send.steers", json!(true), 1.0)])))].iter());
        assert_eq!(set_since["send.steers"].value, json!(true));
    }

    #[test]
    fn two_devices_values_from_before_settle_on_the_same_one() {
        let one = set(&[("new.access", json!("full"), 0.0)]);
        let other = set(&[("new.access", json!("supervised"), 0.0)]);
        let seen_from_one = account(&one, [info(Some(other.clone()))].iter());
        let seen_from_other = account(&other, [info(Some(one.clone()))].iter());
        assert_eq!(seen_from_one, seen_from_other);
    }

    #[test]
    fn a_server_is_given_only_what_it_is_behind_on() {
        let account = set(&[("send.steers", json!(false), 7.0), ("sidebar.workingShelf", json!(true), 3.0)]);
        let mut lagging =
            info(Some(set(&[("send.steers", json!(true), 4.0), ("sidebar.workingShelf", json!(true), 3.0)])));
        let Some(Request::SetPreferences { preferences }) = catch_up(&mut lagging, &account) else { panic!() };
        assert_eq!(preferences, set(&[("send.steers", json!(false), 7.0)]));
        assert_eq!(lagging.preferences, Some(account.clone()));
        assert!(catch_up(&mut lagging, &account).is_none());
        assert!(catch_up(&mut info(None), &account).is_none(), "a server too old to keep them is left alone");
    }

    #[test]
    fn read_threads_are_archived_after_a_week_unless_set_otherwise() {
        assert_eq!(auto_archive_after(&Preferences::new()), Some(7.0 * 86_400.0));
        assert_eq!(auto_archive_after(&set(&[(AUTO_ARCHIVE_DAYS, json!(3), 1.0)])), Some(3.0 * 86_400.0));
        assert_eq!(auto_archive_after(&set(&[(AUTO_ARCHIVE_DAYS, json!(0), 1.0)])), None);
    }

    #[test]
    fn servers_the_order_does_not_name_follow_in_the_order_they_came_in() {
        let mut servers = ["new", "a", "later", "b", "c"];
        arrange(&mut servers, &set(&[(SERVER_ORDER, json!(["c", "gone", "a", "b"]), 1.0)]), |id| id);
        assert_eq!(servers, ["c", "a", "b", "new", "later"]);
    }
}
