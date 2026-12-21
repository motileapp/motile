//! The preferences the user has alike on every device, by name, as the core last said the account
//! has them. A value of another type than its name's counts as not set.

use std::collections::{BTreeMap, HashMap};

use motile_core::api::Command;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value};

use super::Store;

pub const STEERS: &str = "send.steers";
pub const WORKING_SHELF: &str = "sidebar.workingShelf";
pub const TURN_CHANGES: &str = "transcript.turnChanges";
pub const AUTO_ARCHIVE_DAYS: &str = "threads.autoArchiveDays";
pub const PANEL_LAUNCHER: &str = "panel.launcher";
pub const PANEL_BOT_TABS: &str = "panel.botTabs";
pub const LINEAR_FILTER: &str = "linear.filter";
pub const LINEAR_CHOICES: &str = "linear.choices";
pub const LINEAR_LAST: &str = "linear.last";
pub const RICRAC_FILTER: &str = "ricrac.filter";
pub const RICRAC_CHOICES: &str = "ricrac.choices";
pub const RICRAC_LAST: &str = "ricrac.last";
pub const PULL_REQUEST_METHODS: &str = "pullRequest.methods";
pub const NEW_ACCESS: &str = "new.access";
pub const NEW_WORKTREE: &str = "new.worktree";
pub const NEW_PROJECT: &str = "new.project";
/// The server the last bot was made on, and its access.
pub const NEW_BOT_SERVER: &str = "newBot.server";
pub const NEW_BOT_ACCESS: &str = "newBot.access";

pub fn new_model(server_id: &str) -> String {
    format!("new.model-{server_id}")
}

pub fn new_effort(server_id: &str) -> String {
    format!("new.effort-{server_id}")
}

pub fn new_agent_account(server_id: &str) -> String {
    format!("new.agentAccount-{server_id}")
}

/// The model, account and effort the last bot made on the server runs.
pub fn new_bot_model(server_id: &str) -> String {
    format!("newBot.model-{server_id}")
}

pub fn new_bot_effort(server_id: &str) -> String {
    format!("newBot.effort-{server_id}")
}

pub fn new_bot_agent_account(server_id: &str) -> String {
    format!("newBot.agentAccount-{server_id}")
}

pub fn new_server(project_key: &str) -> String {
    format!("new.server-{project_key}")
}

/// The server group new threads in the project start from, unset while they start on a server.
pub fn new_server_group(project_key: &str) -> String {
    format!("new.serverGroup-{project_key}")
}

/// Where the app keeps the account's preferences for its next launch, which it opens before the
/// core has said them.
const LAST_HEARD: &str = "account.preferences";

/// The names this device kept itself before, by the key it kept each under.
const KEPT_BEFORE: [(&str, &str); 17] = [
    (STEERS, STEERS),
    ("manageNewThreads", "providerLimits.manageNewThreads"),
    (WORKING_SHELF, WORKING_SHELF),
    (TURN_CHANGES, TURN_CHANGES),
    ("integration.linear", "integration.linear"),
    ("integration.ricrac", "integration.ricrac"),
    (PANEL_LAUNCHER, PANEL_LAUNCHER),
    (LINEAR_FILTER, LINEAR_FILTER),
    (LINEAR_CHOICES, LINEAR_CHOICES),
    (LINEAR_LAST, LINEAR_LAST),
    (RICRAC_FILTER, RICRAC_FILTER),
    (RICRAC_CHOICES, RICRAC_CHOICES),
    (RICRAC_LAST, RICRAC_LAST),
    (PULL_REQUEST_METHODS, PULL_REQUEST_METHODS),
    (NEW_ACCESS, NEW_ACCESS),
    (NEW_WORKTREE, NEW_WORKTREE),
    (NEW_PROJECT, NEW_PROJECT),
];

/// The names kept before by server or by project, which keep their keys.
const KEPT_BEFORE_PREFIXES: [&str; 4] = ["new.model-", "new.effort-", "new.agentAccount-", "new.server-"];

#[derive(Default)]
pub struct Preferences {
    values: BTreeMap<String, Value>,
    /// How many of this device's changes of each name the core hasn't answered yet. Until it has,
    /// what it sends was made before them, and this device's value stands.
    unanswered: HashMap<String, usize>,
}

impl Preferences {
    pub fn new(values: BTreeMap<String, Value>) -> Self {
        Self { values, unanswered: HashMap::new() }
    }

    /// Changes it here, until the core answers. Whether it changed.
    fn change(&mut self, name: &str, value: Value) -> bool {
        if self.values.get(name).unwrap_or(&Value::Null) == &value {
            return false;
        }
        *self.unanswered.entry(name.to_string()).or_default() += 1;
        if value.is_null() {
            self.values.remove(name);
        } else {
            self.values.insert(name.to_string(), value);
        }
        true
    }

    fn answered(&mut self, name: &str) {
        let Some(left) = self.unanswered.get_mut(name) else { return };
        *left -= 1;
        if *left == 0 {
            self.unanswered.remove(name);
        }
    }

    /// Takes the account's, but for this device's changes the core hasn't answered.
    fn receive(&mut self, mut account: BTreeMap<String, Value>) {
        for name in self.unanswered.keys() {
            match self.values.get(name) {
                Some(value) => account.insert(name.clone(), value.clone()),
                None => account.remove(name),
            };
        }
        self.values = account;
    }

    pub fn get<T: DeserializeOwned>(&self, name: &str) -> Option<T> {
        serde_json::from_value(self.values.get(name)?.clone()).ok()
    }

    pub fn bool_or(&self, name: &str, default: bool) -> bool {
        self.get(name).unwrap_or(default)
    }

    pub fn string(&self, name: &str) -> Option<String> {
        self.get(name)
    }

    /// The object's entries as they are, for a change that keeps those this app can't read.
    pub fn object(&self, name: &str) -> Map<String, Value> {
        self.values.get(name).and_then(Value::as_object).cloned().unwrap_or_default()
    }

    /// The object's entry or field under `key`, when it is one of `T`.
    pub fn entry<T: DeserializeOwned>(&self, name: &str, key: &str) -> Option<T> {
        let entry = self.values.get(name)?.get(key)?;
        serde_json::from_value(entry.clone()).ok()
    }
}

/// What this device kept itself of the account's preferences before, under their names now, with
/// the fields an object leaves out dropped rather than null.
pub fn kept_before(kept: &Map<String, Value>) -> BTreeMap<String, Value> {
    let renamed = KEPT_BEFORE.iter().filter_map(|(key, name)| Some((name.to_string(), kept.get(*key)?.clone())));
    let by_prefix = kept
        .iter()
        .filter(|(key, _)| KEPT_BEFORE_PREFIXES.iter().any(|prefix| key.starts_with(prefix)))
        .map(|(key, value)| (key.clone(), value.clone()));
    renamed
        .chain(by_prefix)
        .filter(|(_, value)| !value.is_null())
        .map(|(name, value)| (name, without_nulls(value)))
        .collect()
}

fn without_nulls(value: Value) -> Value {
    let Value::Object(object) = value else { return value };
    Value::Object(
        object
            .into_iter()
            .filter(|(_, field)| !field.is_null())
            .map(|(key, field)| (key, without_nulls(field)))
            .collect(),
    )
}

impl Store {
    /// The preferences to open with: the account's as last heard, or this device's from before.
    pub(super) fn opening_preferences(prefs: &crate::prefs::Prefs) -> Preferences {
        Preferences::new(prefs.get(LAST_HEARD).unwrap_or_else(|| kept_before(&prefs.all())))
    }

    /// Gives the core this device's preferences from before, which count while no device has set them.
    pub(super) fn seed_preferences(&mut self) {
        let preferences = kept_before(&self.prefs.all());
        if preferences.is_empty() {
            return;
        }
        self.send(Command::SeedPreferences { preferences });
    }

    pub(super) fn apply_preferences(&mut self, values: BTreeMap<String, Value>) {
        let shelf = self.working_shelf();
        self.preferences.receive(values);
        self.preferences_changed(shelf);
    }

    fn preferences_changed(&mut self, shelf_before: bool) {
        self.prefs.set(LAST_HEARD, &self.preferences.values);
        if self.working_shelf() != shelf_before {
            self.set_threads(self.threads.clone());
        }
    }

    /// Sets the preference on every device, here at once. `None` unsets it.
    pub fn set_preference(&mut self, name: &str, value: impl Serialize) {
        let value = serde_json::to_value(value).unwrap_or(Value::Null);
        let shelf = self.working_shelf();
        if !self.preferences.change(name, value.clone()) {
            return;
        }
        self.preferences_changed(shelf);
        let preferences = BTreeMap::from([(name.to_string(), value)]);
        let name = name.to_string();
        self.ask(Command::SetPreferences { preferences }, move |store, result, _| {
            store.preferences.answered(&name);
            if let Err(error) = result {
                store.fail(error);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use motile_protocol::wire::MergeMethod;
    use serde_json::json;

    use super::*;

    #[test]
    fn what_was_kept_before_is_seeded_under_its_name_now() {
        let kept = json!({
            "manageNewThreads": true,
            "send.steers": false,
            "linear.last": { "workspace": "w", "team": null },
            "new.model-studio": "opus",
            "new.server-repo": "studio",
            "new.effort-studio": null,
            "new.base-p": "main",
            "panel.open": true,
        });
        let seeded = kept_before(kept.as_object().unwrap());
        let expected = BTreeMap::from([
            ("providerLimits.manageNewThreads".to_string(), json!(true)),
            ("send.steers".to_string(), json!(false)),
            ("linear.last".to_string(), json!({ "workspace": "w" })),
            ("new.model-studio".to_string(), json!("opus")),
            ("new.server-repo".to_string(), json!("studio")),
        ]);
        assert_eq!(seeded, expected);
    }

    #[test]
    fn what_the_core_sent_before_a_change_does_not_undo_it() {
        let group = new_server_group("motile");
        let mut preferences =
            Preferences::new(BTreeMap::from([(group.clone(), json!("minis")), (NEW_PROJECT.to_string(), json!("a"))]));
        preferences.change(&group, Value::Null);
        preferences.change(&group, json!("minis"));
        preferences.change(NEW_PROJECT, json!("b"));
        preferences
            .receive(BTreeMap::from([(NEW_PROJECT.to_string(), json!("a")), (STEERS.to_string(), json!(false))]));
        assert_eq!(preferences.string(&group).as_deref(), Some("minis"));
        assert_eq!(preferences.string(NEW_PROJECT).as_deref(), Some("b"));
        assert!(!preferences.bool_or(STEERS, true), "what this device didn't change is the account's");

        preferences.answered(&group);
        preferences.receive(BTreeMap::new());
        assert_eq!(preferences.string(&group).as_deref(), Some("minis"), "one of its two changes is still unanswered");
        preferences.answered(&group);
        preferences.answered(NEW_PROJECT);
        preferences.receive(BTreeMap::from([(NEW_PROJECT.to_string(), json!("c"))]));
        assert_eq!(preferences.string(&group), None);
        assert_eq!(preferences.string(NEW_PROJECT).as_deref(), Some("c"), "once answered, the account's again");
    }

    #[test]
    fn a_value_of_another_type_is_not_set_and_a_map_is_read_entry_by_entry() {
        let preferences = Preferences::new(BTreeMap::from([
            ("send.steers".to_string(), json!("yes")),
            ("pullRequest.methods".to_string(), json!({ "a": "squash", "b": "fast_forward" })),
        ]));
        assert!(preferences.bool_or(STEERS, true));
        assert_eq!(preferences.entry(PULL_REQUEST_METHODS, "a"), Some(MergeMethod::Squash));
        assert_eq!(preferences.entry::<MergeMethod>(PULL_REQUEST_METHODS, "b"), None);
        assert_eq!(preferences.object(PULL_REQUEST_METHODS).len(), 2, "a change keeps what it can't read");
    }
}
